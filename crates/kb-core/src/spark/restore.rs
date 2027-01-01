//! Putting a backup back: macros, then the keys that may play them, then the
//! lights. What a backup can't bring back is told, not tried: the magnetic
//! settings and advanced keys are AJAZZ's tool's, and the colour a painted
//! key was read with is the one it showed, not surely the one it has.

use super::{Result, Spark, SparkError, SparkSnapshot};
use kb_protocol::spark::System;

/// What a restore wrote.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Restored {
    /// Macro slots.
    pub macros: Vec<u8>,
    /// How many keys.
    pub keys: usize,
    /// Keys that differ from the backup and had to be left alone
    /// ([`super::Kept`]).
    pub kept: Vec<u8>,
    /// Light areas.
    pub lights: Vec<u8>,
}

impl Spark {
    /// Put back what differs from `backup`. The keyboard must be the one the
    /// backup is of, on the same profile and the same system; that is
    /// checked before the first packet. **Writes the keyboard's memory.**
    pub fn restore(&mut self, backup: &SparkSnapshot) -> Result<Restored> {
        let reasons = super::check(backup);
        if !reasons.is_empty() {
            return Err(SparkError::NotSane(reasons));
        }
        self.belongs(backup)?;
        self.is_active(System::from_byte(backup.system).ok_or(SparkError::OtherKeyboard)?)?;
        let mut out = Restored::default();
        for slot in 0..backup.macro_slots {
            if self.macro_differs(backup, slot)? {
                self.restore_macro(backup, slot)?;
                out.macros.push(slot);
            }
        }
        (out.keys, out.kept) = self.restore_keys(backup)?;
        out.lights = self.restore_lights(backup)?;
        Ok(out)
    }
}
