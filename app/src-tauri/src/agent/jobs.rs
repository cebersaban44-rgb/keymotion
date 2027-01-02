//! What an agent says a key should do (`ctrl+shift+m`, `mute`), as the app's
//! own key action, and the other way round for `keymap list`.
//!
//! Nothing here opens or types anything: a program, a file, a web page and a
//! saved text have no word of their own, so no agent can ask for one. The
//! user gives keys those.

use crate::dto::{AgentPress, KeyActionInfo, MouseButtonName};
use kb_agent::protocol::MAX_MACRO_PRESSES;
use kb_protocol::sonix::keymap::{mods, usage, usage_by_id, UsageGroup, CONSUMER};
use kb_winsys::action_keys::SHORTCUTS;

/// Where the user's keyboard layout has a key, by Windows' number of it
/// (`kb_winsys::layout::usage_of`).
pub type Layout<'a> = &'a dyn Fn(u16) -> Option<u8>;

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

/// Windows' number of a key that layouts move around and shortcuts are named
/// by: Ctrl + Z is another position on a German keyboard.
fn windows_key(id: &str) -> Option<u16> {
    match id {
        "minus" => Some(0xBD),
        "equal" => Some(0xBB),
        "comma" => Some(0xBC),
        "period" => Some(0xBE),
        _ => match id.as_bytes() {
            [c] if c.is_ascii_lowercase() || c.is_ascii_digit() => Some(u16::from(c.to_ascii_uppercase())),
            _ => None,
        },
    }
}

fn modifier(name: &str) -> Option<u8> {
    MODIFIERS.iter().find(|(n, _)| *n == name).map(|(_, bit)| *bit)
}

/// The position that `name` is pressed at.
fn position(name: &str, layout: Layout) -> Option<u8> {
    let id = ALIASES.iter().find(|(a, _)| *a == name).map_or(name, |(_, id)| id);
    let u = usage_by_id(id).filter(|u| u.group != UsageGroup::Modifier)?;
    Some(windows_key(u.id).and_then(layout).unwrap_or(u.code))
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
fn press(text: &str, layout: Layout) -> Result<AgentPress, String> {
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
    let code =
        position(last, layout).ok_or_else(|| format!("there is no key called '{}'", kb_agent::values::shown(last)))?;
    if starts_an_action(modifiers, code) {
        return Err("Ctrl+Alt+Shift with F1 to F11 is how Keymotion starts the user's own quick actions".into());
    }
    Ok(AgentPress { modifiers, code })
}

/// What `does` says.
pub fn action(does: &str, layout: Layout) -> Result<KeyActionInfo, String> {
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
pub fn presses(text: &str, layout: Layout) -> Result<Vec<AgentPress>, String> {
    let all = text.split(',').map(|p| press(p, layout)).collect::<Result<Vec<_>, _>>()?;
    if all.len() > MAX_MACRO_PRESSES {
        return Err(format!("a macro has at most {MAX_MACRO_PRESSES} presses, so that the user can read them"));
    }
    Ok(all)
}

/// What a key does, in the words `does` takes. `named`: a macro or one of the
/// user's quick actions, whose name goes with it.
pub fn says(a: KeyActionInfo, named: bool, layout: Layout) -> String {
    match a {
        KeyActionInfo::Default => "default".into(),
        KeyActionInfo::Disabled => "nothing".into(),
        KeyActionInfo::Macro { .. } => "macro".into(),
        KeyActionInfo::Media { usage } => match CONSUMER.iter().find(|u| u.code == usage) {
            Some(u) => u.id.into(),
            // The app's own codes: what the key opens or types is on this
            // computer, and stays there.
            None if named => "quick-action".into(),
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
            if code != 0 {
                let moved = kb_protocol::sonix::keymap::USAGES
                    .iter()
                    .find(|u| windows_key(u.id).and_then(layout) == Some(code));
                parts.push(moved.or_else(|| usage(code)).map_or("something else", |u| u.id));
            }
            parts.join("+")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const US: Layout = &|_| None;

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
        let german: Layout = &|vk| match vk {
            0x59 => Some(0x1D),
            0x5A => Some(0x1C),
            _ => None,
        };
        assert_eq!(action("ctrl+z", german), Ok(key(0x01, 0x1C)));
        assert_eq!(says(key(0x01, 0x1C), false, german), "ctrl+z");
        assert_eq!(says(key(0x01, 0x1D), false, german), "ctrl+y");
        assert_eq!(action("kp1", german), Ok(key(0, 0x59)), "a number of the pad is no letter");
    }

    #[test]
    fn every_word_reads_back() {
        for u in CONSUMER {
            assert!(usage_by_id(u.id).is_none(), "{} is a key too", u.id);
            assert_eq!(says(action(u.id, US).unwrap(), false, US), u.id);
        }
        for (name, a) in MOUSE {
            assert_eq!((action(name, US), says(a, false, US)), (Ok(a), name.to_string()));
        }
        for u in kb_protocol::sonix::keymap::USAGES.iter().filter(|u| u.group != UsageGroup::Modifier) {
            assert_eq!(says(action(u.id, US).unwrap(), false, US), u.id);
        }
        for (alias, id) in ALIASES {
            assert!(usage_by_id(alias).is_none() && usage_by_id(id).is_some(), "{alias}");
        }
        for (name, _) in MODIFIERS {
            assert!(action(name, US).is_ok());
        }
        assert_eq!(says(key(0x0B, 0x16), false, US), "ctrl+shift+win+s");
        // What a key opens or types is never told, only that it does.
        let own = KeyActionInfo::Media { usage: 0x1D5 };
        assert_eq!((says(own, true, US), says(own, false, US)), ("quick-action".into(), "something else".into()));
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
