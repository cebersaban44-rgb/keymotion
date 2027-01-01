//! Driver for AJAZZ's "AA" command family: the AK980 PRO on firmware 769
//! (USB 0C45:8039). Protocol: `kb_protocol::aa` and the protocol notes.
//!
//! What firmware 769 does with each command comes from its code (protocol
//! notes §F); the simulator ([`sim`]) models it.
//!
//! * Every packet runs [`kb_protocol::aa::guard::guard`] right before it is
//!   written: FF68 requests in [`exchange`], FF67 screen packets in
//!   [`screen_exchange`]. It keeps every write inside its table (a write
//!   past it erases firmware code). Keymap tables are also checked as a
//!   whole against the fresh read they were built from.
//! * Nothing is read before the device information (`10`) was answered,
//!   and nothing is written before a full read ([`AaKeyboard::read_all`])
//!   passed the sanity gate ([`check_sanity`]). A reset notice (`55 FC 05`),
//!   an unfinished full read, an unfinished write or a write that did not
//!   read back closes the gate again, and a reset stops the operation it
//!   arrives in before its next write.
//! * The keyboard drops writes, echoing them all the same, during its
//!   power-on animation and its reset blink: no write goes before
//!   [`SETTLE`] has passed since the channel was opened or the last reset
//!   notice, and every table write is read back. One that did not land
//!   closes the gate and the keyboard is read again at once.
//! * Some keyboards of the family have no Fn layer to report, no lights or
//!   no macros, and leave the command that reads them unanswered
//!   ([`Section`]). On a keyboard known only from its maker's list
//!   ([`AaLayout::may_lack`]) such a section is closed and the rest works;
//!   the keyboard must have answered before and after it.
//! * Settings live in flash pages that a write erases only when a chunk
//!   starts on the page: tables are read fresh, changed only where asked
//!   and written whole, once, from address 0 upwards; unchanged tables are
//!   not written.
//! * Of the keyboard's own options (`21`) only the sleep time and the key
//!   response time change, on keyboards whose maker's driver offers them
//!   ([`AaLayout::options`]), in a block this project knows, read right
//!   before ([`AaKeyboard::write_options`]).
//! * What magnetic switches are set to (`17`) is only read, where the model
//!   has such switches: for the backup, and around the first save of each
//!   table to see that it is still the same ([`MagneticWatch`]). A keyboard
//!   that doesn't give it gets one short try per channel, and loses nothing.
//! * The effect does not read back as written: a read reports modes 0, 20,
//!   21 and 128 all as 0, and any colour an effect write set as `FF FF FF`
//!   with colour mode 1. The driver knows the mode and the colour only when
//!   it wrote them itself or the read-back tells them
//!   ([`EffectRead::mode_known`], [`EffectRead::color_known`]), and never
//!   writes a colour it could not trust: the caller supplies it.
//! * Real-time frames (`32`) are RAM only and show in any effect mode: they
//!   need no sanity gate and change nothing, only a keyboard that answered
//!   as this one and is not in its write-drop window.
//! * After a screen upload stopped part-way, FF68 stays silent for
//!   [`UPLOAD_COOLDOWN`] and then sends one device-information request
//!   before anything else ([`AaError::UploadInterrupted`]). Keep the same
//!   [`AaKeyboard`] across a reopen of the screen channel, or the rule is
//!   lost.
//! * The app names keys by LED number; the driver translates through the
//!   model's [`AaLayout`].
//! * A failed write leaves that HID channel unusable (hidapi keeps the
//!   write pending): on [`AaError::needs_reopen`], reopen it and read
//!   everything again.

mod channel;
mod layout;
#[cfg(test)]
mod screen_tests;
#[cfg(any(test, feature = "sim"))]
pub mod sim;
mod snapshot;
#[cfg(test)]
mod tests;

pub use channel::open_channel;
pub use kb_protocol::aa::effect::{AaEffect, EffectColor};
pub use kb_protocol::aa::info::DeviceInfo;
pub use kb_protocol::aa::keymap::Binding;
pub use kb_protocol::aa::macros::AaMacroEntry;
pub use kb_protocol::aa::options::{Change as OptionsChange, Options, Pick as OptionsPick};
pub use layout::{AaLayout, LayoutError, LayoutKey, Lights, KNOB_SLOTS};
pub use snapshot::{
    broken_macros, check as check_sanity, check_reasons, closing_reasons, AaSnapshot, ColorRecord, DeviceRecord, Hex,
    MacroBlock, Reason as SanityReason, Section, PARTS, READ_LEVEL_MAX,
};

use kb_protocol::aa::guard::{self, Blocked, Channel};
use kb_protocol::aa::{
    clock, cmd, effect, frame, info, keymap, macros, magnetic, notify, options, perkey, realtime, screen, CodecError,
};
use kb_protocol::sonix::keymap::{KeyAction, Layer};
use kb_protocol::sonix::macros::MacroStep;
use kb_protocol::sonix::screen::ScreenAnimation;
use kb_protocol::sonix::{caps, ClockTime, EffectSettings, Rgb};
use kb_transport::hid::HidChannel;
use kb_transport::TransportError;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Tries per request before giving up.
pub const ATTEMPTS: usize = 3;

/// The default wait for a reply.
const DEFAULT_TIMEOUT_MS: u32 = 500;

/// How long the keyboard has for each packet of its magnetic settings, asked
/// for once: an AK980 MAX took 4 ms (another project's measurement)...
const MAGNETIC_PACKET_MS: u32 = 300;
/// ... and for all of them. What is not there by then is done without.
const MAGNETIC_TABLE: Duration = Duration::from_secs(1);

/// How long to wait for a reply (AJAZZ's WebHID driver: 500 ms, longer for
/// the big writes, 50 ms per real-time chunk).
pub fn timeout_ms(c: u8) -> u32 {
    match c {
        cmd::SET_KEYMAP | cmd::SET_FN_KEYMAP => 1000,
        cmd::SET_PER_KEY | cmd::SCREEN => 2000,
        cmd::REALTIME => realtime::CHUNK_TIMEOUT_MS,
        _ => DEFAULT_TIMEOUT_MS,
    }
}

/// [`timeout_ms`] on a board reporting `frame_version`: version 1 raises
/// only the 500 ms default to 2 s (AJAZZ's WebHID driver).
pub fn timeout_ms_for(c: u8, frame_version: u8) -> u32 {
    match timeout_ms(c) {
        DEFAULT_TIMEOUT_MS if frame_version == 1 => 2000,
        t => t,
    }
}

/// How long the command channel stays silent after a screen upload stopped
/// part-way. The keyboard has no command that ends an upload, nobody has
/// measured how long it waits for the missing packets, and command traffic
/// during an upload reset a sibling board's USB: well above the 2 s the
/// WebHID driver allows a packet.
pub const UPLOAD_COOLDOWN: Duration = Duration::from_secs(5);

/// How long after its channel was opened or it reported a reset the
/// keyboard is not sent a write. Firmware 769 echoes but skips every write
/// during its power-on animation and its reset blink, and ignores frames
/// during the reset; nobody has timed either light show, both are short.
pub const SETTLE: Duration = Duration::from_secs(5);

/// How long after a keymap write the options are left alone: another
/// project saw firmware 769 echo an options write right after one and not do
/// it (evidence level K0; the read-back would tell).
const OPTIONS_AFTER_KEYS: Duration = Duration::from_secs(2);

/// The USB device the channels belong to, as the OS reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsbIdentity {
    /// SONiX's (`0C45`) on most of the family; many brands use their own.
    pub vid: u16,
    pub pid: u16,
    /// `bcdDevice`: the firmware version.
    pub release: u16,
}

impl UsbIdentity {
    /// Whether device information naming `vid` can be this keyboard's: the
    /// USB device's own vendor id, or SONiX's (the firmware's template).
    pub fn names_vendor(&self, vid: u16) -> bool {
        vid == self.vid || vid == crate::detect::SONIX_VID
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AaError {
    #[error(transparent)]
    Transport(#[from] TransportError),
    #[error("only {written} of {expected} bytes were written")]
    ShortWrite { written: usize, expected: usize },
    #[error("no answer to command 0x{cmd:02X}")]
    Timeout { cmd: u8 },
    #[error("the keyboard echoed different data for command 0x{cmd:02X}")]
    Mismatch { cmd: u8 },
    #[error("blocked by the safety guard: {0}")]
    Blocked(#[from] Blocked),
    #[error("the keyboard does not look as expected, so nothing is written: {}", .0.join("; "))]
    NotSane(Vec<String>),
    #[error("not supported on this keyboard: {0}")]
    Unsupported(&'static str),
    /// Live frames only: the keyboard ignores writes for a while after it
    /// was opened or reset ([`SETTLE`]).
    #[error("the keyboard was just switched on or reset and ignores writes for another {wait_ms} ms")]
    Settling { wait_ms: u64 },
    #[error(
        "{macros} macros with {entries} steps take {bytes} bytes; the keyboard takes {limit} \
         (and at most 99 macros)"
    )]
    TooLarge { macros: usize, entries: usize, bytes: usize, limit: usize },
    #[error("the {what} read back differs from what was written")]
    Readback { what: &'static str },
    #[error("invalid value: {0}")]
    Invalid(CodecError),
    #[error("LED {0} is not a key of this keyboard")]
    UnknownLed(u8),
    #[error(transparent)]
    Layout(#[from] LayoutError),
    #[error("channel not usable: {0}")]
    Channel(String),
    #[error("screen upload cancelled after {done} of {total} parts")]
    Cancelled { done: usize, total: usize },
    #[error(
        "the keyboard does not report its effect colour (it reads back white after any write); \
         the colour to write has to be given"
    )]
    ColorUnknown,
    #[error("a screen upload stopped part-way; no commands for another {wait_ms} ms")]
    UploadInterrupted { wait_ms: u64 },
    #[error("the picture is for a screen of another size: {width}×{height}")]
    OtherScreen { width: usize, height: usize },
    /// A restore failed while writing `section`; `report` holds what was
    /// written before it (complete sections only; `section` itself may be
    /// partly written).
    #[error("the restore stopped while writing the {section} ({}): {error}", wrote(.report))]
    RestoreIncomplete { section: &'static str, report: RestoreReport, error: Box<AaError> },
}

fn wrote(report: &RestoreReport) -> String {
    match report.written.as_slice() {
        [] => "nothing written before".into(),
        done => format!("already written: {}", done.join(", ")),
    }
}

impl AaError {
    /// The channel that failed must be dropped and opened again before it
    /// is used (a write failed or stalled; hidapi keeps it pending).
    pub fn needs_reopen(&self) -> bool {
        match self {
            Self::Transport(_) | Self::ShortWrite { .. } => true,
            Self::RestoreIncomplete { error, .. } => error.needs_reopen(),
            _ => false,
        }
    }
}

impl From<CodecError> for AaError {
    fn from(e: CodecError) -> Self {
        match e {
            CodecError::Unsupported(what) => Self::Unsupported(what),
            CodecError::TooLarge { macros, entries, bytes, limit } => Self::TooLarge { macros, entries, bytes, limit },
            other => Self::Invalid(other),
        }
    }
}

pub type Result<T> = std::result::Result<T, AaError>;

/// One "AA" collection: output reports out, input reports in. Implemented
/// by the HID channel (FF68 and FF67 alike) and by the simulator.
pub trait OutputPort {
    /// Write one output report (report ID first); returns the bytes
    /// written. Never a feature report.
    fn write(&mut self, report: &[u8]) -> Result<usize>;
    /// Wait up to `timeout_ms` for one input report (64 bytes, no report
    /// ID); `None` when none came.
    fn read(&mut self, timeout_ms: u32) -> Result<Option<Vec<u8>>>;
    /// Drop input reports already queued; returns how many.
    fn drain(&mut self) -> usize {
        let mut n = 0;
        while n < 64 && matches!(self.read(0), Ok(Some(_))) {
            n += 1;
        }
        n
    }
}

impl OutputPort for HidChannel {
    fn write(&mut self, report: &[u8]) -> Result<usize> {
        Ok(self.write_output(report)?)
    }
    fn read(&mut self, timeout_ms: u32) -> Result<Option<Vec<u8>>> {
        match self.read_input(frame::WIRE_LEN, timeout_ms.min(i32::MAX as u32) as i32) {
            Ok(mut r) => {
                // Windows leaves the report ID out of unnumbered reports;
                // drop it should a backend keep it.
                if r.len() == frame::WIRE_LEN && r[0] == 0 {
                    r.remove(0);
                }
                Ok(Some(r))
            }
            Err(TransportError::Timeout(_)) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
}

/// Reports that were not the awaited reply.
#[derive(Debug, Default)]
struct Watch {
    unexpected: u64,
    /// Of those, the keyboard's own notices (`55 FA`, `55 FB`, `55 FC`).
    notices: u64,
    resets: u64,
    /// Write packets that have gone out ([`AaKeyboard::writes_sent`]).
    sent: u64,
}

impl Watch {
    fn note(&mut self, report: &[u8]) {
        self.unexpected += 1;
        let notice = notify::notice(report);
        if notice.is_some() {
            self.notices += 1;
        }
        if notice == Some(notify::Notice::Reset) {
            self.resets += 1;
        }
        tracing::debug!(?notice, head = ?&report[..report.len().min(8)], "unexpected report skipped");
    }
}

/// Whether the keyboard gives its magnetic settings (`17`), since the channel
/// was opened.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MagneticState {
    /// No full read got that far, or the model has no magnetic switches.
    #[default]
    NotAsked,
    Given,
    /// No answer, or not a whole one in time.
    Silent,
    /// One value all through, `00` or `FF`: what a firmware that doesn't know
    /// the command makes of it (it sends the request back), or nothing.
    Blank,
    /// The keyboard stopped answering, or went, when it was asked: now, or on
    /// an earlier connection ([`AaKeyboard::leave_magnetic_out`]).
    LeftOut,
}

/// The magnetic settings since the channel was opened, and around the first
/// save of each table of keys and macros. Keymotion never writes them, so
/// they should never change with one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MagneticWatch {
    pub state: MagneticState,
    /// Saves they were read before and after: what was saved.
    pub compared: Vec<&'static str>,
    /// Those after which they were not the same, with the slots of the keymap
    /// they changed in.
    pub changed: Vec<(&'static str, Vec<u8>)>,
}

/// How long an answer is waited for.
#[derive(Debug, Clone, Copy)]
struct Patience {
    /// Tries per packet...
    attempts: usize,
    /// ... each this long...
    timeout_ms: u32,
    /// ... and none after this.
    until: Option<Instant>,
}

/// The reply a request waits for.
struct Expect<'a> {
    cmd: u8,
    /// The chunk's address (FF68 replies echo it).
    addr: u16,
    /// What a write's echo must repeat.
    echo: Option<&'a [u8]>,
    /// How often the request goes out while it stays away.
    attempts: usize,
}

fn is_reply(report: &[u8], expect: &Expect<'_>) -> bool {
    frame::parse_reply(report).is_some_and(|r| r.cmd == expect.cmd && r.addr == expect.addr)
}

/// The one way an FF68 request reaches the keyboard: guard it, write it,
/// wait for its reply (matched by command and address; anything else is
/// skipped and counted), up to [`Expect::attempts`] times. A failed write is
/// returned at once: the channel must be reopened. A write whose echo stays
/// away after the keyboard reported a reset is not sent again: what it
/// would be written over is not what was read.
fn exchange<P: OutputPort>(
    port: &mut P,
    wire: &[u8],
    expect: &Expect<'_>,
    timeout_ms: u32,
    watch: &mut Watch,
) -> Result<Vec<u8>> {
    guard::guard(Channel::Command, wire)?;
    let resets = watch.resets;
    for attempt in 0..expect.attempts {
        if expect.echo.is_some() && watch.resets != resets {
            return Err(AaError::NotSane(vec![RESET_REASON.into()]));
        }
        let written = port.write(wire)?;
        if written != wire.len() {
            return Err(AaError::ShortWrite { written, expected: wire.len() });
        }
        watch.sent += u64::from(expect.echo.is_some());
        let deadline = Instant::now() + Duration::from_millis(timeout_ms.into());
        loop {
            let left = deadline.saturating_duration_since(Instant::now()).as_millis() as u32;
            let Some(r) = port.read(left)? else { break };
            if is_reply(&r, expect) {
                if let Some(sent) = expect.echo {
                    if r.get(frame::HEADER_LEN..frame::HEADER_LEN + sent.len()) != Some(sent) {
                        return Err(AaError::Mismatch { cmd: expect.cmd });
                    }
                }
                return Ok(r);
            }
            watch.note(&r);
            if Instant::now() >= deadline {
                break;
            }
        }
        tracing::debug!(cmd = expect.cmd, attempt, "no reply");
    }
    Err(AaError::Timeout { cmd: expect.cmd })
}

/// Read a keyboard's device information (`10`) and nothing else, for a
/// keyboard no model file drives (plan Konu 3.4): the "AA"-shaped one the
/// user asked to read ("Read its identity"), whose answer goes into the
/// support request. One guarded request of the read list, no reply skipped
/// as an error, no other command before or after: the keyboard is not
/// connected as a driven one, and nothing on it changes. A keyboard of the
/// "04 xx" family never gets here (its collections have another shape).
pub fn read_identity<P: OutputPort>(port: &mut P) -> Result<DeviceInfo> {
    port.drain();
    let chunk =
        frame::chunks(info::LEN, 0, true).into_iter().next().ok_or(AaError::Invalid(CodecError::Malformed("chunk")))?;
    let wire = frame::wire(&frame::request(cmd::DEVICE_INFO, &chunk, 0, &[]));
    let expect = Expect { cmd: cmd::DEVICE_INFO, addr: chunk.addr, echo: None, attempts: ATTEMPTS };
    let reply = exchange(port, &wire, &expect, timeout_ms(cmd::DEVICE_INFO), &mut Watch::default())?;
    let data = reply
        .get(frame::HEADER_LEN..frame::HEADER_LEN + usize::from(chunk.len))
        .ok_or(AaError::Invalid(CodecError::Malformed("reply")))?;
    Ok(DeviceInfo::parse(data)?)
}

fn is_screen_ack(report: &[u8]) -> bool {
    report.get(..2) == Some(&screen::ACK[..2])
}

/// Wait up to `timeout_ms` for one FF67 answer.
fn wait_screen_ack<D: OutputPort>(display: &mut D, timeout_ms: u32, watch: &mut Watch) -> Result<bool> {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms.into());
    loop {
        let left = deadline.saturating_duration_since(Instant::now()).as_millis() as u32;
        let Some(r) = display.read(left)? else { return Ok(false) };
        if is_screen_ack(&r) {
            return Ok(true);
        }
        watch.note(&r);
        if Instant::now() >= deadline {
            return Ok(false);
        }
    }
}

/// Drop what FF67 has queued; returns how many of them were answers.
fn drain_screen_acks<D: OutputPort>(display: &mut D, watch: &mut Watch) -> Result<usize> {
    let mut acks = 0;
    for _ in 0..64 {
        let Some(r) = display.read(0)? else { break };
        if is_screen_ack(&r) {
            acks += 1;
        } else {
            watch.note(&r);
        }
    }
    Ok(acks)
}

/// The one way a screen packet reaches FF67. Its answer `55 41 00 01` names
/// no packet, so answers are counted, not matched: whatever was queued
/// before the packet is dropped first, a resent packet's late answers are
/// dropped before the resend, and every copy sent gets its answer consumed
/// (bounded wait) before the next packet. Returns the stale answers dropped.
fn screen_exchange<D: OutputPort>(display: &mut D, wire: &[u8], watch: &mut Watch) -> Result<usize> {
    guard::guard(Channel::Display, wire)?;
    let mut stale = drain_screen_acks(display, watch)?;
    let mut outstanding = 0usize;
    let mut answered = false;
    for attempt in 0..ATTEMPTS {
        if attempt > 0 {
            let late = drain_screen_acks(display, watch)?;
            stale += late;
            outstanding = outstanding.saturating_sub(late);
        }
        let written = display.write(wire)?;
        if written != wire.len() {
            return Err(AaError::ShortWrite { written, expected: wire.len() });
        }
        outstanding += 1;
        if wait_screen_ack(display, screen::ACK_TIMEOUT_MS, watch)? {
            outstanding -= 1;
            answered = true;
            break;
        }
        tracing::debug!(attempt, "no screen answer");
    }
    if !answered {
        return Err(AaError::Timeout { cmd: cmd::SCREEN });
    }
    while outstanding > 0 && wait_screen_ack(display, screen::ACK_TIMEOUT_MS, watch)? {
        outstanding -= 1;
    }
    Ok(stale)
}

/// What a screen upload measured.
#[derive(Debug, Clone)]
pub struct AaScreenReport {
    pub packets: usize,
    /// Input reports already queued on FF67 before the upload.
    pub drained: usize,
    /// Answers dropped because they came before their packet or belonged to
    /// a resent copy.
    pub stale_acks: usize,
    /// Write-to-answer time of every packet.
    pub packet_times: Vec<Duration>,
}

/// The effect as read: levels and direction always; the mode only when
/// [`Self::mode_known`], the colour and colour mode only when
/// [`Self::color_known`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectRead {
    /// The read-back, with the mode and colour this driver wrote when the
    /// read-back agrees with its write.
    pub effect: AaEffect,
    /// False when the read-back shows the custom-colour quirk (`FF FF FF`,
    /// colour mode 1) and the driver did not write the colour itself: the
    /// keyboard may show anything.
    pub color_known: bool,
    /// False when the read-back's mode is 0 and the driver did not write
    /// the mode itself: the keyboard is off or in mode 20, 21 or 128, which
    /// all read back as 0. Nothing on the keyboard tells which.
    pub mode_known: bool,
}

impl EffectRead {
    /// The colour and colour mode, when known.
    pub fn color(&self) -> Option<EffectColor> {
        self.color_known.then(|| self.effect.color_part())
    }

    /// The effect as the app describes it; its colour and rainbow flag mean
    /// nothing unless [`Self::color_known`].
    pub fn settings(&self) -> EffectSettings {
        self.effect.to_settings()
    }
}

/// A slot a restore left as the keyboard has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptSlot {
    pub layer: Layer,
    pub slot: u8,
    /// The key's LED, when the slot is a key of the layout.
    pub led: Option<u8>,
    /// What the backup holds there.
    pub backup: [u8; 4],
    /// Why it was not written.
    pub reason: String,
}

/// What a restore did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RestoreReport {
    /// Backup entries that were not written (a firmware function, a host
    /// program, anything this driver never writes, or a factory firmware
    /// function a cleared slot would bring back): the keyboard keeps its own.
    pub kept: Vec<KeptSlot>,
    /// The sections written (unchanged ones are not).
    pub written: Vec<&'static str>,
    /// The backup could not tell its effect mode (it read 0: off or a
    /// per-key mode) and the keyboard showed another, so the mode written
    /// was chosen from the backup's per-key table: 128 when it lights a
    /// key, off otherwise.
    pub effect_mode_guessed: bool,
    /// The backup's effect, when the keyboard doesn't have it: an earlier
    /// version offered it, and it is left out.
    pub effect_left: Option<u8>,
    /// The light went back as off, which the backup says with another number
    /// than 0 ([`Lights::is_off`]).
    pub effect_off: bool,
    /// The effect was left out because nobody knows for certain what the
    /// backup says of it ([`AaKeyboard::light_is_right`]).
    pub effect_unsure: bool,
    /// Sections left alone because the keyboard or the backup does not have
    /// them ([`Section`]).
    pub lacking: Vec<Section>,
}

const RESET_REASON: &str = "the keyboard reported a reset (55 FC 05); read it again before writing";
const READBACK_REASON: &str = "a write did not read back as written; the keyboard is read again before the next one";
const NOTHING_READ: &str = "nothing has been read from the keyboard yet";
const INFO_UNANSWERED: &str = "the device information (10) went unanswered; read it again before writing";

/// The colour stored with per-key mode when the real one is unknown: white,
/// one colour, the web hub's reset default. Per-key mode does not show it;
/// it is what a later switch to a one-colour mode starts from, so it is a
/// visible one rather than black.
pub const NEUTRAL_COLOR: EffectColor = EffectColor { color: [0xFF, 0xFF, 0xFF], color_mode: 0 };
const NO_FACTORY_FN: &str =
    "the keyboard does not report its Fn layer's factory functions, so the layer is not changed";
/// An effect its maker's driver doesn't show for the keyboard.
const NO_SUCH_EFFECT: &str = "the keyboard doesn't have this effect";
const UNFINISHED_READ: &str = "the last full read of the keyboard did not finish";
const UNFINISHED_WRITE: &str = "a write to the keyboard did not finish; read it again before writing";

/// Levels in range for a write to a keyboard whose highest is `top`. Reads
/// may show others (0, or 6 where the maker's driver stops at 5: other
/// tools, sibling boards).
///
/// A level no keyboard has is how an MK87 reads back a 0 (255, another
/// project's measurement): the lowest. A direction or colour mode nobody
/// knows becomes the first.
pub fn levels_in_range(e: AaEffect, top: u8) -> AaEffect {
    let fit = |v: u8| if v > READ_LEVEL_MAX { effect::MIN_LEVEL } else { v.clamp(effect::MIN_LEVEL, top) };
    AaEffect {
        brightness: fit(e.brightness),
        speed: fit(e.speed),
        direction: if e.direction > effect::MAX_DIRECTION { 0 } else { e.direction },
        color_mode: e.color_mode.min(1),
        ..e
    }
}

/// What a log line says of a write that read back otherwise. The effect and
/// the settings whole, colours slot by slot. Of the keys the slots and the
/// kind of entry alone, and of the macros only where: what somebody put on
/// their keys is not for a log.
fn difference(what: &str, wrote: &[u8], read: &[u8]) -> String {
    const SHOWN: usize = 8;
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(" ");
    if what == "macros" || wrote.len() != read.len() {
        let differ = wrote.iter().zip(read).filter(|(w, r)| w != r).count();
        let first = wrote.iter().zip(read).position(|(w, r)| w != r);
        return format!("{} bytes written, {} read, {differ} differ, the first at {first:?}", wrote.len(), read.len());
    }
    if wrote.len() != keymap::LEN {
        return format!("wrote {} / read {}", hex(wrote), hex(read));
    }
    let kind = |e: &[u8]| match e {
        [0, 0, 0, 0] => "zeros".to_string(),
        e => format!("page {:02X}", e[0]),
    };
    let slots: Vec<String> = wrote
        .chunks(4)
        .zip(read.chunks(4))
        .enumerate()
        .filter(|(_, (w, r))| w != r)
        .map(|(i, (w, r))| match what {
            "keymap" => format!("{i}: {} / {}", kind(w), kind(r)),
            _ => format!("{i}: {} / {}", hex(w), hex(r)),
        })
        .collect();
    format!("{} slots differ (wrote / read): {}", slots.len(), slots[..slots.len().min(SHOWN)].join(", "))
}

/// Whether a keymap entry is an action the app writes, and not zeros.
fn is_plain(entry: [u8; 4]) -> bool {
    matches!(keymap::decode(entry), Binding::Action(a) if a != KeyAction::Default)
}

/// Whether `read`, which is not what `e` reads back as, differs from it in
/// a sixth level alone.
fn only_sixth_differs(e: &AaEffect, read: &AaEffect) -> bool {
    let level = |sent: u8, read: u8| if sent > effect::MAX_LEVEL { sent } else { read };
    let (brightness, speed) = (level(e.brightness, read.brightness), level(e.speed, read.speed));
    e.matches_readback(&AaEffect { brightness, speed, ..*read })
}

fn layer_commands(layer: Layer) -> (u8, u8) {
    match layer {
        Layer::Base => (cmd::KEYMAP, cmd::SET_KEYMAP),
        Layer::Fn => (cmd::FN_KEYMAP, cmd::SET_FN_KEYMAP),
    }
}

/// Whether a table read back as `table` was written over `fresh`: a slot
/// written as `00 00 00 00` may read back as its factory entry (the
/// firmware fills it in; measured on the MK87). A slot repaired from erased
/// flash only has to be erased no more: the factory entry the firmware puts
/// there may be one the app does not know (the knob's, on the base layer).
///
/// A slot that is no key of the keyboard (`is_key`) may read otherwise, only
/// not erased, which is a write that stopped part-way: an NUT87 puts a mark of
/// its own into the last one.
fn keymap_matches(fresh: &[u8], table: &[u8], back: &[u8], factory: &[u8], is_key: impl Fn(u8) -> bool) -> bool {
    back.len() == table.len()
        && (0..keymap::SLOTS as u8).all(|s| {
            let (f, t, b) = (keymap::entry(fresh, s), keymap::entry(table, s), keymap::entry(back, s));
            t == b
                || (!is_key(s) && b != keymap::ERASED)
                || (t == [0; 4] && b == keymap::entry(factory, s))
                || (t == [0; 4] && f == keymap::ERASED && b != keymap::ERASED)
        })
}

/// Whether a per-key table read back as `table` was written: every key's
/// entry with its own index and its colour, which may have moved by a step
/// or two (an MK87 makes 253 of 255). Slots that are no key don't count.
fn colors_match(table: &[u8], back: &[u8], is_key: impl Fn(u8) -> bool) -> bool {
    const STEPS: u8 = 2;
    let near = |t: &[u8], b: &[u8]| t[0] == b[0] && t[1..].iter().zip(&b[1..]).all(|(t, b)| t.abs_diff(*b) <= STEPS);
    back.len() == table.len()
        && table.chunks_exact(4).zip(back.chunks_exact(4)).enumerate().all(|(s, (t, b))| !is_key(s as u8) || near(t, b))
}

/// What a save that counts read back otherwise, for the log.
fn note_rest(what: &'static str, table: &[u8], back: &[u8]) {
    if table != back {
        tracing::info!("the {what} was saved; besides, {}", difference(what, table, back));
    }
}

/// Note a restore section as written, or turn its failure into
/// [`AaError::RestoreIncomplete`] with what was written before it.
fn record(report: &mut RestoreReport, section: &'static str, r: Result<()>) -> Result<()> {
    match r {
        Ok(()) => {
            report.written.push(section);
            Ok(())
        }
        Err(error) => {
            Err(AaError::RestoreIncomplete { section, report: std::mem::take(report), error: Box::new(error) })
        }
    }
}

/// The mode a read of `raw` leaves unsaid that `read` knows: `Some` only
/// when the read-back says 0 and the driver knows which of 0, 20, 21 and
/// 128 it is ([`AaSnapshot::effect_mode`]).
fn known_mode(raw: &[u8], read: EffectRead) -> Option<u8> {
    (read.mode_known && raw.first() == Some(&0)).then_some(read.effect.mode)
}

/// Every slot of `table` that holds erased flash ([`keymap::ERASED`]) set
/// to `00 00 00 00`: the firmware fills in the factory entry.
fn repair_erased(table: &mut [u8]) {
    for slot in 0..keymap::SLOTS as u8 {
        if keymap::entry(table, slot) == keymap::ERASED {
            keymap::set_entry(table, slot, [0; 4]);
        }
    }
}

/// `e` as a read reports it: modes 0, 20, 21 and 128 as 0.
fn reads_as(e: &AaEffect) -> AaEffect {
    let mode = if effect::READS_AS_OFF.contains(&e.mode) { 0 } else { e.mode };
    AaEffect { mode, ..*e }
}

/// What a keyboard did with the sixth brightness and speed level its maker's
/// driver writes ([`Lights::top`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Sixth {
    /// It came back with another level and everything else as written, or
    /// nothing had changed at all, and the keyboard took the fifth right
    /// after: none is sent again.
    pub refused: bool,
    /// The last effect with a sixth level written from here, as it went out.
    pub written: Option<AaEffect>,
}

/// An "AA" keyboard on its FF68 command channel.
pub struct AaKeyboard<P: OutputPort> {
    sixth: Sixth,
    /// A sixth level ended in an error and the fifth went: no other on this
    /// connection. Nothing to keep, an error can have any cause.
    sixth_failed: bool,
    port: P,
    layout: AaLayout,
    usb: UsbIdentity,
    watch: Watch,
    resets_seen: u64,
    info: Option<DeviceInfo>,
    snapshot: Option<AaSnapshot>,
    /// The sanity gate's verdict on the last full read.
    sanity: Option<std::result::Result<(), Vec<String>>>,
    /// The effect the keyboard holds, as last read or written.
    effect: Option<EffectRead>,
    /// The last effect written (its colour is the only trusted one).
    written: Option<AaEffect>,
    /// When a screen upload stopped part-way.
    upload_interrupted: Option<Instant>,
    upload_cooldown: Duration,
    /// Until when the keyboard may drop writes (opened, reset, a write that
    /// did not land).
    settle_until: Option<Instant>,
    settle: Duration,
    /// When a keymap was last written ([`OPTIONS_AFTER_KEYS`]).
    keys_written: Option<Instant>,
    /// Its Fn layer before Keymotion first wrote to it ([`Self::set_fn_before`]).
    fn_before: Option<Vec<u8>>,
    /// A read gave one of the per-key modes' own numbers: this keyboard tells
    /// them from off, and a 0 is off.
    per_key_told: bool,
    /// One of those modes, just written, read back as 0: then a 0 tells
    /// nothing after all.
    zero_told: bool,
    /// Answers after which its owner said that the light is as wanted
    /// ([`Self::light_is_right`]).
    light_answers: Vec<effect::Difference>,
    /// The last save of a light the keyboard took and answered otherwise.
    odd_light: Option<(AaEffect, Vec<effect::Difference>)>,
    /// The last save of a light counts by its owner's word alone.
    by_owners_word: bool,
    /// What the keyboard said right after it took `written`.
    answered: Option<AaEffect>,
    magnetic: MagneticWatch,
}

impl<P: OutputPort> AaKeyboard<P> {
    /// The driver on a channel just opened: the keyboard may have just been
    /// switched on, so no write goes for [`SETTLE`].
    pub fn new(port: P, layout: AaLayout, usb: UsbIdentity) -> Self {
        Self {
            port,
            layout,
            usb,
            watch: Watch::default(),
            resets_seen: 0,
            info: None,
            snapshot: None,
            sanity: None,
            effect: None,
            written: None,
            sixth: Sixth::default(),
            sixth_failed: false,
            fn_before: None,
            per_key_told: false,
            zero_told: false,
            light_answers: Vec::new(),
            odd_light: None,
            by_owners_word: false,
            answered: None,
            magnetic: MagneticWatch::default(),
            upload_interrupted: None,
            upload_cooldown: UPLOAD_COOLDOWN,
            settle_until: Some(Instant::now() + SETTLE),
            settle: SETTLE,
            keys_written: None,
        }
    }

    /// A shorter [`UPLOAD_COOLDOWN`], for tests and the simulator.
    #[cfg(any(test, feature = "sim"))]
    pub fn set_upload_cooldown(&mut self, cooldown: Duration) {
        self.upload_cooldown = cooldown;
    }

    /// Another [`SETTLE`] time, counted from now (tests and the
    /// simulator; zero: writes go at once).
    #[cfg(any(test, feature = "sim"))]
    pub fn set_settle(&mut self, settle: Duration) {
        self.settle = settle;
        self.settle_until = Some(Instant::now() + settle);
    }

    pub fn layout(&self) -> &AaLayout {
        &self.layout
    }

    /// Reports that arrived while a reply was awaited and were not it. More
    /// than a few means another program talks to the keyboard (AJAZZ's web
    /// tools cannot be found by process name).
    pub fn unexpected_reports(&self) -> u64 {
        self.watch.unexpected
    }

    /// Of [`Self::unexpected_reports`], the keyboard's own notices (a reset,
    /// sleep, a status or calibration report): what is left are replies to
    /// requests this driver did not make.
    pub fn notices_reported(&self) -> u64 {
        self.watch.notices
    }

    /// How often the keyboard reported a reset (`55 FC 05`).
    pub fn resets_reported(&self) -> u64 {
        self.watch.resets
    }

    /// The device information last read (`None` after a failed attempt).
    pub fn info(&self) -> Option<&DeviceInfo> {
        self.info.as_ref()
    }

    /// The last full read, kept up to date by every write.
    pub fn snapshot(&self) -> Option<&AaSnapshot> {
        self.snapshot.as_ref()
    }

    /// The effect the keyboard holds, as far as the driver knows.
    pub fn current_effect(&self) -> Option<EffectRead> {
        self.effect
    }

    /// Whether writes are allowed: a full read passed the sanity gate,
    /// nothing has invalidated it since, and the last device-information
    /// request was answered.
    pub fn is_sane(&self) -> bool {
        self.check_writable().is_ok()
    }

    /// Why writes are refused (empty when they are allowed).
    pub fn sanity_reasons(&self) -> Vec<String> {
        match self.check_writable() {
            Ok(()) => Vec::new(),
            Err(AaError::NotSane(why)) => why,
            Err(e) => vec![e.to_string()],
        }
    }

    /// The last full read is whole and only a reset the keyboard reported
    /// while it went on closes the gate: reading again may open it.
    pub fn reset_while_reading(&self) -> bool {
        matches!(&self.sanity, Some(Err(why)) if why.len() == 1 && why[0] == RESET_REASON)
    }

    /// How long the keyboard may still drop writes (just opened, or a reset
    /// or a write that did not land), if at all.
    pub fn settling(&self) -> Option<Duration> {
        let left = self.settle_until?.saturating_duration_since(Instant::now());
        (!left.is_zero()).then_some(left)
    }

    pub fn into_inner(self) -> P {
        self.port
    }

    /// Bytes of macro blocks a write may hold ([`macros::capacity`]): the
    /// memory the keyboard reports where it vouches for it, and on firmware
    /// 769, within the three pages; else AJAZZ's 512 ([`macros::CAPACITY`],
    /// also before anything is read). Sized by [`Self::macro_info`], as
    /// the gate's own look at the macros was.
    pub fn macro_capacity(&self) -> usize {
        self.macro_info().as_ref().map_or(macros::CAPACITY, macros::capacity)
    }

    /// The device information the macro memory is sized by: the full
    /// read's, the one the sanity gate checked the stored macros against
    /// ([`macros::area`]), until the next full read. Later polls of the
    /// device information (battery, screen frames) do not change it, so
    /// reads, the gate and writes keep to one memory. Before a full read:
    /// the last device information.
    fn macro_info(&self) -> Option<DeviceInfo> {
        self.snapshot.as_ref().and_then(AaSnapshot::device_info).or(self.info)
    }

    // ---------------------------------------------------------------- gates

    /// Reads need an answered device information first.
    fn ensure_readable(&mut self) -> Result<()> {
        if self.info.is_none() {
            self.device_info()?;
        }
        Ok(())
    }

    /// The gate's verdict, without any I/O; the one source for
    /// [`Self::is_sane`], [`Self::sanity_reasons`] and every write. A
    /// device-information request that went unanswered after the full read
    /// (it clears what was known) closes the gate until one is answered.
    fn check_writable(&self) -> Result<()> {
        match &self.sanity {
            None => Err(AaError::NotSane(vec![NOTHING_READ.into()])),
            Some(Err(why)) => Err(AaError::NotSane(why.clone())),
            Some(Ok(())) if self.info.is_none() => Err(AaError::NotSane(vec![INFO_UNANSWERED.into()])),
            Some(Ok(())) => Ok(()),
        }
    }

    /// Writes need the gate open (which needs a full read, device
    /// information included); refused without sending anything.
    fn ensure_writable(&mut self) -> Result<()> {
        self.check_writable()
    }

    /// Whether the last full read found the keyboard without `section`, or
    /// with nothing that tells its own Fn functions from the user's
    /// ([`Self::factory_fn`]).
    pub fn lacks(&self, section: Section) -> bool {
        let blank = section == Section::FnLayer && self.fn_factory_blank() && self.factory_fn().is_none();
        blank || self.snapshot.as_ref().is_some_and(|s| s.lacks(section))
    }

    /// The keyboard answered the factory Fn layer (`1C`) with a table that
    /// says nothing ([`keymap::is_blank`]).
    pub fn fn_factory_blank(&self) -> bool {
        self.snapshot.as_ref().is_some_and(|s| !s.default_fn.0.is_empty() && keymap::is_blank(&s.default_fn.0))
    }

    /// The Fn layer as a backup from before Keymotion's first write holds it:
    /// it stands in for a factory layer that says nothing. Keys the maker's
    /// program had changed by then count as the keyboard's own: they stay as
    /// they are when a layer is reset.
    pub fn set_fn_before(&mut self, table: Option<Vec<u8>>) {
        self.fn_before = table.filter(|t| t.len() == keymap::LEN && !keymap::is_blank(t));
    }

    /// What the Fn layer's keys do from the factory: what the keyboard
    /// reports, or what stands in for it ([`Self::set_fn_before`]). `None`:
    /// nothing tells.
    pub fn factory_fn(&self) -> Option<&[u8]> {
        let own = self.snapshot.as_ref().map(|s| s.default_fn.0.as_slice()).filter(|t| t.len() == keymap::LEN)?;
        if keymap::is_blank(own) {
            self.fn_before.as_deref()
        } else {
            Some(own)
        }
    }

    /// A section the keyboard does not have is never written: nothing could
    /// read it back, and nobody knows what the command does there.
    pub fn ensure_has(&self, section: Section) -> Result<()> {
        if !self.lacks(section) {
            return Ok(());
        }
        Err(AaError::Unsupported(match section {
            Section::FnLayer => NO_FACTORY_FN,
            Section::Lights => "the keyboard does not report its lights, so they are not changed",
            Section::Macros => "the keyboard does not report its macros, so none are stored",
        }))
    }

    /// Frames write nothing, so the sanity gate does not hold them back:
    /// they need only a device information that was answered and names the
    /// USB device the layout is for. Nothing is asked here: a keyboard that
    /// left it unanswered gets no frame (and no request per frame) until a
    /// read brings it back.
    fn ensure_identified(&self) -> Result<()> {
        let i = self.info.ok_or_else(|| AaError::NotSane(vec![INFO_UNANSWERED.into()]))?;
        if !self.usb.names_vendor(i.vid) || (i.pid, i.version) != (self.usb.pid, self.usb.release) {
            return Err(AaError::NotSane(vec![format!(
                "the device information names {:04X}:{:04X} version {:04X}, not this USB device",
                i.vid, i.pid, i.version
            )]));
        }
        Ok(())
    }

    /// Wait until the keyboard takes writes again ([`SETTLE`]).
    fn wait_settled(&self) {
        if let Some(left) = self.settling() {
            tracing::debug!(wait_ms = left.as_millis() as u64, "waiting for the keyboard to take writes");
            std::thread::sleep(left);
        }
    }

    /// After a screen upload stopped part-way: nothing on FF68 until the
    /// cooldown is over, then one device-information request.
    fn ensure_idle(&mut self) -> Result<()> {
        let Some(since) = self.upload_interrupted else { return Ok(()) };
        let waited = since.elapsed();
        if waited < self.upload_cooldown {
            return Err(AaError::UploadInterrupted { wait_ms: (self.upload_cooldown - waited).as_millis() as u64 });
        }
        self.upload_interrupted = None;
        let probe = self.device_info();
        if probe.is_err() {
            self.upload_interrupted = Some(Instant::now());
        }
        probe.map(|_| ())
    }

    /// How long to wait for command `c`'s reply on this board.
    fn timeout(&self, c: u8) -> u32 {
        timeout_ms_for(c, self.info.map_or(0, |i| i.frame_version))
    }

    /// A reset reported since the last look makes everything known stale,
    /// and the keyboard drops writes while it blinks.
    fn after_io(&mut self) {
        if self.watch.resets != self.resets_seen {
            self.resets_seen = self.watch.resets;
            self.effect = None;
            self.written = None;
            self.sanity = Some(Err(vec![RESET_REASON.into()]));
            self.settle_until = Some(Instant::now() + self.settle);
        }
    }

    // ---------------------------------------------------------------- I/O

    /// Read `len` bytes of block `c` from address `base`. `request` is the
    /// data each chunk carries (only `33` sends any).
    fn read_block(&mut self, c: u8, len: usize, base: u16, request: Option<&[u8]>) -> Result<Vec<u8>> {
        self.ensure_idle()?;
        let (out, result) = self.read_chunks(c, len, base, request);
        result.map(|()| out)
    }

    /// Read section `c`, or find that the keyboard does not have it: empty
    /// when `may_lack` and its very first request stayed unanswered (every
    /// attempt), the device information answered right after, and the
    /// section, asked for once more, stayed unanswered again. A keyboard
    /// that went silent altogether fails the read, as does a section that
    /// breaks off part-way.
    fn read_section(&mut self, c: u8, len: usize, may_lack: bool) -> Result<Vec<u8>> {
        self.ensure_idle()?;
        let silent = match self.read_chunks(c, len, 0, None) {
            (out, Ok(())) => return Ok(out),
            (out, Err(e @ AaError::Timeout { .. })) if may_lack && out.is_empty() => e,
            (_, Err(e)) => return Err(e),
        };
        if self.read_block(cmd::DEVICE_INFO, info::LEN, 0, None).is_err() {
            return Err(silent);
        }
        match self.read_chunks(c, len, 0, None) {
            (out, Ok(())) => return Ok(out),
            (out, Err(AaError::Timeout { .. })) if out.is_empty() => {}
            (_, Err(e)) => return Err(e),
        }
        tracing::info!(cmd = format_args!("{c:02X}"), "the keyboard does not have this section; the rest is read");
        Ok(Vec::new())
    }

    /// The chunks of a read that were answered, and how it ended.
    fn read_chunks(&mut self, c: u8, len: usize, base: u16, request: Option<&[u8]>) -> (Vec<u8>, Result<()>) {
        let patience = Patience { attempts: ATTEMPTS, timeout_ms: self.timeout(c), until: None };
        self.read_tries(c, len, base, request, patience)
    }

    /// [`Self::read_chunks`], waiting this long.
    fn read_tries(
        &mut self,
        c: u8,
        len: usize,
        base: u16,
        request: Option<&[u8]>,
        patience: Patience,
    ) -> (Vec<u8>, Result<()>) {
        let mut out = Vec::with_capacity(len);
        let result = (|| -> Result<()> {
            for ch in frame::chunks(len, base, true) {
                let data = request.map_or(&[][..], |r| &r[ch.offset..]);
                let wire = frame::wire(&frame::request(c, &ch, 0, data));
                let expect = Expect { cmd: c, addr: ch.addr, echo: None, attempts: patience.attempts };
                let timeout = match patience.until.map(|t| t.saturating_duration_since(Instant::now())) {
                    Some(left) if left.is_zero() => return Err(AaError::Timeout { cmd: c }),
                    Some(left) => patience.timeout_ms.min(left.as_millis() as u32 + 1),
                    None => patience.timeout_ms,
                };
                let r = exchange(&mut self.port, &wire, &expect, timeout, &mut self.watch)?;
                let data = r
                    .get(frame::HEADER_LEN..frame::HEADER_LEN + usize::from(ch.len))
                    .ok_or(AaError::Invalid(CodecError::Malformed("reply")))?;
                out.extend_from_slice(data);
            }
            Ok(())
        })();
        self.after_io();
        (out, result)
    }

    /// The packets of block `c` from address 0 upwards, one chunk on every
    /// flash page ([`frame::paged_chunks`]), every one passed by the guard
    /// before any is sent, as a screen upload does. Bytes kept as read (a
    /// macro made in another program, a backup's entries, firmware
    /// functions side by side in a keymap) could form a forbidden sequence
    /// in a later chunk; refused then, nothing goes out, and the page the
    /// first chunk would erase stays as it was.
    fn packets(c: u8, data: &[u8]) -> Result<Vec<(frame::Chunk, [u8; frame::WIRE_LEN])>> {
        frame::paged_chunks(data.len())
            .into_iter()
            .map(|ch| {
                let wire = frame::wire(&frame::request(c, &ch, 0, &data[ch.offset..ch.offset + usize::from(ch.len)]));
                guard::guard(Channel::Command, &wire)?;
                Ok((ch, wire))
            })
            .collect()
    }

    /// Send `data` as block `c` ([`Self::packets`]), every chunk echoed;
    /// stopped before the next chunk when the keyboard reports a reset
    /// (counted from `resets`).
    fn send(&mut self, c: u8, data: &[u8], resets: u64) -> Result<()> {
        let packets = Self::packets(c, data)?;
        self.send_packets(c, data, &packets, resets)
    }

    /// Send packets [`Self::packets`] made of `data`.
    fn send_packets(
        &mut self,
        c: u8,
        data: &[u8],
        packets: &[(frame::Chunk, [u8; frame::WIRE_LEN])],
        resets: u64,
    ) -> Result<()> {
        let timeout = self.timeout(c);
        for (ch, wire) in packets {
            if self.watch.resets != resets {
                return Err(AaError::NotSane(vec![RESET_REASON.into()]));
            }
            let part = &data[ch.offset..ch.offset + usize::from(ch.len)];
            let expect = Expect { cmd: c, addr: ch.addr, echo: Some(part), attempts: ATTEMPTS };
            exchange(&mut self.port, wire, &expect, timeout, &mut self.watch)?;
        }
        Ok(())
    }

    /// Reports the keyboard sent on its own while nothing was asked (a
    /// reset notice during the settle time): counted now, before a write.
    fn take_queued(&mut self) -> Result<()> {
        for _ in 0..64 {
            let Some(r) = self.port.read(0)? else { break };
            self.watch.note(&r);
        }
        self.after_io();
        Ok(())
    }

    /// Write `data` as block `c` ([`Self::send`]). Refused unless the gate
    /// is open and the guard passes every chunk ([`Self::packets`]: a
    /// refusal sends nothing and leaves the gate as it was); waits out the
    /// time the keyboard may drop writes, and looks at what the keyboard
    /// said meanwhile (a reset closes the gate before the first,
    /// page-erasing chunk). A flash write that fails part-way closes the
    /// gate: the keyboard holds something between old and new.
    fn write_block(&mut self, c: u8, data: &[u8]) -> Result<()> {
        self.ensure_idle()?;
        self.after_io();
        self.check_writable()?;
        let packets = Self::packets(c, data)?;
        if self.settling().is_some() {
            self.wait_settled();
            self.take_queued()?;
            self.check_writable()?;
        }
        let resets = self.watch.resets;
        let result = self.send_packets(c, data, &packets, resets);
        self.after_io();
        if result.is_err() && c != cmd::CLOCK && self.watch.resets == resets {
            self.sanity = Some(Err(vec![UNFINISHED_WRITE.into()]));
        }
        result
    }

    /// A table write read back otherwise: the keyboard may have dropped it
    /// (its write-drop window) or holds something between old and new. The
    /// gate closes, the next write waits [`SETTLE`] again, and everything
    /// is read again now: the gate opens again only if that read passes.
    fn readback_failed(&mut self, what: &'static str, wrote: &[u8], read: &[u8]) -> AaError {
        let differs = difference(what, wrote, read);
        tracing::warn!(what, %differs, "a write did not read back as written; the keyboard is read again");
        self.unverified(true);
        AaError::Readback { what }
    }

    /// The read-back after a table write that failed (no answer): the write
    /// is as unverified as one that read back otherwise, and handled so.
    /// The error is kept (a dead channel still asks to be opened again,
    /// and is not read on).
    fn readback_lost(&mut self, what: &'static str, e: AaError) -> AaError {
        tracing::warn!(what, "the read-back after a write failed ({e}); the keyboard is read again");
        self.unverified(!e.needs_reopen());
        e
    }

    /// Close the gate after a write nobody could confirm, wait [`SETTLE`]
    /// before the next one, and (`reread`) read the keyboard again.
    fn unverified(&mut self, reread: bool) {
        self.sanity = Some(Err(vec![READBACK_REASON.into()]));
        self.settle_until = Some(Instant::now() + self.settle);
        if reread {
            if let Err(e) = self.read_all() {
                tracing::warn!("the read after an unconfirmed write failed: {e}");
            }
        }
    }

    /// Read back `len` bytes of table `c` after a write of `what`
    /// ([`Self::readback_lost`] when that fails).
    fn read_back(&mut self, c: u8, len: usize, what: &'static str) -> Result<Vec<u8>> {
        match self.read_block(c, len, 0, None) {
            Ok(back) => Ok(back),
            Err(e) => Err(self.readback_lost(what, e)),
        }
    }

    fn patch_snapshot(&mut self, f: impl FnOnce(&mut AaSnapshot)) {
        if let Some(s) = self.snapshot.as_mut() {
            f(s);
        }
    }

    // ---------------------------------------------------------------- reading

    /// Read the device information (`10`) only: the first and safest
    /// request.
    pub fn device_info(&mut self) -> Result<DeviceInfo> {
        if self.upload_interrupted.is_some() {
            // The probe after an interrupted upload is this very request.
            self.ensure_idle()?;
            if let Some(i) = self.info {
                return Ok(i);
            }
        }
        self.info = None;
        let raw = self.read_block(cmd::DEVICE_INFO, info::LEN, 0, None)?;
        let i = DeviceInfo::parse(&raw)?;
        self.info = Some(i);
        Ok(i)
    }

    /// Read everything the keyboard lets the host read and run the sanity
    /// gate over it. The snapshot is returned even when the gate fails (the
    /// app can keep it as a backup); writes are allowed only when it passed
    /// ([`Self::is_sane`]).
    pub fn read_all(&mut self) -> Result<AaSnapshot> {
        self.ensure_idle()?;
        let resets = self.watch.resets;
        // Until this read is through, the last verdict no longer holds.
        self.sanity = Some(Err(vec![UNFINISHED_READ.into()]));
        self.info = None;
        let raw_info = self.read_block(cmd::DEVICE_INFO, info::LEN, 0, None)?;
        let i = DeviceInfo::parse(&raw_info)?;
        self.info = Some(i);
        let options = self.read_block(cmd::OPTIONS, 56, 0, None)?;
        let keymap = self.read_block(cmd::KEYMAP, keymap::LEN, 0, None)?;
        let lacks_fn = self.layout.may_lack(Section::FnLayer);
        let fn_keymap = self.read_section(cmd::FN_KEYMAP, keymap::LEN, lacks_fn)?;
        // Of no use without the layer: not asked for then.
        let default_fn = match fn_keymap.is_empty() {
            true => Vec::new(),
            false => self.read_section(cmd::DEFAULT_FN, keymap::LEN, lacks_fn)?,
        };
        let lacks_lights = self.layout.may_lack(Section::Lights);
        let effect = self.read_section(cmd::EFFECT, effect::LEN, lacks_lights)?;
        let per_key = self.read_section(cmd::PER_KEY, perkey::LEN, lacks_lights)?;
        let macro_table = self.read_section(cmd::MACROS, macros::TABLE_LEN, self.layout.may_lack(Section::Macros))?;
        let macro_blocks = self.read_macro_blocks(&macro_table, &i)?;
        let magnetic = self.read_magnetic()?;
        let read = AaEffect::decode(&effect).ok().map(|e| self.remember(e));
        let snap = AaSnapshot {
            format: AaSnapshot::FORMAT,
            info: Hex(raw_info),
            device: i.into(),
            options: Hex(options),
            keymap: Hex(keymap),
            fn_keymap: Hex(fn_keymap),
            default_fn: Hex(default_fn),
            effect_color: read.and_then(|r| r.color()).map(Into::into),
            effect_mode: read.and_then(|r| known_mode(&effect, r)),
            effect: Hex(effect),
            per_key: Hex(per_key),
            macro_table: Hex(macro_table),
            macro_blocks,
            magnetic: Hex(magnetic),
        };
        if i.firmware_status != 0 {
            // Not a field of firmware 769 (§F.7): noted, never acted on
            // there. On any other firmware the gate closes (waiting for an
            // update: `snapshot::Reason::FirmwareStatus`).
            tracing::info!(firmware_status = i.firmware_status, "device information byte 32 is not 0");
        }
        let broken = snapshot::broken_macros(&snap);
        if !broken.is_empty() {
            let slots: Vec<u8> = broken.iter().map(|&(slot, _)| slot).collect();
            tracing::warn!(
                ?slots,
                "macro slots point at erased flash or into the table (a macro write that stopped part-way?); \
                 read as empty until the next macro save"
            );
        }
        let odd = check_reasons(&snap, self.usb);
        if !odd.is_empty() {
            let kinds: std::collections::BTreeSet<&str> = odd.iter().map(SanityReason::kind).collect();
            tracing::info!(reasons = odd.len(), ?kinds, first = %odd[0], "odd answers in the full read");
        }
        let mut verdict = check_sanity(&snap, self.usb);
        if self.watch.resets != resets {
            let mut why = verdict.err().unwrap_or_default();
            why.push(RESET_REASON.into());
            verdict = Err(why);
        }
        if let Err(why) = &verdict {
            tracing::warn!(reasons = why.len(), "the keyboard did not pass the sanity gate; no writes");
        }
        self.sanity = Some(verdict);
        self.snapshot = Some(snap.clone());
        Ok(snap)
    }

    /// Read the block every macro slot points to. A slot holding 0 or
    /// `FF FF FF FF` (erased flash) has none; addresses outside the macro
    /// memory are not read (the sanity gate reports them).
    fn read_macro_blocks(&mut self, table: &[u8], i: &DeviceInfo) -> Result<Vec<MacroBlock>> {
        let limit = snapshot::macro_limit(i);
        let mut blocks = Vec::new();
        for (slot, p) in macros::pointers(table).into_iter().enumerate() {
            if macros::is_none(p) || !snapshot::block_fits(p, 4, limit) {
                continue;
            }
            // Inside the macro memory, so below 0xFFFF.
            let mut bytes = self.read_block(cmd::MACROS, 4, p as u16, None)?;
            let body = 4 * macros::header_entries(&bytes);
            if body > 0 && snapshot::block_fits(p, 4 + body, limit) {
                bytes.extend(self.read_block(cmd::MACROS, body, (p + 4) as u16, None)?);
            }
            blocks.push(MacroBlock { slot: slot as u8, addr: p, bytes: Hex(bytes) });
        }
        Ok(blocks)
    }

    /// The settings of magnetic switches (`17`) for the backup, whole and as
    /// they are; empty on a keyboard without such switches, and where the
    /// keyboard doesn't give them ([`MagneticState`]). That is no fault and
    /// closes nothing: it gets one short try per channel. Right after it the
    /// device information is asked for: few of these keyboards were seen with
    /// this command, and one that stops at it is an error, and is not asked
    /// again ([`Self::leave_magnetic_out`]).
    fn read_magnetic(&mut self) -> Result<Vec<u8>> {
        let open = matches!(self.magnetic.state, MagneticState::NotAsked | MagneticState::Given);
        if !self.layout.magnetic() || !open {
            return Ok(Vec::new());
        }
        let asked = self.ask_magnetic();
        let table = match asked.and_then(|t| self.read_block(cmd::DEVICE_INFO, info::LEN, 0, None).map(|_| t)) {
            Ok(table) => table,
            Err(e) => {
                self.leave_magnetic_out();
                tracing::warn!("the keyboard stopped when asked for its magnetic settings ({e})");
                return Err(e);
            }
        };
        if table.is_empty() {
            return Ok(table);
        }
        if keymap::is_blank(&table) {
            self.magnetic.state = MagneticState::Blank;
            tracing::info!("the keyboard says nothing about its magnetic settings; done without");
            return Ok(Vec::new());
        }
        self.magnetic.state = MagneticState::Given;
        Ok(table)
    }

    /// Ask for the magnetic settings, once: as the keyboard gives them, or
    /// empty without a whole answer in time ([`MagneticState::Silent`]). Only
    /// a dead channel is an error.
    fn ask_magnetic(&mut self) -> Result<Vec<u8>> {
        self.ensure_idle()?;
        let until = Some(Instant::now() + MAGNETIC_TABLE);
        let patience = Patience { attempts: 1, timeout_ms: MAGNETIC_PACKET_MS, until };
        match self.read_tries(cmd::MAGNETIC, magnetic::LEN, 0, None, patience) {
            (out, Ok(())) => Ok(out),
            (_, Err(e)) if e.needs_reopen() => Err(e),
            (out, Err(e)) => {
                self.magnetic.state = MagneticState::Silent;
                tracing::info!(read = out.len(), "the keyboard doesn't give its magnetic settings ({e}); done without");
                Ok(Vec::new())
            }
        }
    }

    /// Don't ask this keyboard for its magnetic settings: it stopped at that
    /// once ([`MagneticState::LeftOut`]). Without this it would stop again at
    /// every connection, and never open.
    pub fn leave_magnetic_out(&mut self) {
        self.magnetic.state = MagneticState::LeftOut;
    }

    /// The magnetic settings right before a save of `what`, the first on this
    /// channel; empty when there is nothing to compare: a later save, or a
    /// keyboard that doesn't give them.
    fn magnetic_before(&mut self, what: &'static str) -> Result<Vec<u8>> {
        if self.magnetic.state != MagneticState::Given || self.magnetic.compared.contains(&what) {
            return Ok(Vec::new());
        }
        self.ask_magnetic()
    }

    /// Read the magnetic settings again after a save of `what` that went
    /// through, and note whether they are still those read right `before` it
    /// ([`Self::magnetic_before`]). Says so in the log and the report, and
    /// nothing more: the save stands, also when the channel dies here (the
    /// next command finds that out).
    fn compare_magnetic(&mut self, what: &'static str, before: &[u8]) {
        if before.is_empty() {
            return;
        }
        // A table wiped by the save is one value all through: a change.
        let after = self.ask_magnetic().unwrap_or_default();
        if after.is_empty() {
            return;
        }
        self.magnetic.compared.push(what);
        let slots = magnetic::changed(before, &after);
        if !slots.is_empty() {
            tracing::warn!(what, ?slots, "the magnetic settings are not the same after a save");
            self.magnetic.changed.push((what, slots));
        }
        self.patch_snapshot(|s| s.magnetic = Hex(after));
    }

    /// What became of the magnetic settings with the saves so far.
    pub fn magnetic_watch(&self) -> &MagneticWatch {
        &self.magnetic
    }

    /// The macros the keyboard holds, slot by slot (100 slots; empty = none).
    /// The snapshot takes the fresh table and blocks, as
    /// [`Self::read_keymap`] does. The memory read is the gate's
    /// ([`Self::macro_info`]).
    fn read_macro_slots(&mut self) -> Result<Vec<Vec<AaMacroEntry>>> {
        let i = self.macro_info().ok_or_else(|| AaError::NotSane(vec![NOTHING_READ.into()]))?;
        let table = self.read_block(cmd::MACROS, macros::TABLE_LEN, 0, None)?;
        let blocks = self.read_macro_blocks(&table, &i)?;
        let mut slots = vec![Vec::new(); macros::MAX_MACROS];
        for b in &blocks {
            slots[usize::from(b.slot)] = macros::decode_entries(b.bytes.0.get(4..).unwrap_or_default());
        }
        self.patch_snapshot(|s| {
            s.macro_table = Hex(table);
            s.macro_blocks = blocks;
        });
        Ok(slots)
    }

    /// What a read of the effect tells. When it agrees with the last effect
    /// this driver wrote (levels, direction, and the mode up to
    /// [`effect::READS_AS_OFF`]), that write's mode is the keyboard's, and
    /// so is its colour unless the read-back names another one (a palette
    /// colour picked on the keyboard since). Otherwise the mode is known
    /// unless it reads 0, and the colour unless it reads as the
    /// custom-colour quirk.
    ///
    /// Any read-back other than `FF FF FF` / colour mode 1 is the palette
    /// colour the keyboard shows (§F.6). The effect this driver wrote is
    /// remembered for one session only: a reset notice clears it
    /// ([`Self::after_io`]) and a reopened channel is a new driver, which
    /// starts without it.
    ///
    /// A number that means off on this keyboard ([`Lights::is_off`]) is 0
    /// here, and known to be.
    fn interpret(&self, read: AaEffect) -> EffectRead {
        let quirk = read.color_part() == effect::READBACK_QUIRK;
        if let Some(w) = self.written.filter(|w| self.still_holds(w, &read)) {
            let mut e = AaEffect { mode: w.mode, ..read };
            if quirk {
                e = e.with_color(w.color_part());
            }
            return EffectRead { effect: e, color_known: true, mode_known: true };
        }
        let effect = self.without_off_number(read);
        EffectRead { effect, color_known: !quirk, mode_known: read.mode != 0 || self.zero_is_off() }
    }

    /// Whether a 0 read from this keyboard says that it is off, and not that
    /// it may show colours key by key: it reports those with another number.
    fn zero_is_off(&self) -> bool {
        let seen = || self.lights().per_key_reads.is_some_and(|r| r.firmware == self.usb.release);
        !self.zero_told && (self.per_key_told || seen())
    }

    /// Whether the keyboard, which now says `read`, can still hold `written`:
    /// it says what it said right after that save, or every level as written.
    /// Not where a 0 says for certain that it is off.
    fn still_holds(&self, written: &AaEffect, read: &AaEffect) -> bool {
        let off = read.mode == 0 && written.mode != 0 && self.zero_is_off();
        let said = self.answered.filter(|_| self.written.as_ref() == Some(written));
        let same = said.is_some_and(|a| (a.mode, a.levels()) == (read.mode, read.levels()));
        !off && (same || self.reads_exactly(written, &self.read_after(written, read)))
    }

    /// [`AaEffect::reads_exactly`], where an answer its owner found right
    /// ([`Self::light_is_right`]) is as good as what was written.
    fn reads_exactly(&self, written: &AaEffect, read: &AaEffect) -> bool {
        use effect::Part;
        let same = |part: Part, wrote: u8, read: u8| {
            wrote == read || self.light_answers.contains(&effect::Difference { part, wrote, read })
        };
        (effect::mode_reads_as(written.mode, read.mode) || same(Part::Mode, written.mode, read.mode))
            && same(Part::Brightness, written.brightness, read.brightness)
            && same(Part::Speed, written.speed, read.speed)
            && same(Part::Direction, written.direction, read.direction)
    }

    /// `e` as read, with mode 0 where its number means off on this keyboard.
    fn without_off_number(&self, e: AaEffect) -> AaEffect {
        AaEffect { mode: if self.lights().is_off(e.mode) { 0 } else { e.mode }, ..e }
    }

    /// The number other than 0 the keyboard, read last, gave for a light that
    /// is off ([`Lights::is_off`]).
    pub fn off_number(&self) -> Option<u8> {
        let mode = *self.snapshot.as_ref()?.effect.0.first()?;
        self.lights().is_off(mode).then_some(mode)
    }

    /// `read` beside a write of `written`: on a keyboard with a number of its
    /// own for off, that number counts as 0 after a write of 0 alone.
    fn read_after(&self, written: &AaEffect, read: &AaEffect) -> AaEffect {
        if written.mode == 0 {
            self.without_off_number(*read)
        } else {
            *read
        }
    }

    /// Whether `read`, right after a save of `written`, says that it was
    /// taken: by what is known of the keyboard, or by what its owner saw. A
    /// level its owner saw says so only where the answer `moved` with the
    /// save: a keyboard that is at that level and dropped it says the same.
    fn reads_back(&self, written: &AaEffect, read: &AaEffect, moved: bool) -> bool {
        let differs = written.differences(&self.read_after(written, read));
        let level = differs.iter().any(|d| d.part != effect::Part::Mode);
        self.all_answered(&differs) && (moved || !level)
    }

    fn all_answered(&self, differs: &[effect::Difference]) -> bool {
        differs.iter().all(|d| self.light_answers.contains(d))
    }

    /// Whether the last save of a light counts by its owner's word alone (now,
    /// or for the same answer before): it did not read back as written, and is
    /// no proof of anything.
    pub fn by_owners_word(&self) -> bool {
        self.by_owners_word
    }

    /// The answers its owner said are right ([`Self::light_is_right`]).
    pub fn light_answers(&self) -> &[effect::Difference] {
        &self.light_answers
    }

    /// Take the answers kept for this keyboard.
    pub fn set_light_answers(&mut self, answers: Vec<effect::Difference>) {
        self.light_answers = answers;
    }

    /// Whether the last save of a light is one only its owner can judge: the
    /// keyboard took it, was not reset, and says something nobody knows. An
    /// effect of the family's own in its place is another light, and levels
    /// that stayed as they were are a save that was dropped.
    pub fn odd_light(&self) -> Option<&[effect::Difference]> {
        self.odd_light.as_ref().map(|(_, d)| d.as_slice())
    }

    /// The owner looked: the light is as wanted. It counts as written, and
    /// the same answer counts from now on. Nothing is sent, and nothing that
    /// is ever sent goes by it: only what is expected back.
    pub fn light_is_right(&mut self) -> Result<()> {
        let Some((written, differs)) = self.odd_light.take() else {
            return Err(AaError::Unsupported("there is no light to answer for"));
        };
        for d in differs {
            if !self.light_answers.contains(&d) {
                self.light_answers.push(d);
            }
        }
        self.written = Some(written);
        self.by_owners_word = true;
        // As the keyboard reads now: it was read again after that save.
        let raw = self.snapshot.as_ref().map(|s| s.effect.0.clone()).unwrap_or_default();
        if let Ok(read) = AaEffect::decode(&raw) {
            self.answered = self.reads_back(&written, &read, true).then_some(read);
            let read = self.interpret(read);
            self.effect = Some(read);
            self.patch_snapshot(|s| {
                s.effect_mode = known_mode(&raw, read);
                s.effect_color = read.color().map(Into::into);
            });
        }
        Ok(())
    }

    /// The owner looked: the light is not as wanted.
    pub fn light_is_wrong(&mut self) {
        self.odd_light = None;
    }

    fn remember(&mut self, read: AaEffect) -> EffectRead {
        self.per_key_told |= read.shows_per_key();
        let e = self.interpret(read);
        self.effect = Some(e);
        e
    }

    /// Read the effect (`13`).
    pub fn read_effect(&mut self) -> Result<EffectRead> {
        self.ensure_readable()?;
        let raw = self.read_block(cmd::EFFECT, effect::LEN, 0, None)?;
        let e = AaEffect::decode(&raw)?;
        let read = self.remember(e);
        self.patch_snapshot(|s| {
            s.effect_mode = known_mode(&raw, read);
            s.effect = Hex(raw);
            s.effect_color = read.color().map(Into::into);
        });
        Ok(read)
    }

    /// The effect as the app describes it, and whether its colour and
    /// rainbow flag are known ([`EffectRead::color_known`]).
    pub fn effect_settings(&mut self) -> Result<(EffectSettings, bool)> {
        let e = self.read_effect()?;
        Ok((e.settings(), e.color_known))
    }

    /// The colours the per-key table shows, by LED, in layout order (an
    /// entry that does not carry its own index shows nothing: black).
    pub fn read_per_key(&mut self) -> Result<Vec<(u8, Rgb)>> {
        self.ensure_readable()?;
        let t = self.read_block(cmd::PER_KEY, perkey::LEN, 0, None)?;
        Ok(self.layout.keys().iter().map(|k| (k.led, perkey::shown(&t, k.aa))).collect())
    }

    /// The colours the keys show right now (`33`), by LED, in layout order.
    pub fn read_live_colors(&mut self) -> Result<Vec<(u8, Rgb)>> {
        self.ensure_readable()?;
        let request = perkey::live_request();
        let t = self.read_block(cmd::LIVE_COLORS, perkey::LEN, 0, Some(&request[..]))?;
        Ok(self.layout.keys().iter().map(|k| (k.led, perkey::get(&t, k.aa))).collect())
    }

    /// One keymap layer, by LED, in layout order. The snapshot takes the
    /// fresh table: a change made in another program since the full read
    /// shows there too.
    pub fn read_keymap(&mut self, layer: Layer) -> Result<Vec<(u8, Binding)>> {
        self.ensure_readable()?;
        let t = self.read_block(layer_commands(layer).0, keymap::LEN, 0, None)?;
        self.keep_keymap(layer, &t);
        Ok(self.bindings(&t))
    }

    /// A layer's table as just read, into the snapshot.
    fn keep_keymap(&mut self, layer: Layer, table: &[u8]) {
        if table.len() != keymap::LEN {
            return;
        }
        let t = Hex(table.to_vec());
        self.patch_snapshot(|s| match layer {
            Layer::Base => s.keymap = t,
            Layer::Fn => s.fn_keymap = t,
        });
    }

    /// The factory Fn layer (`1C`), by LED, in layout order.
    pub fn read_default_fn(&mut self) -> Result<Vec<(u8, Binding)>> {
        self.ensure_readable()?;
        let t = self.read_block(cmd::DEFAULT_FN, keymap::LEN, 0, None)?;
        Ok(self.bindings(&t))
    }

    fn bindings(&self, table: &[u8]) -> Vec<(u8, Binding)> {
        self.layout.keys().iter().map(|k| (k.led, keymap::decode(keymap::entry(table, k.aa)))).collect()
    }

    /// Every macro slot's entries (100 slots; empty = no macro).
    pub fn read_macros(&mut self) -> Result<Vec<Vec<AaMacroEntry>>> {
        self.ensure_readable()?;
        self.read_macro_slots()
    }

    // ---------------------------------------------------------------- writing

    /// Packets of writes that have gone to the keyboard so far, answered or
    /// not: a save that failed without one changed nothing on it.
    pub fn writes_sent(&self) -> u64 {
        self.watch.sent
    }

    /// What is known about this keyboard's sixth level; the app keeps it for
    /// the next connection ([`Self::set_sixth`]).
    pub fn sixth(&self) -> Sixth {
        self.sixth
    }

    pub fn set_sixth(&mut self, known: Sixth) {
        self.sixth = known;
    }

    /// The light is at the family's highest level (Keymotion 1.4.2's 5, or
    /// the maker's program's) on a keyboard with one more: the same light
    /// saved again goes there. Counts only what the effect shows.
    pub fn below_top(&self) -> bool {
        let Some(read) = self.effect else { return false };
        let e = read.effect;
        // A 0 nobody here wrote is off or a design: it cannot tell.
        let design = e.shows_per_key() || (e.mode == 0 && !read.mode_known);
        let has = |cap| effect::info(e.mode).is_some_and(|fx| fx.has(cap));
        let bright = e.brightness == effect::MAX_LEVEL && (design || has(caps::BRIGHTNESS));
        let fast = e.speed == effect::MAX_LEVEL && !design && has(caps::SPEED);
        self.lights().top > effect::MAX_LEVEL && (bright || fast)
    }

    /// Write an effect and read it back ([`Self::send_effect`]). A keyboard
    /// that doesn't keep the sixth level its maker's driver writes, or
    /// answers it with an error, gets the fifth, which every keyboard of the
    /// family took; no sixth again when it was the level that it refused
    /// ([`Sixth::refused`]).
    fn put_effect(&mut self, e: &AaEffect) -> Result<()> {
        let lights = self.lights();
        if !lights.has(e.mode) {
            return Err(AaError::Unsupported(NO_SUCH_EFFECT));
        }
        let mut e = self.as_written(*e);
        (self.odd_light, self.by_owners_word) = (None, false);
        if e.mode == 0 {
            // What goes off: keys painted in another program since the last
            // read, perhaps.
            self.read_effect()?;
        }
        let resets = self.watch.resets;
        let before = self.snapshot.as_ref().map(|s| s.effect.0.clone());
        let was_off = self.effect.is_some_and(|r| r.mode_known && r.effect.mode == 0);
        // The answer is another than before, or the same light went again.
        let last = self.written;
        let moved = |e: &AaEffect, raw: &Vec<u8>| before.as_ref() != Some(raw) || last.as_ref() == Some(e);
        let (mut raw, mut back) = match self.send_effect(&e, lights.top) {
            Err(err) if e.above_family() && self.reads_on(&err, resets) => {
                tracing::info!("a sixth level ended in an error ({err}); the fifth goes");
                e = levels_in_range(e, effect::MAX_LEVEL);
                let sent = self.send_effect(&e, effect::MAX_LEVEL)?;
                self.sixth_failed = self.reads_back(&e, &sent.1, moved(&e, &sent.0));
                sent
            }
            sent => sent?,
        };
        if e.above_family() && !self.reads_back(&e, &back, moved(&e, &raw)) {
            tracing::info!(brightness = back.brightness, speed = back.speed, "no sixth level kept; the fifth goes");
            // A light key or the maker's program in between, or a reset
            // (nothing it was told was kept), says nothing about the level.
            // One that ignores the effect whole still holds the one before.
            let level = only_sixth_differs(&e, &self.read_after(&e, &back)) || before.as_ref() == Some(&raw);
            e = levels_in_range(e, effect::MAX_LEVEL);
            (raw, back) = self.send_effect(&e, effect::MAX_LEVEL)?;
            let fifth = self.reads_back(&e, &back, moved(&e, &raw));
            self.sixth.refused |= level && fifth && self.watch.resets == resets;
        }
        self.zero_told |= e.shows_per_key() && back.mode == 0;
        // Most keyboards say 0 for off and for painted keys alike. The old
        // answer to the byte, when other levels went with the off: dropped.
        let same_as_before = before.as_ref() == Some(&raw) && e.levels() != back.levels();
        let dropped = e.mode == 0 && !was_off && same_as_before;
        let taken = self.reads_back(&e, &back, moved(&e, &raw)) && !dropped;
        let differs = e.differences(&self.read_after(&e, &back));
        self.by_owners_word = taken && !differs.is_empty();
        self.answered = taken.then_some(back);
        let read = self.remember(back);
        if !taken {
            self.written = None;
            self.effect = Some(self.interpret(back));
            let strange = match differs.iter().find(|d| d.part == effect::Part::Mode) {
                Some(d) => !effect::is_valid_mode(d.read),
                // Levels its owner saw here before, and that were there
                // already: dropped, or the same again. They see it.
                None => before.as_ref() != Some(&raw) || !differs.is_empty() && self.all_answered(&differs),
            };
            let failed = self.readback_failed("effect", &e.encode_to(effect::TOP_LEVEL)?, &raw);
            self.odd_light = (strange && self.watch.resets == resets).then_some((e, differs));
            return Err(failed);
        }
        if e.above_family() {
            self.sixth.written = Some(e);
        }
        self.patch_snapshot(|s| {
            s.effect_mode = known_mode(&raw, read);
            s.effect = Hex(raw);
            s.effect_color = read.color().map(Into::into);
        });
        Ok(())
    }

    /// After a sixth level that ended in `err`, an answer with other data or
    /// none: whether the keyboard, read again, is as it should be and can be
    /// sent the fifth.
    fn reads_on(&mut self, err: &AaError, resets: u64) -> bool {
        match err {
            AaError::Timeout { cmd: cmd::SET_EFFECT } | AaError::Mismatch { cmd: cmd::SET_EFFECT } => {
                self.unverified(true);
            }
            // The read-back was lost, and it was read again for that.
            AaError::Timeout { .. } => {}
            _ => return false,
        }
        self.watch.resets == resets && self.check_writable().is_ok()
    }

    /// Write an effect and read it again: levels and direction come back,
    /// and the mode up to [`effect::READS_AS_OFF`] (mode 128 reads back as
    /// 0); the colour does not.
    fn send_effect(&mut self, e: &AaEffect, top: u8) -> Result<(Vec<u8>, AaEffect)> {
        let data = e.encode_to(top)?;
        self.write_block(cmd::SET_EFFECT, &data)?;
        (self.written, self.answered) = (Some(*e), None);
        match self.read_back(cmd::EFFECT, effect::LEN, "effect") {
            Ok(raw) => {
                let back = AaEffect::decode(&raw)?;
                Ok((raw, back))
            }
            Err(err) => {
                // Not confirmed: the driver does not vouch for it.
                self.written = None;
                self.effect = None;
                Err(err)
            }
        }
    }

    /// `e`, in the keyboard's own levels, as it goes to this keyboard:
    /// brightness and speed no higher than its maker's driver writes
    /// ([`Lights::top`]), and to lights of one colour no colour of the
    /// app's. The maker's driver offers none there and sends back what it
    /// read, which after any effect write is [`effect::READBACK_QUIRK`].
    pub fn as_written(&self, e: AaEffect) -> AaEffect {
        let lights = self.lights();
        let e = AaEffect { brightness: e.brightness.min(lights.top), speed: e.speed.min(lights.top), ..e };
        if lights.one_color && !e.shows_per_key() {
            return e.with_color(effect::READBACK_QUIRK);
        }
        e
    }

    fn lights(&self) -> Lights {
        let mut lights = self.layout.lights(self.usb.vid, self.usb.pid);
        if self.sixth.refused || self.sixth_failed {
            lights.top = lights.top.min(effect::MAX_LEVEL);
        }
        lights
    }

    /// The effect the app has on record, `app` (on the app's scale), as this
    /// keyboard holds it, when `read` (what the keyboard, or a backup of it,
    /// reads) can be it: as 1.4.2 sent it, level for level, or as it goes to
    /// this keyboard now. At a sixth level it is the app's only when that
    /// very effect was written from here: 1.4.2 sent none, and the makers'
    /// programs do, in colours the keyboard doesn't tell.
    pub fn recognised(&self, app: AaEffect, read: &AaEffect) -> Option<AaEffect> {
        let written = self.as_written(app.with_top(self.lights().top));
        let e = [app, written].into_iter().find(|e| self.still_holds(e, read))?;
        let others = e.above_family() && effect::shows_color(e.mode) && self.sixth.written != Some(written);
        (!others).then(|| e.with_color(written.color_part()))
    }

    /// Store an effect given in the keyboard's own values. **Writes flash.**
    pub fn write_effect(&mut self, e: &AaEffect) -> Result<()> {
        self.ensure_writable()?;
        self.ensure_has(Section::Lights)?;
        self.put_effect(e)
    }

    /// Store the app's effect, its highest level the keyboard's own.
    /// **Writes flash.**
    pub fn apply_effect(&mut self, s: &EffectSettings) -> Result<()> {
        let e = AaEffect::from_settings(s)?;
        let lights = self.lights();
        if !lights.offers(e.mode) {
            return Err(AaError::Unsupported(NO_SUCH_EFFECT));
        }
        self.write_effect(&e.with_top(lights.top))
    }

    /// `current` in per-key mode, at the app's `brightness` on a keyboard
    /// whose highest is `top`, its other fields kept. A colour the driver
    /// cannot trust is not written back: per-key mode shows none, so
    /// [`NEUTRAL_COLOR`] goes in its place.
    fn per_key_effect(current: EffectRead, brightness: u8, top: u8) -> AaEffect {
        let mut e = current.effect.per_key();
        if !current.color_known {
            e = e.with_color(NEUTRAL_COLOR);
        }
        // The brightness is the app's, the speed the keyboard's own.
        let app = AaEffect { brightness, ..e }.with_top(top);
        AaEffect { brightness: app.brightness, ..levels_in_range(e, top) }
    }

    /// Store per-key colours by LED: the whole table, every entry with its
    /// own index in front, every key of the layout with its colour (black
    /// when not given), and where no key is the colour bytes the fresh read
    /// found ([`perkey::keep_other_slots`]: a flag some boards keep in the
    /// last bytes survives). **Writes flash.** Shown in effect modes 20, 21
    /// and 128 once an effect write made the colour the custom one
    /// ([`Self::apply_per_key`] does both).
    pub fn write_per_key(&mut self, colors: impl IntoIterator<Item = (u8, Rgb)>) -> Result<()> {
        self.ensure_writable()?;
        self.ensure_has(Section::Lights)?;
        let mut want = [None; perkey::SLOTS];
        for (led, rgb) in colors {
            let aa = self.layout.aa(led).ok_or(AaError::UnknownLed(led))?;
            want[usize::from(aa)] = Some(rgb);
        }
        let fresh = self.read_block(cmd::PER_KEY, perkey::LEN, 0, None)?;
        let mut table = perkey::blank();
        for k in self.layout.keys() {
            perkey::set(&mut table, k.aa, want[usize::from(k.aa)].unwrap_or([0, 0, 0]));
        }
        self.keep_other_per_key_slots(&mut table, &fresh);
        self.put_per_key(&fresh, &table)
    }

    /// Slots of a per-key table that are no key of the layout get the
    /// colour bytes `fresh` holds there ([`perkey::keep_other_slots`]).
    fn keep_other_per_key_slots(&self, table: &mut [u8], fresh: &[u8]) {
        perkey::keep_other_slots(table, fresh, |slot| self.layout.led(slot).is_some());
    }

    /// Write a whole per-key table and read it back; nothing is written
    /// when the keyboard holds it already.
    fn put_per_key(&mut self, fresh: &[u8], table: &[u8]) -> Result<()> {
        guard::guard_per_key(table)?;
        if fresh == table {
            return Ok(());
        }
        self.write_block(cmd::SET_PER_KEY, table)?;
        let back = self.read_back(cmd::PER_KEY, perkey::LEN, "per-key table")?;
        let ok = colors_match(table, &back, |s| self.layout.led(s).is_some());
        self.patch_snapshot(|s| s.per_key = Hex(back.clone()));
        if !ok {
            return Err(self.readback_failed("per-key table", table, &back));
        }
        note_rest("per-key table", table, &back);
        Ok(())
    }

    /// Store the colours as [`Self::write_per_key`] does, then switch to
    /// per-key mode at the app's `brightness` (0–5), everything else of the
    /// effect kept. The effect goes second and every time: its write makes
    /// the keyboard show the table (a colour picked with the keyboard's Fn
    /// keys hides it), and the mode cannot be read back to skip it (128
    /// reads as 0). **Writes flash.**
    pub fn apply_per_key(&mut self, colors: impl IntoIterator<Item = (u8, Rgb)>, brightness: u8) -> Result<()> {
        self.ensure_writable()?;
        self.ensure_has(Section::Lights)?;
        let colors: Vec<(u8, Rgb)> = colors.into_iter().collect();
        if let Some(&(led, _)) = colors.iter().find(|(led, _)| self.layout.aa(*led).is_none()) {
            return Err(AaError::UnknownLed(led));
        }
        if !self.lights().has(effect::MODE_PER_KEY) {
            return Err(AaError::Unsupported(NO_SUCH_EFFECT));
        }
        let level = effect::level(brightness)?;
        let current = self.read_effect()?;
        self.write_per_key(colors)?;
        self.put_effect(&Self::per_key_effect(current, level, self.lights().top))
    }

    /// The factory table of a layer: `1C` for the Fn layer, the model's
    /// own usages for the base layer.
    pub fn factory_table(&mut self, layer: Layer) -> Result<Vec<u8>> {
        if layer == Layer::Base {
            return Ok(self.layout.factory_base().to_vec());
        }
        if let Some(t) = self.factory_fn() {
            return Ok(t.to_vec());
        }
        let own = self.read_block(cmd::DEFAULT_FN, keymap::LEN, 0, None)?;
        self.or_before(own)
    }

    /// The factory Fn layer just read, or what stands in for a blank one.
    fn or_before(&self, own: Vec<u8>) -> Result<Vec<u8>> {
        if !keymap::is_blank(&own) {
            return Ok(own);
        }
        self.fn_before.clone().ok_or(AaError::Unsupported(NO_FACTORY_FN))
    }

    /// Change keys of one layer, by LED: only the slots asked for change,
    /// every other slot keeps what was read. `KeyAction::Default` gives a
    /// key its factory function back (the slot is written `00 00 00 00`
    /// and reads back as the factory entry); that is refused where the
    /// factory function in this layer is a firmware function (such as the
    /// factory reset on Fn+Space) the key does not hold now. The Fn key and
    /// the knob are never reassigned.
    ///
    /// A slot a keymap write that stopped part-way left erased
    /// ([`keymap::ERASED`]) gets its factory entry back with any write of
    /// the layer (written `00 00 00 00`, which the firmware fills in): the
    /// Fn key, the knob and firmware functions included, which nothing else
    /// could bring back. **Writes flash.**
    pub fn apply_keymap(&mut self, layer: Layer, changes: impl IntoIterator<Item = (u8, KeyAction)>) -> Result<()> {
        self.ensure_writable()?;
        if layer == Layer::Fn {
            self.ensure_has(Section::FnLayer)?;
        }
        let mut wanted = Vec::new();
        for (led, action) in changes {
            let aa = self.layout.aa(led).ok_or(AaError::UnknownLed(led))?;
            wanted.push((aa, keymap::encode(action)?));
        }
        let fresh = self.read_block(layer_commands(layer).0, keymap::LEN, 0, None)?;
        self.keep_keymap(layer, &fresh);
        let factory = self.factory_table(layer)?;
        let stands_in = layer == Layer::Fn && self.fn_factory_blank();
        let mut table = fresh.clone();
        for (aa, e) in wanted {
            let now = keymap::entry(&fresh, aa);
            // Nobody knows what such a keyboard makes of zeros: a key gets
            // its first function back by name.
            let e = match keymap::entry(&factory, aa) {
                f if stands_in && e == [0; 4] && is_plain(f) => f,
                _ => e,
            };
            let repair = now == keymap::ERASED && e == [0; 4];
            if e == [0; 4] && now == keymap::entry(&factory, aa) {
                // Already its factory function: nothing to write.
                keymap::set_entry(&mut table, aa, now);
                continue;
            }
            if self.layout.is_protected(aa) && now != e && !repair {
                return Err(AaError::Unsupported("the Fn key and the knob are not reassigned"));
            }
            if e == [0; 4] && keymap::is_func(keymap::entry(&factory, aa)) && !repair {
                return Err(AaError::Unsupported(
                    "this key's factory function in this layer is a firmware function (such as a factory \
                     reset); it is not brought back",
                ));
            }
            keymap::set_entry(&mut table, aa, e);
        }
        repair_erased(&mut table);
        self.explicit_factory(layer, &fresh, &mut table);
        self.put_keymap(layer, &fresh, &table, &factory)
    }

    /// Whether the keyboard is the AK980 PRO on firmware 769, by the USB
    /// ids it was opened as (the gate holds its device information to
    /// them).
    fn is_firmware_769(&self) -> bool {
        (self.usb.pid, self.usb.release) == (info::PID_769, info::VERSION_769)
    }

    /// On a firmware other than 769, every base-layer slot a write gives
    /// its factory function back (`00 00 00 00` where the fresh read held
    /// something else, a key set to its default or erased flash repaired)
    /// gets the factory entry itself: that the firmware fills a zeroed
    /// entry in was seen on 769 and the MK87 only, and an untried firmware
    /// that keeps the zeros would leave the key dead. The model's own usage
    /// ([`AaLayout::factory_base`]) is that entry; a slot it gives no
    /// ordinary key (the Fn key, the knob, slots no key reaches) keeps the
    /// zeros. The Fn layer keeps them too, where the keyboard says what its
    /// factory entries are (`1C`), firmware functions among them; where it
    /// answers with nothing, what stands in for them goes back by name.
    fn explicit_factory(&self, layer: Layer, fresh: &[u8], table: &mut [u8]) {
        let factory = match layer {
            Layer::Base if self.is_firmware_769() => return,
            Layer::Base => self.layout.factory_base(),
            Layer::Fn => match self.fn_before.as_deref().filter(|_| self.fn_factory_blank()) {
                Some(before) => before,
                None => return,
            },
        };
        for slot in 0..keymap::SLOTS as u8 {
            let f = keymap::entry(factory, slot);
            let zeroed = keymap::entry(table, slot) == [0; 4] && keymap::entry(fresh, slot) != [0; 4];
            if zeroed && is_plain(f) {
                keymap::set_entry(table, slot, f);
            }
        }
    }

    /// Write a layer built from `fresh` and read it back; nothing is
    /// written when it is unchanged.
    fn put_keymap(&mut self, layer: Layer, fresh: &[u8], table: &[u8], factory: &[u8]) -> Result<()> {
        guard::guard_keymap(fresh, table, Some(factory))?;
        if fresh == table {
            return Ok(());
        }
        let (read, write) = layer_commands(layer);
        let what = if layer == Layer::Base { "base layer" } else { "Fn layer" };
        let magnetic = self.magnetic_before(what)?;
        let written = self.write_block(write, table);
        self.keys_written = Some(Instant::now());
        written?;
        let back = self.read_back(read, keymap::LEN, "keymap")?;
        let ok = keymap_matches(fresh, table, &back, factory, |s| self.layout.led(s).is_some());
        self.patch_snapshot(|s| match layer {
            Layer::Base => s.keymap = Hex(back.clone()),
            Layer::Fn => s.fn_keymap = Hex(back.clone()),
        });
        if !ok {
            return Err(self.readback_failed("keymap", table, &back));
        }
        note_rest("keymap", table, &back);
        self.compare_magnetic(what, &magnetic);
        Ok(())
    }

    // ---------------------------------------------------------------- options

    /// Refused on a keyboard whose options are not this project's to change.
    fn ensure_options(&self) -> Result<()> {
        if self.layout.options(self.usb.vid, self.usb.pid) {
            return Ok(());
        }
        Err(AaError::Unsupported("its own settings are not changed on this keyboard"))
    }

    /// The options read now, whole; the snapshot takes them.
    fn fresh_options(&mut self) -> Result<Vec<u8>> {
        let block = self.read_block(cmd::OPTIONS, options::LEN, 0, None)?;
        self.patch_snapshot(|s| s.options = Hex(block.clone()));
        Ok(block)
    }

    /// The sleep time and key response time the keyboard holds, read now.
    /// An error on a keyboard whose block this project does not know.
    pub fn read_options(&mut self) -> Result<Options> {
        self.ensure_readable()?;
        self.ensure_options()?;
        Ok(Options::decode(&self.fresh_options()?)?)
    }

    /// The write that makes the change `pick` asks for, from a fresh read;
    /// `None` when the keyboard holds it already. Nothing is written yet, so
    /// the caller can keep what the write replaces ([`OptionsChange::old`]).
    pub fn plan_options(&mut self, pick: OptionsPick) -> Result<Option<OptionsChange>> {
        self.ensure_writable()?;
        self.ensure_options()?;
        self.ready_for_options()?;
        Ok(pick.change(&self.fresh_options()?)?)
    }

    /// Do what [`Self::plan_options`] planned. The block is read and written
    /// at once, every wait before that: it must be the one the write was
    /// planned on. Only the two bytes change, it goes in one packet, and it
    /// is read back whole: any other answer, or a reset meanwhile, is an
    /// error and closes the gate, like a table that did not land. A block
    /// this project does not know is never written. `going` is called right
    /// before the packet goes. **Writes flash.**
    pub fn write_options(&mut self, change: &OptionsChange, going: impl FnOnce()) -> Result<()> {
        self.ensure_writable()?;
        self.ensure_options()?;
        self.ready_for_options()?;
        let resets = self.watch.resets;
        let fresh = self.fresh_options()?;
        guard::guard_options(&fresh, &change.new)?;
        if fresh != change.old {
            return Err(AaError::Unsupported("its own settings were changed meanwhile, so nothing was written"));
        }
        going();
        self.put_options(&change.new, resets)
    }

    /// Put back what the keyboard held before `change`, a write that was cut
    /// off: over what such a write leaves and over nothing else. **Writes
    /// flash.**
    pub fn put_options_back(&mut self, change: &OptionsChange) -> Result<()> {
        self.ensure_writable()?;
        self.ensure_options()?;
        self.ready_for_options()?;
        let resets = self.watch.resets;
        let now = self.fresh_options()?;
        guard::guard_options_back(&now, change)?;
        self.put_options(&change.old, resets)
    }

    /// Write the block and read it back whole.
    fn put_options(&mut self, block: &[u8; options::LEN], resets: u64) -> Result<()> {
        self.write_block(cmd::SET_OPTIONS, block)?;
        let back = self.read_back(cmd::OPTIONS, options::LEN, "keyboard settings")?;
        let landed = back == block;
        self.patch_snapshot(|s| s.options = Hex(back.clone()));
        if !landed {
            return Err(self.readback_failed("keyboard settings", block, &back));
        }
        if self.watch.resets != resets {
            return Err(AaError::NotSane(vec![RESET_REASON.into()]));
        }
        Ok(())
    }

    /// Wait out what an options write waits for, before the block is read:
    /// the time the keyboard may drop writes, and a moment after a keymap
    /// write ([`OPTIONS_AFTER_KEYS`]).
    fn ready_for_options(&mut self) -> Result<()> {
        let rest = OPTIONS_AFTER_KEYS.min(self.settle);
        if let Some(left) = self.keys_written.and_then(|t| rest.checked_sub(t.elapsed())) {
            std::thread::sleep(left);
        }
        if self.settling().is_some() {
            self.wait_settled();
            self.take_queued()?;
        }
        self.check_writable()
    }

    // ---------------------------------------------------------------- macros

    /// Replace every macro: `slots[i]` is macro `i`, an empty one is none.
    /// **Writes flash.**
    pub fn write_macros(&mut self, slots: &[Vec<MacroStep>]) -> Result<()> {
        let entries = slots.iter().map(|s| macros::from_steps(s)).collect::<std::result::Result<Vec<_>, _>>()?;
        self.write_macro_entries(&entries)
    }

    /// Replace every macro with entries as the keyboard keeps them:
    /// `slots[i]` is macro `i`, an empty one is none. A macro read from the
    /// keyboard that the app's steps cannot express goes back this way,
    /// byte for byte. **Writes flash.**
    pub fn write_macro_entries(&mut self, slots: &[Vec<AaMacroEntry>]) -> Result<()> {
        self.ensure_writable()?;
        self.ensure_has(Section::Macros)?;
        let img = macros::encode(slots, self.macro_capacity())?;
        self.put_macros(&img)
    }

    /// Write a macro image, the table and the blocks, as one block from
    /// address 0 upwards with a chunk starting on every page it reaches
    /// (1024, 2048): the firmware erases a page only for such a chunk, so
    /// nothing is sent twice and nothing is patched afterwards. Then the
    /// whole image is read back.
    ///
    /// The table comes first, so a write that stops part-way can leave
    /// pointers to blocks that were not written (erased flash, or another
    /// page's old bytes). The gate closes and the keyboard is read again; a
    /// pointer to erased flash or into the table reads as an empty slot
    /// ([`snapshot::broken_macros`]), so the gate opens again and
    /// the next macro save, which writes the whole image, repairs the
    /// table. Beta check on a real AK980 PRO: write a macro, unplug and
    /// replug, read it back, press it.
    fn put_macros(&mut self, img: &macros::MacroImage) -> Result<()> {
        let image = img.bytes();
        // The encoder keeps to [`Self::macro_capacity`] already; checked
        // again here, where nothing past the gate's macro memory may go.
        let info = self.macro_info().ok_or_else(|| AaError::NotSane(vec![NOTHING_READ.into()]))?;
        let area = macros::area(&info);
        if image.len() > area {
            return Err(AaError::Invalid(CodecError::Range {
                field: "macro image",
                value: image.len() as u32,
                min: macros::TABLE_LEN as u32,
                max: area as u32,
            }));
        }
        let magnetic = self.magnetic_before("macros")?;
        self.write_block(cmd::SET_MACROS, &image)?;
        let back = self.read_back(cmd::MACROS, image.len(), "macros")?;
        if back != image {
            return Err(self.readback_failed("macros", &image, &back));
        }
        let stored: Vec<MacroBlock> = macros::pointers(&img.table)
            .into_iter()
            .enumerate()
            .filter(|(_, p)| !macros::is_none(*p))
            .map(|(slot, p)| {
                let at = (p - u32::from(macros::BLOCKS_AT)) as usize;
                let len = 4 + 4 * macros::header_entries(&img.blocks[at..]);
                MacroBlock { slot: slot as u8, addr: p, bytes: Hex(img.blocks[at..at + len].to_vec()) }
            })
            .collect();
        self.patch_snapshot(|s| {
            s.macro_table = Hex(back[..macros::TABLE_LEN].to_vec());
            s.macro_blocks = stored;
        });
        self.compare_magnetic("macros", &magnetic);
        Ok(())
    }

    /// Set the keyboard clock (`34`; AJAZZ's WebHID driver sends it on every
    /// connection). Nothing reads it back: it counts as set only when every
    /// chunk was echoed and the gate is still open afterwards (no reset
    /// reported meanwhile).
    pub fn set_clock(&mut self, t: &ClockTime) -> Result<()> {
        self.ensure_writable()?;
        let data = clock::encode(t)?;
        self.write_block(cmd::CLOCK, &data)?;
        self.check_writable()
    }

    // ---------------------------------------------------------------- restore

    /// Build `layer` from `backup`, keeping the keyboard's entry where the
    /// backup's could not be written: the Fn key, the knob and the table
    /// tail always, and any slot the table guard refuses on its own. Every
    /// slot kept with a backup entry that differs is reported in `kept`.
    fn plan_layer(
        &self,
        layer: Layer,
        fresh: &[u8],
        backup: &[u8],
        factory: &[u8],
        kept: &mut Vec<KeptSlot>,
    ) -> Vec<u8> {
        let mut table = backup.to_vec();
        let fixed = self
            .layout
            .fn_slot()
            .into_iter()
            .map(|s| (s, "the Fn key is never reassigned".to_string()))
            .chain(KNOB_SLOTS.map(|s| (s, "the knob is never reassigned".to_string())))
            .chain(keymap::TAIL_SLOTS.map(|s| (s, Blocked::Tail(s).to_string())));
        for (slot, reason) in fixed {
            let (want, now) = (keymap::entry(backup, slot), keymap::entry(fresh, slot));
            if want != now {
                keymap::set_entry(&mut table, slot, now);
                if now != keymap::ERASED {
                    kept.push(KeptSlot { layer, slot, led: self.layout.led(slot), backup: want, reason });
                }
            }
        }
        for slot in 0..keymap::SLOTS as u8 {
            let (want, now) = (keymap::entry(&table, slot), keymap::entry(fresh, slot));
            if want == now {
                continue;
            }
            let mut probe = fresh.to_vec();
            keymap::set_entry(&mut probe, slot, want);
            if let Err(b) = guard::guard_keymap(fresh, &probe, Some(factory)) {
                keymap::set_entry(&mut table, slot, now);
                // An erased slot goes back to its factory entry below: no
                // loss when that is what the backup holds (a firmware
                // function the Fn layer has from the factory).
                if now != keymap::ERASED || want != keymap::entry(factory, slot) {
                    kept.push(KeptSlot {
                        layer,
                        slot,
                        led: self.layout.led(slot),
                        backup: want,
                        reason: b.to_string(),
                    });
                }
            }
        }
        // What the keyboard holds erased (a write that stopped part-way)
        // and the backup cannot give back goes back to its factory entry.
        repair_erased(&mut table);
        self.explicit_factory(layer, fresh, &mut table);
        table
    }

    /// Whether the backup's light is one this keyboard gives an answer for that
    /// only its owner vouched for, right after a save: what it says in a backup
    /// nobody knows, be it the effect's number or a level the effect has.
    fn is_unsure(&self, backup: &AaSnapshot) -> bool {
        let Ok(said) = AaEffect::decode(&backup.effect.0) else { return false };
        self.light_answers.iter().any(|d| {
            let mut meant = said;
            let (part, known) = match d.part {
                effect::Part::Mode => (&mut meant.mode, self.lights().is_off(said.mode)),
                effect::Part::Brightness => (&mut meant.brightness, false),
                effect::Part::Speed => (&mut meant.speed, false),
                effect::Part::Direction => (&mut meant.direction, false),
            };
            let told = *part == d.read && !known;
            *part = d.wrote;
            told && !meant.matches_readback(&said)
        })
    }

    /// The effect a restore writes, if any: `saved` is the backup's (its
    /// mode as known, [`AaSnapshot::effect`]), `fresh` the keyboard's now.
    fn plan_effect(
        &self,
        backup: &AaSnapshot,
        fresh: EffectRead,
        effect_color: Option<EffectColor>,
        guessed: &mut bool,
        left: &mut Option<u8>,
    ) -> Result<Option<AaEffect>> {
        let saved = backup.effect().ok_or(AaError::Invalid(CodecError::Malformed("effect")))?;
        // Off goes back as 0, whatever number the keyboard gave for it. Where
        // it says 0 for nothing else, a mode 1.4.2 noted beside a 0 from the
        // app's own record (key by key) was a guess.
        let off = self.zero_is_off() && backup.effect.0.first() == Some(&0);
        let saved = if off { AaEffect { mode: 0, ..saved } } else { self.without_off_number(saved) };
        let lights = self.lights();
        if self.is_unsure(backup) {
            *left = backup.effect.0.first().copied();
            return Ok(None);
        }
        let color = backup.effect_color.map(EffectColor::from).or(effect_color);
        if !backup.effect_mode_known() && !off {
            // The backup read 0: off or one of the per-key modes, it cannot
            // tell. A keyboard that reads the same now is left alone;
            // otherwise the backup's per-key table decides: one that lights
            // a key was meant to show (128), an empty one shows nothing
            // either way (off).
            if self.off_number().is_none() && reads_as(&fresh.effect).same_settings(&reads_as(&saved)) {
                return Ok(None);
            }
            let lit = self.layout.keys().iter().any(|k| perkey::shown(&backup.per_key.0, k.aa) != [0, 0, 0]);
            let mode = if lit { effect::MODE_PER_KEY } else { 0 };
            if !lights.has(mode) {
                *left = Some(mode);
                return Ok(None);
            }
            *guessed = true;
            let e = AaEffect { mode, ..saved }.with_color(color.unwrap_or(NEUTRAL_COLOR));
            let e = levels_in_range(e, lights.top);
            e.encode_to(lights.top)?;
            return Ok(Some(e));
        }
        // One an earlier version offered and the keyboard doesn't have.
        if !lights.has(saved.mode) {
            *left = Some(saved.mode);
            return Ok(None);
        }
        // The keyboard may hold it as it goes there now (levels it doesn't
        // take, saved by an earlier version).
        let holds = |e: &AaEffect| fresh.mode_known && fresh.effect.same_settings(e);
        let same = holds(&saved) || holds(&self.as_written(saved));
        let e = match color {
            // One colour: there is none to ask for, or to tell apart.
            _ if lights.one_color && same => return Ok(None),
            _ if lights.one_color => self.as_written(saved),
            Some(c) if same && (fresh.color() == Some(c) || !effect::shows_color(saved.mode)) => return Ok(None),
            Some(c) => saved.with_color(c),
            None if same => return Ok(None),
            // Off and the per-key modes show no effect colour: the one a
            // later switch to a one-colour mode starts from is neutral.
            None if !effect::shows_color(saved.mode) => saved.with_color(NEUTRAL_COLOR),
            None => return Err(AaError::ColorUnknown),
        };
        let e = levels_in_range(e, lights.top);
        e.encode_to(lights.top)?;
        Ok(Some(e))
    }

    /// Write a backup back: both keymap layers, the per-key table, the
    /// effect and the macros (not the options, not the magnetic settings, not
    /// the screen).
    ///
    /// Everything is planned before anything is sent: fresh reads of every
    /// section, every table built and guarded, the effect and the macros
    /// encoded. Any refusal returns with nothing written. Backup entries
    /// the guard would refuse on their own (a firmware function the slot no
    /// longer holds, say) keep the keyboard's entry and are listed in the
    /// report; so are the Fn key, the knob and the keymap table tails. The
    /// per-key table goes back whole, every entry with its own index (an
    /// entry the backup held without it was dark, and goes back black);
    /// slots that are no key keep what the keyboard holds, as in
    /// [`Self::write_per_key`].
    ///
    /// The backup's effect colour is used when the backup knew it
    /// ([`AaSnapshot::effect_color`]), else `effect_color`. With neither,
    /// the effect is left alone when it already matches; off and the
    /// per-key modes (which show no effect colour) get [`NEUTRAL_COLOR`];
    /// any other restore is refused ([`AaError::ColorUnknown`]). A backup
    /// that cannot tell its mode (it read 0) is handled as
    /// [`RestoreReport::effect_mode_guessed`] says.
    ///
    /// Unchanged sections are not written, nor one the keyboard or the
    /// backup does not have ([`RestoreReport::lacking`]). A write that fails returns
    /// [`AaError::RestoreIncomplete`] with the sections written before it.
    /// **Writes flash.**
    pub fn restore(&mut self, backup: &AaSnapshot, effect_color: Option<EffectColor>) -> Result<RestoreReport> {
        self.ensure_writable()?;
        check_sanity(backup, self.usb).map_err(AaError::NotSane)?;
        self.by_owners_word = false;
        let (Some(now), Some(then)) = (self.info, backup.device_info()) else {
            return Err(AaError::NotSane(vec![NOTHING_READ.into()]));
        };
        if (now.vid, now.pid, now.product) != (then.vid, then.pid, then.product) {
            return Err(AaError::NotSane(vec!["the backup is from another keyboard".into()]));
        }

        // 1. Fresh reads, of what both the keyboard and the backup have. The
        // factory Fn layer is the keyboard's own, read now: a backup without
        // it still holds the user's.
        let not_in_backup = |s: Section| match s {
            Section::FnLayer => backup.fn_keymap.0.is_empty(),
            s => backup.lacks(s),
        };
        let lacking: Vec<Section> = Section::ALL.into_iter().filter(|&s| self.lacks(s) || not_in_backup(s)).collect();
        let has = |s: Section| !lacking.contains(&s);
        let fresh_base = self.read_block(cmd::KEYMAP, keymap::LEN, 0, None)?;
        let fresh_fn = match has(Section::FnLayer) {
            true => Some((self.read_block(cmd::FN_KEYMAP, keymap::LEN, 0, None)?, {
                let own = self.read_block(cmd::DEFAULT_FN, keymap::LEN, 0, None)?;
                self.or_before(own)?
            })),
            false => None,
        };
        let fresh_lights = match has(Section::Lights) {
            true => Some((self.read_effect()?, self.read_block(cmd::PER_KEY, perkey::LEN, 0, None)?)),
            false => None,
        };
        let fresh_macros = if has(Section::Macros) { Some(self.read_macro_slots()?) } else { None };
        self.check_writable()?;

        // 2. Plan and check everything.
        let mut report = RestoreReport { lacking: lacking.clone(), ..Default::default() };
        let factory_base = self.layout.factory_base().to_vec();
        let base = self.plan_layer(Layer::Base, &fresh_base, &backup.keymap.0, &factory_base, &mut report.kept);
        guard::guard_keymap(&fresh_base, &base, Some(&factory_base))?;
        let fn_layer = match fresh_fn {
            Some((fresh, factory)) => {
                let table = self.plan_layer(Layer::Fn, &fresh, &backup.fn_keymap.0, &factory, &mut report.kept);
                guard::guard_keymap(&fresh, &table, Some(&factory))?;
                Some((fresh, factory, table))
            }
            None => None,
        };

        let mut guessed = false;
        let lights = match fresh_lights {
            Some((fresh_effect, fresh_per_key)) => {
                let effect =
                    self.plan_effect(backup, fresh_effect, effect_color, &mut guessed, &mut report.effect_left)?;
                report.effect_unsure = effect.is_none() && self.is_unsure(backup);
                let mut per_key = perkey::well_formed(&backup.per_key.0);
                self.keep_other_per_key_slots(&mut per_key, &fresh_per_key);
                guard::guard_per_key(&per_key)?;
                Some((effect, fresh_per_key, per_key))
            }
            None => None,
        };

        let saved_macros = backup.macros();
        let macro_image = match fresh_macros {
            Some(fresh) if fresh != saved_macros => Some(macros::encode(&saved_macros, self.macro_capacity())?),
            _ => None,
        };

        // 3. Write; a failure says what was written before it. The per-key
        // table goes before the effect: an effect write makes the keyboard
        // show the table.
        if base != fresh_base {
            let r = self.put_keymap(Layer::Base, &fresh_base, &base, &factory_base);
            record(&mut report, "base layer", r)?;
        }
        if let Some((fresh, factory, table)) = fn_layer {
            if table != fresh {
                let r = self.put_keymap(Layer::Fn, &fresh, &table, &factory);
                record(&mut report, "Fn layer", r)?;
            }
        }
        if let Some((effect, fresh_per_key, per_key)) = lights {
            // Unless the keyboard shows the same already (a dark entry and a
            // black one look alike).
            let mut shown_now = perkey::well_formed(&fresh_per_key);
            self.keep_other_per_key_slots(&mut shown_now, &fresh_per_key);
            if per_key != shown_now && self.lights().per_key {
                let r = self.put_per_key(&fresh_per_key, &per_key);
                record(&mut report, "per-key table", r)?;
            }
            if let Some(e) = effect {
                report.effect_mode_guessed = guessed;
                report.effect_off = backup.effect.0.first().is_some_and(|&m| self.lights().is_off(m));
                let r = self.put_effect(&e);
                record(&mut report, "effect", r)?;
            }
        }
        if let Some(img) = macro_image {
            let r = self.put_macros(&img);
            record(&mut report, "macros", r)?;
        }
        Ok(report)
    }

    // ---------------------------------------------------------------- live lighting

    /// Show one real-time frame (`32`, RAM only): every key of the layout,
    /// black unless given; LEDs that are no key are ignored. Firmware 769
    /// shows it in any effect mode, and its own effect again about 5 s
    /// after the last frame: nothing is switched before, nothing is put
    /// back after, and the sanity gate (which guards flash) does not apply.
    /// Refused while the keyboard may ignore it ([`AaError::Settling`]:
    /// just opened, or reset) or after a cut screen upload.
    pub fn realtime_frame(&mut self, leds: impl IntoIterator<Item = (u8, Rgb)>) -> Result<()> {
        self.ensure_idle()?;
        self.after_io();
        self.ensure_identified()?;
        if let Some(left) = self.settling() {
            return Err(AaError::Settling { wait_ms: left.as_millis() as u64 });
        }
        let mut colors = [[0u8; 3]; perkey::SLOTS];
        for (led, rgb) in leds {
            if let Some(aa) = self.layout.aa(led) {
                colors[usize::from(aa)] = rgb;
            }
        }
        let f = realtime::frame(&self.layout.order(), |aa| colors[usize::from(aa)]);
        let resets = self.watch.resets;
        let r = self.send(cmd::REALTIME, &f, resets);
        self.after_io();
        match r {
            Err(_) if self.watch.resets != resets => {
                Err(AaError::Settling { wait_ms: self.settling().unwrap_or_default().as_millis() as u64 })
            }
            r => r,
        }
    }

    // ---------------------------------------------------------------- screen

    /// Upload an image or animation to the screen over FF67 (`display`),
    /// one packet at a time, each waiting for FF67's answer, which is no
    /// proof (FF67 answers anything). The frames are encoded the way the
    /// keyboard says its screen takes them ([`screen::PictureFormat`]): the
    /// one place every picture, card and restored visual passes. A picture
    /// of another size is refused before anything is sent. Whether a format
    /// nobody saw work may be tried at all is the caller's business
    /// ([`screen::PictureFormat::seen`]). Holding `self` keeps the command
    /// channel silent meanwhile. Every packet is checked before the first
    /// is sent; `cancel` stops before the next one. Once a packet has gone
    /// out, stopping part-way (cancel or error) leaves the screen incomplete
    /// until the next upload and silences the command channel for
    /// [`UPLOAD_COOLDOWN`] ([`AaError::UploadInterrupted`]). **Writes the
    /// keyboard's flash**, and on firmware 769 replaces the factory clock
    /// screen, which only a full factory reset brings back.
    pub fn upload_screen<D: OutputPort>(
        &mut self,
        display: &mut D,
        anim: &ScreenAnimation,
        mut progress: impl FnMut(usize, usize),
        cancel: &AtomicBool,
    ) -> Result<AaScreenReport> {
        self.ensure_idle()?;
        self.ensure_writable()?;
        let info = self.info.ok_or_else(|| AaError::NotSane(vec![NOTHING_READ.into()]))?;
        self.wait_settled();
        if !info.has_screen() {
            return Err(AaError::Unsupported("the keyboard reports no screen"));
        }
        let format = screen::PictureFormat::of(info.screen_bytes());
        let own = self.layout.screen().ok_or(AaError::Unsupported("the size of its screen is not known"))?;
        let (width, height) = anim.panel().size();
        if (width, height) != format.panel(own).size() {
            return Err(AaError::OtherScreen { width, height });
        }
        // An untried firmware that reports no limit: a still picture only.
        let limit = screen::frame_limit(&info);
        let frames = anim.frames().len();
        if frames > limit {
            return Err(AaError::Invalid(CodecError::Range {
                field: "frames",
                value: frames as u32,
                min: 1,
                max: limit as u32,
            }));
        }
        let blob = screen::blob(anim, format.order);
        let total = blob.len().div_ceil(screen::PAYLOAD);
        let packets: Vec<Vec<u8>> = (0..total)
            .map(|i| {
                let mut w = vec![0u8; screen::WIRE_LEN];
                w[1..].copy_from_slice(&screen::packet(&blob, i, total));
                w
            })
            .collect();
        for p in &packets {
            guard::guard(Channel::Display, p)?;
        }
        let drained = display.drain();
        let mut report =
            AaScreenReport { packets: total, drained, stale_acks: 0, packet_times: Vec::with_capacity(total) };
        for (i, p) in packets.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                if i > 0 {
                    self.upload_interrupted = Some(Instant::now());
                }
                return Err(AaError::Cancelled { done: i, total });
            }
            let t = Instant::now();
            match screen_exchange(display, p, &mut self.watch) {
                Ok(stale) => report.stale_acks += stale,
                Err(e) => {
                    self.upload_interrupted = Some(Instant::now());
                    return Err(e);
                }
            }
            report.packet_times.push(t.elapsed());
            progress(i + 1, total);
        }
        self.after_io();
        Ok(report)
    }
}
