//! What the probe says: one JSON object per line with `--json`. `kb measure`
//! (crates/kb-cli/src/measure) reads the lines with these same types; it
//! takes this file in by its path.

// Each of the two programs uses a part of this file.
#![allow(dead_code)]

use serde::{Deserialize, Serialize};

/// One thing the probe saw, `ms` after it started.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Seen {
    pub ms: u64,
    #[serde(flatten)]
    pub what: What,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum What {
    /// The probe listens. `own`: it got the shortcut it sends to itself.
    Ready { shortcuts: Vec<Shortcut>, own: bool },
    /// A report of the keyboard's media keys. `codes`: the codes held down
    /// in it as Windows reads them, none once the key is let go; `null`
    /// when Windows does not know the report.
    Media { from: String, bytes: String, codes: Option<Vec<u16>> },
    /// One of the keys the measurement is about ([`watched_key`]).
    Key { from: String, key: String, down: bool },
    /// Any other key: that one was pressed, never which.
    OtherKey { from: String, down: bool },
    /// A registered shortcut arrived.
    Shortcut { shortcut: String },
    /// Another program's window is in front (its file name, no title).
    Front { program: String },
    /// Windows was locked or unlocked.
    Lock { locked: bool },
    /// The PC goes to sleep or woke up.
    Sleep { asleep: bool },
    /// A collection of the keyboard came or went.
    Plugged { from: String, on: bool },
    /// A program was opened for a key. `in_front`: its window came to the
    /// front, `after_ms` after the key.
    Opened { way: Way, program: String, in_front: bool, front: String, after_ms: u64 },
    /// Something the probe could not do.
    Failed { error: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Shortcut {
    pub shortcut: String,
    /// Windows gave it to the probe (no other program holds it).
    pub taken: bool,
}

/// What makes the probe open a program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Way {
    /// A media code no program knows, straight away.
    Code,
    /// A shortcut registered with Windows.
    Shortcut,
    /// The media code; the probe then sends itself a shortcut of its own
    /// and opens the program for that one.
    Own,
}

impl Way {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "code" => Some(Self::Code),
            "shortcut" => Some(Self::Shortcut),
            "own" => Some(Self::Own),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Code => "code",
            Self::Shortcut => "shortcut",
            Self::Own => "own",
        }
    }
}

/// The programs the probe may open, by the name a command gives: two of
/// Windows' own, one a Store app (Notepad) and one not (Character Map).
pub const PROGRAMS: [(&str, &str); 2] = [("notepad", "notepad.exe"), ("charmap", "charmap.exe")];

/// The keys the measurement is about, by their Windows key code: the test
/// shortcuts, the modifiers, and the number pad keys that carry the test.
/// Every other key stays unnamed ([`What::OtherKey`]): the probe must not
/// write down what its owner types. `extended`: the key's scan code has the
/// E0 prefix (the Delete key, not the number pad's).
pub fn watched_key(vk: u16, extended: bool) -> Option<&'static str> {
    Some(match vk {
        0x83 => "f20",
        0x77 => "f8",
        0x10 | 0xA0 | 0xA1 => "shift",
        0x11 | 0xA2 | 0xA3 => "ctrl",
        0x12 | 0xA4 | 0xA5 => "alt",
        0x5B | 0x5C => "win",
        0x6A => "num*",
        0x6B => "num+",
        0x6D => "num-",
        0x6F => "num/",
        0x6E => "num.",
        0x2E if !extended => "num.",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_reads_back() {
        let all = [
            What::Ready { shortcuts: vec![Shortcut { shortcut: "f20".into(), taken: true }], own: true },
            What::Media { from: "0C45:8009 MI_00 COL02".into(), bytes: "03 d0 01".into(), codes: Some(vec![0x1D0]) },
            What::Media { from: "0C45:FEFE COL03 BT".into(), bytes: "08 00 00".into(), codes: None },
            What::Key { from: "0C45:FEFE MI_00".into(), key: "f20".into(), down: false },
            What::OtherKey { from: "0C45:FEFE MI_00".into(), down: true },
            What::Shortcut { shortcut: "ctrl+alt+shift+f8".into() },
            What::Front { program: "Taskmgr.exe".into() },
            What::Lock { locked: true },
            What::Sleep { asleep: false },
            What::Plugged { from: "0C45:FEFE MI_01 COL02".into(), on: false },
            What::Opened {
                way: Way::Own,
                program: "notepad".into(),
                in_front: true,
                front: "Notepad.exe".into(),
                after_ms: 412,
            },
            What::Failed { error: "x".into() },
        ];
        for (i, what) in all.into_iter().enumerate() {
            let seen = Seen { ms: i as u64, what };
            let line = serde_json::to_string(&seen).unwrap();
            assert!(!line.contains('\n'));
            assert_eq!(serde_json::from_str::<Seen>(&line).unwrap(), seen, "{line}");
        }
    }

    /// The promise the owner is given: letters and digits are never named.
    #[test]
    fn typing_keys_have_no_name() {
        let letters_and_digits = (0x30..=0x39).chain(0x41..=0x5A).chain(0x60..=0x69);
        let the_rest = [0x08, 0x09, 0x0D, 0x20, 0xBA, 0xBB, 0xBC, 0xBD, 0xBE, 0xBF, 0xC0, 0xDB, 0xDC, 0xDD, 0xDE, 0xE2];
        for vk in letters_and_digits.chain(the_rest) {
            assert_eq!(watched_key(vk, false), None, "{vk:#04x}");
        }
        assert_eq!(watched_key(0x2E, true), None, "Delete is not the number pad's key");
        assert_eq!(watched_key(0x2E, false), Some("num."), "the number pad's, with Num Lock off");
    }

    #[test]
    fn ways_have_names() {
        for way in [Way::Code, Way::Shortcut, Way::Own] {
            assert_eq!(Way::parse(way.id()), Some(way));
        }
        assert_eq!(Way::parse("off"), None);
    }
}
