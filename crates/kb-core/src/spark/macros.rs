//! Writing macros: a slot's head, then its steps, 15 to a packet, in the
//! order AJAZZ's program sends them; each packet once, and everything read
//! back. Like the lights, a save belongs to a backup and its profile
//! ([`super::lights`]).
//!
//! A slot is somebody's until it is shown to be empty. A new macro goes only
//! into an empty slot that no key plays, or over the one macro the caller
//! names, as it was read; whatever else is in there is left alone
//! ([`SparkError::MacroTaken`]). Putting back is the exception: a slot half
//! written has to be written over, whatever it holds.
//!
//! All macros share the room for their steps, and how the keyboard keeps them
//! apart isn't known from any file: nothing is written past the length of a
//! macro, and the other slots are read before and after.

use super::lights::{Replied, Tie};
use super::snapshot::{steps as steps_of, MacroRecord};
use super::{keymap, Read, Result, Spark, SparkError, SparkSnapshot};
use kb_protocol::spark::global::MacroSpace;
use kb_protocol::spark::guard::{guard_write, Told};
use kb_protocol::spark::keymap::Binding;
use kb_protocol::spark::macros::{self as wire, MacroHead, MacroStep, Play, STEPS_PER_PART};
use kb_protocol::spark::{cell, CodecError, Write, CELLS, LAYERS, ROWS};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// A macro somebody made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewMacro {
    pub steps: Vec<MacroStep>,
    pub play: Play,
    /// How often it plays for one press (1–9999); of no meaning while held.
    pub times: u16,
}

impl NewMacro {
    /// What a slot reads as once it is in it.
    pub fn record(&self, slot: u8) -> Result<MacroRecord> {
        MacroRecord::new(slot, self.head()?, &self.steps)
    }

    fn head(&self) -> Result<MacroHead> {
        let count = u16::try_from(self.steps.len()).unwrap_or(u16::MAX);
        Ok(MacroHead::chosen(count, self.play, self.times)?)
    }

    /// Whether a key is still down when it ends: it would stay down.
    fn holds_a_key(&self) -> bool {
        let mut down = BTreeSet::new();
        for s in &self.steps {
            if s.down {
                down.insert(s.code);
            } else {
                down.remove(&s.code);
            }
        }
        !down.is_empty()
    }
}

/// What a new macro takes the place of.
#[derive(Debug, Clone, Copy)]
pub enum Over<'a> {
    /// Nothing: the slot has to be empty, and no key may play it.
    Nothing,
    /// The same, and keys may play it: where the keys are saved before the
    /// macros, it is theirs.
    Played,
    /// This macro, as it was read, which the caller answers for. Keys may
    /// play it: pressed in this moment, one plays a part of it.
    Macro(&'a MacroRecord),
}

/// A slot a save is changing. Kept on disk while it runs: a macro that broke
/// off half written looks like nobody's, and only who wrote it can tell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Halfway {
    pub slot: u8,
    /// What was in it; `None` for none.
    pub held: Option<MacroRecord>,
    /// What it gets; `None` for none.
    pub gets: Option<MacroRecord>,
}

/// What a save left in a slot ([`Halfway::left`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Left {
    /// What was there.
    Before,
    /// What it was to get, whole.
    After,
    /// A part of the one over a part of the other.
    Between,
    /// Something nobody here wrote.
    Other,
}

impl Halfway {
    pub fn left(&self, macros: &[MacroRecord]) -> Left {
        let now = held_in(macros, self.slot);
        if now == self.gets.as_ref() {
            return Left::After;
        }
        if now == self.held.as_ref() {
            return Left::Before;
        }
        let Some(now) = now else { return Left::Other };
        let ours: Vec<&MacroRecord> = self.held.iter().chain(&self.gets).collect();
        // Memory nothing was written to, and what an erased step is.
        let blank = [MacroStep::default(), MacroStep::from_bytes([0xFF; 4])];
        let steps: Vec<Vec<MacroStep>> = ours.iter().map(|m| steps_of(m)).collect();
        let fits = |(i, s): (usize, &MacroStep)| blank.contains(s) || steps.iter().any(|m| m.get(i) == Some(s));
        let between = ours.iter().any(|m| m.head == now.head) && steps_of(now).iter().enumerate().all(fits);
        if between || self.gets.as_ref().is_some_and(|new| begun(now, new.head(), &steps_of(new))) {
            Left::Between
        } else {
            Left::Other
        }
    }
}

/// Whether `now` is the macro with this head and these steps as far as a save
/// got: its first part is there whole. Behind what was written the memory can
/// hold anything, the steps of a macro deleted long ago too.
fn begun(now: &MacroRecord, head: Option<MacroHead>, steps: &[MacroStep]) -> bool {
    let first = &steps[..steps.len().min(STEPS_PER_PART)];
    head.is_some() && now.head() == head && !first.is_empty() && steps_of(now).starts_with(first)
}

/// A slot for a macro that gets in nobody's way: empty, and no key of the
/// backup plays it. From the end, as people and AJAZZ's program start at the
/// front.
pub fn free_slot(s: &SparkSnapshot) -> Option<u8> {
    let codes = || (0..LAYERS).flat_map(|layer| (0..CELLS as u8).filter_map(move |c| s.code(layer, c)));
    let played = |slot: u8| codes().any(|code| code.binding() == Binding::Macro(slot));
    (0..s.macro_slots).rev().find(|&slot| held_in(&s.macros, slot).is_none() && !played(slot))
}

/// The macro in `slot`; `None` for an empty one, or one nothing was ever
/// written to.
pub fn held_in(macros: &[MacroRecord], slot: u8) -> Option<&MacroRecord> {
    macros.iter().find(|m| m.slot == slot && !m.head().is_some_and(MacroHead::is_empty))
}

/// An error unless `slot` is empty, or holds exactly `over`.
fn only_holds(now: &[MacroRecord], slot: u8, over: Option<&MacroRecord>) -> Result<()> {
    if held_in(now, slot) == over {
        Ok(())
    } else {
        Err(SparkError::MacroTaken(slot))
    }
}

/// The packets that put a macro into its slot.
fn packets(slot: u8, head: MacroHead, steps: &[MacroStep]) -> Vec<Write> {
    let parts = (0u8..).zip(steps.chunks(STEPS_PER_PART));
    let parts = parts.map(|(part, steps)| Write::MacroSteps { slot, part, steps: steps.to_vec() });
    std::iter::once(Write::MacroHead { slot, head }).chain(parts).collect()
}

/// The same, as something the keyboard itself told.
fn told(head: MacroHead, steps: &[MacroStep]) -> Vec<Told> {
    let parts = (0u8..).zip(steps.chunks(STEPS_PER_PART));
    let parts = parts.map(|(part, steps)| Told::Steps { part, steps: wire::whole_part(steps) });
    std::iter::once(Told::Macro(head)).chain(parts).collect()
}

/// A refusal ends a macro, also when the slot reads as it should: what it
/// held before may look the same.
fn taken(write: &Write, replied: Replied) -> Result<()> {
    match replied {
        Replied::Refused => Err(SparkError::Unknown(write.bytes()?[..write.head_len()].to_vec())),
        Replied::Yes | Replied::No => Ok(()),
    }
}

impl Spark {
    /// Put `new` into `slot`, which holds `over` and nothing else. An error
    /// if the steps don't fit beside the other macros', if a key stays down
    /// at the end, and if what is replaced couldn't be put back. **Writes the
    /// keyboard's memory.**
    pub fn set_macro(&mut self, backup: &SparkSnapshot, slot: u8, over: Over<'_>, new: &NewMacro) -> Result<()> {
        let tie = self.tied(backup)?;
        let head = self.can_be(slot, new)?;
        let now = self.macros_now(tie)?;
        match over {
            Over::Macro(held) => {
                only_holds(&now, slot, Some(held))?;
                self.goes_back(held)?;
            }
            Over::Played => only_holds(&now, slot, None)?,
            Over::Nothing => {
                only_holds(&now, slot, None)?;
                if let Some(cell) = self.played_by(tie, slot)? {
                    return Err(SparkError::MacroPlayed { slot, cell });
                }
            }
        }
        self.change_macro(tie, slot, head, &new.steps, &[], &now)
    }

    /// The head of `new`, if the keyboard takes such a macro in `slot`.
    fn can_be(&self, slot: u8, new: &NewMacro) -> Result<MacroHead> {
        let head = new.head()?;
        if new.holds_a_key() {
            return Err(CodecError::Invalid("a macro that ends with a key held down").into());
        }
        for w in packets(slot, head, &new.steps) {
            guard_write(self.known, &w.wire()?, &[])?;
        }
        Ok(head)
    }

    /// Whether `clear` and then `write`, one after the other, can all be
    /// done, as the backup has the macros: each is one the keyboard takes,
    /// has room at that moment, and what it takes the place of could go back.
    /// Asks nothing.
    pub fn check_macros(
        &self,
        backup: &SparkSnapshot,
        clear: &[MacroRecord],
        write: &[(u8, Option<MacroRecord>, NewMacro)],
    ) -> Result<()> {
        let lasting = backup.macros.iter().filter(|m| !clear.iter().any(|c| c.slot == m.slot));
        let mut lengths: BTreeMap<u8, usize> = lasting.map(|m| (m.slot, m.steps.0.len() / 4)).collect();
        for (slot, held, new) in write {
            self.can_be(*slot, new)?;
            held.iter().try_for_each(|held| self.goes_back(held))?;
            lengths.remove(slot);
            let room = usize::from(self.known.macro_steps()).saturating_sub(lengths.values().sum());
            if new.steps.len() > room {
                return Err(SparkError::MacroRoom { free: room as u32 });
            }
            lengths.insert(*slot, new.steps.len());
        }
        Ok(())
    }

    /// Whether the macro `held` can be played this way. Asks nothing.
    pub fn check_macro_play(&self, held: &MacroRecord, play: Play, times: u16) -> Result<()> {
        MacroHead::chosen(u16::try_from(steps_of(held).len()).unwrap_or(u16::MAX), play, times)?;
        self.goes_back(held)
    }

    /// Play the macro `held`, as it was read, another way, its steps as they
    /// are. They are written again with it, as AJAZZ's program does. **Writes
    /// the keyboard's memory.**
    pub fn set_macro_play(&mut self, backup: &SparkSnapshot, held: &MacroRecord, play: Play, times: u16) -> Result<()> {
        let tie = self.tied(backup)?;
        let steps = steps_of(held);
        let head = MacroHead::chosen(u16::try_from(steps.len()).unwrap_or(u16::MAX), play, times)?;
        let now = self.macros_now(tie)?;
        only_holds(&now, held.slot, Some(held))?;
        self.goes_back(held)?;
        self.change_macro(tie, held.slot, head, &steps, &told(head, &steps), &now)
    }

    /// Take the macro `held`, as it was read, out of its slot, with zeros
    /// over its steps: what somebody typed isn't left to be read. **Writes
    /// the keyboard's memory.**
    pub fn clear_macro(&mut self, backup: &SparkSnapshot, held: &MacroRecord) -> Result<()> {
        let tie = self.tied(backup)?;
        let now = self.macros_now(tie)?;
        only_holds(&now, held.slot, Some(held))?;
        self.change_macro(tie, held.slot, MacroHead::EMPTY, &[], &[], &now)
    }

    /// Take `mine` out of `slot` again, whole, half written or half erased.
    /// Anything else in there is somebody else's and stays: `false`. **Writes
    /// the keyboard's memory.**
    pub fn take_back_macro(&mut self, backup: &SparkSnapshot, slot: u8, mine: &NewMacro) -> Result<bool> {
        let tie = self.tied(backup)?;
        let now = self.macros_now(tie)?;
        let head = mine.head()?;
        // A step that isn't there yet, or any more, reads as memory nothing
        // was written to, or as zeros.
        let blank = [MacroStep::default(), MacroStep::from_bytes([0xFF; 4])];
        let is_mine = held_in(&now, slot).is_some_and(|m| {
            let as_far = steps_of(m).iter().zip(&mine.steps).all(|(s, w)| s == w || blank.contains(s));
            m.head() == Some(head) && (as_far || begun(m, Some(head), &mine.steps))
        });
        if is_mine {
            self.change_macro(tie, slot, MacroHead::EMPTY, &[], &[], &now)?;
        }
        Ok(is_mine)
    }

    /// Put `slot` back to what the backup says, its macro or none, whatever
    /// is in it now. Returns whether anything had to be written. **Writes the
    /// keyboard's memory.**
    pub fn restore_macro(&mut self, backup: &SparkSnapshot, slot: u8) -> Result<bool> {
        let tie = self.tied(backup)?;
        let now = self.macros_now(tie)?;
        let (wanted, held) = (held_in(&backup.macros, slot), held_in(&now, slot));
        if wanted == held {
            return Ok(false);
        }
        match wanted {
            None => self.change_macro(tie, slot, MacroHead::EMPTY, &[], &[], &now)?,
            Some(record) => {
                let head = record.head().ok_or(SparkError::Readback("backup"))?;
                let steps = steps_of(record);
                self.change_macro(tie, slot, head, &steps, &told(head, &steps), &now)?;
            }
        }
        Ok(true)
    }

    /// The slots that hold something else than the backup says, first those
    /// that only have to be emptied: that makes room for the others.
    pub(super) fn macros_that_differ(&mut self, tie: Tie, backup: &SparkSnapshot) -> Result<Vec<u8>> {
        let now = self.macros_now(tie)?;
        let differs = |&slot: &u8| held_in(&now, slot) != held_in(&backup.macros, slot);
        let mut slots: Vec<u8> = (0..backup.macro_slots).filter(differs).collect();
        slots.sort_by_key(|&slot| held_in(&backup.macros, slot).is_some());
        Ok(slots)
    }

    /// What every slot holds, all of `tie`'s profile.
    fn macros_now(&mut self, tie: Tie) -> Result<Vec<MacroRecord>> {
        let space = MacroSpace { slots: self.known.macro_slots(), steps: self.known.macro_steps() };
        self.steady(tie, |kb| kb.read_macros(space))
    }

    /// An error unless `held` could be put back after it was written over.
    fn goes_back(&self, held: &MacroRecord) -> Result<()> {
        let head = held.head().ok_or(SparkError::MacroTaken(held.slot))?;
        let steps = steps_of(held);
        for w in packets(held.slot, head, &steps) {
            guard_write(self.known, &w.wire()?, &told(head, &steps))?;
        }
        Ok(())
    }

    /// The cell of a key that plays `slot`, on any layer.
    fn played_by(&mut self, tie: Tie, slot: u8) -> Result<Option<u8>> {
        self.steady(tie, |kb| {
            for (layer, row) in (0..LAYERS).flat_map(|layer| (0..ROWS).map(move |row| (layer, row))) {
                let codes = keymap::parse_row(&kb.ask(Read::Keys { layer, row })?)?;
                if let Some(col) = codes.iter().position(|code| code.binding() == Binding::Macro(slot)) {
                    return Ok(cell(row, col as u8));
                }
            }
            Ok(None)
        })
    }

    /// The one way a slot is written: `now` is what all of them hold, and
    /// `known` what the keyboard itself reported of the new one.
    fn change_macro(
        &mut self,
        tie: Tie,
        slot: u8,
        head: MacroHead,
        steps: &[MacroStep],
        known: &[Told],
        now: &[MacroRecord],
    ) -> Result<()> {
        let taken_by = |m: &&MacroRecord| m.slot != slot && !m.steps.0.is_empty();
        let others: usize = now.iter().filter(taken_by).map(|m| m.steps.0.len() / 4).sum();
        let room = usize::from(self.known.macro_steps()).saturating_sub(others);
        if usize::from(head.steps) > room {
            return Err(SparkError::MacroRoom { free: room as u32 });
        }
        // Before the first packet: all of them may go.
        let writes = packets(slot, head, steps);
        for w in &writes {
            guard_write(self.known, &w.wire()?, known)?;
        }
        // Where the old macro is longer, the rest of its steps first: its
        // head still covers them. None for a length no macro can have.
        let old = held_in(now, slot).map_or(0, |m| m.steps.0.len() / 4);
        for part in steps.len().div_ceil(STEPS_PER_PART)..old.div_ceil(STEPS_PER_PART) {
            self.erase_part(tie, slot, part as u8, (old - part * STEPS_PER_PART).min(STEPS_PER_PART))?;
        }
        // No step goes out before the slot has its new length.
        let (first, parts) = writes.split_first().ok_or(CodecError::Invalid("macro"))?;
        let replied = self.put(first, known, tie, "macro", |kb| Ok(kb.macro_head(slot)? == head))?;
        taken(first, replied)?;
        for (w, steps) in parts.iter().zip(steps.chunks(STEPS_PER_PART)) {
            let Write::MacroSteps { part, .. } = *w else { continue };
            let replied =
                self.put(w, known, tie, "macro", |kb| Ok(kb.macro_part(slot, part)?[..steps.len()] == *steps))?;
            taken(w, replied)?;
        }
        // And nothing but this slot changed, the shared room being what it is.
        let after = self.macros_now(tie)?;
        let rest = |all: &[MacroRecord]| all.iter().filter(|m| m.slot != slot).cloned().collect::<Vec<_>>();
        if rest(&after) != rest(now) {
            return Err(SparkError::Readback("other macros"));
        }
        let held = held_in(&after, slot);
        let whole = match held {
            None => head.is_empty(),
            Some(m) => m.head() == Some(head) && steps_of(m) == steps,
        };
        if !whole {
            return Err(SparkError::Readback("macro"));
        }
        tracing::info!(slot, steps = steps.len(), "macro written and read back");
        Ok(())
    }

    /// Zeros over a part of the macro in `slot`, `steps` of which are its
    /// own.
    fn erase_part(&mut self, tie: Tie, slot: u8, part: u8, steps: usize) -> Result<()> {
        let none = MacroStep::default();
        let write = Write::MacroSteps { slot, part, steps: vec![none] };
        let replied = self
            .put(&write, &[], tie, "macro", |kb| Ok(kb.macro_part(slot, part)?[..steps].iter().all(|s| *s == none)))?;
        taken(&write, replied)
    }

    fn macro_head(&mut self, slot: u8) -> Result<MacroHead> {
        Ok(MacroHead::parse(&self.ask(Read::MacroHead { slot })?)?)
    }

    fn macro_part(&mut self, slot: u8, part: u8) -> Result<[MacroStep; STEPS_PER_PART]> {
        Ok(wire::steps(&self.ask(Read::MacroSteps { slot, part })?)?)
    }
}
