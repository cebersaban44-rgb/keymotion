//! Driver for Shinetek boards (USB `1A2C`: AJAZZ AK820 MAX, AK108 V2 and
//! AK820). Protocol: `kb_protocol::shinetek`.
//!
//! Nobody on this project has one of these keyboards. What stands between
//! their owners and a mistake:
//!
//! * [`open`] is the one way in. It opens the command collection of the three
//!   exact products only, over USB, and only when the keyboard gives its
//!   name now (one in its bootloader keeps its ids and drops the name). The
//!   channel itself is never handed out.
//! * Every packet passes [`kb_protocol::shinetek::guard::Talk`] right before
//!   it is written: only what the maker's own tool sends, in its order. The
//!   channel looks at each packet once more.
//! * An `FF02` keyboard gets nothing but its status request until it has
//!   answered one, and no write unless it did within [`FRESH`]: on the
//!   cable, and under its own ids where it gives them. A keyboard that turns
//!   out to be another one is never written to ([`StError::OtherKeyboard`]).
//! * The maker's silences are kept ([`kb_protocol::shinetek::Step`]).
//! * No write is ever sent again by itself: the keyboard confirms none, so
//!   there is nothing to go by. The one exception is the AK820's key table
//!   ([`Keyboard::write_table`]): it always goes whole, so the same table once more
//!   does no harm, and one cut off half-way might.
//! * A failed write closes the connection for good
//!   ([`StError::needs_reopen`]).
//!
//! **Live light ends with an effect, always.** Whether the keyboard goes
//! back by itself is not known. So [`Keyboard::open_live`] takes the light to
//! go back to, and that light is sent when the live mode is closed, when
//! anything goes wrong in between, and when the [`Keyboard`] is dropped; it
//! is the one packet that goes out without a fresh answer, to a keyboard
//! that answered before on this connection. Where it could not be sent, the
//! [`Journal`] tells the next connection ([`Keyboard::left_open`]), which
//! then sends nothing but questions until an effect has gone out. The same
//! holds for a table of colours that was not finished.

mod channel;
mod journal;
#[cfg(any(test, feature = "sim"))]
pub mod sim;
#[cfg(test)]
mod tests;

pub use channel::command_board;
pub use journal::{Journal, LeftOpen};
pub use kb_protocol::shinetek::light::{Colors, EffectSpec, Light};
pub use kb_protocol::shinetek::macros::MacroKey;
pub use kb_protocol::shinetek::status::{tells_its_light, Event, Link, Shown, Status};
pub use kb_protocol::shinetek::{Board, CodecError, Dialect};

use kb_protocol::shinetek::guard::{Blocked, Packet, Talk};
use kb_protocol::shinetek::{keys, light, live, macros, paint, status, table, Step};
use kb_protocol::sonix::Rgb;
use kb_transport::hid::{Hid, HidInterface};
use kb_transport::TransportError;
use std::collections::BTreeMap;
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
/// How long after a light was sent the keyboard may still say it back: two of
/// the reports it sends by itself.
pub const ECHO: Duration = Duration::from_secs(10);
/// How long a packet of the AK820's key table may take. Its page sends them
/// all again when one took longer.
pub const TABLE_PACKET_WAIT: Duration = Duration::from_secs(2);
/// How often [`Keyboard::write_table`] sends the table before it gives up
/// (its page: four times).
pub const TABLE_ATTEMPTS: usize = 4;
/// Silence before a table that got stuck is closed and sent again (the page:
/// 2 s).
pub const TABLE_REST: Duration = Duration::from_secs(2);
/// Different reports kept for [`Keyboard::replies`].
const MAX_REPLIES: usize = 16;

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
    /// The channel was not opened: nothing was sent.
    #[error("channel not usable: {0}")]
    Channel(String),
    #[error("the keyboard doesn't answer")]
    NoAnswer,
    #[error("the keyboard says it is another one ({vid:04X}:{pid:04X}); nothing is written to it")]
    OtherKeyboard { vid: u16, pid: u16 },
    /// Its firmware leaves its ids out of its answers.
    #[error("the keyboard doesn't say which one it is, so it isn't asked for more")]
    Nameless,
    #[error("the keyboard is not on its cable ({0:?})")]
    NotOnCable(Link),
    /// The keyboard was reset to its factory state while something ran.
    #[error("the keyboard was reset to its factory state")]
    Reset,
    /// The light was changed with the keyboard's own keys during live light
    /// ([`Keyboard::shown`]): the live mode is over, and nothing was sent.
    #[error("the light was changed on the keyboard; live light ended")]
    LiveEnded,
    /// Nothing was sent: a light was chosen with the keyboard's own keys that
    /// the caller hasn't taken in yet ([`Keyboard::take_heard`]).
    #[error("another light was chosen on the keyboard; nothing was sent")]
    Chosen,
    /// During live light the keyboard said that its light changed, to none
    /// that is known. The light from before closed the live mode.
    #[error("the keyboard's light changed to something unknown; live light ended")]
    Unclear,
    /// Nothing was sent: what would be open on the keyboard can't be written
    /// down.
    #[error("not started, because it can't be noted down for the next start: {0}")]
    NoJournal(String),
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
/// channel and by the simulator, whose time doesn't have to pass; not
/// public, so that nobody else writes to one.
trait Port {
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

/// One keyboard on one open channel.
pub struct Keyboard {
    port: Box<dyn Port + Send>,
    talk: Talk,
    journal: Journal,
    /// What a connection before this one left open, until an effect closes
    /// it.
    left: Option<LeftOpen>,
    /// The light the live mode goes back to, while it is open.
    back: Option<Light>,
    /// The last status it sent, asked or not, however long that lay
    /// waiting to be read.
    status: Option<Status>,
    /// When it last answered a status request. Only that counts as being
    /// there: a report found waiting may be old.
    answered: Option<Instant>,
    /// The light that shows when no frame does, as far as it is known.
    shown: Option<Shown>,
    /// What this side had it show last, and nobody changed since.
    here: Option<Shown>,
    /// Lights this side had it show, which it may still say back, and since
    /// when; without a time: until the next one is sent.
    sent: Vec<(Shown, Option<Instant>)>,
    /// Lights chosen with its own keys, not taken in yet.
    heard: Vec<Light>,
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
    /// Packets other than questions that went out ([`Self::writes_sent`]).
    writes: u64,
    replies: Vec<Vec<u8>>,
}

impl std::fmt::Debug for Keyboard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Keyboard").field("talk", &self.talk).field("status", &self.status).finish_non_exhaustive()
    }
}

/// Open the command collection `iface` of one of the three boards that are
/// known ([`command_board`] and the report layout say whether it is one).
/// Anything else is not opened ([`StError::Channel`]). Nothing is sent yet.
///
/// `journal` is where live light and painting are noted down while they are
/// open; without one ([`Journal::none`]) both are refused.
pub fn open(hid: &Hid, iface: &HidInterface, journal: Journal) -> Result<Keyboard> {
    let (channel, board) = channel::open_channel(hid, iface)?;
    Ok(Keyboard::new(Box::new(channel), board, journal))
}

/// Why the AK820's key table could not be written
/// ([`Keyboard::write_table`]).
#[derive(Debug, thiserror::Error)]
#[error("{why}")]
pub struct TableNotWritten {
    pub why: StError,
    /// Something of it went out, or may have: nobody knows what the keys do
    /// now, until a whole table has gone.
    pub touched: bool,
}

impl Keyboard {
    fn new(port: Box<dyn Port + Send>, board: Board, journal: Journal) -> Self {
        let left = journal.read();
        Self {
            talk: if left.is_some() { Talk::after_unfinished(board) } else { Talk::new(board) },
            quiet_until: port.now() + OPENING_SILENCE,
            port,
            journal,
            left,
            back: None,
            status: None,
            answered: None,
            shown: None,
            here: None,
            sent: Vec::new(),
            heard: Vec::new(),
            version: None,
            frame_at: None,
            no_colors: false,
            other: None,
            broken: false,
            writes: 0,
            replies: Vec::new(),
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

    /// What this side had the keyboard show last, as long as nobody chose
    /// another light on it since.
    pub fn last_set(&self) -> Option<Shown> {
        self.here
    }

    /// The lights chosen with the keyboard's own keys since the last time,
    /// oldest first. What the keyboard says back of a light that was sent is
    /// none of them: some firmware may set the same mark for that, in its
    /// next answer or in a report of its own ([`ECHO`]).
    pub fn take_heard(&mut self) -> Vec<Light> {
        std::mem::take(&mut self.heard)
    }

    /// A connection before this one had the keyboard show `light`: said back
    /// now, it is nobody's choice either.
    pub fn expect(&mut self, light: Light) {
        self.sent.push((Shown::Effect(light), None));
    }

    /// What a connection before this one left open on the keyboard. Until
    /// an effect has gone out ([`Self::set_light`]; for
    /// [`LeftOpen::Live`] the one it holds) only questions pass.
    pub fn left_open(&self) -> Option<LeftOpen> {
        self.left
    }

    /// The live mode is open.
    pub fn is_live(&self) -> bool {
        self.talk.is_live()
    }

    /// The reports that came in on this connection, each once, the first 16
    /// of them: for a support request.
    pub fn replies(&self) -> &[Vec<u8>] {
        &self.replies
    }

    /// Packets that change something on the keyboard, sent so far: what
    /// failed without one left it as it was.
    pub fn writes_sent(&self) -> u64 {
        self.writes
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
        self.keep(&report);
        let version = status::ff01_version(&report).ok_or(StError::NoAnswer)?;
        self.version = Some(version);
        Ok(version)
    }

    /// Send nothing and wait up to `time` for the keyboard to say that its
    /// light was changed with its own keys: its light is then known without
    /// a single write. Only on a board that says so ([`tells_its_light`]).
    pub fn listen(&mut self, time: Duration) -> Result<Option<Shown>> {
        if !tells_its_light(self.board()) {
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

    /// Take in what the keyboard said since the last time: a light chosen on
    /// it, a reset. Nothing is sent.
    pub fn hear(&mut self) -> Result<()> {
        match self.board().dialect() {
            Dialect::Ff02 => self.drain(),
            // It sends nothing.
            Dialect::Ff01 => Ok(()),
        }
    }

    /// Ask for the colours the LEDs show now, by LED. Nothing changes. Only
    /// a keyboard that answered with its own ids is asked, and one that
    /// leaves a request unanswered is not asked again on this connection.
    pub fn colors(&mut self) -> Result<Vec<(u8, Rgb)>> {
        if self.board().dialect() != Dialect::Ff02 {
            return Err(CodecError::Unsupported("reading the colours").into());
        }
        if self.no_colors {
            return Err(StError::NoAnswer);
        }
        self.ready(FRESH)?;
        if self.status.is_none_or(|s| s.ids.is_none()) {
            return Err(StError::Nameless);
        }
        let mut all = Vec::new();
        for part in 0..live::PARTS {
            let request = live::read_request(self.board(), part)?;
            self.drain()?;
            self.send(&request, MIN_GAP)?;
            let until = self.port.now() + ANSWER_WAIT;
            let colors = loop {
                let left = until.saturating_duration_since(self.port.now());
                let Some(report) = self.receive(left)? else { break None };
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

    /// Set an effect. It also closes the live mode and whatever a connection
    /// before this one left open, and shows instead of painted colours.
    pub fn set_light(&mut self, light: Light) -> Result<()> {
        self.light(light, true)
    }

    /// [`Self::set_light`], but not over a light chosen on the keyboard that
    /// the caller doesn't know of yet ([`StError::Chosen`]).
    pub fn set_light_unless_chosen(&mut self, light: Light) -> Result<()> {
        self.light(light, false)
    }

    fn light(&mut self, light: Light, over_all: bool) -> Result<()> {
        let steps = light::set(self.board(), light)?;
        if self.is_live() {
            // The way out: a keyboard that is silent now would otherwise
            // keep the last frame. It did answer before the mode was opened.
            self.usable()?;
        } else {
            self.ready(FRESH)?;
            self.nothing_new(over_all)?;
        }
        self.run(&steps)?;
        self.shows(Shown::Effect(light.fitted(self.board())?));
        self.closed();
        Ok(())
    }

    /// Right before something goes over the light: whether one was chosen on
    /// the keyboard that the caller hasn't taken in.
    fn nothing_new(&self, over_all: bool) -> Result<()> {
        if over_all || self.heard.is_empty() {
            Ok(())
        } else {
            Err(StError::Chosen)
        }
    }

    /// This side had it show `shown`.
    fn shows(&mut self, shown: Shown) {
        let now = self.port.now();
        self.shown = Some(shown);
        self.here = Some(shown);
        for (_, at) in &mut self.sent {
            at.get_or_insert(now);
        }
        self.sent.push((shown, Some(now)));
    }

    /// Switch the keyboard into its live mode. `back` is the light it goes
    /// back to: sent by [`Self::close_live`], after any error, and when this
    /// is dropped. Not over a light the caller doesn't know of yet
    /// ([`StError::Chosen`]): `back` would go over it in the end.
    pub fn open_live(&mut self, back: Light) -> Result<()> {
        let steps = live::start(self.board())?;
        let back = back.fitted(self.board())?;
        self.ready(FRESH)?;
        self.nothing_new(false)?;
        if self.left.is_some() {
            // Not over an older note, which may hold another light.
            return Err(Blocked::Order(steps[0].wire[5], "an effect has to close what was left open").into());
        }
        self.journal.write(LeftOpen::Live(back))?;
        self.back = Some(back);
        let opened = self.run(&steps);
        self.or_way_out(opened)
    }

    /// Show one frame; LEDs not named are dark. Waits when the last frame
    /// began less than [`FRAME_INTERVAL`] ago. After an error the live mode
    /// is closed.
    pub fn frame(&mut self, colors: &[(u8, Rgb)]) -> Result<()> {
        if let Some(at) = self.frame_at {
            self.pause_until(at + FRAME_INTERVAL);
        }
        self.frame_at = Some(self.port.now());
        let shown = live::frame(self.board(), colors).map_err(StError::from).and_then(|steps| {
            self.ready(FRESH_LIVE)?;
            self.run(&steps)
        });
        self.or_way_out(shown)
    }

    /// Leave the live mode: the light given to [`Self::open_live`] goes out.
    /// Nothing happens when it isn't open. Another light chosen on the
    /// keyboard just now has closed it already, and stays
    /// ([`StError::LiveEnded`]).
    pub fn close_live(&mut self) -> Result<()> {
        let Some(back) = self.back.filter(|_| self.is_live()) else { return Ok(()) };
        // Whatever it says otherwise, or doesn't: this is the way out.
        if let Err(e @ (StError::LiveEnded | StError::Reset)) = self.drain() {
            return Err(e);
        }
        self.set_light(back)
    }

    /// The frames are over and nothing closes the live mode: only for a
    /// keyboard whose owner saw it go back to its own light by itself. It is
    /// the light it was opened with.
    pub fn let_live_go(&mut self) {
        let Some(back) = self.back.filter(|_| self.is_live()) else { return };
        self.talk.live_ended();
        self.shows(Shown::Effect(back));
        self.closed();
    }

    /// Store a colour for each LED named (the rest dark) and show them. What
    /// was stored before is lost.
    pub fn paint(&mut self, colors: &[(u8, Rgb)]) -> Result<()> {
        self.store(colors, true)
    }

    /// [`Self::paint`], but not over a light chosen on the keyboard that the
    /// caller doesn't know of yet ([`StError::Chosen`]).
    pub fn paint_unless_chosen(&mut self, colors: &[(u8, Rgb)]) -> Result<()> {
        self.store(colors, false)
    }

    fn store(&mut self, colors: &[(u8, Rgb)], over_all: bool) -> Result<()> {
        let steps = paint::store(self.board(), colors)?;
        self.ready(FRESH)?;
        self.nothing_new(over_all)?;
        if self.is_live() || self.left.is_some() {
            return Err(Blocked::Order(steps[0].wire[5], "an effect has to close what is open").into());
        }
        self.journal.write(LeftOpen::Painting)?;
        // A failed write ends the connection, and the note stays for the
        // next one.
        self.run(&steps)?;
        self.shows(Shown::Painted);
        self.closed();
        Ok(())
    }

    /// Make `key` of the base layer act as `code` (HID usages, or the
    /// maker's media numbers: [`keys::MEDIA`]).
    pub fn assign_key(&mut self, key: u8, code: u8) -> Result<()> {
        let steps = keys::assign(self.board(), key, code)?;
        self.ready(FRESH)?;
        self.run(&steps)
    }

    /// Make `key` of the base layer play `steps`, `times` times over.
    pub fn assign_macro(&mut self, key: u8, times: u8, steps: &[MacroKey]) -> Result<()> {
        let steps = macros::assign(self.board(), key, times, steps)?;
        self.ready(FRESH)?;
        self.run(&steps)
    }

    /// Write the AK820's key table: the keys of `changed` act as what they
    /// are given (at most [`table::MOST`]), **every other key is its own
    /// again, and macros are gone**, whoever assigned them. Empty, it is the
    /// way back.
    ///
    /// `cut`: a table begun before, on this connection or an earlier one, was
    /// not seen to go out whole. It is closed first, as the page does, or the
    /// new one would begin in the middle of it.
    ///
    /// A packet that isn't taken within [`TABLE_PACKET_WAIT`] is called off;
    /// after [`TABLE_REST`] the table is closed and sent from its first
    /// packet, [`TABLE_ATTEMPTS`] times in all, and then no more. (The page
    /// goes on with the rest after its last try, over a part that may be
    /// incomplete. That is not done here.) The keyboard confirms nothing:
    /// `Ok` says that the packets were taken, not that the keys changed.
    ///
    /// Before this is called, the caller has to write down that a table is
    /// being written: if the app goes down in the middle, the next connection
    /// has to know (`cut`), and send one whole.
    pub fn write_table(
        &mut self,
        changed: &BTreeMap<u8, u8>,
        mut cut: bool,
    ) -> std::result::Result<(), TableNotWritten> {
        let untouched = |why| TableNotWritten { why, touched: false };
        let steps = table::write(self.board(), changed).map_err(|e| untouched(e.into()))?;
        let close = table::close(self.board()).map_err(|e| untouched(e.into()))?;
        self.usable().map_err(untouched)?;
        let before = self.writes;
        let mut left = TABLE_ATTEMPTS;
        loop {
            if cut {
                // Before anything else is asked of it, too.
                self.quiet_until = self.quiet_until.max(self.port.now() + TABLE_REST);
                self.pause_until(self.quiet_until);
            }
            let sent = self.ready(FRESH).and_then(|()| {
                if cut {
                    self.talk = Talk::after_cut_table(self.board());
                    self.run(std::slice::from_ref(&close))?;
                }
                self.run(&steps)
            });
            let Err(why) = sent else { return Ok(()) };
            left -= 1;
            // The packet that got stuck counts: it may have arrived.
            let touched = self.writes != before || self.broken;
            if left == 0 || !matches!(why, StError::Transport(TransportError::WriteStalled(_))) {
                return Err(TableNotWritten { why, touched });
            }
            tracing::warn!(left, "key table not taken, sent again: {why}");
            // Called off, not pending: the channel is as good as before.
            self.broken = false;
            cut = true;
        }
    }

    /// Give `key` its own function back: no other key's code, no macro.
    pub fn reset_key(&mut self, key: u8) -> Result<()> {
        self.assign_key(key, key)
    }

    /// `result`, after leaving the live mode if it is an error. What went
    /// wrong first is what the caller hears.
    fn or_way_out(&mut self, result: Result<()>) -> Result<()> {
        if result.is_err() {
            self.leave();
        }
        result
    }

    fn leave(&mut self) {
        match self.close_live() {
            Ok(()) => {
                // Not one packet of it went out.
                if !self.broken && self.back.is_some() {
                    self.closed();
                }
            }
            Err(StError::LiveEnded) => {}
            Err(e) => tracing::warn!("live light not closed, left to the next connection: {e}"),
        }
    }

    /// Nothing is open on the keyboard any more.
    fn closed(&mut self) {
        self.back = None;
        self.left = None;
        self.journal.clear();
    }

    /// Send a sequence, its silences kept. All of it passes the guard before
    /// the first packet goes: nothing stops half-way for that.
    fn run(&mut self, steps: &[Step]) -> Result<()> {
        self.usable()?;
        let mut talk = self.talk.clone();
        steps.iter().try_for_each(|s| talk.pass(&s.wire).map(|_| ()))?;
        steps.iter().try_for_each(|s| self.send(&s.wire, Duration::from_millis(s.pause_ms.into())).map(|_| ()))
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
        self.writes += u64::from(!packet.is_read());
        self.quiet_until = self.port.now() + silence.max(MIN_GAP);
        Ok(packet)
    }

    fn pause_until(&mut self, until: Instant) {
        let left = until.saturating_duration_since(self.port.now());
        if !left.is_zero() {
            self.port.pause(left);
        }
    }

    /// The one way a report comes in.
    fn receive(&mut self, time: Duration) -> Result<Option<Vec<u8>>> {
        let report = self.port.read(time)?;
        if let Some(report) = &report {
            self.keep(report);
        }
        Ok(report)
    }

    fn keep(&mut self, report: &[u8]) {
        if self.replies.len() < MAX_REPLIES && !self.replies.iter().any(|r| r == report) {
            self.replies.push(report.to_vec());
        }
    }

    /// Wait up to `time` for a status report; others are dropped.
    fn next_status(&mut self, time: Duration) -> Result<Option<Status>> {
        let until = self.port.now() + time;
        loop {
            let left = until.saturating_duration_since(self.port.now());
            let Some(report) = self.receive(left)? else { return Ok(None) };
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
        let Some(mut status) = Status::parse(self.board(), report) else {
            tracing::debug!(head = ?&report[..report.len().min(5)], "unexpected report skipped");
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
            self.here = None;
            self.sent.clear();
            self.heard.clear();
            self.closed();
            return Err(StError::Reset);
        }
        match status.shown {
            // The mode this side opened, said back.
            None | Some(Shown::Live) => {}
            // What this side had it show, now or a moment ago, said back, or
            // the light it goes back to.
            Some(s)
                if self.here == Some(s)
                    || self.sent.iter().any(|(sent, _)| *sent == s)
                    || (self.is_live() && self.back.map(Shown::Effect) == Some(s)) =>
            {
                status.shown = None;
            }
            Some(s @ Shown::Effect(light)) => {
                // Chosen by whoever sits there.
                self.shown = Some(s);
                self.here = None;
                self.sent.clear();
                self.heard.push(light);
                if self.is_live() {
                    self.talk.live_ended();
                    self.closed();
                    return Err(StError::LiveEnded);
                }
            }
            // No light that could be set again: the mode is left the sure way
            // ([`Self::frame`]).
            Some(Shown::Painted | Shown::Unknown(_)) if self.is_live() => return Err(StError::Unclear),
            Some(s) => self.shown = Some(s),
        }
        Ok(Some(status))
    }

    /// Take in the reports already waiting.
    fn drain(&mut self) -> Result<()> {
        self.usable()?;
        for _ in 0..64 {
            let Some(report) = self.receive(Duration::ZERO)? else {
                // All it said so far has been read: what is said back of an
                // older light would have been in there.
                let now = self.port.now();
                self.sent.retain(|(_, at)| at.is_none_or(|at| now.saturating_duration_since(at) <= ECHO));
                break;
            };
            self.note(&report)?;
        }
        Ok(())
    }
}

/// Whoever had it forgot to close the live mode, or never got to it.
impl Drop for Keyboard {
    fn drop(&mut self) {
        if self.is_live() && !self.broken {
            self.leave();
        }
    }
}
