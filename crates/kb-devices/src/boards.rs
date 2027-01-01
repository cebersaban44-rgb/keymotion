//! Keyboards known from their makers' own drivers.
//!
//! The makers' Windows drivers and web drivers carry a description of every
//! keyboard they serve: its USB ids and name, its keys, its screen's size.
//! `boards.json` holds those facts (names and numbers only, no code or
//! pictures; how they were read: docs site, developers/adding-a-keyboard),
//! so that a keyboard is known before anyone sends its details. Nobody here
//! has tried these keyboards: every way of writing starts locked
//! ([`Model::tested`]).
//!
//! On every board described so far a key has the same light and keymap
//! index, in both families (`keys` in the file); what differs is which keys
//! a keyboard has and where they are.

use crate::{
    Capability, ConnectionKind, Geometry, KeySpec, Knob, ModeSpec, Model, ModelError, Protocol, Rect, ScreenSpec,
    SettingsSpec,
};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;

const SOURCE: &str = include_str!("../boards.json");

/// Places in the file are in twentieths of a key.
const UNIT: f32 = 20.0;

/// HID usage, light (= "04 xx" keymap) index, "AA" index, id, label.
#[derive(Deserialize)]
struct Key(u8, u8, u8, String, String);

/// HID usage, x, y, width, height.
#[derive(Deserialize)]
struct Place(u8, u16, u16, u16, u16);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    keys: Vec<Key>,
    layouts: Vec<Vec<Place>>,
    boards: Vec<Board>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Board {
    id: String,
    /// Its whole USB product string.
    name: String,
    /// The maker's name for it, where the product string does not say it
    /// ("AJAZZ KEYBOARD" is the MK87).
    #[serde(default)]
    title: Option<String>,
    family: Family,
    ids: Vec<(u16, u16)>,
    layout: usize,
    /// Width, height and most frames (0: not said).
    #[serde(default)]
    screen: Option<(u32, u32, u16)>,
    /// Magnetic switches ([`Model::magnetic`]).
    #[serde(default)]
    magnetic: bool,
    #[serde(default)]
    knob: bool,
    /// Those of its `ids` sold without lights: the maker's driver has no
    /// page for them.
    #[serde(default)]
    unlit: Vec<(u16, u16)>,
    /// Those of its `ids` whose key lights have one colour: the maker's
    /// driver offers no colour for them, of an effect or of a key.
    #[serde(default)]
    one_color: Vec<(u16, u16)>,
    /// Its lights are effects only: the maker's driver has no colours key by
    /// key for it.
    #[serde(default)]
    no_per_key: bool,
    /// USB id and the highest brightness and speed the maker's driver
    /// writes on it, for those where that isn't the family's 5.
    #[serde(default)]
    level_max: Vec<(u16, u16, u8)>,
    /// USB id and the family's effects the maker's driver doesn't show for
    /// it.
    #[serde(default)]
    no_effects: Vec<(u16, u16, Vec<u8>)>,
    /// USB id and the effects past the family's own that every program of
    /// the maker's shows for it.
    #[serde(default)]
    more_effects: Vec<(u16, u16, Vec<u8>)>,
    /// The maker's driver has no macro page for it.
    #[serde(default)]
    no_macros: bool,
    /// Its own settings, as its maker's program offers them. None where no
    /// program of its maker's was read, or it offers none.
    #[serde(default)]
    settings: Option<SettingsSpec>,
    /// Those of its `ids` the maker's driver offers none on, or is not known
    /// to.
    #[serde(default)]
    no_settings: Vec<(u16, u16)>,
    /// Its name, or its name and ids, are not enough to know it by
    /// ([`crate::choices`]).
    #[serde(default)]
    choice: bool,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Family {
    Ff13,
    Aa,
}

pub(crate) fn models() -> Result<Vec<Model>, ModelError> {
    let list: List = serde_json::from_str(SOURCE).map_err(|e| ModelError::Boards(e.to_string()))?;
    let keys: HashMap<u8, &Key> = list.keys.iter().map(|k| (k.0, k)).collect();
    let layouts = list.layouts.iter().map(|l| geometry(l, &keys).map(Arc::new)).collect::<Result<Vec<_>, _>>()?;
    let mut furnished = HashMap::new();
    list.boards
        .into_iter()
        .map(|b| {
            let plain = layouts.get(b.layout).ok_or_else(|| ModelError::Boards(format!("{}: no layout", b.id)))?;
            let size = b.screen.map(|(w, h, _)| (w, h));
            let geometry = if size.is_none() && !b.knob {
                plain.clone()
            } else {
                furnished
                    .entry((b.layout, size, b.knob))
                    .or_insert_with(|| Arc::new(furnish(plain, size, b.knob)))
                    .clone()
            };
            Ok(model(b, geometry))
        })
        .collect()
}

/// The id and the label of the key that sends this HID usage, as every
/// drawing has them.
pub(crate) fn key_name(hid: u8) -> Option<(String, String)> {
    static NAMES: std::sync::OnceLock<HashMap<u8, (String, String)>> = std::sync::OnceLock::new();
    let names = NAMES.get_or_init(|| {
        let list: Result<List, _> = serde_json::from_str(SOURCE);
        list.map(|l| l.keys.into_iter().map(|k| (k.0, (k.3, k.4))).collect()).unwrap_or_default()
    });
    // None of the listed keyboards has the right one.
    let right_win = || (hid == 0xE7).then(|| ("rwin".to_string(), "Win".to_string()));
    names.get(&hid).cloned().or_else(right_win)
}

/// The drawing with the keyboard's screen and knob. The drivers say that a
/// keyboard has them, not where; they are drawn where every keyboard whose
/// places we know has them: the knob in the top right corner, the screen
/// beside it in the top row, or, when the row is full, in the right column's
/// gap above the arrow keys. Where there is no free room, they are not drawn.
fn furnish(plain: &Geometry, screen: Option<(u32, u32)>, knob: bool) -> Geometry {
    let mut g = plain.clone();
    let free = |r: Rect| {
        let clear = |a: f32, b: f32, c: f32, d: f32| a + b <= c + 0.05 || c + d <= a + 0.05;
        r.x >= 0.0 && r.y >= 0.0 && plain.keys.iter().all(|k| clear(r.x, r.w, k.x, k.w) || clear(r.y, r.h, k.y, k.h))
    };
    let corner = Rect { x: plain.width - 1.0, y: 0.0, w: 1.0, h: 1.0 };
    g.knob = (knob && free(corner)).then_some(Knob { x: corner.x, y: corner.y, d: 1.0 });
    g.screen = screen.filter(|&(w, h)| w > 0 && h > 0).and_then(|(w, h)| {
        let shape = w as f32 / h as f32;
        let row_end = plain.keys.iter().filter(|k| k.y < 0.9).map(|k| k.x + k.w).fold(0.0, f32::max);
        let room = g.knob.map_or(plain.width, |k| k.x) - row_end;
        if room >= 0.99 {
            let w = shape.min(room - 0.1).min(3.0);
            let h = (w / shape).min(1.0);
            return Some(Rect { x: row_end + (room - w) / 2.0, y: (1.0 - h) / 2.0, w, h }).filter(|&r| free(r));
        }
        // Only on the compact boards: elsewhere nobody told us.
        if plain.keys.len() > 84 {
            return None;
        }
        let mut column: Vec<_> =
            plain.keys.iter().filter(|k| k.x + k.w > plain.width - 0.9).map(|k| (k.y, k.y + k.h)).collect();
        column.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (top, bottom) = column
            .windows(2)
            .map(|pair| (pair[0].1, pair[1].0))
            .max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)))
            .filter(|gap| gap.1 - gap.0 >= 0.9)?;
        let h = (1.0 / shape).min(bottom - top - 0.1);
        let w = (h * shape).min(1.0);
        let r = Rect { x: plain.width - (1.0 + w) / 2.0, y: (top + bottom - h) / 2.0, w, h };
        free(r).then_some(r)
    });
    g
}

fn geometry(places: &[Place], keys: &HashMap<u8, &Key>) -> Result<Geometry, ModelError> {
    let at = |v: u16| f32::from(v) / UNIT;
    let keys = places
        .iter()
        .map(|&Place(hid, x, y, w, h)| {
            let Key(_, led, aa, id, label) =
                keys.get(&hid).ok_or_else(|| ModelError::Boards(format!("no key for usage 0x{hid:02X}")))?;
            Ok(KeySpec {
                id: id.clone(),
                label: label.clone(),
                led: *led,
                aa: Some(*aa),
                hid,
                x: at(x),
                y: at(y),
                w: at(w),
                h: at(h),
            })
        })
        .collect::<Result<Vec<_>, ModelError>>()?;
    let far = |end: fn(&KeySpec) -> f32| keys.iter().map(end).fold(0.0, f32::max);
    Ok(Geometry {
        width: far(|k| k.x + k.w),
        height: far(|k| k.y + k.h),
        source: "maker's driver, key list".into(),
        screen: None,
        knob: None,
        keys,
    })
}

fn model(b: Board, geometry: Arc<Geometry>) -> Model {
    let (protocol, command, display) = match b.family {
        Family::Ff13 => (Protocol::SonixFf13, 0xFF13, 0xFF68),
        Family::Aa => (Protocol::AjazzAa, 0xFF68, 0xFF67),
    };
    let mut capabilities = vec![Capability::Lighting, Capability::PerKeyRgb, Capability::Keymap, Capability::Macros];
    if b.no_macros {
        capabilities.retain(|c| *c != Capability::Macros);
    }
    if b.no_per_key {
        capabilities.retain(|c| *c != Capability::PerKeyRgb);
    }
    if b.screen.is_some() {
        capabilities.extend([Capability::Clock, Capability::Screen]);
    }
    let settings = |id| b.settings.filter(|_| !b.magnetic && !b.no_settings.contains(&id));
    if b.settings.is_some() {
        capabilities.push(Capability::Options);
    }
    let modes = b
        .ids
        .iter()
        .map(|&(vid, pid)| ModeSpec {
            kind: ConnectionKind::Usb,
            protocol: None,
            vid,
            pid,
            product_contains: None,
            product_is: vec![b.name.clone()],
            command_usage_page: Some(command),
            display_usage_page: Some(display),
            ble_name_prefix: None,
            capabilities: capabilities
                .iter()
                .copied()
                .filter(|c| match c {
                    Capability::Lighting => !b.unlit.contains(&(vid, pid)),
                    Capability::PerKeyRgb => !b.unlit.contains(&(vid, pid)) && !b.one_color.contains(&(vid, pid)),
                    Capability::Options => settings((vid, pid)).is_some(),
                    _ => true,
                })
                .collect(),
            settings: settings((vid, pid)),
            one_color: b.one_color.contains(&(vid, pid)),
            level_max: b.level_max.iter().find(|l| (l.0, l.1) == (vid, pid)).map(|l| l.2),
            no_effects: effects_of(&b.no_effects, vid, pid),
            more_effects: effects_of(&b.more_effects, vid, pid),
            effects_known: true,
            per_key_reads: None,
            verified: false,
            verified_firmware: Vec::new(),
            verified_features: Vec::new(),
        })
        .collect();
    Model {
        layout: size_of(geometry.keys.len()).into(),
        key_count: geometry.keys.len() as u16,
        id: b.id,
        name: b.title.unwrap_or(b.name),
        vendor: String::new(),
        protocol,
        has_knob: b.knob,
        has_side_light: false,
        screen: b.screen.map(|(width, height, frames)| ScreenSpec {
            width,
            height,
            max_frames: (frames > 0).then_some(frames),
            pixel_format: "rgb565-le".into(),
            verified: false,
        }),
        modes,
        geometry: Some(geometry),
        indicators: Vec::new(),
        by_choice: b.choice,
        magnetic: b.magnetic,
    }
}

/// What `list` has for these USB ids.
fn effects_of(list: &[(u16, u16, Vec<u8>)], vid: u16, pid: u16) -> Vec<u8> {
    list.iter().find(|e| (e.0, e.1) == (vid, pid)).map(|e| e.2.clone()).unwrap_or_default()
}

/// How sellers call a keyboard with this many keys. Number pads and one-hand
/// keyboards have no such name.
fn size_of(keys: usize) -> &'static str {
    match keys {
        0..=57 => "",
        58..=64 => "60",
        65..=71 => "65",
        72..=84 => "75",
        85..=93 => "80",
        94..=102 => "98",
        _ => "100",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn the_list_is_whole() {
        let all = models().unwrap();
        assert!(all.len() > 800, "{}", all.len());
        let ids: HashSet<&str> = all.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids.len(), all.len(), "each id once");
        let mut seen = HashSet::new();
        for m in &all {
            assert!(m.id.starts_with(if m.by_choice { "choice-" } else { "board-" }), "{}", m.id);
            assert!(m.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'), "{}", m.id);
            assert!(!m.tested(), "{}", m.id);
            assert!(!m.modes.is_empty() && m.name.trim() == m.name && !m.name.is_empty(), "{}", m.id);
            for mode in &m.modes {
                let [product] = &mode.product_is[..] else { panic!("{}: one product string", m.id) };
                if m.by_choice {
                    continue;
                }
                assert!(
                    seen.insert((m.protocol, mode.vid, mode.pid, product.to_lowercase())),
                    "{}: nothing tells it from another",
                    m.id
                );
            }
        }
    }

    #[test]
    fn a_number_pad_is_not_called_60() {
        assert_eq!([17, 29, 57].map(size_of), ["", "", ""]);
        assert_eq!([58, 61, 64, 65, 81, 104].map(size_of), ["60", "60", "60", "65", "75", "100"]);
    }

    /// EPOMAKER sells the TH99 with an ISO-DE layout under the same product
    /// string as the ANSI one, with a USB id of its own: the two differ by
    /// the ISO keys.
    #[test]
    fn the_german_th99_has_its_own_keys() {
        let all = models().unwrap();
        let hids = |id: &str| -> HashSet<u8> {
            let m = all.iter().find(|m| m.id == id).unwrap();
            assert_eq!(
                (m.protocol, m.modes[0].product_is[0].as_str()),
                (Protocol::SonixFf13, "EPOMAKER TH99 Keyboard")
            );
            m.geometry.as_ref().unwrap().keys.iter().map(|k| k.hid).collect()
        };
        let de = hids("board-epomaker-th99-keyboard-0250");
        assert_eq!(de.len(), 99);
        assert!(de.contains(&0x64) && de.contains(&0x32), "the key by the left Shift, and # by Enter");
        assert!(!hids("board-epomaker-th99-keyboard").contains(&0x64));
    }

    /// One name, two keyboards that differ in how many frames their screen
    /// takes: more than its own may spoil the menu for good.
    #[test]
    fn each_nova75_has_its_own_frame_limit() {
        let all = models().unwrap();
        let most = |id: &str| {
            let m = all.iter().find(|m| m.id == id).unwrap();
            assert_eq!(m.modes[0].product_is, ["AULA-NOVA75"], "{id}");
            m.screen.as_ref().and_then(|s| s.max_frames)
        };
        assert_eq!((most("board-aula-nova75"), most("board-aula-nova75-274f")), (Some(107), Some(125)));
    }

    /// The maker's web driver has no macro page for these (2026-12-31).
    #[test]
    fn a_keyboard_without_macros_is_offered_none() {
        let all = models().unwrap();
        let macros = |id: &str| {
            let m = all.iter().find(|m| m.id == id).unwrap();
            m.modes.iter().all(|q| q.capabilities.contains(&Capability::Macros))
        };
        assert!(!macros("board-kd2-aa") && !macros("board-k980-aa-8800") && !macros("board-fk680-aa"));
        assert!(macros("board-k980-aa") && macros("board-epomaker-he80-aa"));
        assert_eq!(all.iter().filter(|m| !macros(&m.id)).count(), 7);
    }

    /// The AK820 MAX is sold without lights too, under a name of its own and
    /// under the same one (report 71; the maker's web driver, 2026-12-31).
    #[test]
    fn a_keyboard_without_lights_is_offered_none() {
        let all = models().unwrap();
        let lit = |id: &str, pid: u16| {
            let m = all.iter().find(|m| m.id == id).unwrap();
            let caps = &m.modes.iter().find(|q| q.pid == pid).unwrap().capabilities;
            assert!(caps.contains(&Capability::Keymap), "{id}: its keys can still be set");
            caps.contains(&Capability::Lighting) || caps.contains(&Capability::PerKeyRgb)
        };
        assert!(!lit("board-ak820-max-lightles-aa", 0x80B9));
        assert!(!lit("board-ak820max-aa", 0x809B));
        assert!(lit("board-ak820max-aa", 0x8033) && lit("board-ak820max-aa", 0x80B1));
        // The makers' shared package hides its light page for these.
        assert!(!lit("board-ajazz-alux75-aa", 0x80B8) && lit("board-ajazz-alux75-aa", 0x80BA));
        assert!(!lit("board-ajazz-ak680-max-aa", 0x8046));
    }

    /// Lights of one colour, or effects only (the makers' drivers,
    /// 2026-12-31): what is there stays offered, the rest is not.
    #[test]
    fn a_keyboard_with_plain_lights_is_offered_its_effects() {
        let all = models().unwrap();
        let mode = |id: &str, pid: u16| {
            let m = all.iter().find(|m| m.id == id).unwrap();
            m.modes.iter().find(|q| q.pid == pid).unwrap()
        };
        for (id, pid, one_color, per_key) in [
            ("board-nk87-bl-aa", 0x8016, true, false),
            // One name, sold with either kind.
            ("board-tk900-v2-aa", 0x8016, true, false),
            ("board-tk900-v2-aa", 0x80A1, false, true),
            ("board-eweadn-x87-aa", 0x8001, true, false),
            ("board-eweadn-x87-aa", 0x80B2, false, true),
            ("board-ajazz-sk98-aa", 0x800D, false, false),
        ] {
            let q = mode(id, pid);
            assert!(q.capabilities.contains(&Capability::Lighting), "{id}");
            assert_eq!(q.one_color, one_color, "{id} {pid:04X}");
            assert_eq!(q.capabilities.contains(&Capability::PerKeyRgb), per_key, "{id} {pid:04X}");
        }
        assert_eq!(
            (mode("board-x87pro-aa", 0x80A1).level_max, mode("board-x87pro-aa", 0x8802).level_max),
            (Some(4), None)
        );
        // The MK87.
        assert_eq!(mode("board-ajazz-keyboard-aa-8047", 0x8047).level_max, Some(6));
        assert_eq!(mode("board-nk87-bl-aa", 0x8016).no_effects, [6, 8]);
        assert_eq!(mode("board-eweadn-x87-aa", 0x8001).no_effects, [6, 7, 8]);
        assert!(mode("board-eweadn-x87-aa", 0x80B2).no_effects.is_empty());
        assert_eq!(mode("board-cd108-hb-aa", 0x8006).no_effects.len(), 9);
        let sk98: Vec<u8> = (0..20).filter(|m| !mode("board-ajazz-sk98-aa", 0x800D).no_effects.contains(m)).collect();
        assert_eq!(sk98, [0, 2, 9, 13, 14, 19]);
        assert_eq!(mode("board-ajazz-sk98-aa", 0x800D).more_effects, (26..=33).collect::<Vec<u8>>());
        let more = all.iter().filter(|m| m.modes.iter().any(|q| q.more_effects == [23, 24, 25])).count();
        assert!(more >= 179, "{more}");
        // Another maker's record of the same name and id lists none.
        assert!(mode("board-epomaker-th65-aa", 0x8011).more_effects.is_empty());
        assert_eq!(mode("board-epomaker-th65-aa", 0x8012).more_effects, [23, 24, 25]);
        assert!(mode("board-x87-aa", 0x80B2).more_effects.is_empty());
        let six = all.iter().filter(|m| m.modes.iter().any(|q| q.level_max == Some(6))).count();
        assert!(six >= 308, "{six}");
        for m in &all {
            for q in m.modes.iter().filter(|q| q.one_color) {
                assert!(!q.capabilities.contains(&Capability::PerKeyRgb), "{}", m.id);
            }
            for q in &m.modes {
                assert!(q.level_max.is_none_or(|l| l == 4 || l == 6), "{}: 5 is the family's", m.id);
                // "Off" is everyone's, and the family's effects end at 19.
                assert!(q.no_effects.iter().all(|e| (1..20).contains(e)) && q.no_effects.is_sorted(), "{}", m.id);
                assert!(q.more_effects.iter().all(|e| (23..=33).contains(e)) && q.more_effects.is_sorted(), "{}", m.id);
                let plain = q.level_max.is_none() && q.no_effects.is_empty() && q.more_effects.is_empty();
                assert!(plain || m.protocol_of(q) == Protocol::AjazzAa, "{}: not measured there", m.id);
            }
        }
    }

    /// Four keyboards whose maker mistyped a key's code: it is drawn, with
    /// the index every other keyboard has for it.
    #[test]
    fn a_key_with_a_mistyped_code_is_drawn() {
        let all = models().unwrap();
        for (id, hid, aa) in [
            ("board-k68-aa-2713", 0x4A, 104),
            ("board-womier-m98-aa", 0x4A, 104),
            ("board-k980-aa", 0x4A, 104),
            ("board-k980-aa", 0x4D, 107),
            ("board-sz75-aa", 0x4D, 107),
        ] {
            let g = all.iter().find(|m| m.id == id).unwrap().geometry.as_ref().unwrap();
            assert_eq!(g.keys.iter().find(|k| k.hid == hid).and_then(|k| k.aa), Some(aa), "{id}");
        }
    }

    /// Their own settings, as their makers' programs offer them (67 programs,
    /// 2026-12-31).
    #[test]
    fn a_keyboards_settings_are_its_makers() {
        let all = models().unwrap();
        let of = |id: &str| all.iter().find(|m| m.id == id).unwrap().modes[0].settings.unwrap();
        let spec = |sleep, sleep_default| SettingsSpec { sleep, sleep_default };
        assert_eq!(of("board-aks075"), spec(Some([1, 5, 30]), 2));
        assert_eq!(of("board-epomaker-ea75"), spec(Some([1, 5, 30]), 1));
        assert_eq!(of("choice-attack-shark-x66"), spec(Some([2, 5, 30]), 2), "its program says 2 minutes");
        // Its program hides the sleep time; these are sold on a cable only.
        for id in ["choice-womier-f87", "board-ajazz-ak980", "board-akl982-pro", "board-galaxy80-rgb"] {
            assert_eq!(of(id).sleep, None, "{id}");
        }
        // Their makers' programs are of an older make: other things are on
        // the same page. Three keyboards of that make (AULA F98, Womier WK61
        // V2, AJAZZ AK832 Pro) are "Gaming Keyboard" on 05AC:024F, and so are
        // the three choices: an owner who picks the wrong one gets no page
        // either. And where the 2.4 GHz receiver has the keyboard's own name
        // and ids, nothing tells that a write goes over the cable.
        let older = ["board-kg991w-usb-keyboard", "board-aula-f98pro", "board-infi75", "board-ek68", "board-kw75"];
        let alike = ["choice-womier-m90", "choice-womier-sk80-pro", "choice-womier-wk60"];
        let receiver = ["board-atom-pro79", "board-atom-pro97"];
        for id in older.into_iter().chain(alike).chain(receiver) {
            assert!(all.iter().find(|m| m.id == id).unwrap().modes[0].settings.is_none(), "{id}");
        }
        // The "AA" family's: AJAZZ's web driver says on which ids.
        let ids = |id: &str| -> Vec<u16> {
            let m = all.iter().find(|m| m.id == id).unwrap();
            m.modes.iter().filter(|q| q.settings.is_some()).map(|q| q.pid).collect()
        };
        assert_eq!(ids("board-ak980-pro-aa"), [0x8802], "not on 0x8029");
        assert_eq!(ids("board-langtu-t87-usb-aa"), [0x8008]);
        for m in &all {
            for q in &m.modes {
                assert_eq!(q.settings.is_some(), q.capabilities.contains(&Capability::Options), "{}", m.id);
                if let Some(s) = q.settings {
                    assert!(!m.magnetic, "{}: the same bytes say how its keys feel", m.id);
                    if m.protocol == Protocol::AjazzAa {
                        // The keyboard says what it holds, in minutes.
                        assert_eq!(s, spec(None, 2), "{}", m.id);
                        continue;
                    }
                    assert!((1..=3).contains(&s.sleep_default), "{}", m.id);
                    assert!(s.sleep.is_none_or(|[a, b, c]| 0 < a && a < b && b < c), "{}", m.id);
                }
            }
        }
    }

    /// SONiX's 2.4 GHz receivers sit on `0C45:FExx`: the list is for the
    /// cable, where such an id would be a keyboard that isn't there.
    #[test]
    fn no_receiver_is_on_the_list() {
        for m in models().unwrap() {
            assert!(m.modes.iter().all(|q| q.vid != 0x0C45 || q.pid >> 8 != 0xFE), "{}", m.id);
        }
    }

    /// One name on one id for a keyboard with magnetic switches and one
    /// without: whichever the user picks counts as magnetic.
    #[test]
    fn a_choice_that_may_be_magnetic_is_treated_as_magnetic() {
        let keys = |m: &Model| m.magnetic;
        let mut told: HashMap<(Protocol, u16, u16, String), bool> = HashMap::new();
        for m in models().unwrap().iter().filter(|m| m.by_choice) {
            for q in &m.modes {
                let name = (m.protocol, q.vid, q.pid, q.product_is[0].to_lowercase());
                assert_eq!(*told.entry(name).or_insert_with(|| keys(m)), keys(m), "{}", m.id);
            }
        }
    }

    /// The rule against the keyboards whose screen and knob places are known.
    #[test]
    fn the_screen_and_the_knob_are_drawn_where_they_are() {
        let mut screens = 0;
        for m in crate::described() {
            let (Some(real), Some(screen)) = (&m.geometry, &m.screen) else { continue };
            let plain = Geometry { screen: None, knob: None, ..(**real).clone() };
            let drawn = furnish(&plain, Some((screen.width, screen.height)), m.has_knob);
            assert_eq!(drawn.knob.is_some(), real.knob.is_some(), "{}", m.id);
            if let (Some(a), Some(b)) = (drawn.knob, real.knob) {
                assert!((a.x - b.x).abs() < 0.5 && (a.y - b.y).abs() < 0.5, "{}: {a:?}, really {b:?}", m.id);
            }
            if let Some(b) = real.screen {
                let a = drawn.screen.unwrap_or_else(|| panic!("{}: no screen drawn", m.id));
                let inside = |at: f32, from: f32, long: f32| at > from && at < from + long;
                assert!(
                    inside(a.x + a.w / 2.0, b.x, b.w) && inside(a.y + a.h / 2.0, b.y, b.h),
                    "{}: {a:?}, really {b:?}",
                    m.id
                );
                screens += 1;
            }
        }
        assert!(screens >= 6, "{screens}");
    }

    /// The same keyboard in a model file and in the list would be two
    /// answers to one question: the model file's is the one to keep.
    #[test]
    fn a_model_file_is_not_repeated() {
        for m in models().unwrap() {
            for mode in &m.modes {
                for file in crate::described().iter().flat_map(|f| f.modes.iter().map(move |q| (f, q))) {
                    let same = (file.1.vid, file.1.pid) == (mode.vid, mode.pid)
                        && file.0.protocol_of(file.1) == m.protocol
                        && file.1.kind == ConnectionKind::Usb;
                    let product = mode.product_is[0].to_ascii_lowercase();
                    let named = file.1.product_is.iter().any(|n| n.eq_ignore_ascii_case(&product))
                        || file.1.product_contains.as_ref().is_some_and(|n| product.contains(&n.to_ascii_lowercase()));
                    assert!(!(same && named), "{} is {}", m.id, file.0.id);
                }
            }
        }
    }
}
