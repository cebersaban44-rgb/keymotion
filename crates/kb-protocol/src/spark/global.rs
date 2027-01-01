//! Settings of the whole keyboard, all read only (group `02`).

use super::{data, frame, u16_at, CodecError, System};

/// `02 03 00`: how many profiles it has.
pub fn profile_count(reply: &[u8]) -> Result<u8, CodecError> {
    Ok(data(reply, 3, 1)?[0])
}

/// `02 03 01`: the active profile, from 0.
pub fn profile(reply: &[u8]) -> Result<u8, CodecError> {
    Ok(data(reply, 3, 1)?[0])
}

/// `02 03 03 i`: a profile's name, up to 32 bytes of UTF-8. Text a person
/// wrote: it stays on their computer. Empty when none was given.
pub fn profile_name(reply: &[u8]) -> Result<String, CodecError> {
    let bytes: Vec<u8> = data(reply, 4, 32)?.iter().copied().filter(|&b| b != 0).collect();
    Ok(String::from_utf8_lossy(&bytes).trim().to_string())
}

/// `02 04 01`: the active system.
pub fn system(reply: &[u8]) -> Result<System, CodecError> {
    System::from_byte(data(reply, 3, 1)?[0]).ok_or(CodecError::Malformed("system"))
}

/// A light area: 0 is the keys, the others are strips.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub index: u8,
    /// How many effects it has: numbers 0 to this minus one.
    pub effects: u8,
    /// Its lamps. The key area's are the key grid whatever is written here
    /// (AJAZZ's program takes 6 × 21; one keyboard says 6 × 15, K0).
    pub rows: u8,
    pub cols: u8,
}

impl Area {
    /// Parts of 15 lamps the area is read in.
    pub fn parts(self) -> u8 {
        if self.index == 0 {
            super::request::KEY_PARTS
        } else {
            (u16::from(self.rows) * u16::from(self.cols)).div_ceil(15).min(255) as u8
        }
    }
}

/// `02 08 00`: the light areas.
pub fn areas(reply: &[u8]) -> Result<Vec<Area>, CodecError> {
    let count = usize::from(data(reply, 3, 1)?[0]);
    if count > usize::from(super::request::AREAS) || 4 + 4 * count > frame::REPORT_LEN {
        return Err(CodecError::Malformed("light areas"));
    }
    let list: Vec<Area> = data(reply, 4, 4 * count)?
        .chunks_exact(4)
        .map(|a| Area { index: a[0], effects: a[1], rows: a[2], cols: a[3] })
        .collect();
    let twice = |(i, a): (usize, &Area)| list[..i].iter().any(|b| b.index == a.index);
    if list.iter().any(|a| a.index >= super::request::AREAS) || list.iter().enumerate().any(twice) {
        return Err(CodecError::Malformed("light areas"));
    }
    Ok(list)
}

/// `02 0A 00`: each key has an upper and a lower lamp, switched apart. "On"
/// is then 3 (both), 2 (upper) or 1 (lower), not just 1.
pub fn double_lamps(reply: &[u8]) -> Result<bool, CodecError> {
    Ok(data(reply, 3, 1)?[0] == 1)
}

/// `02 0B 00`: lamps under the space bar: 1, 3 or 5, sent as 0, 1 or 2.
pub fn space_lamps(reply: &[u8]) -> Result<u8, CodecError> {
    Ok(match data(reply, 3, 1)?[0] {
        1 => 3,
        2 => 5,
        _ => 1,
    })
}

/// `02 0D 01`: minutes without a key until the lights go out; 0 for never.
pub fn light_sleep(reply: &[u8]) -> Result<u16, CodecError> {
    Ok(u16_at(data(reply, 3, 2)?, 0))
}

/// `02 0E 00`: room for macros.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MacroSpace {
    pub slots: u8,
    /// Steps of all macros together.
    pub steps: u16,
}

impl MacroSpace {
    /// What AJAZZ's program takes for a keyboard too old to be asked.
    pub const UNASKED: Self = Self { slots: 16, steps: 960 };

    pub fn parse(reply: &[u8]) -> Result<Self, CodecError> {
        let d = data(reply, 3, 3)?;
        Ok(Self { slots: d[0], steps: u16_at(d, 1) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(bytes: &[u8]) -> Vec<u8> {
        frame::wire(bytes)[1..].to_vec()
    }

    #[test]
    fn settings_are_read_behind_their_request() {
        assert_eq!(profile_count(&report(&[2, 3, 0, 4, 0, 1, 2, 3])), Ok(4));
        assert_eq!(profile(&report(&[2, 3, 1, 2])), Ok(2));
        assert_eq!(system(&report(&[2, 4, 1, 1])), Ok(System::Mac));
        assert_eq!(system(&report(&[2, 4, 1, 0])), Ok(System::Windows));
        assert!(system(&report(&[2, 4, 1, 9])).is_err());
        assert_eq!(double_lamps(&report(&[2, 10, 0, 1])), Ok(true));
        assert_eq!(double_lamps(&report(&[2, 10, 0, 0])), Ok(false));
        assert_eq!([0, 1, 2, 7].map(|b| space_lamps(&report(&[2, 11, 0, b])).unwrap()), [1, 3, 5, 1]);
        assert_eq!(light_sleep(&report(&[2, 13, 1, 0x2C, 1])), Ok(300));
        assert_eq!(MacroSpace::parse(&report(&[2, 14, 0, 16, 0xC0, 3])), Ok(MacroSpace::UNASKED));
        assert!(profile(&[2, 3, 1]).is_err(), "a cut reply");
    }

    #[test]
    fn a_profile_name_is_text() {
        let mut r = report(&[2, 3, 3, 0]);
        let name = "Oyun ⌨ ";
        r[4..4 + name.len()].copy_from_slice(name.as_bytes());
        assert_eq!(profile_name(&r).unwrap(), "Oyun ⌨");
        assert_eq!(profile_name(&report(&[2, 3, 3, 1])).unwrap(), "");
        // Not UTF-8: shown as well as it goes, no panic.
        assert!(!profile_name(&report(&[2, 3, 3, 1, 0xFF, 0x41])).unwrap().is_empty());
    }

    #[test]
    fn light_areas_are_a_list() {
        let list = areas(&report(&[2, 8, 0, 2, 0, 20, 6, 15, 1, 5, 1, 38])).unwrap();
        assert_eq!(list[0], Area { index: 0, effects: 20, rows: 6, cols: 15 });
        assert_eq!(list.iter().map(|a| a.parts()).collect::<Vec<_>>(), [9, 3]);
        assert_eq!(areas(&report(&[2, 8, 0, 0])), Ok(vec![]));
        assert!(areas(&report(&[2, 8, 0, 200])).is_err());
        assert!(areas(&report(&[2, 8, 0, 1, 9, 1, 1, 1])).is_err());
        assert!(areas(&report(&[2, 8, 0, 2, 0, 20, 6, 15, 0, 5, 1, 38])).is_err(), "one area twice");
    }
}
