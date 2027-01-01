//! What the keys do: 16-bit codes, 21 to a row (`03 01` as they are now,
//! `03 06` as the factory set them), one at a time in a write (`03 04`).

use super::info::Version;
use super::{data, u16_at, CodecError, COLS};
use crate::sonix::keymap::{is_key_usage, KeyAction, MouseButton};

/// One key's code. Families of codes, from the table in AJAZZ's program:
///
/// | Code | What the key does |
/// |---|---|
/// | `0000` | nothing |
/// | `0001` | what the layer below does |
/// | `0004`–`00E7` | a key of the keyboard (its usage) |
/// | `1mkk` | a shortcut: `m` Ctrl 1, Shift 2, Alt 4, Win 8, and key `kk` |
/// | `2uuu` | a media key (consumer usage) |
/// | `4xxx` | the mouse |
/// | `5xxx`, `Cxxx`–`Dxxx` | a gamepad |
/// | `F100`–`F103` | switches layers (Fn) |
/// | `F200` | **factory reset** |
/// | `F201`, `F202` | Windows, Mac |
/// | `F203` | **calibrates the magnetic keys** |
/// | `F205`–`F209` | profile 1–4, Win lock |
/// | `F300`–`F338` | the lights |
/// | `F401`–`F407` | USB, receiver, Bluetooth, **forget pairings**, battery |
/// | `F500`–`F50F` | macro 0–15 |
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Code(pub u16);

/// The media keys AJAZZ's page offers: brightness, next, previous, stop,
/// play, mute, volume, player, mail, calculator, files, browser.
pub const MEDIA: [u16; 14] =
    [0x006F, 0x0070, 0x00B5, 0x00B6, 0x00B7, 0x00CD, 0x00E2, 0x00E9, 0x00EA, 0x0183, 0x018A, 0x0192, 0x0194, 0x0223];

/// The plain keys AJAZZ's page offers, 104 of them. F13–F24 are not among
/// them: its programs have names for their codes and offer them nowhere, and
/// nobody has seen one come from a keyboard.
fn is_offered_key(usage: u8) -> bool {
    matches!(usage, 0x04..=0x31 | 0x33..=0x63 | 0x65 | 0xE0..=0xE7)
}

/// A row of keys.
pub type CodeRow = [Code; COLS as usize];

impl Code {
    pub const NOTHING: Self = Self(0x0000);
    pub const BELOW: Self = Self(0x0001);
    pub const FACTORY_RESET: Self = Self(0xF200);
    pub const CALIBRATE: Self = Self(0xF203);

    /// The code of the key that plays macro `slot`.
    pub fn play_macro(slot: u8) -> Result<Self, CodecError> {
        super::range("macro", slot.into(), 0, u32::from(super::request::MACROS) - 1)?;
        Ok(Self(0xF500 | u16::from(slot)))
    }

    /// The code for one of the app's actions. Not every one has a code of
    /// its own here: the factory's function is another code on every key,
    /// and how a macro plays belongs to the macro ([`Self::play_macro`]).
    pub fn from_action(action: KeyAction) -> Result<Self, CodecError> {
        Ok(Self(match action {
            KeyAction::Disabled => 0x0000,
            KeyAction::Key { mods, code: 0 } if mods.count_ones() == 1 => 0xE0 + mods.trailing_zeros() as u16,
            KeyAction::Key { mods: 0, code } if is_key_usage(code) => code.into(),
            KeyAction::Key { mods, code } if is_key_usage(code) => {
                if mods > 0x0F {
                    return Err(CodecError::Unsupported("a shortcut with a right-hand modifier"));
                }
                0x1000 | u16::from(mods) << 8 | u16::from(code)
            }
            KeyAction::Key { .. } => return Err(CodecError::Invalid("key")),
            KeyAction::Consumer(usage) => {
                super::range("consumer usage", usage.into(), 1, 0x03FF)?;
                0x2000 | usage
            }
            KeyAction::Mouse(button) => match button {
                MouseButton::Left => 0x4100,
                MouseButton::Right => 0x4200,
                MouseButton::Middle => 0x4300,
                MouseButton::Forward => 0x4400,
                MouseButton::Back => 0x4500,
                MouseButton::DoubleClick => return Err(CodecError::Unsupported("a double-click key")),
            },
            KeyAction::Wheel { up: true } => 0x4A01,
            KeyAction::Wheel { up: false } => 0x4B01,
            KeyAction::Default => return Err(CodecError::Unsupported("the factory's function without its code")),
            KeyAction::Macro { .. } => return Err(CodecError::Unsupported("a macro's way to play on the key")),
        }))
    }

    /// What the code means to the app.
    pub fn binding(self) -> Binding {
        let [low, high] = self.0.to_le_bytes();
        let action = match (high, low) {
            (0x00, 0x00) => Some(KeyAction::Disabled),
            (0x00, 0x01) => return Binding::Below,
            (0x00, c) => Some(KeyAction::key(c)),
            (0x10..=0x1F, c) => Some(KeyAction::Key { mods: high & 0x0F, code: c }),
            (0x20..=0x2F, _) => Some(KeyAction::Consumer(self.0 & 0x0FFF)),
            (0x41, 0) => Some(KeyAction::Mouse(MouseButton::Left)),
            (0x42, 0) => Some(KeyAction::Mouse(MouseButton::Right)),
            (0x43, 0) => Some(KeyAction::Mouse(MouseButton::Middle)),
            (0x44, 0) => Some(KeyAction::Mouse(MouseButton::Forward)),
            (0x45, 0) => Some(KeyAction::Mouse(MouseButton::Back)),
            (0x4A, 1) => Some(KeyAction::Wheel { up: true }),
            (0x4B, 1) => Some(KeyAction::Wheel { up: false }),
            (0xF5, slot @ 0x00..=0x0F) => return Binding::Macro(slot),
            _ => None,
        };
        match action {
            Some(a) if Self::from_action(a) == Ok(self) => Binding::Action(a),
            _ => Binding::Raw(self),
        }
    }

    /// The app may put this code on a key that has another one: only what it
    /// builds itself, and of that only what AJAZZ's page offers too.
    pub fn placeable(self) -> bool {
        match self.binding() {
            Binding::Below | Binding::Macro(_) => true,
            Binding::Action(KeyAction::Key { .. }) => is_offered_key(self.0 as u8),
            Binding::Action(KeyAction::Consumer(usage)) => MEDIA.contains(&usage),
            Binding::Action(_) => true,
            Binding::Raw(_) => false,
        }
    }

    /// A plain key AJAZZ's page offers, as a macro's steps carry one.
    pub fn is_key(self) -> bool {
        u8::try_from(self.0).is_ok_and(is_offered_key)
    }

    /// The oldest protocol that knows the code: the mouse came with 1.0.7.0
    /// (AJAZZ's page means to ask and doesn't).
    pub fn since(self) -> Option<Version> {
        (self.0 >> 12 == 4).then_some(Version([1, 0, 7, 0]))
    }

    /// One of the keyboard's own functions (`F1xx`–`F4xx`, and every other
    /// `Fxxx` but a macro): Fn, the factory reset, the calibration, profiles,
    /// the lights' keys, connections, "forget pairings". A key that has one
    /// keeps it, and no write carries one, not even back to where it was.
    pub fn is_own(self) -> bool {
        self.0 >= 0xF000 && !matches!(self.binding(), Binding::Macro(_))
    }
}

/// A code, as the app sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Binding {
    Action(KeyAction),
    /// The key does what the layer below says.
    Below,
    /// Plays this macro; how, the macro says.
    Macro(u8),
    /// Something the app doesn't build, kept as it is.
    Raw(Code),
}

/// The codes in the reply to `03 01 layer row` or `03 06 set row`.
pub fn parse_row(reply: &[u8]) -> Result<CodeRow, CodecError> {
    let d = data(reply, 4, 2 * usize::from(COLS))?;
    let mut out = [Code::NOTHING; COLS as usize];
    for (i, code) in out.iter_mut().enumerate() {
        *code = Code(u16_at(d, 2 * i));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sonix::keymap::{mods, MacroPlay};
    use crate::spark::frame;

    #[test]
    fn actions_get_the_makers_codes() {
        for (action, code) in [
            (KeyAction::Disabled, 0x0000),
            (KeyAction::key(0x04), 0x0004),
            (KeyAction::key(0x73), 0x0073),
            (KeyAction::key(0xE7), 0x00E7),
            // The program's own shortcuts: Win+D, Win+E, Ctrl+Shift+Esc.
            (KeyAction::Key { mods: mods::LEFT_GUI, code: 0x07 }, 0x1807),
            (KeyAction::Key { mods: mods::LEFT_GUI, code: 0x08 }, 0x1808),
            (KeyAction::Key { mods: mods::LEFT_CTRL | mods::LEFT_SHIFT, code: 0x29 }, 0x1329),
            // Volume up, calculator, browser.
            (KeyAction::Consumer(0xE9), 0x20E9),
            (KeyAction::Consumer(0x192), 0x2192),
            (KeyAction::Consumer(0x223), 0x2223),
            (KeyAction::Mouse(MouseButton::Left), 0x4100),
            (KeyAction::Mouse(MouseButton::Forward), 0x4400),
            (KeyAction::Mouse(MouseButton::Back), 0x4500),
            (KeyAction::Wheel { up: true }, 0x4A01),
            (KeyAction::Wheel { up: false }, 0x4B01),
        ] {
            assert_eq!(Code::from_action(action), Ok(Code(code)), "{action:?}");
            assert_eq!(Code(code).binding(), Binding::Action(action), "{code:04X}");
        }
        assert_eq!(Code::play_macro(15).unwrap().binding(), Binding::Macro(15));
        assert!(Code::play_macro(16).is_err());
        assert_eq!(Code::BELOW.binding(), Binding::Below);
    }

    #[test]
    fn what_has_no_code_is_an_error() {
        for action in [
            KeyAction::Default,
            KeyAction::Key { mods: 0, code: 0 },
            KeyAction::Key { mods: 0, code: 0xA5 },
            KeyAction::Key { mods: 0x10, code: 0x04 },
            KeyAction::Key { mods: 0x03, code: 0 },
            KeyAction::Consumer(0),
            KeyAction::Consumer(0x400),
            KeyAction::Mouse(MouseButton::DoubleClick),
            KeyAction::Macro { slot: 0, play: MacroPlay::Once },
        ] {
            assert!(Code::from_action(action).is_err(), "{action:?}");
        }
    }

    #[test]
    fn no_code_is_misread_and_nothing_dangerous_is_placed() {
        for raw in 0..=u16::MAX {
            let code = Code(raw);
            match code.binding() {
                Binding::Action(a) => assert_eq!(Code::from_action(a), Ok(code)),
                Binding::Macro(slot) => assert_eq!(Code::play_macro(slot), Ok(code)),
                Binding::Below => assert_eq!(code, Code::BELOW),
                Binding::Raw(kept) => assert_eq!(kept, code),
            }
            // Fn, reset, calibration, systems, profiles, lights, pairing.
            if (0xF000..0xF500).contains(&raw) || raw >= 0xF510 {
                assert!(!code.placeable(), "{raw:04X}");
            }
        }
        assert!(!Code::FACTORY_RESET.placeable() && !Code::CALIBRATE.placeable());
        assert!(Code(0x0004).placeable() && Code::BELOW.placeable() && Code::NOTHING.placeable());
    }

    #[test]
    fn a_row_has_21_codes_behind_its_request() {
        let mut bytes = vec![3, 1, 0, 1];
        bytes.extend((0..21u16).flat_map(|i| (0x0100 * i + 4).to_le_bytes()));
        bytes.extend([0xEE; 18]);
        let row = parse_row(&frame::wire(&bytes)[1..]).unwrap();
        assert_eq!((row[0], row[20]), (Code(0x0004), Code(0x1404)));
        assert!(parse_row(&bytes[..46]).is_err());
    }

    #[test]
    fn the_keyboards_own_functions_are_told_from_the_rest() {
        for own in [0xF000, 0xF100, 0xF103, 0xF200, 0xF203, 0xF205, 0xF300, 0xF406, 0xF510, 0xF600, 0xFFFF] {
            assert!(Code(own).is_own() && !Code(own).placeable(), "{own:04X}");
        }
        for other in [0x0000, 0x0001, 0x0004, 0x1106, 0x20E2, 0x4100, 0x5001, 0xD0FF, 0xEFFF, 0xF500, 0xF50F] {
            assert!(!Code(other).is_own(), "{other:04X}");
        }
        // Nothing the app can place is one.
        assert!((0..=0xFFFF).map(Code).all(|c| !(c.placeable() && c.is_own())));
    }
}
