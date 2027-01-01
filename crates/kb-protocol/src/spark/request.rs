//! Every request this project builds, as a value: what can be asked
//! ([`Read`]) and what could be written ([`Write`]). Nothing else has a
//! constructor, so a raw packet can't be sent by mistake.

use super::info::Version;
use super::keymap::Code;
use super::light::{self, Effect, Lamp, Palette, LAMPS_PER_PART};
use super::macros::{self, MacroHead, MacroStep, STEPS_PER_PART};
use super::{frame, range, CodecError, System, CELLS, COLS, LAYERS, ROWS};

/// The profile names AJAZZ's program can list.
const MAX_PROFILES: u8 = 10;
/// Light areas: the keys (0) and up to five strips.
pub(super) const AREAS: u8 = 6;
/// Parts of the key area's lamps, 15 lamps each (126 cells, 135 lamps).
pub(super) const KEY_PARTS: u8 = 9;
/// Parts a strip may have (no keyboard is known to have more than 3).
const STRIP_PARTS: u8 = 16;
/// Macro slots: a key names one of 16 (`F500`–`F50F`).
pub(super) const MACROS: u8 = 16;
/// Parts of a macro, 15 steps each (960 steps in all).
pub(super) const MACRO_PARTS: u8 = 64;

/// A question. None of them changes anything on the keyboard; AJAZZ's own
/// program asks every one of them in normal use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Read {
    /// `01 01`: the protocol version ([`Version`]).
    Protocol,
    /// `01 02`: what it is, its firmware ([`super::info::DeviceInfo`]).
    Info,
    /// `01 03`: what it has ([`super::info::Features`]).
    Features,
    /// `02 03 00`: how many profiles.
    ProfileCount,
    /// `02 03 01`: the active profile.
    Profile,
    /// `02 03 03 i`: a profile's name.
    ProfileName(u8),
    /// `02 04 01`: the active system.
    System,
    /// `02 08 00`: the light areas.
    Areas,
    /// `02 0A 00`: whether a key has an upper and a lower lamp. From
    /// protocol 1.0.1.0.
    DoubleLamps,
    /// `02 0B 00`: how many lamps the space bar has.
    SpaceLamps,
    /// `02 0D 01`: after how many minutes the lights go out. From protocol
    /// 1.0.4.0.
    LightSleep,
    /// `02 0E 00`: macro slots and steps. From protocol 1.1.4.0.
    MacroSpace,
    /// `03 01 layer row`: the codes of one row of keys, as they are now.
    Keys { layer: u8, row: u8 },
    /// `03 05 row`: where the keys of one row are, and how wide.
    Places { row: u8 },
    /// `03 06 system<<4|layer row`: the factory's codes. From protocol
    /// 1.0.6.0.
    FactoryKeys { system: System, layer: u8, row: u8 },
    /// `04 01 row col`: a key's magnetic settings. Asked only to compare
    /// them before and after a write; never written.
    Magnetic { row: u8, col: u8 },
    /// `05 01 area 00`: the effect.
    Effect { area: u8 },
    /// `05 01 area 01`: the eight colours it chooses from.
    Palette { area: u8 },
    /// `05 01 area 02`: the colour correction.
    Correction { area: u8 },
    /// `05 03 area part`: what 15 lamps show, and which ones are painted.
    Lamps { area: u8, part: u8 },
    /// `06 01 row col`: whether a key has an advanced function (two actions
    /// by depth, opposite keys…).
    Advanced { row: u8, col: u8 },
    /// `07 01 slot`: a macro's length and how it plays.
    MacroHead { slot: u8 },
    /// `07 03 slot part`: 15 of its steps.
    MacroSteps { slot: u8, part: u8 },
}

fn parts(area: u8) -> u8 {
    if area == 0 {
        KEY_PARTS
    } else {
        STRIP_PARTS
    }
}

fn check(field: &'static str, value: u8, count: u8) -> Result<(), CodecError> {
    range(field, value.into(), 0, u32::from(count) - 1)
}

impl Read {
    /// The request's bytes, without the zeros that fill the report. The
    /// reply repeats all of them.
    pub fn bytes(self) -> Vec<u8> {
        match self {
            Self::Protocol => vec![0x01, 0x01],
            Self::Info => vec![0x01, 0x02],
            Self::Features => vec![0x01, 0x03],
            Self::ProfileCount => vec![0x02, 0x03, 0x00],
            Self::Profile => vec![0x02, 0x03, 0x01],
            Self::ProfileName(i) => vec![0x02, 0x03, 0x03, i],
            Self::System => vec![0x02, 0x04, 0x01],
            Self::Areas => vec![0x02, 0x08, 0x00],
            Self::DoubleLamps => vec![0x02, 0x0A, 0x00],
            Self::SpaceLamps => vec![0x02, 0x0B, 0x00],
            Self::LightSleep => vec![0x02, 0x0D, 0x01],
            Self::MacroSpace => vec![0x02, 0x0E, 0x00],
            Self::Keys { layer, row } => vec![0x03, 0x01, layer, row],
            Self::Places { row } => vec![0x03, 0x05, row],
            Self::FactoryKeys { system, layer, row } => vec![0x03, 0x06, system.byte() << 4 | (layer & 0x0F), row],
            Self::Magnetic { row, col } => vec![0x04, 0x01, row, col],
            Self::Effect { area } => vec![0x05, 0x01, area, 0x00],
            Self::Palette { area } => vec![0x05, 0x01, area, 0x01],
            Self::Correction { area } => vec![0x05, 0x01, area, 0x02],
            Self::Lamps { area, part } => vec![0x05, 0x03, area, part],
            Self::Advanced { row, col } => vec![0x06, 0x01, row, col],
            Self::MacroHead { slot } => vec![0x07, 0x01, slot],
            Self::MacroSteps { slot, part } => vec![0x07, 0x03, slot, part],
        }
    }

    /// Whether every argument names something a keyboard of the platform
    /// can have.
    pub fn check(self) -> Result<(), CodecError> {
        match self {
            Self::ProfileName(i) => check("profile", i, MAX_PROFILES),
            Self::Keys { layer, row } | Self::FactoryKeys { layer, row, .. } => {
                check("layer", layer, LAYERS)?;
                check("row", row, ROWS)
            }
            Self::Places { row } => check("row", row, ROWS),
            Self::Magnetic { row, col } | Self::Advanced { row, col } => {
                check("row", row, ROWS)?;
                check("column", col, COLS)
            }
            Self::Effect { area } | Self::Palette { area } | Self::Correction { area } => {
                check("light area", area, AREAS)
            }
            Self::Lamps { area, part } => {
                check("light area", area, AREAS)?;
                check("lamp part", part, parts(area))
            }
            Self::MacroHead { slot } => check("macro", slot, MACROS),
            Self::MacroSteps { slot, part } => {
                check("macro", slot, MACROS)?;
                check("macro part", part, MACRO_PARTS)
            }
            _ => Ok(()),
        }
    }

    /// The buffer to write, report ID first.
    pub fn wire(self) -> [u8; frame::WIRE_LEN] {
        frame::wire(&self.bytes())
    }

    /// The question a whole report (64 bytes) asks: only one this type
    /// builds, with its arguments in range and nothing but zeros after it.
    pub fn parse(report: &[u8]) -> Option<Self> {
        if report.len() != frame::REPORT_LEN {
            return None;
        }
        let read = match [report[0], report[1], report[2], report[3]] {
            [0x01, 0x01, ..] => Self::Protocol,
            [0x01, 0x02, ..] => Self::Info,
            [0x01, 0x03, ..] => Self::Features,
            [0x02, 0x03, 0x00, _] => Self::ProfileCount,
            [0x02, 0x03, 0x01, _] => Self::Profile,
            [0x02, 0x03, 0x03, i] => Self::ProfileName(i),
            [0x02, 0x04, 0x01, _] => Self::System,
            [0x02, 0x08, 0x00, _] => Self::Areas,
            [0x02, 0x0A, 0x00, _] => Self::DoubleLamps,
            [0x02, 0x0B, 0x00, _] => Self::SpaceLamps,
            [0x02, 0x0D, 0x01, _] => Self::LightSleep,
            [0x02, 0x0E, 0x00, _] => Self::MacroSpace,
            [0x03, 0x01, layer, row] => Self::Keys { layer, row },
            [0x03, 0x05, row, _] => Self::Places { row },
            [0x03, 0x06, set, row] => {
                Self::FactoryKeys { system: System::from_byte(set >> 4)?, layer: set & 0x0F, row }
            }
            [0x04, 0x01, row, col] => Self::Magnetic { row, col },
            [0x05, 0x01, area, 0x00] => Self::Effect { area },
            [0x05, 0x01, area, 0x01] => Self::Palette { area },
            [0x05, 0x01, area, 0x02] => Self::Correction { area },
            [0x05, 0x03, area, part] => Self::Lamps { area, part },
            [0x06, 0x01, row, col] => Self::Advanced { row, col },
            [0x07, 0x01, slot, _] => Self::MacroHead { slot },
            [0x07, 0x03, slot, part] => Self::MacroSteps { slot, part },
            _ => return None,
        };
        // The bytes it would send are the bytes that are there, all of them.
        (read.check().is_ok() && read.wire()[1..] == *report).then_some(read)
    }

    /// The oldest protocol that answers it. AJAZZ's program asks an older
    /// keyboard neither.
    pub fn since(self) -> Option<Version> {
        match self {
            Self::DoubleLamps => Some(Version([1, 0, 1, 0])),
            Self::LightSleep => Some(Version([1, 0, 4, 0])),
            Self::FactoryKeys { .. } => Some(Version([1, 0, 6, 0])),
            Self::MacroSpace => Some(Version([1, 1, 4, 0])),
            _ => None,
        }
    }

    /// It may be asked before the keyboard said what it is.
    pub fn introduces(self) -> bool {
        matches!(self, Self::Protocol | Self::Info | Self::Features)
    }

    /// Every question there is.
    pub fn all() -> Vec<Self> {
        let mut out = vec![
            Self::Protocol,
            Self::Info,
            Self::Features,
            Self::ProfileCount,
            Self::Profile,
            Self::System,
            Self::Areas,
            Self::DoubleLamps,
            Self::SpaceLamps,
            Self::LightSleep,
            Self::MacroSpace,
        ];
        out.extend((0..MAX_PROFILES).map(Self::ProfileName));
        for row in 0..ROWS {
            out.push(Self::Places { row });
            for layer in 0..LAYERS {
                out.push(Self::Keys { layer, row });
                out.extend([System::Windows, System::Mac].map(|system| Self::FactoryKeys { system, layer, row }));
            }
            for col in 0..COLS {
                out.extend([Self::Magnetic { row, col }, Self::Advanced { row, col }]);
            }
        }
        for area in 0..AREAS {
            out.extend([Self::Effect { area }, Self::Palette { area }, Self::Correction { area }]);
            out.extend((0..parts(area)).map(|part| Self::Lamps { area, part }));
        }
        for slot in 0..MACROS {
            out.push(Self::MacroHead { slot });
            out.extend((0..MACRO_PARTS).map(|part| Self::MacroSteps { slot, part }));
        }
        out
    }
}

/// A change, byte for byte as AJAZZ's program sends it. Magnetic settings
/// (`04 02`, `06 02`) have no constructor and never will: they stay in
/// AJAZZ's own tool. Nor has the live colour command (`05 05`), after which
/// a keyboard keeps the last colours (K0).
///
/// The guard for reads refuses all of them. The effect, the palette, the
/// lamps of the keys, a key of the base layer and the macros pass
/// [`super::guard::guard_write`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Write {
    /// `05 02 area 00 …`: the effect.
    Effect { area: u8, effect: Effect },
    /// `05 02 area 01 …`: the eight colours, always all of them.
    Palette { area: u8, palette: Palette },
    /// `05 04 area part …`: 15 lamps, always all of them.
    Lamps { area: u8, part: u8, lamps: [Lamp; LAMPS_PER_PART] },
    /// `03 04 layer row col code`: one key, in the active profile and system.
    Key { layer: u8, row: u8, col: u8, code: Code },
    /// `07 02 slot …`: a macro's length and how it plays.
    MacroHead { slot: u8, head: MacroHead },
    /// `07 04 slot part …`: up to 15 of its steps.
    MacroSteps { slot: u8, part: u8, steps: Vec<MacroStep> },
}

impl Write {
    /// The request's bytes, without the zeros that fill the report; an
    /// error for a value the keyboard can't have.
    pub fn bytes(&self) -> Result<Vec<u8>, CodecError> {
        Ok(match self {
            Self::Effect { area, effect } => {
                check("light area", *area, AREAS)?;
                [&[0x05, 0x02, *area, 0x00][..], &effect.bytes()].concat()
            }
            Self::Palette { area, palette } => {
                check("light area", *area, AREAS)?;
                [&[0x05, 0x02, *area, 0x01][..], &palette.bytes()].concat()
            }
            Self::Lamps { area, part, lamps } => {
                Read::Lamps { area: *area, part: *part }.check()?;
                let mut out = vec![0x05, 0x04, *area, *part];
                out.extend(lamps.iter().flat_map(|l| l.bytes()));
                out
            }
            Self::Key { layer, row, col, code } => {
                Read::Keys { layer: *layer, row: *row }.check()?;
                check("column", *col, COLS)?;
                let [lo, hi] = code.0.to_le_bytes();
                vec![0x03, 0x04, *layer, *row, *col, lo, hi]
            }
            Self::MacroHead { slot, head } => {
                check("macro", *slot, MACROS)?;
                [&[0x07, 0x02, *slot][..], &head.bytes()?].concat()
            }
            Self::MacroSteps { slot, part, steps } => {
                Read::MacroSteps { slot: *slot, part: *part }.check()?;
                range("macro steps", steps.len() as u32, 1, STEPS_PER_PART as u32)?;
                let mut out = vec![0x07, 0x04, *slot, *part];
                for step in steps {
                    out.extend(step.bytes()?);
                }
                out
            }
        })
    }

    /// The buffer to write, report ID first.
    pub fn wire(&self) -> Result<[u8; frame::WIRE_LEN], CodecError> {
        Ok(frame::wire(&self.bytes()?))
    }

    /// How much of the request its reply repeats: what names the thing
    /// written. What follows is the keyboard's word for what it holds now,
    /// which may be something else.
    pub fn head_len(&self) -> usize {
        match self {
            Self::Key { .. } => 5,
            Self::MacroHead { .. } => 3,
            _ => 4,
        }
    }

    /// The write a whole report (64 bytes) is, of those that may be sent:
    /// only one this type builds, with values the keyboard can have and
    /// nothing but zeros after it.
    pub fn parse(report: &[u8]) -> Option<Self> {
        let write = match *report.get(..4)? {
            [0x05, 0x02, area, 0x00] => Self::Effect { area, effect: Effect::as_read(report).ok()? },
            [0x05, 0x02, area, 0x01] => Self::Palette { area, palette: Palette::parse(report).ok()? },
            // The keys' only. A lamp is painted or it isn't, and behind the
            // last cell there is none.
            [0x05, 0x04, 0, part] if part < parts(0) => {
                let lamps = light::lamps(report).ok()?;
                let first = usize::from(part) * LAMPS_PER_PART;
                let fits = |(i, l): (usize, &Lamp)| match first + i {
                    at if at < CELLS => matches!(l.mark, 0 | Lamp::PAINTED),
                    _ => *l == Lamp::default(),
                };
                if !lamps.iter().enumerate().all(fits) {
                    return None;
                }
                Self::Lamps { area: 0, part, lamps }
            }
            // Never an Fn layer, never one of the keyboard's own functions.
            [0x03, 0x04, 0, row] => {
                let &[col, low, high] = report.get(4..7)? else { return None };
                let code = Code(u16::from_le_bytes([low, high]));
                if code.is_own() {
                    return None;
                }
                Self::Key { layer: 0, row, col, code }
            }
            [0x07, 0x02, slot, _] => Self::MacroHead { slot, head: MacroHead::parse(report).ok()? },
            [0x07, 0x04, slot, part] => {
                let all = macros::steps(report).ok()?;
                let used = all.iter().rposition(|s| *s != MacroStep::default()).map_or(1, |last| last + 1);
                // Nor one of its own functions in a macro.
                if all.iter().any(|s| Code(s.code).is_own()) {
                    return None;
                }
                Self::MacroSteps { slot, part, steps: all[..used].to_vec() }
            }
            _ => return None,
        };
        (write.wire().ok()?[1..] == *report).then_some(write)
    }
}

#[cfg(test)]
mod tests {
    use super::super::light::Base;
    use super::super::macros::Play;
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn requests_are_the_makers_bytes() {
        for (read, bytes) in [
            (Read::Protocol, &[1, 1][..]),
            (Read::Info, &[1, 2]),
            (Read::Features, &[1, 3]),
            (Read::ProfileCount, &[2, 3, 0]),
            (Read::Profile, &[2, 3, 1]),
            (Read::ProfileName(3), &[2, 3, 3, 3]),
            (Read::System, &[2, 4, 1]),
            (Read::Areas, &[2, 8, 0]),
            (Read::DoubleLamps, &[2, 10, 0]),
            (Read::SpaceLamps, &[2, 11, 0]),
            (Read::LightSleep, &[2, 13, 1]),
            (Read::MacroSpace, &[2, 14, 0]),
            (Read::Keys { layer: 3, row: 5 }, &[3, 1, 3, 5]),
            (Read::Places { row: 5 }, &[3, 5, 5]),
            (Read::FactoryKeys { system: System::Mac, layer: 2, row: 4 }, &[3, 6, 0x12, 4]),
            (Read::Magnetic { row: 5, col: 20 }, &[4, 1, 5, 20]),
            (Read::Effect { area: 1 }, &[5, 1, 1, 0]),
            (Read::Palette { area: 0 }, &[5, 1, 0, 1]),
            (Read::Correction { area: 0 }, &[5, 1, 0, 2]),
            (Read::Lamps { area: 0, part: 8 }, &[5, 3, 0, 8]),
            (Read::Advanced { row: 1, col: 2 }, &[6, 1, 1, 2]),
            (Read::MacroHead { slot: 15 }, &[7, 1, 15]),
            (Read::MacroSteps { slot: 1, part: 63 }, &[7, 3, 1, 63]),
        ] {
            assert_eq!(read.bytes(), bytes, "{read:?}");
        }
    }

    #[test]
    fn every_question_is_read_back_from_its_bytes() {
        let all = Read::all();
        assert_eq!(all.iter().collect::<HashSet<_>>().len(), all.len(), "each once");
        for r in &all {
            r.check().unwrap();
            assert_eq!(Read::parse(&r.wire()[1..]), Some(*r));
        }
        // One byte behind it, wherever: not that question any more.
        for r in [Read::Protocol, Read::Profile, Read::Places { row: 1 }, Read::Keys { layer: 0, row: 1 }] {
            for at in r.bytes().len()..64 {
                let mut report = r.wire()[1..].to_vec();
                report[at] = 1;
                assert_ne!(Read::parse(&report), Some(r), "{r:?} with byte {at}");
            }
        }
        assert_eq!(Read::parse(&[1, 1]), None, "a cut report");
    }

    #[test]
    fn arguments_stay_in_the_keyboard() {
        for bad in [
            Read::Keys { layer: 4, row: 0 },
            Read::Keys { layer: 0, row: 6 },
            Read::FactoryKeys { system: System::Windows, layer: 4, row: 0 },
            Read::Places { row: 6 },
            Read::Magnetic { row: 0, col: 21 },
            Read::Lamps { area: 0, part: 9 },
            Read::Effect { area: 6 },
            Read::MacroHead { slot: 16 },
            Read::MacroSteps { slot: 0, part: 64 },
            Read::ProfileName(10),
        ] {
            assert!(bad.check().is_err(), "{bad:?}");
            assert_eq!(Read::parse(&bad.wire()[1..]), None, "{bad:?}");
        }
    }

    #[test]
    fn writes_are_the_makers_bytes() {
        let base = Base { on: 3, effect: 7, brightness: 80, speed: 40, direction: 1, colour: 2 };
        assert_eq!(
            Write::Effect { area: 0, effect: Effect::chosen(base).unwrap() }.bytes().unwrap(),
            [5, 2, 0, 0, 3, 7, 80, 40, 1, 2]
        );

        let mut palette = Palette::default();
        palette.0[1] = super::super::light::Swatch { rgb: [0x11, 0x22, 0x33], h: 0x44 };
        let bytes = Write::Palette { area: 1, palette }.bytes().unwrap();
        assert_eq!((bytes.len(), &bytes[..4], &bytes[8..12]), (36, &[5, 2, 1, 1][..], &[0x33, 0x22, 0x11, 0x44][..]));

        let mut lamps = [Lamp::default(); LAMPS_PER_PART];
        lamps[14] = Lamp { rgb: [1, 2, 3], mark: 0xFF };
        let bytes = Write::Lamps { area: 0, part: 8, lamps }.bytes().unwrap();
        assert_eq!((bytes.len(), &bytes[..4], &bytes[60..]), (64, &[5, 4, 0, 8][..], &[3, 2, 1, 0xFF][..]));

        let key = Write::Key { layer: 1, row: 2, col: 3, code: Code(0x1807) };
        assert_eq!(key.bytes().unwrap(), [3, 4, 1, 2, 3, 0x07, 0x18]);

        let head = MacroHead { valid: 1, steps: 17, repeat: 300, play: Play::Times(0).byte() };
        assert_eq!(Write::MacroHead { slot: 4, head }.bytes().unwrap(), [7, 2, 4, 1, 17, 0, 0x2C, 1, 0]);

        let steps = vec![MacroStep { down: true, delay_ms: 0x1234, code: 0x0029 }];
        let bytes = Write::MacroSteps { slot: 4, part: 1, steps }.bytes().unwrap();
        assert_eq!(bytes, [7, 4, 4, 1, 0x29, 0x00, 0x34, 0x92]);
    }

    #[test]
    fn a_write_is_read_back_from_its_bytes() {
        let base = Base { on: 1, effect: 4, brightness: 80, speed: 0, direction: 1, colour: 7 };
        let effect = Effect::chosen(base).unwrap();
        let mut palette = Palette::default();
        palette.0[7] = super::super::light::Swatch { rgb: [1, 2, 3], h: 4 };
        for w in [
            Write::Effect { area: 0, effect },
            Write::Palette { area: 1, palette },
            Write::Key { layer: 0, row: 5, col: 20, code: Code(0x1106) },
            Write::MacroHead { slot: 15, head: MacroHead { valid: 1, steps: 17, repeat: 1, play: 0 } },
        ] {
            let wire = w.wire().unwrap();
            assert_eq!(Write::parse(&wire[1..]).as_ref(), Some(&w));
            let used = w.bytes().unwrap().len();
            for at in 1 + used..frame::WIRE_LEN {
                let mut more = wire;
                more[at] = 1;
                assert_eq!(Write::parse(&more[1..]), None, "a byte behind it, at {at}");
            }
            assert_eq!(Write::parse(&wire), None, "with its report ID");
        }
        // The colour correction isn't written, nor is anything else.
        assert_eq!(Write::parse(&frame::wire(&[5, 2, 0, 2, 50, 50, 50])[1..]), None);
        // No Fn layer, no Fn, factory reset or calibration on a key.
        for (layer, code) in [(1, 0x04), (3, 0x04), (0, 0xF101), (0, 0xF200), (0, 0xF203), (0, 0xF406)] {
            let key = Write::Key { layer, row: 1, col: 1, code: Code(code) };
            assert_eq!(Write::parse(&key.wire().unwrap()[1..]), None, "layer {layer}, {code:04X}");
        }
        // Steps fill the packet: one of 15 and one of 2.
        let step = |code| MacroStep { down: true, delay_ms: 10, code };
        for count in [2, 15] {
            let w = Write::MacroSteps { slot: 1, part: 63, steps: vec![step(4); count] };
            assert_eq!(Write::parse(&w.wire().unwrap()[1..]), Some(w));
        }
        let reset = Write::MacroSteps { slot: 1, part: 0, steps: vec![step(4), step(0xF200)] };
        assert_eq!(Write::parse(&reset.wire().unwrap()[1..]), None);
        // Lamps are painted or not, on the keys alone, and there are 126.
        let lamps = |area, part, at: usize, mark| {
            let mut lamps = [Lamp::default(); LAMPS_PER_PART];
            lamps[at] = Lamp { rgb: [1, 2, 3], mark };
            Write::Lamps { area, part, lamps }
        };
        for good in [lamps(0, 0, 14, 0xFF), lamps(0, 3, 0, 0), lamps(0, 8, 5, 0xFF)] {
            assert_eq!(Write::parse(&good.wire().unwrap()[1..]), Some(good));
        }
        for bad in [lamps(1, 0, 0, 0xFF), lamps(0, 0, 0, 0xF0), lamps(0, 8, 6, 0xFF), lamps(0, 8, 6, 0)] {
            assert_eq!(Write::parse(&bad.wire().unwrap()[1..]), None, "{bad:?}");
        }
    }

    #[test]
    fn a_write_outside_the_keyboard_has_no_bytes() {
        let base = Base { on: 1, effect: 0, brightness: 50, speed: 50, direction: 0, colour: 0 };
        assert!(Write::Effect { area: 6, effect: Effect::chosen(base).unwrap() }.bytes().is_err());
        assert!(Write::Key { layer: 0, row: 0, col: 21, code: Code(4) }.bytes().is_err());
        assert!(Write::Lamps { area: 0, part: 9, lamps: [Lamp::default(); 15] }.bytes().is_err());
        assert!(Write::MacroSteps { slot: 0, part: 0, steps: vec![] }.bytes().is_err());
        let step = MacroStep { down: true, delay_ms: 1, code: 4 };
        assert!(Write::MacroSteps { slot: 0, part: 0, steps: vec![step; 16] }.bytes().is_err());
    }
}
