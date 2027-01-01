//! Which ways of writing are open on a keyboard because owners saw them work
//! (`proofs.toml`).
//!
//! A name on the box is not enough to carry one owner's result to another's
//! keyboard: one name is sold with different insides. What counts is the
//! command family (its channel's layout is checked before anything is sent,
//! kb-core `shape`), the model, the USB id and the firmware. Three rings:
//!
//! 1. [`Ring::Same`]: model, USB id and firmware are the same. One owner.
//! 2. [`Ring::Model`]: the same model on another firmware or id. One owner
//!    for what is seen at once ([`Way::seen_at_once`]); two for keys, where a
//!    mistake makes the keyboard type something else.
//! 3. [`Ring::Family`]: another model of the family whose keys the makers'
//!    own drivers describe. Three different models; five for keys.
//!
//! Keyboards with magnetic switches have the first ring alone, and their
//! owners' results count for no other model: only one such model's owner has
//! answered so far.
//!
//! Left to the test guide, whatever owners of other models said: keyboards
//! the user picked from drawings, keyboards known by their command family
//! alone, and the keyboard's own settings on another model than the owners'.
//! A picture goes only to a screen of a size an owner in the family saw work.
//!
//! In a family whose results don't carry (`Facts::results_carry`) none of the
//! rings counts: everybody tries their own keyboard with the guide, after
//! reading what may go wrong.

use crate::{Capability, ConnectionKind, ModeSpec, Model, ModelError, Protocol};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

const SOURCE: &str = include_str!("../proofs.toml");

/// A way of writing to a keyboard (kb-features `UnlockStep`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Way {
    Effect,
    Live,
    PerKey,
    Keymap,
    Macros,
    Screen,
    Clock,
    Restore,
    Settings,
    MoreEffects,
}

impl Way {
    pub const ALL: [Way; 10] = [
        Way::Effect,
        Way::Live,
        Way::PerKey,
        Way::Keymap,
        Way::Macros,
        Way::Screen,
        Way::Clock,
        Way::Restore,
        Way::Settings,
        Way::MoreEffects,
    ];

    /// Whether the user sees at once that it went wrong, and nothing on the
    /// keyboard stays changed by it. Putting a backup back writes the keys.
    pub fn seen_at_once(self) -> bool {
        !matches!(self, Way::Keymap | Way::Macros | Way::Restore | Way::Settings)
    }
}

/// How close the owners' keyboards are to this one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Ring {
    Same,
    Model,
    Family,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    proof: Vec<Proof>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Proof {
    model: String,
    family: Protocol,
    usb: (u16, u16),
    firmware: u16,
    owner: String,
    works: BTreeSet<Way>,
}

fn parse() -> Result<Vec<Proof>, ModelError> {
    toml::from_str::<File>(SOURCE).map(|f| f.proof).map_err(|source| ModelError::Parse { file: "proofs.toml", source })
}

fn proofs() -> &'static [Proof] {
    static PROOFS: OnceLock<Vec<Proof>> = OnceLock::new();
    // A file that doesn't parse opens nothing (a test keeps it whole).
    PROOFS.get_or_init(|| parse().unwrap_or_default())
}

/// Whether any owner saw something work on `model`.
pub fn any(model: &Model) -> bool {
    proofs().iter().any(|p| p.model == model.id)
}

/// The ways of writing owners' results open on this keyboard, and how near
/// those keyboards are. Only what the keyboard offers.
pub fn proven(model: &Model, mode: &ModeSpec, firmware: Option<u16>) -> BTreeMap<Way, Ring> {
    if mode.kind != ConnectionKind::Usb || model.by_choice {
        return BTreeMap::new();
    }
    let family = model.protocol_of(mode);
    Way::ALL
        .into_iter()
        .filter(|&way| offered(mode, way))
        .filter_map(|way| Some((way, ring(proofs(), model, mode, firmware, family, way)?)))
        .collect()
}

fn offered(mode: &ModeSpec, way: Way) -> bool {
    let has = |c| mode.capabilities.contains(&c);
    match way {
        Way::Effect | Way::Live => has(Capability::Lighting),
        Way::PerKey => has(Capability::PerKeyRgb),
        Way::Keymap => has(Capability::Keymap),
        Way::Macros => has(Capability::Macros),
        Way::Screen => has(Capability::Screen),
        Way::Clock => has(Capability::Clock),
        Way::Restore => has(Capability::Keymap),
        Way::Settings => has(Capability::Options),
        Way::MoreEffects => has(Capability::Lighting) && !mode.more_effects.is_empty(),
    }
}

fn ring(
    proofs: &[Proof],
    model: &Model,
    mode: &ModeSpec,
    firmware: Option<u16>,
    family: Protocol,
    way: Way,
) -> Option<Ring> {
    if !family.facts().results_carry {
        return None;
    }
    // The extra effects are not the same ones on every keyboard.
    let alike = move |p: &&Proof| way != Way::MoreEffects || more_effects_of(p) == Some(&mode.more_effects);
    let worked = || proofs.iter().filter(move |p| p.family == family && p.works.contains(&way)).filter(alike);
    let own = || worked().filter(|p| p.model == model.id);
    let same = || own().filter(|p| p.usb == (mode.vid, mode.pid) && Some(p.firmware) == firmware);
    if same().next().is_some() {
        return Some(Ring::Same);
    }
    if model.magnetic {
        return None;
    }
    let owners = own().map(|p| p.owner.as_str()).collect::<BTreeSet<_>>().len();
    if owners >= if way.seen_at_once() { 1 } else { 2 } {
        return Some(Ring::Model);
    }
    // A keyboard without a drawing has no keys a maker described. Settings
    // stay on the keyboard, and most can't say what they hold: each model's
    // first owner tries them.
    if model.geometry.is_none() || way == Way::Settings {
        return None;
    }
    let others = || worked().filter(|p| !known(&p.model).is_some_and(|m| m.magnetic));
    let screen_of = |p: &Proof| known(&p.model).and_then(size);
    if way == Way::Screen && !others().any(|p| screen_of(p) == size(model) && size(model).is_some()) {
        return None;
    }
    let models = others().map(|p| p.model.as_str()).collect::<BTreeSet<_>>().len();
    (models >= if way.seen_at_once() { 3 } else { 5 }).then_some(Ring::Family)
}

fn more_effects_of(p: &Proof) -> Option<&'static Vec<u8>> {
    known(&p.model)?.modes.iter().find(|q| (q.vid, q.pid) == p.usb).map(|q| &q.more_effects)
}

fn size(model: &Model) -> Option<(u32, u32)> {
    model.screen.as_ref().map(|s| (s.width, s.height))
}

fn known(id: &str) -> Option<&'static Model> {
    crate::catalogue().ok()?.iter().find(|m| m.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalogue;

    fn model(id: &str) -> &'static Model {
        catalogue().unwrap().iter().find(|m| m.id == id).unwrap_or_else(|| panic!("{id}"))
    }

    fn usb(m: &'static Model, pid: u16, family: Protocol) -> &'static ModeSpec {
        m.modes
            .iter()
            .find(|q| q.kind == ConnectionKind::Usb && q.pid == pid && m.protocol_of(q) == family)
            .unwrap_or_else(|| panic!("{} {pid:04X}", m.id))
    }

    fn open(m: &'static Model, pid: u16, family: Protocol, firmware: u16) -> BTreeMap<Way, Ring> {
        proven(m, usb(m, pid, family), Some(firmware))
    }

    const SEEN: [Way; 5] = [Way::Effect, Way::Live, Way::PerKey, Way::Screen, Way::Clock];
    const KEYS: [Way; 2] = [Way::Keymap, Way::Macros];

    #[test]
    fn every_entry_is_about_a_keyboard_we_know_and_what_it_has() {
        let all = parse().unwrap();
        let mut once = BTreeSet::new();
        for p in &all {
            let m = model(&p.model);
            let mode = usb(m, p.usb.1, p.family);
            assert_eq!(mode.vid, p.usb.0, "{}", p.model);
            assert!(!p.works.is_empty() && p.works.iter().all(|&w| offered(mode, w)), "{}: {:?}", p.model, p.works);
            assert!(once.insert((&p.model, p.usb, p.firmware, &p.owner)), "{} twice", p.model);
        }
        // One person is one person, whichever keyboard: no owner is on two
        // models, or a ring would count them twice.
        for p in &all {
            assert!(all.iter().all(|q| q.owner != p.owner || q.model == p.model), "owner {}", p.owner);
        }
    }

    #[test]
    fn the_same_keyboard_needs_one_owner() {
        let m = model("ajazz-ak980-pro");
        let on_307 = open(m, 0x8039, Protocol::AjazzAa, 0x0307);
        let tried = Way::ALL.iter().filter(|w| !matches!(w, Way::Settings | Way::MoreEffects));
        assert!(tried.clone().all(|w| on_307.get(w) == Some(&Ring::Same)), "{on_307:?}");
        // Keys on 3.01: one owner of the model on another firmware is not two.
        let on_301 = open(m, 0x8039, Protocol::AjazzAa, 0x0301);
        assert!(SEEN.iter().all(|w| on_301.get(w) == Some(&Ring::Same)));
        assert!(KEYS.iter().all(|w| !on_301.contains_key(w)), "{on_301:?}");
    }

    #[test]
    fn the_ak820_pro_is_open_on_every_firmware_and_both_ids() {
        let m = model("ajazz-ak820-pro");
        for (pid, firmware) in [(0x8009, 0x0111), (0x8009, 0x0114), (0x8009, 0x0120), (0x800A, 0x0110)] {
            let o = open(m, pid, Protocol::SonixFf13, firmware);
            assert!(SEEN.iter().chain(&KEYS).all(|w| o.contains_key(w)), "{pid:04X} {firmware:04X}: {o:?}");
        }
        let other = open(m, 0x800A, Protocol::SonixFf13, 0x0110);
        assert_eq!(other[&Way::Keymap], Ring::Model);
    }

    #[test]
    fn the_v2_pro_has_what_is_seen_at_once_and_waits_with_its_keys() {
        let m = model("ajazz-ak980-v2-pro");
        for firmware in [0x0129, 0x0133] {
            let o = open(m, 0x8802, Protocol::AjazzAa, firmware);
            assert!(SEEN.iter().all(|w| o.contains_key(w)), "{o:?}");
            assert!(KEYS.iter().all(|w| !o.contains_key(w)), "{o:?}");
        }
    }

    /// The first magnetic keyboard with an owner's results: they open the
    /// same model on the same firmware, and nothing else.
    #[test]
    fn a_magnetic_keyboards_results_stay_with_its_model_and_firmware() {
        let he80 = model("board-epomaker-he80-aa");
        assert!(he80.magnetic);
        let on_116 = open(he80, 0x8092, Protocol::AjazzAa, 0x0116);
        let all = [Way::Effect, Way::Live, Way::PerKey, Way::Keymap, Way::Macros, Way::Restore];
        assert_eq!(on_116, all.map(|w| (w, Ring::Same)).into());
        assert!(open(he80, 0x8092, Protocol::AjazzAa, 0x0117).is_empty());
        assert!(proven(he80, usb(he80, 0x8092, Protocol::AjazzAa), None).is_empty());
        for m in catalogue().unwrap().iter().filter(|m| m.magnetic && m.id != he80.id) {
            assert!(m.modes.iter().all(|q| proven(m, q, Some(0x0116)).is_empty()), "{}", m.id);
        }
        // Nor is it one of the models that open their family.
        let proof = |model: &str| Proof {
            model: model.into(),
            family: Protocol::AjazzAa,
            usb: (0x0C45, 0x8092),
            firmware: 0x0116,
            owner: model.into(),
            works: Way::ALL.into(),
        };
        let v2 = model("ajazz-ak980-v2-pro");
        let mode = usb(v2, 0x8802, Protocol::AjazzAa);
        let keys = |proofs: &[Proof]| ring(proofs, v2, mode, Some(0x0129), Protocol::AjazzAa, Way::Keymap);
        let mut five = ["one", "two", "three", "four", he80.id.as_str()].map(proof);
        assert_eq!(keys(&five), None);
        five[4] = proof("five");
        assert_eq!(keys(&five), Some(Ring::Family));
    }

    #[test]
    fn three_models_open_the_family_but_not_its_keys() {
        let aa: Vec<_> = catalogue()
            .unwrap()
            .iter()
            .filter(|m| m.listed() && m.protocol == Protocol::AjazzAa && !any(m))
            .map(|m| (m, proven(m, &m.modes[0], Some(0x0100))))
            .collect();
        let sizes = [Some((240, 135)), Some((128, 128))];
        let mut opened = 0;
        for (m, o) in &aa {
            let magnetic = m.magnetic;
            let unlit = !m.modes[0].capabilities.contains(&Capability::Lighting);
            assert_eq!(o.is_empty(), magnetic || unlit && m.screen.is_none(), "{}: {o:?}", m.id);
            assert!(o.values().all(|r| *r == Ring::Family), "{}", m.id);
            assert!(o.keys().all(|w| w.seen_at_once()), "{}: {o:?}", m.id);
            assert_eq!(o.contains_key(&Way::Screen), !magnetic && sizes.contains(&size(m)), "{}", m.id);
            opened += usize::from(!o.is_empty());
        }
        assert!(opened > 500, "{opened}");
        // Three models of the other family too, with built-in effects seen on
        // two of them only: those wait, and so do the keys.
        let mut opened = 0;
        for m in catalogue().unwrap().iter().filter(|m| m.protocol == Protocol::SonixFf13 && !any(m)) {
            for q in &m.modes {
                let o = proven(m, q, Some(0x0100));
                let may = [Way::Live, Way::PerKey, Way::Screen, Way::Clock];
                assert!(o.iter().all(|(w, r)| may.contains(w) && *r == Ring::Family), "{}: {o:?}", m.id);
                assert!(!o.contains_key(&Way::Screen) || sizes.contains(&size(m)), "{}", m.id);
                opened += usize::from(!o.is_empty());
            }
        }
        assert!(opened > 30, "{opened}");
    }

    /// Its first owner saw all of it work but the built-in effects, which
    /// left no trace of a save: on that firmware all but those are open.
    #[test]
    fn the_f75_max_is_open_as_far_as_its_owner_saw() {
        let m = model("aula-f75-max");
        let on_108 = open(m, 0x800A, Protocol::SonixFf13, 0x0108);
        let seen = [Way::Live, Way::PerKey, Way::Keymap, Way::Macros, Way::Screen, Way::Clock];
        assert_eq!(on_108, seen.map(|w| (w, Ring::Same)).into());
        // Another firmware waits for a second owner with its keys.
        let other = open(m, 0x800A, Protocol::SonixFf13, 0x0110);
        assert!(KEYS.iter().all(|w| !other.contains_key(w)) && other.len() == 4, "{other:?}");
    }

    /// The settings page is written where it was tried, and nowhere else
    /// without its owner: no number of other models opens it.
    #[test]
    fn a_keyboards_own_settings_open_no_other_model() {
        let own = model("ajazz-ak980-pro");
        assert_eq!(open(own, 0x8009, Protocol::SonixFf13, 0x0106).get(&Way::Settings), Some(&Ring::Same));
        assert_eq!(open(own, 0x8009, Protocol::SonixFf13, 0x0107).get(&Way::Settings), None, "one owner is not two");
        for m in catalogue().unwrap().iter().filter(|m| m.id != own.id) {
            for q in &m.modes {
                assert!(!proven(m, q, Some(0x0106)).contains_key(&Way::Settings), "{}", m.id);
            }
        }
    }

    /// However many owners and models: in a family nobody of the project has
    /// a keyboard of, everybody tries their own.
    #[test]
    fn a_new_familys_results_open_nothing_for_others() {
        let known = model("ajazz-ak980-pro");
        let mode = usb(known, 0x8009, Protocol::SonixFf13);
        let proof = |model: &str, family, firmware, owner: usize| Proof {
            model: model.into(),
            family,
            usb: (mode.vid, mode.pid),
            firmware,
            owner: format!("owner {owner}"),
            works: Way::ALL.into(),
        };
        for family in Protocol::ALL {
            let on = |proofs: &[Proof], firmware: u16| -> Vec<(Way, Option<Ring>)> {
                let ring = |way| ring(proofs, known, mode, Some(firmware), family, way);
                // The keyboard's own settings open no other model anywhere.
                let ways = Way::ALL.into_iter().filter(|way| *way != Way::Settings);
                ways.map(|way| (way, ring(way))).collect()
            };
            // Six other models' owners, and three of this one on another
            // firmware.
            let others = (0..6).map(|n| proof(&format!("another-{n}"), family, 0x0100, n));
            let mut proofs: Vec<Proof> = others.chain((6..9).map(|n| proof(&known.id, family, 0x0100, n))).collect();
            let carries = family.facts().results_carry;
            assert_eq!(on(&proofs, 0x0200).iter().all(|(_, ring)| ring.is_some()), carries, "{family}");
            assert_eq!(on(&proofs, 0x0200).iter().any(|(_, ring)| ring.is_some()), carries, "{family}");
            // Nor three owners of the very same, on the same firmware.
            proofs.extend((9..12).map(|n| proof(&known.id, family, 0x0200, n)));
            for (way, ring) in on(&proofs, 0x0200) {
                assert_eq!(ring, carries.then_some(Ring::Same), "{family} {way:?}");
            }
        }
        let carry: Vec<_> = Protocol::ALL.into_iter().filter(|p| p.facts().results_carry).collect();
        assert_eq!(carry, [Protocol::SonixFf13, Protocol::AjazzAa]);
    }

    #[test]
    fn a_keyboard_picked_from_drawings_or_not_on_the_cable_opens_nothing() {
        for m in catalogue().unwrap() {
            for q in m.modes.iter().filter(|q| m.by_choice || q.kind != ConnectionKind::Usb) {
                assert!(proven(m, q, None).is_empty(), "{}", m.id);
            }
        }
    }
}
