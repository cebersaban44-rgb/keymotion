//! The SparkLink family (AK820 V2, AK980 MAX with USB vendor `1CA6`) in the
//! app: the driver arm the device actor talks to ([`SparkDriver`]).
//!
//! * **Connect.** Opening the channel asks the keyboard who it is and reads
//!   the active profile whole (`Spark::read_all`, some 380 questions). One
//!   that doesn't look as expected, or couldn't be read in full, stays
//!   read-only. A sane one gets a backup of everything that was read before
//!   anything can be written; no backup, no writes.
//! * **One profile at a time.** The keyboard shows only its active profile
//!   and system. When its owner switches, it is read again, with a backup of
//!   its own, before the next write ([`SparkDriver::writable`]).
//! * **The magnetic settings are never written**, and every save proves that
//!   they stayed as they were. What they were is stored before it, so that it
//!   can still be compared when the cable went in the middle: nothing else is
//!   written before that. If a save changed one, this keyboard is locked for
//!   good ([`kept`]).
//!
//! Live lights are not part of it: no maker's program shows how a stream ends.

use crate::aa::{ConflictWatch, ReadOnly, ERRORS_KEPT, REREAD_EVERY};
use crate::driver::Error;
use crate::dto::{AaReadBack, AaStatus, ReadOnlyReason};
use crate::keyboard_backups::{self as backups, now_ms, Target};
use crate::logging::Repeats;
use kb_core::aa::UsbIdentity;
use kb_core::spark::macros::held_in;
use kb_core::spark::{check, paint, Halfway, Proof, Read, Restored, Spark, SparkError, SparkSnapshot};
use kb_features::UnlockStep;
use kb_protocol::sonix::Rgb;
use kb_protocol::spark::macros::Play;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Instant;

/// The last full read.
#[derive(Debug)]
enum LastRead {
    NotYet,
    /// Finished, with what speaks against writing.
    Done(Box<SparkSnapshot>, Vec<String>),
    Failed(String),
}

/// One SparkLink keyboard on its command channel, as the app drives it.
pub struct SparkDriver {
    kb: Spark,
    target: Target,
    read: LastRead,
    read_at: Option<Instant>,
    /// Profile changes the keyboard had told of when it was read.
    profile_changes: u32,
    backup: Option<Result<String, String>>,
    /// Keys whose magnetic settings changed after a save, once.
    locked: Option<ReadOnly>,
    reopen: Option<SparkError>,
    conflict: ConflictWatch,
    errors: VecDeque<(u64, String)>,
    /// Why it wasn't read, for the log.
    failures: Repeats,
    read_back: AaReadBack,
    /// What the test guide changed, and its backup, as they are on disk.
    notes: Notes,
    /// What the guide changed on this connection, back by now or not.
    tried: Vec<steps::Part>,
    /// The keyboard was found on another profile (the one wanted, from 0) or
    /// switched to the other system (`Some(None)`), where nothing of the
    /// guide's can go back.
    elsewhere: Option<Option<u8>>,
    /// When putting back was tried last without success.
    put_back_at: Option<Instant>,
    /// Macro slots a save changes, or changed and broke off ([`pages`]), one
    /// at most for a profile.
    halfway: Vec<HalfwaySave>,
    /// How the colours painted last read right after
    /// (`kb_core::spark::paint::read_as`), for the report.
    paint_read: Option<String>,
    /// How keys want macros to play that aren't there yet: a profile has its
    /// keys saved before its macros.
    wishes: Wishes,
    /// When putting that right was tried last without success.
    settle_at: Option<Instant>,
    /// Neither goes any more: see [`Self::give_up`].
    gave_up: bool,
}

/// Ways to play by macro slot, and the profile they are of.
#[derive(Debug, Clone, Default)]
struct Wishes {
    profile: u8,
    plays: BTreeMap<u8, (Play, u16)>,
}

/// A cell Keymotion painted, and what it read as right after; `None` while
/// the save isn't known to have gone through.
type PaintedCell = (u8, Option<Rgb>);

/// The macro slots of a save that may have broken off, and the profile they
/// are of.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HalfwaySave {
    #[serde(default)]
    record_id: String,
    profile: u8,
    slots: Vec<Halfway>,
}

impl SparkDriver {
    /// The driver of an opened keyboard; [`Self::connect`] reads it.
    pub fn new(mut kb: Spark, target: Target) -> Self {
        let board = kb.info().board;
        let dir = target.data_dir.as_deref();
        let (locked, proof) = match dir.map(|dir| kept::closed(dir, target.usb, board)) {
            Some(Ok((lock, proof))) => (lock.map(ReadOnly::MagneticChanged), proof),
            // It may be this keyboard that is in there.
            Some(Err(e)) => {
                tracing::error!("which keyboards are locked can't be read, so nothing is written: {e}");
                (Some(ReadOnly::NotesDamaged), None)
            }
            None => (None, None),
        };
        if locked.is_some() {
            kb.lock();
        } else if let Some(proof) = proof {
            let of_this = kb.owe(proof);
            tracing::warn!(of_this, "the last save to this keyboard was not compared; nothing is written before that");
        }
        let notes = dir.and_then(|dir| kept::notes_of(dir, target.usb, board)).unwrap_or_default();
        let halfway = dir.map(|dir| kept::halfway_of(dir, target.usb, board)).unwrap_or_default();
        let mut conflict = ConflictWatch::default();
        conflict.note(Instant::now(), 0);
        Self {
            kb,
            target,
            read: LastRead::NotYet,
            read_at: None,
            profile_changes: 0,
            backup: None,
            locked,
            reopen: None,
            conflict,
            errors: VecDeque::new(),
            failures: Repeats::default(),
            read_back: AaReadBack::default(),
            notes,
            tried: Vec::new(),
            elsewhere: None,
            put_back_at: None,
            halfway,
            paint_read: None,
            wishes: Wishes::default(),
            settle_at: None,
            gave_up: false,
        }
    }

    /// Read everything and back it up. Nothing is written here. A read that
    /// something changed under (the owner switched the profile) is done once
    /// more at once.
    pub fn connect(&mut self) {
        self.read_at = Some(Instant::now());
        self.backup = None;
        let mut result = self.kb.read_all();
        if matches!(result, Err(SparkError::Changed)) {
            tracing::info!("the keyboard's settings changed while it was read; reading it again");
            result = self.kb.read_all();
        }
        self.after_io();
        self.profile_changes = self.kb.watch().profile_changes;
        match result {
            Ok(snapshot) => {
                let why: Vec<String> = check(&snapshot).iter().map(ToString::to_string).collect();
                if why.is_empty() {
                    let saved = backups::ensure(&self.target, &snapshot);
                    if let Err(e) = &saved {
                        tracing::error!("keyboard backup not saved; writes refused: {e}");
                    }
                    self.backup = Some(saved);
                } else {
                    tracing::warn!(why = %why.join("; "), "SparkLink keyboard read; read-only");
                }
                let (profile, keys) = (snapshot.profile, snapshot.keys_there().len());
                tracing::info!(record = %self.target.record_id, profile, keys, "SparkLink keyboard read");
                self.read = LastRead::Done(Box::new(snapshot), why);
                self.drop_notes_of_other_firmware();
                self.note_what_is_there();
                self.prove();
            }
            Err(e) => {
                if let Some(more) = self.failures.say(&e.to_string(), Instant::now()) {
                    tracing::warn!(more, "SparkLink keyboard not read: {e}");
                }
                self.note_error(&e.to_string());
                self.read = LastRead::Failed(e.to_string());
                if e.needs_reopen() {
                    self.reopen = Some(e);
                }
            }
        }
    }

    /// Compare what a save that broke off left open, if one did.
    fn prove(&mut self) {
        if self.kb.owes().is_none() {
            return;
        }
        self.read_at = Some(Instant::now());
        let result = self.kb.prove();
        self.after_io();
        match result {
            Ok(()) => {
                tracing::info!("the last save is compared now: the magnetic settings stayed as they were");
                self.forget_proof();
            }
            Err(SparkError::MagneticChanged(cells)) => {
                if self.lock(cells.len()).is_ok() {
                    self.forget_proof();
                }
            }
            Err(e @ SparkError::OtherProfile { .. }) => tracing::debug!("the last save is not compared yet: {e}"),
            // No longer open: nobody can tell who changed what differs.
            Err(e) if self.kb.owes().is_none() => {
                tracing::warn!("the last save can't be compared any more: {e}");
                self.note_error(&e.to_string());
                self.forget_proof();
            }
            Err(e) => {
                tracing::warn!("the last save is not compared yet: {e}");
                self.note_error(&e.to_string());
                if e.needs_reopen() {
                    self.reopen = Some(e);
                }
            }
        }
    }

    fn forget_proof(&self) {
        let Some(dir) = self.target.data_dir.as_deref() else { return };
        if let Err(e) = kept::forget_proof(dir, self.target.usb, self.kb.info().board) {
            tracing::error!("a settled comparison was not removed: {e}");
        }
    }

    /// The last full read failed in a way that needs the channel opened
    /// again: the error, once.
    pub fn take_reopen(&mut self) -> Option<SparkError> {
        self.reopen.take()
    }

    fn reopen_needed(&mut self) -> Result<(), Error> {
        self.reopen.take().map_or(Ok(()), |e| Err(Error::Spark(e)))
    }

    /// What the last full read found.
    pub fn snapshot(&self) -> Option<&SparkSnapshot> {
        match &self.read {
            LastRead::Done(s, _) => Some(s),
            _ => None,
        }
    }

    /// What it told of its looks.
    pub fn told(&self) -> Option<kb_devices::drawn::Told> {
        kb_core::spark::drawing::told(self.snapshot()?)
    }

    pub fn record_id(&self) -> &str {
        &self.target.record_id
    }

    /// Packets that changed something, or may have, sent so far.
    pub fn packets_sent(&self) -> u64 {
        self.kb.sent().into()
    }

    pub fn usb(&self) -> UsbIdentity {
        self.target.usb
    }

    /// Why nothing is written now, if so.
    pub fn read_only(&self) -> Option<ReadOnly> {
        if self.locked.is_some() {
            return self.locked.clone();
        }
        match (&self.read, &self.backup) {
            (LastRead::NotYet, _) => Some(ReadOnly::NotSane(Vec::new())),
            (LastRead::Failed(e), _) => Some(ReadOnly::NotSane(vec![e.clone()])),
            (LastRead::Done(_, why), _) if !why.is_empty() => Some(ReadOnly::NotSane(why.clone())),
            (LastRead::Done(..), Some(Ok(_))) => self.kb.owes().map(|p| ReadOnly::Unproven(p.profile)),
            (LastRead::Done(..), Some(Err(e))) => Some(ReadOnly::NoBackup(e.clone())),
            (LastRead::Done(..), None) => Some(ReadOnly::NoBackup("not saved yet".into())),
        }
    }

    /// Ready for a write: the keyboard is on the profile and system that were
    /// read and backed up, or is read again first.
    fn writable(&mut self) -> Result<(), Error> {
        if self.locked.is_none() {
            let active = self.kb.ask(Read::Profile).and_then(|p| Ok((p, self.kb.ask(Read::System)?)));
            self.after_io();
            let (profile, system) = match active {
                Ok((profile, system)) => (profile.get(3).copied(), system.get(3).copied()),
                Err(e) => return self.check(Err(e)),
            };
            let same = self.kb.watch().profile_changes == self.profile_changes
                && self.snapshot().is_some_and(|s| (Some(s.profile), Some(s.system)) == (profile, system));
            if !same {
                self.connect();
            }
        }
        self.reopen_needed()?;
        match self.read_only() {
            Some(r) => Err(Error::Refused(r.to_string())),
            None => Ok(()),
        }
    }

    /// Do a save, tied to what was read last, with the proof that no key's
    /// magnetic settings changed; if one did, nothing is written to this
    /// keyboard any more, now or later. Afterwards the keyboard is read
    /// again, so that what the app shows and compares with is what it holds.
    fn save<T>(
        &mut self,
        write: impl FnOnce(&mut Spark, &SparkSnapshot) -> kb_core::spark::Result<T>,
    ) -> Result<T, Error> {
        self.writable()?;
        let (Some(now), Some(dir)) = (self.snapshot().cloned(), self.target.data_dir.clone()) else {
            return Err(Error::Refused(ReadOnly::NoBackup("the app has no data folder".into()).to_string()));
        };
        let (usb, board) = (self.target.usb, self.kb.info().board);
        let keep = |p: &Proof| kept::put_proof(&dir, usb, board, p).map_err(|e| SparkError::NotKept(e.to_string()));
        let result = self.kb.proving(&now, keep, |kb| write(kb, &now));
        self.after_io();
        // The lock is on disk before the proof goes: whenever the app ends,
        // one of them is there.
        let locked = match &result {
            Err(SparkError::MagneticChanged(cells)) => self.lock(cells.len()),
            _ => Ok(()),
        };
        if self.kb.owes().is_none() && locked.is_ok() {
            self.forget_proof();
        }
        let result = self.check(result);
        // A channel that broke is opened again and read then.
        if result.as_ref().err().is_none_or(|e| !e.is_transport()) {
            self.reread();
        }
        result
    }

    /// [`Self::save`] of several things: an error after the second packet says
    /// that a part of it was saved.
    fn save_parts<T>(
        &mut self,
        write: impl FnOnce(&mut Spark, &SparkSnapshot) -> kb_core::spark::Result<T>,
    ) -> Result<T, Error> {
        let sent = self.packets_sent();
        let result = self.save(write);
        match result {
            Err(Error::Spark(e)) if self.packets_sent() > sent + 1 => Err(Error::Spark(e.partly())),
            other => other,
        }
    }

    /// Read what a save left, and note it as seen: it is Keymotion's own.
    fn reread(&mut self) {
        use backups::Held;
        let part = self.snapshot().map(Held::part);
        match self.kb.read_all() {
            // Another profile by now: not what the save left, and it needs a
            // backup of its own.
            Ok(s) if Some(s.part()) != part => return self.connect(),
            Ok(s) => {
                if let Some(dir) = self.target.data_dir.as_deref().map(backups::dir) {
                    backups::note::<SparkSnapshot>(&dir, self.target.usb, &s.part(), &s.fingerprint());
                }
                let why = check(&s).iter().map(ToString::to_string).collect();
                self.read = LastRead::Done(Box::new(s), why);
            }
            Err(e) => {
                tracing::warn!("SparkLink keyboard not read after a save: {e}");
                self.note_error(&e.to_string());
                self.read = LastRead::Failed(e.to_string());
                if e.needs_reopen() {
                    self.reopen = Some(e);
                }
            }
        }
        self.after_io();
        self.profile_changes = self.kb.watch().profile_changes;
        self.read_at = Some(Instant::now());
    }

    /// Nothing is written to this keyboard any more; an error when that is
    /// not on disk.
    fn lock(&mut self, keys: usize) -> std::io::Result<()> {
        tracing::error!(keys, "magnetic settings changed after a save; this keyboard is locked");
        self.locked = Some(ReadOnly::MagneticChanged(keys));
        let Some(dir) = self.target.data_dir.as_deref() else { return Ok(()) };
        let stored = kept::add_lock(dir, self.target.usb, self.kb.info().board, keys);
        if let Err(e) = &stored {
            tracing::error!("the lock was not saved: {e}");
        }
        stored
    }

    /// Put a backup back: what it differs in, on the same profile and system.
    /// The state before is backed up first; `source`, the backup's file, is
    /// never pruned.
    pub fn restore(&mut self, backup: &SparkSnapshot, source: Option<&str>) -> Result<Restored, Error> {
        self.writable()?;
        // A fresh full read: the state before is what gets backed up.
        self.connect();
        self.reopen_needed()?;
        if let Some(r) = self.read_only() {
            return Err(Error::Refused(r.to_string()));
        }
        let dir = self.target.data_dir.as_deref().map(backups::dir);
        let (Some(dir), Some(now)) = (dir, self.snapshot().cloned()) else {
            return Err(Error::Refused(ReadOnly::NoBackup("the app has no data folder".into()).to_string()));
        };
        let before = backups::KeyboardBackup::new(&self.target, backups::Reason::BeforeRestore, now);
        let file = backups::save(&dir, &before).map_err(|e| {
            Error::Refused(format!(
                "the keyboard's settings could not be backed up first, so nothing was restored: {e}"
            ))
        })?;
        self.settle_halfway()?;
        let slots = (0..backup.macro_slots).filter_map(|slot| {
            let (held, gets) = (held_in(&before.snapshot.macros, slot), held_in(&backup.macros, slot));
            (held != gets).then(|| Halfway { slot, held: held.cloned(), gets: gets.cloned() })
        });
        self.note_slots(slots.collect())?;
        // Keys Keymotion painted since lose their colours again. Painted keys
        // of a backup don't go back (`kb_core::spark::restore`).
        let (mine, painted) = (self.painted_here(), paint::painted(&before.snapshot));
        let unpaint = !painted.is_empty() && painted.is_subset(&mine) && paint::painted(backup).is_empty();
        let result = self.save(|kb, _| {
            let back = kb.restore(backup)?;
            if unpaint {
                kb.paint(backup, &mine, &BTreeMap::new())?;
            }
            Ok(back)
        });
        self.settle_after(&result);
        if unpaint && result.is_ok() {
            self.note_painted(before.snapshot.profile, Vec::new())?;
        }
        match &result {
            Ok(_) => self.read_back.restore = Some(now_ms()),
            // Refused before anything was written: the state before is the
            // state now, and nothing else goes.
            Err(Error::Spark(e)) if e.is_refusal() => {
                if let Err(e) = std::fs::remove_file(dir.join(&file)) {
                    tracing::warn!(%file, "unneeded keyboard backup not removed: {e}");
                }
                return result;
            }
            Err(_) => {}
        }
        let protect: Vec<&str> = source.into_iter().chain([file.as_str()]).collect();
        let part = backups::Held::part(&before.snapshot);
        backups::prune::<SparkSnapshot>(&dir, self.target.usb, &part, &protect);
        result
    }

    /// What the keys show now, by their cells.
    pub fn mirror_colors(&mut self) -> Result<Vec<(u8, Rgb)>, Error> {
        let cells = self.snapshot().map(SparkSnapshot::keys_there).unwrap_or_default();
        let shown = self.kb.shown(&cells);
        self.after_io();
        self.check(shown)
    }

    /// The firmware version it tells. An update by the maker's tool need not
    /// change the one its USB descriptor gives.
    pub fn firmware(&self) -> String {
        self.kb.info().firmware.to_string()
    }

    /// What is to be put right was sent often enough on this cable, and never
    /// read back: nothing more of it goes by itself.
    pub fn give_up(&mut self) {
        self.gave_up = true;
    }

    /// What was tried without success is due again at once.
    #[cfg(test)]
    pub fn rested(&mut self) {
        (self.put_back_at, self.settle_at) = (None, None);
    }

    /// What the guide left changed. A save that broke off was said when it
    /// did.
    pub fn changed(&self) -> Vec<UnlockStep> {
        if self.locked.is_some() {
            return Vec::new();
        }
        self.parts_left()
    }

    /// What the guide left changed and what a save left half done:
    /// [`Self::run_due`] writes to put it right. Nothing on a keyboard that is
    /// locked: no write goes there any more.
    pub fn left(&self) -> Vec<UnlockStep> {
        if self.locked.is_some() {
            return Vec::new();
        }
        let mut left = self.parts_left();
        if self.broke_off().is_some() && !left.contains(&UnlockStep::Macros) {
            left.push(UnlockStep::Macros);
        }
        left
    }

    /// Something of the guide's waits for another profile, and for which (from
    /// 0), or for the other system (`Some(None)`).
    pub fn waits_elsewhere(&self) -> Option<Option<u8>> {
        self.elsewhere.filter(|_| !self.left().is_empty())
    }

    /// The guide took a backup to go back to.
    pub fn backed_up(&self) -> bool {
        self.notes.backup.is_some()
    }

    /// When [`Self::run_due`] has something to do: a read that did not finish
    /// is tried again, and so is a comparison that is still open. What the
    /// guide left changed and a macro that was left half written go back at
    /// once, and again later if they can't.
    pub fn next_due(&self) -> Option<Instant> {
        if self.locked.is_some() {
            return None;
        }
        let open = matches!(self.read, LastRead::NotYet | LastRead::Failed(_)) || self.kb.owes().is_some();
        if open {
            return Some(self.read_at.map_or_else(Instant::now, |t| t + REREAD_EVERY));
        }
        if self.gave_up {
            return None;
        }
        let at = |tried: Option<Instant>| tried.map_or_else(Instant::now, |t| t + REREAD_EVERY);
        let guide = self.left_changed().then(|| at(self.put_back_at));
        let macros = self.broke_off().map(|_| at(self.settle_at));
        guide.into_iter().chain(macros).min()
    }

    pub fn run_due(&mut self) -> Result<(), Error> {
        if self.next_due().is_some_and(|t| t <= Instant::now()) {
            match self.read {
                LastRead::Done(..) if self.kb.owes().is_some() => self.prove(),
                LastRead::Done(..) => {
                    let back = self.put_all_back();
                    self.put_back_at = back.is_err().then(Instant::now);
                    match back {
                        Err(e) if e.is_transport() => return Err(e),
                        Err(e) => tracing::info!("what the guide changed is not put back yet: {e}"),
                        Ok(()) => {}
                    }
                    let settled = self.settle_halfway();
                    self.settle_at = settled.is_err().then(Instant::now);
                    match settled {
                        Err(e) if e.is_transport() => return Err(e),
                        Err(e) => tracing::warn!("a macro that broke off is not put right yet: {e}"),
                        Ok(()) => {}
                    }
                }
                _ => self.connect(),
            }
        }
        self.reopen_needed()
    }

    pub fn status(&self) -> AaStatus {
        AaStatus {
            read_only: self.read_only().as_ref().map(|r| {
                let mut shown = ReadOnlyReason::from(r);
                if let ReadOnlyReason::NotSane { read_failed, .. } = &mut shown {
                    *read_failed = !matches!(self.read, LastRead::Done(..));
                }
                shown
            }),
            live_lights_off: None,
            // Never written: a key there can be the factory reset.
            fn_layer_closed: true,
            macros_closed: false,
            other_program_suspected: self.conflict.suspected,
            backup: self.backup.as_ref().and_then(|b| b.as_ref().ok().cloned()),
            effect_color_known: true,
            below_top: false,
            painted_elsewhere: self.painted_elsewhere(),
            read_back: self.read_back,
        }
    }

    /// The diagnostics report's section about this keyboard: what it is, how
    /// the last read went and the last errors. Never the serial number, a
    /// profile's name, a macro or what a key does.
    pub fn diagnostics(&self) -> Vec<String> {
        let (info, features) = (self.kb.info(), self.kb.features());
        let mut out = vec![format!(
            "{} on USB {:04X}:{:04X}, protocol {}, board {:08X}, firmware {} ({}), magnetic {}, screen {}",
            self.target.record_id,
            self.target.usb.vid,
            self.target.usb.pid,
            self.kb.protocol(),
            info.board,
            info.firmware,
            info.built,
            features.magnetic(),
            features.screen(),
        )];
        out.push(match &self.read {
            LastRead::NotYet => "not read yet".into(),
            LastRead::Failed(e) => format!("read failed: {e}"),
            LastRead::Done(s, why) => format!(
                "read: profile {} of {}, system {}, {} keys, {} light areas, {} macros, {} painted keys{}",
                s.profile + 1,
                s.profiles,
                s.system,
                s.keys_there().len(),
                s.areas.len(),
                s.macros.len(),
                s.areas.iter().map(|a| a.painted.len()).sum::<usize>(),
                if why.is_empty() { String::new() } else { format!("; read-only: {}", why.join("; ")) },
            ),
        });
        if let Some(r) = self.read_only() {
            out.push(format!("read-only: {}", r.kind()));
        }
        let lifted = self.target.data_dir.as_deref().map(|dir| kept::lifted_of(dir, self.target.usb, info.board));
        out.extend(lifted.into_iter().flatten().map(|l| {
            let (keys, at, lifted) = (l.keys, l.at_ms, l.lifted_ms);
            format!(
                "locked at {at}: {keys} keys' magnetic settings changed after a save; lifted by its owner at {lifted}"
            )
        }));
        out.extend(self.paint_read.iter().map(|read| format!("key colors: {read}")));
        if self.painted_elsewhere() {
            out.push("key colors: some are not Keymotion's as far as it knows".into());
        }
        let w = self.kb.watch();
        out.push(format!(
            "reports nobody here asked for: {} replies, {} writes of other programs, {} notices, {} profile changes",
            w.foreign, w.changes, w.notices, w.profile_changes
        ));
        out.extend(self.errors.iter().rev().map(|(at, e)| format!("error at {at}: {e}")));
        out
    }

    /// After anything that talked to the keyboard.
    fn after_io(&mut self) {
        let w = self.kb.watch();
        if self.conflict.note(Instant::now(), u64::from(w.foreign) + u64::from(w.changes)) {
            tracing::info!(suspected = self.conflict.suspected, "another program at the keyboard");
        }
    }

    fn note_error(&mut self, e: &str) {
        self.errors.push_back((now_ms(), e.to_string()));
        while self.errors.len() > ERRORS_KEPT {
            self.errors.pop_front();
        }
    }

    fn check<T>(&mut self, r: kb_core::spark::Result<T>) -> Result<T, Error> {
        self.elsewhere = match &r {
            Err(SparkError::OtherProfile { wanted, .. }) => Some(Some(*wanted)),
            Err(SparkError::OtherSystem) => Some(None),
            Ok(_) | Err(_) => None,
        };
        r.map_err(|e| {
            self.note_error(&e.to_string());
            Error::Spark(e)
        })
    }
}

pub(crate) mod pages;
mod steps;

pub use steps::stops;
use steps::Notes;

/// Live lights aren't shown: no maker's program shows how a stream ends.
pub const NO_LIVE: &str = "this keyboard shows no live lights";

/// Whether the test guide left something changed on a keyboard with this
/// record id, or a save a macro half written.
pub fn left_behind(dir: &std::path::Path, record_id: &str) -> bool {
    kept::left_behind(dir, record_id)
}

/// What outlives a connection, in the app's data folder, by USB ids and board
/// number: keyboards nothing is written to any more, the magnetic settings
/// from before a save until it is compared, and the test guide's notes.
mod kept {
    use super::{HalfwaySave, Notes, PaintedCell};
    use kb_core::aa::UsbIdentity;
    use kb_core::spark::Proof;
    use serde::de::DeserializeOwned;
    use serde::{Deserialize, Serialize};
    use std::collections::BTreeMap;
    use std::io;
    use std::path::Path;

    const LOCKS: &str = "spark-locked.json";
    const PROOFS: &str = "spark-unproven.json";
    const GUIDE: &str = "spark-guide.json";
    const PAINTED: &str = "spark-painted.json";
    const HALFWAY: &str = "spark-macros.json";
    const VERSION: u32 = 1;

    #[derive(Debug, Clone, Default, Serialize, Deserialize)]
    struct Locks {
        #[serde(default)]
        keyboards: BTreeMap<String, Lock>,
        /// Locks an owner ended: that one of our saves was followed by such a
        /// change is not forgotten.
        #[serde(default)]
        lifted: BTreeMap<String, Vec<Lifted>>,
    }

    #[derive(Debug, Clone, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Lifted {
        pub at_ms: u64,
        pub keys: usize,
        pub lifted_ms: u64,
    }

    /// When, and how many keys had changed.
    #[derive(Debug, Clone, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Lock {
        at_ms: u64,
        keys: usize,
    }

    #[derive(Debug, Clone, Default, Serialize, Deserialize)]
    struct Proofs {
        #[serde(default)]
        keyboards: BTreeMap<String, Proof>,
    }

    /// The cells Keymotion painted, by keyboard and profile.
    #[derive(Debug, Clone, Default, Serialize, Deserialize)]
    struct Paintings {
        #[serde(default)]
        profiles: BTreeMap<String, Vec<PaintedCell>>,
    }

    /// The cells of `profile` that Keymotion painted itself.
    pub fn painted_by_us(dir: &Path, usb: UsbIdentity, board: u32, profile: u8) -> Vec<PaintedCell> {
        let all: Option<Paintings> = crate::settings::load(dir, PAINTED, VERSION);
        all.and_then(|mut a| a.profiles.remove(&format!("{}-p{profile}", key(usb, board)))).unwrap_or_default()
    }

    pub fn put_painted(dir: &Path, usb: UsbIdentity, board: u32, profile: u8, cells: &[PaintedCell]) -> io::Result<()> {
        let mut all: Paintings = crate::settings::load(dir, PAINTED, VERSION).unwrap_or_default();
        let at = format!("{}-p{profile}", key(usb, board));
        let before = if cells.is_empty() { all.profiles.remove(&at) } else { all.profiles.insert(at, cells.to_vec()) };
        if before.unwrap_or_default() == cells {
            return Ok(());
        }
        crate::settings::save(dir, PAINTED, VERSION, all)
    }

    #[derive(Debug, Clone, Default, Serialize, Deserialize)]
    struct Saves {
        #[serde(default)]
        keyboards: BTreeMap<String, Vec<HalfwaySave>>,
    }

    /// The macro slots of saves that may have broken off. A file that can't
    /// be read says nothing: then a half written macro stays what it is.
    pub fn halfway_of(dir: &Path, usb: UsbIdentity, board: u32) -> Vec<HalfwaySave> {
        let all: Option<Saves> = crate::settings::load(dir, HALFWAY, VERSION);
        all.and_then(|mut all| all.keyboards.remove(&key(usb, board))).unwrap_or_default()
    }

    /// None: no save is on its way any more.
    pub fn put_halfway(dir: &Path, usb: UsbIdentity, board: u32, saves: &[HalfwaySave]) -> io::Result<()> {
        let mut all: Saves = crate::settings::load(dir, HALFWAY, VERSION).unwrap_or_default();
        let key = key(usb, board);
        let before =
            if saves.is_empty() { all.keyboards.remove(&key) } else { all.keyboards.insert(key, saves.to_vec()) };
        if before.unwrap_or_default() == saves {
            return Ok(());
        }
        crate::settings::save(dir, HALFWAY, VERSION, all)
    }

    fn key(usb: UsbIdentity, board: u32) -> String {
        format!("{:04x}-{:04x}-{board:08x}", usb.vid, usb.pid)
    }

    #[derive(Debug, Clone, Default, Serialize, Deserialize)]
    struct Guides {
        #[serde(default)]
        keyboards: BTreeMap<String, Notes>,
    }

    pub fn notes_of(dir: &Path, usb: UsbIdentity, board: u32) -> Option<Notes> {
        let mut all: Guides = crate::settings::load(dir, GUIDE, VERSION)?;
        all.keyboards.remove(&key(usb, board))
    }

    /// `None`: nothing is open there any more.
    pub fn put_notes(dir: &Path, usb: UsbIdentity, board: u32, notes: Option<&Notes>) -> io::Result<()> {
        let mut all: Guides = crate::settings::load(dir, GUIDE, VERSION).unwrap_or_default();
        let before = match notes {
            Some(n) => all.keyboards.insert(key(usb, board), n.clone()),
            None => all.keyboards.remove(&key(usb, board)),
        };
        if before.as_ref() == notes {
            return Ok(());
        }
        crate::settings::save(dir, GUIDE, VERSION, all)
    }

    pub fn left_behind(dir: &Path, record_id: &str) -> bool {
        let all: Guides = crate::settings::load(dir, GUIDE, VERSION).unwrap_or_default();
        let saves: Saves = crate::settings::load(dir, HALFWAY, VERSION).unwrap_or_default();
        all.keyboards.values().any(|n| n.record_id == record_id && n.undo.is_some())
            || saves.keyboards.values().flatten().any(|s| s.record_id == record_id)
    }

    /// What is in one of these files, nothing where there is none. One that is
    /// there and can't be read is an error and stays where it is, unlike the
    /// app's settings: nobody knows then which keyboards were in it.
    fn read<T: Default + DeserializeOwned>(dir: &Path, file: &str) -> io::Result<T> {
        #[derive(Deserialize)]
        struct Stored<T> {
            version: u32,
            #[serde(flatten)]
            value: T,
        }
        let text = match std::fs::read_to_string(dir.join(file)) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(T::default()),
            Err(e) => return Err(e),
        };
        let stored: Stored<T> = serde_json::from_str(&text).map_err(io::Error::other)?;
        if stored.version == VERSION {
            Ok(stored.value)
        } else {
            Err(io::Error::other(format!("{file}: version {} is not known", stored.version)))
        }
    }

    /// What keeps this keyboard closed: how many keys had changed, or a save
    /// that is not compared yet.
    pub fn closed(dir: &Path, usb: UsbIdentity, board: u32) -> io::Result<(Option<usize>, Option<Proof>)> {
        let (locks, mut proofs): (Locks, Proofs) = (read(dir, LOCKS)?, read(dir, PROOFS)?);
        let key = key(usb, board);
        Ok((locks.keyboards.get(&key).map(|l| l.keys), proofs.keyboards.remove(&key)))
    }

    pub fn add_lock(dir: &Path, usb: UsbIdentity, board: u32, keys: usize) -> io::Result<()> {
        let mut all: Locks = read(dir, LOCKS)?;
        all.keyboards.insert(key(usb, board), Lock { at_ms: super::now_ms(), keys });
        crate::settings::save(dir, LOCKS, VERSION, all)
    }

    /// Its owner says what had locked it was their own doing.
    pub fn remove_lock(dir: &Path, usb: UsbIdentity, board: u32) -> io::Result<()> {
        let mut all: Locks = read(dir, LOCKS)?;
        let key = key(usb, board);
        let Some(Lock { at_ms, keys }) = all.keyboards.remove(&key) else { return Ok(()) };
        all.lifted.entry(key).or_default().push(Lifted { at_ms, keys, lifted_ms: super::now_ms() });
        crate::settings::save(dir, LOCKS, VERSION, all)
    }

    /// The locks its owner ended.
    pub fn lifted_of(dir: &Path, usb: UsbIdentity, board: u32) -> Vec<Lifted> {
        let all: Option<Locks> = read(dir, LOCKS).ok();
        all.and_then(|mut all| all.lifted.remove(&key(usb, board))).unwrap_or_default()
    }

    pub fn put_proof(dir: &Path, usb: UsbIdentity, board: u32, proof: &Proof) -> io::Result<()> {
        let mut all: Proofs = read(dir, PROOFS)?;
        all.keyboards.insert(key(usb, board), proof.clone());
        crate::settings::save(dir, PROOFS, VERSION, all)
    }

    pub fn forget_proof(dir: &Path, usb: UsbIdentity, board: u32) -> io::Result<()> {
        let mut all: Proofs = read(dir, PROOFS)?;
        if all.keyboards.remove(&key(usb, board)).is_none() {
            return Ok(());
        }
        crate::settings::save(dir, PROOFS, VERSION, all)
    }
}

#[cfg(test)]
mod tests;
