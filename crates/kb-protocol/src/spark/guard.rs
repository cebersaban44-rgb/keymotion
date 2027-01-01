//! The last line of defence before bytes reach a keyboard of this platform.
//!
//! A command here is one digit away from another: `01 02` asks who it is,
//! `02 01` with zeros after it erases everything. And a third byte of zero
//! means "read" in one command and "do it" in the next. So [`guard`] looks
//! at the whole packet: it lets through only the exact bytes of a question
//! in [`Read`], all 65 of them, and never a command of [`never`], even if a
//! later list allowed one by mistake.
//!
//! Before the keyboard has said that it is one, only the three questions
//! that ask it pass ([`Known`]): the platform makes mice too, and a
//! keyboard in its bootloader answers the first of them. Afterwards a
//! question passes only if the keyboard's protocol is new enough for it.
//!
//! Writes have a door of their own, [`guard_write`]: two commands of
//! [`Write`] pass it, whole packets again, and only with values this very
//! keyboard said it has ([`Room`]).

use super::global::Area;
use super::info::{DeviceInfo, Kind, Version};
use super::{frame, Read, Write};

/// What the keyboard has said about itself so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Known(Option<Version>);

/// Why nothing more is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Stop {
    #[error("the device says it is not a keyboard ({0:?})")]
    NotAKeyboard(Kind),
    #[error("the keyboard is in its bootloader (an update was not finished)")]
    Bootloader,
}

impl Known {
    /// Nothing yet.
    pub const NOTHING: Self = Self(None);

    /// A running keyboard with this protocol; for anything else, why not.
    pub fn keyboard(protocol: Version, info: &DeviceInfo) -> Result<Self, Stop> {
        if info.bootloader {
            Err(Stop::Bootloader)
        } else if info.kind != Kind::Keyboard {
            Err(Stop::NotAKeyboard(info.kind))
        } else {
            Ok(Self(Some(protocol)))
        }
    }

    /// The protocol of the keyboard, once it is known to be one.
    pub fn protocol(self) -> Option<Version> {
        self.0
    }

    /// Whether `read` may be asked now.
    pub fn allows(self, read: Read) -> Result<(), Blocked> {
        match (self.0, read.since()) {
            _ if read.introduces() => Ok(()),
            (None, _) => Err(Blocked::TooEarly),
            (Some(has), Some(needs)) if has < needs => Err(Blocked::TooOld { has, needs }),
            _ => Ok(()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Blocked {
    #[error("packet is {0} bytes; this keyboard takes exactly {expected}", expected = frame::WIRE_LEN)]
    Length(usize),
    #[error("report ID 0x{0:02X}; the keyboard uses none (00)")]
    ReportId(u8),
    #[error("command {group:02X} {command:02X} is never sent: {why}")]
    Never { group: u8, command: u8, why: &'static str },
    #[error("{group:02X} {command:02X} with these bytes is not a question this app asks")]
    NotListed { group: u8, command: u8 },
    #[error("the keyboard has not said yet what it is")]
    TooEarly,
    #[error("needs protocol {needs}; the keyboard has {has}")]
    TooOld { has: Version, needs: Version },
    #[error("this keyboard has no such {0}")]
    NoRoom(&'static str),
}

/// What the keyboard said it has, as far as a write depends on it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Room {
    pub areas: Vec<Area>,
    pub double_lamps: bool,
}

/// Why a command is never sent, whatever comes after it. The lights'
/// (`05 02`, `05 04`), a key's (`03 04`) and the macros' writes (`07 02`,
/// `07 04`) are not here: they are only not listed yet.
pub fn never(group: u8, command: u8) -> Option<&'static str> {
    Some(match (group, command) {
        (0x02, 0x01) => "factory reset; zeros erase everything",
        (0x02, 0x02) => "stores settings, the magnetic ones among them; AJAZZ's program never sends it",
        (0x02, 0x05) => "report rate",
        (0x02, 0x06) => "calibration of the magnetic keys; zeros start it",
        (0x02, 0x07) => "the maker's list of switches",
        (0x02, 0x09) => "default switch type",
        (0x02, 0x0C) => "step of the magnetic settings",
        (0x02, 0x0F) => "resets the report rate and restarts the keyboard",
        (0x02, 0x10) => "debounce",
        (0x02, 0x11) => "a keyboard fell off USB (K0)",
        (0x02, 0x12) => "USB mode or shell lights, by keyboard",
        (0x03, 0x02) => "writes a whole row of keys",
        (0x03, 0x03) => "asked in a row, a keyboard fell off USB (K0)",
        (0x04, 0x02) => "writes a key's magnetic settings",
        (0x04, 0x03) => "starts a stream of measurements that doesn't end",
        (0x05, 0x05) => "live colours: the last ones stay (K0)",
        (0x05, 0x06) => "Caps Lock colour, which can't be read back",
        (0x06, 0x02) => "advanced keys; even \"none\" erases",
        (0x08, _) => "firmware update and bootloader",
        (0x04 | 0x06, c) if c != 0x01 => "magnetic keys",
        (0x00 | 0x09.., _) => "another part of the keyboard, or unknown",
        _ => return None,
    })
}

/// What every packet has to pass: its length, no report ID, and no command
/// that is never sent.
fn packet(wire: &[u8]) -> Result<(u8, u8), Blocked> {
    if wire.len() != frame::WIRE_LEN {
        return Err(Blocked::Length(wire.len()));
    }
    // One byte forgotten in front and `05 02 01…` goes out as `02 01…`.
    if wire[0] != 0 {
        return Err(Blocked::ReportId(wire[0]));
    }
    let (group, command) = (wire[1], wire[2]);
    match never(group, command) {
        Some(why) => Err(Blocked::Never { group, command, why }),
        None => Ok((group, command)),
    }
}

/// Check one packet exactly as it will be written (report ID included), and
/// say which question it is.
pub fn guard(known: Known, wire: &[u8]) -> Result<Read, Blocked> {
    let (group, command) = packet(wire)?;
    let read = Read::parse(&wire[1..]).ok_or(Blocked::NotListed { group, command })?;
    known.allows(read)?;
    Ok(read)
}

/// Check one packet that changes something, exactly as it will be written,
/// and say what it is. The effect (`05 02 area 00`) and its colours (`05 02
/// area 01`) pass, in an area and with an effect the keyboard has.
pub fn guard_write(known: Known, room: &Room, wire: &[u8]) -> Result<Write, Blocked> {
    let (group, command) = packet(wire)?;
    let write = Write::parse(&wire[1..]).ok_or(Blocked::NotListed { group, command })?;
    if known.protocol().is_none() {
        return Err(Blocked::TooEarly);
    }
    let the = |index: u8| room.areas.iter().find(|a| a.index == index).ok_or(Blocked::NoRoom("light area"));
    match &write {
        Write::Effect { area, base } => {
            if base.effect >= the(*area)?.effects {
                return Err(Blocked::NoRoom("effect"));
            }
            // Only the keys have two lamps, and only then is "on" more than 1.
            if base.on > 1 && !(room.double_lamps && *area == 0) {
                return Err(Blocked::NoRoom("second lamp"));
            }
        }
        Write::Palette { area, .. } => {
            the(*area)?;
        }
        _ => return Err(Blocked::NotListed { group, command }),
    }
    Ok(write)
}

#[cfg(test)]
mod tests {
    use super::super::keymap::Code;
    use super::super::light::{Base, Lamp, Palette, LAMPS_PER_PART};
    use super::super::macros::{MacroHead, MacroStep};
    use super::super::Write;
    use super::*;
    use std::collections::HashSet;

    const NEW: Known = Known(Some(Version([1, 3, 0, 0])));

    fn wire(bytes: &[u8]) -> [u8; frame::WIRE_LEN] {
        frame::wire(bytes)
    }

    /// The commands the list has, and nothing else: written here once more,
    /// by hand.
    const LISTED: [(u8, u8); 19] = [
        (1, 1),
        (1, 2),
        (1, 3),
        (2, 3),
        (2, 4),
        (2, 8),
        (2, 10),
        (2, 11),
        (2, 13),
        (2, 14),
        (3, 1),
        (3, 5),
        (3, 6),
        (4, 1),
        (5, 1),
        (5, 3),
        (6, 1),
        (7, 1),
        (7, 3),
    ];

    #[test]
    fn of_all_256_by_256_commands_only_the_listed_pass() {
        let listed: HashSet<(u8, u8)> = LISTED.into_iter().collect();
        let mut passed = HashSet::new();
        for group in 0..=255u8 {
            for command in 0..=255u8 {
                // As it is with nothing behind it, and with each possible
                // third byte.
                let mut w = wire(&[group, command]);
                for third in 0..=255u8 {
                    w[3] = third;
                    if guard(NEW, &w).is_ok() {
                        passed.insert((group, command));
                    }
                }
                if !listed.contains(&(group, command)) {
                    for rest in [[0xFF; 4], [1, 1, 1, 1], [0, 1, 0, 0], [0, 0, 0, 1]] {
                        let packet = [&[group, command][..], &rest].concat();
                        assert!(guard(NEW, &wire(&packet)).is_err(), "{packet:02X?}");
                    }
                }
            }
        }
        assert_eq!(passed, listed);
    }

    #[test]
    fn of_the_listed_commands_only_the_questions_pass() {
        let questions: HashSet<Vec<u8>> = Read::all().iter().map(|r| r.wire().to_vec()).collect();
        let mut passed = 0;
        for (group, command) in LISTED {
            for third in 0..=255u8 {
                for fourth in 0..=255u8 {
                    let w = wire(&[group, command, third, fourth]);
                    let ok = guard(NEW, &w).is_ok();
                    assert_eq!(ok, questions.contains(&w[..]), "{:02X?}", &w[1..5]);
                    passed += usize::from(ok);
                }
            }
        }
        assert_eq!(passed, questions.len());
        // And with one more byte anywhere behind, none.
        for q in &questions {
            for at in 5..frame::WIRE_LEN {
                let mut w = q.clone();
                w[at] = 1;
                assert!(guard(NEW, &w).is_err());
            }
        }
    }

    #[test]
    fn what_erases_or_breaks_is_refused_by_name() {
        let cases: [&[u8]; 24] = [
            &[2, 1],
            &[2, 1, 3],
            &[2, 2],
            &[2, 2, 3],
            &[2, 6],
            &[2, 6, 1],
            &[2, 9],
            &[2, 9, 1],
            &[2, 15],
            &[2, 15, 1],
            &[2, 17],
            &[2, 17, 1],
            &[3, 2],
            &[3, 3],
            &[3, 3, 0, 1, 0],
            &[4, 2, 1, 1],
            &[4, 3, 1, 1],
            &[5, 5],
            &[6, 2, 1, 1],
            &[8, 1],
            &[8, 2],
            &[8, 3],
            &[8, 4],
            &[0],
        ];
        for bytes in cases {
            assert!(matches!(guard(NEW, &wire(bytes)), Err(Blocked::Never { .. })), "{bytes:02X?}");
        }
        for command in 0..=255 {
            assert!(never(8, command).is_some());
            assert!(command == 1 || (never(4, command).is_some() && never(6, command).is_some()));
        }
        // Reading and writing are one digit apart: profile, system, sleep.
        for bytes in [&[2, 3, 2, 1][..], &[2, 3, 4, 0, 65], &[2, 4, 2, 1], &[2, 13, 0], &[2, 13, 0, 5]] {
            assert!(matches!(guard(NEW, &wire(bytes)), Err(Blocked::NotListed { .. })), "{bytes:02X?}");
        }
    }

    #[test]
    fn no_question_is_a_command_never_sent() {
        for r in Read::all() {
            let b = r.bytes();
            assert_eq!(never(b[0], b[1]), None, "{r:?}");
        }
    }

    #[test]
    fn a_shifted_or_cut_packet_is_refused() {
        // `05 02 01 …` without its report ID would reach the keyboard as
        // `02 01 …`, the factory reset.
        let mut shifted = [0u8; frame::WIRE_LEN];
        shifted[..3].copy_from_slice(&[5, 2, 1]);
        assert_eq!(guard(NEW, &shifted), Err(Blocked::ReportId(5)));
        for len in [0, 1, 2, 3, 63, 64, 66, 4097] {
            let mut w = vec![0u8; len];
            for (to, from) in w.iter_mut().zip([0, 1, 1]) {
                *to = from;
            }
            assert_eq!(guard(NEW, &w), Err(Blocked::Length(len)));
        }
    }

    fn info(kind: Kind, bootloader: bool) -> DeviceInfo {
        let v = Version([1, 0, 0, 0]);
        DeviceInfo { kind, sub_kind: 0, board: 0, firmware: v, board_version: v, bootloader, built: String::new() }
    }

    #[test]
    fn only_a_keyboard_that_says_so_is_asked_more() {
        for r in Read::all() {
            let early = matches!(r, Read::Protocol | Read::Info | Read::Features);
            assert_eq!(guard(Known::NOTHING, &r.wire()).is_ok(), early, "{r:?}");
        }
        let v = Version([1, 3, 0, 0]);
        assert_eq!(Known::keyboard(v, &info(Kind::Keyboard, false)), Ok(NEW));
        assert_eq!(Known::keyboard(v, &info(Kind::Mouse, false)), Err(Stop::NotAKeyboard(Kind::Mouse)));
        assert_eq!(Known::keyboard(v, &info(Kind::Other(0), false)), Err(Stop::NotAKeyboard(Kind::Other(0))));
        assert_eq!(Known::keyboard(v, &info(Kind::Keyboard, true)), Err(Stop::Bootloader));
    }

    #[test]
    fn an_older_keyboard_is_not_asked_what_it_does_not_know() {
        let old = Known(Some(Version([1, 0, 5, 9])));
        let factory = Read::FactoryKeys { system: super::super::System::Windows, layer: 0, row: 0 };
        assert!(matches!(guard(old, &factory.wire()), Err(Blocked::TooOld { .. })));
        assert!(guard(Known(Some(Version([1, 0, 6, 0]))), &factory.wire()).is_ok());
        assert!(guard(Known(Some(Version([1, 1, 3, 9]))), &Read::MacroSpace.wire()).is_err());
        assert!(guard(Known(Some(Version([1, 1, 4, 0]))), &Read::MacroSpace.wire()).is_ok());
        assert!(guard(old, &Read::Keys { layer: 0, row: 0 }.wire()).is_ok());
    }

    fn room() -> Room {
        let area = |index, effects| Area { index, effects, rows: 6, cols: 21 };
        Room { areas: vec![area(0, 20), area(1, 5)], double_lamps: false }
    }

    const BASE: Base = Base { on: 1, effect: 1, brightness: 50, speed: 50, direction: 0, colour: 0 };

    #[test]
    fn of_all_256_by_256_commands_only_the_lights_are_written() {
        let mut passed = HashSet::new();
        for group in 0..=255u8 {
            for command in 0..=255u8 {
                let mut w = wire(&[group, command]);
                for third in 0..=255u8 {
                    for fourth in [0, 1, 2, 0xFF] {
                        (w[3], w[4]) = (third, fourth);
                        if guard_write(NEW, &room(), &w).is_ok() {
                            passed.insert((group, command, third, fourth));
                        }
                    }
                }
            }
        }
        // Zeros behind it are an effect too: number 0, dark and off.
        assert_eq!(passed, HashSet::from([(5, 2, 0, 0), (5, 2, 1, 0), (5, 2, 0, 1), (5, 2, 1, 1)]));
        // And no question is a write, nor a write a question.
        for r in Read::all() {
            assert!(guard_write(NEW, &room(), &r.wire()).is_err(), "{r:?}");
        }
        assert!(guard(NEW, &Write::Effect { area: 0, base: BASE }.wire().unwrap()).is_err());
    }

    #[test]
    fn an_effect_is_one_this_keyboard_has() {
        let try_it = |room: &Room, area, base| guard_write(NEW, room, &Write::Effect { area, base }.wire().unwrap());
        for (area, effect, ok) in
            [(0, 0, true), (0, 19, true), (0, 20, false), (1, 4, true), (1, 5, false), (2, 0, false)]
        {
            assert_eq!(try_it(&room(), area, Base { effect, ..BASE }).is_ok(), ok, "area {area}, effect {effect}");
        }
        // Two lamps to a key: only where there are, and only under keys.
        let two = Room { double_lamps: true, ..room() };
        for on in [2, 3] {
            assert_eq!(try_it(&room(), 0, Base { on, ..BASE }), Err(Blocked::NoRoom("second lamp")));
            assert_eq!(try_it(&two, 1, Base { on, ..BASE }), Err(Blocked::NoRoom("second lamp")));
            assert!(try_it(&two, 0, Base { on, ..BASE }).is_ok());
        }
        // Values out of range, as raw bytes: no encoder would make them.
        for (at, value) in [(5, 4), (7, 101), (8, 101), (9, 2), (10, 8), (11, 1), (64, 1)] {
            let mut w = Write::Effect { area: 0, base: BASE }.wire().unwrap();
            w[at] = value;
            assert!(guard_write(NEW, &two, &w).is_err(), "byte {at}");
        }
        let w = Write::Effect { area: 0, base: BASE }.wire().unwrap();
        assert_eq!(guard_write(Known::NOTHING, &room(), &w), Err(Blocked::TooEarly));
        assert_eq!(guard_write(NEW, &Room::default(), &w), Err(Blocked::NoRoom("light area")));
        assert_eq!(guard_write(NEW, &room(), &w[1..]), Err(Blocked::Length(64)));
    }

    #[test]
    fn no_write_passes_as_a_question() {
        let base = BASE;
        let head = MacroHead { valid: 1, steps: 1, repeat: 1, play: 0 };
        let step = MacroStep { down: true, delay_ms: 10, code: 4 };
        for w in [
            Write::Effect { area: 0, base },
            Write::Effect { area: 1, base },
            Write::Palette { area: 0, palette: Palette::default() },
            Write::Lamps { area: 0, part: 0, lamps: [Lamp::default(); LAMPS_PER_PART] },
            Write::Key { layer: 0, row: 1, col: 1, code: Code(4) },
            Write::MacroHead { slot: 0, head },
            Write::MacroSteps { slot: 0, part: 0, steps: vec![step] },
        ] {
            let packet = w.wire().unwrap();
            assert!(matches!(guard(NEW, &packet), Err(Blocked::NotListed { .. })), "{w:?}");
            // Of the writes, the lights' alone have a door.
            let lights = matches!(w, Write::Effect { .. } | Write::Palette { .. });
            assert_eq!(guard_write(NEW, &room(), &packet).is_ok(), lights, "{w:?}");
        }
    }
}
