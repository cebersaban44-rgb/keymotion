//! What the test guide itself has a SparkLink keyboard do (guide.rs).
//!
//! Each step changes one thing, tied to what was read before the first of
//! them, with the proof of the magnetic settings around it, and its way back
//! is the keyboard's own bytes. What a step changes is on disk before it goes
//! out ([`Notes`]): the next connection puts it back, whether the app was
//! closed or the cable pulled.

use super::*;
use crate::driver::Held;
use crate::dto::{EffectRequest, GeometryInfo};
use crate::guide::{GuideAnswer, GuideLight, LightChange, Steps, StopReason};
use kb_core::aa::Hex;
use kb_core::spark::macros::free_slot;
use kb_core::spark::snapshot::find_key;
use kb_core::spark::{paint, Light, NewMacro, Over};
use kb_protocol::sonix::macros::{MacroStep, StepKind};
use kb_protocol::spark::keymap::Code;
use kb_protocol::spark::light::{Base, Effect, MAX_LEVEL as FULL, SWATCHES};
use kb_protocol::spark::macros::{MacroStep as OwnStep, Play};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::Duration;

/// Page Down, and what it does in the key step.
const PAGE_DOWN: Code = Code(0x004E);
/// The key that is painted, and its colour.
const ESC: Code = Code(0x0029);
const ORANGE: Rgb = [255, 100, 0];
const PAUSE: Code = Code(0x0048);
/// What the macro types, and how long each of its steps takes.
const WORD: &str = "keymotion";
const STEP_MS: u16 = 20;
/// Opened this short ago, it isn't read once more for a question.
const JUST_READ: Duration = Duration::from_secs(5);

/// One thing the guide changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Part {
    Light,
    Key,
    /// The macro and the key that plays it.
    Macro,
    /// Esc in a colour of its own.
    Paint,
}

/// What the guide changed and hasn't put back, and how it was before the
/// first change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Undo {
    pub parts: Vec<Part>,
    pub before: SparkSnapshot,
    /// The light of the keys as it read right after the guide's last save of
    /// it. Once it is another one, its owner chose that, and it stays. `None`
    /// while a save is on its way and after one that broke off: then the light
    /// from before goes back, whatever there is.
    #[serde(default)]
    pub light: Option<Hex>,
    /// The same for what Page Down does.
    #[serde(default)]
    pub page_down: Option<u16>,
}

/// The guide's notes about one keyboard, on disk.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Notes {
    pub record_id: String,
    pub undo: Option<Undo>,
    /// The backup taken in the guide, to compare with: until the next one, as
    /// the guide can be left for days between two steps.
    pub backup: Option<SparkSnapshot>,
}

impl Notes {
    fn is_empty(&self) -> bool {
        self.undo.is_none() && self.backup.is_none()
    }
}

/// Why the guide stops at `e`; `None`: the app itself refused, and nothing is
/// wrong with the keyboard.
pub fn stops(e: &SparkError) -> Option<StopReason> {
    Some(match e {
        SparkError::Transport(_)
        | SparkError::ShortWrite { .. }
        | SparkError::Readback(_)
        | SparkError::Unproven(_) => StopReason::WriteFailed,
        SparkError::Timeout(_) | SparkError::TooSlow => StopReason::NoAnswer,
        SparkError::Unknown(_)
        | SparkError::Reply(_)
        | SparkError::NotSane(_)
        | SparkError::Stopped(_)
        | SparkError::OtherKeyboard => StopReason::WrongAnswer,
        SparkError::Changed
        | SparkError::OtherProfile { .. }
        | SparkError::OtherSystem
        | SparkError::PaintedByOthers(_)
        | SparkError::MacroTaken(_)
        | SparkError::MacroPlayed { .. }
        | SparkError::MagneticByOthers(_) => StopReason::SettingsChanged,
        SparkError::MagneticUnclear(_) => StopReason::MagneticDiffers,
        SparkError::MagneticChanged(_) | SparkError::Locked => StopReason::MagneticChanged,
        SparkError::Partly(e) => return stops(e),
        SparkError::Blocked(_)
        | SparkError::Channel(_)
        | SparkError::KeptKey { .. }
        | SparkError::MacroRoom { .. }
        | SparkError::NotKept(_)
        | SparkError::Cancelled => return None,
    })
}

/// "keymotion", letter by letter.
fn word() -> Vec<MacroStep> {
    let press = |c: u8| {
        let code = 0x04 + (c - b'a');
        [StepKind::KeyDown, StepKind::KeyUp].map(|kind| MacroStep::new(kind, code, STEP_MS))
    };
    WORD.bytes().flat_map(press).collect()
}

/// The macro of the guide's.
fn typed() -> Result<NewMacro, SparkError> {
    let steps = word().iter().map(OwnStep::from_step).collect::<Result<_, _>>()?;
    Ok(NewMacro { steps, play: Play::Times(0), times: 1 })
}

/// A light, to tell whether it is still the same one.
fn light_bytes(l: &Light) -> Hex {
    Hex([&l.effect.bytes()[..], &l.palette.bytes()].concat())
}

/// The light of the keys in `s`.
fn light_of(s: &SparkSnapshot) -> Option<Light> {
    let keys = s.area(0)?;
    Some(Light { effect: keys.effect()?, palette: keys.palette()? })
}

/// `b` lit, with every value one that can be chosen.
fn in_range(b: Base, effects: u8, double_lamps: bool) -> Base {
    let lamps = if double_lamps { 3 } else { 1 };
    Base {
        on: if (1..=lamps).contains(&b.on) { b.on } else { lamps },
        effect: b.effect.min(effects.saturating_sub(1)),
        brightness: b.brightness.min(FULL),
        speed: b.speed.min(FULL),
        direction: b.direction.min(1),
        colour: if usize::from(b.colour) < SWATCHES { b.colour } else { 0 },
    }
}

/// The next effect that shows by itself. On a sibling keyboard somebody filmed
/// (SU66 Max, `1CA6:3009`) number 16 lights painted keys alone, and 17 to 19
/// wait for a key: after 15 comes 1, colours that run across the keys.
fn next_seen(effect: u8, effects: u8) -> u8 {
    let by_itself = effects.min(16);
    match effect.saturating_add(1) {
        next if next < by_itself => next,
        _ if by_itself > 1 && effect != 1 => 1,
        _ => 0,
    }
}

fn silent() -> Error {
    Error::Spark(SparkError::Timeout(Vec::new()))
}

impl SparkDriver {
    /// How the keyboard was before the guide changed anything: on disk while
    /// something is changed, else as it was read last.
    fn before(&self) -> Result<SparkSnapshot, Error> {
        let noted = self.notes.undo.as_ref().map(|u| &u.before);
        noted.or_else(|| self.snapshot()).cloned().ok_or(Error::NotNow)
    }

    /// Note on disk that `part` is about to change.
    fn opens(&mut self, part: Part) -> Result<(), Error> {
        let before = self.before()?;
        self.tried.push(part);
        let undo =
            self.notes.undo.get_or_insert_with(|| Undo { parts: Vec::new(), before, light: None, page_down: None });
        if !undo.parts.contains(&part) {
            undo.parts.push(part);
        }
        match part {
            Part::Light => undo.light = None,
            Part::Key | Part::Macro => undo.page_down = None,
            Part::Paint => {}
        }
        self.store_notes()
    }

    /// Note what the keyboard holds after the guide's save of `part`, done or
    /// not.
    fn noted(&mut self, part: Part, saved: Result<(), Error>) -> Result<(), Error> {
        // Nothing was read again after a channel that broke.
        let broke = saved.as_ref().is_err_and(Error::is_transport);
        let now = self.snapshot().filter(|_| !broke).cloned();
        if let (Some(now), Some(undo)) = (now, &mut self.notes.undo) {
            if (now.profile, now.system) == (undo.before.profile, undo.before.system) {
                let page_down = || find_key(&undo.before, PAGE_DOWN).and_then(|cell| now.code(0, cell)).map(|c| c.0);
                match part {
                    Part::Light => undo.light = light_of(&now).as_ref().map(light_bytes),
                    Part::Key | Part::Macro => undo.page_down = page_down(),
                    Part::Paint => {}
                }
                self.store_notes()?;
            }
        }
        saved
    }

    /// `part` is as it was.
    fn closes(&mut self, part: Part) -> Result<(), Error> {
        if let Some(undo) = &mut self.notes.undo {
            undo.parts.retain(|p| *p != part);
            if undo.parts.is_empty() {
                self.notes.undo = None;
            }
        }
        self.store_notes()
    }

    fn store_notes(&mut self) -> Result<(), Error> {
        let Some(dir) = self.target.data_dir.as_deref() else {
            return Err(Error::Refused(ReadOnly::NoBackup("the app has no data folder".into()).to_string()));
        };
        self.notes.record_id.clone_from(&self.target.record_id);
        let notes = Some(&self.notes).filter(|n| !n.is_empty());
        kept::put_notes(dir, self.target.usb, self.kb.info().board, notes)
            .map_err(|e| Error::Spark(SparkError::NotKept(e.to_string())))
    }

    /// Something of the guide's is still changed.
    pub(super) fn left_changed(&self) -> bool {
        self.notes.undo.is_some()
    }

    /// Take `s` for what its owner has, from now on.
    fn compares_with(&mut self, s: SparkSnapshot) -> Result<(u64, GeometryInfo), Error> {
        let no_drawing = || Error::Spark(SparkError::NotSane(Vec::new()));
        let drawing = self.told().as_ref().and_then(kb_devices::drawn::geometry).ok_or_else(no_drawing)?;
        self.notes.backup = Some(s);
        self.store_notes()?;
        Ok((now_ms(), GeometryInfo::from_model(&drawing)))
    }

    /// The steps that changed it.
    pub(super) fn parts_left(&self) -> Vec<UnlockStep> {
        let parts = self.notes.undo.iter().flat_map(|u| &u.parts);
        parts
            .map(|part| match part {
                Part::Light => UnlockStep::Effect,
                Part::Key => UnlockStep::Keymap,
                Part::Macro => UnlockStep::Macros,
                Part::Paint => UnlockStep::PerKey,
            })
            .collect()
    }

    /// The guide's notes from before the keyboard's firmware was updated: what
    /// they hold is no longer this keyboard's to get back
    /// (`kb_core::spark::Spark::belongs`), and while they are there the guide
    /// takes no new backup.
    pub(super) fn drop_notes_of_other_firmware(&mut self) {
        let Some(now) = self.snapshot().map(|s| s.device.clone()) else { return };
        let other = |s: &SparkSnapshot| s.device != now;
        let undo = self.notes.undo.as_ref().is_some_and(|u| other(&u.before));
        if !undo && !self.notes.backup.as_ref().is_some_and(other) {
            return;
        }
        tracing::warn!(undo, "the keyboard's firmware is another one now; the guide's notes from before are dropped");
        if undo {
            self.note_error("the firmware was updated; what the guide had changed before is not put back");
        }
        self.notes = Notes::default();
        if let Err(e) = self.store_notes() {
            tracing::warn!("the guide's notes are not dropped on disk: {e}");
        }
    }

    /// After a save that broke off: what the first read after it finds is taken
    /// for what that save left. It goes back, and if that has to wait, a light
    /// or a job for the key chosen meanwhile still stays.
    pub(super) fn note_what_is_there(&mut self) {
        let Some(undo) = &self.notes.undo else { return };
        for part in undo.parts.clone() {
            let open = self.notes.undo.as_ref().is_some_and(|u| match part {
                Part::Light => u.light.is_none(),
                Part::Key | Part::Macro => u.page_down.is_none(),
                Part::Paint => false,
            });
            let noted = if open { self.noted(part, Ok(())) } else { Ok(()) };
            if let Err(e) = noted {
                tracing::warn!("what the guide left on the keyboard is not noted: {e}");
            }
        }
    }

    /// Put back what the guide left changed, each part with a save of its
    /// own. Each is tried; the first error is the result.
    pub(super) fn put_all_back(&mut self) -> Result<(), Error> {
        let Some(Undo { parts, before, .. }) = self.notes.undo.clone() else { return Ok(()) };
        if parts.is_empty() {
            return self.closes(Part::Light);
        }
        let (mut first, mut elsewhere) = (Ok(()), None);
        for part in parts {
            match self.put_back(part, before.clone()) {
                Ok(_) => {}
                Err(e) if e.is_transport() => return Err(e),
                Err(e) => {
                    elsewhere = elsewhere.or(self.elsewhere);
                    first = first.and(Err(e));
                }
            }
        }
        self.elsewhere = elsewhere;
        first
    }

    /// [`Self::put_back`] at a button's word: once more is fine, and not
    /// without anything to put back.
    fn back_again(&mut self, part: Part) -> Result<bool, Error> {
        self.writable()?;
        if !self.tried.contains(&part) && !self.notes.undo.as_ref().is_some_and(|u| u.parts.contains(&part)) {
            return Err(Error::NotNow);
        }
        let before = self.before()?;
        self.put_back(part, before)
    }

    /// Put back what the guide changed for `part`, unless the keyboard holds
    /// something else by now: that is its owner's, and stays. `false`: Esc
    /// keeps its colour, as it couldn't go without other keys' colours.
    fn put_back(&mut self, part: Part, before: SparkSnapshot) -> Result<bool, Error> {
        // On another profile, which can be for days, no more is asked than
        // that.
        let here = match part {
            Part::Light | Part::Paint => self.kb.belongs(&before),
            Part::Key | Part::Macro => self.kb.belongs_now(&before),
        };
        self.after_io();
        self.check(here)?;
        let (light, held) = self.notes.undo.as_ref().map(|u| (u.light.clone(), u.page_down)).unwrap_or_default();
        // The one key the guide changes, and nothing else of its owner's.
        let cell = find_key(&before, PAGE_DOWN);
        let esc = find_key(&before, ESC).map(|cell| paint::cells_of(&before, &[cell])).unwrap_or_default();
        let back = self.save(move |kb, _| {
            let key_back = |kb: &mut Spark| {
                let Some(cell) = cell else { return Ok(()) };
                let ours = match held {
                    Some(held) => kb.code_now(&before, cell)?.0 == held,
                    None => true,
                };
                match ours {
                    true => kb.set_keys(&before, &BTreeMap::from([(cell, PAGE_DOWN)])).map(drop),
                    false => Ok(()),
                }
            };
            match part {
                // Painted by somebody else since: a colour that couldn't be
                // put back is not taken away.
                Part::Paint => match kb.paint(&before, &esc, &BTreeMap::new()) {
                    Ok(_) => {}
                    Err(SparkError::PaintedByOthers(_)) => return Ok(false),
                    Err(e) => return Err(e),
                },
                Part::Light => {
                    if light.is_none() || light == Some(light_bytes(&kb.light(0)?)) {
                        kb.restore_light(&before, 0)?;
                    }
                }
                Part::Key => key_back(kb)?,
                // The key first, so that none plays a macro half gone. Another
                // macro in that slot by now is somebody else's, and stays.
                Part::Macro => {
                    key_back(kb)?;
                    if let Some(slot) = free_slot(&before) {
                        kb.take_back_macro(&before, slot, &typed()?)?;
                    }
                }
            }
            Ok(true)
        })?;
        self.closes(part)?;
        Ok(back)
    }

    /// Page Down is one step's at a time: what another left on it goes back
    /// first.
    fn frees_page_down(&mut self, before: &SparkSnapshot) -> Result<(), Error> {
        for part in [Part::Key, Part::Macro] {
            if self.notes.undo.as_ref().is_some_and(|u| u.parts.contains(&part)) {
                self.put_back(part, before.clone())?;
            }
        }
        Ok(())
    }

    /// A light next to the one from before the guide.
    fn shows(&self, light: &Light) -> Option<GuideLight> {
        let s = pages::settings(light)?;
        let level = |l: &Light| l.effect.base().brightness;
        let before = self.before().ok().as_ref().and_then(light_of);
        let change = match before.map(|b| level(light).cmp(&level(&b))) {
            Some(std::cmp::Ordering::Less) => LightChange::Dimmer,
            Some(std::cmp::Ordering::Greater) => LightChange::Brighter,
            _ => LightChange::Same,
        };
        Some(GuideLight { effect: s.into(), exact: true, change })
    }

    /// Change the light from before the guide, and nothing but its effect.
    /// `to` gets it lit and in range, and the number of effects there are.
    fn show_other(&mut self, to: impl FnOnce(Base, u8) -> Base) -> Result<GuideLight, Error> {
        self.writable()?;
        let before = self.before()?;
        let (Some(old), Some(keys)) = (light_of(&before), before.area(0)) else { return Err(Error::NotNow) };
        let base = to(in_range(old.effect.base(), keys.effects, before.double_lamps), keys.effects);
        let effect = self.check(Effect::chosen(base).map_err(SparkError::from))?;
        let light = Light { effect, ..old };
        self.opens(Part::Light)?;
        let saved = self.save(move |kb, _| kb.set_light(&before, 0, &light).map(drop));
        self.noted(Part::Light, saved)?;
        self.shows(&light).ok_or(Error::NotNow)
    }
}

impl Steps for SparkDriver {
    /// Opening it read everything; once more for a keyboard that stays
    /// plugged in between two visits of the guide.
    fn ask(&mut self) -> Result<GuideAnswer, Error> {
        if !self.read_at.is_some_and(|at| at.elapsed() < JUST_READ) {
            self.connect();
        }
        self.reopen_needed()?;
        if matches!(self.read, LastRead::Failed(_)) {
            return Err(silent());
        }
        match self.read_only() {
            None => {}
            Some(ReadOnly::MagneticChanged(_)) => return Err(Error::Spark(SparkError::Locked)),
            Some(ReadOnly::NotSane(_)) => return Err(Error::Spark(SparkError::NotSane(Vec::new()))),
            Some(r) => return Err(Error::Refused(r.to_string())),
        }
        Ok(GuideAnswer {
            firmware: Some(self.kb.info().firmware.to_string()),
            unread: Some(Vec::new()),
            light: self.light(),
            ..GuideAnswer::done()
        })
    }

    fn light(&self) -> Option<GuideLight> {
        self.shows(&light_of(&self.before().ok()?)?)
    }

    /// It does, and its light is known without waiting for that.
    fn tells_its_light(&self) -> bool {
        false
    }

    /// None to pick from: it says itself which one it has.
    fn lights(&self) -> Vec<EffectRequest> {
        Vec::new()
    }

    fn pick(&mut self, _light: &EffectRequest) -> Result<GuideLight, Error> {
        self.light().ok_or(Error::NotNow)
    }

    /// One of the app's five levels darker, or brighter from the lowest.
    fn dimmer(&mut self) -> Result<GuideLight, Error> {
        let level = FULL / 5;
        self.show_other(|b, _| {
            let darker = b.brightness.checked_sub(level).filter(|&l| l >= level);
            Base { brightness: darker.unwrap_or(b.brightness + level), ..b }
        })
    }

    /// The light from before, or one its owner chose meanwhile.
    fn back(&mut self) -> Result<GuideLight, Error> {
        self.writable()?;
        let before = self.before()?;
        self.put_back(Part::Light, before)?;
        let light = self.snapshot().and_then(light_of).ok_or(Error::NotNow)?;
        self.shows(&light).ok_or(Error::NotNow)
    }

    /// No maker's program shows how a live stream ends here: none begins.
    fn show(&mut self) -> Result<bool, Error> {
        Err(Error::Waits(NO_LIVE))
    }

    fn end_show(&mut self) -> Result<(), Error> {
        Ok(())
    }

    /// Only where no key is painted: another one's colour couldn't be put
    /// back for sure.
    fn paint_esc(&mut self) -> Result<(), Error> {
        self.writable()?;
        let before = self.before()?;
        let cell = find_key(&before, ESC).ok_or(Error::NotNow)?;
        if !paint::painted(&before).is_empty() {
            return Err(Error::NotNow);
        }
        self.opens(Part::Paint)?;
        let esc = BTreeMap::from([(cell, ORANGE)]);
        let orange = esc.clone();
        self.save(move |kb, _| kb.paint(&before, &paint::cells_of(&before, esc.keys()), &esc))?;
        self.note_paint_read(&orange);
        Ok(())
    }

    /// Not once one of the guide's own is there: that goes back first.
    fn colors_off(&mut self) -> Result<(), Error> {
        self.writable()?;
        self.put_all_back()?;
        self.remove_key_colors()
    }

    fn paint_back(&mut self) -> Result<bool, Error> {
        self.back_again(Part::Paint)
    }

    /// The app's record isn't asked: the keyboard tells what the key does.
    fn change_key(&mut self, _held: &Held) -> Result<(), Error> {
        self.writable()?;
        let before = self.before()?;
        let cell = find_key(&before, PAGE_DOWN).ok_or(Error::NotNow)?;
        let keys = BTreeMap::from([(cell, PAUSE)]);
        self.frees_page_down(&before)?;
        self.opens(Part::Key)?;
        let saved = self.save(move |kb, _| kb.set_keys(&before, &keys).map(drop));
        self.noted(Part::Key, saved)
    }

    fn key_back(&mut self) -> Result<(), Error> {
        self.back_again(Part::Key).map(drop)
    }

    fn backup(&mut self) -> Result<(u64, GeometryInfo), Error> {
        if self.left_changed() {
            // Its owner's settings first.
            return Err(Error::NotNow);
        }
        self.writable()?;
        let first = self.before()?;
        self.connect();
        self.reopen_needed()?;
        let second = self.snapshot().cloned().ok_or_else(silent)?;
        if second != first {
            // Two answers to the same questions: nothing to rely on.
            return Err(Error::Spark(SparkError::Changed));
        }
        self.compares_with(second)
    }

    /// Whoever it was: what the keyboard holds now is what its owner has.
    fn own_change(&mut self) -> Result<(u64, GeometryInfo), Error> {
        let locked = matches!(self.locked, Some(ReadOnly::MagneticChanged(_)));
        if self.locked.is_some() && !locked {
            return Err(Error::NotNow);
        }
        // Read first: a keyboard that gives no answer stays locked.
        self.connect();
        self.reopen_needed()?;
        let now = self.snapshot().cloned().ok_or_else(silent)?;
        if locked {
            if let Some(dir) = self.target.data_dir.as_deref() {
                kept::remove_lock(dir, self.target.usb, self.kb.info().board)
                    .map_err(|e| Error::Spark(SparkError::NotKept(e.to_string())))?;
            }
            tracing::warn!("its owner says the magnetic settings are theirs; the keyboard is no longer locked");
            self.locked = None;
            self.kb.unlock();
        }
        self.compares_with(now)
    }

    fn stays(&self) -> Vec<UnlockStep> {
        match self.locked {
            Some(_) => self.parts_left(),
            None => Vec::new(),
        }
    }

    fn profile_left(&self) -> Option<u8> {
        let at = self.notes.undo.as_ref().map(|u| &u.before).or(self.notes.backup.as_ref())?.profile;
        let moved = || self.snapshot().filter(|s| s.profile != at).map(|_| at);
        self.elsewhere.unwrap_or_else(moved)
    }

    fn same_light(&mut self) -> Result<GuideLight, Error> {
        self.writable()?;
        let before = self.before()?;
        let light = light_of(&before).ok_or(Error::NotNow)?;
        self.save(move |kb, _| kb.rewrite_effect(&before, 0))?;
        self.shows(&light).ok_or(Error::NotNow)
    }

    fn other_light(&mut self) -> Result<GuideLight, Error> {
        self.show_other(|b, effects| Base { effect: next_seen(b.effect, effects), ..b })
    }

    fn after_replug(&mut self) -> Result<GuideLight, Error> {
        if !self.read_at.is_some_and(|at| at.elapsed() < JUST_READ) {
            self.connect();
        }
        self.reopen_needed()?;
        let light = self.snapshot().and_then(light_of).ok_or_else(silent)?;
        self.shows(&light).ok_or_else(silent)
    }

    /// Every key's magnetic settings next to the guide's backup.
    fn compare(&mut self) -> Result<(), Error> {
        let backup = self.notes.backup.clone().ok_or(Error::NotNow)?;
        let result = self.kb.compare_with(&backup);
        self.after_io();
        self.check(result)
    }

    fn put_macro(&mut self, _held: &Held) -> Result<(), Error> {
        self.writable()?;
        let before = self.before()?;
        let cell = find_key(&before, PAGE_DOWN).ok_or(Error::NotNow)?;
        let slot = free_slot(&before).ok_or(Error::NotNow)?;
        let new = self.check(typed())?;
        let plays = self.check(Code::play_macro(slot).map_err(SparkError::from))?;
        let keys = BTreeMap::from([(cell, plays)]);
        self.frees_page_down(&before)?;
        self.opens(Part::Macro)?;
        let saved = self.save(move |kb, _| {
            kb.set_macro(&before, slot, Over::Nothing, &new)?;
            kb.set_keys(&before, &keys).map(drop)
        });
        self.noted(Part::Macro, saved)
    }

    /// It is read back each time: the first one that arrives is enough.
    fn macro_back(&mut self, _held: &Held) -> Result<bool, Error> {
        self.back_again(Part::Macro).map(|_| true)
    }

    /// The guide is left, for now or for good: what it changed goes back.
    fn undo(&mut self) -> Result<(), Error> {
        self.put_all_back()
    }

    /// What it said of itself; nothing its owner set is in there.
    fn reports(&self) -> Vec<Vec<u8>> {
        // The introduction's three, whatever else is kept there.
        self.kb.replies().iter().take(3).cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::next_seen;

    #[test]
    fn another_effect_is_one_that_shows_by_itself() {
        assert_eq!([3, 14, 15, 16, 17, 18, 19].map(|now| next_seen(now, 20)), [4, 15, 1, 1, 1, 1, 1]);
        assert_eq!((next_seen(1, 2), next_seen(0, 1), next_seen(24, 30)), (0, 0, 1));
        for effects in 2..=64 {
            for now in 0..effects {
                let next = next_seen(now, effects);
                assert!(next != now && next < effects.min(16), "{now} of {effects}: {next}");
            }
        }
    }
}
