//! Changing the lights: the effect and its colours.
//!
//! One save is: read what is there, and make sure that it could be put back;
//! write only what differs, each packet once, colours before the effect as
//! AJAZZ's page does; leave the keyboard alone for a moment; read it back.
//! What doesn't read back is an error, and the caller has the old [`Light`]
//! in its backup.
//!
//! **A save belongs to a backup** ([`Tie`]): the same keyboard, and the
//! profile the backup is of. The profile is asked for right before each
//! packet and again after it, as its owner can switch it on the keyboard at
//! any moment and another program can too.
//!
//! [`Spark::proving`] goes around a save and compares every key's magnetic
//! settings before and after: they sit in other commands, but whether the
//! keyboard keeps them apart in its memory is not known from any file.

use super::snapshot::{magnetic_changes, tells_magnetic, KeyRecord, SparkDevice};
use super::{
    check, drain, frame, global, receive, Owed, Read, Reason, Result, Spark, SparkError, SparkSnapshot, OWN_TIME,
};
use kb_protocol::sonix::Rgb;
use kb_protocol::spark::guard::{guard_write, Told};
use kb_protocol::spark::light::{self, Effect, Palette};
use kb_protocol::spark::{System, Write, CELLS};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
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

/// What a save belongs to, as its backup is of it: the profile and, for
/// keys, the system (each has codes of its own).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Tie {
    pub profile: u8,
    pub system: Option<System>,
}

/// What a write was answered with. None of it is proof of what the keyboard
/// holds now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Replied {
    Yes,
    No,
    /// It said it doesn't know the command.
    Refused,
}

/// Every key's magnetic settings from before a save.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proof {
    /// The keyboard they are of, as far as one can be told from another.
    pub device: SparkDevice,
    /// The cells that hold a key: these have to answer.
    pub keys: Vec<u8>,
    /// The profile they are of.
    pub profile: u8,
    pub own: Vec<KeyRecord>,
}

/// Leave the keyboard alone.
pub(super) fn rest(time: Duration) {
    if !time.is_zero() {
        std::thread::sleep(time);
    }
}

impl Spark {
    /// Tie what follows to `backup`: an error unless it makes sense,
    /// [`Self::belongs`] here, and this keyboard may be written to.
    pub(super) fn tied(&mut self, backup: &SparkSnapshot) -> Result<Tie> {
        self.open_for_writes()?;
        let reasons = check(backup);
        if !reasons.is_empty() {
            return Err(SparkError::NotSane(reasons));
        }
        self.belongs(backup)?;
        Ok(Tie { profile: backup.profile, system: None })
    }

    /// An error unless `backup` is this keyboard's, with this firmware, and
    /// of its active profile.
    pub fn belongs(&mut self, backup: &SparkSnapshot) -> Result<()> {
        if backup.device != SparkDevice::new(self.protocol(), self.info(), self.features()) {
            return Err(SparkError::OtherKeyboard);
        }
        // A channel opened anew has not heard yet what the keyboard has, and
        // the guard lets nothing go to what it didn't name.
        self.ask(Read::Areas)?;
        self.ask_known(Read::DoubleLamps)?;
        self.ask_known(Read::MacroSpace)?;
        let now = self.profile_now()?;
        if now != backup.profile {
            return Err(SparkError::OtherProfile { now, wanted: backup.profile });
        }
        Ok(())
    }

    fn profile_now(&mut self) -> Result<u8> {
        Ok(global::profile(&self.ask(Read::Profile)?)?)
    }

    pub(super) fn system_now(&mut self) -> Result<System> {
        Ok(global::system(&self.ask(Read::System)?)?)
    }

    /// An error if the keyboard is on another profile than the save's, or
    /// switched to the other system.
    fn stays(&mut self, tie: Tie) -> Result<()> {
        let system = match tie.system {
            Some(_) => Some(self.system_now()?),
            None => None,
        };
        // The profile last: nothing is asked between it and a packet.
        if system == tie.system && self.profile_now()? == tie.profile {
            Ok(())
        } else {
            Err(SparkError::Changed)
        }
    }

    /// An error if nothing may be written to this keyboard now.
    fn open_for_writes(&self) -> Result<()> {
        match &self.owed {
            _ if self.locked => Err(SparkError::Locked),
            Some(owed) => Err(SparkError::Unproven(Box::new(owed.proof.clone()))),
            None => Ok(()),
        }
    }

    /// Read something that is all of `tie`'s profile and system.
    pub(super) fn steady<T>(&mut self, tie: Tie, read: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.stays(tie)?;
        let switched = self.watch().profile_changes;
        let told = read(self)?;
        self.stays(tie)?;
        // There and back, in between.
        if self.watch().profile_changes == switched {
            Ok(told)
        } else {
            Err(SparkError::Changed)
        }
    }

    /// The one way a write goes out: guarded, once, and never to a keyboard
    /// that is locked or owes a proof. The reply is waited for so that it
    /// isn't taken for anything else later. `told`: see [`guard_write`].
    ///
    /// A profile switched in the very moment the packet is on its way is
    /// noticed after it ([`SparkError::Changed`]): that one packet may have
    /// landed in the other profile.
    pub(super) fn write_once(&mut self, write: &Write, told: &[Told], tie: Tie) -> Result<Replied> {
        self.open_for_writes()?;
        let wire = write.wire()?;
        guard_write(self.known, &wire, told)?;
        self.stays(tie)?;
        let switched = self.watch().profile_changes;
        drain(&mut *self.port, &mut self.line)?;
        if self.watch().profile_changes != switched {
            return Err(SparkError::Changed);
        }
        self.sent += 1;
        let written = self.port.write(&wire)?;
        if written != wire.len() {
            return Err(SparkError::ShortWrite { written, expected: wire.len() });
        }
        let head = &wire[1..1 + write.head_len()];
        let until = Instant::now() + self.port.wait();
        let mut replied = Replied::No;
        while let Some(r) = receive(&mut *self.port, until.saturating_duration_since(Instant::now()))? {
            if frame::echoes(head, &r) {
                replied = Replied::Yes;
                break;
            }
            if frame::refuses(head, &r) {
                replied = Replied::Refused;
                break;
            }
            self.line.note(&r);
            if Instant::now() >= until {
                break;
            }
        }
        tracing::debug!(head = ?head, ?replied, "written");
        rest(self.port.settle());
        self.stays(tie)?;
        Ok(replied)
    }

    /// Write once, then look until the keyboard holds what was written, or
    /// give up. It is read back whatever it replied: a refusal says nothing
    /// about what it did.
    pub(super) fn put(
        &mut self,
        write: &Write,
        told: &[Told],
        tie: Tie,
        what: &'static str,
        holds: impl Fn(&mut Self) -> Result<bool>,
    ) -> Result<Replied> {
        let replied = self.write_once(write, told, tie)?;
        for look in 0..LOOKS {
            if look > 0 {
                rest(self.port.settle());
            }
            if self.steady(tie, &holds)? {
                return Ok(replied);
            }
            tracing::debug!(what, look, "not read back yet");
        }
        if replied == Replied::Refused {
            return Err(SparkError::Unknown(write.bytes()?[..write.head_len()].to_vec()));
        }
        Err(SparkError::Readback(what))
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

    fn put_effect(&mut self, area: u8, effect: Effect, told: &[Told], tie: Tie) -> Result<Replied> {
        self.put(&Write::Effect { area, effect }, told, tie, "effect", |kb| Ok(kb.light(area)?.effect == effect))
    }

    /// Write the effect of `area` exactly as the keyboard reports it: nothing
    /// to see and nothing to put back, so it is the first write a keyboard
    /// nobody has written to gets. Returns whether it replied. **Writes the
    /// keyboard's memory.**
    pub fn rewrite_effect(&mut self, backup: &SparkSnapshot, area: u8) -> Result<bool> {
        let tie = self.tied(backup)?;
        let effect = self.steady(tie, |kb| kb.light(area))?.effect;
        let write = Write::Effect { area, effect };
        match self.put_effect(area, effect, &[Told::Effect(effect)], tie)? {
            // It holds the same either way, so that proves nothing here.
            Replied::Refused => Err(SparkError::Unknown(write.bytes()?[..write.head_len()].to_vec())),
            replied => Ok(replied == Replied::Yes),
        }
    }

    /// Make `area` show `light`, which somebody chose; `backup` is the one a
    /// way back leads to. Returns whether anything had to be written.
    /// **Writes the keyboard's memory.**
    pub fn set_light(&mut self, backup: &SparkSnapshot, area: u8, light: &Light) -> Result<bool> {
        let tie = self.tied(backup)?;
        self.change_light(tie, area, light, false)
    }

    /// `back`: `light` is what the keyboard itself reported once. It goes
    /// back whatever its values, and each part of it is tried, also after
    /// another failed; the first error is the result.
    fn change_light(&mut self, tie: Tie, area: u8, light: &Light, back: bool) -> Result<bool> {
        let now = self.steady(tie, |kb| kb.light(area))?;
        // The fourth byte of a colour is the keyboard's business, except in
        // what it reported itself.
        let colours = if back { now.palette != light.palette } else { !now.palette.same_colours(&light.palette) };
        if !colours && now.effect == light.effect {
            return Ok(false);
        }
        let palette = Write::Palette { area, palette: light.palette };
        let effect = Write::Effect { area, effect: light.effect };
        let reported = [Told::Effect(light.effect), Told::Palette(light.palette)];
        let told = if back { &reported[..] } else { &[] };
        // Before the first packet: both may go, and so may what is there now.
        // What couldn't be put back is not written over.
        // On the way back that doesn't matter: it is what has to go.
        let held = [Write::Effect { area, effect: now.effect }, Write::Palette { area, palette: now.palette }];
        let reads = [Told::Effect(now.effect), Told::Palette(now.palette)];
        if !back {
            for w in &held {
                guard_write(self.known, &w.wire()?, &reads)?;
            }
        }
        guard_write(self.known, &effect.wire()?, told)?;
        if colours {
            guard_write(self.known, &palette.wire()?, told)?;
        }
        let mut first = Ok(());
        if colours {
            let put = self.put(&palette, told, tie, "colours", |kb| {
                Ok(Palette::parse(&kb.ask(Read::Palette { area })?)?.same_colours(&light.palette))
            });
            keep(&mut first, put.map(drop), back)?;
        }
        // After its colours the effect goes too, as AJAZZ's page does it.
        let put = self.put_effect(area, light.effect, told, tie);
        keep(&mut first, put.map(drop), back)?;
        first.map(|()| true)
    }

    /// Put the light of one area back, whatever its values. Returns whether
    /// anything had to be written. **Writes the keyboard's memory.**
    pub fn restore_light(&mut self, backup: &SparkSnapshot, area: u8) -> Result<bool> {
        let tie = self.tied(backup)?;
        let was = backup.areas.iter().find(|a| a.index == area).and_then(|a| Some((a.effect()?, a.palette()?)));
        let Some((effect, palette)) = was else { return Ok(false) };
        self.change_light(tie, area, &Light { effect, palette }, true)
    }

    /// Put the lights of a backup back, in every area. Painted keys are left
    /// as they are. Returns the areas written; each one is tried, and the
    /// first error is the result. **Writes the keyboard's memory.**
    pub fn restore_lights(&mut self, backup: &SparkSnapshot) -> Result<Vec<u8>> {
        let tie = self.tied(backup)?;
        let (mut written, mut first) = (Vec::new(), Ok(()));
        for a in &backup.areas {
            let (Some(effect), Some(palette)) = (a.effect(), a.palette()) else { continue };
            match self.change_light(tie, a.index, &Light { effect, palette }, true) {
                Ok(true) => written.push(a.index),
                Ok(false) => {}
                Err(e) => keep(&mut first, Err(e), true)?,
            }
        }
        first.map(|()| written)
    }

    /// Do `write`, a save tied to `backup`, and compare every key's magnetic
    /// settings before and after, also when the write failed.
    ///
    /// * A key that differs, and still does when it is read once more, is
    ///   [`SparkError::MagneticChanged`], whatever else went wrong. Nothing
    ///   goes out of this [`Spark`] any more, and the caller keeps it closed
    ///   for good.
    /// * Unless another program wrote such a setting meanwhile: then nobody
    ///   can tell who it was ([`SparkError::MagneticByOthers`]).
    /// * If it couldn't be compared (the cable went, the profile was
    ///   switched), that is [`SparkError::Unproven`]: nothing more is written
    ///   until [`Self::prove`] has done it, on this connection or on the next
    ///   ([`Self::owe`]).
    ///
    /// Each of the two reads has [`OWN_TIME`].
    ///
    /// `keep` stores the proof before anything is written, for the case that
    /// nobody is left to do it afterwards; an error there and nothing is
    /// written. The caller forgets it on every result but
    /// [`SparkError::Unproven`].
    pub fn proving<T>(
        &mut self,
        backup: &SparkSnapshot,
        keep: impl FnOnce(&Proof) -> Result<()>,
        write: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let tie = self.tied(backup)?;
        let others = self.watch().magnetic;
        let keys = backup.real_keys();
        let own = self.own_now(tie, &keys)?;
        let proof = Proof { device: backup.device.clone(), keys, profile: tie.profile, own };
        if !tells_magnetic(backup, &proof.own) {
            return Err(SparkError::NotSane(vec![Reason::NoMagnetic]));
        }
        keep(&proof)?;
        let sent = self.sent;
        let result = write(self);
        if self.sent == sent {
            return result;
        }
        // A channel that broke can't be asked.
        let broken = result.as_ref().is_err_and(SparkError::needs_reopen);
        let compared = if broken { Err(SparkError::Changed) } else { self.compare(&proof, others) };
        match compared {
            Ok(()) => result,
            Err(e @ (SparkError::MagneticChanged(_) | SparkError::MagneticByOthers(_))) => Err(e),
            Err(e) => {
                let save = result.err().map(|e| e.to_string());
                tracing::warn!(?save, "the magnetic settings were not compared after a save: {e}");
                self.owed = Some(Owed { proof: proof.clone(), earlier: false, others });
                Err(SparkError::Unproven(Box::new(proof)))
            }
        }
    }

    /// Write nothing more: [`SparkError::MagneticChanged`] came on an earlier
    /// connection.
    pub fn lock(&mut self) {
        self.locked = true;
    }

    /// A save on an earlier connection was not compared: nothing is written
    /// before [`Self::prove`]. A proof of another keyboard, or of this one
    /// with another firmware, says nothing here and is not taken: `false`.
    pub fn owe(&mut self, proof: Proof) -> bool {
        let of_this = proof.device == SparkDevice::new(self.protocol(), self.info(), self.features());
        if of_this {
            // On this connection another program counts from its opening on.
            self.owed = Some(Owed { proof, earlier: true, others: 0 });
        }
        of_this
    }

    /// What has to be compared before anything else is written.
    pub fn owes(&self) -> Option<&Proof> {
        self.owed.as_ref().map(|o| &o.proof)
    }

    /// Packets sent so far that changed something, or may have.
    pub fn sent(&self) -> u32 {
        self.sent
    }

    /// Compare what was left open ([`SparkError::Unproven`]). An error while
    /// the keyboard is on another profile than the proof's. After one that
    /// says what came of it ([`SparkError::MagneticByOthers`],
    /// [`SparkError::MagneticUnclear`] or [`SparkError::MagneticChanged`]) the
    /// proof has done its work.
    pub fn prove(&mut self) -> Result<()> {
        let Some(Owed { proof, earlier, others }) = &self.owed else { return Ok(()) };
        let (proof, earlier, others) = (proof.clone(), *earlier, *others);
        let now = self.profile_now()?;
        if now != proof.profile {
            return Err(SparkError::OtherProfile { now, wanted: proof.profile });
        }
        let differ = match self.differs(&proof, others) {
            Err(SparkError::MagneticByOthers(cells)) => {
                self.owed = None;
                return Err(SparkError::MagneticByOthers(cells));
            }
            other => other?,
        };
        self.owed = None;
        if differ.is_empty() {
            Ok(())
        } else if earlier {
            Err(SparkError::MagneticUnclear(differ))
        } else {
            self.locked = true;
            Err(SparkError::MagneticChanged(differ))
        }
    }

    /// Compare the magnetic settings with a backup's, of this keyboard and the
    /// profile that is on. Each save was compared right after it
    /// ([`Self::proving`]): a difference that only shows here is hardly one of
    /// them, and locks nothing ([`SparkError::MagneticUnclear`]).
    pub fn compare_with(&mut self, backup: &SparkSnapshot) -> Result<()> {
        self.belongs(backup)?;
        let (device, own) = (backup.device.clone(), backup.own.clone());
        let proof = Proof { device, keys: backup.real_keys(), profile: backup.profile, own };
        // Another program's changes count from the opening on.
        let differ = self.differs(&proof, 0)?;
        if differ.is_empty() {
            Ok(())
        } else {
            Err(SparkError::MagneticUnclear(differ))
        }
    }

    /// The keyboard's owner changed what had locked it: it is written to
    /// again.
    pub fn unlock(&mut self) {
        self.locked = false;
    }

    /// The magnetic settings of all cells, all of them of `tie`'s profile.
    fn own_now(&mut self, tie: Tie, keys: &[u8]) -> Result<Vec<KeyRecord>> {
        let cells: Vec<u8> = (0..CELLS as u8).collect();
        self.within(&Arc::default(), OWN_TIME, |kb| kb.steady(tie, |kb| kb.read_own(&cells, keys)))
    }

    fn compare(&mut self, proof: &Proof, others: u32) -> Result<()> {
        let differ = self.differs(proof, others)?;
        if differ.is_empty() {
            return Ok(());
        }
        self.locked = true;
        Err(SparkError::MagneticChanged(differ))
    }

    /// The cells whose magnetic settings are not the proof's any more.
    /// `others`: how often another program had written such a setting when it
    /// was taken; if one has since, that is [`SparkError::MagneticByOthers`].
    fn differs(&mut self, proof: &Proof, others: u32) -> Result<Vec<u8>> {
        let tie = Tie { profile: proof.profile, system: None };
        let after = self.own_now(tie, &proof.keys)?;
        let differ = magnetic_changes(&proof.own, &after);
        if differ.is_empty() {
            return Ok(differ);
        }
        // Once more, in case it was the reading.
        let again = self.steady(tie, |kb| kb.read_own(&differ, &proof.keys))?;
        let before: Vec<KeyRecord> = proof.own.iter().filter(|k| differ.contains(&k.cell)).cloned().collect();
        // A key that told them before the save and is silent now: that is no
        // comparison, and no difference.
        let keys = before.iter().filter(|b| proof.keys.contains(&b.cell));
        if keys.clone().any(|b| !again.iter().any(|k| k.cell == b.cell && b.told_again(k))) {
            return Err(SparkError::NotSane(vec![Reason::NoMagnetic]));
        }
        // A cell without a key counts only if it told something both times.
        let told = |own: &[KeyRecord], cell| own.iter().any(|k| k.cell == cell && !k.magnetic.0.is_empty());
        let mut differ = magnetic_changes(&before, &again);
        differ.retain(|&cell| proof.keys.contains(&cell) || (told(&before, cell) && told(&again, cell)));
        if !differ.is_empty() && self.watch().magnetic != others {
            return Err(SparkError::MagneticByOthers(differ));
        }
        Ok(differ)
    }
}

/// Note the first error of something done in parts. `all`: go on with the
/// rest, unless nothing more can or may be done.
pub(super) fn keep(first: &mut Result<()>, now: Result<()>, all: bool) -> Result<()> {
    match now {
        Err(e) if !all || e.ends_a_save() => Err(e),
        Err(e) => {
            tracing::warn!("a part was not put back: {e}");
            if first.is_ok() {
                *first = Err(e);
            }
            Ok(())
        }
        Ok(()) => Ok(()),
    }
}
