//! The name a USB device gave Windows when it was plugged in.
//!
//! `HidD_GetProductString` asks the device itself each time, and sometimes
//! gets no answer. Measured on an AK980 PRO, firmware 1.06 (2026-12-27): with
//! Keymotion lighting its keys, another program's requests for its name or
//! maker failed about once in 14,000, mostly with `ERROR_GEN_FAILURE`. None
//! of about 37,000 failed with no lights being sent, too few to rule it out
//! there. Windows keeps the answer it got while setting the device up, and
//! had it every time a request failed
//! (`DEVPKEY_Device_BusReportedDeviceDesc`): on the USB device and on each
//! of its interfaces, one or two levels above a HID collection. Reading it
//! sends nothing to the device.

/// The stored name of the USB device behind the HID collection at `path`
/// (a device interface path, as `hidapi` lists it). `None` when Windows has
/// none, or the collection is not on USB.
pub fn stored(path: &str) -> Option<String> {
    let name = sys::stored(path)?;
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// Where a device node sits, by its instance id.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    /// A HID collection: the name is further up.
    Collection,
    /// The USB device or one of its interfaces: the name is here, or one up.
    Usb,
    /// A hub, a controller, another bus: never look here, a hub has a name
    /// of its own.
    Outside,
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn level(instance_id: &str) -> Level {
    let id = instance_id.to_ascii_uppercase();
    if id.starts_with(r"HID\VID_") {
        Level::Collection
    } else if id.starts_with(r"USB\VID_") {
        Level::Usb
    } else {
        Level::Outside
    }
}

#[cfg(windows)]
mod sys {
    use super::Level;
    use windows::core::PCWSTR;
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_Get_DevNode_PropertyW, CM_Get_Device_Interface_PropertyW, CM_Get_Parent, CM_Locate_DevNodeW,
        CM_LOCATE_DEVNODE_NORMAL, CONFIGRET, CR_SUCCESS,
    };
    use windows::Win32::Devices::Properties::{
        DEVPKEY_Device_BusReportedDeviceDesc, DEVPKEY_Device_InstanceId, DEVPROPTYPE, DEVPROP_TYPE_STRING,
    };

    /// Longest instance id or name looked at, in UTF-16 units.
    const MAX: usize = 512;
    /// Collection, interface, device.
    const LEVELS: usize = 3;

    /// Run `read` with a buffer and its size in bytes, and take the string
    /// it wrote.
    fn string(read: impl FnOnce(*mut DEVPROPTYPE, *mut u8, *mut u32) -> CONFIGRET) -> Option<String> {
        let mut buf = [0u16; MAX];
        let mut kind = DEVPROPTYPE::default();
        let mut bytes = (MAX * 2) as u32;
        let r = read(&mut kind, buf.as_mut_ptr().cast(), &mut bytes);
        if r != CR_SUCCESS || kind != DEVPROP_TYPE_STRING {
            return None;
        }
        let units = (bytes as usize / 2).min(MAX);
        let end = buf[..units].iter().position(|&c| c == 0).unwrap_or(units);
        Some(String::from_utf16_lossy(&buf[..end]))
    }

    pub fn stored(path: &str) -> Option<String> {
        let path: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
        let id = string(|kind, buf, bytes| {
            // SAFETY: a NUL-terminated path, and a buffer with its size.
            unsafe {
                CM_Get_Device_Interface_PropertyW(
                    PCWSTR(path.as_ptr()),
                    &DEVPKEY_Device_InstanceId,
                    kind,
                    Some(buf),
                    bytes,
                    0,
                )
            }
        })?;
        let wide: Vec<u16> = id.encode_utf16().chain(Some(0)).collect();
        let mut node = 0u32;
        // SAFETY: a NUL-terminated instance id and a place for the node.
        if unsafe { CM_Locate_DevNodeW(&mut node, PCWSTR(wide.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) } != CR_SUCCESS {
            return None;
        }
        for _ in 0..LEVELS {
            // SAFETY: a node Windows gave, and a buffer with its size.
            let read = |key| {
                string(|kind, buf, bytes| unsafe { CM_Get_DevNode_PropertyW(node, key, kind, Some(buf), bytes, 0) })
            };
            match super::level(&read(&DEVPKEY_Device_InstanceId)?) {
                Level::Outside => return None,
                Level::Usb => {
                    if let Some(name) = read(&DEVPKEY_Device_BusReportedDeviceDesc) {
                        return Some(name);
                    }
                }
                Level::Collection => {}
            }
            let mut parent = 0u32;
            // SAFETY: a node Windows gave and a place for its parent.
            if unsafe { CM_Get_Parent(&mut parent, node, 0) } != CR_SUCCESS {
                return None;
            }
            node = parent;
        }
        None
    }
}

#[cfg(not(windows))]
mod sys {
    pub fn stored(_path: &str) -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_is_looked_for_on_the_usb_device_only() {
        // An AK980 PRO's chain, 2026-12-27.
        assert_eq!(level(r"HID\VID_0C45&PID_8009&MI_01&Col03\8&1a2b3c&0&0002"), Level::Collection);
        assert_eq!(level(r"USB\VID_0C45&PID_8009&MI_01\7&1a2b3c&0&0001"), Level::Usb);
        assert_eq!(level(r"USB\VID_0C45&PID_8009\6&1a2b3c&0&4"), Level::Usb);
        assert_eq!(level(r"USB\ROOT_HUB30\5&1a2b3c&0&0"), Level::Outside);
        // A Bluetooth keyboard's collections hang from another bus.
        assert_eq!(level(r"BTHLEDEVICE\{00001812-0000-1000-8000-00805F9B34FB}_DEV_VID&020C45"), Level::Outside);
        assert_eq!(level(""), Level::Outside);
    }

    #[test]
    fn a_path_windows_does_not_know_has_no_name() {
        assert_eq!(stored(""), None);
        assert_eq!(stored(r"\\?\hid#vid_0c45&pid_0000#nothing#{4d1e55b2-f16f-11cf-88cb-001111000030}"), None);
        assert_eq!(stored("sim:keyboard"), None);
    }
}
