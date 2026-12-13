//! The 2.4 GHz receiver's command channel (`0C45:FEFE`, "AJAZZ AK980 PRO
//! 2.4G", interface `MI_03`, usage page `FF60`), as pure functions over
//! bytes.
//!
//! Every fact below carries its evidence level (K0 someone else's claim,
//! K1 the vendor's own files, K3 our read measurement, K4 our verified
//! write; `donanim-dogrulama.md`, 2026-12-12):
//!
//! * Reports are 32 bytes in and out, no report ID, no feature report
//!   (K3, the receiver's descriptor). Windows buffers carry a zero report ID
//!   in front, so a request is 33 bytes ([`WIRE_LEN`]).
//! * A request is `CMD LEN 00`, then `LEN` payload bytes, zeros, and the
//!   byte sum of the 32 bytes before it at buffer offset 32 (K3: the two
//!   reads below were answered; K0 for the payload of writes).
//! * The reply echoes `CMD LEN` (K3). It is the keyboard that answers, not
//!   the receiver: with the keyboard on the cable or on Bluetooth nothing
//!   comes back, and the first request after a pause is sometimes lost, so
//!   a request is sent once more when nothing answers in time (K3).
//! * `02 00` asks who is behind the receiver: the keyboard's wired ids and
//!   firmware come back at bytes 7–12, little-endian (`45 0C 09 80 06 01` =
//!   `0C45:8009`, firmware 1.06; K3).
//! * `20 01` asks the battery level: the percentage at byte 3 (K3, matched
//!   the keyboard's screen at 100 %). Whether byte 2 tells charging is
//!   still open (it read 0 with a full battery on the charger).
//! * When the keyboard joins the radio, the receiver's `FFFF` collection
//!   (`MI_02`, report 05) sends `05 A6 FF 01` ([`is_connect_notice`]; K3).
//!   Nothing comes when it leaves.
//! * Writes: the clock (`0C 10`) and the lighting effect (`05 10`) carry
//!   the same 16 bytes as the cable's `04 28` and `04 13` packets, the
//!   `AA 55` trailer at payload bytes 14–15 (K0, Extrautior's PR #242;
//!   the second command byte is the payload length, as `1C` = 28 for the
//!   pages that PR describes). Until a write is verified on our keyboard
//!   (K4), the feature registry keeps it off over the receiver.
//!
//! Nothing else can be built here: reset commands (`0F`, `1F`, `50`, `51`),
//! pairing, mode changes and the receiver's own update path have no
//! constructor, and [`guard`] refuses any frame that is not one of the four
//! commands with the values its encoder produces.

use crate::sonix::{self, ClockTime, EffectSettings, Invalid};

/// Bytes of one report without the report ID.
pub const REPORT_LEN: usize = 32;

/// Bytes of one report as Windows passes it: the zero report ID first.
pub const WIRE_LEN: usize = REPORT_LEN + 1;

/// Where the checksum sits in a Windows buffer.
const CHECKSUM_AT: usize = REPORT_LEN;

/// Payload bytes of a write (its second command byte, `0x10`).
pub const WRITE_PAYLOAD: usize = 16;

/// First payload byte in a Windows buffer (after the ID and `CMD LEN 00`).
const PAYLOAD_AT: usize = 4;

/// The `AA 55` trailer of a write, at payload bytes 14–15.
const TRAILER_AT: usize = PAYLOAD_AT + WRITE_PAYLOAD - 2;

/// The report the receiver's `FFFF` collection sends when the keyboard
/// joins the radio (report ID 05 first).
const CONNECT_NOTICE: [u8; 4] = [0x05, 0xA6, 0xFF, 0x01];

/// The commands the app may send to the receiver. Nothing else exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Command {
    /// `02 00`: who is behind the receiver (reads).
    Info,
    /// `20 01`: battery level (reads).
    Battery,
    /// `0C 10`: set the keyboard clock (writes).
    Clock,
    /// `05 10`: store a built-in lighting effect (writes).
    Effect,
}

impl Command {
    pub const ALL: [Command; 4] = [Command::Info, Command::Battery, Command::Clock, Command::Effect];

    /// The command and length bytes.
    pub const fn code(self) -> [u8; 2] {
        match self {
            Command::Info => [0x02, 0x00],
            Command::Battery => [0x20, 0x01],
            Command::Clock => [0x0C, 0x10],
            Command::Effect => [0x05, 0x10],
        }
    }

    /// Whether it changes something on the keyboard.
    pub const fn writes(self) -> bool {
        matches!(self, Command::Clock | Command::Effect)
    }

    fn from_code(code: [u8; 2]) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.code() == code)
    }
}

/// One request, with what it carries. Frames come only from here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    Info,
    Battery,
    Clock(ClockTime),
    Effect(EffectSettings),
}

impl Request {
    pub fn command(&self) -> Command {
        match self {
            Request::Info => Command::Info,
            Request::Battery => Command::Battery,
            Request::Clock(_) => Command::Clock,
            Request::Effect(_) => Command::Effect,
        }
    }

    /// The Windows buffer to send: report ID 0, `CMD LEN 00`, the payload,
    /// zeros, the checksum. Refused for values the cable's encoders refuse.
    pub fn frame(&self) -> Result<[u8; WIRE_LEN], Invalid> {
        let mut w = [0u8; WIRE_LEN];
        w[1..3].copy_from_slice(&self.command().code());
        match self {
            Request::Info | Request::Battery => {}
            Request::Clock(t) => {
                // The cable's packet keeps its trailer at bytes 62–63; over
                // the receiver the payload is 16 bytes and ends with it.
                let p = sonix::clock_data(t)?;
                w[PAYLOAD_AT..TRAILER_AT].copy_from_slice(&p[..WRITE_PAYLOAD - 2]);
                w[TRAILER_AT..TRAILER_AT + 2].copy_from_slice(&sonix::TRAILER);
            }
            Request::Effect(s) => {
                let p = sonix::lighting_data(s)?;
                w[PAYLOAD_AT..PAYLOAD_AT + WRITE_PAYLOAD].copy_from_slice(&p[..WRITE_PAYLOAD]);
            }
        }
        w[CHECKSUM_AT] = checksum(&w[..CHECKSUM_AT]);
        Ok(w)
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

/// Whether `report` (no report ID) answers `command`: it starts with the
/// command's two bytes.
pub fn answers(command: Command, report: &[u8]) -> bool {
    report.len() >= 2 && report[..2] == command.code()
}

/// Whether the last byte of a full report is the sum of the others, the way
/// requests are built. `None` for a short report.
pub fn checksum_ok(report: &[u8]) -> Option<bool> {
    (report.len() == REPORT_LEN).then(|| checksum(&report[..REPORT_LEN - 1]) == report[REPORT_LEN - 1])
}

/// The battery level from a battery reply: the byte after the echo; 0 means
/// unknown, above 100 is clamped.
pub fn battery_percent(report: &[u8]) -> Option<u8> {
    match report.get(3).copied() {
        Some(0) | None => None,
        Some(p) => Some(p.min(100)),
    }
}

/// Who is behind the receiver, from an info reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Identity {
    /// The keyboard's wired USB ids (`0C45:8009` for the AK980 PRO).
    pub vid: u16,
    pub pid: u16,
    /// Its firmware, as `bcdDevice` on the cable (`0x0106`).
    pub firmware: u16,
}

/// The identity in an info reply (`02 00`), if it carries one.
pub fn identity(report: &[u8]) -> Option<Identity> {
    if !answers(Command::Info, report) || report.len() < 13 {
        return None;
    }
    let le = |at: usize| u16::from_le_bytes([report[at], report[at + 1]]);
    let id = Identity { vid: le(7), pid: le(9), firmware: le(11) };
    (id.vid != 0 && id.vid != 0xFFFF && id.pid != 0 && id.pid != 0xFFFF).then_some(id)
}

/// Whether `raw`, read from the receiver's `FFFF` collection, is the notice
/// that the keyboard joined the radio.
pub fn is_connect_notice(raw: &[u8]) -> bool {
    raw.starts_with(&CONNECT_NOTICE)
}

/// Why a frame may not reach the receiver.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Blocked {
    #[error("receiver frame is {0} bytes; expected {WIRE_LEN} with report ID 0")]
    Length(usize),
    #[error("receiver command {0:02X} {1:02X} is not on the allowlist")]
    Command(u8, u8),
    #[error("receiver frame carries values its encoder never produces")]
    Values,
    #[error("receiver frame checksum is wrong")]
    Checksum,
    #[error("frame contains a bootloader/firmware-update sequence")]
    BootloaderMagic,
}

/// Last line of defence before bytes reach the receiver: one of the four
/// commands, with exactly the values its encoder produces, a right
/// checksum, and no firmware-update sequence anywhere.
pub fn guard(wire: &[u8]) -> Result<(), Blocked> {
    if wire.len() != WIRE_LEN || wire[0] != 0 {
        return Err(Blocked::Length(wire.len()));
    }
    if sonix::BOOTLOADER_MAGIC.iter().any(|m| wire.windows(m.len()).any(|w| w == *m)) {
        return Err(Blocked::BootloaderMagic);
    }
    let command = Command::from_code([wire[1], wire[2]]).ok_or(Blocked::Command(wire[1], wire[2]))?;
    if checksum(&wire[..CHECKSUM_AT]) != wire[CHECKSUM_AT] {
        return Err(Blocked::Checksum);
    }
    let zero = |r: std::ops::Range<usize>| wire[r].iter().all(|&b| b == 0);
    let trailer = wire[TRAILER_AT..TRAILER_AT + 2] == sonix::TRAILER;
    let ok = wire[3] == 0
        && match command {
            Command::Info | Command::Battery => zero(PAYLOAD_AT..CHECKSUM_AT),
            Command::Clock => {
                let (mo, d, h, mi, s, dow) = (wire[8], wire[9], wire[10], wire[11], wire[12], wire[14]);
                wire[4..7] == [0x00, 0x01, 0x5A]
                    && (1..=12).contains(&mo)
                    && (1..=31).contains(&d)
                    && h < 24
                    && mi < 60
                    && s < 60
                    && dow < 7
                    && wire[13] == 0
                    && zero(15..TRAILER_AT)
                    && trailer
                    && zero(TRAILER_AT + 2..CHECKSUM_AT)
            }
            Command::Effect => effect_ok(wire) && trailer && zero(TRAILER_AT + 2..CHECKSUM_AT),
        };
    if ok {
        Ok(())
    } else {
        Err(Blocked::Values)
    }
}

/// An effect payload the cable's encoder could have made: a known mode, a
/// rainbow flag, levels 0–5, a direction code 0–3, zeros elsewhere ("off"
/// is zeros only).
fn effect_ok(w: &[u8]) -> bool {
    let p = &w[PAYLOAD_AT..TRAILER_AT];
    let Some(fx) = sonix::effect(p[0]) else { return false };
    if fx.id == 0 {
        return p.iter().all(|&b| b == 0);
    }
    p[4..8].iter().all(|&b| b == 0)
        && p[8] <= 1
        && p[9] <= sonix::MAX_LEVEL
        && p[10] <= sonix::MAX_LEVEL
        && p[11] <= 3
        && p[12..14].iter().all(|&b| b == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
    }

    fn clock() -> ClockTime {
        ClockTime { year: 2026, month: 12, day: 13, hour: 12, minute: 34, second: 56, weekday: 0 }
    }

    #[test]
    fn the_two_reads_are_the_measured_requests() {
        // As sent on 2026-12-12 and answered (K3).
        let b = Request::Battery.frame().unwrap();
        assert_eq!(&b[..4], &[0x00, 0x20, 0x01, 0x00]);
        assert!(b[4..32].iter().all(|&x| x == 0));
        assert_eq!(b[32], 0x21);
        let i = Request::Info.frame().unwrap();
        assert_eq!(&i[..3], &[0x00, 0x02, 0x00]);
        assert_eq!(i[32], 0x02);
        assert_eq!((b.len(), i.len()), (WIRE_LEN, WIRE_LEN));
        assert_eq!(guard(&b), Ok(()));
        assert_eq!(guard(&i), Ok(()));
    }

    #[test]
    fn the_clock_frame_carries_the_cable_packet_in_16_bytes() {
        let w = Request::Clock(clock()).frame().unwrap();
        assert_eq!(&w[..4], &[0x00, 0x0C, 0x10, 0x00]);
        // `00 SLOT 5A YY MM DD hh mm ss 00 DOW 00 00 00 AA 55`, as on the cable.
        assert_eq!(&w[4..20], &[0x00, 0x01, 0x5A, 26, 12, 13, 12, 34, 56, 0x00, 0x00, 0x00, 0x00, 0x00, 0xAA, 0x55]);
        assert!(w[20..32].iter().all(|&x| x == 0));
        assert_eq!(w[32], checksum(&w[..32]));
        assert_eq!(guard(&w), Ok(()));
        // Same bytes as the cable's packet, up to its trailer.
        let cable = sonix::clock_data(&clock()).unwrap();
        assert_eq!(&w[4..18], &cable[..14]);
        assert!(Request::Clock(ClockTime { month: 13, ..clock() }).frame().is_err());
    }

    #[test]
    fn the_effect_frame_carries_the_cable_packet() {
        let s = EffectSettings {
            mode: 7,
            color: [0x12, 0x34, 0x56],
            rainbow: false,
            brightness: 4,
            speed: 2,
            direction: 0,
        };
        let w = Request::Effect(s).frame().unwrap();
        assert_eq!(&w[..4], &[0x00, 0x05, 0x10, 0x00]);
        assert_eq!(&w[4..20], &sonix::lighting_data(&s).unwrap()[..16]);
        assert_eq!((w[4], w[13], w[14]), (7, 4, 2), "mode at report byte 3, brightness at 12 (PR #242's offsets)");
        assert_eq!(&w[18..20], &[0xAA, 0x55]);
        assert_eq!(guard(&w), Ok(()));
        let off = Request::Effect(EffectSettings { mode: 0, ..EffectSettings::factory() }).frame().unwrap();
        assert!(off[4..18].iter().all(|&x| x == 0));
        assert_eq!(guard(&off), Ok(()));
        assert!(Request::Effect(EffectSettings { brightness: 6, ..s }).frame().is_err());
        assert!(Request::Effect(EffectSettings { mode: 0x80, ..s }).frame().is_err(), "no per-key mode here");
    }

    #[test]
    fn nothing_else_can_be_built_or_sent() {
        // Factory reset, keymap reset, the ISP/bootloader entries, single
        // keys, layers, per-key tables, macros, settings, music: none of
        // them is a command here.
        let refused = [0x0F, 0x1F, 0x50, 0x51, 0x03, 0x0D, 0x10, 0x12, 0x14, 0x09, 0x07, 0x0B, 0x7F];
        for c in Command::ALL {
            assert!(!refused.contains(&c.code()[0]), "{c:?}");
        }
        assert_eq!(Command::ALL.len(), 4);
        for op in refused {
            for len in [0x00, 0x01, 0x04, 0x10, 0x1C] {
                let mut w = [0u8; WIRE_LEN];
                w[1] = op;
                w[2] = len;
                w[32] = checksum(&w[..32]);
                assert_eq!(guard(&w), Err(Blocked::Command(op, len)), "{op:02X} {len:02X}");
            }
        }
    }

    #[test]
    fn the_guard_checks_every_value() {
        let resum = |mut w: [u8; WIRE_LEN], at: usize, v: u8| {
            w[at] = v;
            w[32] = checksum(&w[..32]);
            w
        };
        let battery = Request::Battery.frame().unwrap();
        assert_eq!(guard(&resum(battery, 5, 1)), Err(Blocked::Values), "reads carry nothing");
        assert_eq!(guard(&resum(battery, 3, 1)), Err(Blocked::Values));
        let mut bad = battery;
        bad[32] ^= 1;
        assert_eq!(guard(&bad), Err(Blocked::Checksum));
        assert_eq!(guard(&battery[..32]), Err(Blocked::Length(32)));
        let mut id = battery;
        id[0] = 5;
        assert_eq!(guard(&id), Err(Blocked::Length(33)));

        let c = Request::Clock(clock()).frame().unwrap();
        for (at, v) in [
            (5, 2),
            (6, 0),
            (8, 0),
            (8, 13),
            (9, 0),
            (10, 24),
            (11, 60),
            (12, 60),
            (14, 7),
            (13, 1),
            (16, 1),
            (18, 0),
            (25, 1),
        ] {
            assert_eq!(guard(&resum(c, at, v)), Err(Blocked::Values), "clock byte {at} = {v}");
        }
        let s = EffectSettings { mode: 11, color: [1, 2, 3], rainbow: true, brightness: 5, speed: 3, direction: 1 };
        let e = Request::Effect(s).frame().unwrap();
        for (at, v) in [(4, 0x80), (4, 20), (8, 1), (12, 2), (13, 6), (14, 6), (15, 4), (16, 1), (19, 0), (20, 1)] {
            assert_eq!(guard(&resum(e, at, v)), Err(Blocked::Values), "effect byte {at} = {v}");
        }
    }

    #[test]
    fn no_frame_carries_a_bootloader_sequence() {
        for magic in sonix::BOOTLOADER_MAGIC {
            let mut w = [0u8; WIRE_LEN];
            w[1..3].copy_from_slice(&Command::Battery.code());
            w[10..10 + magic.len()].copy_from_slice(magic);
            w[32] = checksum(&w[..32]);
            assert_eq!(guard(&w), Err(Blocked::BootloaderMagic));
        }
        // An effect whose colour is AA 55 is nudged, as on the cable.
        for mode in [1, 5, 7] {
            let s = EffectSettings {
                mode,
                color: [0xAA, 0x55, 0xA5],
                rainbow: false,
                brightness: 5,
                speed: 3,
                direction: 0,
            };
            assert_eq!(guard(&Request::Effect(s).frame().unwrap()), Ok(()));
        }
    }

    #[test]
    fn replies_are_read_as_measured() {
        // The info reply of 2026-12-12 (K3): AK980 PRO, firmware 1.06.
        let mut info = hex("02 00 00 40 30 00 00 45 0C 09 80 06 01 FF FF 00");
        info.resize(REPORT_LEN, 0);
        info[31] = 0x51;
        assert_eq!(checksum_ok(&info), Some(true));
        assert_eq!(identity(&info), Some(Identity { vid: 0x0C45, pid: 0x8009, firmware: 0x0106 }));
        assert!(answers(Command::Info, &info) && !answers(Command::Battery, &info));
        let mut raw = vec![0u8];
        raw.extend_from_slice(&info);
        assert_eq!(report(&raw), &info[..]);
        assert_eq!(identity(&hex("02 00 00 00 00 00 00 FF FF FF FF 00 00")), None, "no ids");
        assert_eq!(identity(&hex("20 01 00 64 00 00 00 45 0C 09 80 06 01")), None, "not an info reply");

        // The battery reply: 100 %.
        let mut bat = hex("20 01 00 64");
        bat.resize(REPORT_LEN, 0);
        bat[31] = 0x85;
        assert_eq!(checksum_ok(&bat), Some(true));
        assert_eq!(battery_percent(&bat), Some(100));
        assert_eq!(battery_percent(&hex("20 01 00 00")), None, "0 is unknown");
        assert_eq!(battery_percent(&hex("20 01 00 C8")), Some(100));
        assert_eq!(checksum_ok(&bat[..10]), None);

        // The FFFF notice when the keyboard joins the radio.
        assert!(is_connect_notice(&hex("05 A6 FF 01")));
        assert!(!is_connect_notice(&hex("05 A6 FF 00")));
        assert!(!is_connect_notice(&hex("55 FC 04")));
    }
}
