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
//! question passes only if the keyboard's protocol is new enough for it, and
//! one about a light area, a profile or a macro only if the keyboard said
//! that it has that one.
//!
//! Writes have a door of their own, [`guard_write`]: six commands of
//! [`Write`] pass it, whole packets again. The lights' two only for an area
//! and an effect this very keyboard said it has; the painted lamps only of
//! its keys; a key's only on the base layer; a macro's two only for a slot it has; and none of them with one of
//! the keyboard's own functions.

use super::global::{self, Area, MacroSpace};
use super::info::{DeviceInfo, Kind, Version};
use super::keymap::Code;
use super::light::{Effect, Palette};
use super::macros::{self, MacroHead, MacroStep, STEPS_PER_PART};
use super::request::AREAS;
use super::{frame, CodecError, Read, Write};

/// What the keyboard has said about itself so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Known {
    protocol: Option<Version>,
    profiles: u8,
    areas: [Option<Area>; AREAS as usize],
    double_lamps: bool,
    macros: MacroSpace,
}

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
    pub const NOTHING: Self = Self {
        protocol: None,
        profiles: 0,
        areas: [None; AREAS as usize],
        double_lamps: false,
        macros: MacroSpace { slots: 0, steps: 0 },
    };

    /// A running keyboard with this protocol; for anything else, why not.
    pub fn keyboard(protocol: Version, info: &DeviceInfo) -> Result<Self, Stop> {
        if info.bootloader {
            Err(Stop::Bootloader)
        } else if info.kind != Kind::Keyboard {
            Err(Stop::NotAKeyboard(info.kind))
        } else {
            // One too old to be asked about its macros has 16.
            let old = Read::MacroSpace.since().is_some_and(|since| protocol < since);
            let macros = if old { MacroSpace::UNASKED } else { Self::NOTHING.macros };
            Ok(Self { protocol: Some(protocol), macros, ..Self::NOTHING })
        }
    }

    /// Remember what `reply` to `read` says the keyboard has, where a later
    /// question depends on it. An error for a list that makes no sense.
    pub fn hears(&mut self, read: Read, reply: &[u8]) -> Result<(), CodecError> {
        match read {
            Read::ProfileCount => self.profiles = global::profile_count(reply)?,
            Read::MacroSpace => self.macros = MacroSpace::parse(reply)?,
            Read::DoubleLamps => self.double_lamps = global::double_lamps(reply)?,
            Read::Areas => {
                self.areas = Self::NOTHING.areas;
                for a in global::areas(reply)? {
                    *self.areas.get_mut(usize::from(a.index)).ok_or(CodecError::Malformed("light areas"))? = Some(a);
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// How many macros it has, of those a key can name.
    pub fn macro_slots(&self) -> u8 {
        self.macros.slots.min(MacroSpace::UNASKED.slots)
    }

    /// Room for the steps of all macros together.
    pub fn macro_steps(&self) -> u16 {
        self.macros.steps
    }

    /// The light area `index`, if the keyboard named it.
    pub fn area(&self, index: u8) -> Option<Area> {
        self.areas.get(usize::from(index)).copied().flatten()
    }

    /// The protocol of the keyboard, once it is known to be one.
    pub fn protocol(self) -> Option<Version> {
        self.protocol
    }

    /// Whether `read` may be asked now.
    pub fn allows(self, read: Read) -> Result<(), Blocked> {
        if read.introduces() {
            return Ok(());
        }
        let has = self.protocol.ok_or(Blocked::TooEarly)?;
        if let Some(needs) = read.since().filter(|&needs| has < needs) {
            return Err(Blocked::TooOld { has, needs });
        }
        let (named, what) = match read {
            Read::ProfileName(i) => (i < self.profiles, "profile"),
            Read::Effect { area } | Read::Palette { area } | Read::Correction { area } => {
                (self.area(area).is_some(), "light area")
            }
            Read::Lamps { area, part } => (self.area(area).is_some_and(|a| part < a.parts()), "lamp"),
            Read::MacroHead { slot } | Read::MacroSteps { slot, .. } => (slot < self.macro_slots(), "macro"),
            _ => return Ok(()),
        };
        if named {
            Ok(())
        } else {
            Err(Blocked::NotNamed(what))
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
    #[error("the keyboard has not said that it has such a {0}")]
    NotNamed(&'static str),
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
/// say which question it is. This is what can be said without knowing the
/// keyboard: the channel asks it of every packet once more, whoever sends it.
pub fn listed(wire: &[u8]) -> Result<Read, Blocked> {
    let (group, command) = packet(wire)?;
    Read::parse(&wire[1..]).ok_or(Blocked::NotListed { group, command })
}

/// [`listed`] for a packet that changes something: which of the six writes
/// it is that may be sent.
pub fn listed_write(wire: &[u8]) -> Result<Write, Blocked> {
    let (group, command) = packet(wire)?;
    Write::parse(&wire[1..]).ok_or(Blocked::NotListed { group, command })
}

/// [`listed`], and a question this keyboard can be asked.
pub fn guard(known: Known, wire: &[u8]) -> Result<Read, Blocked> {
    let read = listed(wire)?;
    known.allows(read)?;
    Ok(read)
}

/// What this keyboard itself reported before the app changed it. It goes
/// back byte for byte, whatever its values are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Told {
    Effect(Effect),
    Palette(Palette),
    Code(Code),
    /// A macro's head, and one part of its steps, zeros behind the last.
    Macro(MacroHead),
    Steps {
        part: u8,
        steps: [MacroStep; STEPS_PER_PART],
    },
}

/// Check one packet that changes something, exactly as it will be written,
/// and say what it is: the effect (`05 02 area 00`) or its colours (`05 02
/// area 01`), in an area the keyboard has; the keys' own colours (`05 04
/// 00`), any of them; one key of the base layer (`03 04
/// 00`); a macro's head or steps (`07 02`, `07 04`) in a slot it has.
///
/// The effect must be one it has, with values that can be chosen; the
/// colours without their fourth byte, as AJAZZ's page writes them; the code
/// one the app can place; the macro one the app can make, of keys of the
/// keyboard alone, or none at all (AJAZZ's head for that, and zeros over the
/// steps). Or it is among what the keyboard `told`.
pub fn guard_write(known: Known, wire: &[u8], told: &[Told]) -> Result<Write, Blocked> {
    let write = listed_write(wire)?;
    if known.protocol().is_none() {
        return Err(Blocked::TooEarly);
    }
    let the = |index: u8| known.area(index).ok_or(Blocked::NotNamed("light area"));
    match &write {
        Write::Effect { area, effect } => {
            let base = effect.base();
            if base.effect >= the(*area)?.effects {
                return Err(Blocked::NotNamed("effect"));
            }
            if !told.contains(&Told::Effect(*effect)) {
                Effect::chosen(base).map_err(|_| Blocked::NotListed { group: wire[1], command: wire[2] })?;
                // Only the keys have two lamps, and only then is "on" more
                // than 1.
                if base.on > 1 && !(known.double_lamps && *area == 0) {
                    return Err(Blocked::NotNamed("second lamp"));
                }
            }
        }
        Write::Palette { area, palette } => {
            the(*area)?;
            if !told.contains(&Told::Palette(*palette)) && palette.0.iter().any(|s| s.h != 0) {
                return Err(Blocked::NotListed { group: wire[1], command: wire[2] });
            }
        }
        Write::Lamps { area, .. } => {
            the(*area)?;
        }
        Write::MacroHead { slot, head } => {
            if *slot >= known.macro_slots() || head.steps > known.macro_steps() {
                return Err(Blocked::NotNamed("macro"));
            }
            let fits = head.can_be_chosen() || *head == MacroHead::EMPTY;
            if !fits && !told.contains(&Told::Macro(*head)) {
                return Err(Blocked::NotListed { group: wire[1], command: wire[2] });
            }
        }
        Write::MacroSteps { slot, part, steps } => {
            if *slot >= known.macro_slots() {
                return Err(Blocked::NotNamed("macro"));
            }
            let back = told.contains(&Told::Steps { part: *part, steps: macros::whole_part(steps) });
            let nothing = steps.iter().all(|s| *s == MacroStep::default());
            if !back && !nothing && !steps.iter().all(|s| Code(s.code).is_key()) {
                return Err(Blocked::NotListed { group: wire[1], command: wire[2] });
            }
        }
        Write::Key { code, .. } if told.contains(&Told::Code(*code)) && !code.is_own() => {}
        Write::Key { code, .. } if code.placeable() => {
            let has = known.protocol().ok_or(Blocked::TooEarly)?;
            if let Some(needs) = code.since().filter(|&needs| has < needs) {
                return Err(Blocked::TooOld { has, needs });
            }
        }
        _ => return Err(Blocked::NotListed { group: wire[1], command: wire[2] }),
    }
    Ok(write)
}

#[cfg(test)]
mod tests {
    use super::super::keymap::Code;
    use super::super::light::{Base, Effect, Lamp, Palette, LAMPS_PER_PART};
    use super::super::macros::{MacroHead, MacroStep};
    use super::super::Write;
    use super::*;
    use std::collections::HashSet;

    /// A strip with as many lamps as a question can name.
    const fn strip(index: u8) -> Option<Area> {
        Some(Area { index, effects: 20, rows: 1, cols: 240 })
    }

    /// A new keyboard that said it has everything there can be.
    const NEW: Known = Known {
        protocol: Some(Version([1, 3, 0, 0])),
        profiles: 10,
        areas: [strip(0), strip(1), strip(2), strip(3), strip(4), strip(5)],
        double_lamps: false,
        macros: MacroSpace::UNASKED,
    };

    /// One of this protocol that has said nothing else.
    fn of(protocol: [u8; 4]) -> Known {
        Known::keyboard(Version(protocol), &info(Kind::Keyboard, false)).unwrap()
    }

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
        let just = Known { protocol: Some(v), ..Known::NOTHING };
        assert_eq!(Known::keyboard(v, &info(Kind::Keyboard, false)), Ok(just));
        assert_eq!(Known::keyboard(v, &info(Kind::Mouse, false)), Err(Stop::NotAKeyboard(Kind::Mouse)));
        assert_eq!(Known::keyboard(v, &info(Kind::Other(0), false)), Err(Stop::NotAKeyboard(Kind::Other(0))));
        assert_eq!(Known::keyboard(v, &info(Kind::Keyboard, true)), Err(Stop::Bootloader));
    }

    #[test]
    fn an_older_keyboard_is_not_asked_what_it_does_not_know() {
        let old = of([1, 0, 5, 9]);
        let factory = Read::FactoryKeys { system: super::super::System::Windows, layer: 0, row: 0 };
        assert!(matches!(guard(old, &factory.wire()), Err(Blocked::TooOld { .. })));
        assert!(guard(old, &Read::Keys { layer: 0, row: 0 }.wire()).is_ok());
        for (read, last_without, first_with) in [
            (factory, [1, 0, 5, 255], [1, 0, 6, 0]),
            (Read::MacroSpace, [1, 1, 3, 255], [1, 1, 4, 0]),
            (Read::LightSleep, [1, 0, 3, 255], [1, 0, 4, 0]),
            (Read::DoubleLamps, [1, 0, 0, 255], [1, 0, 1, 0]),
        ] {
            let refusal = guard(of(last_without), &read.wire());
            assert!(matches!(refusal, Err(Blocked::TooOld { .. })), "{read:?}");
            assert_eq!(guard(of(first_with), &read.wire()), Ok(read));
        }
    }

    #[test]
    fn only_what_the_keyboard_said_it_has_is_asked_about() {
        let reply = |bytes: &[u8]| frame::wire(bytes)[1..].to_vec();
        let mut k = of([1, 3, 0, 0]);
        let asked = |k: Known| -> HashSet<Read> { Read::all().into_iter().filter(|&r| k.allows(r).is_ok()).collect() };
        let about = |r: &Read| {
            let b = r.bytes();
            b[..2] == [5, 1] || b[..2] == [5, 3] || b[0] == 7 || b.starts_with(&[2, 3, 3])
        };
        assert!(!asked(k).iter().any(about), "it has named nothing yet");
        assert_eq!(k.allows(Read::Effect { area: 0 }), Err(Blocked::NotNamed("light area")));

        // Four profiles, the keys and a strip of 38 lamps, three macros.
        k.hears(Read::ProfileCount, &reply(&[2, 3, 0, 4])).unwrap();
        k.hears(Read::Areas, &reply(&[2, 8, 0, 2, 0, 20, 6, 15, 3, 5, 1, 38])).unwrap();
        k.hears(Read::MacroSpace, &reply(&[2, 14, 0, 3, 0xC0, 3])).unwrap();
        let named = asked(k);
        for (read, ok) in [
            (Read::ProfileName(3), true),
            (Read::ProfileName(4), false),
            (Read::Effect { area: 3 }, true),
            (Read::Palette { area: 1 }, false),
            (Read::Lamps { area: 0, part: 8 }, true),
            (Read::Lamps { area: 3, part: 2 }, true),
            (Read::Lamps { area: 3, part: 3 }, false),
            (Read::MacroHead { slot: 2 }, true),
            (Read::MacroSteps { slot: 3, part: 0 }, false),
        ] {
            assert_eq!(named.contains(&read), ok, "{read:?}");
            assert_eq!(guard(k, &read.wire()).is_ok(), ok, "{read:?}");
        }
        // Another list takes the place of the first; one that makes no sense
        // leaves none.
        k.hears(Read::Areas, &reply(&[2, 8, 0, 1, 1, 5, 1, 38])).unwrap();
        assert!(k.area(0).is_none() && k.area(1).is_some() && k.area(200).is_none());
        assert!(k.hears(Read::Areas, &reply(&[2, 8, 0, 2, 0, 5, 1, 1, 0, 5, 1, 1])).is_err());
        assert!(k.area(1).is_none());
        // An old one can't be asked how many macros it has: 16.
        assert!(of([1, 1, 3, 0]).allows(Read::MacroHead { slot: 15 }).is_ok());
    }

    #[test]
    fn of_all_256_by_256_commands_only_the_lights_a_key_and_macros_are_written() {
        let mut passed = HashSet::new();
        for group in 0..=255u8 {
            for command in 0..=255u8 {
                let mut w = wire(&[group, command]);
                for third in 0..=255u8 {
                    for fourth in [0, 1, 2, 0xFF] {
                        (w[3], w[4]) = (third, fourth);
                        if listed_write(&w).is_ok() {
                            passed.insert((group, command, third, fourth));
                            // Zeros over a macro's steps take them out; a
                            // head of zeros is none anybody writes.
                            let has = group == 3 || (group == 5 && third < 2) || (group, command) == (7, 4);
                            assert_eq!(guard_write(KEYS_AND_STRIP, &w, &[]).is_ok(), has);
                        }
                    }
                }
            }
        }
        // Zeros behind it are an effect too: number 0, dark and off.
        // And zeros behind `03 04`: the first key of a row does nothing.
        let mut written: HashSet<_> = (0..AREAS).flat_map(|a| [(5, 2, a, 0), (5, 2, a, 1)]).collect();
        written.extend([(3, 4, 0, 0), (3, 4, 0, 1), (3, 4, 0, 2)]);
        // Behind `05 04`: no key of this part has a colour of its own.
        written.extend([(5, 4, 0, 0), (5, 4, 0, 1), (5, 4, 0, 2)]);
        // And an empty macro, and steps that do nothing (part 255 is none).
        written.extend((0..16).flat_map(|slot| [(7, 2, slot, 0), (7, 4, slot, 0), (7, 4, slot, 1), (7, 4, slot, 2)]));
        // A head's fourth byte 1 is a valid macro without steps.
        written.extend((0..16).map(|slot| (7, 2, slot, 1)));
        assert_eq!(passed, written);
        // And no question is a write, nor a write a question.
        for r in Read::all() {
            assert!(listed_write(&r.wire()).is_err(), "{r:?}");
        }
        assert!(listed(&effect(0, BASE)).is_err());
    }

    /// The keys, of 20 effects, and a strip of 5.
    const KEYS_AND_STRIP: Known = Known {
        areas: [
            Some(Area { index: 0, effects: 20, rows: 6, cols: 21 }),
            Some(Area { index: 1, effects: 5, rows: 1, cols: 38 }),
            None,
            None,
            None,
            None,
        ],
        ..NEW
    };

    const BASE: Base = Base { on: 1, effect: 1, brightness: 50, speed: 50, direction: 0, colour: 0 };

    /// A write of these values, whether or not anybody could choose them.
    fn effect(area: u8, b: Base) -> [u8; frame::WIRE_LEN] {
        wire(&[5, 2, area, 0, b.on, b.effect, b.brightness, b.speed, b.direction, b.colour])
    }

    #[test]
    fn an_effect_is_one_this_keyboard_has() {
        let try_it = |known, area, base| guard_write(known, &effect(area, base), &[]);
        for (area, effect, ok) in
            [(0, 0, true), (0, 19, true), (0, 20, false), (1, 4, true), (1, 5, false), (2, 0, false)]
        {
            let base = Base { effect, ..BASE };
            assert_eq!(try_it(KEYS_AND_STRIP, area, base).is_ok(), ok, "area {area}, effect {effect}");
        }
        // Two lamps to a key: only where there are, and only under keys.
        let two = Known { double_lamps: true, ..KEYS_AND_STRIP };
        for on in [2, 3] {
            let base = Base { on, ..BASE };
            assert_eq!(try_it(KEYS_AND_STRIP, 0, base), Err(Blocked::NotNamed("second lamp")));
            assert_eq!(try_it(two, 1, base), Err(Blocked::NotNamed("second lamp")));
            assert!(try_it(two, 0, base).is_ok());
        }
        // Values out of range, and a byte behind them.
        for (at, value) in [(5, 4), (7, 101), (8, 101), (9, 2), (10, 8), (11, 1), (64, 1)] {
            let mut w = effect(0, BASE);
            w[at] = value;
            assert!(guard_write(two, &w, &[]).is_err(), "byte {at}");
        }
        assert_eq!(try_it(Known::NOTHING, 0, BASE), Err(Blocked::TooEarly));
        assert_eq!(try_it(of([1, 3, 0, 0]), 0, BASE), Err(Blocked::NotNamed("light area")));
        assert_eq!(guard_write(two, &effect(0, BASE)[1..], &[]), Err(Blocked::Length(64)));
    }

    #[test]
    fn what_the_keyboard_told_may_go_back_and_nothing_like_it() {
        // Nobody can choose any of this.
        let told = Base { on: 7, effect: 19, brightness: 255, speed: 200, direction: 5, colour: 8 };
        let w = effect(0, told);
        let told = Effect::as_read(&w[1..]).unwrap();
        assert!(guard_write(KEYS_AND_STRIP, &w, &[]).is_err());
        assert!(guard_write(KEYS_AND_STRIP, &w, &[Told::Effect(told)]).is_ok());
        for at in 5..=10 {
            let mut other = w;
            other[at] ^= 1;
            assert!(guard_write(KEYS_AND_STRIP, &other, &[Told::Effect(told)]).is_err(), "byte {at}");
        }
        // Colours with a fourth byte: only the ones it reported.
        let mut palette = Palette::default();
        palette.0[2].h = 7;
        let w = Write::Palette { area: 0, palette }.wire().unwrap();
        assert!(guard_write(KEYS_AND_STRIP, &w, &[]).is_err());
        assert!(guard_write(KEYS_AND_STRIP, &w, &[Told::Effect(told), Told::Palette(palette)]).is_ok());
        palette.0[2].h = 8;
        assert!(guard_write(KEYS_AND_STRIP, &w, &[Told::Palette(palette)]).is_err());
        // An effect it says it doesn't have, never.
        let none = effect(1, told.base());
        assert_eq!(guard_write(KEYS_AND_STRIP, &none, &[Told::Effect(told)]), Err(Blocked::NotNamed("effect")));
    }

    #[test]
    fn a_macro_is_one_the_app_can_make_or_what_was_there() {
        let mut known = of([1, 3, 0, 0]);
        known.macros = MacroSpace { slots: 3, steps: 20 };
        let head = |slot, head| Write::MacroHead { slot, head }.wire().unwrap();
        let good = MacroHead { valid: 1, steps: 20, repeat: 1, play: 0 };
        assert!(guard_write(known, &head(2, good), &[]).is_ok());
        assert_eq!(guard_write(known, &head(3, good), &[]), Err(Blocked::NotNamed("macro")));
        assert_eq!(guard_write(known, &head(2, MacroHead { steps: 21, ..good }), &[]), Err(Blocked::NotNamed("macro")));
        assert!(guard_write(of([1, 3, 0, 0]), &head(0, good), &[]).is_err(), "it has not said how many it has");
        // None at all: AJAZZ's head for it, and zeros over the steps.
        assert!(guard_write(known, &head(2, MacroHead::EMPTY), &[]).is_ok());
        let zeros = |slot| Write::MacroSteps { slot, part: 1, steps: vec![MacroStep::default()] }.wire().unwrap();
        assert!(guard_write(known, &zeros(2), &[]).is_ok() && guard_write(known, &zeros(3), &[]).is_err());
        for odd in [MacroHead::default(), MacroHead { play: 2, ..good }, MacroHead { repeat: 0, ..good }] {
            assert!(guard_write(known, &head(0, odd), &[]).is_err(), "{odd:?}");
            assert!(guard_write(known, &head(0, odd), &[Told::Macro(good)]).is_err(), "{odd:?}");
            assert!(guard_write(known, &head(0, odd), &[Told::Macro(odd)]).is_ok(), "{odd:?}");
        }
        let steps = |slot, code| {
            let step = MacroStep { down: true, delay_ms: 10, code };
            Write::MacroSteps { slot, part: 0, steps: vec![step] }.wire().unwrap()
        };
        let told = |part, code| {
            let step = MacroStep { down: true, delay_ms: 10, code };
            [Told::Macro(good), Told::Steps { part, steps: macros::whole_part(&[step]) }]
        };
        for (slot, code, made, back) in [
            (0, 0x04, true, true),
            (0, 0xE1, true, true),
            (0, 0x68, false, true),
            (3, 0x04, false, false),
            (0, 0x4100, false, true),
            (0, 0xF200, false, false),
            (0, 0xF500, false, true),
        ] {
            assert_eq!(guard_write(known, &steps(slot, code), &[]).is_ok(), made, "{slot} {code:04X}");
            assert_eq!(guard_write(known, &steps(slot, code), &told(0, code)).is_ok(), back, "{slot} {code:04X}");
            // Not another part's, nor other steps of the same one.
            for other in [told(1, code), told(0, code ^ 1)] {
                assert_eq!(guard_write(known, &steps(slot, code), &other).is_ok(), made, "{slot} {code:04X}");
            }
        }
    }

    #[test]
    fn a_key_gets_what_the_app_can_place_or_what_it_had() {
        let known = of([1, 3, 0, 0]);
        let key = |layer: u8, col: u8, code: u16| wire(&[3, 4, layer, 1, col, code as u8, (code >> 8) as u8]);
        let mut passed = 0;
        for code in 0..=0xFFFF {
            let w = key(0, 1, code);
            assert_eq!(guard_write(known, &w, &[]).is_ok(), Code(code).placeable(), "{code:04X}");
            // Back to what it had: anything but the keyboard's own functions.
            let back = guard_write(known, &w, &[Told::Code(Code(code))]).is_ok();
            assert_eq!(back, !Code(code).is_own(), "{code:04X}");
            passed += u32::from(back);
        }
        assert_eq!(passed, 0xF000 + 16);
        // The mouse only on a protocol that knows it, unless it was there.
        let old = of([1, 0, 6, 255]);
        let mouse = key(0, 1, 0x4100);
        assert!(matches!(guard_write(old, &mouse, &[]), Err(Blocked::TooOld { .. })));
        assert!(guard_write(old, &mouse, &[Told::Code(Code(0x4100))]).is_ok());
        assert!(guard_write(of([1, 0, 7, 0]), &mouse, &[]).is_ok());
        // What it had is not what another key had.
        assert!(guard_write(known, &key(0, 1, 0x5001), &[Told::Code(Code(0x5002))]).is_err());
        for (layer, col) in [(1, 1), (2, 1), (3, 1), (0, 21), (0, 255)] {
            assert!(guard_write(known, &key(layer, col, 4), &[]).is_err(), "layer {layer}, column {col}");
        }
        assert_eq!(guard_write(Known::NOTHING, &key(0, 1, 4), &[]), Err(Blocked::TooEarly));
    }

    #[test]
    fn no_write_passes_as_a_question() {
        let effect = Effect::chosen(BASE).unwrap();
        let head = MacroHead { valid: 1, steps: 1, repeat: 1, play: 0 };
        let step = MacroStep { down: true, delay_ms: 10, code: 4 };
        for w in [
            Write::Effect { area: 0, effect },
            Write::Effect { area: 1, effect },
            Write::Palette { area: 0, palette: Palette::default() },
            Write::Lamps { area: 0, part: 0, lamps: [Lamp::default(); LAMPS_PER_PART] },
            Write::Key { layer: 0, row: 1, col: 1, code: Code(4) },
            Write::MacroHead { slot: 0, head },
            Write::MacroSteps { slot: 0, part: 0, steps: vec![step] },
        ] {
            let packet = w.wire().unwrap();
            assert!(matches!(guard(NEW, &packet), Err(Blocked::NotListed { .. })), "{w:?}");
            assert!(listed(&packet).is_err(), "nor past the channel");
            // Of the writes, the lamps' alone has no door.
            let open = !matches!(w, Write::Lamps { .. });
            assert_eq!(guard_write(KEYS_AND_STRIP, &packet, &[]).is_ok(), open, "{w:?}");
            assert_eq!(listed_write(&packet).is_ok(), open, "{w:?}");
        }
    }
}
