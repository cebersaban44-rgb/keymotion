//! Changing what keys do: on the base layer, one key to a packet, in the
//! active profile and the active system's set.
//!
//! The Fn layers are never written, and a key keeps what it does when that is
//! one of the keyboard's own functions (Fn itself, the factory reset, the
//! calibration, a connection…: [`Code::is_own`]), when it has an advanced
//! function (two actions by depth, opposite keys: they belong to the magnetic
//! settings), or when it is no key but the knob, which AJAZZ's program
//! doesn't assign either.
//!
//! Everything is looked at before the first packet goes out. Each key is
//! written once, and its whole row read back before the next one, so that a
//! neighbour that changed too is noticed. Like the lights, a save belongs to a
//! backup ([`super::lights`]); here also to its system.

use super::lights::{keep, Tie};
use super::{keymap, layout, CodeRow, Read, Result, Spark, SparkError, SparkSnapshot, System};
use kb_protocol::spark::guard::{guard_write, Told};
use kb_protocol::spark::keymap::Code;
use kb_protocol::spark::layout::Shape;
use kb_protocol::spark::{row_col, Write};
use std::collections::BTreeMap;

/// Why a key keeps what it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Kept {
    #[error("there is no key")]
    NoKey,
    #[error("it has one of the keyboard's own functions")]
    Own,
    #[error("it has an advanced function")]
    Advanced,
}

/// A key to change.
#[derive(Debug, Clone, Copy)]
struct Change {
    row: u8,
    col: u8,
    now: Code,
    code: Code,
    /// The keyboard itself reported the new code for this key once, in the
    /// backup or as the factory's ([`Told`]).
    known: bool,
    /// The same of the code it has now.
    known_now: bool,
    /// The new code is the backup's: the key goes back.
    back: bool,
}

/// What a save changes, and the keys it has to leave alone.
type Plan = (Vec<Change>, Vec<(u8, Kept)>);

impl Change {
    fn write(self, code: Code) -> Write {
        Write::Key { layer: 0, row: self.row, col: self.col, code }
    }

    fn told(self) -> Option<Told> {
        self.known.then_some(Told::Code(self.code))
    }

    /// Whether what the key does now would be lost: it got it after the
    /// backup, and from nobody who could give it back.
    fn loses(self) -> bool {
        !self.back && !self.known_now
    }
}

impl Spark {
    /// Give keys of the base layer another code, by cell, in the profile and
    /// for the system of `backup`. A code the app doesn't build goes only to
    /// a key that had it in the backup or from the factory. All of them or,
    /// if one has to be left alone, none ([`SparkError::KeptKey`]); none
    /// either if a key does something the backup doesn't know, unless it goes
    /// back to the backup's ([`SparkError::Changed`]). Returns how many had to
    /// be written. **Writes the keyboard's memory.**
    pub fn set_keys(&mut self, backup: &SparkSnapshot, keys: &BTreeMap<u8, Code>) -> Result<usize> {
        let tie = self.tied_keys(backup)?;
        let (plan, kept) = self.plan(tie, backup, keys)?;
        if let Some(&(cell, why)) = kept.first() {
            return Err(SparkError::KeptKey { cell, why });
        }
        if plan.iter().any(|c| c.loses()) {
            return Err(SparkError::Changed);
        }
        self.write_keys(tie, &plan, false)
    }

    /// Whether the keys can get these codes, and theirs could come back, as
    /// the backup has them. Asks nothing: for a save that writes something
    /// else first.
    pub fn check_keys(&self, backup: &SparkSnapshot, keys: &BTreeMap<u8, Code>) -> Result<()> {
        let system = System::from_byte(backup.system).ok_or(SparkError::OtherKeyboard)?;
        for (&cell, &code) in keys {
            let place = row_col(cell).zip(backup.code(0, cell));
            let ((row, col), now) = place.ok_or(SparkError::KeptKey { cell, why: Kept::NoKey })?;
            let known = [backup.code(0, cell), backup.factory_code(system, 0, cell)].contains(&Some(code));
            let c = Change { row, col, now, code, known, known_now: true, back: false };
            guard_write(self.known, &c.write(code).wire()?, c.told().as_slice())?;
            guard_write(self.known, &c.write(now).wire()?, &[Told::Code(now)])?;
        }
        Ok(())
    }

    /// Put the base layer of a backup back. Returns how many keys were
    /// written, and the ones that differ from the backup and have to be left
    /// alone. Each of the others is tried; the first error is the result.
    /// **Writes the keyboard's memory.**
    pub fn restore_keys(&mut self, backup: &SparkSnapshot) -> Result<(usize, Vec<u8>)> {
        let tie = self.tied_keys(backup)?;
        let keys = backup.keys_there().into_iter().filter_map(|c| Some((c, backup.code(0, c)?))).collect();
        let (plan, kept) = self.plan(tie, backup, &keys)?;
        let written = self.write_keys(tie, &plan, true)?;
        Ok((written, kept.into_iter().map(|(cell, _)| cell).collect()))
    }

    /// [`Self::tied`], and the backup's system must be the active one.
    pub(super) fn tied_keys(&mut self, backup: &SparkSnapshot) -> Result<Tie> {
        let tie = self.tied(backup)?;
        let system = System::from_byte(backup.system).ok_or(SparkError::OtherKeyboard)?;
        if self.system_now()? != system {
            return Err(SparkError::OtherSystem);
        }
        Ok(Tie { system: Some(system), ..tie })
    }

    /// [`Self::belongs`], and the backup's system must be the active one: a
    /// few questions, for a save that may have to wait for days.
    pub fn belongs_now(&mut self, backup: &SparkSnapshot) -> Result<()> {
        self.belongs(backup)?;
        match self.system_now()?.byte() == backup.system {
            true => Ok(()),
            false => Err(SparkError::OtherSystem),
        }
    }

    /// What the key in `cell` does now on the base layer, on the profile and
    /// for the system of `backup`.
    pub fn code_now(&mut self, backup: &SparkSnapshot, cell: u8) -> Result<Code> {
        let tie = self.tied_keys(backup)?;
        let (row, col) = row_col(cell).ok_or(SparkError::KeptKey { cell, why: Kept::NoKey })?;
        Ok(self.base_row(tie, row)?[usize::from(col)])
    }

    fn base_row(&mut self, tie: Tie, row: u8) -> Result<CodeRow> {
        self.steady(tie, |kb| Ok(keymap::parse_row(&kb.ask(Read::Keys { layer: 0, row })?)?))
    }

    /// Which keys differ, and which of those have to be left alone.
    fn plan(&mut self, tie: Tie, backup: &SparkSnapshot, keys: &BTreeMap<u8, Code>) -> Result<Plan> {
        let mut rows: BTreeMap<u8, Vec<(u8, u8, Code)>> = BTreeMap::new();
        let mut kept = Vec::new();
        for (&cell, &code) in keys {
            match row_col(cell) {
                Some((row, col)) => rows.entry(row).or_default().push((cell, col, code)),
                None => kept.push((cell, Kept::NoKey)),
            }
        }
        let system = tie.system.unwrap_or(System::Windows);
        let mut plan = Vec::new();
        for (row, keys) in rows {
            let held = self.base_row(tie, row)?;
            let places = layout::parse_row(&self.ask(Read::Places { row })?)?;
            for (cell, col, code) in keys {
                let (now, place) = (held[usize::from(col)], places[usize::from(col)]);
                if now == code {
                    continue;
                }
                let why = if !place.is_some_and(|p| p.shape.is_key() && p.shape != Shape::Knob) {
                    Some(Kept::NoKey)
                } else if now.is_own() || code.is_own() {
                    Some(Kept::Own)
                } else if self.ask_known(Read::Advanced { row, col })?.is_some_and(|r| r[4] != 0) {
                    Some(Kept::Advanced)
                } else {
                    None
                };
                let known = |code| [backup.code(0, cell), backup.factory_code(system, 0, cell)].contains(&Some(code));
                let back = backup.code(0, cell) == Some(code);
                match why {
                    Some(why) => kept.push((cell, why)),
                    None => plan.push(Change { row, col, now, code, known: known(code), known_now: known(now), back }),
                }
            }
        }
        Ok((plan, kept))
    }

    /// `all`: also after one that didn't take.
    fn write_keys(&mut self, tie: Tie, plan: &[Change], all: bool) -> Result<usize> {
        // Before the first packet: all of them may go, and so may what they
        // take the place of, where that has to come back.
        for c in plan {
            guard_write(self.known, &c.write(c.code).wire()?, c.told().as_slice())?;
            if !c.back {
                guard_write(self.known, &c.write(c.now).wire()?, &[Told::Code(c.now)])?;
            }
        }
        let (mut written, mut first) = (0, Ok(()));
        for c in plan {
            let mut wanted = self.base_row(tie, c.row)?;
            if wanted[usize::from(c.col)] != c.now {
                // Somebody else is giving keys out right now.
                return Err(SparkError::Changed);
            }
            wanted[usize::from(c.col)] = c.code;
            let put = self.put(&c.write(c.code), c.told().as_slice(), tie, "keys", |kb| {
                Ok(keymap::parse_row(&kb.ask(Read::Keys { layer: 0, row: c.row })?)? == wanted)
            });
            written += usize::from(put.is_ok());
            keep(&mut first, put.map(drop), all)?;
        }
        if written > 0 {
            tracing::info!(keys = written, all, "keys written and read back");
        }
        first.map(|()| written)
    }
}
