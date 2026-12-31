//! Try and open (plan Konu 4): what Keymotion may write to a keyboard
//! nobody has tried it on.
//!
//! A model none of whose modes was tried on a real keyboard (`Model::tested`
//! is false; the AK980 V2 PRO today) is "untested": every way of writing to
//! it, live lighting included, stays locked. The guided test opens them one
//! at a time ([`UnlockStep`]): while the guide shows a step, that way of
//! writing is open for the session; when the user answers "Worked" it stays
//! open on this computer, otherwise it locks again. Reading is always free.
//! A way of writing owners saw work on such keyboards is open for everyone
//! (kb-devices `proofs`), and so is one whose feature the model's mode lists
//! in `verified_features` (Konu 4.7). When nothing is left to try, the
//! keyboard is like one this project tried.
//!
//! The unlocks belong to the keyboard and firmware they were tried on
//! (`<model>@<firmware>`): another firmware starts locked again (Konu 4.6).
//! They are kept in `trials.json` and in the app's backup file; nothing
//! from the server can open one (Keymotion's signed notice list can only
//! pause, and a pause comes first: device.rs `gate_block`).
//!
//! A known model on a firmware nobody tried ("new firmware", Konu 4.9) has
//! no lock: the "untested firmware" question of each session stays, and
//! the same guide only collects results.

use kb_devices::proofs::{Ring, Way};
use kb_devices::{Capability, ConnectionKind, ModeSpec, Model, Protocol};
use kb_features::{FeatureId, UnlockStep, REGISTRY};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub const FILE: &str = "trials.json";
const VERSION: u32 = 1;

/// How far a keyboard on the cable was tried with Keymotion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum Standing {
    /// Its mode and firmware were tried in this project.
    Verified,
    /// A known model on a firmware (or command family) nobody tried yet:
    /// no lock, the session's question (card B).
    NewFirmware,
    /// A model nobody tried at all: writes locked step by step (card C).
    Untested,
}

#[cfg(test)]
thread_local! {
    /// Tests about the locks themselves look at a keyboard nobody has said
    /// anything about, whatever owners say by then.
    pub static NO_PROOFS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The ways of writing owners' results open on this keyboard for everyone,
/// and how near their keyboards are to it (kb-devices `proofs`).
pub fn proven(model: &Model, mode: &ModeSpec, firmware: Option<u16>) -> BTreeMap<UnlockStep, Ring> {
    #[cfg(test)]
    if NO_PROOFS.get() {
        return BTreeMap::new();
    }
    let step = |way| match way {
        Way::Effect => UnlockStep::Effect,
        Way::Live => UnlockStep::Live,
        Way::PerKey => UnlockStep::PerKey,
        Way::Keymap => UnlockStep::Keymap,
        Way::Macros => UnlockStep::Macros,
        Way::Screen => UnlockStep::Screen,
        Way::Clock => UnlockStep::Clock,
        Way::Restore => UnlockStep::Restore,
    };
    kb_devices::proofs::proven(model, mode, firmware).into_iter().map(|(way, ring)| (step(way), ring)).collect()
}

/// [`proven`], without what this user said doesn't work on theirs. The very
/// same keyboard stays open: their answer is then one of several.
pub fn free(
    model: &Model,
    mode: &ModeSpec,
    firmware: Option<u16>,
    kept: Option<&KeyboardTrial>,
) -> BTreeSet<UnlockStep> {
    let failed = |s: &UnlockStep| kept.is_some_and(|t| t.failed.contains_key(s));
    proven(model, mode, firmware)
        .into_iter()
        .filter(|(s, ring)| *ring == Ring::Same || !failed(s))
        .map(|(s, _)| s)
        .collect()
}

/// The steps opened by keyboards like this one, not the very same, that the
/// user has not answered here: after the first save, the page asks once
/// whether it went right (the answer is the guide's, `Trials::answer`).
pub fn to_ask(model: &Model, mode: &ModeSpec, firmware: Option<u16>, kept: Option<&KeyboardTrial>) -> Vec<UnlockStep> {
    let answered = |s: &UnlockStep| kept.is_some_and(|t| t.unlocked.contains(s) || t.failed.contains_key(s));
    proven(model, mode, firmware)
        .into_iter()
        .filter(|(s, ring)| *ring != Ring::Same && !answered(s))
        .map(|(s, _)| s)
        .collect()
}

/// Where a keyboard on `connection` stands. Only the cable is judged: the
/// receiver and Bluetooth have their own pages and cards.
pub fn standing(model: &Model, mode: &ModeSpec, firmware: Option<u16>, kept: Option<&KeyboardTrial>) -> Standing {
    if mode.kind != ConnectionKind::Usb {
        return Standing::Verified;
    }
    // Keyboard backups are the "AA" family's: elsewhere there is none to
    // put back, and nothing to try.
    let aa = model.protocol_of(mode) == Protocol::AjazzAa;
    let free = free(model, mode, firmware, kept);
    let mut steps = UnlockStep::ALL.iter().filter(|&&s| offered(mode, s) && (aa || s != UnlockStep::Restore));
    if !free.is_empty() && steps.all(|s| free.contains(s)) {
        return Standing::Verified;
    }
    if !model.tested() {
        return Standing::Untested;
    }
    // A mode this project has no keyboard for may still have a firmware its
    // owners went through the guide on.
    if firmware.map_or(mode.verified, |f| mode.firmware_verified(f)) {
        Standing::Verified
    } else {
        Standing::NewFirmware
    }
}

/// The key the unlocks of a keyboard are kept under: its model and firmware.
pub fn key(model_id: &str, firmware: Option<u16>) -> String {
    format!("{model_id}@{}", firmware.map(kb_devices::firmware_text).unwrap_or_else(|| "-".into()))
}

/// One keyboard's answers.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct KeyboardTrial {
    /// Ways of writing the user tried and saw work.
    pub unlocked: BTreeSet<UnlockStep>,
    /// Steps answered "Didn't work", with what happened.
    pub failed: BTreeMap<UnlockStep, String>,
    /// When it last changed (Unix ms).
    pub changed_ms: u64,
}

/// Every keyboard's answers, by [`key`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Trials {
    pub keyboards: BTreeMap<String, KeyboardTrial>,
}

/// What happened on a step that didn't work (Konu 4.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum FailedHow {
    /// Nothing happened.
    Nothing,
    /// Something else happened.
    Wrong,
    /// The keyboard got stuck.
    Stuck,
    Other,
}

impl FailedHow {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Nothing => "nothing",
            Self::Wrong => "wrong",
            Self::Stuck => "stuck",
            Self::Other => "other",
        }
    }
}

/// A step's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS)]
#[serde(rename_all = "kebab-case", tag = "result", content = "how")]
#[ts(export)]
pub enum StepAnswer {
    Worked,
    Failed(FailedHow),
    Skipped,
}

impl StepAnswer {
    /// The answer in a usage event (`worked`, `failed-stuck`, `skipped`).
    pub fn label(self) -> String {
        match self {
            Self::Worked => "worked".into(),
            Self::Failed(how) => format!("failed-{}", how.as_str()),
            Self::Skipped => "skipped".into(),
        }
    }
}

/// Most keyboards whose answers a backup brings in.
const MAX_KEYBOARDS: usize = 200;

/// Whether `key` is one [`key`] makes for a keyboard the app knows, or for
/// one without a model file.
fn known_key(key: &str) -> bool {
    let Some((id, firmware)) = key.rsplit_once('@') else { return false };
    let version = firmware == "-"
        || (firmware.len() <= 8
            && firmware.contains('.')
            && firmware.bytes().all(|b| b.is_ascii_hexdigit() || b == b'.'));
    version
        && (kb_devices::family::protocol_of(id).is_some()
            || kb_devices::catalogue().is_ok_and(|models| models.iter().any(|m| m.id == id)))
}

impl Trials {
    /// Only the keyboards that can exist, and not without end: a backup file
    /// may come from anyone.
    pub fn keep_known(&mut self) {
        let mut left = MAX_KEYBOARDS;
        self.keyboards.retain(|key, _| {
            let keep = left > 0 && known_key(key);
            left -= usize::from(keep);
            keep
        });
    }

    pub fn load(dir: &Path) -> Self {
        crate::settings::load(dir, FILE, VERSION).unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        crate::settings::save(dir, FILE, VERSION, self)
    }

    /// `answer` to `step` on the keyboard `key`: "Worked" keeps the way of
    /// writing open, anything else locks it again.
    pub fn answer(&mut self, key: &str, step: UnlockStep, answer: StepAnswer, now_ms: u64) {
        let t = self.keyboards.entry(key.to_string()).or_default();
        match answer {
            StepAnswer::Worked => {
                t.unlocked.insert(step);
                t.failed.remove(&step);
            }
            StepAnswer::Failed(how) => {
                t.unlocked.remove(&step);
                t.failed.insert(step, how.as_str().into());
            }
            StepAnswer::Skipped => {
                t.unlocked.remove(&step);
            }
        }
        t.changed_ms = now_ms;
    }

    /// Unlocks brought in from somewhere else (the 1.4.0 beta's guide in
    /// the window's storage, Konu 4.11; an app backup): added, never taken
    /// away. Whether anything changed.
    pub fn bring_in(&mut self, key: &str, steps: &[UnlockStep], now_ms: u64) -> bool {
        let t = self.keyboards.entry(key.to_string()).or_default();
        let before = t.unlocked.len();
        t.unlocked.extend(steps.iter().copied().filter(|s| !t.failed.contains_key(s)));
        let changed = t.unlocked.len() != before;
        if changed {
            t.changed_ms = now_ms;
        }
        if t.unlocked.is_empty() && t.failed.is_empty() {
            self.keyboards.remove(key);
        }
        changed
    }
}

/// The ways of writing open for everyone on this mode: those of the
/// features its model file lists as tried on a real keyboard.
pub fn verified_steps(mode: &ModeSpec) -> BTreeSet<UnlockStep> {
    mode.verified_features
        .iter()
        .filter_map(|id| FeatureId::parse(id))
        .filter_map(|id| REGISTRY.iter().find(|s| s.id == id).and_then(|s| s.guide_step))
        .collect()
}

/// The ways of writing open on a keyboard of `standing`: all of them unless
/// it is untested; then what owners saw work, the model file's and the
/// user's unlocks.
pub fn open_steps(
    standing: Standing,
    model: &Model,
    mode: &ModeSpec,
    firmware: Option<u16>,
    kept: Option<&KeyboardTrial>,
) -> BTreeSet<UnlockStep> {
    if standing != Standing::Untested {
        return UnlockStep::ALL.iter().copied().collect();
    }
    let mut open = free(model, mode, firmware, kept);
    open.extend(verified_steps(mode));
    if let Some(t) = kept {
        open.extend(t.unlocked.iter().copied());
    }
    open.retain(|&step| offered(mode, step));
    open
}

/// Whether a keyboard nobody tried has something `step` writes: a step for
/// what it doesn't have never opens, whatever was answered or brought in
/// from a backup file.
pub fn offered(mode: &ModeSpec, step: UnlockStep) -> bool {
    let has = |c: &Capability| mode.capabilities.contains(c);
    match step {
        // Macros are put back where the keyboard has them.
        UnlockStep::Restore => has(&Capability::Keymap),
        _ => REGISTRY.iter().any(|s| s.guide_step == Some(step) && s.needs.as_ref().is_none_or(has)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn models() -> &'static [Model] {
        kb_devices::catalogue().unwrap()
    }

    fn model(id: &str) -> &'static Model {
        models().iter().find(|m| m.id == id).unwrap()
    }

    #[test]
    fn where_each_keyboard_stands() {
        NO_PROOFS.set(true);
        let standing = |m, q, f| standing(m, q, f, None);
        let ak980 = model("ajazz-ak980-pro");
        let v2 = model("ajazz-ak980-v2-pro");
        let ff13 = ak980.modes.iter().find(|m| m.pid == 0x8009 && m.verified).unwrap();
        let aa = ak980.modes.iter().find(|m| m.pid == 0x8039).unwrap();
        let dongle = ak980.mode(ConnectionKind::Dongle).unwrap();
        assert_eq!(standing(ak980, ff13, Some(0x0106)), Standing::Verified);
        assert_eq!(standing(ak980, ff13, Some(0x0107)), Standing::NewFirmware);
        assert_eq!(standing(ak980, aa, Some(0x0301)), Standing::NewFirmware, "3.01: the known model's new firmware");
        assert_eq!(standing(ak980, aa, None), Standing::NewFirmware);
        assert_eq!(standing(ak980, aa, Some(0x0307)), Standing::Verified, "two owners tried it");
        let tried = verified_steps(aa);
        assert!(tried.contains(&UnlockStep::Effect) && tried.contains(&UnlockStep::Restore));
        assert!(
            !tried.contains(&UnlockStep::Keymap) && !tried.contains(&UnlockStep::Macros),
            "one of them skipped these"
        );
        assert_eq!(standing(ak980, dongle, None), Standing::Verified, "only the cable is judged");
        assert_eq!(standing(v2, &v2.modes[0], Some(0x0129)), Standing::Untested);
        assert_eq!(key("ajazz-ak980-v2-pro", Some(0x0129)), "ajazz-ak980-v2-pro@1.29");
        assert_eq!(key("x", None), "x@-");
    }

    #[test]
    fn a_backup_brings_only_keyboards_that_can_exist() {
        let mut t = Trials::default();
        let kept = [key("ajazz-ak980-v2-pro", Some(0x0129)), key("family-0c45-800a-a-board", None)];
        let made_up = ["nobody@1.29", "ajazz-ak980-v2-pro", "ajazz-ak980-v2-pro@../x", "family-x@1.00", "@1.00"];
        for k in kept.iter().map(String::as_str).chain(made_up) {
            t.keyboards.insert(k.to_string(), KeyboardTrial::default());
        }
        t.keep_known();
        assert_eq!(t.keyboards.keys().cloned().collect::<Vec<_>>(), kept);
        for n in 0..500 {
            t.keyboards.insert(key("ajazz-ak980-v2-pro", Some(n)), KeyboardTrial::default());
        }
        t.keep_known();
        assert_eq!(t.keyboards.len(), MAX_KEYBOARDS);
    }

    #[test]
    fn what_a_keyboard_does_not_have_never_opens() {
        // Magnetic, without lights and without a screen: its keys only.
        let m = model("board-ak820-max-lightles-aa");
        assert!(m.magnetic);
        let all = KeyboardTrial { unlocked: UnlockStep::ALL.iter().copied().collect(), ..KeyboardTrial::default() };
        let open = open_steps(Standing::Untested, m, &m.modes[0], None, Some(&all));
        assert_eq!(open.into_iter().collect::<Vec<_>>(), [UnlockStep::Keymap, UnlockStep::Macros, UnlockStep::Restore]);
        let v2 = &model("ajazz-ak980-v2-pro").modes[0];
        assert!(UnlockStep::ALL.iter().all(|&step| offered(v2, step)));
    }

    #[test]
    fn a_step_opens_only_when_it_worked() {
        NO_PROOFS.set(true);
        let v2 = model("ajazz-ak980-v2-pro");
        let mode = &v2.modes[0];
        let open_steps =
            |standing, mode, kept: Option<&KeyboardTrial>| super::open_steps(standing, v2, mode, Some(0x0129), kept);
        let k = key(&v2.id, Some(0x0129));
        let mut t = Trials::default();
        assert!(open_steps(Standing::Untested, mode, t.keyboards.get(&k)).is_empty(), "nothing open yet");
        t.answer(&k, UnlockStep::Effect, StepAnswer::Worked, 1);
        t.answer(&k, UnlockStep::Macros, StepAnswer::Failed(FailedHow::Stuck), 2);
        t.answer(&k, UnlockStep::Screen, StepAnswer::Skipped, 3);
        let open = open_steps(Standing::Untested, mode, t.keyboards.get(&k));
        assert_eq!(open.into_iter().collect::<Vec<_>>(), [UnlockStep::Effect]);
        assert_eq!(t.keyboards[&k].failed.get(&UnlockStep::Macros).map(String::as_str), Some("stuck"));
        // Worked after all: open, and no longer failed.
        t.answer(&k, UnlockStep::Macros, StepAnswer::Worked, 4);
        assert!(t.keyboards[&k].failed.is_empty());
        // Another answer later locks it again.
        t.answer(&k, UnlockStep::Effect, StepAnswer::Failed(FailedHow::Nothing), 5);
        assert!(!t.keyboards[&k].unlocked.contains(&UnlockStep::Effect));
        // Another firmware is another keyboard.
        assert!(open_steps(Standing::Untested, mode, t.keyboards.get(&key(&v2.id, Some(0x0130)))).is_empty());
        // A tested model is open everywhere.
        assert_eq!(open_steps(Standing::NewFirmware, mode, None).len(), UnlockStep::ALL.len());
    }

    fn usb(m: &'static Model, pid: u16) -> &'static ModeSpec {
        m.modes.iter().find(|q| q.kind == ConnectionKind::Usb && q.pid == pid).unwrap()
    }

    #[test]
    fn what_owners_saw_work_is_open_without_the_guide() {
        let ak820 = model("ajazz-ak820-pro");
        for (pid, firmware) in [(0x8009, 0x0114), (0x800A, 0x0110)] {
            let at = standing(ak820, usb(ak820, pid), Some(firmware), None);
            assert_eq!(at, Standing::Verified, "nothing left to try on {pid:04X}");
        }
        // The V2 PRO: only its keys, and the backup that holds them, wait.
        let v2 = model("ajazz-ak980-v2-pro");
        let (mode, firmware) = (usb(v2, 0x8802), Some(0x0129));
        let at = standing(v2, mode, firmware, None);
        assert_eq!(at, Standing::Untested);
        let shut: Vec<_> = {
            let open = open_steps(at, v2, mode, firmware, None);
            UnlockStep::ALL.iter().copied().filter(|s| !open.contains(s)).collect()
        };
        assert_eq!(shut, [UnlockStep::Keymap, UnlockStep::Macros, UnlockStep::Restore]);
        // Nobody has answered on a keyboard with magnetic switches.
        let magnetic = models().iter().find(|m| m.listed() && m.magnetic).unwrap();
        assert!(open_steps(Standing::Untested, magnetic, &magnetic.modes[0], None, None).is_empty());
    }

    #[test]
    fn a_no_on_a_keyboard_like_the_owners_closes_it_here() {
        let mk87 = model("board-ajazz-keyboard-aa-8047");
        let (mode, firmware) = (&mk87.modes[0], Some(0x0119));
        let k = key(&mk87.id, firmware);
        let mut t = Trials::default();
        let open = |t: &Trials| {
            let kept = t.keyboards.get(&k);
            open_steps(standing(mk87, mode, firmware, kept), mk87, mode, firmware, kept)
        };
        let ask = |t: &Trials| to_ask(mk87, mode, firmware, t.keyboards.get(&k));
        assert!(open(&t).contains(&UnlockStep::Effect) && ask(&t).contains(&UnlockStep::Effect));
        t.answer(&k, UnlockStep::Effect, StepAnswer::Failed(FailedHow::Nothing), 1);
        assert!(!open(&t).contains(&UnlockStep::Effect) && !ask(&t).contains(&UnlockStep::Effect));
        t.answer(&k, UnlockStep::Effect, StepAnswer::Worked, 2);
        assert!(open(&t).contains(&UnlockStep::Effect) && !ask(&t).contains(&UnlockStep::Effect));
        // The very same keyboard as an owner's: open, and nothing is asked.
        let ak980 = model("ajazz-ak980-pro");
        let aa = usb(ak980, 0x8039);
        assert!(to_ask(ak980, aa, Some(0x0307), None).is_empty());
        let no = KeyboardTrial { failed: [(UnlockStep::Effect, "nothing".into())].into(), ..KeyboardTrial::default() };
        assert_eq!(standing(ak980, aa, Some(0x0307), Some(&no)), Standing::Verified);
    }

    #[test]
    fn unlocks_brought_in_add_but_never_overrule_a_failure() {
        let mut t = Trials::default();
        t.answer("m@1.00", UnlockStep::Keymap, StepAnswer::Failed(FailedHow::Wrong), 1);
        assert!(t.bring_in("m@1.00", &[UnlockStep::Effect, UnlockStep::Keymap], 2));
        let k = &t.keyboards["m@1.00"];
        assert_eq!(k.unlocked.iter().copied().collect::<Vec<_>>(), [UnlockStep::Effect]);
        assert!(!t.bring_in("m@1.00", &[UnlockStep::Effect], 3), "nothing new");
        assert!(!t.bring_in("other@1.00", &[], 4));
        assert!(!t.keyboards.contains_key("other@1.00"), "no empty entry left");
    }

    #[test]
    fn the_model_files_verified_features_open_their_steps() {
        let ak980 = model("ajazz-ak980-pro");
        let ff13 = ak980.modes.iter().find(|m| m.verified && m.kind == ConnectionKind::Usb).unwrap();
        let steps = verified_steps(ff13);
        for s in [UnlockStep::Effect, UnlockStep::PerKey, UnlockStep::Live, UnlockStep::Keymap, UnlockStep::Macros] {
            assert!(steps.contains(&s), "{s:?}");
        }
        assert!(verified_steps(&model("ajazz-ak980-v2-pro").modes[0]).is_empty());
    }

    #[test]
    fn answers_read_back() {
        let a: StepAnswer = serde_json::from_str(r#"{"result":"failed","how":"stuck"}"#).unwrap();
        assert_eq!(a, StepAnswer::Failed(FailedHow::Stuck));
        assert_eq!(a.label(), "failed-stuck");
        let w: StepAnswer = serde_json::from_str(r#"{"result":"worked"}"#).unwrap();
        assert_eq!(w.label(), "worked");
        let mut t = Trials::default();
        t.answer("m@1.00", UnlockStep::Clock, StepAnswer::Worked, 9);
        let back: Trials = serde_json::from_str(&serde_json::to_string(&t).unwrap()).unwrap();
        assert_eq!(back, t);
    }
}
