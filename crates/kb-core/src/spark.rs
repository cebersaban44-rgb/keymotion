//! Talking to a keyboard that describes itself (USB vendor `1CA6`: AJAZZ
//! AK820 V2, AK980 MAX…). The bytes, their evidence and the guard are in
//! [`kb_protocol::spark`]; this module moves them through a [`SparkPort`]:
//! the HID channel, or the simulator ([`sim`]).
//!
//! [`open`] is the one way in: it opens the command channel of a keyboard of
//! this platform and of nothing else, asks it who it is, in the order AJAZZ's
//! own program does (`01 01`, `01 02`, `01 03`), and stops there when a mouse
//! or a bootloader answers. Everything else needs the [`Spark`] it returns;
//! the channel itself is never handed out.
//!
//! * Every packet passes the guard right before it is written, with what the
//!   keyboard has said so far ([`Known`]), and the HID channel looks at the
//!   whole packet once more.
//! * A report counts as the reply only when it repeats the whole request.
//!   Other programs' replies and the keyboard's own reports arrive on the
//!   same channel; they are counted ([`Watch`]) and skipped.
//! * The keyboard's serial number, in the reply to `01 02`, is blanked where
//!   a report comes in ([`receive`]): nothing behind that line ever holds
//!   it.
//! * A question that gets no answer is asked again, up to [`ATTEMPTS`]
//!   times. A write never is: it goes out once, and what the keyboard holds
//!   afterwards is read back ([`lights`]).
//! * Before anything is written, everything is read ([`Spark::read_all`]).
//!   Then the lights ([`lights`]), keys of the base layer ([`keys`]) and
//!   macros ([`macros`]).

mod channel;
pub mod drawing;
pub mod keys;
pub mod lights;
pub mod macros;
pub mod paint;
pub mod restore;
#[cfg(any(test, feature = "sim"))]
pub mod sim;
pub mod snapshot;
#[cfg(test)]
mod tests;

pub use channel::{could_be, is_command_shape, COMMAND_USAGE, COMMAND_USAGE_PAGE, OTHER_IDS, VID};
pub use kb_protocol::spark::guard::{Known, Stop};
pub use kb_protocol::spark::info::{DeviceInfo, Features, Kind, Version};
pub use kb_protocol::spark::Read;
pub use keys::Kept;
pub use lights::{Light, Proof};
pub use macros::{Halfway, Left, NewMacro, Over};
pub use restore::Restored;
pub use snapshot::{check, check_drawing, magnetic_changes, KeyRecord, Reason, SparkSnapshot};

use kb_protocol::spark::global::{self, Area};
use kb_protocol::spark::guard::{guard, Blocked};
use kb_protocol::spark::keymap::{self, CodeRow};
use kb_protocol::spark::layout::{self, PlaceRow};
use kb_protocol::spark::light::{self, Effect, Palette};
use kb_protocol::spark::{frame, CodecError, System, ROWS};
use kb_transport::hid::{Hid, HidInterface};
use kb_transport::TransportError;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Tries per question before giving up (as AJAZZ's program does).
pub const ATTEMPTS: usize = 3;

/// How long one try waits for its reply (as AJAZZ's program does).
pub const TIMEOUT: Duration = Duration::from_secs(1);

/// See [`SparkPort::settle`].
pub const SETTLE: Duration = Duration::from_millis(120);

#[derive(Debug, thiserror::Error)]
pub enum SparkError {
    #[error(transparent)]
    Transport(#[from] TransportError),
    #[error("only {written} of {expected} bytes were written")]
    ShortWrite { written: usize, expected: usize },
    #[error("blocked by the safety guard: {0}")]
    Blocked(#[from] Blocked),
    #[error("no answer to {0:02X?}")]
    Timeout(Vec<u8>),
    /// The keyboard answered that it has no such thing.
    #[error("the keyboard does not know {0:02X?}")]
    Unknown(Vec<u8>),
    #[error(transparent)]
    Stopped(#[from] Stop),
    #[error("an answer that makes no sense: {0}")]
    Reply(#[from] CodecError),
    /// The channel was not opened: nothing was sent.
    #[error("channel not usable: {0}")]
    Channel(String),
    /// A profile, the system or a setting changed while everything was being
    /// read: what was read belongs together no longer.
    #[error("the keyboard's settings changed while they were being read")]
    Changed,
    /// The keyboard answers, and the answers make no sense together.
    #[error("the keyboard does not look as expected, so nothing is written: {}", .0.iter().map(ToString::to_string).collect::<Vec<_>>().join("; "))]
    NotSane(Vec<Reason>),
    #[error("the {0} read back differs from what was written")]
    Readback(&'static str),
    /// What is to be written belongs to another profile than the active one.
    #[error("the keyboard is on profile {at}, and this belongs to profile {of}", at = .now + 1, of = .wanted + 1)]
    OtherProfile { now: u8, wanted: u8 },
    #[error("the backup is another keyboard's")]
    OtherKeyboard,
    /// The keys to be written are the other system's set.
    #[error("the keyboard is switched to the other system (Windows or Mac)")]
    OtherSystem,
    #[error("the key in cell {cell} is left alone: {why}")]
    KeptKey { cell: u8, why: Kept },
    #[error("the macro is too long: there is room for {free} more steps")]
    MacroRoom { free: u32 },
    /// Keys are painted that the caller didn't paint. Their colours could not
    /// be put back for sure.
    #[error("{} keys were painted in another program", .0.len())]
    PaintedByOthers(Vec<u8>),
    /// The slot holds another macro than the one that may be replaced.
    #[error("macro slot {0} holds another macro")]
    MacroTaken(u8),
    /// A new macro would be played by a key that was given this empty slot.
    #[error("the key in cell {cell} plays macro slot {slot} already")]
    MacroPlayed { slot: u8, cell: u8 },
    /// Keys behave differently after a write of something else. Nothing is
    /// ever written to this keyboard again.
    #[error("the magnetic settings of {} keys changed after a write; nothing more is written", .0.len())]
    MagneticChanged(Vec<u8>),
    /// The same, and another program had written such a setting meanwhile.
    #[error("another program changed the magnetic settings of {} keys during the save", .0.len())]
    MagneticByOthers(Vec<u8>),
    /// On a later connection than a save that broke off, keys behave
    /// differently than before it. That can have been the save, the owner in
    /// AJAZZ's program meanwhile, or another keyboard of the same kind: no
    /// reason to lock one for good, and nothing left to compare. The same
    /// where only a backup tells the difference ([`Spark::compare_with`]).
    #[error("the magnetic settings of {} keys are not what they were", .0.len())]
    MagneticUnclear(Vec<u8>),
    /// A save went out, and whether the magnetic settings stayed as they were
    /// could not be looked at. Nothing more is written before that
    /// ([`Spark::prove`]).
    #[error("the keyboard's magnetic settings could not be compared after a save, so nothing more is written yet")]
    Unproven(Box<Proof>),
    /// The [`Proof`] was not stored: nothing was written.
    #[error("the settings from before the save were not stored, so nothing was written: {0}")]
    NotKept(String),
    /// [`Self::MagneticChanged`] came before.
    #[error("nothing is written to this keyboard any more")]
    Locked,
    /// A save of several things ended after some of them were written.
    #[error("only a part of it was saved: {0}")]
    Partly(Box<SparkError>),
    #[error("reading the keyboard took too long")]
    TooSlow,
    #[error("reading the keyboard was cancelled")]
    Cancelled,
}

impl SparkError {
    /// What was asked for doesn't fit this keyboard as it is now; nothing was
    /// written. (A save of several things that got further before is not
    /// told by this.)
    pub fn is_refusal(&self) -> bool {
        matches!(self, Self::NotSane(_) | Self::OtherProfile { .. } | Self::OtherKeyboard | Self::OtherSystem)
    }

    /// The channel must be dropped and opened again before it is used (a
    /// write failed or stalled; hidapi keeps it pending).
    pub fn needs_reopen(&self) -> bool {
        match self {
            Self::Transport(_) | Self::ShortWrite { .. } => true,
            Self::Partly(e) => e.needs_reopen(),
            _ => false,
        }
    }

    /// The error of a save that had written something before. Those that say
    /// more than that stay as they are.
    pub fn partly(self) -> Self {
        match self {
            e @ (Self::Transport(_)
            | Self::ShortWrite { .. }
            | Self::MagneticChanged(_)
            | Self::MagneticByOthers(_)
            | Self::MagneticUnclear(_)
            | Self::Unproven(_)
            | Self::Locked
            | Self::Partly(_)) => e,
            e => Self::Partly(Box::new(e)),
        }
    }

    /// After this nothing more of a save goes out, not even its other parts.
    fn ends_a_save(&self) -> bool {
        self.needs_reopen()
            || self.is_refusal()
            || matches!(self, Self::Changed | Self::Locked | Self::Unproven(_) | Self::MagneticChanged(_))
    }
}

pub type Result<T> = std::result::Result<T, SparkError>;

/// The command collection: output reports out, input reports in.
/// Implemented by the HID channel and by the simulator; not public, so that
/// nobody else writes to one.
trait SparkPort {
    /// Write one output report (report ID first); returns the bytes written.
    fn write(&mut self, wire: &[u8]) -> Result<usize>;
    /// Wait up to `timeout` for one input report; `None` when none came.
    fn read(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>>;
    /// How long one try waits for its reply ([`TIMEOUT`]; the simulator's
    /// tests wait less).
    fn wait(&self) -> Duration {
        TIMEOUT
    }
    /// How long the keyboard is left alone after a write before it is asked
    /// what it holds: asked at once, one still told the old value (K0).
    fn settle(&self) -> Duration {
        SETTLE
    }
}

/// Reports that were not the awaited reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Watch {
    /// Another profile became active, by the keyboard's own keys or another
    /// program: what was read before belongs to the old one.
    pub profile_changes: u32,
    /// The keyboard told of a change of the lights or of a mode by itself.
    pub notices: u32,
    /// Answers to another program's writes: something on the keyboard is not
    /// what it was.
    pub changes: u32,
    /// Of those, the ones to a magnetic setting, an advanced key, a factory
    /// reset or a calibration.
    pub magnetic: u32,
    /// Answers to questions this app didn't ask: another program is talking
    /// to the keyboard.
    pub foreign: u32,
}

/// What was asked last and what came besides.
#[derive(Debug, Default)]
struct Line {
    watch: Watch,
    last: Option<Read>,
    /// The active profile, as last told.
    profile: Option<u8>,
    /// When asking has to be over ([`open_to_ask`]).
    until: Option<Instant>,
    /// [`Spark::strays`].
    strays: Vec<Vec<u8>>,
}

/// So many of [`Spark::strays`] are kept.
const STRAYS: usize = 8;

impl Line {
    fn note(&mut self, report: &[u8]) {
        match frame::notice(report) {
            // A second reply to our own question tells the same once more.
            Some(frame::Notice::Profile(p)) => self.profile_is(p),
            // Another program switched it.
            _ if report.starts_with(&[0x02, 0x03, 0x02]) => {
                self.watch.changes += 1;
                self.profile_is(report.get(3).copied().unwrap_or(u8::MAX));
            }
            // A question asked again gets a second reply sometimes.
            _ if self.last.is_some_and(|l| frame::echoes(&l.bytes(), report)) => {}
            Some(_) => self.watch.notices += 1,
            None if changes_something(report) => {
                self.watch.changes += 1;
                // A factory reset and a calibration change them too.
                let magnetic = matches!(report, [0x04 | 0x06, ..] | [0x02, 0x01 | 0x06, ..]);
                self.watch.magnetic += u32::from(magnetic);
            }
            None => self.watch.foreign += 1,
        }
        // The head names the command; what follows could be a person's text.
        let head = &report[..report.len().min(4)];
        tracing::debug!(?head, "a report that is not the awaited reply");
        if self.strays.len() < STRAYS {
            self.strays.push(head.to_vec());
        }
    }

    /// The keyboard or another program said which profile is on.
    fn profile_is(&mut self, profile: u8) {
        if self.profile.replace(profile) != Some(profile) {
            self.watch.profile_changes += 1;
        }
    }
}

/// A reply to a write of the maker's program: to the profile, the system,
/// keys, magnetic settings, lights, advanced keys or macros.
fn changes_something(report: &[u8]) -> bool {
    matches!(
        report,
        [0x02, 0x01 | 0x06, ..]
            | [0x02, 0x03 | 0x04, 0x02, ..]
            | [0x03, 0x02 | 0x04, ..]
            | [0x04, 0x02, ..]
            | [0x05, 0x02 | 0x04 | 0x06, ..]
            | [0x06, 0x02, ..]
            | [0x07, 0x02 | 0x04, ..]
    )
}

/// The one way a report comes in: without a report ID a backend may have
/// kept, and without the serial number.
fn receive(port: &mut dyn SparkPort, timeout: Duration) -> Result<Option<Vec<u8>>> {
    let Some(mut report) = port.read(timeout)? else { return Ok(None) };
    if report.len() == frame::WIRE_LEN && report[0] == 0 {
        report.remove(0);
    }
    frame::blank_serial(&mut report);
    Ok(Some(report))
}

/// Take note of what is queued: it answers something older.
fn drain(port: &mut dyn SparkPort, line: &mut Line) -> Result<()> {
    for _ in 0..64 {
        match receive(port, Duration::ZERO)? {
            Some(r) => line.note(&r),
            None => break,
        }
    }
    Ok(())
}

/// The one way a question goes out: guarded, written, and asked again when
/// nothing answers. Returns the reply, all 64 bytes of it.
fn ask(port: &mut dyn SparkPort, known: Known, read: Read, line: &mut Line) -> Result<Vec<u8>> {
    let request = read.bytes();
    let wire = read.wire();
    guard(known, &wire)?;
    drain(port, line)?;
    line.last = Some(read);
    for attempt in 0..ATTEMPTS {
        let mut wait = port.wait();
        if let Some(until) = line.until {
            wait = wait.min(until.saturating_duration_since(Instant::now()));
            if wait.is_zero() {
                return Err(SparkError::TooSlow);
            }
        }
        let written = port.write(&wire)?;
        if written != wire.len() {
            return Err(SparkError::ShortWrite { written, expected: wire.len() });
        }
        let until = Instant::now() + wait;
        loop {
            let Some(r) = receive(port, until.saturating_duration_since(Instant::now()))? else { break };
            if frame::echoes(&request, &r) {
                if let (Read::Profile, Some(&now)) = (read, r.get(3)) {
                    // Nothing told of it: another program, or a lost notice.
                    if line.profile.is_some_and(|before| before != now) {
                        line.watch.profile_changes += 1;
                    }
                    line.profile = Some(now);
                }
                return Ok(r);
            }
            if frame::refuses(&request, &r) {
                return Err(SparkError::Unknown(request));
            }
            line.note(&r);
            if Instant::now() >= until {
                break;
            }
        }
        tracing::debug!(request = ?request, attempt, "no reply");
    }
    Err(SparkError::Timeout(request))
}

/// A keyboard that said it is one.
pub struct Spark {
    port: Box<dyn SparkPort + Send>,
    known: Known,
    protocol: Version,
    info: DeviceInfo,
    features: Features,
    line: Line,
    /// [`Spark::replies`]; the first three are those to `01 01`, `01 02` and
    /// `01 03`.
    replies: Vec<Vec<u8>>,
    /// Nothing is written to this keyboard any more.
    locked: bool,
    /// What has to be compared before anything else is written.
    owed: Option<Owed>,
    /// Packets that changed something, or may have.
    sent: u32,
    /// While everything is being read: somebody may wait for it, and until
    /// when it may take.
    reading: Option<(Arc<Reading>, Instant)>,
}

/// A comparison that is still open.
#[derive(Debug)]
struct Owed {
    proof: Proof,
    /// The save it belongs to was on an earlier connection.
    earlier: bool,
    /// How often another program had written such a setting when the proof
    /// was taken ([`Watch::magnetic`]).
    others: u32,
}

/// A full read somebody waits for: how far it is, and a way to stop it.
#[derive(Debug, Default)]
pub struct Reading {
    asked: AtomicU32,
    stop: AtomicBool,
}

impl Reading {
    /// Questions asked so far, of about [`QUESTIONS`].
    pub fn asked(&self) -> u32 {
        self.asked.load(Ordering::Relaxed)
    }

    /// Ask nothing more ([`SparkError::Cancelled`]).
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// About how many questions a full read is, for showing how far it is; more
/// with long macros.
pub const QUESTIONS: u32 = 380;
/// The longest a full read may take. A keyboard that answers at all is done
/// in a few seconds.
pub const READ_TIME: Duration = Duration::from_secs(60);
/// The same for the magnetic settings alone, before and after a save.
pub const OWN_TIME: Duration = Duration::from_secs(30);

impl std::fmt::Debug for Spark {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Spark").field("known", &self.known).field("info", &self.info).finish_non_exhaustive()
    }
}

/// Open the command channel `iface` of a keyboard of this platform ([`could_be`]
/// and the report layout say which it is; `all` are the collections Windows
/// lists now) and ask it who it is. Anything else is not opened and gets
/// nothing ([`SparkError::Channel`]): `01 02`, a question here, restarted
/// another maker's keyboard (K0). A mouse or a keyboard in its bootloader is
/// asked nothing after `01 02` ([`SparkError::Stopped`]).
pub fn open(hid: &Hid, iface: &HidInterface, all: &[HidInterface]) -> Result<Spark> {
    introduce(Box::new(channel::open_channel(hid, iface, all)?), None).map_err(|unmet| unmet.why)
}

/// [`open`] for somebody who only wants to hear what the device is: all
/// questions of this connection together take no longer than `limit`
/// ([`SparkError::TooSlow`]), and one that is not taken still hands over what
/// it said.
pub fn open_to_ask(
    hid: &Hid,
    iface: &HidInterface,
    all: &[HidInterface],
    limit: Duration,
) -> std::result::Result<Spark, Unmet> {
    introduce(Box::new(channel::open_channel(hid, iface, all)?), Some(limit))
}

/// A device that was not taken as a keyboard, and what it had said by then.
#[derive(Debug)]
pub struct Unmet {
    pub why: SparkError,
    /// As [`Spark::replies`]: whole, without the serial number.
    pub replies: Vec<Vec<u8>>,
    /// As [`Spark::strays`].
    pub strays: Vec<Vec<u8>>,
}

impl From<SparkError> for Unmet {
    fn from(why: SparkError) -> Self {
        Self { why, replies: Vec::new(), strays: Vec::new() }
    }
}

/// Ask the device who it is, and take it only as a keyboard that runs.
fn introduce(mut port: Box<dyn SparkPort + Send>, limit: Option<Duration>) -> std::result::Result<Spark, Unmet> {
    let mut line = Line { until: limit.map(|l| Instant::now() + l), ..Line::default() };
    let mut replies = Vec::with_capacity(3);
    let (known, protocol, info, features) = match meet(&mut *port, &mut line, &mut replies) {
        Ok(met) => met,
        Err(why) => return Err(Unmet { why, replies, strays: line.strays }),
    };
    Ok(Spark {
        port,
        known,
        protocol,
        info,
        features,
        line,
        replies,
        locked: false,
        owed: None,
        sent: 0,
        reading: None,
    })
}

/// The first three questions; `replies` gets each answer as it comes.
fn meet(
    port: &mut dyn SparkPort,
    line: &mut Line,
    replies: &mut Vec<Vec<u8>>,
) -> Result<(Known, Version, DeviceInfo, Features)> {
    let mut first = |read: Read| -> Result<Vec<u8>> {
        let reply = ask(port, Known::NOTHING, read, line)?;
        replies.push(reply.clone());
        Ok(reply)
    };
    let protocol = Version::parse(&first(Read::Protocol)?)?;
    let info = DeviceInfo::parse(&first(Read::Info)?)?;
    let known = Known::keyboard(protocol, &info)?;
    let features = Features::parse(&first(Read::Features)?)?;
    Ok((known, protocol, info, features))
}

/// What a keyboard says about itself, for the drawing and for a report: up
/// to 25 questions, none of them about what its owner set on their keys or
/// wrote (no names, no macros).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Board {
    pub protocol: Version,
    pub info: DeviceInfo,
    pub features: Features,
    pub profiles: u8,
    pub profile: u8,
    pub system: System,
    pub areas: Vec<Area>,
    /// False on a protocol before 1.0.1.0, which can't be asked.
    pub double_lamps: bool,
    pub space_lamps: u8,
    pub places: [PlaceRow; ROWS as usize],
    /// The base layer's codes for Windows as the factory set them; `None`
    /// on a protocol before 1.0.6.0, which can't tell.
    pub factory: Option<[CodeRow; ROWS as usize]>,
    /// The lights of the keys, on a keyboard that has any.
    pub light: Option<KeyLight>,
}

/// The key area's effect and what it is made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyLight {
    pub effect: Effect,
    pub palette: Palette,
    /// Strength of red, green and blue, 0–100.
    pub correction: [u8; 3],
}

impl Spark {
    pub fn protocol(&self) -> Version {
        self.protocol
    }

    pub fn info(&self) -> &DeviceInfo {
        &self.info
    }

    pub fn features(&self) -> Features {
        self.features
    }

    /// What came in between, since the keyboard was opened.
    pub fn watch(&self) -> Watch {
        self.line.watch
    }

    /// The first bytes of the first reports that were not the awaited reply
    /// ([`Self::watch`] counts them all): what they are about, and nothing a
    /// person wrote.
    pub fn strays(&self) -> &[Vec<u8>] {
        &self.line.strays
    }

    /// Whether this keyboard can be asked `read`: its protocol knows it, and
    /// it said that it has the area, profile or macro.
    pub fn answers(&self, read: Read) -> bool {
        self.known.allows(read).is_ok()
    }

    /// Every reply to the introduction and to [`Self::read_board`], as it
    /// came, except the serial number; of a board that couldn't be read,
    /// those that came before the error. Nothing a person wrote is in them.
    pub fn replies(&self) -> &[Vec<u8>] {
        &self.replies
    }

    /// Do `read` and its questions within `time`, and tell `reading` of them.
    fn within<T>(
        &mut self,
        reading: &Arc<Reading>,
        time: Duration,
        read: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        self.reading = Some((reading.clone(), Instant::now() + time));
        let result = read(self);
        self.reading = None;
        result
    }

    /// Ask one question; the whole reply.
    pub fn ask(&mut self, read: Read) -> Result<Vec<u8>> {
        if let Some((reading, until)) = &self.reading {
            if reading.stop.load(Ordering::Relaxed) {
                return Err(SparkError::Cancelled);
            }
            if Instant::now() >= *until {
                return Err(SparkError::TooSlow);
            }
            reading.asked.fetch_add(1, Ordering::Relaxed);
        }
        let reply = ask(&mut *self.port, self.known, read, &mut self.line)?;
        self.known.hears(read, &reply)?;
        Ok(reply)
    }

    /// Ask `read`, or `None` when the keyboard says it doesn't know it.
    pub fn ask_optional(&mut self, read: Read) -> Result<Option<Vec<u8>>> {
        match self.ask(read) {
            Ok(r) => Ok(Some(r)),
            Err(SparkError::Unknown(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// [`Self::ask`], for [`Self::replies`]: a reply is kept first and
    /// believed afterwards.
    fn tell(&mut self, read: Read) -> Result<Vec<u8>> {
        let reply = ask(&mut *self.port, self.known, read, &mut self.line)?;
        self.replies.push(reply.clone());
        self.known.hears(read, &reply)?;
        Ok(reply)
    }

    /// Read [`Board`]. All of it or an error: half a drawing is none, nor is
    /// one without keys or with two in one place, nor one read from two
    /// profiles.
    pub fn read_board(&mut self) -> Result<Board> {
        self.replies.truncate(3);
        let profiles = global::profile_count(&self.tell(Read::ProfileCount)?)?;
        let profile = global::profile(&self.tell(Read::Profile)?)?;
        let before = self.watch().profile_changes;
        let system = global::system(&self.tell(Read::System)?)?;
        let areas = global::areas(&self.tell(Read::Areas)?)?;
        let mut double_lamps = false;
        if self.answers(Read::DoubleLamps) {
            double_lamps = global::double_lamps(&self.tell(Read::DoubleLamps)?)?;
        }
        let space_lamps = global::space_lamps(&self.tell(Read::SpaceLamps)?)?;
        let mut places = [PlaceRow::default(); ROWS as usize];
        for (row, to) in (0..ROWS).zip(&mut places) {
            *to = layout::parse_row(&self.tell(Read::Places { row })?)?;
        }
        layout::check(&places.iter().flatten().flatten().copied().collect::<Vec<_>>())?;
        let of = |row| Read::FactoryKeys { system: System::Windows, layer: 0, row };
        let mut factory = None;
        if self.answers(of(0)) {
            let mut rows = [CodeRow::default(); ROWS as usize];
            for (row, to) in (0..ROWS).zip(&mut rows) {
                *to = keymap::parse_row(&self.tell(of(row))?)?;
            }
            factory = Some(rows);
        }
        let mut light = None;
        if areas.iter().any(|a| a.index == 0) {
            light = Some(KeyLight {
                effect: Effect::as_read(&self.tell(Read::Effect { area: 0 })?)?,
                palette: Palette::parse(&self.tell(Read::Palette { area: 0 })?)?,
                correction: light::correction(&self.tell(Read::Correction { area: 0 })?)?,
            });
        }
        // The keyboard tells when its own keys switch the profile; asked once
        // more for a notice that was lost and for another program's switch.
        let now = global::profile(&self.tell(Read::Profile)?)?;
        if now != profile || self.watch().profile_changes != before {
            return Err(SparkError::Changed);
        }
        Ok(Board {
            protocol: self.protocol,
            info: self.info.clone(),
            features: self.features,
            profiles,
            profile,
            system,
            areas,
            double_lamps,
            space_lamps,
            places,
            factory,
            light,
        })
    }
}
