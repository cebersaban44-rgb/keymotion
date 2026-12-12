//! Measurement commands for the 2.4 GHz receiver (`0C45:FEFE`, "AJAZZ AK980
//! PRO 2.4G"): listen to it, ask its battery level, ask who is behind it.
//!
//! Measured on this project's receiver (2026-12-12, `rel=0x0138`): the
//! command collection is `MI_03`, usage page `FF60`, 32-byte unnumbered
//! input and output reports, no feature report; `MI_04` is `FF59` with
//! 64-byte reports and nothing is sent there. Windows buffers carry a zero
//! report ID in front, so a request is 33 bytes.
//!
//! Only two requests exist, both reads that the stock driver sends on its
//! own (`20 01` battery every 15 s, `02 00` presence). Nothing else can be
//! built here: the receiver's write commands stay out until each one is
//! measured on the hardware with the owner's approval.
//!
//! Frame layout from other projects' notes (unverified here until the
//! first reply is recorded): request `00 CMD ARG 00 … SUM`, SUM at byte 32
//! being the sum of bytes 0–31; the reply echoes `CMD ARG 00` and, for the
//! battery, carries the level in the next byte.

/// Bytes of one report without the report ID.
pub const REPORT_LEN: usize = 32;

/// Bytes of one report as Windows passes it: the zero report ID first.
pub const WIRE_LEN: usize = REPORT_LEN + 1;

/// Where the checksum sits in a Windows buffer.
const CHECKSUM_AT: usize = REPORT_LEN;

/// The requests kb sends to the receiver. Both only read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// Battery level (`20 01`).
    Battery,
    /// Presence and identity of the keyboard behind the receiver (`02 00`).
    Info,
}

impl Request {
    #[cfg(test)]
    const ALL: [Request; 2] = [Request::Battery, Request::Info];

    /// The command and argument bytes.
    pub fn code(self) -> [u8; 2] {
        match self {
            Request::Battery => [0x20, 0x01],
            Request::Info => [0x02, 0x00],
        }
    }

    /// The Windows buffer to send: report ID 0, command, argument, zeros,
    /// checksum.
    pub fn wire(self) -> [u8; WIRE_LEN] {
        let mut w = [0u8; WIRE_LEN];
        w[1..3].copy_from_slice(&self.code());
        w[CHECKSUM_AT] = checksum(&w[..CHECKSUM_AT]);
        w
    }
}

/// Sum of `bytes`, modulo 256.
pub fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |s, &b| s.wrapping_add(b))
}

/// The report itself: Windows may hand an unnumbered report back with its
/// zero report ID in front.
pub fn report(raw: &[u8]) -> &[u8] {
    if raw.len() == WIRE_LEN && raw[0] == 0 {
        &raw[1..]
    } else {
        raw
    }
}

/// Whether `report` (no report ID) answers `req`: it starts with the
/// request's command and argument.
pub fn answers(req: Request, report: &[u8]) -> bool {
    report.len() >= 2 && report[..2] == req.code()
}

/// Whether the last byte of a full report is the sum of the others, the way
/// requests are built. `None` for a short report.
pub fn checksum_ok(report: &[u8]) -> Option<bool> {
    (report.len() == REPORT_LEN).then(|| checksum(&report[..REPORT_LEN - 1]) == report[REPORT_LEN - 1])
}

/// The battery level from a battery reply, as other projects read it: the
/// byte after the echo; 0 means unknown, above 100 is clamped.
pub fn battery_percent(report: &[u8]) -> Option<u8> {
    match report.get(3).copied() {
        Some(0) | None => None,
        Some(p) => Some(p.min(100)),
    }
}

/// The report another project saw twice when the keyboard left the radio
/// (`55 FC 04`, no checksum). Its meaning is not settled.
pub fn is_left_radio(report: &[u8]) -> bool {
    report.starts_with(&[0x55, 0xFC, 0x04])
}

/// The receiver's command collection: 32-byte input and output reports, no
/// feature report, no report IDs. Measured on this project's receiver.
pub fn is_receiver_command_shape(desc: &[u8]) -> bool {
    let s = kb_core::shape::report_shape(desc);
    s.input == REPORT_LEN && s.output == REPORT_LEN && s.feature == 0 && !s.has_report_ids
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
    }

    #[test]
    fn requests_are_the_two_reads_with_their_checksums() {
        let b = Request::Battery.wire();
        assert_eq!(&b[..4], &[0x00, 0x20, 0x01, 0x00]);
        assert!(b[4..32].iter().all(|&x| x == 0));
        assert_eq!(b[32], 0x21);
        let i = Request::Info.wire();
        assert_eq!(&i[..3], &[0x00, 0x02, 0x00]);
        assert_eq!(i[32], 0x02);
        assert_eq!(b.len(), WIRE_LEN);
    }

    #[test]
    fn no_write_command_can_be_built() {
        // Factory reset, keymap reset, single keys, settings, macros,
        // layers, per-key table, screen, music, lighting, clock: none of
        // them may leave kb for the receiver.
        let refused = [0x0F, 0x1F, 0x03, 0x0D, 0x07, 0x09, 0x10, 0x12, 0x14, 0x7F, 0x0B, 0x05, 0x0C];
        for r in Request::ALL {
            assert!(!refused.contains(&r.code()[0]), "{r:?}");
        }
        assert_eq!(Request::ALL.len(), 2);
    }

    #[test]
    fn replies_are_matched_by_their_echo() {
        let mut raw = vec![0u8; WIRE_LEN];
        raw[1..5].copy_from_slice(&[0x20, 0x01, 0x00, 0x5C]);
        let r = report(&raw);
        assert_eq!(r.len(), REPORT_LEN);
        assert!(answers(Request::Battery, r));
        assert!(!answers(Request::Info, r));
        assert_eq!(battery_percent(r), Some(92));
        // Without the report ID in front, the same.
        assert!(answers(Request::Battery, report(&raw[1..])));
        assert_eq!(battery_percent(&[0x20, 0x01, 0x00, 0x00]), None, "0 is unknown");
        assert_eq!(battery_percent(&[0x20, 0x01, 0x00, 0xC8]), Some(100));
        assert!(is_left_radio(&hex("55 fc 04 00")));
        assert!(!answers(Request::Battery, &[0x20]));
    }

    #[test]
    fn checksum_of_a_reply() {
        let mut r = [0u8; REPORT_LEN];
        r[..4].copy_from_slice(&[0x20, 0x01, 0x00, 0x5C]);
        r[31] = checksum(&r[..31]);
        assert_eq!(checksum_ok(&r), Some(true));
        r[31] ^= 1;
        assert_eq!(checksum_ok(&r), Some(false));
        assert_eq!(checksum_ok(&r[..10]), None);
    }

    #[test]
    fn only_the_measured_ff60_shape_fits() {
        // This project's receiver, 2026-12-12 (`kb descriptors`).
        let ff60 = hex(
            "06 60 ff 09 61 a1 01 09 62 15 00 26 ff 00 75 08 95 20 81 02 09 63 15 00 26 ff 00 75 08 95 20 91 02 c0",
        );
        let ff59 = hex(
            "06 59 ff 09 61 a1 01 09 62 15 00 26 ff 00 75 08 95 40 81 02 09 63 15 00 26 ff 00 75 08 95 40 91 02 c0",
        );
        let ff13 =
            hex("06 13 ff 09 01 a1 01 09 02 15 00 26 ff 00 75 08 95 40 81 02 09 03 15 00 26 ff 00 75 08 95 40 91 02 \
             0a 00 ff 15 00 26 ff 00 75 08 95 40 b1 02 c0");
        assert!(is_receiver_command_shape(&ff60));
        assert!(!is_receiver_command_shape(&ff59));
        assert!(!is_receiver_command_shape(&ff13));
    }
}
