//! Windows' own shortcuts, ready to be put on a key (Key mapping › Quick
//! actions). The keyboard sends them by itself, like any shortcut a key is
//! given, so they work with Keymotion closed, over every connection and on
//! another computer. No code of ours runs when the key is pressed.
//!
//! A keyboard sends positions, not characters, so the key in each one is
//! looked up on the user's own layout (`kb_winsys::layout`).

use kb_protocol::sonix::keymap::mods::{LEFT_ALT, LEFT_CTRL, LEFT_GUI, LEFT_SHIFT};
use serde::Serialize;
use ts_rs::TS;

/// One ready-made shortcut, as a key would be given it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct WindowsShortcut {
    /// Stable id; the UI translates it.
    pub id: String,
    /// HID modifier bits.
    pub modifiers: u8,
    /// HID usage of the key, on this computer's layout.
    pub code: u8,
}

/// Id, modifiers, the key as Windows names it, and where a US layout has
/// it (used when Windows doesn't say).
const LIST: [(&str, u8, u16, u8); 11] = [
    ("desktop", LEFT_GUI, b'D' as u16, 0x07),
    ("lock", LEFT_GUI, b'L' as u16, 0x0F),
    ("shot", LEFT_GUI | LEFT_SHIFT, b'S' as u16, 0x16),
    ("emoji", LEFT_GUI, VK_OEM_PERIOD, 0x37),
    ("clipboard", LEFT_GUI, b'V' as u16, 0x19),
    ("explorer", LEFT_GUI, b'E' as u16, 0x08),
    ("windows", LEFT_GUI, VK_TAB, 0x2B),
    ("close", LEFT_ALT, VK_F4, 0x3D),
    ("copy", LEFT_CTRL, b'C' as u16, 0x06),
    ("paste", LEFT_CTRL, b'V' as u16, 0x19),
    ("cut", LEFT_CTRL, b'X' as u16, 0x1B),
];
const VK_TAB: u16 = 0x09;
const VK_F4: u16 = 0x73;
const VK_OEM_PERIOD: u16 = 0xBE;

/// The shortcuts for a layout: `usage_of` is where it has a key.
pub fn list(usage_of: impl Fn(u16) -> Option<u8>) -> Vec<WindowsShortcut> {
    LIST.iter()
        .map(|&(id, modifiers, vk, us)| WindowsShortcut { id: id.into(), modifiers, code: usage_of(vk).unwrap_or(us) })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kb_protocol::{aa, sonix::keymap::KeyAction};

    #[test]
    fn both_families_take_every_one() {
        let all = list(|_| None);
        for s in &all {
            let a = KeyAction::Key { mods: s.modifiers, code: s.code };
            assert_eq!(a.encode().unwrap(), [0x02, s.modifiers, s.code, 0x00], "{}", s.id);
            assert_eq!(aa::keymap::encode(a).unwrap(), [0x02, s.modifiers, s.code, 0x00], "{}", s.id);
        }
        let lock = all.iter().find(|s| s.id == "lock").unwrap();
        assert_eq!((lock.modifiers, lock.code), (0x08, 0x0F), "Win + L");
        let ids: std::collections::HashSet<_> = all.iter().map(|s| &s.id).collect();
        assert_eq!(ids.len(), all.len());
    }

    #[test]
    fn the_key_follows_the_layout() {
        // Turkish Q: the period is on the key US calls slash. Tab and F4
        // are on every layout where they are, so Windows isn't needed.
        let turkish = list(|vk| (vk == VK_OEM_PERIOD).then_some(0x38));
        let code = |id: &str| turkish.iter().find(|s| s.id == id).unwrap().code;
        assert_eq!((code("emoji"), code("desktop"), code("windows"), code("close")), (0x38, 0x07, 0x2B, 0x3D));
    }

    /// For the UI's browser-only stand-in, as dto.rs does for the rest.
    #[test]
    fn export_for_the_browser() {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/bindings/windows-shortcuts.json");
        std::fs::write(file, serde_json::to_string_pretty(&list(|_| None)).unwrap() + "\n").unwrap();
    }
}
