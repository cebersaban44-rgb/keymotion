//! What the keyboard says about itself: `01 01`, `01 02`, `01 03`.

use super::{data, frame, CodecError};
use std::fmt;

/// The protocol version, four numbers (`01 01`, bytes 2–5). Newer questions
/// ask for a minimum ([`super::Read::since`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(pub [u8; 4]);

impl Version {
    pub fn parse(reply: &[u8]) -> Result<Self, CodecError> {
        let d = data(reply, 2, 4)?;
        Ok(Self([d[0], d[1], d[2], d[3]]))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c, d] = self.0;
        write!(f, "{a}.{b}.{c}.{d}")
    }
}

/// What kind of device answers. The platform makes mice, gamepads and
/// headsets too, under the same USB vendor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Keyboard,
    Mouse,
    Gamepad,
    Headset,
    Other(u8),
}

/// The reply to `01 02`, without the serial number it carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    pub kind: Kind,
    pub sub_kind: u8,
    /// Big-endian, unlike everything else.
    pub board: u32,
    pub firmware: Version,
    pub board_version: Version,
    /// Byte 16 is `FF`: the bootloader answers, not the keyboard's program.
    /// AJAZZ's program asks nothing more then, and neither do we.
    pub bootloader: bool,
    /// When the firmware was built, as the keyboard writes it.
    pub built: String,
}

impl DeviceInfo {
    /// Parses a report whose serial number is blanked
    /// ([`frame::blank_serial`]); one that still has it is an error, so that
    /// nobody forgets.
    pub fn parse(reply: &[u8]) -> Result<Self, CodecError> {
        let d = data(reply, 0, frame::REPORT_LEN)?;
        if d[frame::SERIAL].iter().any(|&b| b != 0) {
            return Err(CodecError::Invalid("device information: its serial number was not blanked"));
        }
        Ok(Self {
            kind: match d[2] {
                1 => Kind::Keyboard,
                2 => Kind::Mouse,
                3 => Kind::Gamepad,
                4 => Kind::Headset,
                other => Kind::Other(other),
            },
            sub_kind: d[3],
            board: u32::from_be_bytes([d[4], d[5], d[6], d[7]]),
            firmware: Version([d[8], d[9], d[10], d[11]]),
            board_version: Version([d[12], d[13], d[14], d[15]]),
            bootloader: d[16] == 0xFF,
            built: d[29..41].iter().filter(|b| b.is_ascii_graphic()).map(|&b| char::from(b)).collect(),
        })
    }
}

/// The reply to `01 03`: four sets of bits, kept as they came.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Features {
    /// 1 mechanical, 2 magnetic, 4 optical, 8 inductive, 16 magnetic in
    /// three axes.
    pub switches: u8,
    /// 1 USB, 2 receiver, 4 Bluetooth.
    pub links: u8,
    /// 1 key lights, 2 knob.
    pub basics: u8,
    /// 1 small screen, 2 full screen, 4 vibration, 8 sound, 16 voice, 32
    /// gamepad, 64 dot-matrix screen.
    pub extras: u8,
}

impl Features {
    pub fn parse(reply: &[u8]) -> Result<Self, CodecError> {
        let d = data(reply, 2, 4)?;
        Ok(Self { switches: d[0], links: d[1], basics: d[2], extras: d[3] })
    }

    /// Its keys measure how far they are pressed: they have settings of
    /// their own, which this app never changes.
    pub fn magnetic(self) -> bool {
        self.switches & (2 | 16) != 0
    }

    pub fn lights(self) -> bool {
        self.basics & 1 != 0
    }

    pub fn knob(self) -> bool {
        self.basics & 2 != 0
    }

    pub fn screen(self) -> bool {
        self.extras & (1 | 2 | 64) != 0
    }

    /// It runs on a battery at times.
    pub fn wireless(self) -> bool {
        self.links & (2 | 4) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(bytes: &[u8]) -> Vec<u8> {
        frame::wire(bytes)[1..].to_vec()
    }

    #[test]
    fn versions_compare_as_numbers() {
        let v = Version::parse(&report(&[1, 1, 1, 0, 6, 0])).unwrap();
        assert_eq!(v.to_string(), "1.0.6.0");
        assert!(v > Version([1, 0, 5, 200]) && v < Version([1, 1, 0, 0]) && v < Version([1, 0, 10, 0]));
        assert!(Version::parse(&[1, 1, 1]).is_err());
    }

    fn info() -> Vec<u8> {
        let mut r = report(&[1, 2, 1, 9, 0x00, 0x38, 0x00, 0x01, 1, 2, 3, 4, 1, 0, 0, 7, 0]);
        r[29..41].copy_from_slice(b"202612151204");
        r
    }

    #[test]
    fn the_keyboard_introduces_itself() {
        let i = DeviceInfo::parse(&info()).unwrap();
        assert_eq!((i.kind, i.sub_kind, i.board), (Kind::Keyboard, 9, 0x0038_0001));
        assert_eq!((i.firmware, i.board_version), (Version([1, 2, 3, 4]), Version([1, 0, 0, 7])));
        assert_eq!((i.bootloader, i.built.as_str()), (false, "202612151204"));
        for (byte, kind) in [(2, Kind::Mouse), (3, Kind::Gamepad), (4, Kind::Headset), (0, Kind::Other(0))] {
            let mut r = info();
            r[2] = byte;
            assert_eq!(DeviceInfo::parse(&r).unwrap().kind, kind);
        }
        let mut boot = info();
        boot[16] = 0xFF;
        assert!(DeviceInfo::parse(&boot).unwrap().bootloader);
    }

    #[test]
    fn a_serial_number_is_never_parsed() {
        for at in frame::SERIAL {
            let mut r = info();
            r[at] = 0x34;
            assert!(DeviceInfo::parse(&r).is_err(), "byte {at}");
            frame::blank_serial(&mut r);
            assert_eq!(DeviceInfo::parse(&r).unwrap(), DeviceInfo::parse(&info()).unwrap());
        }
    }

    #[test]
    fn features_are_bits() {
        let f = Features::parse(&report(&[1, 3, 2, 1, 3, 0])).unwrap();
        assert!(f.magnetic() && f.lights() && f.knob() && !f.screen() && !f.wireless());
        let f = Features::parse(&report(&[1, 3, 1, 7, 1, 64])).unwrap();
        assert!(!f.magnetic() && f.lights() && !f.knob() && f.screen() && f.wireless());
    }
}
