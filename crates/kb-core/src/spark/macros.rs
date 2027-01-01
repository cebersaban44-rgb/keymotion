//! Writing macros: a slot's head, then its steps, 15 to a packet, in the
//! order AJAZZ's program sends them; each packet once, and everything read
//! back. Like the lights, a save belongs to a backup and its profile
//! ([`super::lights`]). Whether a key plays it is the
//! key's business ([`super::keys`]), so a macro is written before a key gets
//! it and while none has it, where that can be chosen ([`free_slot`]).

use super::lights::Tie;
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

/// The packets that put a macro into `slot`.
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
    pub fn set_macro(&mut self, backup: &SparkSnapshot, slot: u8, new: &NewMacro) -> Result<()> {
        let tie = self.tied(backup)?;
        let count = u16::try_from(new.steps.len()).unwrap_or(u16::MAX);
        let head = MacroHead::chosen(count, new.play, new.times)?;
        self.change_macro(tie, slot, head, &new.steps, &[])
    }

    /// Play the macro in `slot` another way, its steps as they are. They are
    /// written again with it, as AJAZZ's program does. **Writes the
    /// keyboard's memory.**
    pub fn set_macro_play(&mut self, backup: &SparkSnapshot, slot: u8, play: Play, times: u16) -> Result<()> {
        let tie = self.tied(backup)?;
        let (held, steps) = self.steady(tie, |kb| kb.macro_in(slot))?;
        let head = MacroHead::chosen(held.steps, play, times)?;
        self.change_macro(tie, slot, head, &steps, &told(held, &steps))
    }

    /// Take the macro out of `slot`: a head of zeros, as an empty slot reads.
    /// **Writes the keyboard's memory.**
    pub fn clear_macro(&mut self, backup: &SparkSnapshot, slot: u8) -> Result<()> {
        let tie = self.tied(backup)?;
        let none = MacroHead::default();
        self.change_macro(tie, slot, none, &[], &told(none, &[]))
    }

    /// Put `slot` back to what the backup says: its macro, or none. **Writes
    /// the keyboard's memory.**
    pub fn restore_macro(&mut self, backup: &SparkSnapshot, slot: u8) -> Result<()> {
        let tie = self.tied(backup)?;
        let (head, steps) = held(backup, slot)?;
        self.change_macro(tie, slot, head, &steps, &told(head, &steps))
    }

    /// Whether `slot` holds something else than the backup says.
    pub(super) fn macro_differs(&mut self, tie: Tie, backup: &SparkSnapshot, slot: u8) -> Result<bool> {
        let was = held(backup, slot)?;
        self.steady(tie, |kb| {
            let head = MacroHead::parse(&kb.ask(Read::MacroHead { slot })?)?;
            // An erased slot has no steps to compare.
            Ok(head != was.0 || (head.parts().is_ok() && kb.macro_in(slot)? != was))
        })
    }

    fn change_macro(&mut self, tie: Tie, slot: u8, head: MacroHead, steps: &[MacroStep], known: &[Told]) -> Result<()> {
        // What is there, and how much room the others leave. An erased slot
        // has no steps.
        let (held, others) = self.steady(tie, |kb| {
            let mut others = 0u32;
            for other in (0..kb.known.macro_slots()).filter(|&other| other != slot) {
                let head = MacroHead::parse(&kb.ask(Read::MacroHead { slot: other })?)?;
                others += if head.parts().is_ok() { u32::from(head.steps) } else { 0 };
            }
            Ok((kb.macro_in(slot)?, others))
        })?;
        let room = u32::from(self.known.macro_steps()).saturating_sub(others);
        if u32::from(head.steps) > room {
            return Err(SparkError::MacroRoom { free: room });
        }

        // Before the first packet: all of them may go, and so may the ones
        // that put back what is there now.
        for w in packets(slot, held.0, &held.1) {
            guard_write(self.known, &w.wire()?, &told(held.0, &held.1))?;
        }
        let writes = packets(slot, head, steps);
        for w in &writes {
            guard_write(self.known, &w.wire()?, known)?;
        }
        let Some((last, before)) = writes.split_last() else { return Ok(()) };
        for w in before {
            self.write_once(w, known, tie)?;
        }
        self.put(last, known, tie, "macro", |kb| Ok(kb.macro_in(slot)? == (head, steps.to_vec())))?;
        tracing::info!(slot, steps = steps.len(), "macro written and read back");
        Ok(())
    }

    /// What `slot` holds now; an error for an erased one.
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
