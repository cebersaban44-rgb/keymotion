//! Talking to a keyboard that describes itself (USB vendor `1CA6`: AJAZZ
//! AK820 V2, AK980 MAX…). The bytes, their evidence and the guard are in
//! [`kb_protocol::spark`]; this module moves them through a [`SparkPort`]:
//! the HID channel, or the simulator ([`sim`]).
//!
//! [`open`] asks the keyboard who it is, in the order AJAZZ's
//! own program does (`01 01`, `01 02`, `01 03`), and stops there when a mouse
//! or a bootloader answers. Everything else needs the [`Spark`] it returns.
//!
//! * Every packet passes the guard right before it is written, with what the
//!   keyboard has said so far ([`Known`]).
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

mod channel;
pub mod lights;
#[cfg(any(test, feature = "sim"))]
pub mod sim;
pub mod snapshot;
#[cfg(test)]
mod tests;

pub use channel::{could_be, is_command_shape, open_channel, COMMAND_USAGE, COMMAND_USAGE_PAGE, OTHER_IDS, VID};
pub use kb_protocol::spark::guard::{Known, Stop};
pub use kb_protocol::spark::info::{DeviceInfo, Features, Kind, Version};
pub use kb_protocol::spark::Read;
pub use lights::Light;
pub use snapshot::{check, check_drawing, magnetic_changes, KeyRecord, Reason, SparkSnapshot};

use kb_protocol::spark::global::{self, Area};
use kb_protocol::spark::guard::{guard, Blocked};
use kb_protocol::spark::keymap::{self, CodeRow};
use kb_protocol::spark::layout::{self, PlaceRow};
use kb_protocol::spark::light::{self, Base, Palette};
use kb_protocol::spark::{frame, CodecError, System, ROWS};
use kb_transport::hid::HidChannel;
use kb_transport::TransportError;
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
    /// Keys behave differently after a write of something else. Nothing is
    /// ever written to this keyboard again.
    #[error("the magnetic settings of {} keys changed after a write; nothing more is written", .0.len())]
    MagneticChanged(Vec<u8>),
}

impl SparkError {
    /// The channel must be dropped and opened again before it is used (a
    /// write failed or stalled; hidapi keeps it pending).
    pub fn needs_reopen(&self) -> bool {
        matches!(self, Self::Transport(_) | Self::ShortWrite { .. })
    }
}

pub type Result<T> = std::result::Result<T, SparkError>;

/// The command collection: output reports out, input reports in.
/// Implemented by the HID channel and by the simulator.
pub trait SparkPort {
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

impl SparkPort for HidChannel {
    fn write(&mut self, wire: &[u8]) -> Result<usize> {
        Ok(self.write_output(wire)?)
    }

    fn read(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>> {
        let ms = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
        match self.read_input(frame::WIRE_LEN, ms) {
            Ok(r) => Ok(Some(r)),
            Err(TransportError::Timeout(_)) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
}

/// Reports that were not the awaited reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Watch {
    /// Another profile became active: what was read before belongs to the
    /// old one.
    pub profile_changes: u32,
    /// The keyboard told of a change of the lights or of a mode by itself.
    pub notices: u32,
    /// Answers to another program's writes: something on the keyboard is not
    /// what it was.
    pub changes: u32,
    /// Answers to questions this app didn't ask: another program is talking
    /// to the keyboard.
    pub foreign: u32,
}

/// What was asked last and what came besides.
#[derive(Debug, Default)]
struct Line {
    watch: Watch,
    last: Option<Read>,
}

impl Line {
    fn note(&mut self, report: &[u8]) {
        match frame::notice(report) {
            // Counted even where it could be a late second reply to our own
            // question: reading once more is cheap, two profiles in one
            // backup are not.
            Some(frame::Notice::Profile(_)) => self.watch.profile_changes += 1,
            // A question asked again gets a second reply sometimes.
            _ if self.last.is_some_and(|l| frame::echoes(&l.bytes(), report)) => {}
            Some(_) => self.watch.notices += 1,
            None if changes_something(report) => self.watch.changes += 1,
            None => self.watch.foreign += 1,
        }
        // The head names the command; what follows could be a person's text.
        tracing::debug!(head = ?report.get(..4), "a report that is not the awaited reply");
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
fn receive<P: SparkPort>(port: &mut P, timeout: Duration) -> Result<Option<Vec<u8>>> {
    let Some(mut report) = port.read(timeout)? else { return Ok(None) };
    if report.len() == frame::WIRE_LEN && report[0] == 0 {
        report.remove(0);
    }
    frame::blank_serial(&mut report);
    Ok(Some(report))
}

/// Take note of what is queued: it answers something older.
fn drain<P: SparkPort>(port: &mut P, line: &mut Line) -> Result<()> {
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
fn ask<P: SparkPort>(port: &mut P, known: Known, read: Read, line: &mut Line) -> Result<Vec<u8>> {
    let request = read.bytes();
    let wire = read.wire();
    guard(known, &wire)?;
    drain(port, line)?;
    line.last = Some(read);
    for attempt in 0..ATTEMPTS {
        let written = port.write(&wire)?;
        if written != wire.len() {
            return Err(SparkError::ShortWrite { written, expected: wire.len() });
        }
        let until = Instant::now() + port.wait();
        loop {
            let Some(r) = receive(port, until.saturating_duration_since(Instant::now()))? else { break };
            if frame::echoes(&request, &r) {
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
#[derive(Debug)]
pub struct Spark<P> {
    port: P,
    known: Known,
    protocol: Version,
    info: DeviceInfo,
    features: Features,
    line: Line,
    /// The replies to `01 01`, `01 02` and `01 03`, for the report.
    introduction: Vec<Vec<u8>>,
}

/// Ask the device who it is, and take it only as a keyboard that runs. A
/// mouse or a keyboard in its bootloader is asked nothing after `01 02`
/// ([`SparkError::Stopped`]).
pub fn open<P: SparkPort>(mut port: P) -> Result<Spark<P>> {
    let mut line = Line::default();
    let mut introduction = Vec::with_capacity(3);
    let mut first = |read: Read| -> Result<Vec<u8>> {
        let reply = ask(&mut port, Known::NOTHING, read, &mut line)?;
        introduction.push(reply.clone());
        Ok(reply)
    };
    let protocol = Version::parse(&first(Read::Protocol)?)?;
    let info = DeviceInfo::parse(&first(Read::Info)?)?;
    let known = Known::keyboard(protocol, &info)?;
    let features = Features::parse(&first(Read::Features)?)?;
    Ok(Spark { port, known, protocol, info, features, line, introduction })
}

/// What a keyboard says about itself, for the drawing and for a report: 24
/// questions, none of them about what its owner set on their keys or wrote
/// (no names, no macros).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Board {
    pub protocol: Version,
    pub info: DeviceInfo,
    pub features: Features,
    pub profiles: u8,
    pub profile: u8,
    pub system: System,
    pub areas: Vec<Area>,
    pub double_lamps: bool,
    pub space_lamps: u8,
    pub places: [PlaceRow; ROWS as usize],
    /// The base layer's codes for Windows as the factory set them; `None`
    /// on a protocol before 1.0.6.0, which can't tell.
    pub factory: Option<[CodeRow; ROWS as usize]>,
    /// The lights of the keys, on a keyboard that has any.
    pub light: Option<KeyLight>,
    /// Every reply as it came, except the serial number.
    pub replies: Vec<Vec<u8>>,
}

/// The key area's effect and what it is made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyLight {
    pub base: Base,
    pub palette: Palette,
    /// Strength of red, green and blue, 0–100.
    pub correction: [u8; 3],
}

impl<P: SparkPort> Spark<P> {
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

    /// Whether this keyboard's protocol answers `read`.
    pub fn answers(&self, read: Read) -> bool {
        self.known.allows(read).is_ok()
    }

    /// Ask one question; the whole reply.
    pub fn ask(&mut self, read: Read) -> Result<Vec<u8>> {
        ask(&mut self.port, self.known, read, &mut self.line)
    }

    /// Ask `read`, or `None` when the keyboard says it doesn't know it.
    pub fn ask_optional(&mut self, read: Read) -> Result<Option<Vec<u8>>> {
        match self.ask(read) {
            Ok(r) => Ok(Some(r)),
            Err(SparkError::Unknown(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Read [`Board`]. All of it or an error: half a drawing is none.
    pub fn read_board(&mut self) -> Result<Board> {
        let mut replies = self.introduction.clone();
        let mut get = |read: Read| -> Result<Vec<u8>> {
            let reply = ask(&mut self.port, self.known, read, &mut self.line)?;
            replies.push(reply.clone());
            Ok(reply)
        };
        let profiles = global::profile_count(&get(Read::ProfileCount)?)?;
        let profile = global::profile(&get(Read::Profile)?)?;
        let system = global::system(&get(Read::System)?)?;
        let areas = global::areas(&get(Read::Areas)?)?;
        let double_lamps = global::double_lamps(&get(Read::DoubleLamps)?)?;
        let space_lamps = global::space_lamps(&get(Read::SpaceLamps)?)?;
        let mut places = [PlaceRow::default(); ROWS as usize];
        for (row, to) in (0..ROWS).zip(&mut places) {
            *to = layout::parse_row(&get(Read::Places { row })?)?;
        }
        let of = |row| Read::FactoryKeys { system: System::Windows, layer: 0, row };
        let mut factory = None;
        if self.known.allows(of(0)).is_ok() {
            let mut rows = [CodeRow::default(); ROWS as usize];
            for (row, to) in (0..ROWS).zip(&mut rows) {
                *to = keymap::parse_row(&get(of(row))?)?;
            }
            factory = Some(rows);
        }
        let mut light = None;
        if areas.iter().any(|a| a.index == 0) {
            light = Some(KeyLight {
                base: Base::parse(&get(Read::Effect { area: 0 })?)?,
                palette: Palette::parse(&get(Read::Palette { area: 0 })?)?,
                correction: light::correction(&get(Read::Correction { area: 0 })?)?,
            });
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
            replies,
        })
    }
}
