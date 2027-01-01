//! What the test guide itself has a SparkLink keyboard do (guide.rs).
//!
//! Each step changes one thing, tied to the backup read last, with the proof
//! of the magnetic settings around it, and its way back is the backup's own
//! bytes. What a step changed and hasn't put back is in a file before it goes
//! out ([`super::kept::Undo`]): the next connection puts it back, whether the
//! app was closed or the cable pulled.

use super::*;
use crate::dto::GeometryInfo;
use crate::guide::{GuideAnswer, GuideLight, LightChange, Steps, StopReason};
use kb_core::keymap::LayerMap;
use kb_core::spark::macros::free_slot;
use kb_core::spark::snapshot::find_key;
use kb_core::spark::{Light, NewMacro};
use kb_protocol::sonix::macros::{MacroStep, StepKind};
use kb_protocol::spark::keymap::Code;
use kb_protocol::spark::light::{Base, Effect};
use kb_protocol::spark::macros::{MacroStep as OwnStep, Play};
use std::collections::BTreeMap;
use std::time::Duration;

/// Page Down, and what it does in the key step.
const PAGE_DOWN: Code = Code(0x004E);
const PAUSE: Code = Code(0x0048);
/// The macro types this.
const WORD: &str = "keymotion";
/// Between two steps of the macro.
const STEP_MS: u16 = 20;

/// Why the guide stops at `e`; `None`: the app itself refused, and nothing is
/// wrong with the keyboard.
pub fn stops(e: &SparkError) -> Option<StopReason> {
    Some(match e {
        SparkError::Transport(_) | SparkError::ShortWrite { .. } | SparkError::Readback(_) | SparkError::Unproven(_) => {
            StopReason::WriteFailed
        }
        SparkError::Timeout(_) | SparkError::TooSlow => StopReason::NoAnswer,
        SparkError::Unknown(_)
        | SparkError::Reply(_)
        | SparkError::NotSane(_)
        | SparkError::Stopped(_)
        | SparkError::OtherKeyboard => StopReason::WrongAnswer,
        SparkError::Changed
        | SparkError::OtherProfile { .. }
        | SparkError::OtherSystem
        | SparkError::MagneticByOthers(_) => StopReason::SettingsChanged,
        SparkError::MagneticChanged(_) | SparkError::Locked => StopReason::MagneticChanged,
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
    let letter = |c: u8| 0x04 + (c - b'a');
    let press = |code| [StepKind::KeyDown, StepKind::KeyUp].map(|kind| MacroStep::new(kind, code, STEP_MS));
    WORD.bytes().flat_map(|c| press(letter(c))).collect()
}

impl SparkDriver {
    /// The backup the guide's steps go back to: what was read before the
    /// first of them, which an interrupted one left on disk too.
    fn before(&self) -> Result<SparkSnapshot, Error> {
        let undo = self.undo.as_ref().map(|u| &u.before);
        undo.or_else(|| self.snapshot()).cloned().ok_or(Error::NotNow)
    }

    /// Note on disk that `part` of the keyboard is not as its owner had it,
    /// before it is changed.
    fn open_undo(&mut self, part: Part) -> Result<(), Error> {
        let before = self.before()?;
        let undo = self.undo.get_or_insert_with(|| Undo { before, parts: Vec::new() });
        if !undo.parts.contains(&part) {
            undo.parts.push(part);
        }
        self.store_undo()
    }

    /// `part` is back.
    fn close_undo(&mut self, part: Part) -> Result<(), Error> {
        if let Some(undo) = &mut self.undo {
            undo.parts.retain(|p| *p != part);
        }
        if self.undo.as_ref().is_some_and(|u| u.parts.is_empty()) {
            self.undo = None;
        }
        self.store_undo()
    }

    fn store_undo(&self) -> Result<(), Error> {
        let Some(dir) = self.target.data_dir.as_deref() else {
            return Err(Error::Refused(ReadOnly::NoBackup("the app has no data folder".into()).to_string()));
        };
        kept::put_undo(dir, self.target.usb, self.kb.info().board, self.undo.as_ref())
            .map_err(|e| Error::Spark(SparkError::NotKept(e.to_string())))
    }

    /// Put back what the guide left changed, all of it or an error.
    pub(super) fn put_all_back(&mut self) -> Result<(), Error> {
        let Some(Undo { before, parts }) = self.undo.clone() else { return Ok(()) };
        for part in parts {
            let before = before.clone();
            match part {
                Part::Lights => self.save(&[part], move |kb, _| kb.restore_lights(&before)).map(drop),
                Part::Keys => self.save(&[part], move |kb, _| kb.restore_keys(&before)).map(drop),
                Part::Macros => self.save(&[Part::Keys, part], move |kb, _| kb.restore(&before)).map(drop),
            }?;
            self.close_undo(part)?;
        }
        Ok(())
    }

    /// The light of the keys as `s` has it.
    fn light_of(s: &SparkSnapshot) -> Option<Light> {
        let keys = s.area(0)?;
        Some(Light { effect: keys.effect()?, palette: keys.palette()? })
    }

    /// What shows now, next to the light from before the guide.
    fn shows(&self, light: &Light) -> Option<GuideLight> {
        let s = pages::settings(light)?;
        let level = |l: &Light| l.effect.base().brightness;
        let before = self.before().ok().as_ref().and_then(Self::light_of);
        let change = match before.map(|b| level(light).cmp(&level(&b))) {
            Some(std::cmp::Ordering::Less) => LightChange::Dimmer,
            Some(std::cmp::Ordering::Greater) => LightChange::Brighter,
            _ => LightChange::Same,
        };
        Some(GuideLight { effect: s.into(), exact: true, change })
    }

    /// Make the keys' light `to`, from the one from before the guide.
    fn show_light(&mut self, to: impl FnOnce(Base, u8) -> Base) -> Result<GuideLight, Error> {
        self.writable()?;
        let before = self.before()?;
        let (Some(old), Some(keys)) = (Self::light_of(&before), before.area(0)) else { return Err(Error::NotNow) };
        let chosen = Effect::chosen(to(old.effect.base(), keys.effects)).map_err(SparkError::from);
        let light = Light { effect: self.check(chosen)?, ..old };
        self.open_undo(Part::Lights)?;
        self.save(&[Part::Lights], move |kb, _| kb.set_light(&before, 0, &light))?;
        self.shows(&light).ok_or(Error::NotNow)
    }

    fn page_down(s: &SparkSnapshot) -> Result<u8, Error> {
        find_key(s, PAGE_DOWN).ok_or(Error::NotNow)
    }
}

/// `b` with every value in the range somebody could choose.
fn in_range(b: Base, effects: u8) -> Base {
    Base {
        on: b.on.clamp(1, 3),
        effect: b.effect.min(effects.saturating_sub(1)),
        brightness: b.brightness.min(100),
        speed: b.speed.min(100),
        direction: b.direction.min(1),
        colour: if b.colour < 8 { b.colour } else { 0 },
    }
}

impl Steps for SparkDriver {
    /// Opening it asked everything; asked once more here, for a keyboard that
    /// stays plugged in between two visits of the guide.
    fn ask(&mut self) -> Result<GuideAnswer, Error> {
        self.connect();
        self.reopen_needed()?;
        self.put_all_back()?;
        if let LastRead::Failed(_) = self.read {
            return Err(Error::Spark(SparkError::Timeout(Vec::new())));
        }
        if let Some(r) = self.read_only() {
            return Err(match r {
                ReadOnly::MagneticChanged(_) => Error::Spark(SparkError::Locked),
                ReadOnly::NotSane(_) => Error::Spark(SparkError::NotSane(Vec::new())),
                r => Error::Refused(r.to_string()),
            });
        }
        Ok(GuideAnswer {
            firmware: Some(self.kb.info().firmware.to_string()),
            tells_light: Some(true),
            light: self.light(),
            ..GuideAnswer::done()
        })
    }

    fn light(&self) -> Option<GuideLight> {
        self.shows(&Self::light_of(&self.before().ok()?)?)
    }

    /// It tells its light whenever it is asked: nothing to wait for.
    fn tells_its_light(&self) -> bool {
        true
    }

    fn lights(&self) -> Vec<crate::dto::EffectRequest> {
        Vec::new()
    }

    fn pick(&mut self, _light: &crate::dto::EffectRequest) -> Result<GuideLight, Error> {
        self.light().ok_or(Error::NotNow)
    }

    /// One of the app's five levels darker, or brighter from the lowest.
    fn dimmer(&mut self) -> Result<GuideLight, Error> {
        self.show_light(|b, effects| {
            let b = in_range(b, effects);
            let brightness = if b.brightness >= 40 { b.brightness - 20 } else { b.brightness + 20 };
            Base { brightness, ..b }
        })
    }

    fn back(&mut self) -> Result<GuideLight, Error> {
        self.writable()?;
        let before = self.before()?;
        let light = Self::light_of(&before).ok_or(Error::NotNow)?;
        self.save(&[Part::Lights], move |kb, _| kb.restore_lights(&before))?;
        self.close_undo(Part::Lights)?;
        self.shows(&light).ok_or(Error::NotNow)
    }

    /// No maker's program shows how a stream ends here: none is started.
    fn show(&mut self) -> Result<bool, Error> {
        Err(Error::Waits(super::NO_LIVE))
    }

    fn end_show(&mut self) -> Result<(), Error> {
        Ok(())
    }

    fn paint_esc(&mut self) -> Result<(), Error> {
        Err(Error::NotNow)
    }

    /// The record is not needed: the keyboard tells what the key does.
    fn change_key(&mut self, _held: &LayerMap) -> Result<(), Error> {
        self.writable()?;
        let before = self.before()?;
        let keys = BTreeMap::from([(Self::page_down(&before)?, PAUSE)]);
        self.open_undo(Part::Keys)?;
        self.save(&[Part::Keys], move |kb, _| kb.set_keys(&before, &keys)).map(drop)
    }

    fn key_back(&mut self) -> Result<(), Error> {
        self.writable()?;
        let before = self.before()?;
        self.save(&[Part::Keys], move |kb, _| kb.restore_keys(&before))?;
        self.close_undo(Part::Keys)
    }

    fn backup(&mut self) -> Result<(u64, GeometryInfo), Error> {
        self.writable()?;
        let first = self.before()?;
        self.connect();
        self.reopen_needed()?;
        let Some(second) = self.snapshot() else {
            return Err(Error::Spark(SparkError::Timeout(Vec::new())));
        };
        if *second != first {
            // Two answers to the same questions: nothing to rely on.
            return Err(Error::Spark(SparkError::Changed));
        }
        let drawing = self.told().ok_or_else(|| Error::Spark(SparkError::NotSane(Vec::new())))?;
        let drawing = kb_devices::drawn::geometry(&drawing).ok_or(Error::Spark(SparkError::NotSane(Vec::new())))?;
        Ok((now_ms(), GeometryInfo::from(&drawing)))
    }

    fn same_light(&mut self) -> Result<GuideLight, Error> {
        self.writable()?;
        let before = self.before()?;
        let light = Self::light_of(&before).ok_or(Error::NotNow)?;
        self.save(&[Part::Lights], move |kb, _| kb.rewrite_effect(&before, 0))?;
        self.shows(&light).ok_or(Error::NotNow)
    }

    /// The next effect it says it has; everything else as it was.
    fn other_light(&mut self) -> Result<GuideLight, Error> {
        self.show_light(|b, effects| {
            let b = in_range(b, effects);
            Base { effect: (b.effect + 1) % effects.max(1), ..b }
        })
    }

    fn after_replug(&mut self) -> Result<GuideLight, Error> {
        self.connect();
        self.reopen_needed()?;
        let light = self.snapshot().and_then(Self::light_of);
        light.and_then(|l| self.shows(&l)).ok_or(Error::Spark(SparkError::Timeout(Vec::new())))
    }

    /// Everything read again, and every key's magnetic settings next to the
    /// backup's.
    fn compare(&mut self) -> Result<(), Error> {
        let before = self.before()?;
        self.connect();
        self.reopen_needed()?;
        let Some(now) = self.snapshot() else { return Err(Error::Spark(SparkError::Timeout(Vec::new()))) };
        let changed = kb_core::spark::magnetic_changes(&before.own, &now.own);
        if changed.is_empty() {
            return Ok(());
        }
        if before.profile != now.profile || self.kb.watch().magnetic > 0 {
            return Err(Error::Spark(SparkError::MagneticByOthers(changed)));
        }
        self.lock(changed.len());
        Err(Error::Spark(SparkError::MagneticChanged(changed)))
    }

    fn put_macro(&mut self) -> Result<(), Error> {
        self.writable()?;
        let before = self.before()?;
        let (cell, slot) = (Self::page_down(&before)?, free_slot(&before).ok_or(Error::NotNow)?);
        let steps: Result<Vec<_>, _> = word().iter().map(OwnStep::from_step).collect();
        let new = NewMacro { steps: self.check(steps.map_err(SparkError::from))?, play: Play::Times(0), times: 1 };
        let code = Code::play_macro(slot).map_err(SparkError::from);
        let keys = BTreeMap::from([(cell, self.check(code)?)]);
        self.open_undo(Part::Macros)?;
        self.save(&[Part::Macros, Part::Keys], move |kb, _| {
            kb.set_macro(&before, slot, &new)?;
            kb.set_keys(&before, &keys)
        })
        .map(drop)
    }

    fn macro_back(&mut self) -> Result<(), Error> {
        self.writable()?;
        let before = self.before()?;
        self.save(&[Part::Macros, Part::Keys], move |kb, _| {
            // The key first, so that none plays a macro half gone.
            kb.restore_keys(&before)?;
            match free_slot(&before) {
                Some(slot) => kb.restore_macro(&before, slot),
                None => Ok(()),
            }
        })?;
        self.close_undo(Part::Macros)
    }

    fn undo(&mut self) -> Result<(), Error> {
        self.put_all_back()
    }

    fn reports(&self) -> Vec<Vec<u8>> {
        // What it is, without the serial number; nothing its owner set.
        self.kb.replies().to_vec()
    }
}

/// Kept for the time a step may take.
#[allow(dead_code)]
const _: Duration = Duration::ZERO;
