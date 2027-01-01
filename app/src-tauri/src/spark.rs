//! The SparkLink family (AK820 V2, AK980 MAX with USB vendor `1CA6`) in the
//! app: the driver arm the device actor talks to ([`SparkDriver`]).
//!
//! * **Connect.** Opening the channel asks the keyboard who it is and reads
//!   the active profile whole (`Spark::read_all`, some 320 questions). One
//!   that doesn't look as expected, or couldn't be read in full, stays
//!   read-only. A sane one gets a backup of everything that was read before
//!   anything can be written; no backup, no writes.
//! * **One profile at a time.** The keyboard shows only its active profile
//!   and system. When its owner switches, it is read again, with a backup of
//!   its own, before the next write ([`SparkDriver::writable`]).
//! * **The magnetic settings are never written**, and the first save of each
//!   kind on a connection proves that they stayed as they were. If one
//!   didn't, this keyboard is locked for good, in a file ([`locks`]).
//!
//! Live lights are not part of it: no maker's program shows how a stream ends.

use crate::aa::{ConflictWatch, ReadOnly, ERRORS_KEPT, REREAD_EVERY};
use crate::driver::Error;
use crate::dto::{AaReadBack, AaStatus, ReadOnlyReason};
use crate::keyboard_backups::{self as backups, now_ms, Target};
use kb_core::aa::UsbIdentity;
use kb_core::spark::{check, Read, Restored, Spark, SparkError, SparkSnapshot};
use kb_protocol::sonix::Rgb;
use std::collections::VecDeque;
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
    locked: Option<usize>,
    /// A save on this connection proved that the magnetic settings stay.
    proven: bool,
    reopen: Option<SparkError>,
    conflict: ConflictWatch,
    errors: VecDeque<(u64, String)>,
    read_back: AaReadBack,
}

impl SparkDriver {
    /// The driver of an opened keyboard; [`Self::connect`] reads it.
    pub fn new(kb: Spark, target: Target) -> Self {
        let locked = target.data_dir.as_deref().and_then(|dir| locks::of(dir, target.usb, kb.info().board));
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
            proven: false,
            reopen: None,
            conflict,
            errors: VecDeque::new(),
            read_back: AaReadBack::default(),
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
            }
            Err(e) => {
                tracing::warn!("SparkLink keyboard not read: {e}");
                self.note_error(&e.to_string());
                self.read = LastRead::Failed(e.to_string());
                if e.needs_reopen() {
                    self.reopen = Some(e);
                }
            }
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

    pub fn record_id(&self) -> &str {
        &self.target.record_id
    }

    pub fn usb(&self) -> UsbIdentity {
        self.target.usb
    }

    /// Why nothing is written now, if so.
    pub fn read_only(&self) -> Option<ReadOnly> {
        if let Some(keys) = self.locked {
            return Some(ReadOnly::MagneticChanged(keys));
        }
        match (&self.read, &self.backup) {
            (LastRead::NotYet, _) => Some(ReadOnly::NotSane(Vec::new())),
            (LastRead::Failed(e), _) => Some(ReadOnly::NotSane(vec![e.clone()])),
            (LastRead::Done(_, why), _) if !why.is_empty() => Some(ReadOnly::NotSane(why.clone())),
            (LastRead::Done(..), Some(Ok(_))) => None,
            (LastRead::Done(..), Some(Err(e))) => Some(ReadOnly::NoBackup(e.clone())),
            (LastRead::Done(..), None) => Some(ReadOnly::NoBackup("not saved yet".into())),
        }
    }

    /// Ready for a write: the keyboard is on the profile and system that were
    /// read and backed up, or is read again first.
    fn writable(&mut self) -> Result<(), Error> {
        if self.locked.is_none() {
            let active = self.kb.ask(Read::Profile).and_then(|_| self.kb.ask(Read::System));
            self.after_io();
            let system = match active {
                Ok(reply) => reply.get(3).copied(),
                Err(e) => return self.check(Err(e)),
            };
            let same = self.kb.watch().profile_changes == self.profile_changes
                && self.snapshot().is_some_and(|s| Some(s.system) == system);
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

    /// Do a save. The first on each connection goes with the proof that no
    /// key's magnetic settings changed; if one did, nothing is written to
    /// this keyboard any more, now or later. Afterwards the keyboard is read
    /// again, so that what the app shows and compares with is what it holds.
    fn save<T>(&mut self, write: impl FnOnce(&mut Spark) -> kb_core::spark::Result<T>) -> Result<T, Error> {
        self.writable()?;
        let result = if self.proven {
            write(&mut self.kb)
        } else {
            let cells = self.snapshot().map(SparkSnapshot::keys_there).unwrap_or_default();
            self.kb.proving(&cells, write)
        };
        self.after_io();
        match &result {
            Ok(_) => self.proven = true,
            Err(SparkError::MagneticChanged(cells)) => self.lock(cells.len()),
            Err(_) => {}
        }
        let result = self.check(result);
        // A channel that broke is opened again and read then.
        if result.as_ref().err().is_none_or(|e| !e.is_transport()) {
            self.reread();
        }
        result
    }

    /// Read what a save left, and note it as seen: it is Keymotion's own.
    fn reread(&mut self) {
        match self.kb.read_all() {
            Ok(s) => {
                if let Some(dir) = self.target.data_dir.as_deref().map(backups::dir) {
                    use backups::Held;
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

    fn lock(&mut self, keys: usize) {
        tracing::error!(keys, "magnetic settings changed after a save; this keyboard is locked");
        self.locked = Some(keys);
        if let Some(dir) = self.target.data_dir.as_deref() {
            if let Err(e) = locks::add(dir, self.target.usb, self.kb.info().board, keys) {
                tracing::error!("the lock was not saved: {e}");
            }
        }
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
        let result = self.save(|kb| kb.restore(backup));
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

    /// When [`Self::run_due`] has something to do: a read that did not finish
    /// is tried again.
    pub fn next_due(&self) -> Option<Instant> {
        let waits = self.locked.is_none() && matches!(self.read, LastRead::NotYet | LastRead::Failed(_));
        waits.then(|| self.read_at.map_or_else(Instant::now, |t| t + REREAD_EVERY))
    }

    pub fn run_due(&mut self) -> Result<(), Error> {
        if self.next_due().is_some_and(|t| t <= Instant::now()) {
            self.connect();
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
            other_program_suspected: self.conflict.suspected,
            backup: self.backup.as_ref().and_then(|b| b.as_ref().ok().cloned()),
            effect_color_known: true,
            below_top: false,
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
        r.map_err(|e| {
            self.note_error(&e.to_string());
            Error::Spark(e)
        })
    }
}

/// Keyboards nothing is written to any more, in the app's data folder.
mod locks {
    use kb_core::aa::UsbIdentity;
    use serde::{Deserialize, Serialize};
    use std::collections::BTreeMap;
    use std::path::Path;

    const FILE: &str = "spark-locked.json";
    const VERSION: u32 = 1;

    #[derive(Debug, Clone, Default, Serialize, Deserialize)]
    struct Locks {
        /// By USB ids and board number: when, and how many keys had changed.
        #[serde(default)]
        keyboards: BTreeMap<String, Lock>,
    }

    #[derive(Debug, Clone, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Lock {
        at_ms: u64,
        keys: usize,
    }

    fn key(usb: UsbIdentity, board: u32) -> String {
        format!("{:04x}-{:04x}-{board:08x}", usb.vid, usb.pid)
    }

    pub fn of(dir: &Path, usb: UsbIdentity, board: u32) -> Option<usize> {
        let all: Locks = crate::settings::load(dir, FILE, VERSION)?;
        all.keyboards.get(&key(usb, board)).map(|l| l.keys)
    }

    pub fn add(dir: &Path, usb: UsbIdentity, board: u32, keys: usize) -> std::io::Result<()> {
        let mut all: Locks = crate::settings::load(dir, FILE, VERSION).unwrap_or_default();
        all.keyboards.insert(key(usb, board), Lock { at_ms: super::now_ms(), keys });
        crate::settings::save(dir, FILE, VERSION, all)
    }
}

#[cfg(test)]
mod tests;
