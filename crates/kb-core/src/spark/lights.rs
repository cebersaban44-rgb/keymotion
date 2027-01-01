//! Changing the lights: the effect and its colours.
//!
//! One save is: read what is there; write only what differs, each packet
//! once, colours before the effect as AJAZZ's page does; leave the keyboard
//! alone for a moment; read it back. What doesn't read back is an error, and
//! the caller has the old [`Light`] to put back.
//!
//! [`Spark::proving`] goes around a save and compares every key's magnetic
//! settings before and after: they sit in other commands, but whether the
//! keyboard keeps them apart in its memory is not known from any file.

use super::snapshot::{magnetic_changes, KeyRecord};
use super::{check, drain, frame, receive, Read, Result, Spark, SparkError, SparkSnapshot};
use kb_protocol::sonix::Rgb;
use kb_protocol::spark::guard::{guard_write, Told};
use kb_protocol::spark::light::{self, Effect, Palette};
use kb_protocol::spark::Write;
use std::time::{Duration, Instant};

/// Looks at what the keyboard holds after a write, before it counts as not
/// taken.
const LOOKS: usize = 4;

/// The effect of an area and the colours it chooses from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Light {
    pub effect: Effect,
    pub palette: Palette,
}

/// Leave the keyboard alone.
pub(super) fn rest(time: Duration) {
    if !time.is_zero() {
        std::thread::sleep(time);
    }
}

impl Spark {
    /// The one way a write goes out: guarded, once. The reply is waited for
    /// so that it isn't taken for anything else later. Whether one came is
    /// the answer, and no proof that nothing was written: the caller reads
    /// back either way.
    ///
    /// `profile_changes` is the count the caller started from: a profile
    /// switched since then means that the write would go to another one than
    /// was read ([`SparkError::Changed`]). `told`: see [`guard_write`].
    pub(super) fn write_once(&mut self, write: &Write, told: Option<Told>, profile_changes: u32) -> Result<bool> {
        let wire = write.wire()?;
        guard_write(self.known, &wire, told)?;
        drain(&mut *self.port, &mut self.line)?;
        if self.line.watch.profile_changes != profile_changes {
            return Err(SparkError::Changed);
        }
        let written = self.port.write(&wire)?;
        if written != wire.len() {
            return Err(SparkError::ShortWrite { written, expected: wire.len() });
        }
        let head = &wire[1..1 + write.head_len()];
        let until = Instant::now() + self.port.wait();
        while let Some(r) = receive(&mut *self.port, until.saturating_duration_since(Instant::now()))? {
            if frame::echoes(head, &r) {
                return Ok(true);
            }
            if frame::refuses(head, &r) {
                return Err(SparkError::Unknown(head.to_vec()));
            }
            self.line.note(&r);
            if Instant::now() >= until {
                break;
            }
        }
        tracing::debug!(head = ?head, "no reply to a write");
        Ok(false)
    }

    /// The effect and colours of `area`, as they are now.
    pub fn light(&mut self, area: u8) -> Result<Light> {
        Ok(Light {
            effect: Effect::as_read(&self.ask(Read::Effect { area })?)?,
            palette: Palette::parse(&self.ask(Read::Palette { area })?)?,
        })
    }

    /// What the keys in `cells` show now, whatever makes it: nine questions.
    pub fn shown(&mut self, cells: &[u8]) -> Result<Vec<(u8, Rgb)>> {
        let Some(keys) = self.known.area(0) else { return Ok(Vec::new()) };
        let mut lamps = Vec::new();
        for part in 0..keys.parts() {
            lamps.extend(light::lamps(&self.ask(Read::Lamps { area: 0, part })?)?);
        }
        Ok(cells.iter().filter_map(|&c| Some((c, lamps.get(usize::from(c))?.rgb))).collect())
    }

    /// Look until the keyboard holds what was written, or give up.
    pub(super) fn look_for<T: PartialEq>(
        &mut self,
        what: &'static str,
        wanted: &T,
        read: impl Fn(&mut Self) -> Result<T>,
    ) -> Result<()> {
        for look in 0..LOOKS {
            rest(self.port.settle());
            if read(self)? == *wanted {
                return Ok(());
            }
            tracing::debug!(what, look, "not read back yet");
        }
        Err(SparkError::Readback(what))
    }

    /// Write the effect of `area` exactly as the keyboard reports it: nothing
    /// to see and nothing to put back, so it is the first write a keyboard
    /// nobody has written to gets. Returns whether it replied. **Writes the
    /// keyboard's memory.**
    pub fn rewrite_effect(&mut self, area: u8) -> Result<bool> {
        let profile_changes = self.watch().profile_changes;
        let effect = self.light(area)?.effect;
        let replied = self.write_once(&Write::Effect { area, effect }, Some(Told::Effect(effect)), profile_changes)?;
        self.look_for("effect", &effect, |kb| Ok(kb.light(area)?.effect))?;
        Ok(replied)
    }

    /// Make `area` show `light`, which somebody chose. Returns whether
    /// anything had to be written. **Writes the keyboard's memory.**
    pub fn set_light(&mut self, area: u8, light: &Light) -> Result<bool> {
        self.change_light(area, light, None)
    }

    /// `told`: the effect the keyboard itself reported once, to go back
    /// whatever its values.
    fn change_light(&mut self, area: u8, light: &Light, told: Option<Told>) -> Result<bool> {
        let profile_changes = self.watch().profile_changes;
        let now = self.light(area)?;
        if now == *light {
            return Ok(false);
        }
        // Both are checked before either goes out.
        let palette = Write::Palette { area, palette: light.palette };
        let effect = Write::Effect { area, effect: light.effect };
        for w in [&palette, &effect] {
            guard_write(self.known, &w.wire()?, told)?;
        }
        if now.palette != light.palette {
            self.write_once(&palette, told, profile_changes)?;
            self.look_for("colours", &light.palette, |kb| Ok(Palette::parse(&kb.ask(Read::Palette { area })?)?))?;
        }
        if now.effect != light.effect {
            self.write_once(&effect, told, profile_changes)?;
            self.look_for("effect", &light.effect, |kb| Ok(Effect::as_read(&kb.ask(Read::Effect { area })?)?))?;
        }
        if self.watch().profile_changes != profile_changes {
            return Err(SparkError::Changed);
        }
        Ok(true)
    }

    /// Put the lights of a backup back, in every area. The keyboard must be
    /// the one the backup is of, and on the same profile: the lights belong
    /// to a profile, and this app switches none. Returns the areas written.
    /// Painted keys are left as they are. **Writes the keyboard's memory.**
    pub fn restore_lights(&mut self, backup: &SparkSnapshot) -> Result<Vec<u8>> {
        let reasons = check(backup);
        if !reasons.is_empty() {
            return Err(SparkError::NotSane(reasons));
        }
        self.belongs(backup)?;
        let mut written = Vec::new();
        for a in &backup.areas {
            let (Some(effect), Some(palette)) = (a.effect(), a.palette()) else { continue };
            if self.change_light(a.index, &Light { effect, palette }, Some(Told::Effect(effect)))? {
                written.push(a.index);
            }
        }
        Ok(written)
    }

    /// An error unless `backup` is this keyboard's and of its active
    /// profile.
    pub fn belongs(&mut self, backup: &SparkSnapshot) -> Result<()> {
        if (backup.device.board, backup.device.switches) != (self.info().board, self.features().switches) {
            return Err(SparkError::OtherKeyboard);
        }
        let now = kb_protocol::spark::global::profile(&self.ask(Read::Profile)?)?;
        if now != backup.profile {
            return Err(SparkError::OtherProfile { now, wanted: backup.profile });
        }
        Ok(())
    }

    /// Do `write`, and compare the own behaviour of `cells` before and
    /// after, also when the write failed. Any difference is
    /// [`SparkError::MagneticChanged`], whatever else went wrong: the caller
    /// then closes this keyboard for good. The profile must be the same in
    /// between, as these settings are the profile's; if it was switched, the
    /// comparison says nothing and the write's own result stands.
    pub fn proving<T>(&mut self, cells: &[u8], write: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let before = self.read_own(cells)?;
        let switched = self.watch().profile_changes;
        let result = write(self);
        // A channel that broke can't be asked; the caller opens it again and
        // compares with what it has.
        if result.as_ref().is_err_and(SparkError::needs_reopen) {
            return result;
        }
        let after: Vec<KeyRecord> = self.read_own(cells)?;
        let changed = magnetic_changes(&before, &after);
        if changed.is_empty() || self.watch().profile_changes != switched {
            return result;
        }
        Err(SparkError::MagneticChanged(changed))
    }
}
