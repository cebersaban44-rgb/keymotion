//! The "AA" family (AK980 PRO on firmware 769) in the app: the driver arm
//! the device actor talks to ([`AaDriver`]), and what the app keeps around
//! it (plan K-3 to K-10, notes: aa-surucu-plani.md):
//!
//! * **Connect.** Opening the command channel reads everything
//!   (`kb_core::aa::AaKeyboard::read_all`). A keyboard that does not pass
//!   the sanity check, or could not be read in full, stays read-only
//!   ([`ReadOnly`]). A sane one gets a backup of everything it holds saved
//!   to the app's data folder ([`backups`]) before anything can be written;
//!   no backup, no writes.
//! * **Live lights** are real-time frames, RAM only: firmware 769 shows
//!   them in any effect mode and its own effect again about 5 s after the
//!   last one. Nothing is switched, noted, held or put back, and a
//!   read-only keyboard shows them too; only while the keyboard ignores
//!   writes (just switched on or reset) are they held back
//!   ([`LiveOff::Blocked`]).
//! * **Keymaps** change only the keys that differ from a fresh read: the
//!   "AA" driver changes the slots it is given and refuses to bring back
//!   some factory functions, so a whole layer of defaults is never sent.
//! * **Conflict hint** (K-10): replies nobody asked for are counted; many
//!   in a short while mean another program (AJAZZ's web hub, which no
//!   process name gives away) talks to the keyboard.
//!
//! Nothing here talks to Tauri: the actor passes in what it knows (the
//! write gate's verdict, the app's lighting record) and shows what comes
//! out. Tests drive it against `kb_core::aa::sim`.

use crate::driver::Error;
use crate::dto::{AaReadBack, AaStatus, ChargeState, DeviceReport, LiveLightsOff, ReadOnlyReason, ReportedScreen};
use crate::logging::Repeats;
use kb_core::aa::{
    AaEffect, AaError, AaKeyboard, AaLayout, AaMacroEntry, AaSnapshot, Binding, DeviceInfo, EffectColor, EffectRead,
    MagneticState, Options, OptionsChange, OptionsPick, OutputPort, RestoreReport, Section, Sixth, UsbIdentity,
};
use kb_core::keymap::LayerMap;
use kb_devices::Model;
use kb_protocol::aa::keymap as aa_keymap;
use kb_protocol::aa::macros as aa_macros;
use kb_protocol::sonix::keymap::{KeyAction, Layer};
use kb_protocol::sonix::macros::MacroStep;
use kb_protocol::sonix::screen::ScreenAnimation;
use kb_protocol::sonix::{ClockTime, EffectSettings, Rgb};
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::fmt;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

/// Why live lights are held back while the keyboard ignores writes (just
/// switched on or reset: [`kb_core::aa::SETTLE`]).
pub const LIVE_SETTLING: &str = "the keyboard was just switched on or reset and ignores live lights for a moment";
/// A full read that did not finish (no answer, a reset) is tried again in
/// the background after this long; a write tries it at once.
pub(crate) const REREAD_EVERY: Duration = Duration::from_secs(30);
/// Full reads in a row that a reset notice may spoil before the keyboard
/// stays read-only. Some keyboards say they were reset as the cable goes in
/// or as they are first asked, and nothing is wrong with them.
const RESET_READS: u8 = 3;
/// Unexpected replies within [`CONFLICT_WINDOW`] that make the conflict
/// hint show.
pub const CONFLICT_THRESHOLD: u64 = 10;
pub const CONFLICT_WINDOW: Duration = Duration::from_secs(60);
/// Driver errors kept for the diagnostics report.
pub(crate) const ERRORS_KEPT: usize = 10;
/// Beta.1 kept a note here, in the app's data folder, while live lights had
/// switched a keyboard to its per-key mode (the effect to put back).
/// Nothing switches or puts back any more, and nothing reads it.
const BETA1_LIVE_NOTE: &str = "aa-live-armed.json";

/// Remove beta.1's live-lights note from the app's data folder, if it is
/// there: a file only, nothing is sent to a keyboard.
pub fn remove_beta1_live_note(dir: &Path) {
    match std::fs::remove_file(dir.join(BETA1_LIVE_NOTE)) {
        Ok(()) => tracing::info!("beta.1's live-lights note removed (nothing reads it any more)"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => tracing::warn!("beta.1's live-lights note not removed: {e}"),
    }
}

/// An "AA" collection: the HID channel, or the simulator's in debug builds.
pub struct AaPort(Box<dyn OutputPort + Send>);

impl AaPort {
    pub fn new(port: impl OutputPort + Send + 'static) -> Self {
        Self(Box::new(port))
    }
}

impl OutputPort for AaPort {
    fn write(&mut self, report: &[u8]) -> kb_core::aa::Result<usize> {
        self.0.write(report)
    }
    fn read(&mut self, timeout_ms: u32) -> kb_core::aa::Result<Option<Vec<u8>>> {
        self.0.read(timeout_ms)
    }
    fn drain(&mut self) -> usize {
        self.0.drain()
    }
}

/// A port that remembers whether one of its operations failed: tells a
/// screen channel failure from a command channel one.
struct Watched<'a> {
    port: &'a mut AaPort,
    failed: bool,
}

impl OutputPort for Watched<'_> {
    fn write(&mut self, report: &[u8]) -> kb_core::aa::Result<usize> {
        let r = self.port.write(report);
        self.failed |= r.is_err();
        r
    }
    fn read(&mut self, timeout_ms: u32) -> kb_core::aa::Result<Option<Vec<u8>>> {
        let r = self.port.read(timeout_ms);
        self.failed |= r.is_err();
        r
    }
    fn drain(&mut self) -> usize {
        self.port.drain()
    }
}

/// Why nothing is written to the keyboard. The texts are backend errors
/// (English); lib/errors.ts maps them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadOnly {
    /// Its answers do not look as expected (the sanity check), or the last
    /// full read did not finish.
    NotSane(Vec<String>),
    /// The backup of its settings could not be saved.
    NoBackup(String),
    /// After a save, this many keys' magnetic settings were not what they had
    /// been: for good ([`crate::spark`]).
    MagneticChanged(usize),
    /// Whether they stayed as they were could not be looked at after the last
    /// save, which went to this profile (from 0).
    Unproven(u8),
    /// Whether anything may be written to this keyboard is in a file of the
    /// app's that can't be read.
    NotesDamaged,
}

impl fmt::Display for ReadOnly {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            // Grouped: one reason per table entry can be a hundred or more.
            Self::NotSane(why) => match crate::diagnostics::summarize_reasons(why) {
                summary if summary.is_empty() => {
                    write!(f, "the keyboard does not look as expected, so nothing is written")
                }
                summary => {
                    write!(f, "the keyboard does not look as expected, so nothing is written: {}", summary.join("; "))
                }
            },
            Self::NoBackup(e) => write!(f, "no backup of the keyboard could be saved, so nothing is written: {e}"),
            Self::MagneticChanged(keys) => {
                write!(f, "the magnetic settings of {keys} keys changed after a save, so nothing more is written")
            }
            Self::Unproven(profile) => write!(
                f,
                "the keyboard's magnetic settings could not be compared after a save to profile {}, so nothing more is \
                 written yet",
                u32::from(*profile) + 1
            ),
            Self::NotesDamaged => {
                write!(f, "Keymotion's own notes about this kind of keyboard can't be read, so nothing is written")
            }
        }
    }
}

impl ReadOnly {
    /// Which of them, for the log (the reasons go there once, with the
    /// read).
    pub fn kind(&self) -> &'static str {
        match self {
            Self::NotSane(_) => "not as expected",
            Self::NoBackup(_) => "no backup",
            Self::MagneticChanged(_) => "magnetic settings changed",
            Self::Unproven(_) => "last save not compared",
            Self::NotesDamaged => "own notes damaged",
        }
    }
}

impl From<&ReadOnly> for ReadOnlyReason {
    fn from(r: &ReadOnly) -> Self {
        match r {
            ReadOnly::NotSane(reasons) => {
                Self::NotSane { reasons: crate::diagnostics::summarize_reasons(reasons), read_failed: false }
            }
            ReadOnly::NoBackup(error) => Self::NoBackup { error: error.clone() },
            ReadOnly::MagneticChanged(keys) => Self::MagneticChanged { keys: *keys as u32 },
            ReadOnly::Unproven(profile) => Self::Unproven { profile: *profile },
            ReadOnly::NotesDamaged => Self::NotesDamaged,
        }
    }
}

/// Why live lights do not show on the keyboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveOff {
    /// The keyboard ignores writes for a moment ([`LIVE_SETTLING`]).
    Blocked(String),
}

impl From<&LiveOff> for LiveLightsOff {
    fn from(o: &LiveOff) -> Self {
        match o {
            LiveOff::Blocked(reason) => Self::Blocked { reason: reason.clone() },
        }
    }
}

/// Live lights on the keyboard: frames only (RAM, any effect mode), so
/// nothing is switched before a stream or put back after it.
#[derive(Debug, Clone)]
enum Live {
    /// No frames go to the keyboard.
    Idle,
    /// A stream's frames go to the keyboard.
    Streaming,
    /// A stream runs, but its frames are held back.
    Off { why: LiveOff },
}

/// The last full read.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Read {
    NotYet,
    /// Finished; `sane`: it passed the sanity check.
    Done {
        sane: bool,
    },
    Failed(String),
}

/// Unexpected replies over time.
#[derive(Debug, Default)]
pub(crate) struct ConflictWatch {
    samples: VecDeque<(Instant, u64)>,
    pub(crate) suspected: bool,
}

impl ConflictWatch {
    /// Note the driver's count now; true when the hint changed. The newest
    /// sample from before the window stays as the base: an idle keyboard is
    /// asked something only every minute or so, and the replies another
    /// program caused meanwhile all arrive with that one exchange.
    pub(crate) fn note(&mut self, now: Instant, count: u64) -> bool {
        self.samples.push_back((now, count));
        while self.samples.get(1).is_some_and(|(t, _)| now.duration_since(*t) >= CONFLICT_WINDOW) {
            self.samples.pop_front();
        }
        let first = self.samples.front().map_or(count, |(_, c)| *c);
        let suspected = count.saturating_sub(first) >= CONFLICT_THRESHOLD;
        let changed = suspected != self.suspected;
        self.suspected = suspected;
        changed
    }
}

use crate::keyboard_backups::now_ms;
pub use crate::keyboard_backups::Target as AaTarget;

/// A change of its own settings that is not known to have gone through, on a
/// keyboard without whole ones ([`AaDriver::settings_cut`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CutSettings {
    /// Which one ([`backups::KeptOptions::at_ms`]).
    pub at_ms: u64,
    /// What the keyboard held before it, and what it was to hold.
    pub held: Options,
    pub new: Options,
    /// What is there now is what this change leaves when it is cut off: what
    /// was there before can go back. Else nothing is written over it.
    pub fits: bool,
    /// Its keys, colours and macros are those of the keyboard it was made on.
    pub same: bool,
    change: OptionsChange,
}

/// One "AA" keyboard on its FF68 command channel, as the app drives it.
pub struct AaDriver {
    kb: AaKeyboard<AaPort>,
    target: AaTarget,
    read: Read,
    read_at: Option<Instant>,
    /// Full reads in a row that a reset notice spoilt ([`RESET_READS`]).
    reset_reads: u8,
    /// The backup taken before the first write: its file, or why it failed.
    backup: Option<Result<String, String>>,
    live: Live,
    /// The quiet time after a cut screen upload: nothing is tried before.
    quiet_until: Option<Instant>,
    /// The last full read failed in a way that needs the channel opened
    /// again: the next operation hands it to the actor, which drops the
    /// handle.
    reopen: Option<AaError>,
    conflict: ConflictWatch,
    /// The last errors (Unix ms, text), for the diagnostics report.
    errors: VecDeque<(u64, String)>,
    /// The last full read that failed the sanity check, as saved for the
    /// developer ([`report::reads`]): its file, or why it was not saved.
    kept_read: Option<Result<String, String>>,
    /// Why it wasn't read, for the log.
    failures: Repeats,
    /// When a save of each kind last read back as written (the driver reads
    /// back every one, and fails it otherwise).
    read_back: AaReadBack,
    /// What was last noted as seen on this keyboard ([`backups::seen`]), so
    /// an unchanged keyboard is not noted again.
    seen: Option<String>,
    /// What is on disk about its sixth level ([`backups::sixth`]).
    sixth: Sixth,
    /// Whether the keyboard is wireless, where that is on record of its model
    /// ([`Model::wireless`]).
    wireless: Option<bool>,
}

impl AaDriver {
    /// The driver for `model` on `port`; nothing is sent yet ([`Self::connect`]).
    pub fn new(port: AaPort, model: &Model, target: AaTarget) -> Result<Self, String> {
        let layout = AaLayout::from_model(model).map_err(|e| e.to_string())?;
        let mut conflict = ConflictWatch::default();
        conflict.note(Instant::now(), 0);
        let mut kb = AaKeyboard::new(port, layout, target.usb);
        // The app's tests do not wait for the simulated keyboard to settle.
        #[cfg(test)]
        kb.set_settle(Duration::ZERO);
        let dir = target.data_dir.as_deref().map(backups::dir);
        let sixth = dir.as_deref().map(|dir| backups::sixth(dir, target.usb)).unwrap_or_default();
        kb.set_sixth(sixth);
        if dir.as_deref().is_some_and(|dir| backups::stops_at_magnetic(dir, target.usb)) {
            kb.leave_magnetic_out();
        }
        kb.set_light_answers(dir.map(|dir| backups::light_answers(&dir, target.usb)).unwrap_or_default());
        Ok(Self {
            kb,
            target,
            read: Read::NotYet,
            read_at: None,
            reset_reads: 0,
            backup: None,
            live: Live::Idle,
            quiet_until: None,
            reopen: None,
            conflict,
            errors: VecDeque::new(),
            kept_read: None,
            failures: Repeats::default(),
            read_back: AaReadBack::default(),
            seen: None,
            sixth,
            wireless: model.wireless(),
        })
    }

    /// The driver itself (tests: a shorter cooldown).
    #[cfg(test)]
    pub fn keyboard_mut(&mut self) -> &mut AaKeyboard<AaPort> {
        &mut self.kb
    }

    pub fn record_id(&self) -> &str {
        &self.target.record_id
    }

    /// The app's effect as this keyboard holds it, when `read` can be it
    /// ([`AaKeyboard::recognised`]).
    pub fn recognised(&self, app: AaEffect, read: &AaEffect) -> Option<AaEffect> {
        self.kb.recognised(app, read)
    }

    /// `snap` for a backup, with what the app's effect tells of it.
    fn for_backup(&self, snap: &AaSnapshot, app: Option<AaEffect>) -> AaSnapshot {
        with_app_effect(snap, app.zip(snap.effect()).and_then(|(app, read)| self.kb.recognised(app, &read)))
    }

    /// The effect the keyboard holds, from the last read or write.
    pub fn effect_now(&self) -> Option<EffectRead> {
        self.kb.current_effect()
    }

    // ------------------------------------------------------------ connect

    /// Read everything (device information first) and run the sanity check;
    /// a sane keyboard gets its backup (with the colour and mode
    /// `app_effect` tells, if the keyboard's do not). Nothing is written
    /// here.
    pub fn connect(&mut self, app_effect: Option<AaEffect>) {
        self.read_at = Some(Instant::now());
        let left_out = self.kb.magnetic_watch().state == MagneticState::LeftOut;
        let result = self.kb.read_all();
        self.after_io();
        if !left_out && self.kb.magnetic_watch().state == MagneticState::LeftOut {
            self.note_stops_at_magnetic();
        }
        match result {
            // Read again once the keyboard is past its reset; until then it
            // is as before the read, with nothing written.
            Ok(_) if self.kb.reset_while_reading() && self.reset_reads + 1 < RESET_READS => {
                self.reset_reads += 1;
                let wait = self.kb.settling().unwrap_or_default();
                tracing::info!(
                    reads = self.reset_reads,
                    wait_ms = wait.as_millis() as u64,
                    "the keyboard reported a reset while it was read; reading it again"
                );
                self.read = Read::NotYet;
                self.read_at = None;
                self.quiet_until = Some(Instant::now() + wait);
            }
            Ok(snap) => {
                self.reset_reads = 0;
                if self.kb.fn_factory_blank() {
                    let before = self.fn_before(&snap);
                    self.kb.set_fn_before(before);
                    let closed = self.kb.lacks(Section::FnLayer);
                    tracing::info!(closed, "the keyboard says nothing of its Fn layer's factory functions");
                }
                let sane = self.kb.is_sane();
                self.read = Read::Done { sane };
                self.forget_landed_options(&snap);
                if sane {
                    tracing::info!(record = %self.target.record_id, "\"AA\" keyboard read; writes allowed");
                    self.ensure_backup(&snap, app_effect);
                } else {
                    let why = self.kb.sanity_reasons();
                    self.kept_read = self
                        .target
                        .data_dir
                        .as_deref()
                        .map(|dir| report::reads::keep(dir, &self.target, &snap, &why).map_err(|e| e.to_string()));
                    let kept = match &self.kept_read {
                        Some(Ok(file)) => file.clone(),
                        Some(Err(e)) => format!("not saved: {e}"),
                        None => "not saved: no data folder".into(),
                    };
                    let summary = crate::diagnostics::summarize_reasons(&why).join("; ");
                    tracing::warn!(
                        reasons = why.len(),
                        why = %crate::diagnostics::cut(&summary, 1_000),
                        read = %kept,
                        "\"AA\" keyboard read; read-only"
                    );
                }
            }
            // The quiet time after a cut upload: nothing was sent, nothing
            // changes; read again once it is over.
            Err(AaError::UploadInterrupted { wait_ms }) => {
                tracing::debug!(wait_ms, "full read waits for the quiet time after a cut upload");
                self.read_at = None;
                self.quiet_until = Some(Instant::now() + Duration::from_millis(wait_ms));
            }
            Err(e) => {
                if let Some(more) = self.failures.say(&e.to_string(), Instant::now()) {
                    tracing::warn!(more, "\"AA\" keyboard not read: {e}");
                }
                self.note_error(&e.to_string());
                self.read = Read::Failed(e.to_string());
                if e.needs_reopen() {
                    self.reopen = Some(e);
                }
            }
        }
    }

    /// The last full read failed in a way that needs the channel opened
    /// again ([`AaError::needs_reopen`]): the error, once.
    pub fn take_reopen(&mut self) -> Option<AaError> {
        self.reopen.take()
    }

    /// [`Self::take_reopen`] as the error that makes the actor drop the
    /// handle.
    fn reopen_needed(&mut self) -> Result<(), Error> {
        match self.reopen.take() {
            Some(e) => Err(Error::Aa(e)),
            None => Ok(()),
        }
    }

    /// Nothing reaches the keyboard now (the quiet time after a cut upload).
    fn quiet(&self, now: Instant) -> bool {
        self.quiet_until.is_some_and(|t| now < t)
    }

    /// The quiet time after a cut upload runs: every command is refused
    /// on purpose (no failure).
    pub fn in_quiet_time(&self) -> bool {
        self.quiet(Instant::now())
    }

    /// Read again when a read did not finish or something since closed the
    /// gate (a reset, an unfinished write, a write that did not read back);
    /// not when the keyboard's own data failed the check (that needs a
    /// reconnect). `background`: at most every [`REREAD_EVERY`].
    fn reread_if_stale(&mut self, background: bool, app_effect: impl FnOnce() -> Option<AaEffect>) {
        if !self.stale() {
            return;
        }
        let due = !background || self.read_at.is_none_or(|t| t.elapsed() >= REREAD_EVERY);
        if due && !self.quiet(Instant::now()) {
            // One that doesn't answer is tried every half minute.
            if matches!(self.read, Read::Failed(_)) {
                tracing::debug!("\"AA\" keyboard read again");
            } else {
                tracing::info!("\"AA\" keyboard read again");
            }
            self.connect(app_effect());
        }
    }

    /// Writes are closed for a reason a new full read may clear: a read
    /// that did not finish, or a reset or an unfinished write since a read
    /// that passed.
    fn stale(&self) -> bool {
        if self.kb.is_sane() {
            return false;
        }
        match &self.read {
            Read::NotYet | Read::Failed(_) => true,
            Read::Done { sane } => *sane,
        }
    }

    /// Why nothing is written now, if so.
    pub fn read_only(&self) -> Option<ReadOnly> {
        if !self.kb.is_sane() {
            let mut why = Vec::new();
            if let Read::Failed(e) = &self.read {
                why.push(e.clone());
            }
            why.extend(self.kb.sanity_reasons());
            return Some(ReadOnly::NotSane(why));
        }
        match &self.backup {
            Some(Ok(_)) => None,
            Some(Err(e)) => Some(ReadOnly::NoBackup(e.clone())),
            None => Some(ReadOnly::NoBackup("not saved yet".into())),
        }
    }

    /// Which parts of its answers ([`kb_core::aa::PARTS`]) keep it read-only.
    /// None when the read didn't finish: then it didn't answer.
    pub fn odd_parts(&self) -> BTreeSet<&'static str> {
        let odd = self.kb.snapshot().filter(|_| matches!(self.read, Read::Done { sane: false }));
        odd.map(|s| kb_core::aa::closing_reasons(s, self.target.usb))
            .unwrap_or_default()
            .iter()
            .map(|r| r.part())
            .collect()
    }

    fn writable(&mut self) -> Result<(), Error> {
        self.reread_if_stale(false, || None);
        self.reopen_needed()?;
        match self.read_only() {
            Some(r) => Err(Error::Refused(r.to_string())),
            None => Ok(()),
        }
    }

    /// What the Fn layer held before Keymotion first wrote to it, for a
    /// keyboard that says nothing of its factory state. Keymotion never wrote
    /// to the layer (its record has no time): what the first backup of this
    /// firmware holds, or the keyboard now. It did: only a backup from before
    /// its very first connection will do, whatever firmware that was on.
    /// Since then the layer holds keys the user set, and a first backup is
    /// made for each firmware. `None` without one: the layer is left alone.
    ///
    /// Not seen from here: keys set with Keymotion on another computer.
    fn fn_before(&self, snap: &AaSnapshot) -> Option<Vec<u8>> {
        let Some(data) = self.target.data_dir.as_deref() else {
            // Nothing is written without one ([`Self::ensure_backup`]).
            return Some(snap.fn_keymap.0.clone());
        };
        let dir = backups::dir(data);
        let records = crate::settings::load_keymaps(data);
        let written = records.models.get(&self.target.record_id).and_then(|k| k.fn_layer.written_ms);
        let first = match written {
            Some(ms) => backups::first_before(&dir, self.target.usb, ms),
            None => backups::first_of(&dir, self.target.usb),
        };
        match first {
            None if written.is_some() => None,
            None => Some(snap.fn_keymap.0.clone()),
            Some(file) => match backups::load(&dir, &file) {
                Ok(b) => Some(b.snapshot.fn_keymap.0),
                Err(e) => {
                    tracing::warn!(%file, "the first backup's Fn layer not read: {e}");
                    None
                }
            },
        }
    }

    /// The backup of the keyboard as it was before Keymotion wrote anything:
    /// saved once per keyboard model and firmware (USB product id and
    /// version). Those ids are all a keyboard tells about itself, so a
    /// second keyboard of the same model, or one changed in another program
    /// since, is told apart by what it holds: when it holds other keys,
    /// colours or macros than Keymotion last saw on that model
    /// ([`backups::seen`]), it is backed up again (`Reason::Changed`) before
    /// anything is written over it.
    fn ensure_backup(&mut self, snap: &AaSnapshot, app_effect: Option<AaEffect>) {
        let Some(dir) = self.target.data_dir.as_deref().map(backups::dir) else {
            self.backup = Some(Err("the app has no data folder".into()));
            return;
        };
        let usb = self.target.usb;
        let now = backups::fingerprint(snap);
        let first = match &self.backup {
            Some(Ok(file)) => Some(file.clone()),
            _ => backups::first_of(&dir, usb),
        };
        let reason = match (&first, backups::seen(&dir, usb)) {
            (None, _) => Some(backups::Reason::FirstConnect),
            (Some(_), Some(seen)) if seen != now => Some(backups::Reason::Changed),
            // The same as last time.
            (Some(_), Some(_)) => None,
            // A backup but nothing seen: from before Keymotion noted what it
            // saw (1.3.x), or the note was not saved. The newest backup is
            // the last the keyboard is known to have held; holding anything
            // else, it is backed up again first.
            (Some(_), None) => match backups::newest_of(&dir, usb) {
                Some(b) if backups::fingerprint(&b.snapshot) == now => None,
                _ => Some(backups::Reason::Changed),
            },
        };
        let Some(reason) = reason else {
            self.backup = first.map(Ok);
            self.note_seen_as(&dir, &now);
            return;
        };
        let snapshot = self.for_backup(snap, app_effect);
        let backup = backups::KeyboardBackup::new(&self.target, reason, snapshot);
        let saved = backups::save(&dir, &backup);
        match &saved {
            Ok(file) if reason == backups::Reason::Changed => {
                tracing::info!(%file, "keyboard holds what Keymotion had not seen; backed up before writing");
            }
            Ok(file) => tracing::info!(%file, "keyboard backed up before the first write"),
            Err(e) => tracing::error!("keyboard backup not saved; writes refused: {e}"),
        }
        self.backup = Some(match saved {
            Ok(file) => {
                let keep = [file.as_str()];
                backups::prune(&dir, usb, &keep);
                self.note_seen_as(&dir, &now);
                // The first backup stays the one a restore offers first.
                Ok(first.unwrap_or(file))
            }
            Err(e) => Err(e.to_string()),
        });
    }

    /// The keyboard stopped when it was asked for its magnetic settings: not
    /// asked again by this version of the app, or it would never open.
    fn note_stops_at_magnetic(&mut self) {
        let Some(dir) = self.target.data_dir.as_deref().map(backups::dir) else { return };
        if let Err(e) = backups::note_stops_at_magnetic(&dir, self.target.usb) {
            tracing::warn!("not noted that the keyboard stops at its magnetic settings: {e}");
        }
    }

    /// Keep what the last write told about the keyboard's sixth level.
    fn note_sixth(&mut self) {
        let now = self.kb.sixth();
        let Some(dir) = self.target.data_dir.as_deref().map(backups::dir).filter(|_| now != self.sixth) else { return };
        match backups::note_sixth(&dir, self.target.usb, now) {
            Ok(()) => self.sixth = now,
            Err(e) => tracing::warn!("the keyboard's highest level not noted: {e}"),
        }
    }

    /// Whether the last save of a light waits for its owner's word
    /// ([`AaKeyboard::odd_light`]).
    pub fn odd_light(&self) -> bool {
        self.kb.odd_light().is_some()
    }

    /// Whether the last save of a light counts by its owner's word alone
    /// ([`AaKeyboard::by_owners_word`]): no proof that it reads back.
    pub fn by_owners_word(&self) -> bool {
        self.kb.by_owners_word()
    }

    /// The owner looked at the light the keyboard answered otherwise to.
    /// "As wanted": it is saved, and the same answer isn't asked about again
    /// on this keyboard and firmware. Nothing is sent to the keyboard.
    pub fn light_answer(&mut self, right: bool, per_key: bool) -> Result<(), Error> {
        if !right {
            tracing::info!("the light is not as wanted, says its owner");
            self.kb.light_is_wrong();
            return Ok(());
        }
        let r = self.kb.light_is_right();
        self.check(r)?;
        tracing::info!(answers = %answers_line(self.kb.light_answers()), "the light is as wanted, says its owner");
        if let Some(dir) = self.target.data_dir.as_deref().map(backups::dir) {
            if let Err(e) = backups::note_light_answers(&dir, self.target.usb, self.kb.light_answers()) {
                tracing::warn!("the owner's answer about the light was not kept: {e}");
            }
        }
        // It didn't read back as written: `read_back` stays as it was.
        if per_key {
            self.note_seen();
        }
        Ok(())
    }

    /// Remember what the keyboard holds now as what Keymotion last saw on
    /// this model ([`backups::seen`]); after every write of keys, colours or
    /// macros, so the next connection compares with that.
    fn note_seen(&mut self) {
        let Some(dir) = self.target.data_dir.as_deref().map(backups::dir) else { return };
        let Some(now) = self.kb.snapshot().map(backups::fingerprint) else { return };
        self.note_seen_as(&dir, &now);
    }

    fn note_seen_as(&mut self, dir: &Path, fingerprint: &str) {
        if self.seen.as_deref() == Some(fingerprint) {
            return;
        }
        match backups::note_seen(dir, self.target.usb, fingerprint) {
            Ok(()) => self.seen = Some(fingerprint.to_string()),
            Err(e) => tracing::warn!("what the keyboard holds was not noted: {e}"),
        }
    }

    // ------------------------------------------------------------ background

    /// When [`Self::run_due`] has something to do: read the keyboard again
    /// when a read did not finish or something since closed the gate.
    pub fn next_due(&self) -> Option<Instant> {
        if !self.stale() {
            return None;
        }
        let reread = self.read_at.map_or(Instant::now(), |t| t + REREAD_EVERY);
        Some(self.quiet_until.map_or(reread, |q| reread.max(q)))
    }

    /// Do what is due ([`Self::next_due`]); `app_effect` (the app's
    /// lighting record) fills in a backup the read takes.
    pub fn run_due(&mut self, app_effect: &dyn Fn() -> Option<AaEffect>) -> Result<(), Error> {
        self.reread_if_stale(true, app_effect);
        self.reopen_needed()
    }

    /// The keyboard's USB ids, as opened.
    pub fn usb(&self) -> UsbIdentity {
        self.target.usb
    }

    // ------------------------------------------------------------ live lights

    /// A stream starts: nothing to switch on firmware 769.
    pub fn live_starting(&mut self) {
        if matches!(self.live, Live::Idle) {
            self.live = Live::Streaming;
        }
    }

    /// See [`AaKeyboard::writes_sent`].
    pub fn pages_sent(&self) -> u64 {
        self.kb.writes_sent()
    }

    /// One frame (RAM only, any effect mode). Held back, with no error,
    /// while the keyboard ignores writes (the UI says so), in the quiet time
    /// after a cut upload, and while its device information is unknown (a
    /// silent keyboard is not asked with every frame: the background read
    /// asks at its own pace, as for the mirror). Whether it went out.
    pub fn live_frame(&mut self, frame: Vec<(u8, Rgb)>) -> Result<bool, Error> {
        if self.quiet(Instant::now()) {
            return Ok(false);
        }
        self.reopen_needed()?;
        if self.kb.info().is_none() {
            return Ok(false);
        }
        let r = self.kb.realtime_frame(frame);
        self.after_io();
        match r {
            Ok(()) => {
                self.live = Live::Streaming;
                Ok(true)
            }
            Err(AaError::Settling { .. }) => {
                self.live_off(LiveOff::Blocked(LIVE_SETTLING.into()));
                Ok(false)
            }
            Err(AaError::UploadInterrupted { wait_ms }) => {
                self.quiet_until = Some(Instant::now() + Duration::from_millis(wait_ms));
                Ok(false)
            }
            r => self.check(r).map(|()| false),
        }
    }

    /// The stream ended: the keyboard shows its own effect again by itself.
    pub fn live_stopped(&mut self) {
        self.live = Live::Idle;
    }

    fn live_off(&mut self, why: LiveOff) {
        let same = matches!(&self.live, Live::Off { why: w } if *w == why);
        if !same {
            tracing::info!(?why, "live lights held back on this keyboard");
        }
        self.live = Live::Off { why };
    }

    // ------------------------------------------------------------ writes

    /// Store the app's effect (levels mapped to 1–5). **Writes flash.**
    pub fn apply_effect(&mut self, s: &EffectSettings) -> Result<(), Error> {
        self.writable()?;
        let r = self.kb.apply_effect(s);
        self.note_sixth();
        self.after_io();
        self.check(r)?;
        if !self.by_owners_word() {
            self.read_back.effect = Some(now_ms());
        }
        Ok(())
    }

    /// Store per-key colours, then switch to per-key mode. **Writes flash.**
    pub fn apply_per_key(&mut self, colors: Vec<(u8, Rgb)>, brightness: u8) -> Result<(), Error> {
        self.writable()?;
        let r = self.kb.apply_per_key(colors, brightness);
        self.note_sixth();
        self.after_io();
        self.check(r)?;
        if !self.by_owners_word() {
            self.read_back.per_key = Some(now_ms());
        }
        self.note_seen();
        Ok(())
    }

    /// Make one layer what `map` says (keys not in it: their default), by
    /// changing only the keys that differ from a fresh read. **Writes
    /// flash** (nothing when nothing differs).
    pub fn apply_keymap(&mut self, layer: Layer, map: &LayerMap) -> Result<(), Error> {
        self.apply_keymap_from(layer, map, None).map(|_| ())
    }

    /// [`Self::apply_keymap`], never over a key set in another program or
    /// one of the keyboard's own functions ([`slot_view`]): those keep what
    /// they hold, and how many keys `map` asked to change that way is the
    /// answer. `base`: the [`AaContents::keys_source`] the change was made
    /// against (the Key mapping page's); when the fresh read differs (the
    /// keys changed in another program meanwhile), nothing is written and
    /// the snapshot, now as read, tells the records. **Writes flash.**
    ///
    /// A keyboard that doesn't report its Fn layer keeps it: nothing is
    /// sent. Every key asked for there counts as kept; the page's own save
    /// (`base` given) is refused, since it would say "saved".
    pub fn apply_keymap_from(&mut self, layer: Layer, map: &LayerMap, base: Option<&str>) -> Result<usize, Error> {
        self.writable()?;
        let fn_closed = self.kb.lacks(Section::FnLayer);
        if layer == Layer::Fn && fn_closed {
            if base.is_some() && !map.is_empty() {
                let has = self.kb.ensure_has(Section::FnLayer);
                self.check(has)?;
            }
            return Ok(map.len());
        }
        if base.is_some() && !fn_closed {
            // The source covers both layers: the other one is read fresh too,
            // so a change made elsewhere on it refuses this save before
            // anything is written (a save of both layers starts with this
            // one).
            let other = match layer {
                Layer::Base => Layer::Fn,
                Layer::Fn => Layer::Base,
            };
            let read = self.kb.read_keymap(other);
            self.after_io();
            self.check(read)?;
        }
        let changes = self.keymap_changes(layer, map);
        self.after_io();
        let (changes, kept) = self.check(changes)?;
        if base.is_some_and(|b| self.keys_source().as_deref() != Some(b)) {
            tracing::info!(?layer, "keys changed on the keyboard since the page read them; nothing written");
            return Err(Error::Refused(ERR_KEYS_CHANGED.into()));
        }
        // A layer a write that stopped part-way left partly erased is
        // written even when the records ask for nothing new: the driver
        // gives every erased slot its factory entry back (the Fn key and
        // the knob too, which no change names).
        if changes.is_empty() && !self.layer_erased(layer) {
            tracing::debug!(?layer, kept, "keymap layer already as asked; nothing written");
            // The fresh read just showed it holds what was asked.
            self.read_back.keymap = Some(now_ms());
            return Ok(kept);
        }
        tracing::debug!(?layer, keys = changes.len(), kept, "keymap keys to change");
        let r = self.kb.apply_keymap(layer, changes);
        self.after_io();
        self.check(r)?;
        self.read_back.keymap = Some(now_ms());
        self.note_seen();
        Ok(kept)
    }

    /// Whether `layer`, as last read, holds erased slots ([`aa_keymap::ERASED`]).
    fn layer_erased(&self, layer: Layer) -> bool {
        self.kb.snapshot().is_some_and(|s| {
            let t = match layer {
                Layer::Base => &s.keymap.0,
                Layer::Fn => &s.fn_keymap.0,
            };
            t.len() == aa_keymap::LEN
                && (0..aa_keymap::SLOTS as u8).any(|i| aa_keymap::entry(t, i) == aa_keymap::ERASED)
        })
    }

    /// The keys of `layer` whose entry differs from what `map` asks for, and
    /// how many keys asked for something are kept as they are instead: set
    /// in another program, one of the keyboard's own functions, or a key
    /// whose factory function is one of those, which never comes back. The
    /// Fn key is never among the changes (it is never reassigned).
    fn keymap_changes(&mut self, layer: Layer, map: &LayerMap) -> kb_core::aa::Result<(Vec<(u8, KeyAction)>, usize)> {
        let current = self.kb.read_keymap(layer)?;
        let layout = self.kb.layout().clone();
        let factory: HashMap<u8, [u8; 4]> = match layer {
            Layer::Base => {
                layout.keys().iter().map(|k| (k.led, aa_keymap::entry(layout.factory_base(), k.aa))).collect()
            }
            Layer::Fn => {
                let table = self.kb.factory_table(Layer::Fn)?;
                layout.keys().iter().map(|k| (k.led, aa_keymap::entry(&table, k.aa))).collect()
            }
        };
        let stands_in = layer == Layer::Fn && self.kb.fn_factory_blank();
        let fn_led = layout.fn_slot().and_then(|s| layout.led(s));
        let mut changes = Vec::new();
        let mut kept = 0;
        for (led, now) in current {
            if Some(led) == fn_led {
                continue;
            }
            let (Ok(now), Some(f)) = (now.bytes(), factory.get(&led).copied()) else { continue };
            let want = map.get(&led).copied().unwrap_or(KeyAction::Default);
            let view = slot_view(now, f, stands_in);
            let same = match (&view, want) {
                (SlotView::Default, KeyAction::Default) => true,
                // As the page shows zeros on such a keyboard: left as they are.
                (SlotView::Action(KeyAction::Disabled), KeyAction::Disabled) => true,
                // A default is written as zeros, which such a key holds: it
                // still gets its function back by name.
                (SlotView::Action(_), KeyAction::Default) => false,
                (SlotView::Action(_), w) => aa_keymap::encode(w).ok() == Some(now),
                _ => false,
            };
            if same {
                continue;
            }
            // Never written over: set in another program, the keyboard's own
            // function, or the factory function of a key that holds another
            // action now (a firmware function is never brought back). An
            // erased slot is always written: its factory entry, or what the
            // records ask.
            let never = matches!(view, SlotView::Fixed | SlotView::Builtin)
                || (want == KeyAction::Default && aa_keymap::is_func(f) && view != SlotView::Erased);
            if never {
                if map.contains_key(&led) || want == KeyAction::Default && matches!(view, SlotView::Action(_)) {
                    kept += 1;
                }
                continue;
            }
            changes.push((led, want));
        }
        // Keys this keyboard does not have: the driver refuses them.
        changes.extend(map.iter().filter(|(led, _)| layout.aa(**led).is_none()).map(|(l, a)| (*l, *a)));
        Ok((changes, kept))
    }

    /// Replace every macro with `slots` (an empty one is none), except a
    /// macro the keyboard holds that the app's steps cannot express: where
    /// the app leaves its slot empty, it stays as it is (the Macros page
    /// shows it as kept). **Writes flash.**
    pub fn write_macros(&mut self, slots: &[Vec<MacroStep>]) -> Result<(), Error> {
        self.write_macros_from(slots, None)
    }

    /// [`Self::write_macros`]: a macro made in another program is never
    /// replaced (a slot that asks to is refused, nothing written). `base`:
    /// the [`AaContents::macros_source`] the change was made against; when
    /// the fresh read differs, nothing is written. **Writes flash.**
    pub fn write_macros_from(&mut self, slots: &[Vec<MacroStep>], base: Option<&str>) -> Result<(), Error> {
        self.writable()?;
        // Not even asked: a question it leaves unanswered would close the
        // whole keyboard.
        let has = self.kb.ensure_has(Section::Macros);
        self.check(has)?;
        let fresh = self.kb.read_macros();
        self.after_io();
        let fresh = self.check(fresh)?;
        if base.is_some_and(|b| self.macros_source().as_deref() != Some(b)) {
            tracing::info!("macros changed on the keyboard since the page read them; nothing written");
            return Err(Error::Refused(ERR_MACROS_CHANGED.into()));
        }
        let made_elsewhere = |m: &Vec<AaMacroEntry>| !m.is_empty() && lossless_steps(m).is_none();
        if let Some(i) = (0..slots.len()).find(|&i| !slots[i].is_empty() && fresh.get(i).is_some_and(made_elsewhere)) {
            return Err(Error::Refused(macro_elsewhere(i)));
        }
        let len = slots.len().max(fresh.iter().rposition(|m| !m.is_empty()).map_or(0, |i| i + 1));
        let mut entries: Vec<Vec<AaMacroEntry>> = Vec::with_capacity(len);
        for i in 0..len {
            let wanted = slots.get(i).filter(|s| !s.is_empty());
            let e = match (wanted, fresh.get(i)) {
                (Some(steps), _) => self.check(aa_macros::from_steps(steps).map_err(AaError::from))?,
                (None, Some(kept)) if made_elsewhere(kept) => kept.clone(),
                _ => Vec::new(),
            };
            entries.push(e);
        }
        while entries.last().is_some_and(Vec::is_empty) {
            entries.pop();
        }
        let r = self.kb.write_macro_entries(&entries);
        self.after_io();
        self.check(r)?;
        self.read_back.macros = Some(now_ms());
        self.note_seen();
        Ok(())
    }

    fn read_contents(&mut self) -> kb_core::aa::Result<()> {
        self.kb.read_keymap(Layer::Base)?;
        if !self.kb.lacks(Section::FnLayer) {
            self.kb.read_keymap(Layer::Fn)?;
        }
        if !self.kb.lacks(Section::Macros) {
            self.kb.read_macros()?;
        }
        Ok(())
    }

    /// Read both keymap layers and the macros again, so what the records
    /// show is what the keyboard holds now, also after a change made in
    /// another program meanwhile (the per-app profiles keep a copy to go
    /// back to: plan D4). Reads only.
    pub fn reread_contents(&mut self) -> Result<(), Error> {
        let r = self.read_contents();
        self.after_io();
        self.check(r)
    }

    /// [`AaContents::keys_source`] of the last read (writes and fresh reads
    /// update it).
    pub fn keys_source(&self) -> Option<String> {
        // Nothing of a closed Fn layer is in the records, so a read that has
        // it is another source, whatever the layer holds.
        self.kb.snapshot().map(|s| match self.kb.lacks(Section::FnLayer) {
            true => source(&[&s.keymap.0]),
            false => source(&[&s.keymap.0, &s.fn_keymap.0]),
        })
    }

    /// [`AaContents::macros_source`] of the last read.
    pub fn macros_source(&self) -> Option<String> {
        self.kb.snapshot().map(|s| {
            let blocks: Vec<u8> = s.macro_blocks.iter().flat_map(|b| b.bytes.0.iter().copied()).collect();
            source(&[&s.macro_table.0, &blocks])
        })
    }

    /// What the keyboard holds in its keymap layers and macros, as the
    /// app's records keep them, from the last read (writes update it). On
    /// this family the keyboard, not the app's record, is the source of
    /// truth: the Key mapping and Macros pages start from this. `None`
    /// before a read that passed the sanity check.
    pub fn contents(&self) -> Option<AaContents> {
        if !self.kb.is_sane() {
            return None;
        }
        let s = self.kb.snapshot()?;
        let layout = self.kb.layout();
        if s.keymap.0.len() != aa_keymap::LEN {
            return None;
        }
        let layer = |table: &[u8], factory: &[u8], stands_in: bool| {
            let mut out = LayerContents::default();
            for k in layout.keys() {
                if layout.is_protected(k.aa) {
                    continue;
                }
                let (now, f) = (aa_keymap::entry(table, k.aa), aa_keymap::entry(factory, k.aa));
                // As 1.4.2 saw it, with no factory function to compare it with.
                if let (true, SlotView::Action(a)) = (stands_in, slot_view(f, [0; 4], false)) {
                    out.factory.insert(k.led, a);
                }
                match slot_view(now, f, stands_in) {
                    // Erased: the next save gives it its factory entry back,
                    // so the records see that.
                    SlotView::Erased if aa_keymap::is_func(f) => out.builtin.push(k.led),
                    SlotView::Default | SlotView::Erased => {}
                    SlotView::Action(a) => {
                        out.actions.insert(k.led, a);
                        // Its factory function is a firmware function, which
                        // never comes back: no write gives it its default.
                        if aa_keymap::is_func(f) {
                            out.pinned.push(k.led);
                        }
                    }
                    SlotView::Builtin => out.builtin.push(k.led),
                    SlotView::Fixed => out.fixed.push(k.led),
                }
            }
            out
        };
        let macros = s
            .macros()
            .into_iter()
            .map(|e| match (e.is_empty(), lossless_steps(&e)) {
                (true, _) => MacroContents::Empty,
                (false, Some(steps)) => MacroContents::Steps(steps),
                (false, None) => MacroContents::Fixed(e.len()),
            })
            .collect();
        let (keys_source, macros_source) = (self.keys_source()?, self.macros_source()?);
        Some(AaContents {
            base: layer(&s.keymap.0, layout.factory_base(), false),
            // Without its factory state nothing tells a key's own function
            // from one set by the user: the records hold nothing of it.
            fn_layer: match self.kb.factory_fn().filter(|_| !self.kb.lacks(Section::FnLayer)) {
                Some(factory) => layer(&s.fn_keymap.0, factory, self.kb.fn_factory_blank()),
                None => LayerContents::default(),
            },
            macros,
            fingerprint: format!("{keys_source}:{macros_source}"),
            keys_source,
            macros_source,
        })
    }

    /// Set the keyboard clock.
    pub fn set_clock(&mut self, t: &ClockTime) -> Result<(), Error> {
        self.writable()?;
        let r = self.kb.set_clock(t);
        self.after_io();
        self.check(r)
    }

    /// Its own settings, the sleep time and the key response time, as it
    /// held them at the last read, and whether it has a sleep time to speak
    /// of (it is wireless). `None` where its maker's driver offers none, and
    /// where what it holds is not known to this project.
    pub fn settings(&self) -> Option<(Options, bool)> {
        let usb = self.target.usb;
        if !self.kb.layout().options(usb.vid, usb.pid) {
            return None;
        }
        let held = Options::decode(&self.kb.snapshot()?.options.0).ok()?;
        Some((held, self.sleeps()))
    }

    /// [`Self::settings`], read now.
    pub fn read_settings(&mut self) -> Result<(Options, bool), Error> {
        let r = self.kb.read_options();
        self.after_io();
        self.check(r)?;
        self.settings().ok_or_else(|| Error::Refused("this keyboard has no settings to change".into()))
    }

    /// Change them as `pick` says ([`AaKeyboard::write_options`]), if the
    /// keyboard still holds `from`; `going` is called right before the write
    /// goes. The whole block it replaces is on disk first
    /// ([`backups::keep_options`]; no record, no write) and stays there until
    /// the keyboard is known to hold a whole one again. **Writes flash**
    /// (nothing when nothing differs).
    pub fn write_settings(&mut self, from: Options, pick: OptionsPick, going: impl FnOnce()) -> Result<(), Error> {
        self.writable()?;
        let plan = self.kb.plan_options(pick);
        self.after_io();
        let Some(change) = self.check(plan)? else {
            self.read_back.settings = Some(now_ms());
            return Ok(());
        };
        if Options::decode(&change.old).ok() != Some(from) {
            return Err(Error::Refused("the keyboard's settings changed meanwhile, so nothing was written".into()));
        }
        let dir = self.target.data_dir.as_deref().map(backups::dir);
        let snapshot = self.kb.snapshot();
        let kept = dir.as_deref().zip(snapshot).ok_or_else(|| std::io::Error::other("the app has no data folder"));
        let kept = kept.and_then(|(dir, snap)| backups::keep_options(dir, self.target.usb, snap, &change));
        let kept = kept.map_err(|e| {
            Error::Refused(format!("the keyboard's settings could not be saved first, so nothing was changed: {e}"))
        })?;
        let mut went = false;
        let r = self.kb.write_options(&change, || {
            went = true;
            going();
        });
        self.after_io();
        // Nothing went, or it is through; or not, and the keyboard says all
        // the same that it holds a whole block. One whose channel failed
        // can't say.
        let whole = match &r {
            Ok(()) => true,
            Err(e) => !went || (!e.needs_reopen() && self.kb.read_options().is_ok()),
        };
        if let Some(dir) = dir.filter(|_| whole) {
            if let Err(e) = backups::forget_options(&dir, kept) {
                tracing::warn!("the record of a settings write that is through was not removed: {e}");
            }
        }
        self.check(r)?;
        self.read_back.settings = Some(now_ms());
        Ok(())
    }

    /// A write of its own settings whose answer the cable cut off, and that is
    /// on the keyboard all the same: its record has done its work. Only on
    /// one with the same keys, colours and macros: any other keyboard may
    /// hold that block without it.
    fn forget_landed_options(&self, snap: &AaSnapshot) {
        let Some(dir) = self.target.data_dir.as_deref().map(backups::dir) else { return };
        let kept = backups::kept_options(&dir, self.target.usb);
        if kept.is_empty() {
            return;
        }
        let holds = backups::fingerprint(snap);
        for w in kept.iter().filter(|w| w.new == snap.options && w.holds == holds) {
            if let Err(e) = backups::forget_options(&dir, w.at_ms) {
                tracing::warn!("the record of a settings write that is through was not removed: {e}");
            }
        }
    }

    /// A change of its own settings that was cut off and left the keyboard
    /// without a whole block, as kept on disk. Of several, one that leaves
    /// what is there, then one made on a keyboard with the same keys, colours
    /// and macros, then the newest.
    pub fn settings_cut(&self) -> Option<CutSettings> {
        let usb = self.target.usb;
        let snap = self.kb.snapshot().filter(|_| self.kb.layout().options(usb.vid, usb.pid))?;
        if Options::decode(&snap.options.0).is_ok() {
            return None;
        }
        let holds = backups::fingerprint(snap);
        let kept = backups::kept_options(&backups::dir(self.target.data_dir.as_deref()?), usb);
        let cut = kept.iter().filter_map(|w| {
            let change = OptionsChange::kept(&w.old.0, &w.new.0)?;
            let (held, new) = (Options::decode(&change.old).ok()?, Options::decode(&change.new).ok()?);
            let fits = change.cut_off(&snap.options.0);
            Some(CutSettings { at_ms: w.at_ms, held, new, fits, same: w.holds == holds, change })
        });
        // The first of the best, and they come newest first.
        cut.min_by_key(|c| (!c.fits, !c.same))
    }

    /// Whether it has a sleep time to speak of.
    pub fn sleeps(&self) -> bool {
        self.kb.info().is_some_and(|i| self.has_battery(i))
    }

    /// Write back what the keyboard held before the change made `at_ms`
    /// ([`Self::settings_cut`]): over what that change left and nothing else
    /// ([`AaKeyboard::put_options_back`]). The change that is undone.
    /// **Writes flash.**
    pub fn put_settings_back(&mut self, at_ms: u64) -> Result<CutSettings, Error> {
        self.writable()?;
        let r = self.kb.read_options();
        self.after_io();
        let cut = match r {
            Ok(_) => None,
            Err(AaError::Blocked(_)) => self.settings_cut().filter(|c| c.fits && c.at_ms == at_ms),
            Err(e) => return self.check(Err(e)),
        };
        let cut = cut.ok_or_else(|| Error::Refused("the keyboard's settings are not cut off any more".into()))?;
        let r = self.kb.put_options_back(&cut.change);
        self.after_io();
        self.check(r)?;
        if let Some(dir) = self.target.data_dir.as_deref().map(backups::dir) {
            if let Err(e) = backups::forget_options(&dir, at_ms) {
                tracing::warn!("the record of a settings write that was put back was not removed: {e}");
            }
        }
        self.read_back.settings = Some(now_ms());
        Ok(cut)
    }

    /// Upload to the screen over `display` (FF67), `cancel` stopping it
    /// before the next part. **Writes flash**, and may replace the
    /// keyboard's clock page (the caller asked the user; plan K-13).
    pub fn upload_screen(
        &mut self,
        display: &mut AaPort,
        anim: &ScreenAnimation,
        progress: impl FnMut(usize, usize),
        cancel: &AtomicBool,
    ) -> Result<usize, Error> {
        self.writable()?;
        let mut watched = Watched { port: display, failed: false };
        let r = self.kb.upload_screen(&mut watched, anim, progress, cancel);
        self.after_io();
        match r {
            Ok(report) => Ok(report.packets),
            Err(e) => {
                self.noted(&e);
                // The screen channel is dropped after every upload; the
                // command channel (and its cooldown) stays.
                if watched.failed && e.needs_reopen() {
                    Err(Error::AaScreen(e))
                } else {
                    Err(Error::Aa(e))
                }
            }
        }
    }

    /// Write `backup` back (the keyboard's own entries where it cannot be,
    /// listed in the report). The colour of its effect comes from the
    /// backup, else `color`. The state before is backed up first, with the
    /// colour and mode `app_effect` (the app's lighting record) tells, if
    /// the keyboard's do not; old backups are pruned only once something
    /// was written, and never `source` (the file being restored). **Writes
    /// flash.**
    pub fn restore(
        &mut self,
        backup: &AaSnapshot,
        color: Option<EffectColor>,
        app_effect: Option<AaEffect>,
        source: Option<&str>,
    ) -> Result<RestoreReport, Error> {
        self.writable()?;
        // A fresh full read: the gate looks at the keyboard as it is now,
        // and the state before is what gets backed up.
        self.connect(app_effect);
        self.reopen_needed()?;
        if let Some(r) = self.read_only() {
            return Err(Error::Refused(r.to_string()));
        }
        let now = self.kb.snapshot().cloned().ok_or_else(|| Error::Refused(ReadOnly::NotSane(vec![]).to_string()))?;
        let dir = self
            .target
            .data_dir
            .as_deref()
            .map(backups::dir)
            .ok_or_else(|| Error::Refused(ReadOnly::NoBackup("the app has no data folder".into()).to_string()))?;
        let before = backups::KeyboardBackup::new(
            &self.target,
            backups::Reason::BeforeRestore,
            self.for_backup(&now, app_effect),
        );
        let file = backups::save(&dir, &before).map_err(|e| {
            Error::Refused(format!(
                "the keyboard's settings could not be backed up first, so nothing was restored: {e}"
            ))
        })?;
        tracing::info!(%file, "keyboard backed up before a restore");
        let r = self.kb.restore(backup, color);
        self.note_sixth();
        self.after_io();
        let protect: Vec<&str> = source.into_iter().chain([file.as_str()]).collect();
        let report = match r {
            Ok(report) => report,
            Err(e) => {
                match &e {
                    // Stopped part-way: the section it stopped in may be
                    // partly written, so the backup from before stays (and
                    // old ones are pruned, as after any restore).
                    AaError::RestoreIncomplete { .. } => {
                        backups::prune(&dir, self.target.usb, &protect);
                    }
                    // Refused before anything was written: the backup of
                    // the state before is not needed, and nothing else goes.
                    _ => {
                        if let Err(e) = std::fs::remove_file(dir.join(&file)) {
                            tracing::warn!(%file, "unneeded keyboard backup not removed: {e}");
                        }
                    }
                }
                return self.check(Err(e));
            }
        };
        backups::prune(&dir, self.target.usb, &protect);
        if report.effect_mode_guessed {
            tracing::info!("the backup could not tell its effect mode (it read 0); chosen from its per-key table");
        }
        self.read_back.restore = Some(now_ms());
        self.note_seen();
        Ok(report)
    }

    // ------------------------------------------------------------ reads

    /// How long the keyboard still takes no write (just opened or reset:
    /// [`kb_core::aa::SETTLE`]); a write meanwhile waits for it.
    pub fn settling(&self) -> Option<Duration> {
        self.kb.settling()
    }

    /// Whether the mirror may ask now: not while the keyboard left its
    /// device information unanswered (the background read asks again at its
    /// own pace), nor in the quiet time after a cut upload.
    pub fn mirror_ready(&self) -> bool {
        self.kb.info().is_some() && !self.quiet(Instant::now())
    }

    /// The colours the keys show now (`33`), as LED values.
    pub fn mirror_colors(&mut self) -> Result<Vec<(u8, Rgb)>, Error> {
        let r = self.kb.read_live_colors();
        self.after_io();
        self.check(r)
    }

    /// The device information (`10`), as the app shows it.
    pub fn device_info(&mut self) -> Result<DeviceReport, Error> {
        let r = self.kb.device_info();
        self.after_io();
        self.check(r).map(|i| device_report(&i, self.has_battery(&i)))
    }

    /// Whether the battery level in the device information is one: a
    /// keyboard without a battery fills that byte too (an Epomaker HE80
    /// says 16, issue #374). What is on record of the keyboard itself comes
    /// first; only where that is nothing do the numbers it gives decide, as
    /// a keyboard with just a cable can give a wireless one's. And the work
    /// mode has to be the cable's: every wireless keyboard read on its cable
    /// says 0 there (USB ids 8039, 8802 and 8019, and the MK87), the HE80
    /// says 15, which is no connection.
    fn has_battery(&self, i: &DeviceInfo) -> bool {
        i.work_mode == 0 && self.wireless.unwrap_or_else(|| kb_devices::receivers::known(i.manufacturer, i.product))
    }

    // ------------------------------------------------------------ state

    /// Replies to requests this driver did not make: the keyboard's own
    /// notices (a reset, sleep, a status report) are not counted.
    fn stray_replies(&self) -> u64 {
        self.kb.unexpected_reports().saturating_sub(self.kb.notices_reported())
    }

    fn after_io(&mut self) {
        if self.conflict.note(Instant::now(), self.stray_replies()) {
            if self.conflict.suspected {
                tracing::warn!(
                    unexpected = self.stray_replies(),
                    "another program seems to be talking to the keyboard (replies nobody asked for)"
                );
            } else {
                tracing::info!("no more unexpected replies from the keyboard");
            }
        }
    }

    fn note_error(&mut self, e: &str) {
        if self.errors.len() == ERRORS_KEPT {
            self.errors.pop_front();
        }
        self.errors.push_back((now_ms(), e.to_string()));
    }

    /// A driver result as the app's, the error noted. The quiet time after
    /// a cut upload is no error to note (it would push the upload's own out
    /// of the list): it is remembered, and nothing is tried before its end.
    fn check<T>(&mut self, r: kb_core::aa::Result<T>) -> Result<T, Error> {
        r.map_err(|e| {
            self.noted(&e);
            Error::Aa(e)
        })
    }

    fn noted(&mut self, e: &AaError) {
        match e {
            AaError::UploadInterrupted { wait_ms } => {
                self.quiet_until = Some(Instant::now() + Duration::from_millis(*wait_ms));
            }
            e => self.note_error(&e.to_string()),
        }
    }

    /// What the UI shows about this keyboard.
    pub fn status(&self) -> AaStatus {
        let live_lights_off = match &self.live {
            Live::Off { why } => Some(why.into()),
            Live::Idle | Live::Streaming => None,
        };
        AaStatus {
            read_only: self.read_only().as_ref().map(|r| {
                let mut shown = ReadOnlyReason::from(r);
                // What a new read may clear is tried again: one that did not
                // finish (another program holding the keyboard?), or a
                // keyboard that looked right and left something unanswered
                // since. Data that failed the check is worth a report.
                if let ReadOnlyReason::NotSane { read_failed, .. } = &mut shown {
                    *read_failed = self.stale();
                }
                shown
            }),
            live_lights_off,
            fn_layer_closed: self.kb.is_sane() && self.kb.lacks(Section::FnLayer),
            macros_closed: self.kb.is_sane() && self.kb.snapshot().is_some_and(|s| s.strange(Section::Macros)),
            other_program_suspected: self.conflict.suspected,
            backup: self.backup.as_ref().and_then(|b| b.as_ref().ok().cloned()),
            effect_color_known: self.kb.current_effect().is_some_and(|e| e.color_known),
            below_top: self.kb.is_sane() && self.kb.below_top(),
            painted_elsewhere: false,
            read_back: self.read_back,
        }
    }

    /// The diagnostics report's section about this keyboard (`report`):
    /// each section of the last full read in a line (the device
    /// information, the options and the effect whole), why writes are
    /// refused, grouped, the counters, a hex excerpt of each table the
    /// sanity check found fault with and the last errors. Never macro
    /// contents; keymaps only by their entry pages unless one failed. The
    /// most useful lines come first: the report cuts from the end.
    pub fn diagnostics(&self) -> Vec<String> {
        use crate::diagnostics::{cut, summarize_reasons};
        const LINE: usize = 300;
        let mut out = vec![format!(
            "{} on USB {:04X}, firmware {}",
            self.target.record_id,
            self.target.usb.pid,
            kb_devices::firmware_text(self.target.usb.release)
        )];
        // The test guide's shared text says so at its top (aaGuideRules.ts).
        if crate::simulated() {
            out.push("simulated keyboard (a development build with KEYMOTION_SIM), not a real one".into());
        }
        match self.kb.snapshot() {
            Some(s) => {
                out.extend(report::section_lines(s));
                if self.kb.layout().magnetic() {
                    out.push(report::magnetic_line(s, self.kb.magnetic_watch()));
                }
            }
            None => match self.kb.info() {
                Some(i) => out.push(format!("device information only: {i:?}")),
                None => out.push("nothing read".into()),
            },
        }
        // For a keyboard left without a whole one: what it held.
        let dir = self.target.data_dir.as_deref().map(backups::dir);
        for w in dir.map(|dir| backups::kept_options(&dir, self.target.usb)).unwrap_or_default() {
            let (old, new) = (&w.old.0, &w.new.0);
            out.push(format!("settings write at {} not known to be through: {old:02X?} to {new:02X?}", w.at_ms));
        }
        let read_only = self.read_only();
        let why: &[String] = match &read_only {
            Some(ReadOnly::NotSane(why)) => why,
            _ => &[],
        };
        let reasons = match why.len() {
            0 => String::new(),
            1 => " (1 reason)".into(),
            n => format!(" ({n} reasons)"),
        };
        out.push(match &self.read {
            Read::NotYet => "full read: not yet".into(),
            Read::Done { sane: true } => "full read: done, passed the sanity check".into(),
            Read::Done { sane: false } => format!("full read: done, did not pass the sanity check{reasons}"),
            Read::Failed(e) => format!("full read: failed ({}){reasons}", cut(e, LINE)),
        });
        out.extend(summarize_reasons(why).into_iter().map(|l| format!("  {l}")));
        match &self.kept_read {
            Some(Ok(file)) => out.push(format!("failed read saved in the app's data folder: {file}")),
            Some(Err(e)) => out.push(format!("failed read not saved: {}", cut(e, LINE))),
            None => {}
        }
        out.push(match &read_only {
            None => "writes: allowed".into(),
            Some(ReadOnly::NotSane(_)) => "writes: refused, the keyboard does not look as expected (above)".into(),
            Some(r) => format!("writes: refused ({})", cut(&r.to_string(), LINE)),
        });
        let missing: Vec<&str> = Section::ALL
            .into_iter()
            .filter(|&s| self.kb.lacks(s))
            .map(|s| match s {
                Section::FnLayer => "Fn layer",
                Section::Lights => "lights",
                Section::Macros => "macros",
            })
            .collect();
        if !missing.is_empty() {
            out.push(format!("not on this keyboard, or not as expected; never written: {}", missing.join(", ")));
        }
        // What looked odd and closed nothing, or only its own part.
        if let Some(s) = self.kb.snapshot().filter(|_| self.kb.is_sane()) {
            let odd = kb_core::aa::check_reasons(s, self.target.usb);
            let odd: Vec<String> = odd.iter().map(ToString::to_string).collect();
            out.extend(summarize_reasons(&odd).into_iter().map(|l| format!("odd, and only noted: {l}")));
        }
        out.push(format!("saves read back as written since connected: {}", read_back_kinds(&self.read_back)));
        out.push(format!(
            "effect colour known: {}",
            if self.kb.current_effect().is_some_and(|e| e.color_known) { "yes" } else { "no" }
        ));
        if !self.kb.light_answers().is_empty() {
            out.push(format!(
                "light as wanted all the same, says its owner: {}",
                answers_line(self.kb.light_answers())
            ));
        }
        if let Some(differs) = self.kb.odd_light() {
            out.push(format!("last light: taken, and answered otherwise ({})", answers_line(differs)));
        }
        if let Some(n) = self.kb.off_number() {
            out.push(format!("light off: read as mode {n}, no effect of this keyboard by its maker's list"));
        }
        out.push(format!(
            "unexpected replies: {}, resets reported: {}, another program suspected: {}",
            self.kb.unexpected_reports(),
            self.kb.resets_reported(),
            self.conflict.suspected
        ));
        out.push(match &self.live {
            Live::Idle => "live lights: none".into(),
            Live::Streaming if self.kb.info().is_none() => {
                "live lights: held back (the keyboard left its device information unanswered)".into()
            }
            Live::Streaming => "live lights: frames streaming".into(),
            Live::Off { why: LiveOff::Blocked(reason) } => format!("live lights: held back ({})", cut(reason, LINE)),
        });
        if let Some(s) = self.kb.snapshot() {
            let broken = kb_core::aa::broken_macros(s);
            if !broken.is_empty() {
                let slots: Vec<String> = broken.iter().map(|(slot, _)| slot.to_string()).collect();
                out.push(format!(
                    "macro slots read as empty (erased, or pointing into the table; the next macro save \
                     repairs them): {}",
                    slots.join(", ")
                ));
            }
        }
        out.push(match &self.backup {
            Some(Ok(f)) => format!("backup: {f}"),
            Some(Err(e)) => format!("backup: failed ({})", cut(e, LINE)),
            None => "backup: none yet".into(),
        });
        if let Some(s) = self.kb.snapshot() {
            // A closed part of a keyboard that is open otherwise, too.
            let odd = if self.kb.is_sane() { kb_core::aa::check_reasons(s, self.target.usb) } else { Vec::new() };
            let closed = |r: &kb_core::aa::SanityReason| match r.part() {
                "macros" => s.strange(Section::Macros),
                "keys" => s.strange(Section::FnLayer) && r.to_string().contains("Fn layer"),
                _ => false,
            };
            let closed: Vec<String> = odd.iter().filter(|r| closed(r)).map(ToString::to_string).collect();
            out.extend(report::excerpts(s, if self.kb.is_sane() { &closed } else { why }));
        }
        for (at, e) in &self.errors {
            out.push(format!("error at {at}: {}", cut(e, LINE)));
        }
        out
    }
}

/// The kinds of save that read back as written, for the diagnostics report
/// ("none yet" before the first).
fn read_back_kinds(r: &AaReadBack) -> String {
    let kinds: Vec<&str> = [
        (r.effect, "effect"),
        (r.per_key, "per-key colours"),
        (r.keymap, "keymap"),
        (r.macros, "macros"),
        (r.restore, "restore"),
        (r.settings, "its own settings"),
    ]
    .into_iter()
    .filter_map(|(at, kind)| at.map(|_| kind))
    .collect();
    if kinds.is_empty() {
        "none yet".into()
    } else {
        kinds.join(", ")
    }
}

/// The colour of `effect` as the app stored it: the app's effect, when its
/// mode and levels are the keyboard's.
/// One keymap layer as the keyboard holds it, for the app's records.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LayerContents {
    /// Keys not at their factory function whose action the app's records
    /// hold.
    pub actions: LayerMap,
    /// Keys set to something the app can neither show nor write (a
    /// firmware function, a combo, an entry for AJAZZ's host program...):
    /// every keymap write keeps them as they are.
    pub fixed: Vec<u8>,
    /// Keys at one of the keyboard's own functions in this layer (a
    /// factory reset, a mode switch: plan K-15): shown as such, never
    /// written.
    pub builtin: Vec<u8>,
    /// Keys in `actions` whose factory function in this layer is one of
    /// the keyboard's own: they take another action, never their default
    /// back (a write asking for it keeps them as they are).
    pub pinned: Vec<u8>,
    /// What the keys do from the factory, as far as the app's records can
    /// hold it, on a keyboard that says nothing of it
    /// ([`AaKeyboard::set_fn_before`]). 1.4.2 took these for set by the user.
    pub factory: LayerMap,
}

/// One macro slot as the keyboard holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MacroContents {
    Empty,
    /// Steps that go back to the very same bytes.
    Steps(Vec<MacroStep>),
    /// Entries the app's steps cannot express (a wheel turn, a pause under
    /// 5 ms, an unknown flag), and how many: every macro write keeps them.
    Fixed(usize),
}

/// What the keyboard holds in its keymap layers and macros
/// ([`AaDriver::contents`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AaContents {
    pub base: LayerContents,
    pub fn_layer: LayerContents,
    /// 100 slots.
    pub macros: Vec<MacroContents>,
    /// Changes whenever any of the above does.
    pub fingerprint: String,
    /// Tells the keymap tables apart: a keymap save made against another
    /// one is refused ([`AaDriver::apply_keymap_from`]).
    pub keys_source: String,
    /// The same for the macros ([`AaDriver::write_macros_from`]).
    pub macros_source: String,
}

/// How the app's records see a keymap slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SlotView {
    /// Its factory function (`00 00 00 00` is the same).
    Default,
    /// An action the records hold and the app writes.
    Action(KeyAction),
    /// One of the keyboard's own functions (a firmware function), at its
    /// factory place: never written (plan K-15).
    Builtin,
    /// Something the app can neither show nor write (set in another
    /// program): never written.
    Fixed,
    /// Erased flash a keymap write that stopped part-way left: any save of
    /// the layer writes it (its factory entry, or what the records ask).
    Erased,
}

/// `stands_in`: `factory` is what an old backup holds, as the keyboard says
/// nothing ([`AaKeyboard::set_fn_before`]). Zeros are no factory function
/// there: 1.4.2 wrote them when a layer was reset, and what such a keyboard
/// makes of them nobody knows. Shown as a key that does nothing, so that it
/// can be set back; where a firmware function was, nothing brings it back.
fn slot_view(now: [u8; 4], factory: [u8; 4], stands_in: bool) -> SlotView {
    if now == aa_keymap::ERASED {
        return SlotView::Erased;
    }
    if stands_in && now == [0; 4] && now != factory {
        return match aa_keymap::decode(factory) {
            _ if aa_keymap::is_func(factory) => SlotView::Builtin,
            Binding::Action(_) => SlotView::Action(KeyAction::Disabled),
            _ => SlotView::Fixed,
        };
    }
    // A firmware that keeps zeros in a table means the factory function.
    let now = if now == [0; 4] { factory } else { now };
    if now == factory {
        return if aa_keymap::is_func(factory) { SlotView::Builtin } else { SlotView::Default };
    }
    match aa_keymap::decode(now) {
        Binding::Action(a) if a != KeyAction::Default && a.encode().is_ok() && !aa_keymap::is_func(now) => {
            SlotView::Action(a)
        }
        _ => SlotView::Fixed,
    }
}

/// A short hex tag of `parts` (FNV-1a over their lengths and bytes).
fn source(parts: &[&[u8]]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        let len = (part.len() as u64).to_le_bytes();
        for b in len.iter().chain(part.iter()) {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{h:016x}")
}

/// A keymap save made against keys the keyboard no longer holds.
pub const ERR_KEYS_CHANGED: &str =
    "the keyboard's keys changed in another program since Keymotion read them; nothing was written";
/// A macro save made against macros the keyboard no longer holds.
pub const ERR_MACROS_CHANGED: &str =
    "the keyboard's macros changed in another program since Keymotion read them; nothing was written";

/// A write that would replace a macro made in another program (slot `i`).
pub fn macro_elsewhere(i: usize) -> String {
    format!("macro {} on the keyboard was made in another program and is not replaced; nothing was written", i + 1)
}

/// A macro's entries as the app's steps, when the steps give back the very
/// same entries.
fn lossless_steps(entries: &[AaMacroEntry]) -> Option<Vec<MacroStep>> {
    let steps = aa_macros::to_steps(entries)?;
    (aa_macros::from_steps(&steps).ok()? == entries).then_some(steps)
}

fn matching_color(effect: AaEffect, app: Option<AaEffect>) -> Option<EffectColor> {
    app.filter(|a| a.reads_exactly(&effect)).map(|a| a.color_part())
}

/// The colour a backup's effect had, from the app's record.
fn app_color(s: &AaSnapshot, app: Option<AaEffect>) -> Option<EffectColor> {
    s.effect().and_then(|e| matching_color(e, app))
}

/// `snap` for a backup: the effect's colour and mode the keyboard does not
/// report, from the app's lighting record when its effect reads back as
/// the keyboard's.
fn with_app_effect(snap: &AaSnapshot, app_effect: Option<AaEffect>) -> AaSnapshot {
    let mut snapshot = snap.clone();
    snapshot.effect_color = snapshot.effect_color.or_else(|| app_color(&snapshot, app_effect).map(Into::into));
    if !snapshot.effect_mode_known() {
        snapshot.effect_mode = app_mode(&snapshot, app_effect);
    }
    snapshot
}

/// Answers to a light, for the log and the report.
fn answers_line(answers: &[kb_protocol::aa::effect::Difference]) -> String {
    answers.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")
}

/// The mode behind a backup's read-back of 0 (off or a per-key mode), from
/// the app's record when its effect reads back as the backup's.
fn app_mode(s: &AaSnapshot, app: Option<AaEffect>) -> Option<u8> {
    let read = s.effect()?;
    app.filter(|a| read.mode == 0 && a.reads_exactly(&read)).map(|a| a.mode)
}

/// The device information as the app shows it; `has_battery`: its battery
/// level is one ([`AaDriver::has_battery`]). 0 is none: a keyboard that
/// answers while its cable feeds it isn't at 0 %, and an owner's AK980 V2
/// PRO says it all the same (over the receiver too, 0 is unknown:
/// [`kb_protocol::receiver::battery_percent`]). Only `1` is taken as
/// "charging": what the other charge values mean is not known. Firmware
/// 769 has no "waiting for an update" field (protocol notes §F.7); on
/// other firmware that byte closes the sanity gate, not shown here. The
/// screen's frames are what an upload may hold, as the driver keeps to
/// them ([`kb_protocol::aa::screen::frame_limit`]): an untried firmware
/// that reports none gets a still picture only. How it takes them:
/// [`ReportedScreen`].
pub fn device_report(i: &DeviceInfo, has_battery: bool) -> DeviceReport {
    DeviceReport {
        battery: (has_battery && (1..=100).contains(&i.battery_level)).then_some(i.battery_level),
        charge: (has_battery && i.charge_status == 1).then_some(ChargeState::Charging),
        screen_max_frames: Some(kb_protocol::aa::screen::frame_limit(i) as u32),
        macro_bytes: Some(kb_protocol::aa::macros::edit_capacity(i) as u32),
        screen: ReportedScreen::of(i.screen_bytes()),
        screen_bytes: i.screen_bytes(),
    }
}

/// Backups of "AA" keyboards ([`crate::keyboard_backups`]).
pub mod backups {
    use crate::keyboard_backups as all;
    use kb_core::aa::{AaEffect, AaSnapshot, Hex, OptionsChange, Sixth, UsbIdentity};
    use kb_protocol::aa::effect;
    use serde::{Deserialize, Serialize};
    use std::io;
    use std::path::Path;

    pub use all::{dir, save, Reason};
    #[cfg(test)]
    pub use all::{DIR, KEPT};

    pub type KeyboardBackup = all::KeyboardBackup<AaSnapshot>;

    /// What each model's keyboard did with a sixth level ([`Sixth`]), what it
    /// answers to a light its owner found right, and whether it stops at its
    /// magnetic settings, by USB ids, beside what was seen on it.
    const LEVELS: &str = "aa-levels.json";
    const LEVELS_VERSION: u32 = 1;

    #[derive(Debug, Clone, Default, Serialize, Deserialize)]
    struct Levels {
        #[serde(default)]
        keyboards: std::collections::BTreeMap<String, LevelsEntry>,
    }

    #[derive(Debug, Clone, Default, Serialize, Deserialize)]
    #[serde(default)]
    struct LevelsEntry {
        refused: bool,
        /// The effect as it went to the keyboard.
        written: Option<[u8; effect::LEN]>,
        /// Answers to a light that its owner said is as wanted.
        answers: Vec<Answer>,
        /// The version of the app with which it stopped when it was asked for
        /// its magnetic settings.
        #[serde(skip_serializing_if = "Option::is_none")]
        stops_at_magnetic: Option<String>,
    }

    #[derive(Debug, Clone, Serialize, Deserialize)]
    struct Answer {
        part: String,
        wrote: u8,
        read: u8,
    }

    fn part_name(part: effect::Part) -> &'static str {
        match part {
            effect::Part::Mode => "mode",
            effect::Part::Brightness => "brightness",
            effect::Part::Speed => "speed",
            effect::Part::Direction => "direction",
        }
    }

    /// What was noted for the keyboard with these ids; nothing when nothing
    /// was.
    pub fn sixth(dir: &Path, usb: UsbIdentity) -> Sixth {
        let levels: Levels = crate::settings::load(dir, LEVELS, LEVELS_VERSION).unwrap_or_default();
        let entry = levels.keyboards.get(&all::seen_key(usb, "")).cloned().unwrap_or_default();
        let written = entry.written.and_then(|raw| AaEffect::decode(&raw).ok());
        Sixth { refused: entry.refused, written }
    }

    pub fn note_sixth(dir: &Path, usb: UsbIdentity, now: Sixth) -> io::Result<()> {
        let mut levels: Levels = crate::settings::load(dir, LEVELS, LEVELS_VERSION).unwrap_or_default();
        let written = now.written.and_then(|e| e.encode_to(effect::TOP_LEVEL).ok());
        let entry = levels.keyboards.entry(all::seen_key(usb, "")).or_default();
        (entry.refused, entry.written) = (now.refused, written);
        crate::settings::save(dir, LEVELS, LEVELS_VERSION, levels)
    }

    /// What its owner said is right for the keyboard with these ids
    /// ([`super::AaDriver::light_answer`]).
    pub fn light_answers(dir: &Path, usb: UsbIdentity) -> Vec<effect::Difference> {
        let levels: Levels = crate::settings::load(dir, LEVELS, LEVELS_VERSION).unwrap_or_default();
        let kept = levels.keyboards.get(&all::seen_key(usb, "")).map(|e| e.answers.clone()).unwrap_or_default();
        let parts = [effect::Part::Mode, effect::Part::Brightness, effect::Part::Speed, effect::Part::Direction];
        let known = |a: Answer| {
            let part = parts.into_iter().find(|&p| part_name(p) == a.part)?;
            Some(effect::Difference { part, wrote: a.wrote, read: a.read })
        };
        kept.into_iter().filter_map(known).collect()
    }

    pub fn note_light_answers(dir: &Path, usb: UsbIdentity, answers: &[effect::Difference]) -> io::Result<()> {
        let mut levels: Levels = crate::settings::load(dir, LEVELS, LEVELS_VERSION).unwrap_or_default();
        let kept = |d: &effect::Difference| Answer { part: part_name(d.part).into(), wrote: d.wrote, read: d.read };
        levels.keyboards.entry(all::seen_key(usb, "")).or_default().answers = answers.iter().map(kept).collect();
        crate::settings::save(dir, LEVELS, LEVELS_VERSION, levels)
    }

    /// Whether the keyboard with these ids (model and firmware) stopped when
    /// this version of the app asked for its magnetic settings. A cable pulled
    /// at that very moment looks the same, so the next version tries again.
    pub fn stops_at_magnetic(dir: &Path, usb: UsbIdentity) -> bool {
        let levels: Levels = crate::settings::load(dir, LEVELS, LEVELS_VERSION).unwrap_or_default();
        let noted = levels.keyboards.get(&all::seen_key(usb, "")).and_then(|e| e.stops_at_magnetic.as_deref());
        noted == Some(env!("CARGO_PKG_VERSION"))
    }

    pub fn note_stops_at_magnetic(dir: &Path, usb: UsbIdentity) -> io::Result<()> {
        let mut levels: Levels = crate::settings::load(dir, LEVELS, LEVELS_VERSION).unwrap_or_default();
        let entry = levels.keyboards.entry(all::seen_key(usb, "")).or_default();
        entry.stops_at_magnetic = Some(env!("CARGO_PKG_VERSION").into());
        crate::settings::save(dir, LEVELS, LEVELS_VERSION, levels)
    }

    /// The options blocks writes were about to replace (`21`): a cable that
    /// comes out at that very moment could leave the keyboard without one.
    pub const OPTIONS: &str = "aa-settings.json";
    const OPTIONS_VERSION: u32 = 1;
    /// Records kept, of all keyboards: the newest.
    const OPTIONS_KEPT: usize = 8;

    /// What a keyboard held before a write of its own settings that is not
    /// known to have gone through.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct KeptOptions {
        /// When (Unix ms); no two are the same.
        pub at_ms: u64,
        pub vid: u16,
        pub pid: u16,
        /// Firmware version (USB `bcdDevice`).
        pub release: u16,
        /// The rest of what tells it from another keyboard of its model:
        /// [`fingerprint`] of its keys, colours and macros.
        pub holds: String,
        /// The whole block it held, and the one that was going to replace it.
        pub old: Hex,
        pub new: Hex,
    }

    #[derive(Default, Serialize, Deserialize)]
    struct AllOptions {
        writes: Vec<KeptOptions>,
    }

    /// Keep what `change` replaces on the keyboard with these ids, which
    /// holds `snap`; the record's name for [`forget_options`].
    pub fn keep_options(dir: &Path, usb: UsbIdentity, snap: &AaSnapshot, change: &OptionsChange) -> io::Result<u64> {
        let mut all: AllOptions = crate::settings::load(dir, OPTIONS, OPTIONS_VERSION).unwrap_or_default();
        let after = all.writes.iter().map(|w| w.at_ms + 1).max().unwrap_or(0);
        let at_ms = super::now_ms().max(after);
        all.writes.push(KeptOptions {
            at_ms,
            vid: usb.vid,
            pid: usb.pid,
            release: usb.release,
            holds: fingerprint(snap),
            old: Hex(change.old.to_vec()),
            new: Hex(change.new.to_vec()),
        });
        let old = all.writes.len().saturating_sub(OPTIONS_KEPT);
        all.writes.drain(..old);
        crate::settings::save(dir, OPTIONS, OPTIONS_VERSION, all)?;
        Ok(at_ms)
    }

    /// The write of this record is through.
    pub fn forget_options(dir: &Path, at_ms: u64) -> io::Result<()> {
        let mut all: AllOptions = crate::settings::load(dir, OPTIONS, OPTIONS_VERSION).unwrap_or_default();
        all.writes.retain(|w| w.at_ms != at_ms);
        crate::settings::save(dir, OPTIONS, OPTIONS_VERSION, all)
    }

    /// The records of keyboards with these ids, the newest first.
    pub fn kept_options(dir: &Path, usb: UsbIdentity) -> Vec<KeptOptions> {
        let all: AllOptions = crate::settings::load(dir, OPTIONS, OPTIONS_VERSION).unwrap_or_default();
        let ids = (usb.vid, usb.pid, usb.release);
        all.writes.into_iter().rev().filter(|w| (w.vid, w.pid, w.release) == ids).collect()
    }

    pub fn fingerprint(s: &AaSnapshot) -> String {
        all::Held::fingerprint(s)
    }

    pub fn load(dir: &Path, name: &str) -> Result<KeyboardBackup, String> {
        all::load(dir, name)
    }

    pub fn list(dir: &Path) -> Vec<(String, KeyboardBackup)> {
        all::list(dir)
    }

    pub fn first_of(dir: &Path, usb: UsbIdentity) -> Option<String> {
        all::first_of::<AaSnapshot>(dir, usb, "")
    }

    pub fn first_before(dir: &Path, usb: UsbIdentity, written_ms: u64) -> Option<String> {
        all::first_before::<AaSnapshot>(dir, usb, "", written_ms)
    }

    pub fn newest_of(dir: &Path, usb: UsbIdentity) -> Option<KeyboardBackup> {
        all::newest_of(dir, usb, "")
    }

    pub fn seen(dir: &Path, usb: UsbIdentity) -> Option<String> {
        all::seen::<AaSnapshot>(dir, usb, "")
    }

    pub fn note_seen(dir: &Path, usb: UsbIdentity, fingerprint: &str) -> io::Result<()> {
        all::note_seen::<AaSnapshot>(dir, usb, "", fingerprint)
    }

    pub fn prune(dir: &Path, usb: UsbIdentity, protect: &[&str]) {
        all::prune::<AaSnapshot>(dir, usb, "", protect);
    }
}

mod report;

#[cfg(test)]
pub(crate) mod tests;
