//! What an agent says a key should do (`ctrl+shift+m`, `mute`), as the app's
//! own key action, and the other way round for `keymap list`.
//!
//! Nothing here opens or types anything: a program, a file, a web page and a
//! saved text have no word of their own, so no agent can ask for one. The
//! user gives keys those.

use crate::dto::{AgentKeyOpens, AgentPress, KeyActionInfo, MouseButtonName};
use kb_agent::protocol::MAX_MACRO_PRESSES;
use kb_protocol::sonix::keymap::{mods, usage, usage_by_id, UsageGroup, CONSUMER};
use kb_winsys::action_keys::SHORTCUTS;

/// The user's keyboard layout, as Windows has it (`kb_winsys::layout`).
pub trait Layout {
    /// Where it has a key, by Windows' number of it.
    fn key(&self, vk: u16) -> Option<u8>;
    /// Which key types `c`, and whether with Shift.
    fn typing(&self, c: char) -> Option<(u8, bool)>;
}

const COMMANDS: u8 = !SHIFTS;
const SHIFTS: u8 = mods::LEFT_SHIFT | mods::RIGHT_SHIFT;

/// The modifiers, each with the side it is pressed on.
const MODIFIERS: [(&str, u8); 13] = [
    ("ctrl", mods::LEFT_CTRL),
    ("shift", mods::LEFT_SHIFT),
    ("alt", mods::LEFT_ALT),
    ("win", mods::LEFT_GUI),
    ("rctrl", mods::RIGHT_CTRL),
    ("rshift", mods::RIGHT_SHIFT),
    ("altgr", mods::RIGHT_ALT),
    ("rwin", mods::RIGHT_GUI),
    ("lctrl", mods::LEFT_CTRL),
    ("lshift", mods::LEFT_SHIFT),
    ("lalt", mods::LEFT_ALT),
    ("lwin", mods::LEFT_GUI),
    ("ralt", mods::RIGHT_ALT),
];

/// Other names an agent may use for a key. The ids are those of `keys`.
const ALIASES: [(&str, &str); 14] = [
    ("escape", "esc"),
    ("return", "enter"),
    ("del", "delete"),
    ("ins", "insert"),
    ("pageup", "pgup"),
    ("page-up", "pgup"),
    ("pagedown", "pgdn"),
    ("page-down", "pgdn"),
    ("capslock", "caps"),
    ("caps-lock", "caps"),
    ("printscreen", "print-screen"),
    ("spacebar", "space"),
    ("dash", "minus"),
    ("dot", "period"),
];

const MOUSE: [(&str, KeyActionInfo); 7] = [
    ("mouse-left", KeyActionInfo::Mouse { button: MouseButtonName::Left }),
    ("mouse-right", KeyActionInfo::Mouse { button: MouseButtonName::Right }),
    ("mouse-middle", KeyActionInfo::Mouse { button: MouseButtonName::Middle }),
    ("mouse-back", KeyActionInfo::Mouse { button: MouseButtonName::Back }),
    ("mouse-forward", KeyActionInfo::Mouse { button: MouseButtonName::Forward }),
    ("wheel-up", KeyActionInfo::Wheel { up: true }),
    ("wheel-down", KeyActionInfo::Wheel { up: false }),
];

/// The signs that have a name: what the key types, not where it is.
const SIGNS: [(&str, char); 12] = [
    ("minus", '-'),
    ("equal", '='),
    ("plus", '+'),
    ("lbracket", '['),
    ("rbracket", ']'),
    ("backslash", '\\'),
    ("semicolon", ';'),
    ("quote", '\''),
    ("grave", '`'),
    ("comma", ','),
    ("period", '.'),
    ("slash", '/'),
];

/// What `name` types, if it is a letter, a digit or a sign: of any alphabet.
fn character(name: &str) -> Option<char> {
    if let Some((_, c)) = SIGNS.iter().find(|(n, _)| *n == name) {
        return Some(*c);
    }
    let mut chars = name.chars();
    chars.next().filter(|c| chars.next().is_none() && !c.is_whitespace() && !c.is_control())
}

/// Windows' number of a key that layouts move around and shortcuts are named
/// by: Ctrl + Z is another position on a German keyboard, and on a Russian one
/// Ctrl + C is the key that types с.
fn windows_key(c: char) -> Option<u16> {
    match c {
        '-' => Some(0xBD),
        '=' | '+' => Some(0xBB),
        ',' => Some(0xBC),
        '.' => Some(0xBE),
        c if c.is_ascii_lowercase() || c.is_ascii_digit() => Some(c.to_ascii_uppercase() as u16),
        _ => None,
    }
}

fn modifier(name: &str) -> Option<u8> {
    MODIFIERS.iter().find(|(n, _)| *n == name).map(|(_, bit)| *bit)
}

/// The position that `name` is pressed at, with `modifiers` held. In a shortcut
/// a letter is a key; alone, or with Shift, it is what it types: on a Turkish
/// keyboard the key Windows calls I types ı, and i is another one.
fn position(name: &str, modifiers: u8, layout: &dyn Layout) -> Result<u8, String> {
    let id = ALIASES.iter().find(|(a, _)| *a == name).map_or(name, |(_, id)| id);
    let Some(c) = character(id) else {
        let u = usage_by_id(id).filter(|u| u.group != UsageGroup::Modifier);
        return u.map(|u| u.code).ok_or_else(|| format!("there is no key called '{}'", kb_agent::values::shown(name)));
    };
    if let Some(vk) = windows_key(c).filter(|_| modifiers & COMMANDS != 0) {
        let us = usage_by_id(if c == '+' { "equal" } else { id }).map(|u| u.code);
        return layout.key(vk).or(us).ok_or_else(|| format!("there is no key for '{c}'"));
    }
    let shift = modifiers & COMMANDS == 0 && modifiers & SHIFTS != 0;
    let capital = Some(c).filter(|c| shift && c.is_alphabetic()).map(|c| c.to_uppercase().collect::<Vec<_>>());
    let found = match capital.as_deref() {
        // A capital: Shift is held for it already.
        Some([c]) => layout.typing(*c).map(|(code, _)| code),
        Some(_) => None,
        None => layout.typing(c).filter(|(_, shift)| !shift).map(|(code, _)| code),
    };
    found.ok_or_else(|| format!("no key types '{c}' by itself on the user's keyboard layout"))
}

/// What a key with a quick action can send: the user would read a shortcut,
/// and their program would open. AltGr counts as the Ctrl + Alt that many
/// layouts send for it.
fn starts_an_action(modifiers: u8, code: u8) -> bool {
    let ctrl = modifiers & (mods::LEFT_CTRL | mods::RIGHT_CTRL | mods::RIGHT_ALT) != 0;
    let alt = modifiers & (mods::LEFT_ALT | mods::RIGHT_ALT) != 0;
    let shift = modifiers & (mods::LEFT_SHIFT | mods::RIGHT_SHIFT) != 0;
    ctrl && alt && shift && SHORTCUTS.contains(&code)
}

/// `ctrl+shift+m`, `f13`, `win`.
fn press(text: &str, layout: &dyn Layout) -> Result<AgentPress, String> {
    let parts: Vec<&str> = text.split('+').map(str::trim).collect();
    let (last, held) = parts.split_last().ok_or("there is nothing to press")?;
    let mut modifiers = 0;
    for name in held {
        modifiers |= modifier(name)
            .ok_or_else(|| format!("'{}' is not ctrl, shift, alt or win", kb_agent::values::shown(name)))?;
    }
    if let Some(bit) = modifier(last) {
        return Ok(AgentPress { modifiers: modifiers | bit, code: 0 });
    }
    let code = position(last, modifiers, layout)?;
    if starts_an_action(modifiers, code) {
        return Err("Ctrl+Alt+Shift with F1 to F11 is how Keymotion starts the user's own quick actions".into());
    }
    Ok(AgentPress { modifiers, code })
}

/// What `does` says.
pub fn action(does: &str, layout: &dyn Layout) -> Result<KeyActionInfo, String> {
    match does {
        "default" => return Ok(KeyActionInfo::Default),
        "nothing" => return Ok(KeyActionInfo::Disabled),
        _ => {}
    }
    if let Some((_, a)) = MOUSE.iter().find(|(name, _)| *name == does) {
        return Ok(*a);
    }
    if let Some(media) = CONSUMER.iter().find(|u| u.id == does) {
        return Ok(KeyActionInfo::Media { usage: media.code });
    }
    press(does, layout).map(|p| KeyActionInfo::Key { modifiers: p.modifiers, code: p.code })
}

/// What `macro` says: presses one after another, each let go before the next.
pub fn presses(text: &str, layout: &dyn Layout) -> Result<Vec<AgentPress>, String> {
    let all = text.split(',').map(|p| press(p, layout)).collect::<Result<Vec<_>, _>>()?;
    if all.len() > MAX_MACRO_PRESSES {
        return Err(format!("a macro has at most {MAX_MACRO_PRESSES} presses, so that the user can read them"));
    }
    Ok(all)
}

/// What a quick action is for. Never for which program, file, address or text:
/// an address has a path and a query, and a file its name.
const fn kind(opens: AgentKeyOpens) -> &'static str {
    match opens {
        AgentKeyOpens::Program => "opens-program",
        AgentKeyOpens::File => "opens-file",
        AgentKeyOpens::Folder => "opens-folder",
        AgentKeyOpens::Site => "opens-website",
        AgentKeyOpens::Text => "types-text",
        AgentKeyOpens::Focus => "focus-timer",
        AgentKeyOpens::Other => "quick-action",
    }
}

/// What a key does, in the words `does` takes. `opens`: it is one of the user's
/// quick actions. `types`: what the key it stands for types on their layout.
pub fn says(a: KeyActionInfo, opens: Option<AgentKeyOpens>, types: Option<char>, layout: &dyn Layout) -> String {
    if let Some(opens) = opens {
        return kind(opens).into();
    }
    match a {
        KeyActionInfo::Default => "default".into(),
        KeyActionInfo::Disabled => "nothing".into(),
        KeyActionInfo::Macro { .. } => "macro".into(),
        KeyActionInfo::Media { usage } => match CONSUMER.iter().find(|u| u.code == usage) {
            Some(u) => u.id.into(),
            None => "something else".into(),
        },
        KeyActionInfo::Mouse { .. } | KeyActionInfo::Wheel { .. } => {
            MOUSE.iter().find(|(_, m)| *m == a).map_or("something else", |(name, _)| name).into()
        }
        KeyActionInfo::Key { modifiers, code } => {
            let mut parts: Vec<&str> = (0..8)
                .filter(|bit| modifiers & (1 << bit) != 0)
                .filter_map(|bit| MODIFIERS.iter().find(|(_, m)| *m == 1 << bit).map(|(name, _)| *name))
                .collect();
            let typed;
            if code != 0 {
                let shortcut = modifiers & COMMANDS != 0;
                let mut moved = ('a'..='z').chain('0'..='9').chain(['-', '=', ',', '.']);
                let named = |c: &char| windows_key(*c).and_then(|vk| layout.key(vk)) == Some(code);
                let sign = if shortcut { moved.find(named).or(types) } else { types };
                typed = sign.map(|c| {
                    let name = SIGNS.iter().find(|(_, s)| *s == c).map(|(name, _)| name.to_string());
                    name.unwrap_or_else(|| c.to_string())
                });
                parts.push(typed.as_deref().unwrap_or_else(|| usage(code).map_or("something else", |u| u.id)));
            }
            parts.join("+")
        }
    }
}

/// A US keyboard.
#[cfg(test)]
pub struct Us;

#[cfg(test)]
impl Layout for Us {
    fn key(&self, _vk: u16) -> Option<u8> {
        None
    }
    fn typing(&self, c: char) -> Option<(u8, bool)> {
        let lower = c.to_ascii_lowercase();
        let id = SIGNS.iter().find(|(_, s)| *s == c).map_or_else(|| lower.to_string(), |(name, _)| name.to_string());
        Some((usage_by_id(&id)?.code, c.is_ascii_uppercase()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const US: &dyn Layout = &Us;

    /// Another layout: the keys it has elsewhere, and what they type. What it
    /// doesn't say is as on a US one, unless it has `no_latin`.
    struct Moved {
        keys: &'static [(char, u8)],
        types: &'static [(char, u8, bool)],
        no_latin: bool,
    }

    impl Layout for Moved {
        fn key(&self, vk: u16) -> Option<u8> {
            self.keys.iter().find(|(c, _)| u16::try_from(u32::from(*c)) == Ok(vk)).map(|(_, code)| *code)
        }
        fn typing(&self, c: char) -> Option<(u8, bool)> {
            let here = self.types.iter().find(|(t, ..)| *t == c).map(|(_, code, shift)| (*code, *shift));
            here.or_else(|| Us.typing(c).filter(|_| !self.no_latin))
        }
    }

    const TURKISH: Moved = Moved {
        keys: &[('I', 0x0C)],
        types: &[
            ('i', 0x34, false),
            ('ı', 0x0C, false),
            ('I', 0x0C, true),
            ('ş', 0x33, false),
            ('/', 0x24, true),
            ('.', 0x38, false),
        ],
        no_latin: false,
    };
    const GERMAN: Moved = Moved {
        keys: &[('Y', 0x1D), ('Z', 0x1C)],
        types: &[
            ('y', 0x1D, false),
            ('z', 0x1C, false),
            ('Z', 0x1C, true),
            ('/', 0x24, true),
            ('+', 0x30, false),
            ('ß', 0x2D, false),
        ],
        no_latin: false,
    };
    const RUSSIAN: Moved = Moved {
        keys: &[('C', 0x06)],
        types: &[('п', 0x0A, false), ('р', 0x0B, false), ('П', 0x0A, true)],
        no_latin: true,
    };

    fn key(modifiers: u8, code: u8) -> KeyActionInfo {
        KeyActionInfo::Key { modifiers, code }
    }

    #[test]
    fn what_an_agent_says_is_what_the_key_gets() {
        for (does, expected) in [
            ("default", KeyActionInfo::Default),
            ("nothing", KeyActionInfo::Disabled),
            ("mute", KeyActionInfo::Media { usage: 0xE2 }),
            ("play-pause", KeyActionInfo::Media { usage: 0xCD }),
            ("mouse-back", KeyActionInfo::Mouse { button: MouseButtonName::Back }),
            ("wheel-down", KeyActionInfo::Wheel { up: false }),
            ("m", key(0, 0x10)),
            ("ctrl+shift+m", key(0x03, 0x10)),
            ("win + shift + s", key(0x0A, 0x16)),
            ("altgr+q", key(0x40, 0x14)),
            ("f13", key(0, 0x68)),
            ("escape", key(0, 0x29)),
            ("kp-plus", key(0, 0x57)),
            ("win", key(0x08, 0)),
            ("ctrl+alt", key(0x05, 0)),
        ] {
            assert_eq!(action(does, US), Ok(expected), "{does}");
        }
        // None of these is an action: no word opens, runs or types anything.
        for bad in [
            "",
            "+",
            "ctrl+",
            "m+ctrl",
            "a b",
            "volume",
            "open:calc",
            "C:\\x.exe",
            "https://x.y",
            "text:hi",
            "fn",
            "fn+a",
            "macro",
        ] {
            assert!(action(bad, US).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn no_key_is_made_to_start_a_quick_action() {
        for bad in ["ctrl+alt+shift+f1", "rctrl+ralt+rshift+f11", "altgr+shift+f4", "ctrl+win+alt+shift+f2"] {
            assert!(action(bad, US).is_err_and(|e| e.contains("quick actions")), "{bad}");
            assert!(presses(&format!("a, {bad}"), US).is_err(), "{bad}");
        }
        for fine in ["ctrl+alt+shift+f12", "ctrl+shift+f1", "ctrl+alt+shift+a"] {
            assert!(action(fine, US).is_ok(), "{fine}");
        }
        // The app's other codes are media keys without a name here.
        for code in kb_winsys::action_keys::CODES {
            assert!(CONSUMER.iter().all(|u| u.code != code));
        }
    }

    #[test]
    fn a_shortcut_is_where_the_users_layout_has_its_letter() {
        // German: Y and Z have changed places.
        assert_eq!(action("ctrl+z", &GERMAN), Ok(key(0x01, 0x1C)));
        assert_eq!(says(key(0x01, 0x1C), None, Some('z'), &GERMAN), "ctrl+z");
        assert_eq!(says(key(0x01, 0x1D), None, Some('y'), &GERMAN), "ctrl+y");
        assert_eq!(action("kp1", &GERMAN), Ok(key(0, 0x59)), "a number of the pad is no letter");
        // By the key, not by what it types, wherever that is.
        assert_eq!(action("ctrl+i", &TURKISH), Ok(key(0x01, 0x0C)));
        assert_eq!(action("ctrl+c", &RUSSIAN), Ok(key(0x01, 0x06)));
        assert_eq!(says(key(0x01, 0x06), None, Some('с'), &RUSSIAN), "ctrl+c");
    }

    /// "git" came out as "gıt".
    #[test]
    fn a_macro_types_what_it_says_on_the_users_layout() {
        let codes = |text: &str, layout: &dyn Layout| {
            presses(text, layout).map(|all| all.iter().map(|p| (p.modifiers, p.code)).collect::<Vec<_>>())
        };
        assert_eq!(codes("g, i, t", &TURKISH), Ok(vec![(0, 0x0A), (0, 0x34), (0, 0x17)]));
        assert_eq!(codes("shift+i, ı, ş", &TURKISH), Ok(vec![(2, 0x0C), (0, 0x0C), (0, 0x33)]));
        assert_eq!(codes("z, y, plus", &GERMAN), Ok(vec![(0, 0x1C), (0, 0x1D), (0, 0x30)]));
        assert_eq!(codes("п, р, shift+п", &RUSSIAN), Ok(vec![(0, 0x0A), (0, 0x0B), (2, 0x0A)]));
        // What takes Shift or another alphabet is said, not pressed somewhere.
        for (text, layout, sign) in [
            ("slash", &TURKISH as &dyn Layout, "'/'"),
            ("c, d, /", &GERMAN, "'/'"),
            ("g, i, t", &RUSSIAN, "'g'"),
            ("ctrl+slash", &GERMAN, "'/'"),
            ("shift+ß", &GERMAN, "'ß'"),
        ] {
            let e = codes(text, layout).unwrap_err();
            assert!(e.contains(sign) && e.contains("keyboard layout"), "{text}: {e}");
        }
        assert_eq!(codes("enter, f5, kp1", &RUSSIAN), Ok(vec![(0, 0x28), (0, 0x3E), (0, 0x59)]), "no letters");
        // And back: what the key types there.
        assert_eq!(says(key(0, 0x34), None, Some('i'), &TURKISH), "i");
        assert_eq!(says(key(2, 0x38), None, Some('.'), &TURKISH), "shift+period");
        assert_eq!(says(key(0, 0x0A), None, Some('п'), &RUSSIAN), "п");
    }

    #[test]
    fn every_word_reads_back() {
        for u in CONSUMER {
            assert!(usage_by_id(u.id).is_none(), "{} is a key too", u.id);
            assert_eq!(says(action(u.id, US).unwrap(), None, None, US), u.id);
        }
        for (name, a) in MOUSE {
            assert_eq!((action(name, US), says(a, None, None, US)), (Ok(a), name.to_string()));
        }
        for u in kb_protocol::sonix::keymap::USAGES.iter().filter(|u| u.group != UsageGroup::Modifier) {
            assert_eq!(says(action(u.id, US).unwrap(), None, None, US), u.id);
        }
        for (alias, id) in ALIASES {
            assert!(usage_by_id(alias).is_none() && usage_by_id(id).is_some(), "{alias}");
        }
        for (sign, c) in SIGNS.iter().filter(|(sign, _)| *sign != "plus") {
            assert_eq!(usage_by_id(sign).unwrap().label.chars().next(), Some(*c), "{sign}");
        }
        for (name, _) in MODIFIERS {
            assert!(action(name, US).is_ok());
        }
        assert_eq!(says(key(0x0B, 0x16), None, None, US), "ctrl+shift+win+s");
        // What a key opens or types is never told, only that it does.
        let own = KeyActionInfo::Media { usage: 0x1D5 };
        assert_eq!(says(own, Some(AgentKeyOpens::Site), None, US), "opens-website");
        assert_eq!(
            says(key(0x07, 0x3A), Some(AgentKeyOpens::Text), None, US),
            "types-text",
            "in place of its shortcut"
        );
        assert_eq!(says(own, None, None, US), "something else");
    }

    #[test]
    fn a_macro_is_short_enough_to_read() {
        let p = |modifiers, code| AgentPress { modifiers, code };
        assert_eq!(presses("ctrl+k, ctrl+c,enter", US), Ok(vec![p(1, 0x0E), p(1, 0x06), p(0, 0x28)]));
        let long = vec!["a"; MAX_MACRO_PRESSES];
        assert_eq!(presses(&long.join(","), US).map(|p| p.len()), Ok(MAX_MACRO_PRESSES));
        assert!(presses(&[long.as_slice(), &["a"]].concat().join(","), US).is_err());
        for bad in ["", "a,", "mute", "mouse-left", "ctrl+k ctrl+c"] {
            assert!(presses(bad, US).is_err(), "{bad:?}");
        }
    }
}
