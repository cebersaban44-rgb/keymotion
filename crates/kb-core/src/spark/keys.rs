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
//! written once; then its whole row is read back, so that a neighbour that
//! changed too is noticed.

use super::lights::rest;
use super::{global, keymap, layout, CodeRow, Read, Result, Spark, SparkError, SparkSnapshot, System};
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

/// Rows with a key to change: the row as it will be, and each key's column,
/// new code and whether the keyboard itself once reported that code there
/// ([`Told`]).
type Plan = BTreeMap<u8, (CodeRow, Vec<(u8, Code, bool)>)>;

impl Spark {
    /// Give keys of the base layer another code: cell and code, for
    /// `system`'s set, which must be the active one. A code the app doesn't
    /// build goes only to the key that left the factory with it. All of them
    /// or, if one has to be left alone, none ([`SparkError::KeptKey`]).
    /// Returns how many had to be written. **Writes the keyboard's memory.**
    pub fn set_keys(&mut self, system: System, keys: &BTreeMap<u8, Code>) -> Result<usize> {
        let profile_changes = self.watch().profile_changes;
        self.is_active(system)?;
        let (plan, kept) = self.plan(system, keys, false)?;
        if let Some(&(cell, why)) = kept.first() {
            return Err(SparkError::KeptKey { cell, why });
        }
        self.write_keys(system, &plan, profile_changes)
    }

    /// Put the base layer of a backup back: the same keyboard, the same
    /// profile and the same system. Returns how many keys were written, and
    /// the ones that differ from the backup and have to be left alone.
    /// **Writes the keyboard's memory.**
    pub fn restore_keys(&mut self, backup: &SparkSnapshot) -> Result<(usize, Vec<u8>)> {
        let profile_changes = self.watch().profile_changes;
        self.belongs(backup)?;
        let system = System::from_byte(backup.system).ok_or(SparkError::OtherKeyboard)?;
        self.is_active(system)?;
        let keys = backup.keys_there().into_iter().filter_map(|c| Some((c, backup.code(0, c)?))).collect();
        let (plan, kept) = self.plan(system, &keys, true)?;
        let written = self.write_keys(system, &plan, profile_changes)?;
        Ok((written, kept.into_iter().map(|(cell, _)| cell).collect()))
    }

    /// An error unless `system`'s keys are the active ones.
    pub(super) fn is_active(&mut self, system: System) -> Result<()> {
        if global::system(&self.ask(Read::System)?)? == system {
            Ok(())
        } else {
            Err(SparkError::OtherSystem)
        }
    }

    /// Which keys differ, and which of those have to be left alone. `back`:
    /// the codes are a backup's.
    fn plan(&mut self, system: System, keys: &BTreeMap<u8, Code>, back: bool) -> Result<(Plan, Vec<(u8, Kept)>)> {
        let mut rows: BTreeMap<u8, Vec<(u8, u8, Code)>> = BTreeMap::new();
        let mut kept = Vec::new();
        for (&cell, &code) in keys {
            match row_col(cell) {
                Some((row, col)) => rows.entry(row).or_default().push((cell, col, code)),
                None => kept.push((cell, Kept::NoKey)),
            }
        }
        let mut plan = Plan::new();
        for (row, keys) in rows {
            let now = keymap::parse_row(&self.ask(Read::Keys { layer: 0, row })?)?;
            let places = layout::parse_row(&self.ask(Read::Places { row })?)?;
            let mut factory = None;
            if !back && keys.iter().any(|(_, _, code)| !code.placeable()) {
                let read = self.ask_known(Read::FactoryKeys { system, layer: 0, row })?;
                factory = read.map(|r| keymap::parse_row(&r)).transpose()?;
            }
            let (mut wanted, mut changes) = (now, Vec::new());
            for (cell, col, code) in keys {
                let at = usize::from(col);
                if now[at] == code {
                    continue;
                }
                let why = if !places[at].is_some_and(|p| p.shape.is_key() && p.shape != Shape::Knob) {
                    Some(Kept::NoKey)
                } else if now[at].is_own() || code.is_own() {
                    Some(Kept::Own)
                } else if self.ask_known(Read::Advanced { row, col })?.is_some_and(|r| r[4] != 0) {
                    Some(Kept::Advanced)
                } else {
                    None
                };
                match why {
                    Some(why) => kept.push((cell, why)),
                    None => {
                        wanted[at] = code;
                        changes.push((col, code, back || factory.is_some_and(|f| f[at] == code)));
                    }
                }
            }
            if !changes.is_empty() {
                plan.insert(row, (wanted, changes));
            }
        }
        Ok((plan, kept))
    }

    fn write_keys(&mut self, system: System, plan: &Plan, profile_changes: u32) -> Result<usize> {
        let told = |code: Code, told: bool| told.then_some(Told::Code(code));
        let write = |row: u8, col: u8, code: Code| Write::Key { layer: 0, row, col, code };
        // All of them are checked before the first goes out.
        for (&row, (_, changes)) in plan {
            for &(col, code, known) in changes {
                guard_write(self.known, &write(row, col, code).wire()?, told(code, known))?;
            }
        }
        let mut written = 0;
        for (&row, (wanted, changes)) in plan {
            for &(col, code, known) in changes {
                if written > 0 {
                    rest(self.port.settle());
                }
                self.write_once(&write(row, col, code), told(code, known), profile_changes)?;
                written += 1;
            }
            self.look_for("keys", wanted, |kb| Ok(keymap::parse_row(&kb.ask(Read::Keys { layer: 0, row })?)?))?;
        }
        if written > 0 {
            let now = global::system(&self.ask(Read::System)?)?;
            if now != system || self.watch().profile_changes != profile_changes {
                return Err(SparkError::Changed);
            }
            tracing::info!(keys = written, "keys written and read back");
        }
        Ok(written)
    }
}
