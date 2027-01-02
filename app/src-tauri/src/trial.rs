//! Try and open (plan Konu 4): what Keymotion may write to a keyboard
//! nobody has tried it on.
//!
//! A model none of whose modes was tried on a real keyboard (`Model::tested`
//! is false; the AK980 V2 PRO today) is "untested": every way of writing to
//! it, live lighting included, stays locked. The guided test opens them one
//! at a time ([`UnlockStep`]): while the guide shows a step, that way of
//! writing is open for the session; when the user answers "Worked" it stays
//! open on this computer, otherwise it locks again once the guide leaves the
//! step. "Worked" is taken only
//! once something was written on the step (device.rs `may_have_worked`): the
//! answers open the same on other owners' keyboards. Reading is always free.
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
//! A keyboard driven by its command family alone that the list describes by
//! now has another id: its answers go with it ([`Trials::follow`]).
//!
//! Pictures wait for the guide on any keyboard whose screen asks for them in
//! a way nobody has seen come out right ([`Tried::screen`]), whatever its
//! model's owners saw: the bytes sent to it are others than theirs.
//!
//! A known model on a firmware nobody tried ("new firmware", Konu 4.9) has
//! no lock: the "untested firmware" question of each session stays, and
//! the same guide only collects results.

use crate::dto::{KeyboardSettings, OwnSettings, SettingsTry};
use kb_devices::proofs::{Ring, Way};
use kb_devices::{Capability, ConnectionKind, ModeSpec, Model};
use kb_features::{FeatureId, UnlockStep, REGISTRY};
use kb_protocol::aa::{info::NO_SCREEN, screen::PictureFormat};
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
fn proven(model: &Model, mode: &ModeSpec, firmware: Option<u16>) -> BTreeMap<UnlockStep, Ring> {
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
        Way::Settings => UnlockStep::Settings,
        Way::MoreEffects => UnlockStep::MoreEffects,
    };
    kb_devices::proofs::proven(model, mode, firmware).into_iter().map(|(way, ring)| (step(way), ring)).collect()
}

/// [`proven`], without what this user said doesn't work on theirs. The very
/// same keyboard stays open: their answer is then one of several.
fn free(model: &Model, mode: &ModeSpec, firmware: Option<u16>, kept: Option<&KeyboardTrial>) -> BTreeSet<UnlockStep> {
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
fn to_ask(model: &Model, mode: &ModeSpec, firmware: Option<u16>, kept: Option<&KeyboardTrial>) -> Vec<UnlockStep> {
    let answered = |s: &UnlockStep| kept.is_some_and(|t| t.unlocked.contains(s) || t.failed.contains_key(s));
    proven(model, mode, firmware)
        .into_iter()
        .filter(|(s, ring)| *ring != Ring::Same && !answered(s))
        .map(|(s, _)| s)
        .collect()
}

/// Where a keyboard on `connection` stands. Only the cable is judged: the
/// receiver and Bluetooth have their own pages and cards.
fn standing(model: &Model, mode: &ModeSpec, firmware: Option<u16>, kept: Option<&KeyboardTrial>) -> Standing {
    if mode.kind != ConnectionKind::Usb {
        return Standing::Verified;
    }
    // Without keyboard backups there is none to put back, and nothing to
    // try. Some steps wait on their own, whatever the rest is
    // ([`Tried::waits`]).
    let backups = model.protocol_of(mode).facts().backups;
    let free = free(model, mode, firmware, kept);
    let mut steps = UnlockStep::ALL.iter().filter(|&&s| match s {
        s if OWN.contains(&s) => false,
        UnlockStep::Restore => backups && offered(model, mode, s),
        _ => offered(model, mode, s),
    });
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

/// The steps a keyboard's owner opens for themself: its own settings stay
/// written, and most of these keyboards can't say what they hold; nobody has
/// seen what the makers' extra effects look like.
pub const OWN: [UnlockStep; 2] = [UnlockStep::Settings, UnlockStep::MoreEffects];

/// A keyboard on the cable, for the questions this module answers.
#[derive(Clone, Copy)]
pub struct Tried<'a> {
    pub model: &'a Model,
    pub mode: &'a ModeSpec,
    pub firmware: Option<u16>,
    /// The user's answers on it ([`Trials::keyboards`] under its [`key`]).
    pub kept: Option<&'a KeyboardTrial>,
    /// How it says its screen takes pictures (`DeviceInfo::screen_bytes`);
    /// zeros where it says nothing.
    pub screen: [u8; 2],
}

impl Tried<'_> {
    /// Owners' pictures went out as this screen takes them.
    fn screen_seen(&self) -> bool {
        PictureFormat::seen(self.screen)
    }

    /// Pictures wait for the guide whatever else is open: nobody has seen
    /// one come out right on a screen like this one, the user included. An
    /// answer counts when the picture went out as it would now, whatever the
    /// bytes say beside that; one with nothing kept about the screen was
    /// about a picture as every keyboard seen takes it.
    fn screen_waits(&self) -> bool {
        let same = |was: Option<[u8; 2]>| PictureFormat::of(was.unwrap_or_default()) == PictureFormat::of(self.screen);
        let worked = |t: &KeyboardTrial| t.unlocked.contains(&UnlockStep::Screen) && same(t.screen);
        self.mode.kind == ConnectionKind::Usb
            && offered(self.model, self.mode, UnlockStep::Screen)
            && self.screen[0] != NO_SCREEN
            && !self.screen_seen()
            && !self.kept.is_some_and(worked)
    }

    /// `step` is one its owner opens in the guide ([`OWN`]), however well
    /// the rest is known. Not where owners saw it work on keyboards near
    /// enough (proofs.rs).
    pub fn by_guide(&self, step: UnlockStep) -> bool {
        OWN.contains(&step)
            && self.mode.kind == ConnectionKind::Usb
            && offered(self.model, self.mode, step)
            && !verified_steps(self.mode).contains(&step)
            && !self.free().contains(&step)
    }

    /// ... and its owner has not said yet that it works.
    pub fn waits(&self, step: UnlockStep) -> bool {
        self.by_guide(step) && !self.kept.is_some_and(|t| t.unlocked.contains(&step))
    }

    fn model_stands(&self) -> Standing {
        standing(self.model, self.mode, self.firmware, self.kept)
    }

    /// Where it stands: with its screen still to be tried, even a model this
    /// project knows well has something locked.
    pub fn standing(&self) -> Standing {
        if self.screen_waits() {
            Standing::Untested
        } else {
            self.model_stands()
        }
    }

    /// The ways of writing open on it.
    pub fn open(&self) -> BTreeSet<UnlockStep> {
        let mut open = open_steps(self.model_stands(), self.model, self.mode, self.firmware, self.kept);
        if self.screen_waits() {
            open.retain(|&step| step != UnlockStep::Screen && offered(self.model, self.mode, step));
        }
        open.retain(|step| !OWN.contains(step) || (offered(self.model, self.mode, *step) && !self.waits(*step)));
        open
    }

    /// Its owner saw `step` work in the guide, on this firmware and this
    /// computer. Known only where nothing is brought in
    /// ([`tried_by_its_owner`]): elsewhere the answer may be from a backup
    /// file, which anyone can have made.
    pub fn worked_here(&self, step: UnlockStep) -> bool {
        let carries = self.model.protocol_of(self.mode).facts().results_carry;
        !carries && self.kept.is_some_and(|t| t.unlocked.contains(&step)) && self.open().contains(&step)
    }

    /// Those open because this computer saved with them before, and for no
    /// other reason ([`Trials::used`]).
    pub fn used(&self) -> BTreeSet<UnlockStep> {
        let Some(t) = self.kept else { return BTreeSet::new() };
        let (open, free) = (self.open(), self.free());
        still_used(t).filter(|s| open.contains(s) && !free.contains(s) && !t.unlocked.contains(s)).collect()
    }

    /// Those open because owners of such keyboards saw them work ([`free`]).
    pub fn free(&self) -> BTreeSet<UnlockStep> {
        let mut free = free(self.model, self.mode, self.firmware, self.kept);
        if !self.screen_seen() {
            free.remove(&UnlockStep::Screen);
        }
        free
    }

    /// Those the guide has nothing to ask about: [`Self::free`], and on a
    /// keyboard where only the screen or a step of [`OWN`] waits, everything
    /// else.
    pub fn settled(&self) -> BTreeSet<UnlockStep> {
        let stands = self.model_stands();
        let own = OWN.iter().any(|&step| self.by_guide(step));
        if (own && stands == Standing::Verified) || (self.screen_waits() && stands != Standing::Untested) {
            let mut settled = self.open();
            settled.retain(|&step| !self.by_guide(step));
            settled
        } else {
            self.free()
        }
    }

    /// [`to_ask`]; about pictures nobody saw, the guide asks instead.
    pub fn to_ask(self) -> Vec<UnlockStep> {
        let mut ask = to_ask(self.model, self.mode, self.firmware, self.kept);
        ask.retain(|&step| step != UnlockStep::Screen || self.screen_seen());
        ask
    }
}

/// The key the unlocks of a keyboard are kept under: its model and firmware.
pub fn key(model_id: &str, firmware: Option<u16>) -> String {
    format!("{model_id}@{}", firmware.map(kb_devices::firmware_text).unwrap_or_else(|| "-".into()))
}

/// Whether `key` ([`key`]) is of this model, on whatever firmware.
pub fn is_of(key: &str, model_id: &str) -> bool {
    key.rsplit_once('@').is_some_and(|(model, _)| model == model_id)
}

/// One keyboard's answers.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "KeptTrial", into = "KeptTrial")]
pub struct KeyboardTrial {
    /// Ways of writing the user tried and saw work.
    pub unlocked: BTreeSet<UnlockStep>,
    /// Steps answered "Didn't work", with what happened.
    pub failed: BTreeMap<UnlockStep, String>,
    /// Ways of writing this computer saved with while they were open without
    /// an answer ([`Trials::used`]).
    pub used: BTreeSet<UnlockStep>,
    /// When it last changed (Unix ms).
    pub changed_ms: u64,
    /// The answers given while only its command family was known are in
    /// ([`Trials::follow`]). Once: a step skipped here later stays locked.
    pub followed: bool,
    /// How its screen asked for pictures when the user answered that step,
    /// where that is another way than owners saw ([`Tried::screen`]).
    pub screen: Option<[u8; 2]>,
    /// The guide wrote its own settings to try them; what the keyboard held
    /// before is put back once that is over, after a restart too.
    pub settings_before: Option<SettingsBefore>,
    /// The guide took a backup of it on this computer, and then wrote its light
    /// as it was and read it back: a restore is the way back from whatever a
    /// step did, and doesn't wait for the other steps.
    pub backed_up: bool,
    /// The firmware version the keyboard itself told when these answers were
    /// given, where it does ([`Trials::told`]).
    pub told: Option<String>,
}

/// What the guide puts back after trying the keyboard's own settings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SettingsBefore {
    /// What was last saved from this computer. `None`: nothing was, and the
    /// keyboard can't say what it held; or it can ([`Self::held`]).
    pub saved: Option<KeyboardSettings>,
    /// What the keyboard said it held.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub held: Option<OwnSettings>,
    /// What the guide set. On a keyboard that says what it holds, only that
    /// is ever changed back.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub set: Option<OwnSettings>,
    /// The user has said how it went (over the radio, maybe): nothing holds
    /// the way back up any more.
    pub answered: bool,
}

impl SettingsBefore {
    /// Where the guide's try stands on a keyboard that says it holds `now`
    /// (`None`: it can't say, or holds no block known here). `failed`:
    /// putting back what was there did not work so far.
    pub fn state(&self, now: Option<OwnSettings>, failed: bool) -> SettingsTry {
        match now {
            Some(now) if self.set != Some(now) => match self.held == Some(now) {
                true => SettingsTry::Back,
                false => SettingsTry::Other,
            },
            _ if failed => SettingsTry::Waiting,
            _ => SettingsTry::Set,
        }
    }
}

/// [`KeyboardTrial`] in the file. Keymotion 1.4.2 and older read the whole
/// file as empty when a step they don't know is among the answers, so those
/// that came after them are kept apart, where they don't look; and a step
/// this version doesn't know is left out, not the file.
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct KeptTrial {
    unlocked: Vec<String>,
    failed: BTreeMap<String, String>,
    changed_ms: u64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    used: Vec<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    followed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    screen: Option<[u8; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    settings: Option<KeptStep>,
    #[serde(skip_serializing_if = "Option::is_none")]
    more_effects: Option<KeptStep>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    backed_up: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    told: Option<String>,
}

/// The answer to a step of [`OWN`].
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct KeptStep {
    unlocked: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    failed: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    before: Option<SettingsBefore>,
}

impl KeptStep {
    fn take(t: &mut KeyboardTrial, step: UnlockStep, before: Option<SettingsBefore>) -> Option<Self> {
        let s = Self { unlocked: t.unlocked.remove(&step), failed: t.failed.remove(&step), before };
        (s.unlocked || s.failed.is_some() || s.before.is_some()).then_some(s)
    }

    fn give(self, t: &mut KeyboardTrial, step: UnlockStep) {
        if self.unlocked {
            t.unlocked.insert(step);
        }
        if let Some(how) = self.failed {
            t.failed.insert(step, how);
        }
    }
}

impl From<KeptTrial> for KeyboardTrial {
    fn from(k: KeptTrial) -> Self {
        let mut t = Self {
            unlocked: k.unlocked.iter().filter_map(|s| UnlockStep::parse(s)).collect(),
            failed: k.failed.into_iter().filter_map(|(s, how)| Some((UnlockStep::parse(&s)?, how))).collect(),
            used: k.used.iter().filter_map(|s| UnlockStep::parse(s)).collect(),
            changed_ms: k.changed_ms,
            followed: k.followed,
            screen: k.screen,
            settings_before: None,
            backed_up: k.backed_up,
            told: k.told,
        };
        if let Some(s) = k.settings {
            t.settings_before = s.before;
            s.give(&mut t, UnlockStep::Settings);
        }
        if let Some(s) = k.more_effects {
            s.give(&mut t, UnlockStep::MoreEffects);
        }
        t
    }
}

impl From<KeyboardTrial> for KeptTrial {
    fn from(mut t: KeyboardTrial) -> Self {
        let before = t.settings_before;
        let settings = KeptStep::take(&mut t, UnlockStep::Settings, before);
        let more_effects = KeptStep::take(&mut t, UnlockStep::MoreEffects, None);
        Self {
            unlocked: t.unlocked.iter().map(|s| s.as_str().to_string()).collect(),
            failed: t.failed.into_iter().map(|(s, how)| (s.as_str().to_string(), how)).collect(),
            used: t.used.iter().map(|s| s.as_str().to_string()).collect(),
            changed_ms: t.changed_ms,
            followed: t.followed,
            screen: t.screen,
            settings,
            more_effects,
            backed_up: t.backed_up,
            told: t.told,
        }
    }
}

/// Every keyboard's answers, by [`key`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Trials {
    pub keyboards: BTreeMap<String, KeyboardTrial>,
    /// Since when [`KeyboardTrial::used`] is kept (Unix ms; 0: not yet). For
    /// saves from before, the app's own records tell.
    #[serde(skip_serializing_if = "is_zero")]
    pub used_since_ms: u64,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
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
            let keep = left > 0 && known_key(key) && !tried_by_its_owner(key);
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

    /// The answers of `k` from when only its command family was known: the
    /// same keyboard, on the same firmware, over the same commands. "Worked"
    /// stays open and "Didn't work" stays shut, each only where nothing was
    /// answered under the keyboard's own name. The old entry is left as it
    /// is, for an older Keymotion put back. Whether anything changed.
    pub fn follow(&mut self, k: &kb_core::DetectedKeyboard) -> bool {
        if k.connection != ConnectionKind::Usb || k.protocol() != kb_devices::family::DRIVEN {
            return false;
        }
        let old = k.product.as_deref().and_then(|name| kb_devices::family::id(k.mode.vid, k.mode.pid, name));
        let Some(old) = old.filter(|id| *id != k.model.id) else { return false };
        let Some(was) = self.keyboards.get(&key(&old, k.firmware)).cloned() else { return false };
        let t = self.keyboards.entry(key(&k.model.id, k.firmware)).or_default();
        if std::mem::replace(&mut t.followed, true) {
            return false;
        }
        for step in was.unlocked {
            if !t.failed.contains_key(&step) {
                t.unlocked.insert(step);
            }
        }
        for (step, how) in was.failed {
            if !t.unlocked.contains(&step) {
                t.failed.entry(step).or_insert(how);
            }
        }
        t.changed_ms = t.changed_ms.max(was.changed_ms);
        true
    }

    /// Saves went well with `steps` on the keyboard `key`, which were open
    /// there without the user's answer: because owners of others like it saw
    /// them work. They stay open here, should a later version take that back
    /// (an answer with no save behind it, `proofs.toml`): nobody finds a
    /// feature locked that they use. No answer either: the guide still asks,
    /// and "Didn't work" closes them. Where the user answered "Worked", that
    /// alone counts, so that "Skip" still closes it. Whether anything
    /// changed.
    pub fn used(&mut self, key: &str, steps: &[UnlockStep]) -> bool {
        let kept = self.keyboards.get(key);
        let known = |t: &KeyboardTrial, s: &UnlockStep| {
            t.used.contains(s) || t.unlocked.contains(s) || t.failed.contains_key(s)
        };
        let new = |s: &&UnlockStep| !kept.is_some_and(|t| known(t, s));
        let steps: Vec<_> = steps.iter().filter(new).copied().collect();
        if steps.is_empty() {
            return false;
        }
        self.keyboards.entry(key.to_string()).or_default().used.extend(steps);
        true
    }

    /// Whether a keyboard of this model has an answer or a save for `step` on
    /// another firmware than `key`'s.
    pub fn elsewhere(&self, key: &str, model_id: &str, step: UnlockStep) -> bool {
        let known =
            |t: &KeyboardTrial| t.used.contains(&step) || t.unlocked.contains(&step) || t.failed.contains_key(&step);
        self.keyboards.iter().any(|(k, t)| k != key && is_of(k, model_id) && known(t))
    }

    /// What the keyboard `key` said about its screen (`Tried::screen`) when
    /// the user answered the picture's step.
    pub fn screen_was(&mut self, key: &str, screen: [u8; 2]) {
        if let Some(t) = self.keyboards.get_mut(key) {
            t.screen = (!PictureFormat::seen(screen)).then_some(screen);
        }
    }

    /// The keyboard `key` tells this firmware version itself. Its USB
    /// descriptor, and with it the key, may say the same after an update: then
    /// every answer given on another version is gone, as with a new key.
    /// Whether that was so.
    pub fn told(&mut self, key: &str, told: &str) -> bool {
        let Some(t) = self.keyboards.get_mut(key) else { return false };
        let was = t.told.replace(told.into());
        let other = was.is_some_and(|was| was != told);
        if other {
            let (told, settings_before, followed) = (t.told.take(), t.settings_before, t.followed);
            *t = KeyboardTrial { told, settings_before, followed, ..KeyboardTrial::default() };
        }
        other
    }

    /// The guide took a backup of the keyboard `key` and saved something on it
    /// that read back. Whether that is new.
    pub fn backed_up(&mut self, key: &str) -> bool {
        !std::mem::replace(&mut self.keyboards.entry(key.to_string()).or_default().backed_up, true)
    }

    /// Unlocks brought in from somewhere else (the 1.4.0 beta's guide in
    /// the window's storage, Konu 4.11; an app backup): added, never taken
    /// away, and none for a keyboard whose owner has to read first what may
    /// go wrong ([`tried_by_its_owner`]). Whether anything changed. The
    /// keyboard's own settings stay its owner's to open on this computer: the
    /// guide has tried nothing here, and would have nothing to put back.
    pub fn bring_in(&mut self, key: &str, steps: &[UnlockStep], now_ms: u64) -> bool {
        if tried_by_its_owner(key) {
            return false;
        }
        let t = self.keyboards.entry(key.to_string()).or_default();
        let before = t.unlocked.len();
        let taken = |s: &UnlockStep| *s != UnlockStep::Settings && !t.failed.contains_key(s);
        let steps: Vec<_> = steps.iter().copied().filter(taken).collect();
        t.unlocked.extend(steps);
        let changed = t.unlocked.len() != before;
        if changed {
            t.changed_ms = now_ms;
        }
        let nothing = t.unlocked.is_empty() && t.failed.is_empty() && t.used.is_empty();
        if nothing && t.settings_before.is_none() && !t.backed_up {
            self.keyboards.remove(key);
        }
        changed
    }
}

/// Whether the keyboard kept under `key` is of a family nobody of the project
/// has a keyboard of (`kb_devices::Facts::results_carry`): only the guide on
/// this computer opens anything there, not a file from another one.
fn tried_by_its_owner(key: &str) -> bool {
    let id = key.rsplit_once('@').map_or(key, |(model, _)| model);
    let model = kb_devices::catalogue().ok().and_then(|all| all.iter().find(|m| m.id == id));
    model.is_some_and(|m| m.modes.iter().any(|mode| !m.protocol_of(mode).facts().results_carry))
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
fn open_steps(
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
        open.extend(still_used(t));
    }
    open.retain(|&step| offered(model, mode, step));
    // Where the guide does each step itself it has none for a backup. It goes
    // back once the guide took one and its first save read back, as the way
    // out of whatever a step did, or where every other way worked: a restore
    // writes what those write.
    let facts = model.protocol_of(mode).facts();
    if !facts.results_carry {
        let asked = |s: &&UnlockStep| **s != UnlockStep::Restore && !OWN.contains(*s) && offered(model, mode, **s);
        if facts.backups
            && (kept.is_some_and(|t| t.backed_up) || UnlockStep::ALL.iter().filter(asked).all(|s| open.contains(s)))
        {
            open.insert(UnlockStep::Restore);
        } else {
            open.remove(&UnlockStep::Restore);
        }
    }
    open
}

/// [`KeyboardTrial::used`], without what the user said doesn't work.
fn still_used(t: &KeyboardTrial) -> impl Iterator<Item = UnlockStep> + '_ {
    t.used.iter().copied().filter(move |s| !t.failed.contains_key(s))
}

/// Whether a keyboard nobody tried has something `step` writes: a step for
/// what it doesn't have never opens, whatever was answered or brought in
/// from a backup file.
pub fn offered(model: &Model, mode: &ModeSpec, step: UnlockStep) -> bool {
    if step == UnlockStep::Live && !model.protocol_of(mode).facts().live_lights {
        return false;
    }
    let has = |c: &Capability| mode.capabilities.contains(c);
    match step {
        // Macros are put back where the keyboard has them.
        UnlockStep::Restore => has(&Capability::Keymap),
        UnlockStep::MoreEffects => has(&Capability::Lighting) && !mode.more_effects.is_empty(),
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

    /// A file from another computer opens nothing on a keyboard of a family
    /// whose owners each read first what may go wrong.
    #[test]
    fn nothing_is_brought_in_for_the_new_families() {
        for m in kb_devices::catalogue().unwrap() {
            let carries = m.modes.iter().all(|mode| m.protocol_of(mode).facts().results_carry);
            let key = key(&m.id, Some(0x0100));
            let mut t = Trials::default();
            assert_eq!(t.bring_in(&key, &[UnlockStep::Effect], 1), carries, "{}", m.id);
            t.keyboards.insert(key, KeyboardTrial { unlocked: [UnlockStep::Effect].into(), ..Default::default() });
            t.keep_known();
            assert_eq!(t.keyboards.len(), usize::from(carries), "{}", m.id);
        }
    }

    #[test]
    fn what_a_keyboard_does_not_have_never_opens() {
        // Magnetic, without lights and without a screen: its keys only.
        let m = model("board-ak820-max-lightles-aa");
        assert!(m.magnetic);
        let all = KeyboardTrial { unlocked: UnlockStep::ALL.iter().copied().collect(), ..KeyboardTrial::default() };
        let open = open_steps(Standing::Untested, m, &m.modes[0], None, Some(&all));
        assert_eq!(open.into_iter().collect::<Vec<_>>(), [UnlockStep::Keymap, UnlockStep::Macros, UnlockStep::Restore]);
        let v2 = model("ajazz-ak980-v2-pro");
        assert!(UnlockStep::ALL.iter().all(|&step| offered(v2, &v2.modes[0], step) != OWN.contains(&step)));
        // The older Shinetek board takes an effect and its changed keys.
        let ak820 = model("ajazz-ak820");
        let open = open_steps(Standing::Untested, ak820, &ak820.modes[0], None, Some(&all));
        assert_eq!(open.into_iter().collect::<Vec<_>>(), [UnlockStep::Effect, UnlockStep::Keymap]);
        // A backup goes back where every other way worked.
        let v2 = model("ajazz-ak820-v2");
        let ways = [UnlockStep::Effect, UnlockStep::PerKey, UnlockStep::Keymap, UnlockStep::Macros];
        for n in 0..=4 {
            let kept = KeyboardTrial { unlocked: ways[..n].iter().copied().collect(), ..KeyboardTrial::default() };
            let open = open_steps(Standing::Untested, v2, &v2.modes[0], None, Some(&kept));
            assert_eq!((open.len(), open.contains(&UnlockStep::Restore)), (if n == 4 { 5 } else { n }, n == 4));
        }
        // Or once the guide took one, whatever the steps did.
        let kept = KeyboardTrial { backed_up: true, ..KeyboardTrial::default() };
        let open = open_steps(Standing::Untested, v2, &v2.modes[0], None, Some(&kept));
        assert_eq!(open.into_iter().collect::<Vec<_>>(), [UnlockStep::Restore]);
        let again: KeyboardTrial = serde_json::from_value(serde_json::to_value(&kept).unwrap()).unwrap();
        assert!(again.backed_up);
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
        assert_eq!(shut, [UnlockStep::Keymap, UnlockStep::Macros, UnlockStep::Restore, OWN[0], OWN[1]]);
        // Of the keyboards with magnetic switches, one model on one firmware.
        let magnetic = models().iter().find(|m| m.listed() && m.magnetic).unwrap();
        assert!(open_steps(Standing::Untested, magnetic, &magnetic.modes[0], None, None).is_empty());
    }

    /// Its own settings are each keyboard's owner's to open, whatever is
    /// known about the rest, and change nothing about where it stands.
    #[test]
    fn a_keyboards_own_settings_wait_on_their_own() {
        let worked = KeyboardTrial { unlocked: [UnlockStep::Settings].into(), ..KeyboardTrial::default() };
        let at = |id: &str, pid, firmware, kept| {
            let model = model(id);
            Tried { model, mode: usb(model, pid), firmware: Some(firmware), kept, screen: [0, 0] }
        };
        let all: BTreeSet<_> = UnlockStep::ALL.iter().copied().collect();
        // Open to everyone but for this.
        let ak820 = at("ajazz-ak820-pro", 0x8009, 0x0114, None);
        assert_eq!(ak820.standing(), Standing::Verified);
        assert!(ak820.waits(UnlockStep::Settings) && !ak820.open().contains(&UnlockStep::Settings));
        assert_eq!(all.difference(&ak820.settled()).copied().collect::<Vec<_>>(), OWN, "it has no extra effects");
        let opened = at("ajazz-ak820-pro", 0x8009, 0x0114, Some(&worked));
        assert!(!opened.waits(UnlockStep::Settings) && opened.open().contains(&UnlockStep::Settings));
        assert!(!opened.settled().contains(&UnlockStep::Settings), "still a step of the guide");
        assert_eq!(opened.standing(), Standing::Verified);
        // The keyboard they were tried on, as before: open on every
        // firmware, and nothing for the guide to ask about on its own.
        for firmware in [0x0106, 0x0107] {
            let own = at("ajazz-ak980-pro", 0x8009, firmware, None);
            assert!(
                !own.by_guide(UnlockStep::Settings) && own.open().contains(&UnlockStep::Settings),
                "{firmware:04X}"
            );
        }
        // Nobody opens them for a keyboard of the list.
        for m in models().iter().filter(|m| m.id != "ajazz-ak980-pro") {
            for mode in &m.modes {
                let tried = Tried { model: m, mode, firmware: Some(0x0106), kept: None, screen: [0, 0] };
                assert!(!tried.open().contains(&UnlockStep::Settings), "{}", m.id);
            }
        }
    }

    /// The makers' extra effects open for whoever saw one, and an answer
    /// about them says nothing about the effects every keyboard has.
    #[test]
    fn extra_effects_wait_on_their_own() {
        const MORE: UnlockStep = UnlockStep::MoreEffects;

        fn at<'a>(id: &str, kept: Option<&'a KeyboardTrial>) -> Tried<'a> {
            let model = model(id);
            Tried { model, mode: &model.modes[0], firmware: Some(0x0100), kept, screen: [0, 0] }
        }
        let listed = models().iter().filter(|m| !m.modes[0].more_effects.is_empty());
        let plain = listed.clone().find(|m| !m.magnetic && !m.by_choice).unwrap();
        let sk98 = "board-ajazz-sk98-aa";
        for id in [plain.id.as_str(), sk98] {
            let new = at(id, None);
            assert!(new.open().contains(&UnlockStep::Effect), "owners of keyboards like it saw the others");
            assert!(new.waits(MORE) && !new.open().contains(&MORE) && !new.settled().contains(&MORE), "{id}");
            assert!(!new.to_ask().contains(&MORE), "{id}");
            let mut trials = Trials::default();
            trials.answer("k", MORE, StepAnswer::Failed(FailedHow::Nothing), 1);
            let kept = Some(&trials.keyboards["k"]);
            assert!(at(id, kept).open().contains(&UnlockStep::Effect), "{id}");
            assert!(!at(id, kept).open().contains(&MORE), "{id}");
            trials.answer("k", MORE, StepAnswer::Worked, 2);
            let kept = Some(&trials.keyboards["k"]);
            assert!(at(id, kept).open().contains(&MORE) && !at(id, kept).waits(MORE), "{id}");
        }
        assert!(listed.clone().count() > 170);
        // A keyboard whose maker lists none never gets them, whatever a
        // backup file says.
        let all = KeyboardTrial { unlocked: [MORE].into(), ..KeyboardTrial::default() };
        for id in ["ajazz-ak980-v2-pro", "board-nk87-bl-aa", "board-aks075"] {
            assert!(!at(id, Some(&all)).open().contains(&MORE) && !at(id, None).waits(MORE), "{id}");
        }
    }

    /// Keymotion 1.4.2 reads the file whole or not at all: the steps it
    /// doesn't know are kept where it doesn't look.
    #[test]
    fn an_older_keymotion_reads_the_answers_it_knows() {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Then {
            unlocked: BTreeSet<String>,
            failed: BTreeMap<String, String>,
        }
        let before =
            SettingsBefore { saved: Some(KeyboardSettings::driver_default()), answered: true, ..Default::default() };
        let t = KeyboardTrial {
            unlocked: [UnlockStep::Effect, UnlockStep::Settings, UnlockStep::MoreEffects].into(),
            failed: [(UnlockStep::Macros, "stuck".into())].into(),
            settings_before: Some(before),
            changed_ms: 5,
            ..KeyboardTrial::default()
        };
        let json = serde_json::to_string(&t).unwrap();
        assert_eq!(serde_json::from_str::<KeyboardTrial>(&json).unwrap(), t);
        let then: Then = serde_json::from_str(&json).unwrap();
        assert_eq!(then.unlocked.into_iter().collect::<Vec<_>>(), ["effect"]);
        assert_eq!(then.failed.into_keys().collect::<Vec<_>>(), ["macros"]);
        for step in OWN {
            let failed = KeyboardTrial { failed: [(step, "wrong".into())].into(), ..Default::default() };
            let json = serde_json::to_string(&failed).unwrap();
            assert_eq!(serde_json::from_str::<KeyboardTrial>(&json).unwrap(), failed);
            assert!(json.contains(r#""failed":{}"#), "{json}");
        }
        // A step of a Keymotion to come costs nothing else.
        let later = r#"{"unlocked":["effect","somethingNew"],"failed":{"another":"nothing"},"changedMs":1}"#;
        let t: KeyboardTrial = serde_json::from_str(later).unwrap();
        assert_eq!((t.unlocked.len(), t.failed.len(), t.changed_ms), (1, 0, 1));
        let plain = serde_json::to_string(&KeyboardTrial { changed_ms: 1, ..Default::default() }).unwrap();
        assert_eq!(plain, r#"{"unlocked":[],"failed":{},"changedMs":1}"#, "as 1.4.2 writes it");
    }

    /// Putting a backup back is a step only where Keymotion keeps backups of
    /// the keyboard: elsewhere nothing waits for it. For every keyboard on
    /// every firmware an owner answered on, and one nobody did.
    #[test]
    fn only_keyboards_with_backups_have_a_backup_to_try() {
        let mut waits_for_it = 0;
        for m in models() {
            for mode in m.modes_of(ConnectionKind::Usb) {
                let backups = match m.protocol_of(mode).as_str() {
                    "sonix-ff13" | "shinetek-ff02" | "shinetek-ff01" => false,
                    "ajazz-aa" | "sparklink" => true,
                    other => panic!("say here whether Keymotion keeps backups of {other} keyboards"),
                };
                for release in [0x0106, 0x0110, 0x0114, 0x0119, 0x0129, 0x0301, 0x0307, 0x0999] {
                    let firmware = Some(release);
                    let open = free(m, mode, firmware, None);
                    // Its own settings wait on their own.
                    let asked = |s: &&UnlockStep| !OWN.contains(*s) && offered(m, mode, **s);
                    let missing: Vec<_> = UnlockStep::ALL.iter().filter(asked).filter(|s| !open.contains(s)).collect();
                    let nothing_left = match missing[..] {
                        [] => true,
                        [UnlockStep::Restore] => {
                            waits_for_it += usize::from(!open.is_empty());
                            !backups
                        }
                        _ => false,
                    };
                    if !open.is_empty() {
                        let verified = standing(m, mode, firmware, None) == Standing::Verified;
                        let known = m.tested() && mode.firmware_verified(release);
                        assert_eq!(verified, nothing_left || known, "{} {release:04X}", m.id);
                    }
                }
            }
        }
        assert!(waits_for_it > 0, "no keyboard shows the difference");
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

    /// Every keyboard whose screen says nothing special stands exactly as its
    /// model, firmware and answers have it, its own settings aside (they
    /// have a test of their own, above), and so does one whose bytes mean
    /// nothing: it gets the very pictures 1.4.2 sent. Bytes that ask for
    /// them another way shut the pictures, on a keyboard whose model's owners
    /// saw them too, and nothing else.
    #[test]
    fn a_screen_like_nobodys_waits_for_the_guide_and_nothing_else_does() {
        let mut shut = 0;
        for m in models() {
            for mode in m.modes.iter().filter(|q| q.kind == ConnectionKind::Usb) {
                // On the list one firmware stands as another.
                let firmwares: &[u16] = if m.listed() { &[0x0119] } else { &[0x0119, 0x0301, 0x0307] };
                for firmware in firmwares.iter().copied().map(Some) {
                    let tried = |screen| Tried { model: m, mode, firmware, kept: None, screen };
                    let model = standing(m, mode, firmware, None);
                    let plain = tried([0, 0]);
                    let mut open = open_steps(model, m, mode, firmware, None);
                    open.retain(|s| !OWN.contains(s) || (offered(m, mode, *s) && !plain.waits(*s)));
                    assert_eq!((plain.standing(), plain.open()), (model, open.clone()), "{}", m.id);
                    let own = free(m, mode, firmware, None);
                    let alone = OWN.iter().any(|&s| plain.by_guide(s)) && model == Standing::Verified;
                    let settled = if alone { open.clone() } else { own.clone() };
                    assert_eq!((plain.free(), plain.settled()), (own, settled), "{}", m.id);
                    assert_eq!(plain.to_ask(), to_ask(m, mode, firmware, None), "{}", m.id);
                    if !offered(m, mode, UnlockStep::Screen) {
                        continue;
                    }
                    for screen in [[2, 0xFF], [0, 7], [0xFE, 0]] {
                        let t = tried(screen);
                        let (now, then) = ((t.standing(), t.open()), (plain.standing(), plain.open()));
                        assert_eq!(now, then, "{} {screen:?}", m.id);
                        let (now, then) = ((t.free(), t.settled()), (plain.free(), plain.settled()));
                        assert_eq!(now, then, "{} {screen:?}", m.id);
                        assert_eq!(t.to_ask(), plain.to_ask(), "{} {screen:?}", m.id);
                    }
                    for screen in [[1, 0], [0, 1], [1, 0xFF]] {
                        let t = tried(screen);
                        assert_eq!(t.standing(), Standing::Untested, "{}", m.id);
                        let mut want = open.clone();
                        want.retain(|&s| s != UnlockStep::Screen && offered(m, mode, s));
                        assert_eq!(t.open(), want, "{} {screen:?}", m.id);
                        assert!(!t.free().contains(&UnlockStep::Screen) && !t.settled().contains(&UnlockStep::Screen));
                        assert!(!t.to_ask().contains(&UnlockStep::Screen), "the guide asks, not the page");
                        shut += usize::from(open.contains(&UnlockStep::Screen));
                    }
                    // No screen at all: nothing to try there.
                    assert_eq!(tried([NO_SCREEN, 0]).standing(), model, "{}", m.id);
                }
            }
        }
        assert!(shut > 300, "keyboards whose owners' results would have opened it: {shut}");
    }

    #[test]
    fn a_picture_that_worked_counts_for_the_way_it_was_sent() {
        let mk87 = model("board-ajazz-keyboard-aa-8047");
        let (mode, firmware) = (&mk87.modes[0], Some(0x0119));
        let k = key(&mk87.id, firmware);
        let mut t = Trials::default();
        let open = |t: &Trials, screen| {
            let kept = t.keyboards.get(&k);
            Tried { model: mk87, mode, firmware, kept, screen }.open().contains(&UnlockStep::Screen)
        };
        // An answer from before the app looked at these bytes, or for a
        // screen that asked for pictures as every other one does.
        t.answer(&k, UnlockStep::Screen, StepAnswer::Worked, 1);
        t.screen_was(&k, [0, 0]);
        assert!(open(&t, [0, 0]) && !open(&t, [0, 1]) && !open(&t, [1, 0]));
        // A value that means nothing: the very bytes that worked go out.
        assert!(open(&t, [0, 7]) && open(&t, [2, 0]));
        t.screen_was(&k, [1, 9]);
        assert!(open(&t, [1, 9]) && open(&t, [1, 4]) && open(&t, [1, 0]), "a leftover byte that changes");
        assert!(!open(&t, [1, 1]) && !open(&t, [0, 1]));
        t.screen_was(&k, [0, 1]);
        assert!(open(&t, [0, 1]) && !open(&t, [1, 1]) && !open(&t, [1, 9]));
        assert!(open(&t, [0, 9]) && open(&t, [0, 0]), "as owners saw it");
        t.answer(&k, UnlockStep::Screen, StepAnswer::Failed(FailedHow::Wrong), 2);
        assert!(!open(&t, [0, 1]));
        // Kept with the answers, and left out where there is nothing to say.
        let kept = serde_json::to_value(&t).unwrap();
        assert_eq!(kept["keyboards"][&k]["screen"], serde_json::json!([0, 1]));
        assert!(serde_json::to_value(KeyboardTrial::default()).unwrap().get("screen").is_none());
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
        assert!(!t.bring_in("other@1.00", &[UnlockStep::Settings], 4), "its owner's, on this computer");
        assert!(!t.keyboards.contains_key("other@1.00"), "no empty entry left");
    }

    /// The AULA S75 Pro ("04 xx") on the cable: driven by its family alone
    /// until 1.4.1, on the list since.
    fn s75_pro(firmware: u16) -> kb_core::DetectedKeyboard {
        let on = |usage_page, usage| kb_transport::hid::HidInterface {
            vid: 0x0C45,
            pid: 0x800A,
            release: firmware,
            usage_page,
            usage,
            interface_number: -1,
            bus: kb_transport::hid::Bus::Usb,
            manufacturer: None,
            product: Some("AULA-S75Pro".into()),
            product_stored: false,
            serial: None,
            path: format!("{usage_page:04x}"),
        };
        kb_core::detect(&[on(0x0001, 0x0006), on(0xFF13, 0x0001)], &[]).remove(0)
    }

    /// `trials.json` as Keymotion 1.4.1 and 1.4.2 write it.
    fn kept_by_1_4(keyboards: serde_json::Value) -> Trials {
        let dir = std::env::temp_dir().join(format!(
            "keymotion-trials-{}-{}",
            std::process::id(),
            keyboards.to_string().len()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(FILE), serde_json::json!({ "version": 1, "keyboards": keyboards }).to_string())
            .unwrap();
        let t = Trials::load(&dir);
        // What this version writes, the next start reads the same.
        t.save(&dir).unwrap();
        assert_eq!(Trials::load(&dir), t);
        let _ = std::fs::remove_dir_all(&dir);
        t
    }

    #[test]
    fn a_step_opened_by_the_family_alone_is_open_under_the_keyboards_own_name() {
        NO_PROOFS.set(true);
        const OLD: &str = "family-0c45-800a-aula-s75pro@1.09";
        const NEW: &str = "board-aula-s75pro@1.09";
        let mut t = kept_by_1_4(serde_json::json!({
            OLD: { "unlocked": ["effect"], "failed": { "clock": "nothing" }, "changedMs": 7 },
            "family-0c45-800a-another@1.09": { "unlocked": ["clock"], "failed": {}, "changedMs": 7 },
        }));
        let s75 = s75_pro(0x0109);
        assert_eq!(key(&s75.model.id, s75.firmware), NEW);
        let open = |t: &Trials| {
            let kept = t.keyboards.get(NEW);
            open_steps(standing(s75.model, s75.mode, s75.firmware, kept), s75.model, s75.mode, s75.firmware, kept)
        };
        assert!(open(&t).is_empty());
        let before = t.keyboards.clone();
        // Another firmware is another keyboard.
        assert!(!t.follow(&s75_pro(0x0110)));
        assert_eq!(t.keyboards, before);

        assert!(t.follow(&s75));
        assert_eq!(open(&t).into_iter().collect::<Vec<_>>(), [UnlockStep::Effect], "what was tried, and nothing else");
        assert_eq!(t.keyboards[NEW].failed.keys().copied().collect::<Vec<_>>(), [UnlockStep::Clock]);
        assert_eq!(t.keyboards[NEW].changed_ms, 7);
        assert_eq!(t.keyboards[OLD], before[OLD], "left for an older Keymotion");
        // Once: also after a restart, and after the user skipped the step.
        assert!(!t.follow(&s75));
        t.answer(NEW, UnlockStep::Effect, StepAnswer::Skipped, 9);
        let mut t: Trials = serde_json::from_str(&serde_json::to_string(&t).unwrap()).unwrap();
        assert!(!t.follow(&s75) && open(&t).is_empty());
    }

    /// What was saved counts once for a model (the records don't say on which
    /// firmware), and never beside an answer.
    #[test]
    fn what_was_saved_is_kept_beside_the_answers() {
        use UnlockStep::{Effect, Keymap, Macros};
        let mut t = Trials::default();
        t.answer("a@1.11", Effect, StepAnswer::Worked, 1);
        t.answer("a@1.11", Macros, StepAnswer::Failed(FailedHow::Wrong), 2);
        assert!(t.used("a@1.11", &[Effect, Keymap, Macros]) && !t.used("a@1.11", &[Effect, Keymap, Macros]));
        assert_eq!(t.keyboards["a@1.11"].used, [Keymap].into());
        for step in [Effect, Keymap, Macros] {
            assert!(t.elsewhere("a@1.12", "a", step) && !t.elsewhere("a@1.11", "a", step));
            assert!(!t.elsewhere("b@1.12", "b", step), "another model");
        }
        // 1.4.2 reads the file, and finds its own answers.
        let file = serde_json::to_value(&t).unwrap();
        let kept = &file["keyboards"]["a@1.11"];
        assert_eq!(
            (&kept["unlocked"], &kept["used"]),
            (&serde_json::json!(["effect"]), &serde_json::json!(["keymap"]))
        );
        assert_eq!(serde_json::from_value::<Trials>(file).unwrap(), t);
    }

    #[test]
    fn answers_under_the_keyboards_own_name_come_first() {
        // Both files of someone who used 1.4.1 and then 1.4.2.
        let mut t = kept_by_1_4(serde_json::json!({
            "family-0c45-800a-aula-s75pro@1.09": { "unlocked": ["clock", "effect"], "failed": {}, "changedMs": 7 },
            "board-aula-s75pro@1.09": { "unlocked": ["keymap"], "failed": { "effect": "wrong" }, "changedMs": 8 },
        }));
        assert!(t.follow(&s75_pro(0x0109)));
        let k = &t.keyboards["board-aula-s75pro@1.09"];
        assert_eq!(k.unlocked.iter().copied().collect::<Vec<_>>(), [UnlockStep::Keymap, UnlockStep::Clock]);
        assert_eq!(k.failed.get(&UnlockStep::Effect).map(String::as_str), Some("wrong"), "said later: it stays shut");
        assert_eq!(k.changed_ms, 8);
        // One with nothing to follow gets no entry.
        let mut none = Trials::default();
        assert!(!none.follow(&s75_pro(0x0109)) && none.keyboards.is_empty());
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
