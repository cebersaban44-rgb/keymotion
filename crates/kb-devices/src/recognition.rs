//! "What AJAZZ says" (plan Konu 3.5, C3): the keyboards AJAZZ's own tools
//! know, for a keyboard no model file drives. Recognition only: a name for
//! the card and a field for the report, never a write, a page or a guide
//! step. The table is `recognition.toml`, embedded; the app can lay a
//! newer, signed copy from Keymotion's Worker over it ([`Recognition::merged`]).

use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

const SOURCE: &str = include_str!("../recognition.toml");

/// The command family AJAZZ's tools use with a keyboard, as far as they say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
pub enum Family {
    /// FF13 / FF68, the AK980 PRO's firmware 1.06.
    #[serde(rename = "04")]
    Sonix04,
    /// FF68 / FF67, firmware 3.01 and the AK980 V2 PRO.
    #[serde(rename = "aa")]
    Aa,
    /// AJAZZ's tools list both, or none.
    #[serde(rename = "unknown")]
    #[default]
    Unknown,
}

/// A keyboard AJAZZ's tools know by its USB ids and name.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct UsbEntry {
    pub vid: u16,
    pub pid: u16,
    /// The USB product string, compared without case and outer spaces;
    /// none: AJAZZ gives the id one keyboard.
    #[serde(default)]
    pub product: Option<String>,
    /// AJAZZ's own name for it.
    pub name: String,
    /// The screen size AJAZZ's driver uploads; none: no screen.
    #[serde(default)]
    pub screen: Option<[u16; 2]>,
    #[serde(default)]
    pub family: Family,
    #[serde(default)]
    pub magnetic: bool,
}

/// A model or maker code from the "AA" device information.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Code {
    pub code: u16,
    pub name: String,
}

/// The whole table.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct Recognition {
    #[serde(default)]
    pub usb: Vec<UsbEntry>,
    #[serde(default)]
    pub codes: Vec<Code>,
    #[serde(default)]
    pub makers: Vec<Code>,
}

fn same_name(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

impl Recognition {
    /// The table built into this version.
    pub fn embedded() -> &'static Recognition {
        static TABLE: OnceLock<Recognition> = OnceLock::new();
        TABLE.get_or_init(|| toml::from_str(SOURCE).expect("recognition.toml parses (tested)"))
    }

    /// `newer`'s entries over this table's: the same keyboard (ids and
    /// name) or code takes the newer entry, new ones are added.
    pub fn merged(&self, newer: &Recognition) -> Recognition {
        let mut out = self.clone();
        for e in &newer.usb {
            let same = |x: &UsbEntry| {
                x.vid == e.vid
                    && x.pid == e.pid
                    && match (&x.product, &e.product) {
                        (Some(a), Some(b)) => same_name(a, b),
                        (None, None) => true,
                        _ => false,
                    }
            };
            match out.usb.iter_mut().find(|x| same(x)) {
                Some(x) => *x = e.clone(),
                None => out.usb.push(e.clone()),
            }
        }
        for (mine, theirs) in [(&mut out.codes, &newer.codes), (&mut out.makers, &newer.makers)] {
            for c in theirs {
                match mine.iter_mut().find(|x| x.code == c.code) {
                    Some(x) => *x = c.clone(),
                    None => mine.push(c.clone()),
                }
            }
        }
        out
    }

    /// The keyboard with these ids and this product string: the entry for
    /// exactly that name, else the id's only entry without a name.
    pub fn usb(&self, vid: u16, pid: u16, product: Option<&str>) -> Option<&UsbEntry> {
        let on_id = || self.usb.iter().filter(move |e| e.vid == vid && e.pid == pid);
        if let Some(p) = product {
            if let Some(e) = on_id().find(|e| e.product.as_deref().is_some_and(|n| same_name(n, p))) {
                return Some(e);
            }
        }
        let mut unnamed = on_id().filter(|e| e.product.is_none());
        match (unnamed.next(), unnamed.next()) {
            (Some(e), None) => Some(e),
            _ => None,
        }
    }

    /// AJAZZ's name for a model code.
    pub fn code(&self, code: u16) -> Option<&str> {
        self.codes.iter().find(|c| c.code == code).map(|c| c.name.as_str())
    }

    /// The maker a maker code stands for.
    pub fn maker(&self, code: u16) -> Option<&str> {
        self.makers.iter().find(|c| c.code == code).map(|c| c.name.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn the_embedded_table_reads_and_holds_no_duplicates() {
        let t = Recognition::embedded();
        assert!(t.usb.len() >= 20 && !t.codes.is_empty() && !t.makers.is_empty());
        let mut seen = HashSet::new();
        for e in &t.usb {
            let key = (e.vid, e.pid, e.product.as_deref().map(|p| p.trim().to_ascii_lowercase()));
            assert!(seen.insert(key), "{:04X}:{:04X} {:?} twice", e.vid, e.pid, e.product);
            assert!(!e.name.trim().is_empty());
            if let Some([w, h]) = e.screen {
                assert!(w > 0 && h > 0);
            }
        }
        let codes: HashSet<u16> = t.codes.iter().map(|c| c.code).collect();
        assert_eq!(codes.len(), t.codes.len(), "a code twice");
    }

    #[test]
    fn a_keyboard_is_found_by_its_ids_and_name() {
        let t = Recognition::embedded();
        let mk87 = t.usb(0x0C45, 0x8047, Some("AJAZZ KEYBOARD")).unwrap();
        assert_eq!((mk87.name.as_str(), mk87.screen, mk87.family), ("MK87", Some([240, 135]), Family::Aa));
        assert_eq!(t.usb(0x0C45, 0x8047, Some(" ajazz keyboard ")).map(|e| e.name.as_str()), Some("MK87"));
        // The same id under another name is another keyboard.
        assert_eq!(t.usb(0x0C45, 0x8009, Some("AK820")).map(|e| e.name.as_str()), Some("AK820 Pro"));
        assert_eq!(t.usb(0x0C45, 0x8009, Some("AK980 PRO")).map(|e| e.name.as_str()), Some("AK980 PRO"));
        assert!(t.usb(0x0C45, 0x8009, Some("USB KEYBOARD")).is_none());
        assert!(t.usb(0x0C45, 0x8009, None).is_none(), "no name: several keyboards on this id");
        assert!(t.usb(0x05AC, 0x024F, Some("AK650")).is_none(), "not from AJAZZ's own tools");
        assert!(t.usb(0x0C45, 0x8043, Some("AK980 MAX")).unwrap().magnetic);
        assert_eq!(t.code(18), Some("MK87"));
        assert_eq!(t.code(51), Some("AK980 PRO"));
        assert_eq!(t.maker(1), Some("AJAZZ"));
        assert_eq!(t.maker(8), None, "another brand");
    }

    #[test]
    fn a_newer_table_wins_and_adds() {
        let base = Recognition::embedded();
        let newer = Recognition {
            usb: vec![
                UsbEntry {
                    vid: 0x0C45,
                    pid: 0x8047,
                    product: Some("ajazz keyboard".into()),
                    name: "MK87 (screen)".into(),
                    screen: Some([240, 135]),
                    family: Family::Aa,
                    magnetic: false,
                },
                UsbEntry {
                    vid: 0x0C45,
                    pid: 0x8888,
                    product: None,
                    name: "AK999".into(),
                    screen: None,
                    family: Family::Unknown,
                    magnetic: false,
                },
            ],
            codes: vec![Code { code: 18, name: "MK87 V2".into() }, Code { code: 200, name: "AK999".into() }],
            makers: vec![],
        };
        let m = base.merged(&newer);
        assert_eq!(m.usb.len(), base.usb.len() + 1);
        assert_eq!(m.usb(0x0C45, 0x8047, Some("AJAZZ KEYBOARD")).map(|e| e.name.as_str()), Some("MK87 (screen)"));
        assert_eq!(m.usb(0x0C45, 0x8888, Some("whatever")).map(|e| e.name.as_str()), Some("AK999"));
        assert_eq!((m.code(18), m.code(200)), (Some("MK87 V2"), Some("AK999")));
    }
}
