//! Writing macros: a slot's head, then its steps, 15 to a packet, in the
//! order AJAZZ's program sends them; each packet once, and everything read
//! back. A macro belongs to the active profile. Whether a key plays it is the
//! key's business ([`super::keys`]), so a macro is written before a key gets
//! it and while none has it, where that can be chosen ([`free_slot`]).

use super::lights::rest;
use super::{Read, Result, Spark, SparkError, SparkSnapshot};
use kb_protocol::spark::guard::{guard_write, Told};
use kb_protocol::spark::keymap::Binding;
use kb_protocol::spark::macros::{self as wire, MacroHead, MacroStep, Play, STEPS_PER_PART};
use kb_protocol::spark::{Write, CELLS, LAYERS};

/// A macro somebody made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewMacro {
    pub steps: Vec<MacroStep>,
    pub play: Play,
    /// How often it plays for one press (1–9999); of no meaning while held.
    pub times: u16,
}

/// A slot for a macro that gets in nobody's way: empty, and no key of the
/// backup plays it. From the end, as people and AJAZZ's program start at the
/// front.
pub fn free_slot(s: &SparkSnapshot) -> Option<u8> {
    let cells = || (0..LAYERS).flat_map(|layer| (0..CELLS as u8).filter_map(move |c| s.code(layer, c)));
    let played = |slot: u8| cells().any(|code| code.binding() == Binding::Macro(slot));
    (0..s.macro_slots).rev().find(|&slot| !s.macros.iter().any(|m| m.slot == slot) && !played(slot))
}

/// What the backup has in `slot`.
fn held(backup: &SparkSnapshot, slot: u8) -> Result<(MacroHead, Vec<MacroStep>)> {
    match backup.macros.iter().find(|m| m.slot == slot) {
        Some(record) => {
            let head = record.head().ok_or(SparkError::Readback("backup"))?;
            Ok((head, super::snapshot::steps(record)))
        }
        None => Ok((MacroHead::default(), Vec::new())),
    }
}

impl Spark {
    /// Put `new` into `slot`, whatever the slot holds. An error if its steps
    /// don't fit beside the other macros', and for a slot whose macro
    /// couldn't be put back afterwards. **Writes the keyboard's memory.**
    pub fn set_macro(&mut self, slot: u8, new: &NewMacro) -> Result<()> {
        let count = u16::try_from(new.steps.len()).unwrap_or(u16::MAX);
        let head = MacroHead::chosen(count, new.play, new.times)?;
        self.change_macro(slot, head, &new.steps, None)
    }

    /// Take the macro out of `slot`: a head of zeros, as an empty slot reads.
    /// **Writes the keyboard's memory.**
    pub fn clear_macro(&mut self, slot: u8) -> Result<()> {
        let none = MacroHead::default();
        self.change_macro(slot, none, &[], Some(Told::Macro(none)))
    }

    /// Play the macro in `slot` another way, its steps as they are. They are
    /// written again with it, as AJAZZ's program does. **Writes the
    /// keyboard's memory.**
    pub fn set_macro_play(&mut self, slot: u8, play: Play, times: u16) -> Result<()> {
        let (held, steps) = self.macro_in(slot)?;
        let head = MacroHead::chosen(held.steps, play, times)?;
        self.change_macro(slot, head, &steps, Some(Told::Macro(held)))
    }

    /// Put `slot` back to what the backup says: its macro, or none. The
    /// keyboard and the profile must be the backup's. **Writes the
    /// keyboard's memory.**
    pub fn restore_macro(&mut self, backup: &SparkSnapshot, slot: u8) -> Result<()> {
        self.belongs(backup)?;
        let (head, steps) = held(backup, slot)?;
        self.change_macro(slot, head, &steps, Some(Told::Macro(head)))
    }

    /// Whether `slot` holds something else than the backup says.
    pub(super) fn macro_differs(&mut self, backup: &SparkSnapshot, slot: u8) -> Result<bool> {
        Ok(self.macro_in(slot)? != held(backup, slot)?)
    }

    fn change_macro(&mut self, slot: u8, head: MacroHead, steps: &[MacroStep], told: Option<Told>) -> Result<()> {
        let profile_changes = self.watch().profile_changes;
        // What is there, and how much room the others leave.
        let mut others = 0u32;
        for other in 0..self.known.macro_slots() {
            let held = MacroHead::parse(&self.ask(Read::MacroHead { slot: other })?)?;
            if other == slot {
                // Could it be put back?
                Write::MacroHead { slot, head: held }.wire()?;
            } else {
                held.parts()?;
                others += u32::from(held.steps);
            }
        }
        let room = u32::from(self.known.macro_steps()).saturating_sub(others);
        if u32::from(head.steps) > room {
            return Err(SparkError::MacroRoom { free: room });
        }

        let mut writes = vec![Write::MacroHead { slot, head }];
        for (part, steps) in (0u8..).zip(steps.chunks(STEPS_PER_PART)) {
            writes.push(Write::MacroSteps { slot, part, steps: steps.to_vec() });
        }
        // All of them are checked before the first goes out.
        for w in &writes {
            guard_write(self.known, &w.wire()?, told)?;
        }
        for (i, w) in writes.iter().enumerate() {
            if i > 0 {
                rest(self.port.settle());
            }
            self.write_once(w, told, profile_changes)?;
        }
        self.look_for("macro", &(head, steps.to_vec()), |kb| kb.macro_in(slot))?;
        if self.watch().profile_changes != profile_changes {
            return Err(SparkError::Changed);
        }
        tracing::info!(slot, steps = steps.len(), back = told.is_some(), "macro written and read back");
        Ok(())
    }

    /// What `slot` holds now.
    fn macro_in(&mut self, slot: u8) -> Result<(MacroHead, Vec<MacroStep>)> {
        let head = MacroHead::parse(&self.ask(Read::MacroHead { slot })?)?;
        let mut steps = Vec::new();
        for part in 0..head.parts()? {
            steps.extend(wire::steps(&self.ask(Read::MacroSteps { slot, part })?)?);
        }
        steps.truncate(usize::from(head.steps));
        Ok((head, steps))
    }
}
