//! Driver for Shinetek boards (USB `1A2C`: AJAZZ AK820 MAX, AK108 V2 and
//! AK820). Protocol: `kb_protocol::shinetek`.
//!
//! Nobody on this project has one of these keyboards. What stands between
//! their owners and a mistake:
//!
//! * [`open_channel`] opens the command collection of the three exact
//!   products only, over USB, and only when the keyboard gives its name now
//!   (one in its bootloader keeps its ids and drops the name).
//! * Every packet passes [`kb_protocol::shinetek::guard::Talk`] right before
//!   it is written: only what the maker's own tool sends, in its order.
//! * An `FF02` keyboard gets nothing but its status request until it has
//!   answered one, and no write unless it did within [`FRESH`]: on the
//!   cable, and under its own ids where it gives them. A keyboard that turns
//!   out to be another one is never written to ([`StError::OtherKeyboard`]).
//! * The maker's silences are kept ([`kb_protocol::shinetek::Step`]).
//! * No write is ever sent again by itself: the keyboard confirms none, so
//!   there is nothing to go by.
//! * A failed write closes the connection for good
//!   ([`StError::needs_reopen`]); a new one starts with an effect.
//!
//! Live light: [`Keyboard::open_live`], then frames, then **always** an
//! effect ([`Keyboard::set_light`]). Whether the keyboard goes back by
//! itself is not known, so nothing here counts on it: whoever opens the live
//! mode keeps the light to go back to, for a crash too.

mod channel;
#[cfg(any(test, feature = "sim"))]
pub mod sim;
#[cfg(test)]
mod tests;

pub use channel::{command_board, open_channel};
pub use kb_protocol::shinetek::light::{Colors, EffectSpec, Light};
pub use kb_protocol::shinetek::status::{Event, Link, Shown, Status};
pub use kb_protocol::shinetek::{Board, CodecError, Dialect};

use kb_protocol::shinetek::guard::{Blocked, Packet, Talk};
use kb_protocol::shinetek::{keys, light, live, paint, status, Step, FF01_REPORT_ID, FF01_WIRE_LEN, REPORT_LEN};
use kb_protocol::sonix::Rgb;
use kb_transport::hid::HidChannel;
use kb_transport::TransportError;
use std::time::{Duration, Instant};

/// How long an answer is waited for (the Windows program: 500 ms).
pub const ANSWER_WAIT: Duration = Duration::from_millis(500);
/// Tries per status request (the page asks up to five times).
pub const STATUS_ATTEMPTS: usize = 3;
/// How old the last answer may be when something is written.
pub const FRESH: Duration = Duration::from_millis(700);
/// The same between live frames, where every answer costs time.
pub const FRESH_LIVE: Duration = Duration::from_secs(2);
/// Nothing is sent this soon after the channel was opened: a connection
/// before this one may have written just now, and the longest silence the
/// makers' tools keep is the one after a key ([`keys::KEY_PAUSE_MS`]).
pub const OPENING_SILENCE: Duration = Duration::from_millis(keys::KEY_PAUSE_MS as u64);
/// The shortest silence between two packets.
pub const MIN_GAP: Duration = Duration::from_millis(3);
/// The shortest time between the starts of two frames: 20 a second, the rate
/// one project ran for two minutes.
pub const FRAME_INTERVAL: Duration = Duration::from_millis(50);

#[derive(Debug, thiserror::Error)]
pub enum StError {
    #[error(transparent)]
    Transport(#[from] TransportError),
    #[error("only {written} of {expected} bytes were written")]
    ShortWrite { written: usize, expected: usize },
    #[error("blocked by the safety guard: {0}")]
    Blocked(#[from] Blocked),
    #[error("invalid value: {0}")]
    Invalid(#[from] CodecError),
    #[error("channel not usable: {0}")]
    Channel(String),
    #[error("the keyboard doesn't answer")]
    NoAnswer,
    #[error("the keyboard says it is another one ({vid:04X}:{pid:04X}); nothing is written to it")]
    OtherKeyboard { vid: u16, pid: u16 },
    #[error("the keyboard is not on its cable ({0:?})")]
    NotOnCable(Link),
    /// The keyboard was reset to its factory state while something ran.
    #[error("the keyboard was reset to its factory state")]
    Reset,
    #[error("an earlier write failed; the keyboard has to be opened again")]
    Broken,
}

impl StError {
    /// The channel must be dropped and opened again before it is used (a
    /// write failed or stalled; hidapi keeps it pending).
    pub fn needs_reopen(&self) -> bool {
        matches!(self, Self::Transport(_) | Self::ShortWrite { .. } | Self::Broken)
    }
}

pub type Result<T> = std::result::Result<T, StError>;

/// The command collection of one keyboard, and time. Implemented by the HID
/// channel and by the simulator, whose time doesn't have to pass.
pub trait Port {
    /// Write one output report (report ID first); returns the bytes written.
    fn write(&mut self, wire: &[u8]) -> Result<usize>;
    /// Wait up to `timeout` for one input report (without a report ID);
    /// `None` when none came.
    fn read(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>>;
    /// The AK820's feature report `07`, which holds its firmware version.
    fn version_report(&mut self) -> Result<Vec<u8>>;
    fn now(&self) -> Instant {
        Instant::now()
    }
    fn pause(&mut self, time: Duration) {
        std::thread::sleep(time);
    }
}

impl Port for HidChannel {
    fn write(&mut self, wire: &[u8]) -> Result<usize> {
        Ok(self.write_output(wire)?)
    }

    fn read(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>> {
        let ms = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
        match self.read_input(REPORT_LEN + 1, ms) {
            Ok(mut r) => {
                // Windows leaves the report ID out of unnumbered reports;
                // drop it should a backend keep it.
                if r.len() == REPORT_LEN + 1 && r[0] == 0 {
                    r.remove(0);
                }
                Ok(Some(r))
            }
            Err(TransportError::Timeout(_)) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn version_report(&mut self) -> Result<Vec<u8>> {
        Ok(self.get_feature(FF01_REPORT_ID, FF01_WIRE_LEN)?)
    }
}

/// One keyboard on one open channel.
#[derive(Debug)]
pub struct Keyboard<P> {
    port: P,
    talk: Talk,
    /// The last status it sent, asked or not, however long that lay
    /// waiting to be read.
    status: Option<Status>,
    /// When it last answered a status request. Only that counts as being
    /// there: a report found waiting may be old.
    answered: Option<Instant>,
    /// The light that shows when no frame does, as far as it is known.
    shown: Option<Shown>,
    /// The AK820's firmware version, once read.
    version: Option<u16>,
    /// Nothing is written before then.
    quiet_until: Instant,
    /// When the last frame began.
    frame_at: Option<Instant>,
    /// The keyboard left a request for its colours unanswered: it is not
    /// asked again.
    no_colors: bool,
    /// Its status named another keyboard.
    other: Option<(u16, u16)>,
    broken: bool,
}

impl<P: Port> Keyboard<P> {
    /// Nothing is sent yet.
    pub fn new(port: P, board: Board) -> Self {
        let quiet_until = port.now() + OPENING_SILENCE;
        Self {
            port,
            talk: Talk::new(board),
            status: None,
            answered: None,
            shown: None,
            version: None,
            quiet_until,
            frame_at: None,
            no_colors: false,
            other: None,
            broken: false,
        }
    }

    pub fn board(&self) -> Board {
        self.talk.board()
    }

    /// The last status, however old.
    pub fn last_status(&self) -> Option<Status> {
        self.status
    }

    /// The light the keyboard goes back to: the last one set or painted
    /// here, or changed with the keyboard's own keys. `None` until one of
    /// them happened: the keyboard cannot be asked for it.
    pub fn shown(&self) -> Option<Shown> {
        self.shown
    }

    /// The live mode was opened and no effect set since.
    pub fn is_live(&self) -> bool {
        self.talk.is_live()
    }

    /// Ask an `FF02` keyboard for its status. Nothing on it changes.
    pub fn status(&mut self) -> Result<Status> {
        let request = status::request(self.board())?;
        self.drain()?;
        for _ in 0..STATUS_ATTEMPTS {
            self.send(&request, MIN_GAP)?;
            if let Some(status) = self.next_status(ANSWER_WAIT)? {
                self.answered = Some(self.port.now());
                return Ok(status);
            }
        }
        Err(StError::NoAnswer)
    }

    /// Read the AK820's firmware version. Nothing on it changes.
    pub fn version(&mut self) -> Result<u16> {
        if self.board().dialect() != Dialect::Ff01 {
            return Err(CodecError::Unsupported("a version of its own to read").into());
        }
        self.usable()?;
        let report = self.port.version_report()?;
        let version = status::ff01_version(&report).ok_or(StError::NoAnswer)?;
        self.version = Some(version);
        Ok(version)
    }

    /// Send nothing and wait up to `time` for the keyboard to say that its
    /// light was changed with its own keys: its light is then known without
    /// a single write.
    pub fn listen(&mut self, time: Duration) -> Result<Option<Shown>> {
        if self.board().dialect() != Dialect::Ff02 {
            return Err(CodecError::Unsupported("telling its light").into());
        }
        self.usable()?;
        let until = self.port.now() + time;
        loop {
            let left = until.saturating_duration_since(self.port.now());
            if left.is_zero() {
                return Ok(None);
            }
            if let Some(shown) = self.next_status(left)?.and_then(|s| s.shown) {
                return Ok(Some(shown));
            }
        }
    }

    /// Ask for the colours the LEDs show now, by LED. Nothing changes. A
    /// keyboard that leaves one request unanswered is not asked again on
    /// this connection.
    pub fn colors(&mut self) -> Result<Vec<(u8, Rgb)>> {
        if self.board().dialect() != Dialect::Ff02 {
            return Err(CodecError::Unsupported("reading the colours").into());
        }
        if self.no_colors {
            return Err(StError::NoAnswer);
        }
        self.ready(FRESH)?;
        let mut all = Vec::new();
        for part in 0..live::PARTS {
            let request = live::read_request(self.board(), part)?;
            self.drain()?;
            self.send(&request, MIN_GAP)?;
            let until = self.port.now() + ANSWER_WAIT;
            let colors = loop {
                let left = until.saturating_duration_since(self.port.now());
                let Some(report) = self.port.read(left)? else { break None };
                match live::parse_part(&report) {
                    Some(colors) => break Some(colors),
                    None => {
                        self.note(&report)?;
                    }
                }
                if left.is_zero() {
                    break None;
                }
            };
            let Some(colors) = colors else {
                self.no_colors = true;
                return Err(StError::NoAnswer);
            };
            all.extend(colors);
        }
        let board = self.board();
        Ok(board.leds().filter_map(|(led, _)| Some((led, *all.get(usize::from(led))?))).collect())
    }

    /// Set an effect. It also ends the live mode, and shows instead of
    /// painted colours.
    pub fn set_light(&mut self, light: Light) -> Result<()> {
        let steps = light::set(self.board(), light)?;
        self.write(&steps, FRESH)?;
        self.shown = Some(Shown::Effect(light.fitted(self.board())?));
        Ok(())
    }

    /// Switch the keyboard into its live mode. Keep the light to go back to:
    /// only [`Self::set_light`] ends it.
    pub fn open_live(&mut self) -> Result<()> {
        let steps = live::start(self.board())?;
        self.write(&steps, FRESH)
    }

    /// Show one frame; LEDs not named are dark. Waits when the last frame
    /// began less than [`FRAME_INTERVAL`] ago.
    pub fn frame(&mut self, colors: &[(u8, Rgb)]) -> Result<()> {
        let steps = live::frame(self.board(), colors)?;
        if let Some(at) = self.frame_at {
            self.pause_until(at + FRAME_INTERVAL);
        }
        self.frame_at = Some(self.port.now());
        self.write(&steps, FRESH_LIVE)
    }

    /// Store a colour for each LED named (the rest dark) and show them. What
    /// was stored before is lost.
    pub fn paint(&mut self, colors: &[(u8, Rgb)]) -> Result<()> {
        let steps = paint::store(self.board(), colors)?;
        self.write(&steps, FRESH)?;
        self.shown = Some(Shown::Painted);
        Ok(())
    }

    /// Make `key` of the base layer act as `code` (HID usages, or the
    /// maker's media numbers: [`keys::MEDIA`]).
    pub fn assign_key(&mut self, key: u8, code: u8) -> Result<()> {
        let steps = keys::assign(self.board(), key, code)?;
        self.write(&steps, FRESH)
    }

    /// Give `key` its own function back.
    pub fn reset_key(&mut self, key: u8) -> Result<()> {
        self.assign_key(key, key)
    }

    /// Send a sequence to a keyboard that is there to take it.
    fn write(&mut self, steps: &[Step], fresh: Duration) -> Result<()> {
        self.ready(fresh)?;
        for step in steps {
            self.send(&step.wire, Duration::from_millis(step.pause_ms.into()))?;
        }
        Ok(())
    }

    /// Whether the keyboard may be written to now; asks it when its last
    /// answer is older than `fresh`.
    fn ready(&mut self, fresh: Duration) -> Result<()> {
        self.usable()?;
        if self.board().dialect() == Dialect::Ff01 {
            if self.version.is_none() {
                self.version()?;
            }
            return Ok(());
        }
        // What came meanwhile counts: another light, a reset.
        self.drain()?;
        let now = self.port.now();
        if self.answered.is_none_or(|at| now.saturating_duration_since(at) > fresh) {
            self.status()?;
        }
        match self.status.map(|s| s.link) {
            Some(Link::Cable) => Ok(()),
            Some(link) => Err(StError::NotOnCable(link)),
            None => Err(StError::NoAnswer),
        }
    }

    fn usable(&self) -> Result<()> {
        if self.broken {
            return Err(StError::Broken);
        }
        match self.other {
            Some((vid, pid)) => Err(StError::OtherKeyboard { vid, pid }),
            None => Ok(()),
        }
    }

    /// The one way a packet reaches the keyboard: guard it, keep the silence
    /// the packet before it asked for, write it once.
    fn send(&mut self, wire: &[u8], silence: Duration) -> Result<Packet> {
        self.usable()?;
        let packet = self.talk.pass(wire)?;
        self.pause_until(self.quiet_until);
        // Whatever goes wrong now: the keyboard may or may not have it.
        self.broken = true;
        let written = self.port.write(wire)?;
        if written != wire.len() {
            return Err(StError::ShortWrite { written, expected: wire.len() });
        }
        self.broken = false;
        self.quiet_until = self.port.now() + silence.max(MIN_GAP);
        Ok(packet)
    }

    fn pause_until(&mut self, until: Instant) {
        let left = until.saturating_duration_since(self.port.now());
        if !left.is_zero() {
            self.port.pause(left);
        }
    }

    /// Wait up to `time` for a status report; others are dropped.
    fn next_status(&mut self, time: Duration) -> Result<Option<Status>> {
        let until = self.port.now() + time;
        loop {
            let left = until.saturating_duration_since(self.port.now());
            let Some(report) = self.port.read(left)? else { return Ok(None) };
            if let Some(status) = self.note(&report)? {
                return Ok(Some(status));
            }
            if left.is_zero() {
                return Ok(None);
            }
        }
    }

    /// Take in what the keyboard said, asked or not.
    fn note(&mut self, report: &[u8]) -> Result<Option<Status>> {
        let Some(status) = Status::parse(self.board(), report) else {
            tracing::debug!(head = ?&report[..report.len().min(8)], "unexpected report skipped");
            return Ok(None);
        };
        self.status = Some(status);
        if let Some((vid, pid)) = status.ids.filter(|_| !status.is_from(self.board())) {
            self.other = Some((vid, pid));
            return Err(StError::OtherKeyboard { vid, pid });
        }
        if status.event == Event::FactoryReset {
            // No live mode survives it, and whatever was about to be written
            // was meant for the keyboard as it was before.
            self.talk = Talk::new(self.board());
            self.status = None;
            self.answered = None;
            self.shown = None;
            return Err(StError::Reset);
        }
        if status.shown.is_some() {
            self.shown = status.shown;
        }
        Ok(Some(status))
    }

    /// Take in the reports already waiting.
    fn drain(&mut self) -> Result<()> {
        self.usable()?;
        for _ in 0..64 {
            let Some(report) = self.port.read(Duration::ZERO)? else { break };
            self.note(&report)?;
        }
        Ok(())
    }
}
