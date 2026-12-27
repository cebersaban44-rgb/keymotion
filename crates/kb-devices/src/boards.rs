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
    Capability, ConnectionKind, Geometry, KeySpec, ModeSpec, Model, ModelError, Protocol, ScreenSpec, FULL_SCREEN,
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
    /// Magnetic switches: its keymap also holds how far a key travels.
    #[serde(default)]
    magnetic: bool,
    #[serde(default)]
    knob: bool,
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
    list.boards.into_iter().map(|b| model(b, &layouts)).collect()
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

fn model(b: Board, layouts: &[Arc<Geometry>]) -> Result<Model, ModelError> {
    let geometry = layouts.get(b.layout).ok_or_else(|| ModelError::Boards(format!("{}: no layout", b.id)))?.clone();
    let (protocol, command, display) = match b.family {
        Family::Ff13 => (Protocol::SonixFf13, 0xFF13, 0xFF68),
        Family::Aa => (Protocol::AjazzAa, 0xFF68, 0xFF67),
    };
    let mut capabilities = vec![Capability::Lighting, Capability::PerKeyRgb];
    // On magnetic switches the same tables may hold more than assignments:
    // not written until one was looked at.
    if !b.magnetic {
        capabilities.extend([Capability::Keymap, Capability::Macros]);
    }
    if let Some((width, height, _)) = b.screen {
        capabilities.push(Capability::Clock);
        if (width, height) == FULL_SCREEN {
            capabilities.push(Capability::Screen);
        }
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
            capabilities: capabilities.clone(),
            verified: false,
            verified_firmware: Vec::new(),
            verified_features: Vec::new(),
        })
        .collect();
    Ok(Model {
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
    })
}

/// How sellers call a keyboard with this many keys.
fn size_of(keys: usize) -> &'static str {
    match keys {
        0..=64 => "60",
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
            assert!(m.id.starts_with("board-"), "{}", m.id);
            assert!(m.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'), "{}", m.id);
            assert!(!m.tested(), "{}", m.id);
            assert!(!m.modes.is_empty() && m.name.trim() == m.name && !m.name.is_empty(), "{}", m.id);
            for mode in &m.modes {
                let [product] = &mode.product_is[..] else { panic!("{}: one product string", m.id) };
                assert!(
                    seen.insert((m.protocol, mode.vid, mode.pid, product.to_lowercase())),
                    "{}: nothing tells it from another",
                    m.id
                );
            }
        }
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
