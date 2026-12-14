//! Read-only Bluetooth LE access through WinRT.
//!
//! Windows owns the HID-over-GATT service of a paired keyboard, so the only
//! useful data reachable here is the standard Battery Service (0x180F) and
//! whether Windows sees the keyboard connected ([`PairedWatch`], by event).
//! There is deliberately no write API: the keyboard's vendor GATT service
//! (0xFEE0/0xFEE1) is the radio chip's firmware-update channel.

use crate::{Result, TransportError};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use windows::core::{Interface, HSTRING};
use windows::Devices::Bluetooth::GenericAttributeProfile::{
    GattCharacteristicUuids, GattCommunicationStatus, GattServiceUuids,
};
use windows::Devices::Bluetooth::{BluetoothCacheMode, BluetoothConnectionStatus, BluetoothLEDevice};
use windows::Devices::Enumeration::{
    DeviceInformation, DeviceInformationKind, DeviceInformationUpdate, DeviceWatcher, DeviceWatcherStatus,
};
use windows::Foundation::{IReference, TypedEventHandler};
use windows::Storage::Streams::DataReader;
use windows_collections::IIterable;

/// Windows' "connected" property of a Bluetooth device (an association
/// endpoint). It drops when the keyboard goes to another channel (Fn+W/E),
/// sleeps or is switched off, and comes back on Fn+Q (measured 2026-12-12).
const IS_CONNECTED: &str = "System.Devices.Aep.IsConnected";
/// Its address, as text (`aa:bb:cc:dd:ee:ff`).
const DEVICE_ADDRESS: &str = "System.Devices.Aep.DeviceAddress";

/// A paired Bluetooth LE device.
#[derive(Debug, Clone)]
pub struct BleDevice {
    pub name: String,
    /// 48-bit Bluetooth address.
    pub address: u64,
    pub connected: bool,
    pub id: String,
}

impl BleDevice {
    pub fn address_string(&self) -> String {
        let a = self.address.to_be_bytes();
        format!("{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}", a[2], a[3], a[4], a[5], a[6], a[7])
    }
}

/// All Bluetooth LE devices paired with this PC.
pub fn paired_devices() -> Result<Vec<BleDevice>> {
    let selector = BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)?;
    let infos = DeviceInformation::FindAllAsyncAqsFilter(&selector)?.join()?;
    let mut out = Vec::new();
    for info in infos {
        let id: HSTRING = info.Id()?;
        let Ok(device) = BluetoothLEDevice::FromIdAsync(&id).and_then(|op| op.join()) else {
            continue;
        };
        out.push(BleDevice {
            name: device.Name()?.to_string_lossy(),
            address: device.BluetoothAddress()?,
            connected: device.ConnectionStatus()? == BluetoothConnectionStatus::Connected,
            id: id.to_string_lossy(),
        });
        device.Close()?;
    }
    Ok(out)
}

/// The paired Bluetooth LE devices, kept up to date by Windows' own events:
/// pairing, unpairing and the "connected" property ([`IS_CONNECTED`]). No
/// polling: `on_change` gets the whole list once Windows listed them all,
/// then after every change. Dropping it stops the watch.
pub struct PairedWatch {
    watcher: DeviceWatcher,
    /// Cleared when Windows stops the watcher on its own (`Stopped`, an
    /// abort): the caller then goes back to asking.
    running: Arc<AtomicBool>,
}

impl PairedWatch {
    pub fn start(on_change: impl Fn(Vec<BleDevice>) + Send + Sync + 'static) -> Result<Self> {
        let selector = BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)?;
        let props = IIterable::<HSTRING>::from(vec![HSTRING::from(IS_CONNECTED), HSTRING::from(DEVICE_ADDRESS)]);
        let watcher = DeviceInformation::CreateWatcherWithKindAqsFilterAndAdditionalProperties(
            &selector,
            &props,
            DeviceInformationKind::AssociationEndpoint,
        )?;
        let known: Arc<Mutex<BTreeMap<String, DeviceInformation>>> = Arc::default();
        let listed = Arc::new(AtomicBool::new(false));
        let on_change = Arc::new(on_change);
        // The list after a change, once Windows has listed every device.
        let tell = {
            let (known, listed, on_change) = (known.clone(), listed.clone(), on_change.clone());
            move || {
                if !listed.load(Ordering::SeqCst) {
                    return;
                }
                // Told while the list is held, so two changes Windows reports
                // at once can't arrive in the wrong order (an older list last).
                if let Ok(k) = known.lock() {
                    on_change(k.values().filter_map(device_of).collect());
                }
            }
        };
        {
            let (known, tell) = (known.clone(), tell.clone());
            watcher.Added(&TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(move |_, info| {
                if let Some(info) = info.as_ref() {
                    if let (Ok(id), Ok(mut k)) = (info.Id(), known.lock()) {
                        k.insert(id.to_string_lossy(), info.clone());
                    }
                    tell();
                }
                Ok(())
            }))?;
        }
        {
            let (known, tell) = (known.clone(), tell.clone());
            watcher.Updated(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, update| {
                if let Some(update) = update.as_ref() {
                    if let (Ok(id), Ok(k)) = (update.Id(), known.lock()) {
                        if let Some(info) = k.get(&id.to_string_lossy()) {
                            let _ = info.Update(update);
                        }
                    }
                    tell();
                }
                Ok(())
            }))?;
        }
        {
            let (known, tell) = (known.clone(), tell.clone());
            watcher.Removed(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, update| {
                if let Some(update) = update.as_ref() {
                    if let (Ok(id), Ok(mut k)) = (update.Id(), known.lock()) {
                        k.remove(&id.to_string_lossy());
                    }
                    tell();
                }
                Ok(())
            }))?;
        }
        {
            let (listed, tell) = (listed.clone(), tell.clone());
            watcher.EnumerationCompleted(&TypedEventHandler::<DeviceWatcher, windows::core::IInspectable>::new(
                move |_, _| {
                    listed.store(true, Ordering::SeqCst);
                    tell();
                    Ok(())
                },
            ))?;
        }
        let running = Arc::new(AtomicBool::new(true));
        {
            let running = running.clone();
            watcher.Stopped(&TypedEventHandler::<DeviceWatcher, windows::core::IInspectable>::new(move |_, _| {
                running.store(false, Ordering::SeqCst);
                Ok(())
            }))?;
        }
        watcher.Start()?;
        Ok(Self { watcher, running })
    }

    /// Windows still sends its events (it can stop or abort a watcher on
    /// its own; the list would then go stale).
    pub fn running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
            && self
                .watcher
                .Status()
                .is_ok_and(|s| s != DeviceWatcherStatus::Aborted && s != DeviceWatcherStatus::Stopped)
    }
}

impl Drop for PairedWatch {
    fn drop(&mut self) {
        let _ = self.watcher.Stop();
    }
}

/// One watched device as [`BleDevice`]; `None` without a readable address.
fn device_of(info: &DeviceInformation) -> Option<BleDevice> {
    let props = info.Properties().ok()?;
    let address = props
        .Lookup(&HSTRING::from(DEVICE_ADDRESS))
        .ok()
        .and_then(|v| v.cast::<IReference<HSTRING>>().ok()?.Value().ok())
        .and_then(|a| parse_address(&a.to_string_lossy()))?;
    let connected = props
        .Lookup(&HSTRING::from(IS_CONNECTED))
        .ok()
        .and_then(|v| v.cast::<IReference<bool>>().ok()?.Value().ok())
        .unwrap_or(false);
    Some(BleDevice {
        name: info.Name().map(|n| n.to_string_lossy()).unwrap_or_default(),
        address,
        connected,
        id: info.Id().map(|i| i.to_string_lossy()).unwrap_or_default(),
    })
}

/// `aa:bb:cc:dd:ee:ff` (or with dashes) as a 48-bit address.
fn parse_address(text: &str) -> Option<u64> {
    let parts: Vec<&str> = text.split([':', '-']).collect();
    if parts.len() != 6 {
        return None;
    }
    parts.iter().try_fold(0u64, |acc, p| Some((acc << 8) | u64::from(u8::from_str_radix(p, 16).ok()?)))
}

/// Read the Battery Level characteristic (0x2A19), 0–100 %.
pub fn read_battery(address: u64) -> Result<u8> {
    let device = BluetoothLEDevice::FromBluetoothAddressAsync(address)?.join()?;
    let result = (|| -> Result<u8> {
        let services = device
            .GetGattServicesForUuidWithCacheModeAsync(GattServiceUuids::Battery()?, BluetoothCacheMode::Uncached)?
            .join()?;
        gatt_ok(services.Status()?, "battery service")?;
        let service = services
            .Services()?
            .into_iter()
            .next()
            .ok_or_else(|| TransportError::Bluetooth("no battery service".into()))?;
        let read = (|| -> Result<u8> {
            let chars = service
                .GetCharacteristicsForUuidWithCacheModeAsync(
                    GattCharacteristicUuids::BatteryLevel()?,
                    BluetoothCacheMode::Uncached,
                )?
                .join()?;
            gatt_ok(chars.Status()?, "battery characteristic")?;
            let ch = chars
                .Characteristics()?
                .into_iter()
                .next()
                .ok_or_else(|| TransportError::Bluetooth("no battery level characteristic".into()))?;
            let value = ch.ReadValueWithCacheModeAsync(BluetoothCacheMode::Uncached)?.join()?;
            gatt_ok(value.Status()?, "battery read")?;
            let reader = DataReader::FromBuffer(&value.Value()?)?;
            Ok(reader.ReadByte()?)
        })();
        service.Close()?;
        read
    })();
    device.Close()?;
    result
}

fn gatt_ok(status: GattCommunicationStatus, what: &str) -> Result<()> {
    if status == GattCommunicationStatus::Success {
        Ok(())
    } else {
        Err(TransportError::Bluetooth(format!("{what}: GATT status {}", status.0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_parse_as_windows_writes_them() {
        assert_eq!(parse_address("aa:bb:cc:dd:ee:ff"), Some(0xAABB_CCDD_EEFF));
        assert_eq!(parse_address("01-02-03-04-05-06"), Some(0x0102_0304_0506));
        assert_eq!(parse_address("aa:bb:cc:dd:ee"), None);
        assert_eq!(parse_address("aa:bb:cc:dd:ee:zz"), None);
        let d = BleDevice { name: String::new(), address: 0x0102_0304_0506, connected: true, id: String::new() };
        assert_eq!(d.address_string(), "01:02:03:04:05:06");
    }
}
