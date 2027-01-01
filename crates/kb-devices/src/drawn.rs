//! Keyboards that tell where their keys are. Their model has no drawing of
//! its own; once the keyboard has told, the same model with the drawing takes
//! its place ([`model`]), and everything that goes by a model's keys (the
//! pages, the records, the limits) works as for any other.

use crate::{boards, Geometry, KeySpec, Knob, Model, Rect};
use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};

/// A key as the keyboard tells it: its number there, the HID usage it sends
/// as it left the factory (0: nothing the app has a name for), and its place
/// in key units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToldKey {
    pub led: u8,
    pub hid: u8,
    pub place: Rect,
}

/// What a keyboard tells of its looks.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Told {
    pub keys: Vec<ToldKey>,
    pub knob: Option<Knob>,
    pub screen: Option<Rect>,
}

/// Most drawings made in one run of the app ([`model`] keeps them until it
/// ends). Nobody plugs in this many kinds of keyboard.
const MAX_DRAWINGS: usize = 32;

/// `base` with what its keyboard told, the same one each time. `None` when
/// most keys have no name of their own: then the codes don't mean what the app thinks, and
/// a drawing would be a guess.
pub fn model(base: &'static Model, told: &Told) -> Option<&'static Model> {
    type Made = (&'static str, Told, &'static Model);
    static MADE: Mutex<Vec<Made>> = Mutex::new(Vec::new());
    let mut made = MADE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, _, m)) = made.iter().find(|(id, t, _)| *id == base.id && t == told) {
        return Some(m);
    }
    let geometry = geometry(told)?;
    if made.len() >= MAX_DRAWINGS {
        return None;
    }
    let drawn = Model {
        key_count: geometry.keys.len() as u16,
        has_knob: geometry.knob.is_some(),
        geometry: Some(Arc::new(geometry)),
        ..base.clone()
    };
    let m: &'static Model = Box::leak(Box::new(drawn));
    made.push((base.id.as_str(), told.clone(), m));
    Some(m)
}

/// The drawing itself; `None` as for [`model`].
pub fn geometry(told: &Told) -> Option<Geometry> {
    let places = || told.keys.iter().map(|k| k.place).chain(told.screen).chain(told.knob.map(knob_place));
    let least = |of: fn(Rect) -> f32| places().map(of).fold(f32::INFINITY, f32::min);
    let most = |of: fn(Rect) -> f32| places().map(of).fold(0.0, f32::max);
    let (left, top) = (least(|r| r.x), least(|r| r.y));
    let mut used = HashSet::new();
    let (mut keys, mut named) = (Vec::with_capacity(told.keys.len()), 0);
    for k in &told.keys {
        let (id, label) = boards::key_name(k.hid).unwrap_or_default();
        // The pages find a key by its id: no two are the same. Twenty keys of
        // one name are no names either.
        let id = if !id.is_empty() && used.insert(id.clone()) {
            named += 1;
            id
        } else {
            format!("key-{}", k.led)
        };
        keys.push(KeySpec {
            id,
            label,
            led: k.led,
            aa: None,
            hid: k.hid,
            x: k.place.x - left,
            y: k.place.y - top,
            w: k.place.w,
            h: k.place.h,
        });
    }
    if named * 2 <= keys.len() {
        return None;
    }
    Some(Geometry {
        width: most(|r| r.x + r.w) - left,
        height: most(|r| r.y + r.h) - top,
        source: "told by the keyboard".into(),
        screen: told.screen.map(|r| Rect { x: r.x - left, y: r.y - top, ..r }),
        knob: told.knob.map(|k| Knob { x: k.x - left, y: k.y - top, d: k.d }),
        keys,
    })
}

fn knob_place(k: Knob) -> Rect {
    Rect { x: k.x, y: k.y, w: k.d, h: k.d }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> &'static Model {
        &crate::catalogue().unwrap()[0]
    }

    fn key(led: u8, hid: u8, x: f32, y: f32) -> ToldKey {
        ToldKey { led, hid, place: Rect { x, y, w: 1.0, h: 1.0 } }
    }

    #[test]
    fn a_told_keyboard_is_its_model_with_a_drawing() {
        // Esc, F1 and Fn, drawn from 2 keys to the right and 1 down; a knob.
        let told = Told {
            keys: vec![key(0, 0x29, 2.0, 1.0), key(1, 0x3A, 4.0, 1.0), key(21, 0xAF, 2.0, 2.25)],
            knob: Some(Knob { x: 6.0, y: 1.0, d: 1.0 }),
            screen: None,
        };
        let m = model(base(), &told).unwrap();
        let g = m.geometry.as_ref().unwrap();
        assert_eq!((m.id.as_str(), m.key_count, m.has_knob), (base().id.as_str(), 3, true));
        assert_eq!((g.width, g.height), (5.0, 2.25));
        let shown: Vec<_> = g.keys.iter().map(|k| (k.id.as_str(), k.label.as_str(), k.led, k.x, k.y)).collect();
        assert_eq!(shown[0], ("esc", "Esc", 0, 0.0, 0.0));
        assert_eq!((shown[1].0, shown[1].3), ("f1", 2.0));
        assert_eq!((shown[2].1, shown[2].4), ("Fn", 1.25));
        assert!(std::ptr::eq(m, model(base(), &told).unwrap()), "the same one each time");
        let other = Told { knob: None, ..told };
        assert!(!std::ptr::eq(m, model(base(), &other).unwrap()));
    }

    #[test]
    fn keys_without_a_name_have_a_number_and_most_need_a_name() {
        let mut told = Told {
            keys: vec![key(0, 0x29, 0.0, 0.0), key(1, 0x29, 1.0, 0.0), key(2, 0x3A, 2.0, 0.0)],
            ..Told::default()
        };
        let g = model(base(), &told).unwrap().geometry.clone().unwrap();
        assert_eq!(g.keys.iter().map(|k| k.id.as_str()).collect::<Vec<_>>(), ["esc", "key-1", "f1"]);
        // Half of them, whether the others have none or the same one again.
        for hid in [0, 0x29] {
            told.keys.truncate(3);
            told.keys.push(key(3, hid, 3.0, 0.0));
            assert!(model(base(), &told).is_none(), "{hid:02X}");
        }
        assert!(model(base(), &Told::default()).is_none());
    }
}
