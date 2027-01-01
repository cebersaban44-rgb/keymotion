//! HID interface enumeration and report I/O.

use crate::{descriptor, Result, TransportError};
use hidapi::{BusType, HidApi, HidDevice};
use std::ffi::CString;

/// Bus an interface was found on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bus {
    Usb,
    Bluetooth,
    Other,
}

/// One HID top-level collection as reported by the OS.
///
/// On Windows every top-level collection is a separate device path, so a
/// single keyboard shows up as several of these.
#[derive(Debug, Clone)]
pub struct HidInterface {
    pub vid: u16,
    pub pid: u16,
    pub release: u16,
    pub usage_page: u16,
    pub usage: u16,
    /// USB interface number, or -1 when the OS does not report one (Bluetooth).
    pub interface_number: i32,
    pub bus: Bus,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    /// `product` is the name Windows kept from when the device was plugged
    /// in: asked just now, the device gave none. A keyboard in its
    /// bootloader gives none either, so such a name alone never makes a
    /// keyboard one the app writes to (kb_core::classify).
    pub product_stored: bool,
    pub serial: Option<String>,
    pub path: String,
}

impl HidInterface {
    /// Vendor-defined usage pages (0xFF00..=0xFFFF) carry proprietary
    /// command or data channels.
    pub fn is_vendor_defined(&self) -> bool {
        self.usage_page >= 0xFF00
    }
}

/// Shared handle to the OS HID subsystem.
pub struct Hid {
    api: HidApi,
}

impl Hid {
    pub fn new() -> Result<Self> {
        Ok(Self { api: HidApi::new()? })
    }

    /// Re-scan devices (hot-plug).
    pub fn refresh(&mut self) -> Result<()> {
        self.api.refresh_devices()?;
        Ok(())
    }

    /// Every HID collection currently present.
    pub fn interfaces(&self) -> Vec<HidInterface> {
        self.api
            .device_list()
            .map(|d| {
                let bus = match d.bus_type() {
                    BusType::Usb => Bus::Usb,
                    BusType::Bluetooth => Bus::Bluetooth,
                    _ => Bus::Other,
                };
                let path = d.path().to_string_lossy().into_owned();
                let told = d.product_string().filter(|p| !p.trim().is_empty()).map(str::to_owned);
                let stored = if told.is_none() && bus == Bus::Usb { kb_winsys::usb_name::stored(&path) } else { None };
                HidInterface {
                    vid: d.vendor_id(),
                    pid: d.product_id(),
                    release: d.release_number(),
                    usage_page: d.usage_page(),
                    usage: d.usage(),
                    interface_number: d.interface_number(),
                    bus,
                    manufacturer: d.manufacturer_string().map(str::to_owned),
                    product_stored: stored.is_some(),
                    product: told.or(stored),
                    serial: d.serial_number().map(str::to_owned),
                    path,
                }
            })
            .collect()
    }

    /// Open one collection for report I/O. Its output limit is the longest
    /// output report its report descriptor declares
    /// ([`descriptor::output_limit`]); when the descriptor cannot be read,
    /// the channel writes nothing.
    pub fn open(&self, iface: &HidInterface) -> Result<HidChannel> {
        let path = CString::new(iface.path.as_bytes()).map_err(|_| TransportError::BadPath)?;
        let device = self.api.open_path(&path)?;
        let output_limit = match read_descriptor(&device) {
            Ok(desc) => descriptor::output_limit(&desc),
            Err(e) => {
                tracing::warn!(usage_page = format_args!("{:04X}", iface.usage_page), "descriptor unreadable: {e}");
                0
            }
        };
        Ok(HidChannel { device, info: iface.clone(), output_limit })
    }

    /// The report descriptor of the collection at `path`, as the OS rebuilds
    /// it. Nothing is sent to the device: Windows answers from what it read
    /// when the device was plugged in.
    pub fn report_descriptor_at(&self, path: &str) -> Result<Vec<u8>> {
        let path = CString::new(path.as_bytes()).map_err(|_| TransportError::BadPath)?;
        read_descriptor(&self.api.open_path(&path)?)
    }
}

fn read_descriptor(device: &HidDevice) -> Result<Vec<u8>> {
    let mut buf = vec![0u8; hidapi::MAX_REPORT_DESCRIPTOR_SIZE];
    let n = device.get_report_descriptor(&mut buf)?;
    buf.truncate(n);
    Ok(buf)
}

/// An open HID collection.
pub struct HidChannel {
    device: HidDevice,
    info: HidInterface,
    /// Longest output report this channel sends, report-ID byte included.
    output_limit: usize,
}

/// The "04 xx" family's command channel: the only collection feature
/// reports go to or come from.
pub const FEATURE_USAGE_PAGE: u16 = 0xFF13;

/// The one other feature report that is read: the firmware version of
/// Shinetek's AK820 (USB `1A2C:6E81`), report `07` of its `FF01` command
/// channel. AJAZZ's page for that keyboard reads it each time it connects.
/// It is never written.
const AK820_VERSION: (u16, u16, u16, u16, u8) = (0x1A2C, 0x6E81, 0xFF01, 0x0001, 0x07);

/// The command channel of keyboards that describe themselves (SparkLink).
/// What goes through it can be a person's: [`shown`].
const PRIVATE_USAGE_PAGE: u16 = 0xFFB0;

/// SONiX display channel (screen image pages).
pub const DISPLAY_USAGE_PAGE: u16 = 0xFF68;

/// Upper bound for one report including the report-ID byte. The largest
/// report we know of is the "AA" family's FF67 screen chunk: an 8-byte
/// header and 4096 bytes of image.
pub const MAX_REPORT: usize = 4104 + 1;

impl HidChannel {
    pub fn info(&self) -> &HidInterface {
        &self.info
    }

    /// Raw report descriptor as reconstructed by the OS (read-only).
    pub fn report_descriptor(&self) -> Result<Vec<u8>> {
        read_descriptor(&self.device)
    }

    /// Longest output report this channel sends, report-ID byte included.
    pub fn output_limit(&self) -> usize {
        self.output_limit
    }

    /// Change the longest output report this channel sends (report-ID byte
    /// included). [`Hid::open`] already sets it from the report descriptor;
    /// a caller can only confirm it after its own check of the descriptor
    /// or lower it. At most [`MAX_REPORT`].
    pub fn set_output_limit(&mut self, len: usize) -> Result<()> {
        check_len(len, MAX_REPORT)?;
        self.output_limit = len;
        Ok(())
    }

    /// Send a feature report. `report` starts with the report ID (0 when the
    /// device uses unnumbered reports).
    ///
    /// Only on the "04 xx" command channel (usage page 0xFF13): the "AA"
    /// family uses no feature reports, and its FF67 screen collection
    /// declares one that nothing may touch.
    pub fn send_feature(&self, report: &[u8]) -> Result<()> {
        feature_allowed(self.info.usage_page, "SET_FEATURE outside the FF13 command channel")?;
        check_len(report.len(), MAX_REPORT)?;
        tracing::trace!(len = report.len(), data = %hex(report), "SET_FEATURE");
        self.device.send_feature_report(report)?;
        Ok(())
    }

    /// Read a feature report of `len` bytes (including the report-ID byte).
    ///
    /// Only on the "04 xx" command channel (usage page 0xFF13), and report
    /// `07` of Shinetek's AK820, its firmware version. Above all never on a
    /// screen channel: a GET_FEATURE on FF68 locks the firmware until a
    /// power cycle (sibling AK35i; docs site: developers/protocol).
    pub fn get_feature(&self, report_id: u8, len: usize) -> Result<Vec<u8>> {
        if !is_ak820_version(&self.info, report_id) {
            feature_allowed(self.info.usage_page, "GET_FEATURE outside the FF13 command channel")?;
        }
        check_len(len, MAX_REPORT)?;
        let mut buf = vec![0u8; len];
        buf[0] = report_id;
        let n = self.device.get_feature_report(&mut buf)?;
        buf.truncate(n);
        tracing::trace!(len = n, data = %hex(&buf), "GET_FEATURE");
        Ok(buf)
    }

    /// Send an output report. `report` starts with the report ID. At most
    /// [`Self::output_limit`] bytes.
    ///
    /// On Windows hidapi (2.6, C backend) writes with overlapped I/O and
    /// waits at most 1 s, its default, which the crate cannot change. A
    /// write that times out is reported as an error
    /// ([`TransportError::WriteStalled`]) but stays pending, and the next
    /// write reuses its OVERLAPPED: after a failed write, drop the channel
    /// (closing it cancels pending I/O) and open it again.
    pub fn write_output(&self, report: &[u8]) -> Result<usize> {
        check_len(report.len(), self.output_limit)?;
        tracing::trace!(len = report.len(), data = %shown(self.info.usage_page, report), "OUTPUT");
        self.device.write(report).map_err(write_error)
    }

    /// A second way to write to this collection, for a keyboard that may take
    /// longer over a report than hidapi waits. Nothing is sent.
    pub fn slow_output(&self) -> Result<SlowOutput> {
        Ok(SlowOutput {
            #[cfg(windows)]
            writer: kb_winsys::slow_write::SlowWriter::open(&self.info.path)?,
            usage_page: self.info.usage_page,
            output_limit: self.output_limit,
        })
    }

    /// Wait up to `timeout_ms` for one input report. A negative timeout
    /// waits without limit (hidapi): pass a bound.
    pub fn read_input(&self, max_len: usize, timeout_ms: i32) -> Result<Vec<u8>> {
        check_len(max_len, MAX_REPORT)?;
        let mut buf = vec![0u8; max_len];
        let n = self.device.read_timeout(&mut buf, timeout_ms)?;
        if n == 0 {
            return Err(TransportError::Timeout(timeout_ms));
        }
        buf.truncate(n);
        tracing::trace!(len = n, data = %shown(self.info.usage_page, &buf), "INPUT");
        Ok(buf)
    }
}

/// [`HidChannel::slow_output`]: a handle of its own, next to hidapi's.
pub struct SlowOutput {
    #[cfg(windows)]
    writer: kb_winsys::slow_write::SlowWriter,
    usage_page: u16,
    output_limit: usize,
}

impl SlowOutput {
    /// Send an output report and wait up to `wait` for the keyboard to take
    /// it. One that isn't taken in time ([`TransportError::WriteStalled`]) is
    /// called off: unlike after [`HidChannel::write_output`], the next one
    /// can follow on the same handle.
    pub fn write(&mut self, report: &[u8], wait: std::time::Duration) -> Result<usize> {
        check_len(report.len(), self.output_limit)?;
        tracing::trace!(len = report.len(), data = %shown(self.usage_page, report), "OUTPUT");
        #[cfg(windows)]
        {
            self.writer.write(report, wait).map_err(|e| match e.kind() {
                std::io::ErrorKind::TimedOut => {
                    TransportError::WriteStalled(wait.as_millis().try_into().unwrap_or(u32::MAX))
                }
                _ => e.into(),
            })
        }
        #[cfg(not(windows))]
        {
            let _ = wait;
            Err(TransportError::Refused("no slow writes on this system"))
        }
    }
}

/// How long hidapi waits for one write (`write_timeout_ms`, its own default).
const WRITE_WAIT_MS: u32 = 1000;

/// What a failed write means. hidapi gives words only: the step that
/// failed, Windows' code and Windows' text for it, which is in the
/// computer's language. The first two are enough: the wait for the write
/// ended, and it is still pending (`ERROR_IO_PENDING`).
fn write_error(e: hidapi::HidError) -> TransportError {
    match &e {
        hidapi::HidError::HidApiError { message }
            if message.starts_with("hid_write/WaitForSingleObject: (0x000003E5)") =>
        {
            TransportError::WriteStalled(WRITE_WAIT_MS)
        }
        _ => e.into(),
    }
}

/// What a write gives on a keyboard that takes nothing, in the words of an
/// owner's log (report 117, 2027-01-01). For the simulated keyboards.
pub fn stalled_write() -> TransportError {
    let message = "hid_write/WaitForSingleObject: (0x000003E5) Overlapped I/O operation is in progress.";
    write_error(hidapi::HidError::HidApiError { message: message.into() })
}

fn check_len(len: usize, max: usize) -> Result<()> {
    if len > max {
        return Err(TransportError::ReportTooLong { len, max });
    }
    Ok(())
}

/// Feature reports go only to the "04 xx" command channel.
fn feature_allowed(usage_page: u16, refusal: &'static str) -> Result<()> {
    if usage_page == FEATURE_USAGE_PAGE {
        Ok(())
    } else {
        Err(TransportError::Refused(refusal))
    }
}

/// Whether this is [`AK820_VERSION`].
fn is_ak820_version(i: &HidInterface, report_id: u8) -> bool {
    (i.vid, i.pid, i.usage_page, i.usage, report_id) == AK820_VERSION
}

/// A report as the log may show it: all of it, except on two channels, where
/// only the first bytes are shown, which say what the report is about.
/// SparkLink's carries the keyboard's serial number, the names its owner gave
/// and what they typed into a macro; Shinetek's (`FF02`) what became of each
/// key and its colour.
fn shown(usage_page: u16, report: &[u8]) -> String {
    let head = match usage_page {
        PRIVATE_USAGE_PAGE => 4,
        // The frame and the command.
        0xFF02 => 6,
        _ => report.len(),
    };
    hex(&report[..report.len().min(head)])
}

/// Space-separated lowercase hex, for logs.
pub fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 3);
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 {
            s.push(' ');
        }
        s.push_str(&format!("{b:02x}"));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows' words come in its own language; the step and the code don't.
    #[test]
    fn a_write_windows_still_holds_is_a_keyboard_that_takes_nothing() {
        let of = |message: &str| write_error(hidapi::HidError::HidApiError { message: message.into() });
        for said in [
            "hid_write/WaitForSingleObject: (0x000003E5) Overlapped I/O operation is in progress.",
            "hid_write/WaitForSingleObject: (0x000003E5) Протекает наложенное событие ввода/вывода.",
            "hid_write/WaitForSingleObject: (0x000003E5) ",
        ] {
            let e = of(said);
            assert!(matches!(e, TransportError::WriteStalled(WRITE_WAIT_MS)), "{e}");
            assert!(crate::stalled(&e.to_string()) && crate::stalled(&format!("keyboard write failed: {e}")));
        }
        assert!(crate::stalled(&stalled_write().to_string()));
        // The keyboard went, or Windows refused: as before.
        for said in [
            "WriteFile: (0x0000048F) The device is not connected.",
            "hid_write/GetOverlappedResult: (0x0000001F) A device attached to the system is not functioning.",
            "hid_write/WaitForSingleObject: (0x00000006) The handle is invalid.",
        ] {
            let e = of(said);
            assert!(matches!(e, TransportError::Hid(_)) && !crate::stalled(&e.to_string()), "{e}");
        }
        assert!(!crate::stalled(&TransportError::Timeout(1000).to_string()));
    }

    #[test]
    fn report_limits() {
        // A 64-byte command channel takes 65 bytes (report ID included), the
        // "04 xx" screen 4097 and the "AA" screen 4105 (limits from their
        // descriptors: descriptor.rs); nothing goes past MAX_REPORT.
        assert_eq!(MAX_REPORT, 4105);
        assert!(check_len(65, 65).is_ok());
        assert!(matches!(check_len(66, 65), Err(TransportError::ReportTooLong { len: 66, max: 65 })));
        assert!(check_len(4097, 4097).is_ok());
        assert!(matches!(check_len(4105, 4097), Err(TransportError::ReportTooLong { len: 4105, max: 4097 })));
        assert!(check_len(4105, MAX_REPORT).is_ok());
        assert!(matches!(check_len(4106, MAX_REPORT), Err(TransportError::ReportTooLong { len: 4106, max: 4105 })));
        assert!(matches!(check_len(1, 0), Err(TransportError::ReportTooLong { len: 1, max: 0 })), "unknown layout");
    }

    #[test]
    fn feature_reports_only_on_the_ff13_command_channel() {
        assert!(feature_allowed(0xFF13, "x").is_ok());
        // FF68 is the "04 xx" screen and the "AA" command channel, FF67 the
        // "AA" screen (its declared feature report is never touched), FF60
        // the receiver; standard collections take none either.
        for page in [0xFF68, 0xFF67, 0xFF60, 0xFFFF, 0x0001, 0x000C] {
            assert!(matches!(feature_allowed(page, "refused"), Err(TransportError::Refused("refused"))), "{page:04X}");
        }
    }

    #[test]
    fn the_log_shows_what_a_shinetek_packet_is_and_not_what_is_in_it() {
        // `04`: Page Down becomes Pause. As written, and a report as read.
        let key = [0x00, 0xAA, 0x55, 0xCC, 0x33, 0x04, 0x01, 0x4E, 0x48];
        assert_eq!(shown(0xFF02, &key), "00 aa 55 cc 33 04");
        assert_eq!(shown(0xFF02, &[0xAA, 0x55]), "aa 55");
        for page in [0xFF13, 0xFF68, 0xFF67, 0xFF60, 0xFF01] {
            assert_eq!(shown(page, &key), hex(&key), "{page:04X}");
        }
    }

    #[test]
    fn one_more_feature_report_is_read_and_only_on_its_own_keyboard() {
        let iface = |vid, pid, usage_page, usage| HidInterface {
            vid,
            pid,
            release: 0,
            usage_page,
            usage,
            interface_number: 1,
            bus: Bus::Usb,
            manufacturer: None,
            product: None,
            product_stored: false,
            serial: None,
            path: String::new(),
        };
        let ak820 = iface(0x1A2C, 0x6E81, 0xFF01, 0x0001);
        assert!(is_ak820_version(&ak820, 0x07));
        for id in (0..=255).filter(|&id| id != 0x07) {
            assert!(!is_ak820_version(&ak820, id), "report {id:02X}");
        }
        // Its sisters, its other vendor collection, and the FF01 page the
        // AK820 MAX has under another usage.
        for (vid, pid, page, usage) in [
            (0x1A2C, 0x6C81, 0xFF01, 0x0001),
            (0x1A2C, 0xA036, 0xFF01, 0xFF01),
            (0x1A2C, 0xA036, 0xFF02, 0x0002),
            (0x1A2C, 0x6E81, 0xFF00, 0x0001),
            (0x0C45, 0x6E81, 0xFF01, 0x0001),
            (0x0C45, 0x8039, 0xFF67, 0x0061),
        ] {
            assert!(
                !is_ak820_version(&iface(vid, pid, page, usage), 0x07),
                "{vid:04X}:{pid:04X} {page:04X}/{usage:04X}"
            );
        }
        // It is not writable: `send_feature` asks `feature_allowed` alone.
        assert!(feature_allowed(ak820.usage_page, "refused").is_err());
    }

    #[test]
    fn the_log_shows_only_the_head_of_a_report_that_can_be_personal() {
        // The reply to `01 02`, serial number at 17, as Windows gives it with
        // and without a report ID; a profile's name; a cut report.
        let mut info = vec![0x01, 0x02, 0x01, 0x00];
        info.resize(17, 0x30);
        info.extend(b"SERIALNUMBER");
        assert_eq!(shown(0xFFB0, &info), "01 02 01 00");
        assert_eq!(shown(0xFFB0, &[&[0][..], &info].concat()), "00 01 02 01");
        assert_eq!(shown(0xFFB0, &[2, 3, 3, 1, b'O', b'y']), "02 03 03 01");
        assert_eq!(shown(0xFFB0, &[1, 2]), "01 02");
        // The other families' reports are shown whole, as before.
        for page in [0xFF13, 0xFF68, 0xFF67, 0xFF60] {
            assert_eq!(shown(page, &info), hex(&info), "{page:04X}");
        }
    }

    /// Needs a SONiX keyboard on the cable (run with `--ignored`): every
    /// collection's descriptor reads through `report_descriptor_at`, the
    /// keyboard collection too (Windows opens it without read or write
    /// access). Nothing is sent to the keyboard.
    #[test]
    #[ignore = "needs a SONiX keyboard on the cable"]
    fn descriptors_of_every_collection_read() {
        let hid = Hid::new().expect("HID");
        let sonix: Vec<HidInterface> = hid.interfaces().into_iter().filter(|i| i.vid == 0x0C45).collect();
        assert!(!sonix.is_empty(), "no SONiX device found");
        for iface in &sonix {
            let d = hid.report_descriptor_at(&iface.path);
            println!(
                "{:04X}:{:04X} page {:04X} usage {:04X} if {}: {}",
                iface.vid,
                iface.pid,
                iface.usage_page,
                iface.usage,
                iface.interface_number,
                match &d {
                    Ok(b) => format!("{} bytes, {}", b.len(), hex(&b[..b.len().min(8)])),
                    Err(e) => format!("error {e}"),
                }
            );
            assert!(d.is_ok_and(|b| !b.is_empty()), "descriptor of {:04X}/{:04X}", iface.usage_page, iface.usage);
        }
    }
}
