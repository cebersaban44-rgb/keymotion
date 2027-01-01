//! Putting a backup back: macros, then the keys that may play them, then the
//! lights. What a backup can't bring back is told, not tried: the magnetic
//! settings and advanced keys are AJAZZ's tool's, and the colour a painted
//! key was read with is the one it showed, not surely the one it has.

use super::lights::keep;
use super::{Result, Spark, SparkError, SparkSnapshot};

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
    /// checked before the first packet. After that each part is tried, also
    /// when another didn't take; the first error is the result. **Writes the
    /// keyboard's memory.**
    pub fn restore(&mut self, backup: &SparkSnapshot) -> Result<Restored> {
        let sent = self.sent();
        self.restore_parts(backup).map_err(|e| match e {
            // Another profile or system now, and something went out before.
            e if e.is_refusal() && self.sent() != sent => SparkError::Changed,
            e => e,
        })
    }

    fn restore_parts(&mut self, backup: &SparkSnapshot) -> Result<Restored> {
        let tie = self.tied_keys(backup)?;
        let (mut out, mut first) = (Restored::default(), Ok(()));
        let slots = match self.macros_that_differ(tie, backup) {
            Ok(slots) => slots,
            Err(e) => {
                keep(&mut first, Err(e), true)?;
                Vec::new()
            }
        };
        for slot in slots {
            let put = self.restore_macro(backup, slot);
            if put.is_ok() {
                out.macros.push(slot);
            }
            keep(&mut first, put.map(drop), true)?;
        }
        match self.restore_keys(backup) {
            Ok((keys, kept)) => (out.keys, out.kept) = (keys, kept),
            Err(e) => keep(&mut first, Err(e), true)?,
        }
        match self.restore_lights(backup) {
            Ok(lights) => out.lights = lights,
            Err(e) => keep(&mut first, Err(e), true)?,
        }
        first.map(|()| out)
    }
}
