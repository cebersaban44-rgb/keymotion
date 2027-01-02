//! Device actor: the only code that talks to keyboards.
//!
//! One thread owns the HID subsystem and every open device. Requests from
//! the UI arrive on a channel and run one at a time, so protocol sessions
//! (START … COMMIT) can never interleave. Requests already waiting are
//! taken together, and of the light frames among them only the newest per
//! layer is applied (see [`next_batch`]): frames that piled up during a
//! long request (a screen upload) don't play back seconds late. Between
//! requests the actor
//!
//! * re-enumerates devices and emits `keyboards-changed`,
//! * streams the live (RAM-only) LED frame while one is set: a preview the
//!   UI shows goes on top of a background layer (the Pomodoro progress),
//! * mirrors the colours currently shown (`04 F5`) while the UI asks for it,
//! * sets the keyboard clock when it connects over USB (at most once a day).
//!
//! A screen upload (up to ~5 minutes) runs inside one request, so nothing
//! else talks to the keyboard meanwhile; progress goes out as events.
//!
//! Every flash write (effects, per-key colours, keymap, macros, screen) is
//! announced while it runs (`flash-write`): closing the window asks first,
//! and Windows is told why shutting down now is a bad idea.
//!
//! It also keeps the app's record of each model's keymap (`keymap.json`)
//! and macros (`macros.json`): the keyboard cannot report either, so a
//! record is updated only after a write the keyboard confirmed.
//!
//! Before anything is written to the keyboard's memory (effects, per-key
//! colours, keymap, macros, screen uploads) [`write_block`] decides whether
//! it may go: not with several keyboards on the cable, not while another
//! program talks to the keyboard, and on firmware nobody tested only after
//! the user said so in this session. The clock waits for that go-ahead too;
//! live frames never wait ([`write_gate`]).

use crate::aa::{backups, ReadOnly};
use crate::alert_lights::{self, AlertLights, Cost, Session};
use crate::driver::{self, Driver, OpenTarget, Ports};
use crate::dto::{
    AlertLightsInfo, AlertLightsState, Battery, DeviceReport, FlashWrite, IdentityInfo, KeyActionInfo,
    KeyboardBackupInfo, KeyboardBackupReason, KeyboardChoice, KeyboardInfo, KeyboardRestoreResult, KeyboardSettings,
    LedColor, OwnChoice, OwnSettings, ReportedScreen, SettingsCut, SettingsOffer, StoredKeyboardSettings,
    UnsupportedKeyboard,
};
use crate::guide::{
    GuideAction, GuideAnswer, GuideLight, KeptAsked, LightSeen, LightTrial, Run, Steps, Stop, StopReason, ALONE_FOR,
    KEPT_WAIT, LISTEN_EVERY, LISTEN_SLICE,
};
use crate::keyboard_backups::{self, Held, KeyboardBackup};
use crate::light_first::LightFirst;
use crate::logging::Repeats;
use crate::on_keys::{self, Board, LightOrder, OnKeys, EVENT_ON_KEYS};
use crate::settings::{
    self, ClockSettings, FixedMacro, KeyboardSettingsRecord, Keymaps, MacroRecord, StoredKeymap, StoredLayer,
    StoredMacro, StoredMacros, StoredStep,
};
use kb_core::aa::{AaEffect, EffectColor};
use kb_core::color::LedCalibration;
use kb_core::conflicts::Conflict;
use kb_core::detect::BlePeer;
use kb_core::receiver::Request as RxRequest;
use kb_core::spark::SparkSnapshot;
use kb_devices::{ConnectionKind, ModeSpec, Model, Protocol, SettingsSpec};
use kb_features::{FeatureId, Reason, UnlockStep};
use kb_protocol::sonix::keymap::{KeyAction, Layer};
use kb_protocol::sonix::screen::{Panel, ScreenAnimation};
use kb_protocol::sonix::{EffectSettings, Rgb};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};

pub const EVENT_KEYBOARDS_CHANGED: &str = "keyboards-changed";
/// The keyboards the app sees but can't drive yet changed; the payload is
/// the new list (`UnsupportedKeyboard`).
pub const EVENT_UNSUPPORTED_CHANGED: &str = "unsupported-keyboards-changed";
pub const EVENT_MIRROR: &str = "lighting-mirror";
pub const EVENT_CLOCK: &str = "clock-changed";
/// A keyboard's keymap or macros, as the app's records hold them, changed
/// without a save that went well: to follow an "AA" keyboard (device.rs
/// `sync_aa_records`), or as one was cut off. The UI reads them again.
pub const EVENT_RECORDS_CHANGED: &str = "keyboard-records-changed";
pub const EVENT_SCREEN_PROGRESS: &str = "screen-upload-progress";
/// A write was refused because the keyboard's firmware was not tested; the
/// payload is its version ("1.07"). The UI asks the user (also for writes
/// the live mode makes in the background).
pub const EVENT_FIRMWARE_UNVERIFIED: &str = "firmware-unverified";
/// A flash write started (`"screen"` | `"settings"`) or ended (`null`).
pub const EVENT_FLASH_WRITE: &str = "flash-write";
/// What Windows shows when the user shuts down during a flash write, until
/// the UI sends the text in its language.
const WRITE_REASON: &str = "Saving to the keyboard. Shutting down now can leave it half written.";
/// Longest wait for a screen upload (140 frames take ~5.4 min).
pub const SCREEN_UPLOAD_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// Progress events at most this often.
const SCREEN_PROGRESS_EVERY: Duration = Duration::from_millis(150);

/// Error when a request needs the cable. English, like every backend error;
/// the UI shows its own text for it (lib/errors.ts).
const NO_USB: &str = "no keyboard on the USB cable";
/// A picture made for another keyboard's screen: nothing is written.
const ERR_OTHER_SCREEN: &str = "the picture is for a screen of another size";
/// More frames than the keyboard's maker writes to it: what follows the
/// picture in its memory may be its own menus (kb-devices `max_frames`).
const ERR_TOO_MANY_FRAMES: &str = "the picture has more frames than this keyboard takes";
/// The guide is about another keyboard than the one on the cable.
const ERR_ANOTHER_KEYBOARD: &str = "the keyboard on the cable is another one";
/// A keyboard backup that is not of the keyboard on the cable (another
/// keyboard, another firmware, or none there).
pub const ERR_BACKUP_OTHER_KEYBOARD: &str = "the backup is not of the keyboard on the USB cable";
/// [`DeviceHandle::call`] gave up waiting: the request may still run.
pub const ERR_NO_ANSWER_IN_TIME: &str = "keyboard did not answer in time";

/// A light the keyboard took and answered otherwise than expected: the page
/// asks its owner (`light_answer`), who sees it.
pub const ERR_ODD_LIGHT: &str = "the keyboard took the light and answered otherwise: is it as wanted?";

/// Why a write to the keyboard's memory may not go now. The texts are the
/// backend's English errors; lib/errors.ts maps each to a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteBlock {
    /// More than one keyboard on the cable: which one would get it is up to
    /// the order the OS lists them in.
    SeveralKeyboards,
    /// A known program talks to the same channel; commands would interleave.
    Program(Conflict),
    /// Firmware not in the model's tested list, not confirmed this session.
    UnverifiedFirmware(String),
    /// An "AA" keyboard whose answers do not look as expected (the sanity
    /// check, or a full read that did not finish): read-only.
    NotSane(Vec<String>),
    /// The backup of an "AA" keyboard could not be saved: read-only.
    NoBackup(String),
    /// Its magnetic settings changed after a save, or could not be compared
    /// yet (spark.rs).
    Magnetic(ReadOnly),
    /// Keymotion's signed document pauses this feature on this keyboard
    /// (remote.rs): it can only turn writes off.
    Paused(FeatureId),
    /// A model nobody tried yet: this way of writing opens only through
    /// the guided test (trial.rs).
    Untested(UnlockStep),
    /// Keymotion has no way of writing to this family's keyboards
    /// (`kb_devices::Facts::writable`).
    NoWriter,
    /// The test guide has the keyboard to itself: it knows what shows there
    /// and what has to go back (guide.rs).
    Guide,
    /// The guide stopped on it: nothing more goes out until it was unplugged.
    GuideStopped,
}

impl std::fmt::Display for WriteBlock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SeveralKeyboards => write!(f, "more than one keyboard on the USB cable"),
            Self::Program(c) => write!(f, "another program is using the keyboard ({})", c.id()),
            Self::UnverifiedFirmware(v) => write!(f, "untested keyboard firmware {v}"),
            // The same texts the "AA" arm refuses with (aa.rs `ReadOnly`).
            Self::NotSane(why) => ReadOnly::NotSane(why.clone()).fmt(f),
            Self::NoBackup(e) => ReadOnly::NoBackup(e.clone()).fmt(f),
            Self::Magnetic(r) => r.fmt(f),
            Self::Paused(by) => write!(f, "paused remotely for now: {}", by.as_str()),
            Self::Untested(step) => write!(f, "not tried on this keyboard yet: {}", step.as_str()),
            Self::NoWriter => f.write_str("nothing is written to this kind of keyboard yet"),
            Self::Guide => f.write_str("the test guide is at work on this keyboard"),
            Self::GuideStopped => f.write_str("the test guide stopped on this keyboard; unplug it first"),
        }
    }
}

impl From<ReadOnly> for WriteBlock {
    fn from(r: ReadOnly) -> Self {
        match r {
            ReadOnly::NotSane(why) => Self::NotSane(why),
            ReadOnly::NoBackup(e) => Self::NoBackup(e),
            r @ (ReadOnly::MagneticChanged(_) | ReadOnly::Unproven(_) | ReadOnly::NotesDamaged) => Self::Magnetic(r),
        }
    }
}

/// The wired keyboard's firmware, as far as writes are concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FirmwareCheck {
    pub release: u16,
    /// In the model file's `verified_firmware` list.
    pub verified: bool,
    /// The user said to go ahead on this version in this session.
    pub confirmed: bool,
}

/// Whether a write to the keyboard's memory may go. `wired`: keyboards on
/// the cable; `running`: looks for a conflicting program (asked only when
/// the cheaper checks passed, it lists every process).
pub fn write_block(
    wired: usize,
    firmware: Option<FirmwareCheck>,
    running: impl FnOnce() -> Option<Conflict>,
) -> Option<WriteBlock> {
    if wired > 1 {
        return Some(WriteBlock::SeveralKeyboards);
    }
    if let Some(c) = running() {
        return Some(WriteBlock::Program(c));
    }
    firmware_block(firmware)
}

/// An untested firmware version the user has not said yes to in this session.
fn firmware_block(firmware: Option<FirmwareCheck>) -> Option<WriteBlock> {
    match firmware {
        Some(f) if !f.verified && !f.confirmed => {
            Some(WriteBlock::UnverifiedFirmware(kb_devices::firmware_text(f.release)))
        }
        _ => None,
    }
}

/// What a write to the keyboard changes, as far as [`write_gate`] is
/// concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteKind {
    /// The keyboard's memory: effects, per-key colours, keymap, macros and
    /// screen uploads.
    Memory,
    /// The keyboard's clock: "Sync now" and the sync when it connects.
    Clock,
    /// A live light frame (gauges, music, game, timer, previews): RAM only,
    /// gone as soon as the stream stops.
    Live,
}

/// Whether a write of `kind` may go now.
///
/// * Memory: every check of [`write_block`].
/// * Clock: only an untested firmware waits, for the user's go-ahead (the
///   same question a save asks; a yes holds for the session).
/// * Live frames never wait: they leave nothing behind on the keyboard.
pub fn write_gate(
    kind: WriteKind,
    wired: usize,
    firmware: Option<FirmwareCheck>,
    running: impl FnOnce() -> Option<Conflict>,
) -> Option<WriteBlock> {
    match kind {
        WriteKind::Memory => write_block(wired, firmware, running),
        WriteKind::Clock => firmware_block(firmware),
        WriteKind::Live => None,
    }
}

/// [`write_gate`] for a keyboard that may be read-only (an "AA" keyboard,
/// aa.rs `ReadOnly`): such a keyboard takes no memory write and no clock,
/// whatever else holds. Several keyboards on the cable are still reported
/// first; live frames are the "AA" arm's own business (RAM only, they go to
/// a read-only keyboard too).
pub fn write_gate_for(
    kind: WriteKind,
    wired: usize,
    read_only: Option<ReadOnly>,
    firmware: Option<FirmwareCheck>,
    running: impl FnOnce() -> Option<Conflict>,
) -> Option<WriteBlock> {
    if kind == WriteKind::Memory && wired > 1 {
        return Some(WriteBlock::SeveralKeyboards);
    }
    match read_only {
        Some(r) if kind != WriteKind::Live => Some(r.into()),
        _ => write_gate(kind, wired, firmware, running),
    }
}

/// Log a refused write, and for an untested firmware tell the UI, so it can
/// ask the user even when the write came from the background (the live
/// mode, the clock sync on connect, live lights on an "AA" keyboard).
fn note_block(app: &Ui, kind: WriteKind, by: Option<FeatureId>, block: &WriteBlock, wired: usize) {
    let feature = by.map_or("-", FeatureId::as_str);
    let why = match block {
        WriteBlock::Untested(_) => Some(Reason::Untested),
        WriteBlock::Paused(_) => Some(Reason::Paused),
        WriteBlock::Program(_) => Some(Reason::Conflict),
        WriteBlock::NotSane(_) | WriteBlock::NoBackup(_) | WriteBlock::Magnetic(_) => Some(Reason::Error),
        WriteBlock::SeveralKeyboards
        | WriteBlock::UnverifiedFirmware(_)
        | WriteBlock::NoWriter
        | WriteBlock::Guide
        | WriteBlock::GuideStopped => None,
    };
    crate::usage::record(|t| {
        t.note_write("refused");
        if let (Some(by), Some(why)) = (by, why) {
            t.note_feature_off(by, why);
        }
    });
    match block {
        WriteBlock::UnverifiedFirmware(v) => {
            tracing::warn!(firmware = %v, ?kind, feature, "write waits for the user: firmware not tested");
            let _ = app.emit(EVENT_FIRMWARE_UNVERIFIED, v);
        }
        WriteBlock::SeveralKeyboards => {
            tracing::warn!(keyboards = wired, feature, "write refused: several keyboards")
        }
        WriteBlock::Program(_) => {}
        // The reasons went to the log once, with the read (aa.rs `connect`).
        WriteBlock::NotSane(why) => {
            tracing::info!(
                ?kind,
                feature,
                reasons = why.len(),
                "write refused: the keyboard does not look as expected"
            );
        }
        WriteBlock::Paused(_) => tracing::warn!(?kind, feature, "write refused: paused by Keymotion's signed document"),
        WriteBlock::Untested(step) => {
            tracing::info!(?kind, feature, step = step.as_str(), "write refused: not tried on this keyboard yet")
        }
        WriteBlock::NoWriter | WriteBlock::Guide | WriteBlock::GuideStopped => {
            tracing::info!(?kind, feature, "write refused: {block}")
        }
        WriteBlock::NoBackup(_) | WriteBlock::Magnetic(_) => {
            tracing::info!(?kind, feature, "write refused: {}", crate::diagnostics::cut(&block.to_string(), 300));
        }
    }
}

/// An "AA" keyboard's macros as the app's record keeps them: its steps,
/// with the name the record had for the same steps in the same slot (the
/// keyboard stores no names); the macros the steps cannot express as kept.
fn macros_from_keyboard(slots: &[crate::aa::MacroContents], old: &StoredMacros, now: u64) -> StoredMacros {
    use crate::aa::MacroContents;
    use kb_protocol::aa::macros::from_steps;
    let mut out = StoredMacros { written_ms: old.written_ms, read_ms: Some(now), ..Default::default() };
    for (i, slot) in slots.iter().enumerate() {
        let m = match slot {
            MacroContents::Steps(steps) => {
                let before = old.slots.get(i).and_then(Option::as_ref);
                let same = before.is_some_and(|b| {
                    let steps_before: Vec<_> = b.steps.iter().map(|s| s.0).collect();
                    let stored = (from_steps(&steps_before), from_steps(steps));
                    steps_before == *steps || matches!(stored, (Ok(before), Ok(now)) if before == now)
                });
                Some(StoredMacro {
                    name: if same { before.map(|b| b.name.clone()).unwrap_or_default() } else { String::new() },
                    steps: steps.iter().map(|s| StoredStep(*s)).collect(),
                })
            }
            MacroContents::Fixed(entries) => {
                out.fixed.push(FixedMacro { slot: i as u8, entries: (*entries).min(u16::MAX as usize) as u16 });
                None
            }
            MacroContents::Empty => None,
        };
        out.slots.push(m);
    }
    while out.slots.last().is_some_and(Option::is_none) {
        out.slots.pop();
    }
    out
}

/// Report descriptors read so far, by path and firmware version.
type Layouts = HashMap<(String, u16), Vec<u8>>;

/// The report descriptor of the collection at `path`, read once per
/// firmware version (from Windows; nothing is sent to the keyboard). A
/// failed read is tried again next time.
fn read_layout(ports: &Ports, layouts: &mut Layouts, path: &str, release: u16, page: u16) -> Option<Vec<u8>> {
    let key = (path.to_string(), release);
    if let Some(desc) = layouts.get(&key) {
        return Some(desc.clone());
    }
    match ports.report_descriptor_at(path) {
        Ok(desc) => {
            layouts.insert(key, desc.clone());
            Some(desc)
        }
        Err(e) => {
            tracing::debug!(usage_page = format_args!("{page:04X}"), "report layout not read: {e}");
            None
        }
    }
}

fn app_effect_in(dir: &std::path::Path, calibration: LedCalibration) -> Option<AaEffect> {
    let state = crate::lighting::load(dir)?;
    let request: crate::dto::EffectRequest = serde_json::from_value(state.get("appliedEffect")?.clone()).ok()?;
    let mut settings = request.to_settings().ok()?;
    settings.color = calibration.apply(settings.color);
    AaEffect::from_settings(&settings).ok()
}

/// A known program that talks to keyboards, among those running now.
fn running_conflict() -> Option<Conflict> {
    let programs = kb_winsys::running_programs();
    kb_core::conflicts::find_conflict(
        programs.iter().map(|p| (p.pid, p.name.as_str(), p.path.as_deref())),
        std::process::id(),
    )
}

/// What a support request says of asking an unsupported keyboard what it is.
/// `there`: keyboards with its ids and name on the cable, of which the first
/// was asked ([`kb_core::UnknownKeyboard::command_paths`]).
fn told_line(told: &Result<String, String>, there: usize) -> String {
    match told {
        Ok(said) => {
            let first = if there > 1 {
                format!("{there} keyboards like this are connected, this is the first of them: ")
            } else {
                String::new()
            };
            format!("Asked with the user's go-ahead, questions only: {first}{}\n", said.trim_end())
        }
        Err(e) => format!("Not asked what it is: {e}\n"),
    }
}

/// The one `programs` finds, when it may talk to a keyboard of `family`.
fn in_the_way(programs: fn() -> Option<Conflict>, family: Option<Protocol>) -> Option<Conflict> {
    let found = programs().filter(|c| c.concerns(family));
    if let Some(c) = found {
        tracing::warn!(program = c.id(), "write refused: another program uses the keyboard");
    }
    found
}

/// The key the guide tries a key and a macro on, by its code.
const PAGE_DOWN: u8 = 0x4E;

const ENUMERATE_EVERY: Duration = Duration::from_secs(2);
/// What has to be put back and may not go now is looked at again after this.
const PUT_BACK_RETRY: Duration = if cfg!(test) { Duration::from_millis(200) } else { Duration::from_secs(15) };
/// A keyboard that tells its light is heard this often while its channel is
/// open.
const HEAR_EVERY: Duration = if cfg!(test) { Duration::from_millis(20) } else { Duration::from_secs(4) };
/// That a live stream may start is asked again after this: the question lists
/// every program.
const STREAM_ASKED: Duration = Duration::from_secs(1);
const BLE_RESCAN: Duration = Duration::from_secs(10);
const BATTERY_REFRESH: Duration = Duration::from_secs(60);
/// How long live lights have been on the keys before "Worked" can be about
/// them: lights that were running already pass through the guide's step too.
const LIVE_SEEN: Duration = Duration::from_secs(2);
/// Without a live frame for this long they were not on the keys all along
/// (one goes every [`LIVE_EVERY`]).
const LIVE_GAP: Duration = Duration::from_millis(500);
/// How often an "AA" keyboard's device information (its battery) is asked
/// again while the window shows the keyboard: every such request stops a
/// macro that is playing on it (firmware 769).
const AA_DEVICE_REFRESH: Duration = Duration::from_secs(5 * 60);
/// Live frames are re-sent continuously; the keyboard reverts to its saved
/// effect when the stream stops (verified 2026-11-10).
const LIVE_EVERY: Duration = Duration::from_millis(50);
/// The least rest after a live frame: a keyboard that takes nearly
/// [`LIVE_EVERY`] or longer to receive one would otherwise get no pause for
/// its keys. One of 26 ms keeps its 20 frames a second.
const LIVE_REST: Duration = Duration::from_millis(20);
/// Warn when this many live frames in a row failed (one second's worth).
const LIVE_FAILURES_WARN: u32 = 20;
/// `04 F5` polling rate for the on-screen mirror.
const MIRROR_EVERY: Duration = Duration::from_millis(250);
/// Wait after the keyboard appears before talking to it: all its interfaces
/// need to be ready (S2; docs site: developers/protocol).
const CLOCK_SETTLE: Duration = Duration::from_secs(2);
/// After a save that waited for the live state to end the live stream goes on
/// only this much later: the next part of a profile, or the other layer, comes
/// right behind and would wait anew.
const STREAM_RESTS: Duration = Duration::from_secs(1);
/// A live stream that costs writes (`kb_devices::Facts::brief_lights`) stays
/// open for so long after the last light that stays ([`LightLayer::brief`])
/// went: music with pauses opens it six times an hour at most.
const STREAM_STAYS: Duration = Duration::from_secs(10 * 60);
/// The same on a keyboard that doesn't say when its owner chooses another
/// light on it: that one would be written over at the end.
const STREAM_STAYS_UNTOLD: Duration = Duration::from_secs(60);
/// The keyboard's own light goes out this often while a stream stays open: a
/// still picture, and often enough to hear a light chosen on the keyboard.
const STILL_EVERY: Duration = Duration::from_secs(1);
/// Automatic clock sync runs at most this often. Every clock packet also
/// switches the screen to its clock page, so it should not run on every
/// reconnect.
const CLOCK_SYNC_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
const CLOCK_RETRY: Duration = Duration::from_secs(5);
const CLOCK_ATTEMPTS: u8 = 3;

/// How long after a try that failed the settings the guide put aside are
/// tried to be put back again: the first times soon, then now and then for
/// as long as it takes (another keyboard on the cable, the maker's program).
/// A page that went and did not land is sent no more than so many times on
/// one connection: each is a write to the keyboard's memory.
const SETTINGS_BACK_SOON: u8 = 3;
const SETTINGS_BACK_RETRY: Duration = Duration::from_secs(10);
const SETTINGS_BACK_LATER: Duration = Duration::from_secs(60);

/// What a restore writes besides what is its own, whatever the backup holds: a
/// pause of one of these holds it too.
pub(crate) const RESTORES: &[UnlockStep] =
    &[UnlockStep::Effect, UnlockStep::PerKey, UnlockStep::Keymap, UnlockStep::Macros];

/// The way back of the settings the guide put aside.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SettingsBack {
    /// Whose they are ([`crate::trial::key`]).
    key: String,
    /// When they go; `None`: not again on this connection.
    due: Option<Instant>,
    /// Tries that failed so far, and how many of them had sent the page.
    failed: u8,
    sent: u8,
}

pub type Reply<T> = Sender<Result<T, String>>;

/// Now as Unix time in milliseconds.
fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Every request that writes to the keyboard says which feature asked for it
/// (`by`, the feature registry's id), so refusals, usage counts and a
/// feature's kill switch can tell them apart. A write without one does not
/// compile. The clock sync and a backup restore are their own features.
pub enum Request {
    Refresh,
    /// With [`crate::dto::EffectRequest::swatch`].
    ApplyEffect(EffectSettings, Option<u8>, FeatureId, Reply<()>),
    ApplyPerKey {
        colors: Vec<(u8, Rgb)>,
        brightness: u8,
        by: FeatureId,
        reply: Reply<()>,
    },
    /// Take the keys' own colours off, whoever gave them (the user was told
    /// that they can't be brought back).
    RemoveKeyColors(Reply<()>),
    /// The last light saved on the Lighting page is as wanted, or isn't: the
    /// keyboard took it and answered otherwise ([`ERR_ODD_LIGHT`]).
    LightAnswer {
        right: bool,
        reply: Reply<()>,
    },
    /// `Some` starts/updates the live frame, `None` stops streaming. The
    /// feature is the preview's owner (the Lighting page, calibration).
    SetLive(Option<LiveFrame>, FeatureId),
    /// One background light layer (see [`LightLayer`]): streamed while no
    /// UI preview (`SetLive`) is set. `None` takes the layer away.
    SetLayer(LightLayer, Option<LiveFrame>),
    /// Its owner turned this feature off, stopped it or only tried it
    /// ([`ByHand`]): no live stream stays open for its lights
    /// ([`STREAM_STAYS`]). After the `SetLayer` that takes them away.
    TurnedOff(FeatureId),
    /// A game wants the keyboard left alone (see `Actor::quiet`).
    SetQuiet(Quiet),
    /// The game layer is what the user asked to try ("Try on the keyboard"
    /// on the Games page): it shows even while a game wants quiet.
    SetGameTried(bool),
    /// The agents' layer still shows while a game wants the keyboard left
    /// alone (the user turned "hide while playing" off).
    SetAgentInQuiet(bool),
    /// What the light a feature is about to show is about (a reminder's
    /// title), for "just now" (on_keys.rs).
    LightAbout(LightLayer, Option<String>),
    /// The order the lights cover each other in, the top one first (`None`:
    /// back to the one Keymotion comes with).
    SetLightOrder(Option<Vec<LightLayer>>, Reply<OnKeys>),
    /// Start (`Some`, with what the keys should show) or stop the mirror.
    SetMirror(Option<MirrorExpect>),
    /// The mirror only feeds the small keyboard in the menu, which is there on
    /// every page: nothing more is asked of the keyboard for it.
    MirrorGlance(bool),
    /// New colour calibration; re-sends the live frame at once so sliders
    /// give immediate feedback on the keys.
    SetCalibration(LedCalibration),
    /// Set the keyboard clock to the PC's local time now.
    SyncClock(Reply<ClockSettings>),
    /// The user said to write on this firmware version ("1.07") anyway, for
    /// the rest of the session.
    ConfirmFirmware(String),
    /// Turn automatic clock sync on or off (persisted).
    SetClockAuto(bool, Reply<ClockSettings>),
    /// Write one keymap layer of the USB keyboard (flash) and record it.
    /// Replies with the model's updated record. `base`: the record's
    /// `source` the change was made against ("AA": refused when the keys
    /// changed on the keyboard since; `None`: not checked). `check_keys`:
    /// refuse when a modifier key looks held ([`STUCK_KEYS`]); the editors
    /// ask, and "Save anyway" does not.
    ApplyKeymap {
        layer: Layer,
        entries: Vec<(u8, KeyAction)>,
        base: Option<String>,
        check_keys: bool,
        by: FeatureId,
        reply: Reply<StoredKeymap>,
    },
    /// Write every macro of the USB keyboard (flash) and record them with
    /// their names. Replies with the model's updated record. `base`: as
    /// and `check_keys` as for [`Request::ApplyKeymap`].
    ApplyMacros {
        slots: Vec<Option<StoredMacro>>,
        base: Option<String>,
        check_keys: bool,
        by: FeatureId,
        reply: Reply<StoredMacros>,
    },
    /// Read the "AA" keyboard's keys and macros again and bring the records
    /// up to it (reads only; nothing for an "04 xx" keyboard, whose records
    /// are what the app wrote).
    RereadKeyboard(Reply<()>),
    /// The user's "Try again" on a keyboard that takes nothing
    /// ([`ChannelFailed`]): ask it at once. Only asks.
    AskAgain(Reply<()>),
    /// The window came on screen: a keyboard that takes nothing
    /// ([`ChannelFailed`]) is asked without waiting for its time.
    LookedAt,
    /// Describe an unsupported keyboard for a support request: its ids,
    /// names, collections and their report descriptors. Read-only: the
    /// descriptors come from Windows, nothing is sent to the keyboard.
    DescribeUnsupported {
        id: String,
        reply: Reply<String>,
    },
    /// Upload an animation to the USB keyboard's GIF page (flash write).
    /// `id` only labels the progress events.
    UploadScreen {
        id: String,
        anim: Box<ScreenAnimation>,
        by: FeatureId,
        reply: mpsc::Sender<ScreenUploadResult>,
    },
    /// Whether a write to the keyboard's memory would be refused now, and
    /// why ([`write_gate`]), for a caller that answers with the reason (an
    /// agent's `profile apply`): for a light with this effect, or for one key
    /// by key. Reads only what the actor holds.
    WriteBlocked(Option<u8>, Reply<Option<WriteBlock>>),
    /// Write a keyboard backup back to the "AA" keyboard on the cable
    /// (flash). `color`: the effect's colour when the backup does not know
    /// it (UI colour and rainbow flag).
    RestoreKeyboard {
        file: String,
        color: Option<(Rgb, bool)>,
        reply: Reply<KeyboardRestoreResult>,
    },
    /// Write the settings page (sleep, key response, key locks) of the USB
    /// keyboard (flash), checked by the byte sum it echoes, and record it.
    WriteKeyboardSettings {
        settings: KeyboardSettings,
        by: FeatureId,
        reply: Reply<StoredKeyboardSettings>,
    },
    /// The same two settings on a keyboard that says what it holds ("AA"):
    /// only what the user changed.
    WriteHeldSettings {
        choice: OwnChoice,
        reply: Reply<()>,
    },
    /// Records imported from a backup file replace this computer's; they
    /// were not written from here (`written_ms: None`).
    ImportKeyboardSettings(KeyboardSettingsRecord, Reply<()>),
    /// The guide tries the keyboard's own settings (flash): what was last
    /// saved from here is put back when the guide is done with them.
    TrySettings {
        reply: Reply<()>,
    },
    /// A change of the keyboard's own settings was cut off: what it held
    /// before the one made `at_ms` goes back (flash), because the user said
    /// so.
    PutSettingsBack {
        at_ms: u64,
        reply: Reply<()>,
    },
    /// The paired Bluetooth devices changed, as Windows' events tell (or the
    /// simulator): pairing, unpairing, the "connected" property.
    BlePeers(Vec<BlePeer>),
    /// The simulator's cable and Bluetooth keyboard change (`sim_radio`):
    /// its paired devices then reach [`Request::BlePeers`]' path.
    #[cfg(any(test, feature = "sim"))]
    SimRadio(crate::sim::SimRadio, Reply<()>),
    /// The guide shows `step` on the keyboard on the cable (`key`, trial.rs):
    /// that way of writing is open until another step or `None`.
    TrialTry {
        key: String,
        step: Option<UnlockStep>,
        reply: Reply<()>,
    },
    /// The user's answer to `step` on that keyboard: "Worked" keeps it open.
    TrialAnswer {
        key: String,
        step: UnlockStep,
        answer: crate::trial::StepAnswer,
        reply: Reply<()>,
    },
    /// One thing the guide itself has the keyboard with this key do
    /// (guide.rs). Listening and the live step answer at their end.
    GuideStep {
        key: String,
        action: GuideAction,
        reply: Reply<GuideAnswer>,
    },
    /// The guide is left: what runs ends, and what it changed and hasn't put
    /// back is put back.
    GuideStop {
        key: String,
        reply: Reply<GuideAnswer>,
    },
    /// What its owner saw in one of the guide's two looks at a live light;
    /// the light from before goes back.
    GuideLightAnswer {
        key: String,
        trial: LightTrial,
        answer: LightSeen,
        reply: Reply<GuideAnswer>,
    },
    /// Lights that come by themselves, where they cost writes
    /// (alert_lights.rs): its owner turns them on or off.
    SetAlertLights {
        on: bool,
        reply: Reply<()>,
    },
    /// One of them can't come any more today: whether that is to be said.
    AlertsFull(Reply<bool>),
    /// The lights its owner can pick from as the one it has now.
    GuideLights {
        key: String,
        reply: Reply<Vec<crate::dto::EffectRequest>>,
    },
    /// The app closes: a keyboard whose live light ends with a write gets its
    /// own light back now.
    PutBack(Reply<()>),
    /// Unlocks brought in from elsewhere (the 1.4.0 beta's guide): added.
    TrialBringIn {
        key: String,
        steps: Vec<UnlockStep>,
        reply: Reply<bool>,
    },
    /// Read an unsupported "AA"-shaped keyboard's identity (its device
    /// information, nothing else), on the user's request (plan Konu 3.4).
    ReadIdentity {
        id: String,
        reply: Reply<IdentityInfo>,
    },
    /// Ask an unsupported keyboard whose family is known what it is, because
    /// its owner is about to send its details (kinds.rs). What came goes
    /// into the next [`Self::DescribeUnsupported`].
    AskUnsupported {
        id: String,
        reply: Reply<()>,
    },
    /// The user picked `model` for the unsupported keyboard `id`, one of its
    /// choices (choice.rs). Nothing is sent to the keyboard.
    Choose {
        id: String,
        model: String,
        reply: Reply<()>,
    },
    /// Take the pick of `model` back.
    Unchoose {
        model: String,
        reply: Reply<()>,
    },
}

/// What a frame request sets: the preview or one background layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FrameSlot {
    Live,
    Layer(LightLayer),
}

impl Request {
    /// The slot a `SetLive` or `SetLayer` sets (with a frame or `None`).
    fn frame_slot(&self) -> Option<FrameSlot> {
        match self {
            Self::SetLive(..) => Some(FrameSlot::Live),
            Self::SetLayer(layer, _) => Some(FrameSlot::Layer(*layer)),
            _ => None,
        }
    }

    /// Talks to a keyboard (or reads a device) and takes a while. Such a
    /// request runs in a turn of its own, after the frame set before it
    /// went out, as every request did before frames were batched. The
    /// others only change what the actor holds, so the order they are
    /// applied in within a turn is all that matters. Every variant is named
    /// so a new one has to be placed.
    fn uses_keyboard(&self) -> bool {
        match self {
            Self::ApplyEffect(..)
            | Self::ApplyPerKey { .. }
            | Self::RemoveKeyColors(_)
            | Self::LightAnswer { .. }
            | Self::SyncClock(_)
            | Self::ApplyKeymap { .. }
            | Self::ApplyMacros { .. }
            | Self::RereadKeyboard(_)
            | Self::AskAgain(_)
            | Self::LookedAt
            | Self::DescribeUnsupported { .. }
            | Self::UploadScreen { .. }
            | Self::RestoreKeyboard { .. }
            | Self::WriteKeyboardSettings { .. }
            | Self::WriteHeldSettings { .. }
            | Self::TrySettings { .. }
            | Self::GuideStep { .. }
            | Self::GuideStop { .. }
            | Self::GuideLightAnswer { .. }
            | Self::GuideLights { .. }
            | Self::PutBack(_)
            | Self::PutSettingsBack { .. }
            | Self::ReadIdentity { .. }
            | Self::AskUnsupported { .. } => true,
            Self::Refresh
            | Self::ImportKeyboardSettings(..)
            | Self::BlePeers(_)
            | Self::SetLive(..)
            | Self::SetLayer(..)
            | Self::TurnedOff(_)
            | Self::SetQuiet(_)
            | Self::SetGameTried(_)
            | Self::SetAgentInQuiet(_)
            | Self::LightAbout(..)
            | Self::SetLightOrder(..)
            | Self::SetMirror(_)
            | Self::MirrorGlance(_)
            | Self::SetCalibration(_)
            | Self::ConfirmFirmware(_)
            | Self::SetClockAuto(..)
            | Self::WriteBlocked(..)
            | Self::TrialTry { .. }
            | Self::TrialAnswer { .. }
            | Self::TrialBringIn { .. }
            | Self::SetAlertLights { .. }
            | Self::AlertsFull(_)
            | Self::Choose { .. }
            | Self::Unchoose { .. } => false,
            #[cfg(any(test, feature = "sim"))]
            Self::SimRadio(..) => false,
        }
    }
}

/// The requests to handle in one turn, from the front of `waiting`:
///
/// * a request that uses the keyboard, alone;
/// * else every request up to the next one that does, with each frame
///   request left out when a later one in the same run sets the same slot
///   (the preview, or the same layer; a `None` that takes the layer away
///   counts as a frame too).
///
/// Nothing is reordered, and only frame requests are ever left out: every
/// other request (each with its reply) is handled, in order. A frame left
/// out is one nothing would have shown: its slot is set again later in the
/// same turn, no frame goes out within a turn, and no request in the run
/// reads the slot. A run never reaches past a request that uses the
/// keyboard, so the frames set before a screen upload or a write still go
/// out before it, and the ones after it come after it.
fn next_batch(waiting: &mut VecDeque<Request>) -> Vec<Request> {
    if waiting.front().is_some_and(Request::uses_keyboard) {
        return waiting.pop_front().into_iter().collect();
    }
    let end = waiting.iter().position(Request::uses_keyboard).unwrap_or(waiting.len());
    let mut set = Vec::new();
    let mut batch: Vec<Request> = waiting
        .drain(..end)
        .rev()
        .filter(|r| match r.frame_slot() {
            Some(slot) if set.contains(&slot) => false,
            Some(slot) => {
                set.push(slot);
                true
            }
            None => true,
        })
        .collect();
    batch.reverse();
    batch
}

/// How a screen upload ended.
#[derive(Debug, Clone)]
pub struct ScreenUploadResult {
    /// Record id of the keyboard written to (`DetectedKeyboard::record_id`).
    pub record_id: Option<String>,
    /// Whether the keyboard's flash was touched (the session was opened),
    /// even if the upload then failed: it counts towards wear.
    pub flash_written: bool,
    pub error: Option<String>,
}

/// A RAM-only frame in UI colours (sRGB). Calibration and the linear
/// brightness `level` (0–1) are applied when the frame is sent, so a
/// calibration change shows up on the next frame.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveFrame {
    pub colors: Vec<(u8, Rgb)>,
    pub level: f32,
}

/// Background light layers, from the bottom up as they come (owner's
/// decision, 2026-11-10; the game and profile layers 2026-11-16; music and
/// the agents 2026-11-22). The user can put them in another order
/// (on_keys.rs [`LightOrder`], 1.4.2); what is said below about what waits
/// for what is the order they come in. A live frame covers the whole
/// keyboard, so the keyboard's own saved light only shows when no layer is
/// set.
///
/// * `Profile`: the per-key design of the profile linked to the program in
///   front (per-app profiles), shown without writing the flash.
/// * `Gauges`: the system gauges (processor, graphics, memory bars) with
///   the rest of the keys dark or tinted.
/// * `Music`: the music lights, moving with the sound the PC plays, set
///   only while something plays. The gauges and the profile wait while it
///   shows.
/// * `Game`: a game's lights while a game session runs (its keys
///   highlighted, or League of Legends' health and events). The music and
///   the gauges wait while it shows.
/// * `Timer`: the focus timer. It uses the whole keyboard ("the light left
///   is the time left"), so the music and the gauges wait while it shows.
/// * `Agent`: the AI agents' and scripts' signals (`agent`), over whichever
///   of the five above shows. Only the keys it names: every key (an agent
///   waiting for the user covers the keyboard) or a few. The alerts, the
///   reminders and the nudges stay on top, so a muted microphone or a
///   meeting's key is never hidden by an agent.
/// * `Alerts`: only the keys it names (volume bar for a moment, the
///   microphone key), on top of the agents' keys, the timer or the gauges.
/// * `Reminders`: only the keys it names (a key blinking before a meeting),
///   on top of those.
/// * `Nudges`: only the keys it names (the wave of a reminder going off,
///   for a few seconds), on top of everything else.
///
/// A preview the user edits on the Lighting page (`SetLive`) goes over all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LightLayer {
    Profile,
    Gauges,
    Music,
    Game,
    Timer,
    Agent,
    Alerts,
    Reminders,
    Nudges,
}

impl LightLayer {
    /// It shows for seconds, now and then: no live stream is opened for it
    /// alone where that costs a write (`kb_devices::Facts::brief_lights`).
    /// A per-app profile's light is one of them: it comes and goes with the
    /// window in front.
    fn brief(self) -> bool {
        match self {
            Self::Gauges | Self::Music | Self::Game | Self::Timer => false,
            Self::Profile | Self::Agent | Self::Alerts | Self::Reminders | Self::Nudges => true,
        }
    }

    /// A short light that may open a stream by itself all the same once its
    /// owner allowed it, so many times a day (alert_lights.rs). Not a per-app
    /// profile's, which comes with every other window, nor the gauges' and
    /// the volume's: they would use up a day in minutes.
    fn comes_alone(self) -> bool {
        matches!(self, Self::Agent | Self::Reminders | Self::Nudges)
    }

    /// The feature (feature registry) that draws this layer. Every layer is
    /// named, so a new one has to say whose it is.
    pub fn feature(self) -> FeatureId {
        match self {
            Self::Profile => FeatureId::ProfilesByApp,
            Self::Gauges | Self::Alerts => FeatureId::Gauges,
            Self::Music => FeatureId::Music,
            Self::Game => FeatureId::Games,
            Self::Timer => FeatureId::Focus,
            Self::Agent => FeatureId::Agents,
            Self::Reminders => FeatureId::Calendar,
            Self::Nudges => FeatureId::Reminders,
        }
    }
}

/// A live stream that costs writes, and how long it stays open
/// ([`STREAM_STAYS`]).
struct StreamStays {
    until: Instant,
    /// The features whose lights showed last, of those that stay. Not what a
    /// page shows: that ends by its owner's own hand.
    of: Vec<FeatureId>,
}

/// Whether the lights a feature puts on the keys end by their owner's own
/// hand, and not by themselves ([`Request::TurnedOff`]). Its worker asks on
/// each pass, after what it sent.
#[derive(Debug, Default)]
pub(crate) struct ByHand {
    on: bool,
    tried: bool,
    shows: bool,
}

impl ByHand {
    /// `on`: the feature is, and wasn't stopped; `tried`: what is on the keys
    /// is only tried; `shows`: something is. True when it was just turned
    /// off, and when a light goes while it is off or only tried.
    pub fn ended(&mut self, on: bool, tried: bool, shows: bool) -> bool {
        let before = std::mem::replace(self, Self { on, tried, shows });
        let gone = before.shows && !shows;
        (before.on && !on) || (gone && (before.tried || !on))
    }
}

/// A game wants the keyboard left alone (the game session's quiet mode).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Quiet {
    #[default]
    Off,
    /// Only the meetings' and reminders' lights and cards.
    ButReminders,
    /// Nothing at all.
    All,
}

/// The layers that still show while a game wants the keyboard left alone:
/// the meetings' and reminders' when the user lets them through, the game
/// layer when it is the user's own try, and the agents' when the user
/// turned their "hide while playing" off (`agent_in_quiet`).
pub(crate) fn quiet_layers(l: &Layers, quiet: Quiet, game_tried: bool, agent_in_quiet: bool) -> Layers {
    let reminders = quiet == Quiet::ButReminders;
    Layers {
        game: l.game.clone().filter(|_| game_tried),
        agent: l.agent.clone().filter(|_| agent_in_quiet),
        reminders: l.reminders.clone().filter(|_| reminders),
        nudges: l.nudges.clone().filter(|_| reminders),
        ..Layers::default()
    }
}

/// Whether a layer shows: any while no game wants quiet, else one of those
/// [`quiet_layers`] lets through (without copying them: the run loop asks
/// often). The actor streams frames while one does.
fn shows_a_layer(l: &Layers, quiet: Quiet, game_tried: bool, agent_in_quiet: bool) -> bool {
    let reminders = quiet == Quiet::ButReminders && (l.reminders.is_some() || l.nudges.is_some());
    match quiet {
        Quiet::Off => l.any(),
        _ => reminders || (game_tried && l.game.is_some()) || (agent_in_quiet && l.agent.is_some()),
    }
}

/// The turn after the one that was `due`, for work every `every` that began
/// at `start`. Counted from when it was due: Windows wakes a waiting thread
/// up to 16 ms late, and counted from the start each delay would add up.
/// Work that woke early keeps its turn; a missed turn is not made up for.
fn next_turn(due: Instant, start: Instant, every: Duration) -> Instant {
    if start < due {
        due
    } else if start < due + every {
        due + every
    } else {
        start + every
    }
}

/// The least sleep of a loop that keeps a [`Beat`]: on a slow computer a pass
/// may take longer than its turn.
const BEAT_REST: Duration = Duration::from_millis(5);

/// The beat of a loop that works out pictures for the live lights: its passes
/// begin `every` apart, however long each took ([`next_turn`]).
pub(crate) struct Beat {
    every: Duration,
    due: Instant,
}

impl Beat {
    pub(crate) fn new(every: Duration) -> Self {
        Self { every, due: Instant::now() }
    }

    /// How long to sleep after the pass that began at `start` and asks for
    /// `wait`. Any other wait than the beat's own is taken as it is.
    pub(crate) fn sleep(&mut self, start: Instant, wait: Duration) -> Duration {
        self.sleep_at(start, Instant::now(), wait)
    }

    fn sleep_at(&mut self, start: Instant, now: Instant, wait: Duration) -> Duration {
        if wait != self.every {
            return wait;
        }
        self.due = next_turn(self.due, start, self.every);
        self.due.saturating_duration_since(now).max(BEAT_REST)
    }
}

/// When the turn of a live frame that was `due` and went out from `start` to
/// `end` is up. Its time on the cable is part of the turn. Not while frames
/// fail (`failing`): then the keyboard has the whole turn to recover.
fn live_turn(due: Instant, start: Instant, end: Instant, failing: bool) -> Instant {
    if failing {
        end + LIVE_EVERY
    } else {
        next_turn(due, start, LIVE_EVERY).max(end + LIVE_REST)
    }
}

/// When a frame set now should go out: at once, unless the last one's turn
/// ([`live_turn`]) is not up yet; then when it is. A producer's new frame
/// and the loop's resend could otherwise both go in the same timer step,
/// doubling the frames the keyboard gets.
fn live_due(now: Instant, last_turn: Option<Instant>) -> Instant {
    last_turn.map_or(now, |t| now.max(t))
}

/// A key's colour as the window shows it: what the LED looks like, in monitor
/// colours.
fn as_shown(cal: LedCalibration, led: u8, c: Rgb) -> LedColor {
    let [r, g, b] = cal.inverse(c);
    LedColor { led, r, g, b }
}

/// When the run loop wakes next: the next look for keyboards, the next
/// frame or mirror read (`frames`), or the clock sync. A sync waits while a
/// game wants the keyboard left alone (`SetQuiet` wakes the loop when that
/// ends), so a due one must not wake it then: it would never sleep.
fn wake_at(enumerate: Instant, frames: Option<Instant>, clock_due: Option<Instant>, quiet: Quiet) -> Instant {
    let due = clock_due.filter(|_| quiet == Quiet::Off);
    [frames, due].into_iter().flatten().fold(enumerate, Instant::min)
}

/// One LED of a composed frame: UI colour and linear brightness (0–1).
pub type LitKey = (u8, Rgb, f32);

/// The background layers, as handed in.
#[derive(Debug, Clone, Default)]
pub struct Layers {
    pub profile: Option<LiveFrame>,
    pub gauges: Option<LiveFrame>,
    pub music: Option<LiveFrame>,
    pub game: Option<LiveFrame>,
    pub timer: Option<LiveFrame>,
    pub agent: Option<LiveFrame>,
    pub alerts: Option<LiveFrame>,
    pub reminders: Option<LiveFrame>,
    pub nudges: Option<LiveFrame>,
}

impl Layers {
    /// The layers that have a frame now.
    pub(crate) fn present(&self) -> impl Iterator<Item = LightLayer> + '_ {
        [
            (LightLayer::Profile, &self.profile),
            (LightLayer::Gauges, &self.gauges),
            (LightLayer::Music, &self.music),
            (LightLayer::Game, &self.game),
            (LightLayer::Timer, &self.timer),
            (LightLayer::Agent, &self.agent),
            (LightLayer::Alerts, &self.alerts),
            (LightLayer::Reminders, &self.reminders),
            (LightLayer::Nudges, &self.nudges),
        ]
        .into_iter()
        .filter(|(_, frame)| frame.is_some())
        .map(|(layer, _)| layer)
    }

    pub(crate) fn get(&self, layer: LightLayer) -> Option<&LiveFrame> {
        match layer {
            LightLayer::Profile => &self.profile,
            LightLayer::Gauges => &self.gauges,
            LightLayer::Music => &self.music,
            LightLayer::Game => &self.game,
            LightLayer::Timer => &self.timer,
            LightLayer::Agent => &self.agent,
            LightLayer::Alerts => &self.alerts,
            LightLayer::Reminders => &self.reminders,
            LightLayer::Nudges => &self.nudges,
        }
        .as_ref()
    }

    pub(crate) fn slot(&mut self, layer: LightLayer) -> &mut Option<LiveFrame> {
        match layer {
            LightLayer::Profile => &mut self.profile,
            LightLayer::Gauges => &mut self.gauges,
            LightLayer::Music => &mut self.music,
            LightLayer::Game => &mut self.game,
            LightLayer::Timer => &mut self.timer,
            LightLayer::Agent => &mut self.agent,
            LightLayer::Alerts => &mut self.alerts,
            LightLayer::Reminders => &mut self.reminders,
            LightLayer::Nudges => &mut self.nudges,
        }
    }

    fn any(&self) -> bool {
        self.profile.is_some()
            || self.gauges.is_some()
            || self.music.is_some()
            || self.game.is_some()
            || self.timer.is_some()
            || self.agent.is_some()
            || self.alerts.is_some()
            || self.reminders.is_some()
            || self.nudges.is_some()
    }
}

/// What the keys show: the preview alone, or, by `order`, the topmost layer
/// that lights the whole keyboard with the keys of those above it on top.
/// As the order comes: the timer (else the game, else the music, else the
/// gauges, else the profile) with the agents', the alerts', the reminders'
/// and then the nudges' keys. `None` when nothing is set.
pub fn compose(live: Option<&LiveFrame>, l: &Layers, order: &LightOrder) -> Option<Vec<LitKey>> {
    let keys = |f: &LiveFrame| f.colors.iter().map(|&(l, c)| (l, c, f.level)).collect::<Vec<_>>();
    if let Some(live) = live {
        return Some(keys(live));
    }
    let mut shown: Vec<&LiveFrame> = Vec::new();
    for &layer in order.top_down() {
        if let Some(f) = l.get(layer) {
            shown.push(f);
            if layer.whole() {
                break;
            }
        }
    }
    let mut from_below = shown.into_iter().rev();
    let mut out = from_below.next().map(keys);
    for over in from_below {
        let base = out.get_or_insert_with(Vec::new);
        for (led, c, level) in keys(over) {
            match base.iter_mut().find(|k| k.0 == led) {
                Some(k) => *k = (led, c, level),
                None => base.push((led, c, level)),
            }
        }
    }
    out
}

/// What the keyboard should be showing, in UI colours (sRGB). The mirror
/// uses it to pick the right red value from each read-back.
#[derive(Debug, Clone, Default)]
pub struct MirrorExpect {
    /// Brightness level (0–5) the keyboard runs at.
    pub level: u8,
    pub colors: Expected,
}

#[derive(Debug, Clone, Default)]
pub enum Expected {
    /// Rainbow effects, or a state the app did not set.
    #[default]
    Unknown,
    /// One colour on every key (single-colour firmware effects).
    Uniform(Rgb),
    /// A per-key design; keys not listed are off.
    PerKey(HashMap<u8, Rgb>),
}

#[derive(Default)]
pub struct Snapshot {
    /// The keyboard on the cable doesn't leave a live light by itself
    /// ([`DeviceHandle::put_back`]).
    pub put_back_at_quit: bool,
    pub keyboards: Vec<KeyboardInfo>,
    /// Keyboards that look like SONiX or AJAZZ ones but match no model.
    pub unsupported: Vec<UnsupportedKeyboard>,
    pub calibration: LedCalibration,
    pub clock: ClockSettings,
    /// What the app last wrote to each model's keymap.
    pub keymaps: Keymaps,
    /// What the app last wrote to each model's macro memory.
    pub macros: MacroRecord,
    /// How many saves of keys or macros were cut off since the app started
    /// (settings.rs `StoredLayer::unsure`).
    pub cut_saves: u32,
    /// What the app last wrote to each keyboard's settings page.
    pub keyboard_settings: KeyboardSettingsRecord,
    /// The untested firmware version ("1.07") the clock sync on connect
    /// waits on until the user says yes. Kept for a window that opens after
    /// the question went out (`firmware-unverified`).
    pub clock_waits_for: Option<String>,
    /// Whether a game wants the keyboard left alone now.
    pub quiet: Quiet,
    /// Who is on the keys, as the UI last heard it.
    pub on_keys: OnKeys,
    /// The diagnostics report's section about the last "AA" keyboard on
    /// the cable (aa.rs `AaDriver::diagnostics`); empty when none was.
    pub aa_diagnostics: Vec<String>,
    /// The USB ids of the "AA" keyboard on the cable: which backups match
    /// it ([`list_keyboard_backups`], read without asking the actor).
    pub aa_usb: Option<kb_core::aa::UsbIdentity>,
    /// What usage data counts about the keyboards now (noted again each
    /// hour, so a new day hears it too).
    pub day_notes: DayNotes,
}

/// The keyboards as usage data counts them (plan Konu 3.2, Konu 11).
#[derive(Debug, Clone, Default)]
pub struct DayNotes {
    pub keyboard: crate::usage::tally::Keyboard,
    /// VID:PID of keyboards Keymotion doesn't know.
    pub unsupported: Vec<String>,
    /// "seen" values (catch.rs `seen_value`).
    pub seen: Vec<String>,
    /// Each feature's state on the keyboards shown.
    pub feature_map: Vec<(FeatureId, String)>,
    /// The connections a known keyboard is on (Konu 5b.5), Bluetooth only
    /// while Windows sees it connected.
    pub connections: Vec<crate::usage::tally::Connection>,
    /// Which parts of the "AA" keyboard's answers keep it read-only.
    pub read_only: Vec<&'static str>,
}

impl DayNotes {
    pub fn apply(&self, t: &mut crate::usage::tally::Tally) {
        t.note_keyboard(self.keyboard);
        for u in &self.unsupported {
            if let Some(v) = crate::usage::tally::short_value(u) {
                t.unsupported.insert(v);
            }
        }
        for s in &self.seen {
            t.note_seen(s);
        }
        for (f, v) in &self.feature_map {
            t.note_feature_state(*f, v);
        }
        for &c in &self.connections {
            t.note_connection(c);
        }
        for part in &self.read_only {
            t.note_read_only(part);
        }
    }
}

/// The wired id the keyboard reports behind the receiver: the model's on the
/// cable, in the receiver mode's command family.
fn cable_ids(model: &Model, mode: &ModeSpec) -> (u16, u16) {
    let protocol = model.protocol_of(mode);
    let cable = model.modes.iter().find(|m| m.kind == ConnectionKind::Usb && model.protocol_of(m) == protocol);
    cable.map_or((0, 0), |m| (m.vid, m.pid))
}

/// Most frames `screen` takes: its maker's limit, and what fits an upload
/// to a panel of its size.
fn most_frames(screen: &kb_devices::ScreenSpec, panel: Panel) -> usize {
    screen.max_frames.map_or(usize::MAX, usize::from).min(panel.max_frames())
}

/// What usage data counts about the keyboards shown: the best state, every
/// keyboard seen, and the feature map of the one the UI shows first.
fn day_notes(
    infos: &[KeyboardInfo],
    unsupported: &[UnsupportedKeyboard],
    detected: &[kb_core::DetectedKeyboard],
) -> DayNotes {
    use crate::usage::tally::Keyboard;
    // A paired Bluetooth keyboard that is away is listed but not in use.
    // One driven by its command family alone isn't known: it is among the
    // unsupported ones, and counted there.
    let family = |model_id: &str| model_id.starts_with(kb_devices::family::ID_PREFIX);
    let keyboard = if infos.iter().any(|i| i.present() && !family(&i.model_id)) {
        Keyboard::Known
    } else if !unsupported.is_empty() {
        Keyboard::Unknown
    } else {
        Keyboard::None
    };
    let table = crate::recognition::current();
    let mut seen = Vec::new();
    for k in detected.iter().filter(|k| !family(&k.model.id)) {
        let kind = match k.connection {
            ConnectionKind::Usb => {
                let (model, mode, firmware) = (k.model, k.mode, k.firmware);
                match (crate::trial::Tried { model, mode, firmware, kept: None, screen: [0, 0] }).standing() {
                    crate::trial::Standing::Verified => "known",
                    crate::trial::Standing::NewFirmware => "new-firmware",
                    crate::trial::Standing::Untested => "untested",
                }
            }
            _ => "known",
        };
        let connection = match k.connection {
            ConnectionKind::Usb => "usb",
            ConnectionKind::Dongle => "dongle",
            ConnectionKind::Bluetooth => "bluetooth",
        };
        let firmware = k.firmware.map(kb_devices::firmware_text).unwrap_or_else(|| "-".into());
        let fp = crate::catch::known_fingerprint(&k.model.id, k.firmware, k.protocol().as_str());
        let listed = table.usb(k.mode.vid, k.mode.pid, k.product.as_deref()).is_some();
        seen.push(crate::catch::seen_value(
            kind,
            k.mode.vid,
            k.mode.pid,
            &firmware,
            connection,
            &fp,
            listed,
            k.product.as_deref(),
        ));
    }
    let mut ids = Vec::new();
    // One Keymotion knows and only waits for the cable isn't unknown.
    for u in unsupported.iter().filter(|u| u.waiting.is_none()) {
        let mut parts = u.id.split(':');
        let (Some(vid), Some(pid), bus) = (parts.next(), parts.next(), parts.next().unwrap_or("usb")) else { continue };
        ids.push(format!("{vid}:{pid}"));
        let vid = u16::from_str_radix(vid, 16).unwrap_or_default();
        let pid = u16::from_str_radix(pid, 16).unwrap_or_default();
        let kind = if u.receiver { "receiver" } else { "unknown" };
        seen.push(crate::catch::seen_value(
            kind,
            vid,
            pid,
            &u.firmware,
            bus,
            &u.fingerprint,
            u.ajazz_name.is_some(),
            u.name.as_deref(),
        ));
    }
    let shown = infos.iter().min_by_key(|i| i.focus_rank());
    DayNotes {
        keyboard,
        unsupported: ids,
        seen,
        feature_map: shown.map(crate::catch::feature_map).unwrap_or_default(),
        connections: infos.iter().filter_map(KeyboardInfo::usage_connection).collect(),
        read_only: Vec::new(),
    }
}

/// The keyboard backups in `dir`, oldest first; those of the keyboard with
/// `usb` marked as restorable. Only the files are read.
pub fn list_keyboard_backups(dir: &std::path::Path, usb: Option<kb_core::aa::UsbIdentity>) -> Vec<KeyboardBackupInfo> {
    fn info<S: Held>(
        (file, b): (String, KeyboardBackup<S>),
        usb: Option<kb_core::aa::UsbIdentity>,
        color_known: bool,
        (holds_fn, holds_magnetic): (bool, bool),
        profile: Option<u8>,
    ) -> KeyboardBackupInfo {
        KeyboardBackupInfo {
            file,
            saved_at_ms: b.saved_at_ms,
            reason: match b.reason {
                backups::Reason::FirstConnect => KeyboardBackupReason::FirstConnect,
                backups::Reason::BeforeRestore => KeyboardBackupReason::BeforeRestore,
                backups::Reason::Changed => KeyboardBackupReason::Changed,
            },
            record_id: b.record_id.clone(),
            firmware: kb_devices::firmware_text(b.release),
            matches: usb.is_some_and(|u| b.is_of(u)),
            color_known,
            holds_fn,
            holds_magnetic,
            profile,
            damaged: false,
        }
    }
    /// One that can't be read: there is more to say than that it is gone.
    fn damaged<S: Held>(dir: &std::path::Path, usb: Option<kb_core::aa::UsbIdentity>) -> Vec<KeyboardBackupInfo> {
        let list = keyboard_backups::damaged::<S>(dir).into_iter();
        list.map(|(file, pid, release, saved_at_ms)| KeyboardBackupInfo {
            file,
            saved_at_ms,
            reason: KeyboardBackupReason::Changed,
            record_id: String::new(),
            firmware: kb_devices::firmware_text(release),
            matches: usb.is_some_and(|u| (u.pid, u.release) == (pid, release)),
            color_known: false,
            holds_fn: false,
            holds_magnetic: false,
            profile: None,
            damaged: true,
        })
        .collect()
    }
    let aa = backups::list(dir).into_iter().map(|b| {
        let s = &b.1.snapshot;
        let (color, holds) = (s.effect_color.is_some(), (!s.fn_keymap.is_empty(), !s.magnetic.is_empty()));
        info(b, usb, color, holds, None)
    });
    // The Fn layers are in such a backup and never go back.
    let spark = keyboard_backups::list::<SparkSnapshot>(dir).into_iter().map(|b| {
        let (profile, magnetic) = (b.1.snapshot.profile + 1, b.1.snapshot.device.magnetic());
        info(b, usb, true, (false, magnetic), Some(profile))
    });
    let unread = damaged::<kb_core::aa::AaSnapshot>(dir, usb).into_iter().chain(damaged::<SparkSnapshot>(dir, usb));
    let mut all: Vec<KeyboardBackupInfo> = aa.chain(spark).chain(unread).collect();
    all.sort_by_key(|b| b.saved_at_ms);
    all
}

/// One step of a screen upload, in order (uploads run one at a time). The
/// screen library uses it to keep an "incomplete" mark on disk while the
/// GIF page is being written, so a crash or a quit midway shows up on the
/// next start, and to refuse an upload that would cost the keyboard its
/// clock page unasked (plan K-13): every upload passes here, whoever asked
/// for it (a library item, a live card, the screen going back to the own
/// picture).
pub enum ScreenWriteStep<'a> {
    /// The upload session is about to open; nothing is written yet, and an
    /// `Err` refuses it (nothing is written, no [`Self::Ended`] follows).
    /// `label` is the request's id (a library item, or `live:<source>`);
    /// `record_id` the keyboard's record id.
    Starting { label: &'a str, record_id: Option<&'a str> },
    /// It ended: `ok` finished, else failed after (`flash_written`) or
    /// before touching the flash.
    Ended { flash_written: bool, ok: bool },
}

pub type ScreenWriteHook = Box<dyn Fn(ScreenWriteStep<'_>) -> Result<(), String> + Send>;

/// The flash write in progress, shared by the actor and the close guard.
/// While one runs the UI is told (`flash-write`) and Windows is asked to
/// hold a shutdown with a reason.
#[derive(Clone)]
pub struct FlashState {
    /// 0: none, else a [`FlashWrite`] code.
    kind: Arc<AtomicU8>,
    reason: Arc<Mutex<String>>,
    app: Ui,
}

/// Where the actor's events go: the app's windows, or nowhere (the tests
/// run the actor without a window). Behind a trait object, so the tests'
/// binary does not link Tauri's window code (which would need the app's
/// Windows manifest to start).
#[derive(Clone)]
struct Ui(Option<Arc<dyn UiSink>>);

/// What the actor does with the app's windows.
trait UiSink: Send + Sync {
    fn emit(&self, event: &str, payload: serde_json::Value) -> Result<(), String>;
    /// `ShutdownBlockReasonCreate` (with a reason) or `…Destroy` on the
    /// main window.
    fn hold_shutdown(&self, reason: Option<String>);
    /// Keymotion wrote a keymap layer of the keyboard `record` (LED →
    /// entry, before and now), for the keys with an action.
    fn keys_written(&self, _record: &str, _layer: Layer, _before: &LayerEntries, _after: &LayerEntries) {}
    /// A light that should have come didn't, for today's are used up: say it
    /// another way. `first`: say that too.
    fn alert_missed(&self, _layer: LightLayer, _about: Option<String>, _first: bool) {}
}

type LayerEntries = BTreeMap<String, String>;

impl UiSink for AppHandle {
    fn keys_written(&self, record: &str, layer: Layer, before: &LayerEntries, after: &LayerEntries) {
        use tauri::Manager;
        if let Some(actions) = self.try_state::<Arc<crate::actions::ActionsHandle>>() {
            actions.keys_written(record, layer == Layer::Fn, before, after);
        }
    }

    fn emit(&self, event: &str, payload: serde_json::Value) -> Result<(), String> {
        Emitter::emit(self, event, payload).map_err(|e| e.to_string())
    }

    fn alert_missed(&self, layer: LightLayer, about: Option<String>, first: bool) {
        use tauri::Manager;
        let texts = self.try_state::<Arc<crate::tray::Background>>().map(|b| b.texts()).unwrap_or_default();
        let app_id = crate::notify::app_id(&self.config().identifier);
        let (title, full, tag) = match layer {
            LightLayer::Agent => {
                let says = alert_lights::agent_says(&texts.agent_words, &texts.locale, about.as_deref());
                // The news of another doesn't take its place.
                let tag = if alert_lights::agent_waits(about.as_deref()) { "alert-agent-waits" } else { "alert-agent" };
                (says, texts.alerts_full_agents, tag)
            }
            _ => (about.unwrap_or(texts.alert_meeting), texts.alerts_full, "alert-calendar"),
        };
        let body = if first { full } else { String::new() };
        // Off this thread: Windows can take its time.
        std::thread::spawn(move || {
            let notice = crate::notify::Notice {
                title: &title,
                body: &body,
                tag: Some(tag),
                ..crate::notify::Notice::default()
            };
            if let Err(e) = crate::notify::show_notice(&app_id, &notice) {
                tracing::warn!(tag, "alert notification not shown: {e}");
            }
        });
    }

    /// Windows takes these only from the window's own thread.
    fn hold_shutdown(&self, reason: Option<String>) {
        #[cfg(windows)]
        {
            use tauri::Manager;
            let app = self.clone();
            let r = self.run_on_main_thread(move || {
                let Some(hwnd) = app.get_webview_window("main").and_then(|w| w.hwnd().ok()) else { return };
                let hwnd = hwnd.0 as isize;
                let ok = match &reason {
                    Some(text) => kb_winsys::block_shutdown(hwnd, text),
                    None => kb_winsys::unblock_shutdown(hwnd),
                };
                if !ok {
                    tracing::debug!(hold = reason.is_some(), "shutdown hold not changed");
                }
            });
            if let Err(e) = r {
                tracing::warn!("shutdown hold not set: {e}");
            }
        }
        #[cfg(not(windows))]
        let _ = reason;
    }
}

impl Ui {
    fn app(app: AppHandle) -> Self {
        Self(Some(Arc::new(app)))
    }

    fn emit<S: serde::Serialize>(&self, event: &str, payload: S) -> Result<(), String> {
        match &self.0 {
            Some(sink) => sink.emit(event, serde_json::to_value(payload).map_err(|e| e.to_string())?),
            None => Ok(()),
        }
    }

    fn alert_missed(&self, layer: LightLayer, about: Option<String>, first: bool) {
        if let Some(sink) = &self.0 {
            sink.alert_missed(layer, about, first);
        }
    }

    fn keys_written(&self, record: &str, layer: Layer, before: &LayerEntries, after: &LayerEntries) {
        if let Some(sink) = &self.0 {
            sink.keys_written(record, layer, before, after);
        }
    }
}

impl FlashState {
    fn new(app: Ui) -> Self {
        Self { kind: Arc::new(AtomicU8::new(0)), reason: Arc::new(Mutex::new(WRITE_REASON.into())), app }
    }

    pub fn current(&self) -> Option<FlashWrite> {
        match self.kind.load(Ordering::SeqCst) {
            1 => Some(FlashWrite::Screen),
            2 => Some(FlashWrite::Settings),
            _ => None,
        }
    }

    /// The text Windows shows during a write, in the UI language.
    pub fn set_reason(&self, text: &str) {
        let text: String = text.chars().filter(|c| !c.is_control()).take(200).collect();
        if let (false, Ok(mut r)) = (text.trim().is_empty(), self.reason.lock()) {
            *r = text;
        }
    }

    /// A write starts; it ends when the guard drops. The event goes out
    /// before the flag is set: a close request that sees the flag finds the
    /// UI already told. One that starts within another is a part of it, and
    /// ends nothing.
    fn begin(&self, kind: FlashWrite) -> FlashWriteGuard {
        if self.current().is_some() {
            return FlashWriteGuard(None);
        }
        let _ = self.app.emit(EVENT_FLASH_WRITE, Some(kind));
        self.kind.store(if kind == FlashWrite::Screen { 1 } else { 2 }, Ordering::SeqCst);
        let reason = self.reason.lock().map(|r| r.clone()).unwrap_or_else(|_| WRITE_REASON.into());
        self.hold_shutdown(Some(reason));
        FlashWriteGuard(Some(self.clone()))
    }

    fn end(&self) {
        self.kind.store(0, Ordering::SeqCst);
        let _ = self.app.emit(EVENT_FLASH_WRITE, None::<FlashWrite>);
        self.hold_shutdown(None);
    }

    fn hold_shutdown(&self, reason: Option<String>) {
        if let Some(sink) = &self.app.0 {
            sink.hold_shutdown(reason);
        }
    }
}

/// Ends the flash write when dropped (also on an early return); `None`: it is
/// a part of one that goes on.
struct FlashWriteGuard(Option<FlashState>);

impl Drop for FlashWriteGuard {
    fn drop(&mut self) {
        if let Some(state) = &self.0 {
            state.end();
        }
    }
}

/// Cancelling screen uploads, each by its id: the one that runs stops
/// before its next part ("AA"; "04 xx" cannot stop and finishes), one still
/// waiting its turn does not start. A cancel never reaches another upload.
#[derive(Default)]
pub struct UploadCancels(Mutex<UploadQueue>);

#[derive(Default)]
struct UploadQueue {
    /// The upload that runs, and its stop flag.
    running: Option<(String, Arc<AtomicBool>)>,
    /// Uploads sent to the actor and not started yet; `true`: cancelled.
    waiting: Vec<(String, bool)>,
}

impl UploadCancels {
    fn lock(&self) -> std::sync::MutexGuard<'_, UploadQueue> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// An upload with this id was sent to the actor.
    fn queued(&self, id: &str) {
        self.lock().waiting.push((id.to_string(), false));
    }

    /// It will not start after all (the actor did not take it).
    fn unqueued(&self, id: &str) {
        let mut q = self.lock();
        if let Some(i) = q.waiting.iter().position(|(w, _)| w == id) {
            q.waiting.remove(i);
        }
    }

    /// Stop the upload with this id: the one that runs, else the first one
    /// waiting. Nothing else.
    pub fn cancel(&self, id: &str) -> bool {
        let mut q = self.lock();
        if let Some((running, stop)) = &q.running {
            if running == id {
                stop.store(true, Ordering::SeqCst);
                return true;
            }
        }
        match q.waiting.iter_mut().find(|(w, cancelled)| w == id && !*cancelled) {
            Some((_, cancelled)) => {
                *cancelled = true;
                true
            }
            None => false,
        }
    }

    /// The actor starts the upload with this id: its stop flag, or `None`
    /// when it was cancelled while it waited.
    fn start(&self, id: &str) -> Option<Arc<AtomicBool>> {
        let mut q = self.lock();
        let cancelled = match q.waiting.iter().position(|(w, _)| w == id) {
            Some(i) => q.waiting.remove(i).1,
            None => false,
        };
        if cancelled {
            return None;
        }
        let stop = Arc::new(AtomicBool::new(false));
        q.running = Some((id.to_string(), stop.clone()));
        Some(stop)
    }

    fn ended(&self) {
        self.lock().running = None;
    }
}

/// A screen upload stopped before it began.
pub const ERR_UPLOAD_CANCELLED: &str = "screen upload cancelled before it started";

/// What a refused write says when a modifier key looks held
/// ([`Actor::check_no_stuck_keys`]); the keys follow in brackets.
/// lib/errorRules.ts matches it.
pub const STUCK_KEYS: &str = "a key looks held, so nothing was written: a macro may be playing on the keyboard";
/// How long after the save starts the held keys are first looked at, then
/// how many times, and over how long.
const STUCK_AFTER: Duration = Duration::from_millis(300);
const STUCK_SAMPLES: usize = 5;
const STUCK_SPAN: Duration = Duration::from_millis(400);

/// The modifier keys held in most of `samples` (a macro pressing and
/// releasing a key still shows it held most of the time; a key pressed
/// once does not), by name, joined: `"Ctrl"`, `"Ctrl, Shift"`.
fn stuck_keys(samples: &[Vec<kb_winsys::held::Modifier>]) -> Option<String> {
    let mut names: Vec<&'static str> = Vec::new();
    for m in kb_winsys::held::Modifier::ALL {
        let held = samples.iter().filter(|s| s.contains(&m)).count();
        if held * 2 > samples.len() && !names.contains(&m.name()) {
            names.push(m.name());
        }
    }
    (!names.is_empty()).then(|| names.join(", "))
}

/// How often background work (live frames, the mirror, device reads) opens
/// an "AA" keyboard again after its channel failed: every open reads the
/// whole keyboard, and a stalling one would keep the actor busy.
const AA_REOPEN_BACKOFF: Duration = Duration::from_secs(30);

/// The same for a keyboard that takes nothing ([`ChannelFailed::stalls`]),
/// by how often it did so already, the last for good: what helps is its
/// cable out and in, and that is seen at once. Every try holds the actor for
/// the second a write waits.
const STALLED_BACKOFF: [Duration; 2] = [AA_REOPEN_BACKOFF, Duration::from_secs(2 * 60)];

/// Nobody looked for keyboards for so long ([`ENUMERATE_EVERY`]): the
/// computer slept, and a keyboard that took nothing may answer now.
const SLEPT_MS: u64 = 10_000;

/// Between the first try to open a keyboard that takes nothing and the
/// second, on a new handle.
const OPEN_ONCE_MORE: Duration = Duration::from_millis(300);

/// Background work waits before opening a failed "AA" channel again.
const ERR_AA_REOPEN_LATER: &str = "the keyboard did not answer when it was opened; it is tried again later";

/// A restore found no keyboard it could read on the cable.
pub const ERR_KEYBOARD_NOT_READ: &str = "the keyboard on the USB cable could not be read";

pub struct DeviceHandle {
    pub snapshot: Arc<Mutex<Snapshot>>,
    /// The flash write in progress (close guard, shutdown hold).
    pub flash: FlashState,
    /// The lights that say something now: uploads of the live screen wait
    /// for them.
    pub lights: LightFirst,
    tx: Sender<Request>,
    uploads: Arc<UploadCancels>,
    /// The data folder (keyboard backups).
    config_dir: Option<std::path::PathBuf>,
}

/// How long a keyboard restore may wait for its turn and run: behind a
/// screen upload it waits minutes, and it is not reported as failed while
/// it still may run.
pub const RESTORE_WAIT: Duration = Duration::from_secs(15 * 60);

impl DeviceHandle {
    /// The "AA" keyboard backups in the data folder, oldest first, read
    /// without the actor (which may be busy with an upload for minutes):
    /// `matches` from the keyboard the last look found on the cable.
    pub fn keyboard_backups(&self) -> Vec<KeyboardBackupInfo> {
        let Some(dir) = self.config_dir.as_deref().map(backups::dir) else { return Vec::new() };
        let usb = self.snapshot.lock().ok().and_then(|s| s.aa_usb);
        list_keyboard_backups(&dir, usb)
    }

    pub fn send(&self, r: Request) -> Result<(), String> {
        self.tx.send(r).map_err(|_| "device actor stopped".to_string())
    }

    /// Stop the screen upload with this id, running or waiting; whether
    /// there was one.
    pub fn cancel_upload(&self, id: &str) -> bool {
        self.uploads.cancel(id)
    }

    /// The record id of the keyboard on the cable that takes writes: the
    /// one a screen upload goes to.
    pub fn usb_record(&self) -> Option<String> {
        let snap = self.snapshot.lock().ok()?;
        snap.keyboards
            .iter()
            .find(|k| k.connection == crate::dto::Connection::Usb && k.has_command_channel)
            .map(|k| k.record_id.clone())
    }

    /// The app closes: a keyboard with a live light that only a write ends
    /// gets its own light back ([`Request::PutBack`]).
    pub fn put_back(&self, wait: Duration) {
        if !self.snapshot.lock().is_ok_and(|s| s.put_back_at_quit) {
            return;
        }
        match self.call_waiting(wait, Request::PutBack) {
            Ok(()) => tracing::info!("closing: nothing of the app's is left open on the keyboard"),
            Err(e) => tracing::info!("closing: left to the next start: {e}"),
        }
    }

    /// No frame of a light reaches the keys now: a picture goes up, or a save
    /// runs. A light that says something begins when that is over
    /// (light_first.rs). Not after a save where a light costs a write: one
    /// that came again would cost another.
    pub fn covers_lights(&self) -> bool {
        match self.flash.current() {
            None => false,
            Some(FlashWrite::Screen) => true,
            Some(FlashWrite::Settings) => self.snapshot.lock().is_ok_and(|snap| {
                let usb = snap.keyboards.iter().find(|k| k.connection == crate::dto::Connection::Usb);
                usb.is_none_or(|k| k.facts.brief_lights)
            }),
        }
    }

    /// Whether a live card can go to the keyboard on the cable: it has the
    /// screen they are drawn for, and pictures don't wait for the test
    /// guide there (each try would be refused, again and again). True
    /// without a keyboard: the card waits for the cable.
    pub fn takes_cards(&self) -> bool {
        let Ok(snap) = self.snapshot.lock() else { return true };
        let usb = snap.keyboards.iter().find(|k| k.connection == crate::dto::Connection::Usb && k.has_command_channel);
        usb.is_none_or(crate::catch::takes_cards)
    }

    /// Send a request carrying a reply channel and wait for the answer.
    pub fn call<T>(&self, make: impl FnOnce(Reply<T>) -> Request) -> Result<T, String> {
        self.call_waiting(Duration::from_secs(20), make)
    }

    /// [`Self::call`] for a save, or a step of the guide: up to `usual`, or as
    /// long as the keyboard on the cable may take for one
    /// (`kb_devices::Facts::saves_take`).
    pub fn call_saving<T>(&self, usual: Duration, make: impl FnOnce(Reply<T>) -> Request) -> Result<T, String> {
        let longer = self.snapshot.lock().ok().and_then(|snap| {
            let usb = snap.keyboards.iter().find(|k| k.connection == crate::dto::Connection::Usb);
            usb.and_then(|k| k.facts.saves_take)
        });
        self.call_waiting(longer.map_or(usual, |wait| wait.max(usual)), make)
    }

    /// [`Self::call`], waiting up to `wait`: for a request that may queue
    /// behind a screen upload (minutes) and must not be reported as failed
    /// while it still waits its turn (a keyboard restore).
    pub fn call_waiting<T>(&self, wait: Duration, make: impl FnOnce(Reply<T>) -> Request) -> Result<T, String> {
        let (tx, rx) = mpsc::channel();
        self.send(make(tx))?;
        rx.recv_timeout(wait).map_err(|_| ERR_NO_ANSWER_IN_TIME.to_string())?
    }

    /// Upload to the screen and wait (long) for the outcome.
    pub fn upload_screen(&self, id: String, anim: ScreenAnimation, by: FeatureId) -> ScreenUploadResult {
        let (tx, rx) = mpsc::channel();
        self.uploads.queued(&id);
        let label = id.clone();
        if let Err(e) = self.send(Request::UploadScreen { id, anim: Box::new(anim), by, reply: tx }) {
            self.uploads.unqueued(&label);
            return ScreenUploadResult { record_id: None, flash_written: false, error: Some(e) };
        }
        rx.recv_timeout(SCREEN_UPLOAD_TIMEOUT).unwrap_or_else(|_| ScreenUploadResult {
            record_id: None,
            flash_written: true,
            error: Some("keyboard did not finish the upload in time".into()),
        })
    }
}

/// Start the actor. `config_dir` is where clock sync history and the keymap
/// record are saved; without it they last only for this run. `screen_hook`
/// hears each screen upload start and end. `ports` makes, on the actor's
/// thread, where keyboards come from (the HID subsystem, or the simulator
/// in a debug build).
pub fn spawn(
    app: AppHandle,
    calibration: LedCalibration,
    config_dir: Option<PathBuf>,
    screen_hook: ScreenWriteHook,
    ports: Box<dyn FnOnce() -> Ports + Send>,
) -> DeviceHandle {
    let flash = FlashState::new(Ui::app(app.clone()));
    let clock = config_dir.as_deref().map(settings::load_clock).unwrap_or_default();
    let keymaps = config_dir.as_deref().map(settings::load_keymaps).unwrap_or_default();
    let macros = config_dir.as_deref().map(settings::load_macros).unwrap_or_default();
    let keyboard_settings = config_dir.as_deref().map(settings::load_keyboard_settings).unwrap_or_default();
    let board = Board::new(config_dir.as_deref().map(LightOrder::load).unwrap_or_default());
    let snapshot = Arc::new(Mutex::new(Snapshot {
        put_back_at_quit: false,
        keyboards: Vec::new(),
        unsupported: Vec::new(),
        calibration,
        clock,
        keymaps: keymaps.clone(),
        macros: macros.clone(),
        cut_saves: 0,
        keyboard_settings: keyboard_settings.clone(),
        clock_waits_for: None,
        quiet: Quiet::Off,
        on_keys: board.told().clone(),
        aa_diagnostics: Vec::new(),
        aa_usb: None,
        day_notes: DayNotes::default(),
    }));
    let (tx, rx) = mpsc::channel();
    let shared = snapshot.clone();
    let actor_flash = flash.clone();
    let uploads = Arc::new(UploadCancels::default());
    let (actor_uploads, actor_dir) = (uploads.clone(), config_dir.clone());
    let actor_tx = tx.clone();
    std::thread::Builder::new()
        .name("device-actor".into())
        .spawn(move || {
            if let Some(dir) = actor_dir.as_deref() {
                crate::aa::remove_beta1_live_note(dir);
            }
            let mut actor = Actor::new(Ui::app(app), shared, calibration, clock, keymaps, macros, actor_dir);
            actor.ports = ports();
            actor.keyboard_settings = keyboard_settings;
            actor.board = board;
            if actor.ports.simulated() {
                tracing::warn!("simulator mode: no HID device is listed or opened, no radio is scanned");
                actor.peers = actor.ports.sim_peers();
            } else {
                actor.ble_watch = watch_ble(actor_tx);
            }
            actor.flash = actor_flash;
            actor.screen_hook = screen_hook;
            actor.uploads = actor_uploads;
            actor.run(rx)
        })
        .expect("spawn device actor");
    DeviceHandle { snapshot, flash, lights: LightFirst::default(), tx, uploads, config_dir }
}

/// The open command channel of the keyboard on the cable.
struct Command {
    path: String,
    /// The keyboard it was opened as: its driver has that one's keys. A user
    /// who picks another one (choice.rs) keeps the path.
    record_id: String,
    driver: Driver,
    /// A live stream runs on this handle: `Driver::live_starting` went out
    /// and `Driver::live_stopped` has not yet.
    live: bool,
}

/// The keyboard on the cable that takes writes, as detected: its model, the
/// model file's mode it matched (which names its command family) and the
/// id its records are kept under.
#[derive(Debug, Clone)]
struct UsbKeyboard {
    model: &'static Model,
    mode: &'static ModeSpec,
    record_id: String,
}

impl UsbKeyboard {
    fn protocol(&self) -> Protocol {
        self.model.protocol_of(self.mode)
    }
}

/// The command channel of the keyboard on the cable failed, and nothing has
/// answered since.
#[derive(Debug, Clone)]
struct ChannelFailed {
    path: String,
    /// Background work opens it again only after this.
    until: Instant,
    /// How often in a row the keyboard took nothing
    /// (`kb_transport::TransportError::WriteStalled`), not counting the
    /// user's own tries in between: it is there and doesn't answer, and the
    /// pages say so. 0 when the channel failed in another way.
    stalls: usize,
}

/// The step the test guide shows, since it was opened.
struct GuideAt {
    key: String,
    step: UnlockStep,
    /// Something was written for it, or shown ([`Actor::step_done`],
    /// [`Actor::step_failed`]).
    saved: Option<Saved>,
    /// Live lights on the keys without a gap: since when, and the last frame
    /// ([`Actor::live_shown`]).
    live: Option<(Instant, Instant)>,
}

/// What came of the saves on the step the guide shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Saved {
    Well,
    /// Something went out, and every save ended in an error.
    WithError,
}

struct Actor {
    app: Ui,
    shared: Arc<Mutex<Snapshot>>,
    /// Where keyboards come from: the HID subsystem, or the simulator.
    ports: Ports,
    /// Cancels of screen uploads (DeviceHandle::cancel_upload).
    uploads: Arc<UploadCancels>,
    /// Set until the channel answers or the keyboard leaves the cable.
    channel_failed: Option<ChannelFailed>,
    /// The keyboard on this path has to be off the cable once before anything
    /// is put back on it again ([`Driver::gave_up`]).
    wants_replug: Option<String>,
    /// How often in a row something went out to be put back on this path and
    /// is still to be put back ([`Driver::gives_up_after`]).
    put_backs: Option<(String, u8)>,
    /// The driver's own work ([`Driver::next_due`]) is not looked at again
    /// before this (it had nothing it could do).
    driver_rest_until: Option<Instant>,
    /// Whether a live stream may start, and until when that holds
    /// ([`Actor::stream_may_start`]).
    stream_asked: Option<(Instant, bool)>,
    /// The lights that come by themselves, where they cost writes.
    alerts: AlertLights,
    /// The stream that is open there for other lights.
    stream_stays: Option<StreamStays>,
    /// What can't be put back yet ([`KeyboardInfo::put_back_waits`]).
    put_back_waits: Vec<UnlockStep>,
    /// When the keyboard is heard next ([`Actor::hear_due`]).
    next_hear: Instant,
    /// Looks for a program that talks to the keyboard ([`running_conflict`];
    /// the tests' own).
    programs: fn() -> Option<Conflict>,
    peers: Vec<BlePeer>,
    /// Windows' events about the paired Bluetooth devices ([`watch_ble`]):
    /// while it runs, `peers` comes from them and nothing is scanned.
    ble_watch: Option<BleWatch>,
    /// What the app last wrote to each keyboard's settings page.
    keyboard_settings: KeyboardSettingsRecord,
    /// Keyboards seen that no model matches, or whose vendor channels don't
    /// have the model's report layout (for support requests).
    unknown: Vec<kb_core::UnknownKeyboard>,
    /// Report descriptors by path and firmware version ([`read_layout`]): of
    /// the vendor channels on the cable (kb_core::classify checks their
    /// layout), and of the collections a keyboard's keys and media keys come
    /// from (kb_core `DetectedKeyboard::reach`).
    layouts: Layouts,
    last_ble_scan: Option<Instant>,
    batteries: HashMap<u64, (Battery, Instant)>,
    /// Last battery reading per model, kept on disk: shown over USB, where
    /// the keyboard cannot report it.
    last_battery: std::collections::BTreeMap<String, Battery>,
    /// Path of the wired command interface of the active keyboard, if any.
    command_path: Option<String>,
    /// Path of its display channel (screen pages), if any.
    display_path: Option<String>,
    /// The keyboard behind `command_path`.
    usb: Option<UsbKeyboard>,
    /// The keyboard behind the 2.4 GHz receiver, while the app asks it
    /// (receiver.rs): one receiver plugged in, its keyboard not on the
    /// cable.
    receiver: Option<crate::receiver::Link>,
    /// The model and receiver mode it was detected as.
    radio: Option<(&'static Model, &'static ModeSpec)>,
    /// Writes through the receiver today (receiver.rs `WRITES_PER_DAY`).
    receiver_budget: crate::receiver::WriteBudget,
    /// What it last reported about itself, and when (Unix ms; families that
    /// report themselves, `kb_devices::Facts`).
    device_report: Option<(DeviceReport, u64)>,
    /// How each keyboard said its screen takes pictures when it was last on
    /// the cable, by record id (settings.rs `load_screens`).
    screens: std::collections::BTreeMap<String, [u8; 2]>,
    /// When it was last asked.
    device_read: Option<Instant>,
    /// Its firmware version (USB `bcdDevice`).
    usb_firmware: Option<u16>,
    /// Keyboards on the cable, identical ones counted separately.
    wired: usize,
    /// Firmware version the user confirmed writes on in this session.
    firmware_confirmed: Option<(&'static str, u16)>,
    command: Option<Command>,
    live: Option<LiveFrame>,
    /// Background layers, shown while `live` is not set.
    layers: Layers,
    /// Their order, and what the UI hears about them.
    board: Board,
    /// Live frames that failed in a row.
    live_failures: u32,
    /// What failed on the command channel, for the log.
    failures: Repeats,
    /// When the last live frame went.
    last_live_frame: Option<Instant>,
    /// Until when the keyboard may still be in its live state if nothing more
    /// is sent (`kb_devices::Facts::rest_after_live`): keys, macros and its
    /// settings wait for that ([`Self::settle_live`]).
    live_state_until: Option<Instant>,
    /// Until when no live frame goes ([`STREAM_RESTS`]); the next one clears it.
    stream_rests_until: Option<Instant>,
    /// Keyboards that told where their keys are, by record id: their model
    /// with that drawing (`kb_devices::drawn`).
    drawings: HashMap<String, &'static Model>,
    /// The "AA" keyboard contents the records were last taken from (record
    /// id and [`crate::aa::AaContents::fingerprint`]).
    aa_synced: Option<(String, String)>,
    /// `Some` while the UI shows the mirror.
    mirror: Option<MirrorExpect>,
    /// Only the menu's small keyboard shows it.
    mirror_glance: bool,
    /// Firmware status lights of the USB keyboard: (LED, colour when lit).
    indicators: Vec<(u8, Rgb)>,
    /// UI colours are monitor sRGB; LEDs are linear. Applied to every
    /// host-provided colour (live frames, per-key tables, effect colours)
    /// and inverted for the mirror. The firmware drives all three linearly:
    /// a Static effect in #8B5CF6 reads back 137/91/244 at level 5, the
    /// value-for-value scale a per-key table gets (measured 2026-11-10).
    calibration: LedCalibration,
    clock: ClockSettings,
    keymaps: Keymaps,
    macros: MacroRecord,
    config_dir: Option<PathBuf>,
    /// When the next automatic clock sync is due, and attempts left.
    clock_due: Option<(Instant, u8)>,
    /// The settings the guide put aside are on their way back.
    settings_back: Option<SettingsBack>,
    /// The keyboard the guide's settings went to, while it stays on the
    /// cable: later, another one of its model may be in its place.
    settings_on: Option<String>,
    /// The keyboard whose settings the guide put back in this session, and
    /// how: for the guide to say so.
    settings_tried: Option<(String, crate::dto::SettingsTry)>,
    /// The automatic clock sync found an untested firmware and waits for
    /// the user's go-ahead (`ConfirmFirmware`) while this keyboard stays.
    clock_waits: bool,
    /// A game wants the keyboard left alone: no light layer (or only the
    /// meetings' and reminders'), no automatic clock sync (a preview the
    /// user runs still shows).
    quiet: Quiet,
    /// The game layer is the user's own try: it shows even while quiet.
    game_tried: bool,
    /// The agents' layer shows even while quiet ("hide while playing" off).
    agent_in_quiet: bool,
    next_enumerate: Instant,
    /// When that was last done, by the clock on the wall ([`SLEPT_MS`]).
    enumerated_ms: u64,
    next_live: Instant,
    /// When the last live frame's turn is up ([`live_turn`]).
    last_turn: Option<Instant>,
    next_mirror: Instant,
    /// No colour read before this: a live stream just ended and the
    /// keyboard needs quiet to show its own effect again
    /// (`kb_devices::Facts::rest_after_live`).
    mirror_rest_until: Option<Instant>,
    /// The flash write in progress (shared with [`DeviceHandle`]).
    flash: FlashState,
    screen_hook: ScreenWriteHook,
    /// The feature whose request is being handled (refusals name it).
    write_by: Option<FeatureId>,
    /// The way of writing that request uses (an untested model's lock).
    write_step: Option<UnlockStep>,
    /// As what the light was saved that waits for its owner's word
    /// ([`ERR_ODD_LIGHT`]).
    asked_light: Option<UnlockStep>,
    /// Every keyboard's guided test answers and unlocks (trial.rs).
    trials: crate::trial::Trials,
    /// The unsupported keyboards of the last look: id and fingerprint.
    last_look: Vec<(String, String)>,
    /// What usage data counts about the keyboards waits for a look that
    /// agrees with the last one.
    notes_due: bool,
    /// The models the user picked for keyboards whose name does not say
    /// which they are.
    choices: crate::choice::Choices,
    /// The step the guide shows now, on the keyboard with this key: open
    /// for the session.
    trying: Option<(String, UnlockStep)>,
    /// What the guide itself has a keyboard do, and why it stopped
    /// (guide.rs).
    guide: crate::guide::Session,
    /// The step the guide shows and what was done on it: for "Worked"
    /// ([`Self::trial_answer`]). Kept while the cable is out.
    guide_at: Option<GuideAt>,
    /// Steps something was written for in this session, by trial key: the
    /// question after a save on a page is about one of these.
    written_steps: BTreeSet<(String, UnlockStep)>,
    /// The request's write ended in an error after a page of it had gone to
    /// the keyboard ([`Driver::pages_sent`]).
    went_out: bool,
    /// A live stream was held back on an untested model (logged once).
    live_locked: bool,
    /// A live stream was held back by the write gate, a pause in Keymotion's
    /// signed document (logged and counted once, not per frame).
    live_held: bool,
    /// Identities read on the user's request, by unsupported keyboard id
    /// (`None`: it didn't answer).
    identities: HashMap<String, Option<IdentityInfo>>,
    /// What unsupported keyboards of a known family said about themselves,
    /// or why they said nothing, by id (kinds.rs).
    told: HashMap<String, String>,
    /// The feature that owns the live preview (`SetLive`).
    live_by: FeatureId,
    /// How long live layers and previews run (usage data).
    running: crate::usage::Stopwatch,
}

impl Actor {
    fn new(
        app: Ui,
        shared: Arc<Mutex<Snapshot>>,
        calibration: LedCalibration,
        clock: ClockSettings,
        keymaps: Keymaps,
        macros: MacroRecord,
        config_dir: Option<PathBuf>,
    ) -> Self {
        let now = Instant::now();
        Self {
            flash: FlashState::new(app.clone()),
            screen_hook: Box::new(|_: ScreenWriteStep<'_>| Ok(())),
            write_by: None,
            write_step: None,
            asked_light: None,
            trials: config_dir.as_deref().map(crate::trial::Trials::load).unwrap_or_default(),
            last_look: Vec::new(),
            notes_due: false,
            choices: config_dir.as_deref().map(crate::choice::Choices::load).unwrap_or_default(),
            trying: None,
            guide: crate::guide::Session::default(),
            guide_at: None,
            written_steps: BTreeSet::new(),
            went_out: false,
            live_locked: false,
            live_held: false,
            identities: HashMap::new(),
            told: HashMap::new(),
            live_by: FeatureId::LightingPreview,
            running: crate::usage::Stopwatch::default(),
            app,
            shared,
            // Set by `spawn`.
            ports: Ports::Hid(None),
            uploads: Arc::new(UploadCancels::default()),
            channel_failed: None,
            wants_replug: None,
            put_backs: None,
            driver_rest_until: None,
            stream_asked: None,
            alerts: AlertLights::open(config_dir.clone()),
            stream_stays: None,
            put_back_waits: Vec::new(),
            next_hear: Instant::now(),
            programs: running_conflict,
            peers: Vec::new(),
            ble_watch: None,
            keyboard_settings: KeyboardSettingsRecord::default(),
            unknown: Vec::new(),
            layouts: HashMap::new(),
            last_ble_scan: None,
            batteries: HashMap::new(),
            last_battery: config_dir.as_deref().map(settings::load_batteries).unwrap_or_default(),
            command_path: None,
            display_path: None,
            usb: None,
            receiver: None,
            radio: None,
            receiver_budget: crate::receiver::WriteBudget::default(),
            device_report: None,
            screens: config_dir.as_deref().map(settings::load_screens).unwrap_or_default(),
            device_read: None,
            usb_firmware: None,
            wired: 0,
            firmware_confirmed: None,
            command: None,
            live: None,
            layers: Layers::default(),
            board: Board::new(LightOrder::default()),
            live_failures: 0,
            failures: Repeats::default(),
            last_live_frame: None,
            live_state_until: None,
            stream_rests_until: None,
            drawings: HashMap::new(),
            aa_synced: None,
            mirror: None,
            mirror_glance: false,
            indicators: Vec::new(),
            calibration,
            clock,
            keymaps,
            macros,
            config_dir,
            clock_due: None,
            settings_back: None,
            settings_on: None,
            settings_tried: None,
            clock_waits: false,
            quiet: Quiet::Off,
            game_tried: false,
            agent_in_quiet: false,
            next_enumerate: now,
            enumerated_ms: 0,
            next_live: now,
            last_turn: None,
            next_mirror: now,
            mirror_rest_until: None,
        }
    }

    fn run(mut self, rx: mpsc::Receiver<Request>) {
        // Taken from the channel, not handled yet.
        let mut waiting = VecDeque::new();
        loop {
            self.pass();
            if waiting.is_empty() {
                let timeout = self.wake().saturating_duration_since(Instant::now());
                match rx.recv_timeout(timeout) {
                    Ok(req) => waiting.push_back(req),
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
            self.handle_waiting(&rx, &mut waiting);
        }
    }

    /// What is due by now, each once.
    fn pass(&mut self) {
        let now = Instant::now();
        if now >= self.next_enumerate {
            self.enumerate();
            // What is said of an agent's light changes with time too.
            self.tell_on_keys();
            self.next_enumerate = Instant::now() + ENUMERATE_EVERY;
        }
        self.run_receiver_due(Instant::now());
        self.follow_alerts(Instant::now());
        self.follow_lights(Instant::now());
        if self.streaming() && now >= self.next_live {
            self.live_pass();
        } else if !self.streaming() {
            self.end_live();
        }
        if self.guide.next_due().is_some_and(|due| now >= due) {
            self.run_guide();
        }
        if self.mirror.is_some() && !self.streaming() && now >= self.next_mirror {
            self.send_mirror();
            self.next_mirror = Instant::now() + MIRROR_EVERY;
        }
        // Not by `now`: a driver that means "at once" answers with the moment
        // it is asked, which is always a little later.
        if self.driver_due().is_some_and(|due| due <= Instant::now()) {
            self.run_driver_due();
        }
        if self.hear_due().is_some_and(|due| now >= due) {
            self.hear();
        }
        self.run_clock_due(now);
        self.run_settings_back(now);
        self.run_unanswered_light();
    }

    /// When the next of it is due.
    fn wake(&self) -> Instant {
        let frames =
            if self.streaming() { Some(self.next_live) } else { self.mirror.as_ref().map(|_| self.next_mirror) };
        let wake = wake_at(self.next_enumerate, frames, self.clock_due.map(|(due, _)| due), self.quiet);
        let wake = self.driver_due().map_or(wake, |due| wake.min(due));
        let wake = self.hear_due().map_or(wake, |due| wake.min(due));
        let wake = self.guide.next_due().map_or(wake, |due| wake.min(due));
        self.receiver.as_ref().map_or(wake, |l| wake.min(l.next_due()))
    }

    /// Handle one turn's requests ([`next_batch`]) out of those waiting
    /// now. After one that used the keyboard (a screen upload can take
    /// seconds), what came in meanwhile is taken too, so the next frame
    /// sent is the newest and not one from before the upload.
    fn handle_waiting(&mut self, rx: &mpsc::Receiver<Request>, waiting: &mut VecDeque<Request>) {
        waiting.extend(rx.try_iter());
        let used_keyboard = waiting.front().is_some_and(Request::uses_keyboard);
        self.handle_batch(waiting);
        if used_keyboard {
            waiting.extend(rx.try_iter());
            if waiting.front().is_some_and(|r| !r.uses_keyboard()) {
                self.handle_batch(waiting);
            }
        }
    }

    fn handle_batch(&mut self, waiting: &mut VecDeque<Request>) {
        let before = waiting.len();
        let batch = next_batch(waiting);
        let skipped = before - waiting.len() - batch.len();
        if skipped > 0 {
            tracing::debug!(skipped, "older light frames skipped");
        }
        for req in batch {
            self.handle(req);
        }
        self.tell_on_keys();
    }

    /// Tell the UI who is on the keys, when that changed.
    fn tell_on_keys(&mut self) {
        let stream = self.keeps_a_stream() || self.opens_a_stream();
        let now = on_keys::Now {
            layers: &self.layers,
            preview: self.live.as_ref().map(|_| self.live_by),
            quiet: self.quiet,
            game_tried: self.game_tried,
            agent_in_quiet: self.agent_in_quiet,
            stream,
            ms: crate::live::now_ms(),
        };
        let Some(state) = self.board.update(now) else { return };
        if let Ok(mut s) = self.shared.lock() {
            s.on_keys = state.clone();
        }
        let _ = self.app.emit(EVENT_ON_KEYS, state);
    }

    fn handle(&mut self, req: Request) {
        match req {
            Request::Refresh => {
                self.last_ble_scan = None;
                self.batteries.clear();
                self.next_enumerate = Instant::now();
            }
            Request::ApplyEffect(mut settings, swatch, by, reply) => {
                self.write_by = Some(by);
                self.write_step = Some(self.effect_step(settings.mode));
                let _write = self.flash.begin(FlashWrite::Settings);
                settings.color = self.calibration_here().apply(settings.color);
                let r = if self.over_receiver() {
                    self.receiver_write(by, WriteKind::Memory, RxRequest::Effect(settings))
                } else {
                    self.may_write().and_then(|()| self.with_save(false, |d| d.apply_effect(&settings, swatch)))
                };
                if r.is_ok() {
                    tracing::info!(effect = settings.mode, by = by.as_str(), "lighting effect written");
                    if self.facts().is_some_and(|f| f.own_effects) {
                        // `KeyboardInfo.effectNow`
                        self.next_enumerate = Instant::now();
                    }
                }
                let r = self.or_ask(by, r);
                self.reply_write(reply, r);
            }
            Request::ApplyPerKey { colors, brightness, by, reply } => {
                self.write_by = Some(by);
                self.write_step = Some(UnlockStep::PerKey);
                let _write = self.flash.begin(FlashWrite::Settings);
                let corrects = self.facts().is_some_and(|f| f.corrects_colors);
                let cal = if corrects { LedCalibration::RAW } else { self.calibration };
                let colors: Vec<(u8, Rgb)> = colors.into_iter().map(|(l, c)| (l, cal.apply(c))).collect();
                let keys = colors.len();
                let r = self
                    .may_write()
                    .and_then(|()| self.with_save(false, |d| d.apply_per_key(colors.clone(), brightness)));
                if r.is_ok() {
                    tracing::info!(keys, by = by.as_str(), "key colors written");
                }
                let r = self.or_ask(by, r);
                self.reply_write(reply, r);
            }
            Request::LightAnswer { right, reply } => {
                let asked = self.asked_light.take();
                let per_key = asked == Some(UnlockStep::PerKey);
                // Nothing is opened or sent for it: an answer about a light
                // from before the keyboard was connected again is none.
                let fits = self.open_driver().is_some_and(Driver::odd_light);
                let driver = self.command.as_mut().filter(|_| fits && asked.is_some());
                let r = match driver {
                    Some(c) => c.driver.light_answer(right, per_key).map_err(|e| e.to_string()),
                    None => Err(crate::driver::NO_LIGHT_TO_ANSWER.into()),
                };
                // As wanted: that way of saving stays open here. For the guide
                // it ended in an error all the same, which its owner judges.
                if let Some(step) = asked.filter(|_| right && r.is_ok()) {
                    self.keep_used(step);
                }
                let _ = reply.send(r);
            }
            Request::RemoveKeyColors(reply) => {
                self.write_by = Some(FeatureId::LightingPerKey);
                self.write_step = Some(UnlockStep::PerKey);
                let _write = self.flash.begin(FlashWrite::Settings);
                let r = self.may_write().and_then(|()| self.with_command(Driver::remove_key_colors));
                if r.is_ok() {
                    tracing::info!("the keys' own colors taken off");
                    self.next_enumerate = Instant::now();
                }
                self.reply_write(reply, r);
            }
            Request::SetLive(frame, by) => {
                self.live_by = by;
                if let Some(f) = &frame {
                    let lit: Vec<String> = f
                        .colors
                        .iter()
                        .filter(|(_, c)| *c != [0, 0, 0])
                        .map(|(l, [r, g, b])| format!("{l}=#{r:02X}{g:02X}{b:02X}"))
                        .collect();
                    tracing::trace!(lit = lit.len(), sample = ?&lit[..lit.len().min(6)], level = f.level, "live frame");
                }
                match (&frame, &self.live) {
                    (None, Some(_)) if self.has_layer() => {
                        tracing::debug!("live preview stopped; the background layer shows again")
                    }
                    (None, Some(_)) => {
                        self.running.stop(by);
                        tracing::debug!("live stream stopped; keyboard reverts to its saved effect")
                    }
                    (Some(f), None) => {
                        self.running.start(by);
                        tracing::debug!(
                            leds = f.colors.len(),
                            level = f.level,
                            feature = self.live_by.as_str(),
                            "live stream started"
                        )
                    }
                    _ => {}
                }
                self.live = frame;
                self.live_soon();
            }
            Request::SetLayer(layer, frame) => {
                let was_streaming = self.streaming();
                let slot = self.layers.slot(layer);
                let frame_came = frame.is_some() && slot.is_none();
                match (&frame, &slot) {
                    (None, Some(_)) => {
                        self.running.stop(layer.feature());
                        tracing::debug!(?layer, feature = layer.feature().as_str(), "light layer stopped")
                    }
                    (Some(f), None) => {
                        self.running.start(layer.feature());
                        tracing::debug!(
                            ?layer,
                            feature = layer.feature().as_str(),
                            leds = f.colors.len(),
                            "light layer started"
                        )
                    }
                    _ => {}
                }
                *slot = frame;
                // Once, when the last one goes: a layer a game hides may still
                // get frames 20 times a second.
                if frame_came {
                    self.alert_came(layer);
                }
                if was_streaming && !self.streaming() {
                    tracing::debug!("no light layer left; keyboard reverts to its saved effect");
                }
                if self.live.is_none() {
                    self.live_soon();
                }
            }
            Request::TurnedOff(feature) => {
                if let Some(stays) = &mut self.stream_stays {
                    stays.of.retain(|of| *of != feature);
                }
                self.stream_stays = self.stream_stays.take().filter(|stays| !stays.of.is_empty());
            }
            Request::SetQuiet(quiet) => {
                if self.quiet != quiet {
                    tracing::info!(?quiet, "keyboard left alone for a game");
                    self.quiet = quiet;
                    if let Ok(mut s) = self.shared.lock() {
                        s.quiet = quiet;
                    }
                    self.live_soon();
                }
            }
            Request::SetGameTried(on) => {
                self.game_tried = on;
                self.live_soon();
            }
            Request::SetAgentInQuiet(on) => {
                if self.agent_in_quiet != on {
                    tracing::debug!(on, "agent lights while a game wants quiet");
                    self.agent_in_quiet = on;
                    self.live_soon();
                }
            }
            Request::LightAbout(layer, about) => self.board.set_about(layer, about),
            Request::SetLightOrder(order, reply) => {
                let order = order.map_or_else(LightOrder::default, |o| LightOrder::of(&o));
                let saved = match &self.config_dir {
                    Some(dir) => order.save(dir).map_err(|e| format!("light order not saved: {e}")),
                    None => Ok(()),
                };
                if saved.is_ok() {
                    tracing::info!(order = ?order.top_down(), "light order changed");
                    self.board.set_order(order);
                    self.live_soon();
                    self.tell_on_keys();
                }
                let _ = reply.send(saved.map(|()| self.board.told().clone()));
            }
            Request::MirrorGlance(glance) => self.mirror_glance = glance,
            Request::SetMirror(expect) => {
                self.mirror = expect;
                let now = Instant::now();
                self.next_mirror = self.mirror_rest_until.map_or(now, |until| until.max(now));
            }
            Request::SetCalibration(cal) => {
                tracing::debug!(?cal, "calibration changed");
                self.calibration = cal.sanitized();
                self.live_soon();
            }
            Request::SyncClock(reply) => {
                self.write_by = Some(FeatureId::Clock);
                self.write_step = Some(UnlockStep::Clock);
                let r = self.sync_clock().map(|_| self.clock);
                self.reply_write(reply, r);
            }
            Request::ConfirmFirmware(version) => {
                let shown = self.confirmable();
                match shown.filter(|&(_, r)| kb_devices::firmware_text(r) == version) {
                    Some(keyboard) => {
                        tracing::info!(firmware = %version, "writes on untested firmware confirmed for this session");
                        self.firmware_confirmed = Some(keyboard);
                        self.driver_rest_until = None;
                        if self.clock_waits {
                            tracing::debug!("automatic clock sync goes ahead");
                            self.wait_clock(false);
                            self.clock_due = Some((Instant::now(), CLOCK_ATTEMPTS));
                        }
                    }
                    // The keyboard changed while the user was asked.
                    None => tracing::warn!(firmware = %version, "confirmed firmware is not the connected one"),
                }
            }
            Request::SetClockAuto(on, reply) => {
                self.clock.auto_sync = on;
                if !on {
                    self.clock_due = None;
                    self.wait_clock(false);
                }
                let _ = reply.send(self.store_clock().map(|_| self.clock));
            }
            Request::ApplyKeymap { layer, entries, base, check_keys, by, reply } => {
                self.write_by = Some(by);
                self.write_step = Some(UnlockStep::Keymap);
                let _write = self.flash.begin(FlashWrite::Settings);
                let r = self.apply_keymap(layer, entries, base, check_keys);
                self.reply_write(reply, r);
            }
            Request::ApplyMacros { slots, base, check_keys, by, reply } => {
                self.write_by = Some(by);
                self.write_step = Some(UnlockStep::Macros);
                let _write = self.flash.begin(FlashWrite::Settings);
                let r = self.apply_macros(slots, base, check_keys);
                self.reply_write(reply, r);
            }
            Request::RereadKeyboard(reply) => {
                let _ = reply.send(self.reread_aa_contents());
            }
            Request::LookedAt => self.ask_soon(),
            Request::AskAgain(reply) => {
                let asked = self.ask_again();
                // What the answer was goes on the pages with it.
                self.enumerate();
                let _ = reply.send(asked);
            }
            Request::DescribeUnsupported { id, reply } => {
                let _ = reply.send(self.describe_unsupported(&id));
            }
            Request::WriteBlocked(effect, reply) => {
                self.write_step = Some(effect.map_or(UnlockStep::PerKey, |mode| self.effect_step(mode)));
                let _ = reply.send(Ok(self.gate_block(WriteKind::Memory)));
            }
            Request::UploadScreen { id, anim, by, reply } => {
                self.write_by = Some(by);
                self.write_step = Some(UnlockStep::Screen);
                let _write = self.flash.begin(FlashWrite::Screen);
                let r = self.upload_screen(&id, &anim);
                self.went_out |= r.flash_written;
                self.count_write(r.error.is_none());
                let _ = reply.send(r);
            }
            Request::RestoreKeyboard { file, color, reply } => {
                self.write_by = Some(FeatureId::BackupRestore);
                self.write_step = Some(UnlockStep::Restore);
                let _write = self.flash.begin(FlashWrite::Settings);
                let r = self.restore_keyboard(&file, color);
                self.reply_write(reply, r);
            }
            Request::WriteKeyboardSettings { settings, by, reply } => {
                self.write_by = Some(by);
                self.write_step = Some(UnlockStep::Settings);
                let _write = self.flash.begin(FlashWrite::Settings);
                let r = self.write_keyboard_settings(settings);
                self.reply_write(reply, r);
            }
            Request::WriteHeldSettings { choice, reply } => {
                self.write_by = Some(FeatureId::KeyboardSettings);
                self.write_step = Some(UnlockStep::Settings);
                let _write = self.flash.begin(FlashWrite::Settings);
                let r = self.write_held_settings(choice);
                self.reply_write(reply, r);
            }
            Request::TrySettings { reply } => {
                self.write_by = Some(FeatureId::KeyboardSettings);
                self.write_step = Some(UnlockStep::Settings);
                let _write = self.flash.begin(FlashWrite::Settings);
                let r = self.try_settings();
                self.reply_write(reply, r);
            }
            Request::PutSettingsBack { at_ms, reply } => {
                self.write_by = Some(FeatureId::KeyboardSettings);
                self.write_step = Some(UnlockStep::Settings);
                let _write = self.flash.begin(FlashWrite::Settings);
                let _ = reply.send(self.put_settings_back(at_ms));
            }
            Request::ImportKeyboardSettings(record, reply) => {
                let _ = reply.send(self.import_keyboard_settings(record));
            }
            Request::BlePeers(peers) => self.set_peers(peers),
            #[cfg(any(test, feature = "sim"))]
            Request::SimRadio(radio, reply) => {
                let r = match &mut self.ports {
                    Ports::Sim(board) => {
                        board.set_radio(radio);
                        let peers = board.peers();
                        self.set_peers(peers);
                        Ok(())
                    }
                    Ports::Hid(_) => Err("only in the keyboard simulator".to_string()),
                };
                let _ = reply.send(r);
            }
            Request::TrialTry { key, step, reply } => {
                let _ = reply.send(self.trial_try(key, step));
            }
            Request::TrialAnswer { key, step, answer, reply } => {
                let _ = reply.send(self.trial_answer(&key, step, answer));
            }
            Request::GuideStep { key, action, reply } => {
                let _write = action.step().map(|_| self.flash.begin(FlashWrite::Settings));
                self.guide_step(&key, &action, reply);
            }
            Request::GuideStop { key, reply } => {
                let _ = reply.send(self.guide_stop(&key));
            }
            Request::GuideLightAnswer { key, trial, answer, reply } => {
                let _ = reply.send(self.guide_light_answer(&key, trial, answer));
            }
            Request::SetAlertLights { on, reply } => {
                let _ = reply.send(self.set_alert_lights(on));
            }
            Request::AlertsFull(reply) => {
                let first = self.alert_state() == Some(AlertLightsState::Full) && self.tell_alerts_full(false);
                let _ = reply.send(Ok(first));
            }
            Request::GuideLights { key, reply } => {
                let _ = reply.send(self.guide_lights(&key));
            }
            Request::PutBack(reply) => {
                let _ = reply.send(self.put_back_now());
            }
            Request::TrialBringIn { key, steps, reply } => {
                let changed = self.trials.bring_in(&key, &steps, now_ms());
                let _ = reply.send(if changed { self.store_trials().map(|()| true) } else { Ok(false) });
                self.next_enumerate = Instant::now();
            }
            Request::ReadIdentity { id, reply } => {
                let _ = reply.send(self.read_identity(&id));
            }
            Request::AskUnsupported { id, reply } => {
                let _ = reply.send(self.ask_unsupported(&id));
            }
            Request::Choose { id, model, reply } => {
                let _ = reply.send(self.choose(&id, &model));
            }
            Request::Unchoose { model, reply } => {
                let _ = reply.send(self.unchoose(&model));
            }
        }
        self.write_step = None;
        self.went_out = false;
        // Writes the actor starts on its own (the clock sync on connect, live
        // frames) are no one's request.
        if let Some(by) = self.write_by.take() {
            crate::usage::record(|t| t.note_feature(by, 0));
        }
    }

    /// The automatic clock sync, when it is due: not during a game that
    /// wants the keyboard left alone, and not while an "AA" keyboard just
    /// opened or reset takes no write yet (it is put off until then, rather
    /// than the actor sleeping through the wait).
    fn run_clock_due(&mut self, now: Instant) {
        let Some((due, attempts)) = self.clock_due else { return };
        if now < due || self.quiet != Quiet::Off {
            return;
        }
        if let Some(left) = self.aa_driver().and_then(crate::aa::AaDriver::settling) {
            self.clock_due = Some((Instant::now() + left, attempts));
            return;
        }
        if let Some(until) = self.stalled_until() {
            self.clock_due = Some((until, attempts));
            return;
        }
        self.clock_due = None;
        let block = match self.radio.filter(|_| self.over_receiver()) {
            // Behind the receiver the cable's checks see no keyboard.
            Some((model, mode)) => {
                // Another keyboard behind it: nobody is asked about a write
                // that can't go. One that hasn't said which it is yet gets
                // the retries below.
                let ids = cable_ids(model, mode);
                if self.receiver.as_ref().is_some_and(|l| l.identity.is_some() && !l.identity_is(ids)) {
                    return;
                }
                let block = self.receiver_block(WriteKind::Clock, FeatureId::Clock, model, mode);
                if let Some(b) = &block {
                    note_block(&self.app, WriteKind::Clock, Some(FeatureId::Clock), b, 1);
                }
                block
            }
            None => self.gate_block(WriteKind::Clock),
        };
        // In its live state the keyboard may echo what it doesn't take, and
        // the echo is all a sync has to go by. Nobody waits for this one: it
        // goes once the state is over, and the live stream rests until then.
        let live = self.live_state_until.filter(|t| block.is_none() && !self.over_receiver() && Instant::now() < *t);
        if let Some(until) = live {
            self.end_live();
            self.stream_rests_until = Some(until + STREAM_RESTS);
            self.clock_due = Some((until, attempts));
            return;
        }
        let result = match block {
            // The user is asked; a yes starts it (ConfirmFirmware).
            Some(WriteBlock::UnverifiedFirmware(_)) => return self.wait_clock(true),
            // Not tried on this keyboard yet, or paused by the notice list:
            // no automatic sync, and no question about a write that can't go.
            Some(WriteBlock::Untested(_) | WriteBlock::Paused(_)) => return,
            Some(block) => Err(block.to_string()),
            None => self.sync_clock(),
        };
        match result {
            Ok(()) => {}
            Err(e) => {
                if self.is_stalled() {
                    // Put off for as long as it takes nothing: no attempt.
                    let due = self.stalled_until().unwrap_or_else(|| Instant::now() + CLOCK_RETRY);
                    self.clock_due = Some((due, attempts));
                    return;
                }
                tracing::warn!(attempts_left = attempts - 1, "automatic clock sync failed: {e}");
                if attempts > 1 && (self.command_path.is_some() || self.receiver_clock()) {
                    self.clock_due = Some((Instant::now() + CLOCK_RETRY, attempts - 1));
                }
            }
        }
    }

    /// The "AA" driver of the keyboard on the cable, when its channel is
    /// open: a handle left from another keyboard (another path, another
    /// family) is not this keyboard's, and its state says nothing about it.
    fn aa_driver(&self) -> Option<&crate::aa::AaDriver> {
        self.open_driver().and_then(Driver::aa)
    }

    /// The driver of the keyboard on the cable while its channel is open
    /// (not one left from another keyboard).
    fn open_driver(&self) -> Option<&Driver> {
        let c = self.command.as_ref()?;
        let current = Some(&c.path) == self.command_path.as_ref()
            && self.usb.as_ref().is_some_and(|u| u.protocol() == c.driver.protocol() && u.record_id == c.record_id);
        current.then_some(&c.driver)
    }

    /// The calibration for an effect of the keyboard on the cable: none where a
    /// screen's colour goes out as it is (`kb_devices::Facts::colors_by_number`).
    fn calibration_here(&self) -> LedCalibration {
        if self.facts().is_some_and(|f| f.colors_by_number) {
            LedCalibration::RAW
        } else {
            self.calibration
        }
    }

    /// What is known about the family of the keyboard on the cable.
    fn facts(&self) -> Option<&'static kb_devices::Facts> {
        self.usb.as_ref().map(|u| u.protocol().facts())
    }

    /// A program that may talk to the keyboard on the cable.
    fn program_at_usb(&self) -> Option<Conflict> {
        in_the_way(self.programs, self.usb.as_ref().map(UsbKeyboard::protocol))
    }

    /// Why the keyboard on the cable is read-only, as its open driver says.
    fn read_only(&self) -> Option<ReadOnly> {
        self.open_driver().and_then(Driver::read_only)
    }

    /// The effect the app last stored (the Lighting page's record),
    /// calibrated, in an "AA" keyboard's values: where the colour (and the
    /// mode behind a read-back of 0) of the keyboard's effect comes from
    /// when the keyboard does not report it.
    fn app_effect(&self) -> Option<AaEffect> {
        app_effect_in(self.config_dir.as_deref()?, self.calibration)
    }

    /// [`Self::app_effect`] as a closure that borrows nothing of the actor,
    /// for the "AA" arm to read only when it needs it (a read again takes a
    /// backup).
    fn app_effect_source(&self) -> impl Fn() -> Option<AaEffect> + 'static {
        let (dir, calibration) = (self.config_dir.clone(), self.calibration);
        move || app_effect_in(dir.as_deref()?, calibration)
    }

    /// When the open driver has work of its own ("AA": a read again;
    /// Shinetek's: something to put back, but not while the guide is at it).
    fn driver_due(&self) -> Option<Instant> {
        if self.guide_holds() {
            return None;
        }
        let due = self.command.as_ref()?.driver.next_due()?;
        Some(self.driver_rest_until.map_or(due, |rest| due.max(rest)))
    }

    /// When a keyboard that tells its light is to be heard again. Only on a
    /// channel that is open, and not into what the guide runs or after it
    /// stopped.
    fn hear_due(&self) -> Option<Instant> {
        let open = self.command.as_ref().filter(|c| self.command_path.as_ref() == Some(&c.path))?;
        let free = self.guide.next_due().is_none() && !self.guide_stopped();
        (open.driver.speaks() && free).then_some(self.next_hear)
    }

    /// Nothing is sent.
    fn hear(&mut self) {
        self.next_hear = Instant::now() + HEAR_EVERY;
        let before = self.open_driver().and_then(Driver::own_effect_now);
        if let Err(e) = self.with_command_background(Driver::hear) {
            tracing::debug!("not heard: {e}");
        }
        if self.open_driver().and_then(Driver::own_effect_now) != before {
            // The Lighting page shows which one is on.
            self.next_enumerate = Instant::now();
        }
    }

    fn run_driver_due(&mut self) {
        // Where what is due is a write, it waits for what every write waits
        // for.
        if self.something_left() {
            if let Err(e) = self.may_put_back() {
                tracing::debug!("not put back yet: {e}");
                self.driver_rest_until = Some(Instant::now() + PUT_BACK_RETRY);
                // It can take days: a light chosen on the keyboard until then
                // is the one that stays, where the keyboard tells.
                self.hear();
                self.say_what_waits(true);
                return;
            }
        }
        let app_effect = self.app_effect_source();
        let before = self.open_driver().and_then(Driver::status);
        // Something was sent: whether it is still to be put back, and how
        // often that may be.
        let mut sent = None;
        // Closing waits for it, and Windows too; not while it isn't its turn
        // here, which can be for days.
        let goes = self.something_left() && self.waits_elsewhere().is_none();
        let write = goes.then(|| self.flash.begin(FlashWrite::Settings));
        let done = self.with_open_background(|c| {
            let pages = c.driver.pages_sent();
            let done = c.driver.run_due(&app_effect);
            if c.driver.pages_sent() != pages {
                sent = Some(c.driver.gives_up_after().filter(|_| !c.driver.left().is_empty()));
            }
            done
        });
        drop(write);
        if let Err(e) = done {
            tracing::debug!("driver work not done: {e}");
        }
        match sent {
            Some(Some(most)) => self.count_put_back(most),
            Some(None) => self.put_backs = None,
            None => {}
        }
        // Nothing it could do now: look again in a second at the soonest.
        let still = self.command.as_ref().and_then(|c| c.driver.next_due()).is_some_and(|d| d <= Instant::now());
        self.driver_rest_until = still.then(|| Instant::now() + Duration::from_secs(1));
        // Nothing else stands in its way, and it isn't its turn here.
        self.say_what_waits(self.waits_elsewhere().is_some());
        if self.open_driver().and_then(Driver::status) != before {
            self.next_enumerate = Instant::now();
        }
    }

    /// What was sent to be put back isn't back: after `most` such tries in a
    /// row nothing more goes before the cable was out. Counted here, as a
    /// channel that breaks takes its driver along.
    fn count_put_back(&mut self, most: u8) {
        let Some(path) = self.command_path.clone() else { return };
        let tries = self.put_backs.take().filter(|(p, _)| *p == path).map_or(0, |(_, n)| n) + 1;
        self.put_backs = Some((path.clone(), tries));
        if tries < most {
            return;
        }
        tracing::warn!(tries, "what is to be put back doesn't read back; nothing more before the cable was out");
        self.wants_replug = Some(path);
        if let Some(c) = &mut self.command {
            c.driver.give_up();
        }
        self.next_enumerate = Instant::now();
    }

    /// Tell the UI what has to go back on the keyboard and can't yet.
    fn say_what_waits(&mut self, waits: bool) {
        let left = if waits { self.changed() } else { Vec::new() };
        if left != self.put_back_waits {
            self.put_back_waits = left;
            self.next_enumerate = Instant::now();
        }
    }

    /// The "AA" keyboard backups in the data folder, the ones of the
    /// keyboard on the cable marked.
    /// What [`DeviceHandle::keyboard_backups`] lists: from the snapshot,
    /// not the actor.
    #[cfg(test)]
    fn keyboard_backups(&self) -> Vec<KeyboardBackupInfo> {
        let Some(dir) = self.config_dir.as_deref().map(backups::dir) else { return Vec::new() };
        list_keyboard_backups(&dir, self.shared.lock().unwrap().aa_usb)
    }

    /// The USB ids of the keyboard on the cable, when its family keeps
    /// backups: the open driver's, or the detected mode's and firmware.
    fn aa_usb(&self) -> Option<kb_core::aa::UsbIdentity> {
        self.open_driver().and_then(Driver::usb).or_else(|| {
            let k = self.usb.as_ref().filter(|k| k.protocol().facts().backups)?;
            Some(kb_core::aa::UsbIdentity { vid: k.mode.vid, pid: k.mode.pid, release: self.usb_firmware? })
        })
    }

    /// On an "AA" keyboard the keyboard, not the app, holds the truth about
    /// keys and macros: the records follow its last read (writes update
    /// it), macro names kept where the steps are the same, so the Key
    /// mapping and Macros pages and the profiles compare against what the
    /// keyboard has. The UI hears when they changed. Nothing happens while
    /// the read is the one the records came from, or before a read passed
    /// the sanity check. `wrote`: Keymotion just wrote to the keyboard (a
    /// save, a restore), so the records go to disk even when only their
    /// names or write times changed.
    fn sync_aa_records(&mut self, wrote: bool) {
        let Some((record, contents)) = self.open_driver().and_then(Driver::contents) else { return };
        let key = (record.clone(), contents.fingerprint.clone());
        if self.aa_synced.as_ref() == Some(&key) {
            return;
        }
        self.aa_synced = Some(key);
        let now = now_ms();
        let old_keymap = self.keymaps.models.get(&record).cloned().unwrap_or_default();
        let layer = |c: &crate::aa::LayerContents, old: &StoredLayer| {
            let mut l = StoredLayer::new(&c.actions, 0);
            l.written_ms = old.written_ms;
            l.fixed = c.fixed.clone();
            l.builtin = c.builtin.clone();
            l.pinned = c.pinned.clone();
            l.factory = StoredLayer::new(&c.factory, 0).entries;
            l
        };
        let keymap = StoredKeymap {
            base: layer(&contents.base, &old_keymap.base),
            fn_layer: layer(&contents.fn_layer, &old_keymap.fn_layer),
            read_ms: Some(now),
            source: Some(contents.keys_source.clone()),
        };
        let old_macros = self.macros.models.get(&record).cloned().unwrap_or_default();
        let mut macros = macros_from_keyboard(&contents.macros, &old_macros, now);
        macros.source = Some(contents.macros_source.clone());
        let same_keymap = StoredKeymap { read_ms: old_keymap.read_ms, ..keymap.clone() } == old_keymap;
        let same_macros = StoredMacros { read_ms: old_macros.read_ms, ..macros.clone() } == old_macros;
        self.keymaps.models.insert(record.clone(), keymap);
        self.macros.models.insert(record.clone(), macros);
        if let Ok(mut s) = self.shared.lock() {
            s.keymaps = self.keymaps.clone();
            s.macros = self.macros.clone();
        }
        if !wrote && same_keymap && same_macros && old_keymap.read_ms.is_some() {
            return;
        }
        tracing::info!(record = %record, "keymap and macro records follow the \"AA\" keyboard");
        if let Some(dir) = &self.config_dir {
            if let Err(e) = settings::save_keymaps(dir, &self.keymaps) {
                tracing::warn!("keymap record not saved: {e}");
            }
            if let Err(e) = settings::save_macros(dir, &self.macros) {
                tracing::warn!("macro record not saved: {e}");
            }
        }
        let _ = self.app.emit(EVENT_RECORDS_CHANGED, &record);
    }

    /// Write a keyboard backup back. The effect's colour: the backup's,
    /// else `color` (a UI colour, calibrated here), else the app's record
    /// when its effect is the backup's.
    fn restore_keyboard(&mut self, file: &str, color: Option<(Rgb, bool)>) -> Result<KeyboardRestoreResult, String> {
        let dir = self.config_dir.as_deref().map(backups::dir).ok_or("the app has no data folder")?;
        if keyboard_backups::is_name_of::<SparkSnapshot>(file) {
            return self.restore_spark(&dir, file);
        }
        let backup = backups::load(&dir, file)?;
        if self.command_path.is_none() {
            return Err(NO_USB.into());
        }
        if self.open_driver().is_none() {
            // Opens (and reads) the keyboard on the cable; one that cannot
            // be read says so, not that the backup is another keyboard's. Not
            // one that nothing may be written to anyway.
            self.may_write()?;
            self.with_open(|_| Ok(())).map_err(|e| format!("{ERR_KEYBOARD_NOT_READ}: {e}"))?;
        }
        let usb = self.aa_driver().map(crate::aa::AaDriver::usb);
        if !usb.is_some_and(|u| backup.is_of(u)) {
            return Err(ERR_BACKUP_OTHER_KEYBOARD.into());
        }
        self.may_write()?;
        let color = color
            .map(|(c, rainbow)| EffectColor { color: self.calibration.apply(c), color_mode: u8::from(rainbow) })
            .or_else(|| {
                let saved = backup.snapshot.effect()?;
                self.aa_driver()?.recognised(self.app_effect()?, &saved).map(|a| a.color_part())
            });
        let app_effect = self.app_effect();
        let report = self.with_command(|d| d.restore(&backup.snapshot, color, app_effect, Some(file)))?;
        tracing::info!(written = ?report.written, kept = report.kept.len(), %file, "keyboard backup restored");
        self.next_enumerate = Instant::now();
        // The records follow what was put back; so does the Lighting
        // page's, through the UI (`effect`).
        self.sync_aa_records(true);
        let mut result = KeyboardRestoreResult::from(report);
        result.effect = self.aa_driver().and_then(|d| d.effect_now()).and_then(|e| self.effect_request(&e));
        Ok(result)
    }

    /// [`Self::restore_keyboard`] for a SparkLink backup.
    fn restore_spark(&mut self, dir: &std::path::Path, file: &str) -> Result<KeyboardRestoreResult, String> {
        let backup = keyboard_backups::load::<SparkSnapshot>(dir, file)?;
        if self.command_path.is_none() {
            return Err(NO_USB.into());
        }
        // Before it is opened, which reads all of it, and once more with what
        // that found.
        self.may_write()?;
        if self.open_driver().is_none() {
            self.with_open(|_| Ok(())).map_err(|e| format!("{ERR_KEYBOARD_NOT_READ}: {e}"))?;
        }
        if !self.open_driver().and_then(Driver::usb).is_some_and(|u| backup.is_of(u)) {
            return Err(ERR_BACKUP_OTHER_KEYBOARD.into());
        }
        self.may_write()?;
        let back = self.with_command(|d| d.restore_spark(&backup.snapshot, Some(file)))?;
        tracing::info!(keys = back.keys, macros = back.macros.len(), kept = back.kept.len(), %file, "keyboard backup restored");
        self.next_enumerate = Instant::now();
        self.sync_aa_records(true);
        let mut result = KeyboardRestoreResult::from(back);
        result.effect = self.open_driver().and_then(Driver::own_effect_now);
        Ok(result)
    }

    /// An effect the keyboard holds, as the Lighting page's record keeps
    /// one (monitor colour), when its mode and colour are known, the page
    /// offers that mode and it is not a per-key one.
    fn effect_request(&self, read: &kb_core::aa::EffectRead) -> Option<crate::dto::EffectRequest> {
        let mode = read.effect.mode;
        let offered = kb_protocol::aa::effect::is_valid_mode(mode)
            || self.usb.as_ref().is_some_and(|u| u.mode.more_effects.contains(&mode));
        if !read.mode_known || !offered || read.effect.shows_per_key() || !read.color_known {
            return None;
        }
        let s = read.settings();
        let [r, g, b] = self.calibration.inverse(s.color);
        Some(crate::dto::EffectRequest {
            mode: s.mode,
            color: format!("#{r:02x}{g:02x}{b:02x}"),
            rainbow: s.rainbow,
            brightness: s.brightness,
            speed: s.speed,
            direction: s.direction,
            swatch: None,
        })
    }

    /// The screen of the keyboard on the cable: its model's, standing as the
    /// keyboard itself says.
    fn usb_screen(&self) -> Option<kb_devices::ScreenSpec> {
        let listed = self.usb.as_ref()?.model.screen.as_ref()?;
        ReportedScreen::of(self.usb_screen_bytes()).stands(listed)
    }

    /// How the keyboard on the cable says its screen takes pictures; when it
    /// has not answered, how it said last. Zeros where nothing was ever said.
    fn usb_screen_bytes(&self) -> [u8; 2] {
        let now = self.device_report.as_ref().map(|(r, _)| r.screen_bytes);
        let last = || self.usb.as_ref().and_then(|u| self.screens.get(&u.record_id).copied());
        now.or_else(last).unwrap_or_default()
    }

    /// How the screen of `k`, which says nothing about it now, stood when it
    /// was last on the cable. Over the radio a keyboard with an "AA" cable
    /// mode may go by its model's own record.
    fn screen_last(&self, k: &kb_core::DetectedKeyboard) -> ReportedScreen {
        let radio = (k.connection != ConnectionKind::Usb).then(|| Protocol::AjazzAa.record_id(&k.model.id));
        let bytes = self.screens.get(&k.record_id()).or_else(|| self.screens.get(&radio?));
        bytes.map(|b| ReportedScreen::of(*b)).unwrap_or_default()
    }

    /// Keep what the keyboard on the cable just said about its screen.
    fn remember_screen(&mut self, bytes: [u8; 2]) {
        let Some(record) = self.usb.as_ref().map(|u| u.record_id.clone()) else { return };
        let was = if bytes == [0, 0] { self.screens.remove(&record) } else { self.screens.insert(record, bytes) };
        if was.unwrap_or_default() == bytes {
            return;
        }
        if let Some(dir) = &self.config_dir {
            if let Err(e) = settings::save_screens(dir, &self.screens) {
                tracing::warn!("how the screen stands not saved: {e}");
            }
        }
    }

    /// Upload to the GIF page: command channel for the session, display
    /// channel (opened just for this) for the pages. Progress is emitted as
    /// `screen-upload-progress`.
    ///
    /// Nothing else reaches the keyboard meanwhile: the actor handles one
    /// request at a time ([`next_batch`] gives an upload a turn of its own),
    /// so live frames, the mirror, the clock sync and device reads wait for
    /// it, and the progress callback gets only numbers.
    fn upload_screen(&mut self, id: &str, anim: &ScreenAnimation) -> ScreenUploadResult {
        let record_id = self.usb.as_ref().map(|k| k.record_id.clone());
        // Cancelled while it waited its turn: it does not start.
        let Some(cancel) = self.uploads.start(id) else {
            tracing::info!(label = id, "screen upload cancelled before it started");
            return ScreenUploadResult { record_id, flash_written: false, error: Some(ERR_UPLOAD_CANCELLED.into()) };
        };
        let r = self.upload_screen_now(id, anim, record_id, &cancel);
        self.uploads.ended();
        r
    }

    fn upload_screen_now(
        &mut self,
        id: &str,
        anim: &ScreenAnimation,
        record_id: Option<String>,
        cancel: &AtomicBool,
    ) -> ScreenUploadResult {
        let fail = |record_id: Option<String>, flash_written: bool, e: String| ScreenUploadResult {
            record_id,
            flash_written,
            error: Some(e),
        };
        let (Some(path), Some(protocol)) = (self.display_path.clone(), self.usb.as_ref().map(UsbKeyboard::protocol))
        else {
            return fail(record_id, false, NO_USB.into());
        };
        // How its screen takes pictures decides whether one may go at all:
        // asked again when the keyboard has not answered yet.
        if self.device_report.is_none() {
            self.device_read = None;
            if self.refresh_device_report().is_some() {
                self.next_enumerate = Instant::now();
            }
        }
        if let Err(e) = self.may_write() {
            return fail(record_id, false, e);
        }
        // The page never offers it; the keyboard would show stripes. An "AA"
        // driver checks the size once more, by the keyboard's own answer.
        let screen = self.usb_screen();
        if screen.as_ref().and_then(|s| Panel::new(s.width, s.height)) != Some(anim.panel()) {
            tracing::warn!(label = id, "screen upload refused: a picture of another size");
            return fail(record_id, false, ERR_OTHER_SCREEN.into());
        }
        let most = screen.map_or(0, |s| most_frames(&s, anim.panel()));
        if anim.frames().len() > most {
            tracing::warn!(label = id, frames = anim.frames().len(), most, "screen upload refused: too many frames");
            return fail(record_id, false, ERR_TOO_MANY_FRAMES.into());
        }
        // The clock page guard and the "incomplete" mark (lib.rs
        // `screen_journal`): every upload passes here, and may stop here.
        if let Err(e) = (self.screen_hook)(ScreenWriteStep::Starting { label: id, record_id: record_id.as_deref() }) {
            tracing::info!(label = id, "screen upload refused: {e}");
            return fail(record_id, false, e);
        }
        let mut display = match self.ports.open_display(&path, protocol) {
            Ok(d) => d,
            Err(e) => {
                let _ = (self.screen_hook)(ScreenWriteStep::Ended { flash_written: false, ok: false });
                return fail(record_id, false, e);
            }
        };
        let app = self.app.clone();
        let label = id.to_string();
        let mut last = Instant::now() - SCREEN_PROGRESS_EVERY;
        let mut started = false;
        let started_at = Instant::now();
        let r = self.with_command(|d| {
            d.upload_screen(
                &mut display,
                anim,
                |done, total| {
                    started = true;
                    if done == 1 || done == total || last.elapsed() >= SCREEN_PROGRESS_EVERY {
                        last = Instant::now();
                        let p =
                            crate::dto::ScreenProgress { id: label.clone(), done: done as u32, total: total as u32 };
                        let _ = app.emit(EVENT_SCREEN_PROGRESS, p);
                    }
                },
                cancel,
            )
        });
        let _ = (self.screen_hook)(ScreenWriteStep::Ended { flash_written: r.is_ok() || started, ok: r.is_ok() });
        match r {
            Ok(report) => {
                tracing::info!(
                    pages = report.pages,
                    secs = started_at.elapsed().as_secs(),
                    commit = ?report.commit_echo,
                    "screen upload done"
                );
                ScreenUploadResult { record_id, flash_written: true, error: None }
            }
            // A failure after the first page left the GIF page half written.
            // Another program that opened the keyboard meanwhile is the
            // likely reason: it says so instead.
            Err(e) => {
                let e = match self.program_at_usb() {
                    Some(c) if !e.contains("cancelled") => {
                        tracing::warn!("screen upload failed with another program on the keyboard: {e}");
                        WriteBlock::Program(c).to_string()
                    }
                    _ => e,
                };
                fail(record_id, started, e)
            }
        }
    }

    /// Write every macro, then record them (names included). Like the
    /// keymap, the record changes only after the keyboard confirmed the data.
    fn apply_macros(
        &mut self,
        mut slots: Vec<Option<StoredMacro>>,
        base: Option<String>,
        check_keys: bool,
    ) -> Result<StoredMacros, String> {
        let record = self.usb.as_ref().map(|k| k.record_id.clone()).ok_or_else(|| NO_USB.to_string())?;
        self.may_write()?;
        while slots.last().is_some_and(Option::is_none) {
            slots.pop();
        }
        let mut stored = StoredMacros { slots, ..Default::default() };
        let image = stored.image_slots();
        self.settle_live();
        self.check_held_keys(check_keys)?;
        let held = self.held(Layer::Base);
        let written = self.with_save(check_keys, |d| d.write_macros_from(&image, base.as_deref(), &held));
        if self.facts().is_some_and(|f| f.keys_read_back) {
            // The keyboard is the record ("AA"): what it holds now, with the
            // names the user just gave. A refused save still brings the
            // record up to the fresh read (and the UI hears it).
            if written.is_ok() {
                tracing::info!(slots = image.len(), record = %record, "macros written");
                stored.written_ms = Some(now_ms());
                self.macros.models.insert(record.clone(), stored.clone());
            }
            self.aa_synced = None;
            self.sync_aa_records(true);
            written?;
            return Ok(self.macros.models.get(&record).cloned().unwrap_or(stored));
        }
        if let Err(e) = written {
            if self.went_out {
                tracing::warn!(%record, "the macros were cut off; what the keyboard has of them is unsure");
                self.macros.models.entry(record.clone()).or_default().unsure = true;
                self.keep_macros();
                self.count_cut();
                let _ = self.app.emit(EVENT_RECORDS_CHANGED, record);
            }
            return Err(e);
        }
        tracing::info!(slots = image.len(), record = %record, "macros written");
        stored.written_ms = Some(now_ms());
        self.macros.models.insert(record, stored.clone());
        self.keep_macros();
        Ok(stored)
    }

    /// A save of keys or macros was cut off: for who asked for it.
    fn count_cut(&self) {
        if let Ok(mut s) = self.shared.lock() {
            s.cut_saves += 1;
        }
    }

    /// The macro records changed: for the pages, and on disk.
    fn keep_macros(&self) {
        if let Ok(mut s) = self.shared.lock() {
            s.macros = self.macros.clone();
        }
        if let Some(dir) = &self.config_dir {
            if let Err(e) = settings::save_macros(dir, &self.macros) {
                // The keyboard has the macros; only the record on disk is stale.
                tracing::warn!("macro record not saved: {e}");
            }
        }
    }

    /// [`Request::RereadKeyboard`].
    fn reread_aa_contents(&mut self) -> Result<(), String> {
        if !self.open_driver().is_some_and(|d| d.protocol().facts().keys_read_back) {
            return Ok(());
        }
        let read = self.with_command(Driver::reread_contents);
        self.aa_synced = None;
        self.sync_aa_records(false);
        read
    }

    /// Write a keymap layer, and tell the keys with an action which of them
    /// this computer has just set.
    fn apply_keymap(
        &mut self,
        layer: Layer,
        entries: Vec<(u8, KeyAction)>,
        base: Option<String>,
        check_keys: bool,
    ) -> Result<StoredKeymap, String> {
        let record = self.usb.as_ref().map(|u| u.record_id.clone()).unwrap_or_default();
        let before = self.keymaps.models.get(&record).map(|k| k.layer(layer).entries.clone()).unwrap_or_default();
        let stored = self.write_keymap(layer, entries, base, check_keys)?;
        self.app.keys_written(&record, layer, &before, &stored.layer(layer).entries);
        Ok(stored)
    }

    /// Write a keymap layer, then record it. The record changes only after
    /// the keyboard confirmed the data (checksum), so it never claims a
    /// layout the keyboard did not get; after a save that was cut off it says
    /// that it is unsure.
    fn write_keymap(
        &mut self,
        layer: Layer,
        entries: Vec<(u8, KeyAction)>,
        base: Option<String>,
        check_keys: bool,
    ) -> Result<StoredKeymap, String> {
        let usb = self.usb.clone().ok_or_else(|| NO_USB.to_string())?;
        let map = kb_core::keymap::canonical(usb.model, layer, entries).map_err(|e| e.to_string())?;
        self.may_write()?;
        let mut held = self.held(layer);
        let before = held.keys.clone();
        let onto_keys = self.facts().is_some_and(|f| f.macros_on_keys);
        let plays = |action: &KeyAction| matches!(action, KeyAction::Macro { .. });
        if onto_keys && map.iter().any(|(led, action)| plays(action) && before.get(led) != Some(action)) {
            // There a macro is written onto the key that plays it.
            self.may_write_macros()?;
        }
        self.settle_live();
        self.check_held_keys(check_keys)?;
        let written = self.with_save(check_keys, |d| d.apply_keymap_from(layer, &map, base.as_deref(), &mut held));
        if self.facts().is_some_and(|f| f.keys_read_back) {
            // The keyboard is the record ("AA"): what it holds now. A refused
            // save still brings the record up to the fresh read (and the UI
            // hears it).
            if let Ok(kept) = &written {
                tracing::info!(?layer, keys = map.len(), kept, record = %usb.record_id, "keymap layer written");
                // Nothing goes to a closed layer, and its time stays: the
                // backup to go by is one from before the first write.
                let status = self.open_driver().and_then(Driver::status);
                let closed = layer == Layer::Fn && status.is_some_and(|s| s.fn_layer_closed);
                if let Some(l) = self.keymaps.models.get_mut(&usb.record_id).filter(|_| !closed) {
                    l.layer_mut(layer).written_ms = Some(now_ms());
                }
            }
            self.aa_synced = None;
            self.sync_aa_records(true);
            let kept = written?;
            if let Some(k) = self.keymaps.models.get(&usb.record_id) {
                return Ok(k.clone());
            }
            tracing::debug!(kept, "no keymap record to answer with");
        } else if let Err(e) = written {
            // Where keys go one by one, those that went are changed. After a
            // reset in between there is no record any more, and none is made.
            if before.is_empty() || self.keymaps.models.contains_key(&usb.record_id) {
                if held.keys != before {
                    self.keep_keymap(usb.record_id.clone(), layer, &held.keys);
                }
                if self.went_out && !driver::puts_keys_back(usb.protocol()) {
                    tracing::warn!(?layer, record = %usb.record_id, "the keys were cut off; what they do is unsure");
                    let stored = self.keymaps.models.entry(usb.record_id.clone()).or_default();
                    stored.layer_mut(layer).unsure = true;
                    self.keep_keymaps();
                    self.count_cut();
                    let _ = self.app.emit(EVENT_RECORDS_CHANGED, usb.record_id);
                }
            }
            return Err(e);
        }
        tracing::info!(?layer, keys = map.len(), record = %usb.record_id, "keymap layer written");
        Ok(self.keep_keymap(usb.record_id, layer, &map))
    }

    /// [`Self::may_write`], for a macro in a save of something else.
    fn may_write_macros(&mut self) -> Result<(), String> {
        let step = self.write_step.replace(UnlockStep::Macros);
        let may = self.may_write();
        self.write_step = step;
        may
    }

    /// What the app's record says a layer of the keyboard on the cable holds,
    /// and its macros.
    fn held(&self, layer: Layer) -> driver::Held {
        let record = self.usb.as_ref().and_then(|u| self.macros.models.get(&u.record_id));
        let macros = record.map(StoredMacros::image_slots).unwrap_or_default();
        driver::Held { keys: self.recorded_layer(layer), macros }
    }

    /// What the app's record says a layer of the keyboard on the cable holds.
    fn recorded_layer(&self, layer: Layer) -> kb_core::keymap::LayerMap {
        let record = self.usb.as_ref().and_then(|u| self.keymaps.models.get(&u.record_id)).cloned();
        record.map(|mut k| k.layer_mut(layer).actions()).unwrap_or_default()
    }

    /// Record what a layer of a keyboard holds; the whole record.
    fn keep_keymap(&mut self, record: String, layer: Layer, map: &kb_core::keymap::LayerMap) -> StoredKeymap {
        let stored = self.keymaps.models.entry(record).or_default();
        *stored.layer_mut(layer) = StoredLayer::new(map, now_ms());
        let result = stored.clone();
        self.keep_keymaps();
        result
    }

    /// The keymap records changed: for the pages, and on disk.
    fn keep_keymaps(&self) {
        if let Ok(mut s) = self.shared.lock() {
            s.keymaps = self.keymaps.clone();
        }
        if let Some(dir) = &self.config_dir {
            if let Err(e) = settings::save_keymaps(dir, &self.keymaps) {
                // The keyboard has the layer; only the record on disk is stale.
                tracing::warn!("keymap record not saved: {e}");
            }
        }
    }

    /// The keyboard was reset to its factory state: what the app's records
    /// say its keys and macros do is no longer so.
    fn forget_keys(&mut self, record: &str) {
        let keys = self.keymaps.models.remove(record).is_some();
        let macros = self.macros.models.remove(record).is_some();
        if !keys && !macros {
            return;
        }
        tracing::info!(%record, "the keyboard was reset; the record of its keys is cleared");
        if let Ok(mut s) = self.shared.lock() {
            s.keymaps = self.keymaps.clone();
            s.macros = self.macros.clone();
        }
        if let Some(dir) = &self.config_dir {
            let saved = settings::save_keymaps(dir, &self.keymaps);
            if let Err(e) = saved.and_then(|()| settings::save_macros(dir, &self.macros)) {
                tracing::warn!("keymap and macro records not saved: {e}");
            }
        }
        let _ = self.app.emit(EVENT_RECORDS_CHANGED, record);
    }

    /// Set the keyboard clock to the PC's local time, then record it. On an
    /// untested firmware only after the user's go-ahead ([`write_gate`]).
    fn sync_clock(&mut self) -> Result<(), String> {
        let time = kb_core::clock::now();
        if self.over_receiver() {
            self.receiver_write(FeatureId::Clock, WriteKind::Clock, RxRequest::Clock(time))?;
        } else {
            self.gate(WriteKind::Clock)?;
            self.with_command(|d| d.set_clock(&time))?;
        }
        tracing::info!(?time, "keyboard clock set");
        self.clock.last_sync_ms = Some(now_ms());
        if let Err(e) = self.store_clock() {
            // The clock is set; only the history is lost.
            tracing::warn!("{e}");
        }
        Ok(())
    }

    /// Persist the clock settings and tell the UI.
    fn store_clock(&mut self) -> Result<(), String> {
        if let Ok(mut s) = self.shared.lock() {
            s.clock = self.clock;
        }
        let _ = self.app.emit(EVENT_CLOCK, crate::dto::ClockStatus::from(self.clock));
        match &self.config_dir {
            Some(dir) => settings::save_clock(dir, self.clock).map_err(|e| format!("clock settings not saved: {e}")),
            None => Ok(()),
        }
    }

    /// Whether an automatic sync is due when the keyboard connects.
    fn clock_sync_due(&self) -> bool {
        if !self.clock.auto_sync {
            return false;
        }
        let Some(last) = self.clock.last_sync_ms else { return true };
        let last = UNIX_EPOCH + Duration::from_millis(last);
        // A clock set in the future (wrong PC time earlier) also counts as due.
        SystemTime::now().duration_since(last).map_or(true, |age| age >= CLOCK_SYNC_EVERY)
    }

    /// The automatic clock sync starts (or stops) waiting for the user's
    /// go-ahead on an untested firmware. The version it waits on is kept
    /// for the UI, which may open after the question went out.
    fn wait_clock(&mut self, waits: bool) {
        if waits {
            tracing::info!("automatic clock sync waits for the user: firmware not tested");
        }
        self.clock_waits = waits;
        let version =
            self.usb_firmware.or_else(|| self.radio_firmware()).filter(|_| waits).map(kb_devices::firmware_text);
        if let Ok(mut s) = self.shared.lock() {
            s.clock_waits_for = version;
        }
    }

    /// The way of writing the effect `mode` takes on the keyboard on the cable.
    fn effect_step(&self, mode: u8) -> UnlockStep {
        let more = self.usb.as_ref().is_some_and(|u| u.mode.more_effects.contains(&mode));
        if more {
            UnlockStep::MoreEffects
        } else {
            UnlockStep::Effect
        }
    }

    /// Whether a write to the keyboard's memory may go now (see
    /// [`write_block`]).
    fn may_write(&self) -> Result<(), String> {
        self.gate(WriteKind::Memory)
    }

    /// The keyboard the user is asked about when its firmware was not
    /// tried, with that firmware: the one on the cable, else the one behind
    /// the receiver. A yes is for it alone: another model with the same
    /// version number is another firmware.
    fn confirmable(&self) -> Option<(&'static str, u16)> {
        let wired = self.usb.as_ref().map(|k| k.model.id.as_str()).zip(self.usb_firmware);
        wired.or_else(|| self.radio.map(|(m, _)| m.id.as_str()).zip(self.radio_firmware()))
    }

    /// The wired keyboard's firmware: tested in the detected mode, or said
    /// yes to this session.
    /// Without a keyboard on the cable, the one behind the receiver: its
    /// firmware as it reported it, against the receiver mode's list.
    fn firmware_check(&self) -> Option<FirmwareCheck> {
        let confirmed = self.firmware_confirmed.is_some() && self.firmware_confirmed == self.confirmable();
        let check = |mode: &ModeSpec, release: u16| FirmwareCheck {
            release,
            verified: mode.firmware_verified(release),
            confirmed,
        };
        match (&self.usb, self.usb_firmware) {
            (Some(k), Some(release)) => Some(check(k.mode, release)),
            _ if self.over_receiver() => self.radio.zip(self.radio_firmware()).map(|((_, mode), r)| check(mode, r)),
            _ => None,
        }
    }

    /// [`Self::firmware_check`] for a write of `step`: a firmware can be
    /// tried in some ways of writing and not in others (the mode's
    /// `verified_features`); a way owners saw work asks nothing.
    fn firmware_check_of(&self, step: Option<UnlockStep>) -> Option<FirmwareCheck> {
        let mut check = self.firmware_check()?;
        if let (Some(usb), Some(step)) = (&self.usb, step) {
            check.verified &= crate::trial::verified_steps(usb.mode).contains(&step);
            check.verified |= self.tried(usb).free().contains(&step);
            // Nor one this computer saves with already, or its owner saw work
            // in the guide.
            check.verified |= self.tried(usb).used().contains(&step) || self.tried(usb).worked_here(step);
        }
        Some(check)
    }

    /// Whether a write of `kind` may go now ([`write_gate`]). An untested
    /// firmware also tells the UI, so it can ask the user even when the
    /// write came from the background (the live mode, the clock sync on
    /// connect).
    fn gate(&self, kind: WriteKind) -> Result<(), String> {
        match self.gate_block(kind) {
            Some(block) => Err(block.to_string()),
            None => Ok(()),
        }
    }

    /// [`Self::gate`]'s reason, as it is; logged and counted ([`note_block`]).
    fn gate_block(&self, kind: WriteKind) -> Option<WriteBlock> {
        let block = self.gate_reason(kind)?;
        note_block(&self.app, kind, self.write_by, &block, self.wired);
        Some(block)
    }

    /// [`Self::gate_block`] without the log and the count: for live frames,
    /// which come several times a second ([`Self::send_live`] says it once).
    fn gate_reason(&self, kind: WriteKind) -> Option<WriteBlock> {
        // Without a keyboard on the cable the write fails on its own.
        self.command_path.as_ref()?;
        if !self.may_be_written() {
            return Some(WriteBlock::NoWriter);
        }
        // Nothing of the pages, a profile or an agent goes between two steps
        // of the guide's, whatever worked before.
        if self.facts().is_some_and(|f| !f.results_carry) && self.guide_holds() {
            // One locked for good isn't helped by pulling the cable.
            let for_good =
                self.read_only().filter(|r| matches!(r, ReadOnly::MagneticChanged(_) | ReadOnly::NotesDamaged));
            return Some(match for_good {
                Some(r) => r.into(),
                None if self.guide_stopped() => WriteBlock::GuideStopped,
                None => WriteBlock::Guide,
            });
        }
        let step = self.write_step.or(match kind {
            WriteKind::Clock => Some(UnlockStep::Clock),
            WriteKind::Live => Some(UnlockStep::Live),
            WriteKind::Memory => None,
        });
        Some(match (self.paused(kind, step), step.filter(|s| self.step_locked(*s))) {
            (Some(by), _) => WriteBlock::Paused(by),
            (None, Some(step)) => WriteBlock::Untested(step),
            (None, None) => {
                let programs = || self.program_at_usb();
                write_gate_for(kind, self.wired, self.read_only(), self.firmware_check_of(step), programs)?
            }
        })
    }

    /// The feature Keymotion's signed document pauses that a write of `kind`
    /// touches on the keyboard on the cable.
    fn paused(&self, kind: WriteKind, step: Option<UnlockStep>) -> Option<FeatureId> {
        let usb = self.usb.as_ref()?;
        // An unknown firmware still matches a pause meant for every firmware.
        let firmware = self.usb_firmware.map(kb_devices::firmware_text).unwrap_or_default();
        self.pause_features(kind, step).into_iter().find(|f| crate::remote::paused(*f, &usb.model.id, &firmware))
    }

    /// Keymotion can write to the keyboard on the cable at all
    /// (`kb_devices::Facts::writable`). The simulator is always written to:
    /// no real keyboard is reached from there, and a family is made ready on
    /// it before it opens.
    fn may_be_written(&self) -> bool {
        self.facts().is_none_or(|f| f.writable) || self.ports.always_written()
    }

    /// The features a write of `kind` touches, for the remote pause: the
    /// request's own; for a write to the keyboard's memory, every feature of
    /// its guide step (a profile or an agent writing macros is still a macro
    /// write, and so is a restore, which writes all of [`RESTORES`]); for the
    /// clock, the clock (the sync on connect has no request); for live frames,
    /// the stream's and every layer's, and those a stream stays open for.
    fn pause_features(&self, kind: WriteKind, step: Option<UnlockStep>) -> Vec<FeatureId> {
        let mut features: Vec<FeatureId> = self.write_by.into_iter().collect();
        match kind {
            WriteKind::Memory => {
                let with = if step == Some(UnlockStep::Restore) { RESTORES } else { &[] };
                for step in step.iter().chain(with) {
                    let step = Some(step.of_feature());
                    features.extend(kb_features::REGISTRY.iter().filter(|s| s.guide_step == step).map(|s| s.id));
                }
            }
            WriteKind::Clock => features.push(FeatureId::Clock),
            WriteKind::Live => {
                if self.live.is_some() {
                    features.push(self.live_by);
                }
                features.extend(self.layers.present().map(LightLayer::feature));
                features.extend(self.stream_stays.iter().flat_map(|stays| stays.of.iter().copied()));
            }
        }
        features
    }

    /// Run `f` against the wired command channel's driver, opening it on
    /// demand ([`Self::with_open`]).
    fn with_command<T>(&mut self, f: impl FnOnce(&mut Driver) -> driver::Result<T>) -> Result<T, String> {
        self.with_open(|c| f(&mut c.driver))
    }

    /// Run `f` against the wired command channel, opening it on demand in
    /// the detected keyboard's family (an "AA" keyboard is read whole when
    /// it opens). Any transport error drops the handle so the next call
    /// reopens it. For the user's own requests: a keyboard whose channel
    /// failed is tried again at once.
    fn with_open<T>(&mut self, f: impl FnOnce(&mut Command) -> driver::Result<T>) -> Result<T, String> {
        self.with_open_as(false, f)
    }

    /// [`Self::with_open`] for the actor's own work (live frames, the
    /// mirror, device reads, the driver's due work): an "AA" keyboard whose
    /// channel failed is opened again at most every [`AA_REOPEN_BACKOFF`],
    /// and one that takes nothing less and less ([`STALLED_BACKOFF`]).
    fn with_open_background<T>(&mut self, f: impl FnOnce(&mut Command) -> driver::Result<T>) -> Result<T, String> {
        self.with_open_as(true, f)
    }

    fn with_command_background<T>(&mut self, f: impl FnOnce(&mut Driver) -> driver::Result<T>) -> Result<T, String> {
        self.with_open_background(|c| f(&mut c.driver))
    }

    fn with_open_as<T>(
        &mut self,
        background: bool,
        f: impl FnOnce(&mut Command) -> driver::Result<T>,
    ) -> Result<T, String> {
        let path = self.command_path.clone().ok_or_else(|| NO_USB.to_string())?;
        let usb = self.usb.clone().ok_or_else(|| NO_USB.to_string())?;
        let protocol = usb.protocol();
        let read_when_opened = protocol.facts().read_when_opened;
        // Also one the app asks things by itself.
        let backs_off = read_when_opened || protocol.facts().reports_itself;
        let fits = |c: &Command| c.path == path && c.driver.protocol() == protocol && c.record_id == usb.record_id;
        if !self.command.as_ref().is_some_and(fits) {
            let failed = self.channel_failed.as_ref().filter(|f| f.path == path);
            if background && failed.is_some_and(|f| Instant::now() < f.until) {
                return Err(ERR_AA_REOPEN_LATER.into());
            }
            let known_stalled = failed.is_some_and(|f| f.stalls > 0);
            let target = OpenTarget {
                protocol,
                model: usb.model,
                record_id: usb.record_id.clone(),
                firmware: self.usb_firmware,
                data_dir: self.config_dir.clone(),
                app_effect: if read_when_opened { self.app_effect() } else { None },
            };
            // A handle being replaced takes its stream with it.
            self.command = None;
            let mut opened = self.ports.open_command(&path, &target);
            if !known_stalled && opened.as_ref().is_err_and(|e| kb_transport::stalled(e)) {
                // Once more, on a handle of its own: nothing was written, so
                // nothing is written twice. Never for what `f` does below.
                tracing::info!("the keyboard took nothing when it was opened; once more");
                std::thread::sleep(OPEN_ONCE_MORE);
                opened = self.ports.open_command(&path, &target);
            }
            let driver = match opened {
                Ok(mut driver) => {
                    if self.wants_replug.as_ref() == Some(&path) {
                        driver.give_up();
                    }
                    driver
                }
                Err(e) => {
                    self.note_channel_failed(path, backs_off, kb_transport::stalled(&e));
                    return Err(e);
                }
            };
            // It was read: it answers. Nothing is sent to open the others:
            // one that took nothing is believed once it takes or says
            // something.
            if read_when_opened || !known_stalled {
                self.channel_answers();
            }
            let asks_again = self.follow_told(driver.told_firmware());
            if driver.status().is_some() {
                let read_only = driver.read_only();
                let read_only = read_only.as_ref().map_or("no", crate::aa::ReadOnly::kind);
                tracing::info!(record = %usb.record_id, read_only, "keyboard opened and read");
                // Show what the read found at once.
                self.next_enumerate = Instant::now();
            }
            self.driver_rest_until = None;
            self.command = Some(Command { path: path.clone(), record_id: usb.record_id, driver, live: false });
            // The save that had it opened was let through by those answers.
            if let Some(step) = self.write_step.filter(|_| asks_again) {
                return Err(WriteBlock::Untested(step).to_string());
            }
        }
        let now = Instant::now();
        // For the log: how long the last live frame was away.
        let last_live_ms = self.last_live_frame.map(|t| now.saturating_duration_since(t).as_millis() as u64);
        let live = self.live_state_until.is_some_and(|until| now < until);
        let cmd = self.command.as_mut().expect("opened above");
        let pages = cmd.driver.pages_sent();
        let done = f(cmd);
        // Any command in the live state starts its time anew, a question too.
        if let Some(rest) = protocol.facts().rest_after_live.filter(|_| live) {
            self.live_state_until = Some(Instant::now() + rest);
        }
        let sent = cmd.driver.pages_sent() != pages;
        if cmd.driver.take_reset() {
            let record = cmd.record_id.clone();
            self.forget_keys(&record);
        }
        match done {
            Ok(v) => {
                if sent {
                    self.channel_answers();
                }
                Ok(v)
            }
            Err(e) => {
                // The keyboard now and then refuses one real-time frame
                // (`FF`, about 1 in 100); the next one goes 50 ms later.
                // `send_live` warns when they keep failing.
                let text = e.to_string();
                if e.is_noise() {
                    tracing::debug!("command failed: {text}");
                } else if let Some(more) = self.failures.say(&text, Instant::now()) {
                    tracing::warn!(last_live_ms, more, "command failed: {text}");
                }
                self.went_out |= self.write_step.is_some() && sent;
                if e.is_transport() {
                    let first = e.is_stalled() && !self.is_stalled();
                    if self.command.take().is_some_and(|c| c.driver.gave_up()) {
                        tracing::warn!(
                            "what was to be put back got stuck again; nothing more before the cable was out"
                        );
                        self.wants_replug = Some(path.clone());
                    }
                    self.note_channel_failed(path, backs_off, e.is_stalled());
                    if first && self.answers_on_a_new_handle() {
                        return Err(kb_transport::only_once(&text));
                    }
                }
                Err(text)
            }
        }
    }

    /// The command channel on `path` failed; `stalled`: the keyboard took
    /// nothing. `waits`: background work leaves it alone for a while
    /// whatever failed (a family whose keyboards are read when opened).
    fn note_channel_failed(&mut self, path: String, waits: bool, stalled: bool) {
        let known = self.channel_failed.take().filter(|f| f.path == path);
        if stalled && known.as_ref().is_some_and(|f| f.stalls > 0 && Instant::now() < f.until) {
            // A try of the user's in between: the app's own go on as they were.
            self.channel_failed = known;
            return;
        }
        let before = known.map_or(0, |f| f.stalls);
        if !stalled {
            let until = Instant::now() + AA_REOPEN_BACKOFF;
            self.channel_failed = waits.then_some(ChannelFailed { path, until, stalls: 0 });
            return;
        }
        let wait = STALLED_BACKOFF[before.min(STALLED_BACKOFF.len() - 1)];
        if before == 0 {
            tracing::warn!("the keyboard is connected and takes nothing");
            // The pages say so at once.
            self.next_enumerate = Instant::now();
        }
        tracing::info!(wait_s = wait.as_secs(), "a keyboard that takes nothing is asked again later");
        self.channel_failed = Some(ChannelFailed { path, until: Instant::now() + wait, stalls: before + 1 });
    }

    /// One write stalled on a channel that had worked: whether the keyboard
    /// answers on a new one. Asked before anybody is told that it doesn't;
    /// what stalled is not sent again. No, where it can't be asked.
    fn answers_on_a_new_handle(&mut self) -> bool {
        if !self.may_be_asked() {
            return false;
        }
        tracing::info!("the keyboard took nothing; asked once more");
        std::thread::sleep(OPEN_ONCE_MORE);
        // It is noted down as stalled by now, so this asks only once.
        self.ask_again().is_ok()
    }

    /// The keyboard on the cable answered.
    fn channel_answers(&mut self) {
        if self.channel_failed.take().is_some_and(|f| f.stalls > 0) {
            tracing::info!("the keyboard answers again");
            self.device_read = None;
            self.next_enumerate = Instant::now();
        }
    }

    /// The keyboard on the cable takes nothing ([`ChannelFailed::stalls`]).
    fn is_stalled(&self) -> bool {
        self.channel_failed.as_ref().is_some_and(|f| f.stalls > 0 && Some(&f.path) == self.command_path.as_ref())
    }

    /// Until when the app's own work leaves such a keyboard alone.
    fn stalled_until(&self) -> Option<Instant> {
        self.channel_failed.as_ref().filter(|f| self.is_stalled() && Instant::now() < f.until).map(|f| f.until)
    }

    /// Whether the keyboard on the cable can be asked about itself now.
    /// Where its owner has to try everything first, not even a question goes
    /// before something has worked, and none into the guide's steps.
    fn may_be_asked(&self) -> bool {
        let Some(facts) = self.facts() else { return false };
        facts.reports_itself
            && (facts.results_carry || (self.may_be_written() && !self.guide_holds() && !self.all_locked()))
    }

    /// A keyboard that takes nothing is asked with the next look at what is
    /// plugged in, which is now.
    fn ask_soon(&mut self) {
        if let Some(f) = self.channel_failed.as_mut().filter(|f| f.stalls > 0) {
            f.until = Instant::now();
            self.next_enumerate = f.until;
        }
    }

    /// Ask a keyboard that takes nothing now and then, so that the pages
    /// stop saying so once it answers, whoever looks at them. One that can't
    /// be asked: until something is written to it, or its cable was out.
    fn ask_stalled_again(&mut self) {
        if self.is_stalled() && self.stalled_until().is_none() && self.quiet == Quiet::Off && self.may_be_asked() {
            if let Ok(Some(_)) = self.with_command_background(|d| d.device_info()) {
                self.channel_answers();
            }
        }
    }

    /// [`Request::AskAgain`].
    fn ask_again(&mut self) -> Result<(), String> {
        if self.command_path.is_none() {
            return Err(NO_USB.into());
        }
        if !self.may_be_asked() {
            // The next write shows whether it takes something again.
            self.channel_failed = None;
            return Ok(());
        }
        if self.with_command(|d| d.device_info())?.is_some() {
            self.channel_answers();
        }
        Ok(())
    }

    /// Right before keys or macros go: [`Self::check_no_stuck_keys`], where the
    /// family asks and the save wants it (`check_keys`).
    fn check_held_keys(&mut self, check_keys: bool) -> Result<(), String> {
        if check_keys && self.asks_about_held_keys() {
            self.check_no_stuck_keys()?;
        }
        Ok(())
    }

    /// Whether a save on the keyboard on the cable asks about held keys
    /// first ([`Self::check_no_stuck_keys`]): its family's, open or not.
    fn asks_about_held_keys(&self) -> bool {
        self.facts().is_some_and(|f| f.asks_about_held_keys)
    }

    /// Before an "04 xx" keymap or macro write: a modifier key Windows sees
    /// held all along is most likely a macro still playing on the keyboard
    /// (M5, 2026-12-12: a macro that pressed Ctrl kept playing while keys
    /// and macros were written, and with its key gone nothing could stop
    /// it). Nothing is written then; the message says to stop the macro, or
    /// to turn the connection switch once if a key stays held; the save
    /// bar offers "Save anyway". Sampled [`STUCK_SAMPLES`] times over
    /// [`STUCK_SPAN`], from [`STUCK_AFTER`] on, so the key press that
    /// started the save (Ctrl+S, slow fingers) does not count. An "AA"
    /// keyboard stops a playing macro on every command: not asked.
    fn check_no_stuck_keys(&mut self) -> Result<(), String> {
        std::thread::sleep(STUCK_AFTER);
        let mut samples = Vec::with_capacity(STUCK_SAMPLES);
        for i in 0..STUCK_SAMPLES {
            if i > 0 {
                std::thread::sleep(STUCK_SPAN / (STUCK_SAMPLES as u32 - 1));
            }
            samples.push(self.ports.held_modifiers());
        }
        match stuck_keys(&samples) {
            Some(keys) => {
                tracing::info!(%keys, "keys look held; nothing written");
                Err(format!("{STUCK_KEYS} ({keys})"))
            }
            None => Ok(()),
        }
    }

    /// Before keys, macros or the keyboard's own settings are saved after a
    /// live stream, where the family needs the wait ("04 xx",
    /// `kb_devices::Facts::rest_after_live`): the stream pauses and the save
    /// waits, with nothing sent, until the keyboard has left its live state.
    /// The stream comes back with the next frame after the save.
    ///
    /// Not before an effect: one saved 0, 700, 3000, 4500 and 6000 ms after
    /// the last live frame was taken every time (measured 2027-01-01, firmware
    /// 1.06). Nor before the colors of the keys, which are not measured: their
    /// page shows them live, so every save would take seconds longer, and no
    /// owner has reported one that failed. [`Self::with_save`] has the wait for
    /// one that does.
    fn settle_live(&mut self) {
        let Some(until) = self.live_state_until.take() else { return };
        self.end_live();
        let wait = until.saturating_duration_since(Instant::now());
        if !wait.is_zero() {
            tracing::info!(ms = wait.as_millis() as u64, "the save waits for the live stream to settle");
            std::thread::sleep(wait);
            self.rest_stream();
        }
    }

    fn rest_stream(&mut self) {
        self.stream_rests_until = Some(Instant::now() + STREAM_RESTS);
    }

    /// [`Self::with_command`] for a save. One the keyboard took nothing of
    /// (a sum of 0) goes once more, after the longest wait; so does one in the
    /// live state that it took something else of: while that ends, half the
    /// pages arrive. `check_keys`: held keys are looked at again before that.
    fn with_save<T>(
        &mut self,
        check_keys: bool,
        mut f: impl FnMut(&mut Driver) -> driver::Result<T>,
    ) -> Result<T, String> {
        let live = self.live_state_until.is_some_and(|until| Instant::now() < until);
        let mut again = false;
        let mut done =
            self.with_command(|d| f(d).inspect_err(|e| again = e.wrong_sum().is_some_and(|sum| sum == 0 || live)));
        if let Some(rest) = self.facts().and_then(|f| f.rest_after_live).filter(|_| again) {
            tracing::info!("the keyboard didn't take the save; once more after a wait");
            // The tests don't wait that long.
            let rest = if cfg!(test) { rest / 60 } else { rest };
            self.live_state_until = Some(Instant::now() + rest);
            self.settle_live();
            done = self.check_held_keys(check_keys).and_then(|()| self.with_command(f));
        }
        if self.stream_rests_until.is_some() {
            self.rest_stream();
        }
        done
    }

    /// A live frame is being streamed (preview or background layer).
    fn streaming(&self) -> bool {
        let wanted = self.keeps_a_stream() || (self.has_layer() && self.opens_a_stream());
        wanted && self.facts().is_none_or(|f| f.live_lights) && !self.guide_holds()
    }

    /// Something else than a layer keeps the live stream: a preview, or one
    /// that goes on a little after its last light.
    fn keeps_a_stream(&self) -> bool {
        self.live.is_some() || self.alerts.session.is_some() || self.stream_stays.is_some()
    }

    /// The layers that show now.
    fn showing(&self) -> Vec<LightLayer> {
        match self.quiet {
            Quiet::Off => self.layers.present().collect(),
            quiet => quiet_layers(&self.layers, quiet, self.game_tried, self.agent_in_quiet).present().collect(),
        }
    }

    /// Whether one of the layers that show now may open a live stream on the
    /// keyboard on the cable: any, or only one that stays
    /// (`kb_devices::Facts::brief_lights`), or one its owner allowed to come
    /// by itself.
    fn opens_a_stream(&self) -> bool {
        if self.facts().is_none_or(|f| f.brief_lights) {
            return true;
        }
        let layers = self.showing();
        if layers.iter().any(|l| !l.brief()) {
            return true;
        }
        // It is there already, or there is room for one more today.
        let open = self.alerts.session.is_some() || self.command.as_ref().is_some_and(|c| c.driver.live_open());
        layers.iter().any(|&l| l.comes_alone() && self.alert_may_come(l, open))
    }

    /// What a light that comes by itself costs on the keyboard on the cable;
    /// `None` where it costs nothing, or there is none.
    fn alert_cost(&self) -> Option<Cost> {
        let usb = self.usb.as_ref().filter(|u| !u.protocol().facts().brief_lights)?;
        let told = self.open_driver().and_then(Driver::alert_cost);
        told.or_else(|| driver::family::alert_cost(usb.protocol(), (usb.mode.vid, usb.mode.pid)))
    }

    /// How it stands with them there; `None` where there is nothing to ask.
    fn alert_state(&self) -> Option<AlertLightsState> {
        let (usb, cost) = (self.usb.as_ref()?, self.alert_cost()?);
        let firmware = self.usb_firmware.map(kb_devices::firmware_text).unwrap_or_default();
        Some(if self.step_locked(UnlockStep::Live) {
            AlertLightsState::Locked
        } else if self.open_driver().is_some_and(Driver::is_painted) {
            AlertLightsState::Painted
        } else if crate::remote::paused(FeatureId::AlertLights, &usb.model.id, &firmware) {
            AlertLightsState::Paused
        } else if !self.alerts.is_on(&usb.record_id) {
            AlertLightsState::Off
        } else if self.alerts.has_room(&usb.record_id, &alert_lights::today(), cost, false) {
            AlertLightsState::On
        } else {
            AlertLightsState::Full
        })
    }

    /// Whether `layer` may light the keys by itself: with a stream that is
    /// `open` already, or with one more today.
    fn alert_may_come(&self, layer: LightLayer, open: bool) -> bool {
        let (Some(state), Some(usb), Some(cost)) = (self.alert_state(), &self.usb, self.alert_cost()) else {
            return false;
        };
        let agents = layer == LightLayer::Agent;
        match state {
            AlertLightsState::On | AlertLightsState::Full if open => true,
            AlertLightsState::On => self.alerts.has_room(&usb.record_id, &alert_lights::today(), cost, agents),
            _ => false,
        }
    }

    /// Alerts alone show now, and a stream opened now would be theirs; `true`:
    /// agents' alone.
    fn alerts_alone(&self) -> Option<bool> {
        if self.live.is_some() || self.facts().is_none_or(|f| f.brief_lights) {
            return None;
        }
        let layers = self.showing();
        let alone = layers.iter().all(|l| l.brief());
        alone.then(|| !layers.iter().any(|l| matches!(l, LightLayer::Reminders | LightLayer::Nudges)))
    }

    /// The stream that is open for alerts alone goes on a little after the
    /// last one: another that comes soon costs nothing then. One that others
    /// have joined is theirs.
    fn follow_alerts(&mut self, now: Instant) {
        let Some(session) = self.alerts.session else { return };
        let open = self.command.as_ref().is_some_and(|c| c.driver.live_open());
        let showing = self.showing();
        let long = self.live.is_some() || showing.iter().any(|l| !l.brief());
        if long {
            self.alerts.alone = false;
        }
        let free = self.alert_cost().is_none_or(|Cost(packets)| packets == 0);
        // Turned off meanwhile, paused, or keys were painted.
        let allowed = matches!(self.alert_state(), Some(AlertLightsState::On | AlertLightsState::Full));
        self.alerts.session = match session.ends {
            _ if !open || long || !allowed => None,
            _ if showing.iter().any(|l| l.comes_alone()) => Some(Session { ends: None }),
            None if free => None,
            None => Some(Session { ends: Some(now + alert_lights::HOLD) }),
            Some(ends) if now >= ends => None,
            ends => Some(Session { ends }),
        };
    }

    /// A stream that costs writes doesn't end with the last light that stays
    /// (music in a pause, a game that is over): it goes on for
    /// [`STREAM_STAYS`] with the keyboard's own light, unless something else
    /// has ended it. Not into a game that wants the keyboard left alone.
    fn follow_lights(&mut self, now: Instant) {
        let costs = self.facts().is_some_and(|f| !f.brief_lights);
        let driver = self.command.as_ref().map(|c| &c.driver).filter(|d| costs && d.live_open());
        let Some(tells) = driver.map(Driver::tells_its_light) else {
            self.stream_stays = None;
            return;
        };
        let showing = self.showing();
        let of: Vec<FeatureId> = showing.iter().filter(|l| !l.brief()).map(|l| l.feature()).collect();
        if !of.is_empty() {
            let stays = if tells { STREAM_STAYS } else { STREAM_STAYS_UNTOLD };
            self.stream_stays = Some(StreamStays { until: now + stays, of });
        } else if self.quiet != Quiet::Off && showing.is_empty() {
            self.stream_stays = None;
        } else if self.stream_stays.as_ref().is_some_and(|stays| now >= stays.until) {
            tracing::debug!("no light for a while; the live stream ends");
            self.stream_stays = None;
        }
    }

    /// One more stream for alerts: counted before anything goes out.
    fn count_alert(&mut self, agents_only: bool) -> bool {
        let (Some(usb), Some(cost)) = (&self.usb, self.alert_cost()) else { return false };
        let record = usb.record_id.clone();
        if let Err(e) = self.alerts.count(&record, &alert_lights::today(), cost, agents_only) {
            tracing::warn!("no alert light: {e}");
            return false;
        }
        tracing::info!(packets = cost.0, agents_only, "a light comes by itself");
        self.alerts.session = Some(Session::default());
        self.alerts.alone = true;
        self.next_enumerate = Instant::now();
        true
    }

    /// `layer` has something to show. Where its light can't come because
    /// today's are used up, a notification says it. Reminders see to theirs
    /// themselves ([`Request::AlertsFull`]).
    fn alert_came(&mut self, layer: LightLayer) {
        let here = matches!(layer, LightLayer::Agent | LightLayer::Reminders) && self.showing().contains(&layer);
        let on = matches!(self.alert_state(), Some(AlertLightsState::On | AlertLightsState::Full));
        if !here || !on || self.streaming() || self.alert_may_come(layer, false) {
            return;
        }
        let about = self.board.about(layer);
        let waits = alert_lights::agent_waits(about.as_deref());
        if layer == LightLayer::Agent && !self.alerts.may_tell_agents(waits, Instant::now()) {
            return;
        }
        let first = self.tell_alerts_full(layer == LightLayer::Agent);
        self.app.alert_missed(layer, about, first);
    }

    /// That today's are used up is to be said now, once a day.
    fn tell_alerts_full(&mut self, agents: bool) -> bool {
        let Some(record) = self.usb.as_ref().map(|u| u.record_id.clone()) else { return false };
        self.alerts.tell(&record, &alert_lights::today(), agents)
    }

    /// [`Request::SetAlertLights`].
    fn set_alert_lights(&mut self, on: bool) -> Result<(), String> {
        let record = self.usb.as_ref().map(|u| u.record_id.clone()).ok_or(NO_USB)?;
        let can =
            matches!(self.alert_state(), Some(AlertLightsState::Off | AlertLightsState::On | AlertLightsState::Full));
        if on && !can {
            return Err("lights that come by themselves can't be turned on here now".into());
        }
        self.alerts.turn(&record, on)?;
        tracing::info!(%record, on, "lights that come by themselves");
        self.next_enumerate = Instant::now();
        Ok(())
    }

    /// For the pages.
    fn alert_lights_info(&self) -> Option<AlertLightsInfo> {
        let (state, usb, cost) = (self.alert_state()?, self.usb.as_ref()?, self.alert_cost()?);
        let (used, limit, agents) = self.alerts.of_today(&usb.record_id, &alert_lights::today(), cost);
        let long = self.stream_stays.is_some() || self.showing().iter().any(|l| !l.brief());
        let shows = state == AlertLightsState::On || (long && state != AlertLightsState::Locked);
        let agents_left = self.alerts.agents_left(&usb.record_id, &alert_lights::today(), cost);
        Some(AlertLightsInfo { state, used, limit, agents, agents_left, over: long, shows })
    }

    fn has_layer(&self) -> bool {
        shows_a_layer(&self.layers, self.quiet, self.game_tried, self.agent_in_quiet)
    }

    /// A live frame, and when the next one goes.
    fn live_pass(&mut self) {
        let start = Instant::now();
        self.send_live();
        let turn = live_turn(self.next_live, start, Instant::now(), self.live_failures > 0);
        self.last_turn = Some(turn);
        // A light that comes meanwhile doesn't wait for that ([`live_due`]).
        let still = self.live.is_none() && !self.has_layer();
        self.next_live = if still { turn.max(start + STILL_EVERY) } else { turn };
    }

    fn send_live(&mut self) {
        if self.command_path.is_none() || self.stream_rests_until.is_some_and(|t| Instant::now() < t) {
            return;
        }
        self.stream_rests_until = None;
        // An untested model takes no live frame until its guide step opened
        // live lighting (trial.rs); said once per stream, not per frame.
        if self.step_locked(UnlockStep::Live) {
            if !self.live_locked {
                self.live_locked = true;
                tracing::info!("live lights held: not tried on this keyboard yet");
                let by = self.live.as_ref().map(|_| self.live_by);
                crate::usage::record(|t| {
                    if let Some(by) = by {
                        t.note_feature_off(by, Reason::Untested);
                    }
                });
            }
            self.end_live();
            return;
        }
        self.live_locked = false;
        // Live frames leave nothing on the keyboard: they never wait, not
        // even on an untested firmware (write_gate). A pause holds every
        // frame: logged and counted once until a frame goes again, so the
        // log isn't filled with one line per frame. A stream that runs ends:
        // the last frame would stay on the keys.
        if let Some(block) = self.gate_reason(WriteKind::Live) {
            if !self.live_held {
                self.live_held = true;
                note_block(&self.app, WriteKind::Live, self.write_by, &block, self.wired);
            }
            tracing::debug!("live frame held: {block}");
            self.end_live();
            return;
        }
        self.live_held = false;
        if !self.stream_may_start() {
            return;
        }
        let heard;
        let layers = if self.quiet == Quiet::Off {
            &self.layers
        } else {
            heard = quiet_layers(&self.layers, self.quiet, self.game_tried, self.agent_in_quiet);
            &heard
        };
        let cal = self.calibration;
        let frame: Vec<(u8, Rgb)> = match compose(self.live.as_ref(), layers, self.board.order()) {
            Some(keys) => keys.into_iter().map(|(l, c, level)| (l, cal.apply_dimmed(c, level))).collect(),
            // Between two alerts of one stream, or two lights that stay: its
            // own light, or nearly.
            None if self.alerts.session.is_some() || self.stream_stays.is_some() => {
                self.open_driver().map(Driver::own_light_frame).unwrap_or_default()
            }
            None => return,
        };
        // The window shows the keyboard as it is lit now (the read-back rests
        // while frames go out).
        let shown: Option<Vec<LedColor>> = (self.mirror.is_some() && Instant::now() >= self.next_mirror)
            .then(|| frame.iter().map(|&(led, c)| as_shown(cal, led, c)).collect());
        let before = self.aa_driver().map(crate::aa::AaDriver::status);
        // The first frame on this handle starts the stream in the family's
        // driver (nothing to switch in either family).
        let sent = self.with_open_background(|c| {
            if !c.live {
                c.driver.live_starting()?;
                c.live = true;
            }
            c.driver.live_frame(frame)
        });
        if self.aa_driver().map(crate::aa::AaDriver::status) != before {
            // Held back while the keyboard settles, or no more: the UI
            // hears it at once.
            self.next_enumerate = Instant::now();
        }
        match sent {
            Ok(went) => {
                self.live_failures = 0;
                let now = Instant::now();
                self.last_live_frame = Some(now);
                self.live_state_until = self.facts().and_then(|f| f.rest_after_live).map(|rest| now + rest);
                if went {
                    self.live_shown(now);
                }
                if let Some(payload) = shown {
                    self.next_mirror = Instant::now() + MIRROR_EVERY;
                    let _ = self.app.emit(EVENT_MIRROR, payload);
                }
            }
            // Refused on purpose during the quiet time after a cut upload.
            Err(e) if self.aa_driver().is_some_and(crate::aa::AaDriver::in_quiet_time) => {
                tracing::debug!("live frame waits for the quiet time: {e}");
            }
            Err(e) => {
                self.live_failures += 1;
                if self.live_failures == LIVE_FAILURES_WARN && !self.failures.knows(&e) {
                    tracing::warn!(in_a_row = self.live_failures, "live frames keep failing: {e}");
                } else {
                    tracing::debug!("live frame skipped: {e}");
                }
            }
        }
    }

    /// Whether the next frame may go as far as opening the stream is
    /// concerned: where that costs a write (`kb_devices::Facts::brief_lights`)
    /// it waits for what a write waits for. One that runs goes on.
    fn stream_may_start(&mut self) -> bool {
        // The driver's word: a stream can end by itself, and one whose first
        // frame failed never was open.
        let runs = self.command.as_ref().is_some_and(|c| c.driver.live_open());
        if runs || self.facts().is_none_or(|f| f.brief_lights) {
            return true;
        }
        let now = Instant::now();
        let may = match self.stream_asked.filter(|(until, _)| now < *until) {
            Some((_, may)) => may,
            None => {
                // It ends with the light from before.
                let may = self.may_undo_steps(&[UnlockStep::Effect]);
                let holds = if may.is_ok() { STREAM_ASKED } else { PUT_BACK_RETRY };
                self.stream_asked = Some((now + holds, may.is_ok()));
                if let Err(e) = &may {
                    tracing::info!("no live lights for now: {e}");
                }
                may.is_ok()
            }
        };
        // Where the driver waits for something nothing goes out, and nothing
        // is counted.
        let opens = self.command.as_ref().is_some_and(|c| c.driver.may_open_live(!c.live));
        match self.alerts_alone().filter(|_| may) {
            Some(_) if !opens => self.open_for_alerts(),
            Some(agents) => self.count_alert(agents),
            None => may,
        }
    }

    /// An alert waits for the driver: open it if it isn't, which sends
    /// nothing. The next frame can be the alert's then.
    fn open_for_alerts(&mut self) -> bool {
        if self.command.is_none() {
            if let Err(e) = self.with_open_background(|_| Ok(())) {
                tracing::debug!("no alert light: {e}");
            }
        }
        false
    }

    /// The live stream ended: tell the family's driver, once, on the handle
    /// the stream ran on ("04 xx": nothing to send, but the mirror rests so
    /// the keyboard shows its own effect again). A handle dropped meanwhile
    /// took the stream with it.
    fn end_live(&mut self) {
        let Some(cmd) = self.command.as_mut().filter(|c| c.live) else { return };
        cmd.live = false;
        let rest = cmd.driver.protocol().facts().rest_after_live;
        let alone = std::mem::take(&mut self.alerts.alone);
        self.alerts.session = None;
        let ended = if alone { cmd.driver.alerts_stopped() } else { cmd.driver.live_stopped() };
        if let Some(rest) = rest {
            let until = Instant::now() + rest;
            self.mirror_rest_until = Some(until);
            self.next_mirror = self.next_mirror.max(until);
        }
        if let Err(e) = ended {
            tracing::warn!("live stream end failed: {e}");
            if e.is_transport() {
                self.command = None;
            }
        }
    }

    fn send_mirror(&mut self) {
        if self.command_path.is_none() {
            return;
        }
        // Without the key layout there is nothing to show the colours on,
        // and a keyboard nobody has tried is not asked on its own: not
        // before the user opened a way of writing in the guide.
        if self.usb.as_ref().is_some_and(|u| u.model.geometry.is_none()) || self.all_locked() {
            return;
        }
        if self.facts().is_some_and(|f| !f.colors_read_back) {
            return;
        }
        // An "AA" keyboard that left its device information unanswered, or
        // in its quiet time after a cut upload, is not asked four times a
        // second; its background read asks at its own pace.
        if self.aa_driver().is_some_and(|d| !d.mirror_ready()) {
            return;
        }
        let cal = self.calibration_here();
        let expect = self.mirror.clone().unwrap_or_default();
        let indicators = self.indicators.clone();
        match self.with_command_background(|d| d.mirror_colors(&expect, cal, &indicators)) {
            Ok(colors) => {
                // Show what the keys look like, in monitor colours.
                let payload: Vec<LedColor> = colors.into_iter().map(|(led, c)| as_shown(cal, led, c)).collect();
                let _ = self.app.emit(EVENT_MIRROR, payload);
            }
            Err(e) => tracing::debug!("mirror read skipped: {e}"),
        }
    }

    /// What the keyboard on the cable reports about itself, and when it was
    /// read (Unix ms), in a family that reports
    /// (`kb_devices::Facts::reports_itself`: only "AA"; nothing is sent to an
    /// "04 xx" keyboard). Runs on the actor like every other request, never
    /// during a screen upload.
    ///
    /// An "AA" keyboard stops a macro that is playing on every command but
    /// the live frames and the colour read-back (firmware 769), so after
    /// the read on connecting it is asked again only while the window shows
    /// its colours (the mirror runs: the Overview, the Lighting page), and
    /// then at most every [`AA_DEVICE_REFRESH`]; never while hidden.
    fn refresh_device_report(&mut self) -> Option<(DeviceReport, u64)> {
        let facts = self.facts()?;
        if !facts.reports_itself {
            return None;
        }
        if !self.may_be_asked() {
            return self.device_report.clone();
        }
        let looked_at = self.mirror.is_some() && !self.mirror_glance;
        let due = self.device_read.is_none_or(|at| looked_at && at.elapsed() >= AA_DEVICE_REFRESH);
        if due {
            self.device_read = Some(Instant::now());
            match self.with_command_background(|d| d.device_info()) {
                Ok(report) => {
                    if let Some(r) = &report {
                        self.channel_answers();
                        self.remember_screen(r.screen_bytes);
                    }
                    self.device_report = report.map(|r| (r, now_ms()));
                }
                Err(e) => tracing::debug!("device report not read: {e}"),
            }
        }
        self.device_report.clone()
    }

    /// A keyboard that tells where its keys are has its drawing from there
    /// (`kb_devices::drawn`): kept by record id, as long as the app runs.
    fn redraw(&mut self, detected: &mut [kb_core::DetectedKeyboard]) {
        let told = self.open_driver().and_then(Driver::told);
        if let (Some(told), Some(usb)) = (told, &self.usb) {
            match told.and_then(|told| kb_devices::drawn::model(usb.model, &told)) {
                Some(m) if !std::ptr::eq(m, usb.model) => {
                    tracing::info!(record = %usb.record_id, keys = m.key_count, "drawn as the keyboard tells it");
                    self.drawings.insert(usb.record_id.clone(), m);
                }
                Some(_) => {}
                // What it told before is not what it tells now: no drawing
                // rather than a wrong one.
                None => {
                    if self.drawings.remove(&usb.record_id).is_some() {
                        tracing::warn!(record = %usb.record_id, "the keyboard no longer tells where its keys are");
                    }
                }
            }
        }
        for k in detected {
            let Some(model) = self.drawings.get(&k.record_id()).copied() else { continue };
            k.redraw(model);
            if let Some(usb) = self.usb.as_mut().filter(|u| u.record_id == k.record_id()) {
                (usb.model, usb.mode) = (k.model, k.mode);
            }
        }
    }

    fn enumerate(&mut self) {
        let last = std::mem::replace(&mut self.enumerated_ms, now_ms());
        if last != 0 && self.enumerated_ms.saturating_sub(last) > SLEPT_MS {
            self.ask_soon();
        }
        // BLE enumeration is slow; skip it while streaming so frames stay smooth.
        let busy = self.streaming() || self.mirror.is_some();
        // The simulator stands for every device: no radio is scanned.
        let radio = !self.ports.simulated();
        if self.ble_watch.as_ref().is_some_and(|w| !ble_watch_running(w)) {
            tracing::warn!("Windows stopped the Bluetooth events; scanning instead");
            self.ble_watch = None;
            self.last_ble_scan = None;
        }
        if radio && self.ble_watch.is_none() && !busy && self.last_ble_scan.is_none_or(|t| t.elapsed() >= BLE_RESCAN) {
            self.peers = scan_ble();
            self.last_ble_scan = Some(Instant::now());
        }

        let interfaces = self.ports.interfaces();
        self.layouts.retain(|(path, _), _| interfaces.iter().any(|i| &i.path == path));
        let radio = self.receiver_first();
        let (ports, layouts) = (&self.ports, &mut self.layouts);
        let found = kb_core::classify_chosen(&interfaces, &self.peers, &self.choices.picks(), radio, |iface| {
            read_layout(ports, layouts, &iface.path, iface.release, iface.usage_page)
        });
        let mut detected = found.keyboards;
        self.redraw(&mut detected);
        self.unknown = found.unknown;
        self.identities.retain(|id, _| self.unknown.iter().any(|k| k.key() == *id));
        self.told.retain(|id, _| self.unknown.iter().any(|k| k.key() == *id));
        let table = crate::recognition::current();
        let unknown = self.unknown.clone();
        let unsupported: Vec<UnsupportedKeyboard> = unknown.iter().map(|k| self.unsupported_info(k, &table)).collect();

        let usb = detected.iter().find(|k| k.connection == ConnectionKind::Usb);
        let was_connected = self.command_path.is_some();
        self.command_path = usb.and_then(|k| k.command.as_ref()).map(|i| i.path.clone());
        self.display_path = usb.and_then(|k| k.display.as_ref()).map(|i| i.path.clone());
        let clock_capable = usb.is_some_and(|k| k.capabilities().contains(&kb_devices::Capability::Clock));
        if !was_connected && self.command_path.is_some() && clock_capable && self.clock_sync_due() {
            tracing::debug!("keyboard connected; clock sync due");
            self.clock_due = Some((Instant::now() + CLOCK_SETTLE, CLOCK_ATTEMPTS));
        } else if self.command_path.is_none() && !self.receiver_clock() {
            self.clock_due = None;
            if self.clock_waits {
                self.wait_clock(false);
            }
        }
        let usb_keyboard = usb.filter(|k| k.command.is_some()).map(|k| UsbKeyboard {
            model: k.model,
            mode: k.mode,
            record_id: k.record_id(),
        });
        if usb_keyboard.as_ref().map(|k| &k.record_id) != self.usb.as_ref().map(|k| &k.record_id) {
            self.device_report = None;
            self.device_read = None;
        }
        self.usb = usb_keyboard;
        self.usb_firmware = usb.and_then(|k| k.firmware);
        if self.usb.is_none() {
            self.put_back_waits.clear();
            self.guide.unplugged();
        }
        if usb.is_some_and(|k| self.trials.follow(k)) {
            tracing::info!(record = ?self.usb.as_ref().map(|k| &k.record_id), "answers from before it was on the list kept");
            if let Err(e) = self.store_trials() {
                tracing::warn!("{e}");
            }
        }
        if self.bring_used() {
            if let Err(e) = self.store_trials() {
                tracing::warn!("{e}");
            }
        }
        if self.trying.as_ref().is_some_and(|(k, _)| Some(k) != self.trial_key().as_ref()) {
            tracing::info!("guide: the keyboard changed; no step open");
            self.trying = None;
        }
        // The guide's value was left on it (the cable went, another keyboard
        // took its place, the app closed): put back what was there, unless
        // the guide is still at it.
        let key = self.trial_key();
        if !was_connected || self.settings_back.as_ref().is_some_and(|b| Some(&b.key) != key.as_ref()) {
            self.settings_back = None;
        }
        if !was_connected || self.settings_on != key {
            self.settings_on = None;
        }
        if self.settings_back.is_none() && self.settings_due().is_some() {
            self.settings_go_back(CLOCK_SETTLE);
        }
        let wired = kb_core::wired_count(&detected);
        if wired != self.wired && wired > 1 {
            tracing::warn!(keyboards = wired, "several keyboards on the cable; writes are refused");
        }
        self.wired = wired;
        self.indicators =
            usb.map(|k| k.model.indicators.iter().map(|i| (i.led, i.color)).collect()).unwrap_or_default();
        // A handle on a path that is gone (another keyboard took the cable,
        // or this one came back on another path) goes with it.
        if self.command.as_ref().is_some_and(|c| Some(&c.path) != self.command_path.as_ref()) {
            self.command = None;
        }
        // Off the cable (what helps one that took nothing), or on another
        // path: a new connection, and nothing waits for the old one's pause.
        if self.channel_failed.as_ref().is_some_and(|f| Some(&f.path) != self.command_path.as_ref()) {
            self.channel_failed = None;
        }
        if self.wants_replug.is_some() && self.wants_replug != self.command_path {
            self.wants_replug = None;
        }
        if self.put_backs.as_ref().is_some_and(|(path, _)| Some(path) != self.command_path.as_ref()) {
            self.put_backs = None;
        }
        self.ask_stalled_again();
        self.open_to_put_back();
        let device = self.refresh_device_report();
        // Opened just now, it may have told of its looks.
        self.redraw(&mut detected);
        self.keep_receiver(&detected, &interfaces);

        let mut infos = Vec::with_capacity(detected.len());
        for k in &detected {
            // A keyboard that reports its battery on the cable shows only
            // that there: an older Bluetooth reading is not a cable reading.
            let own_report = k.connection == ConnectionKind::Usb && k.protocol().facts().battery_on_cable;
            let battery = match (&k.ble, k.connection) {
                // The standard battery service: read when the keyboard
                // connects (its reading is dropped then, `set_peers`), and
                // again every BATTERY_REFRESH while connected.
                (Some(peer), ConnectionKind::Bluetooth) if peer.connected && !busy => {
                    let stale = self.batteries.get(&peer.address).is_none_or(|(_, at)| at.elapsed() >= BATTERY_REFRESH);
                    if stale {
                        if let Some(b) = self.read_battery_of(peer.address) {
                            self.remember_battery(&k.model.id, &b);
                            self.batteries.insert(peer.address, (b, Instant::now()));
                        }
                    }
                    self.batteries.get(&peer.address).map(|(b, _)| b.clone())
                }
                (Some(peer), _) => self.batteries.get(&peer.address).map(|(b, _)| b.clone()),
                _ => None,
            };
            let battery =
                if own_report { None } else { battery.or_else(|| self.last_battery.get(&k.model.id).cloned()) };
            // The keyboard on the cable may report about itself (not "04 xx").
            let device = device
                .as_ref()
                .filter(|_| k.connection == ConnectionKind::Usb)
                .filter(|_| self.usb.as_ref().is_some_and(|u| u.record_id == k.record_id()));
            let battery = device.and_then(|(d, at)| Some(Battery { percent: d.battery?, read_at_ms: *at })).or(battery);
            let mut info =
                KeyboardInfo::from_detected_as(k, battery, device.map(|(d, _)| d.clone()), self.screen_last(k));
            info.facts.writable |= self.ports.always_written();
            let (ports, layouts) = (&self.ports, &mut self.layouts);
            let reach = k.reach(|i| read_layout(ports, layouts, &i.path, i.release, i.usage_page));
            (info.top_key, info.top_media) = (reach.key, reach.media);
            if k.connection == ConnectionKind::Usb {
                // The open driver is this keyboard's ([`Self::open_driver`]).
                let usb = self.usb.as_ref().is_some_and(|u| u.record_id == k.record_id());
                info.stalled = usb && self.is_stalled();
                info.aa_status = self.open_driver().filter(|_| usb).and_then(Driver::status);
                if let Some(d) = self.open_driver().filter(|_| usb) {
                    if let Some(own) = d.own_effects() {
                        info.effects = own.iter().map(|e| e.mode).collect();
                        info.own_effects = Some(own);
                        info.own_colors = d.own_colors();
                    }
                    info.effect_now = d.own_effect_now();
                }
                if usb {
                    info.alert_lights = self.alert_lights_info();
                }
                if k.protocol().facts().reports_settings {
                    let own = self.aa_driver().filter(|d| d.record_id() == k.record_id());
                    info.settings = own
                        .and_then(crate::aa::AaDriver::settings)
                        .map(|(held, wireless)| SettingsOffer::read(held.into(), wireless));
                }
                let whole = info.settings.is_some();
                let own = self.aa_driver().filter(|d| !whole && d.record_id() == k.record_id());
                info.settings_cut = own.and_then(|d| {
                    let c = d.settings_cut()?;
                    let (held, new): (OwnSettings, OwnSettings) = (c.held.into(), c.new.into());
                    // The guide's setting, on its way back: that goes on from
                    // there, and the user gets their own.
                    let key = crate::trial::key(&k.model.id, k.firmware);
                    let aside = self.trials.keyboards.get(&key).and_then(|t| t.settings_before);
                    let own = aside.filter(|b| b.set == Some(held) && b.held == Some(new)).and_then(|b| b.held);
                    Some(SettingsCut {
                        at_ms: c.at_ms,
                        fits: c.fits,
                        held: own.unwrap_or(held),
                        wireless: d.sleeps(),
                        same: c.same,
                    })
                });
                if let Some(s) = &mut info.settings {
                    s.stays = self.settings_left(k.model, k.firmware).filter(|set| s.held.is_none_or(|h| h == *set));
                }
                let trying = self.trying.as_ref().map(|(_, s)| *s);
                let screen = match device {
                    Some((d, _)) => d.screen_bytes,
                    None => self.screens.get(&k.record_id()).copied().unwrap_or_default(),
                };
                info.trial = crate::catch::trial_info(k.model, k.mode, k.firmware, &self.trials, trying, screen);
                if let Some(t) = &mut info.trial {
                    let told = self.settings_tried.as_ref().filter(|(k, _)| *k == t.key).map(|(_, s)| *s);
                    let aside = self.trials.keyboards.get(&t.key).and_then(|k| k.settings_before);
                    let failed = self.settings_back.as_ref().is_some_and(|b| b.failed > 0);
                    let held = info.settings.as_ref().and_then(|s| s.held);
                    t.settings = aside.map(|b| b.state(held, failed)).or(told);
                }
                info.macro_unseen = self.macro_unseen().then_some(true);
                let left = self.changed();
                // It was tried often enough: all of it waits for the cable.
                let replug = self.wants_replug.is_some() && !left.is_empty();
                let waits = |step: &&UnlockStep| replug || self.put_back_waits.contains(step);
                let waits: Vec<_> = left.iter().filter(waits).copied().collect();
                info.put_back_waits = (!waits.is_empty()).then_some(waits);
                info.put_back_replug = replug.then_some(true);
                info.put_back_profile =
                    self.waits_elsewhere().flatten().filter(|_| info.put_back_waits.is_some() && !replug);
                let locked = self.read_only().is_some_and(|r| matches!(r, ReadOnly::MagneticChanged(_)));
                if let Some(t) = &mut info.trial {
                    // No backup goes back where nothing is written any more.
                    t.open.retain(|s| *s != UnlockStep::Restore || !locked);
                    let at = self.guide_at.as_ref().filter(|g| g.key == t.key);
                    t.done = at.filter(|g| g.saved == Some(Saved::Well)).map(|g| g.step);
                    t.errored = at.filter(|g| g.saved == Some(Saved::WithError)).map(|g| g.step);
                }
                let key = crate::trial::key(&k.model.id, k.firmware);
                let (model, mode, firmware) = (k.model, k.mode, k.firmware);
                let kept = self.trials.keyboards.get(&key);
                let steps = crate::trial::Tried { model, mode, firmware, kept, screen }.to_ask();
                info.ask =
                    (!steps.is_empty()).then_some(crate::dto::TrialAsk { key, steps, closes: !k.model.tested() });
            }
            if k.connection == ConnectionKind::Dongle {
                // Only what the keyboard behind it said: no older reading
                // from another connection stands in for the radio's.
                info.battery = None;
                let path = k.command.as_ref().map(|c| c.path.as_str());
                if let Some(l) = self.receiver.as_ref().filter(|l| Some(l.path.as_str()) == path) {
                    info.link = Some(l.state);
                    if l.answering() {
                        info.battery = l.battery.clone();
                        info.firmware = l.identity.map(|id| kb_devices::firmware_text(id.firmware));
                    }
                }
            }
            let firmware = info.firmware.clone().unwrap_or_default();
            info.feature_states =
                crate::catch::feature_states(&info, |f| crate::remote::paused(f, &k.model.id, &firmware));
            infos.push(info);
        }
        if let Some(lines) = self.open_driver().map(Driver::diagnostics).filter(|l| !l.is_empty()) {
            if let Ok(mut s) = self.shared.lock() {
                s.aa_diagnostics = lines;
            }
        }
        let aa_usb = self.aa_usb();
        let put_back_at_quit = self.facts().is_some_and(|f| !f.brief_lights);
        if let Ok(mut s) = self.shared.lock() {
            s.put_back_at_quit = put_back_at_quit;
            s.aa_usb = aa_usb;
        }
        self.sync_aa_records(false);

        let (changed, unsupported_changed) = {
            let mut snap = self.shared.lock().expect("snapshot lock");
            let changed = snap.keyboards != infos;
            if changed {
                snap.keyboards = infos.clone();
            }
            let unsupported_changed = snap.unsupported != unsupported;
            if unsupported_changed {
                snap.unsupported = unsupported.clone();
            }
            (changed, unsupported_changed)
        };
        // A keyboard that is just being plugged in is there one collection at
        // a time, each look with another fingerprint: counted once two looks
        // in a row agree.
        let look: Vec<(String, String)> = unsupported.iter().map(|u| (u.id.clone(), u.fingerprint.clone())).collect();
        let settled = look.iter().all(|u| self.last_look.contains(u));
        self.last_look = look;
        self.notes_due |= changed || unsupported_changed;
        if self.notes_due && settled {
            self.notes_due = false;
            let read_only = self.aa_driver().map(|d| d.odd_parts().into_iter().collect()).unwrap_or_default();
            let notes = DayNotes { read_only, ..day_notes(&infos, &unsupported, &detected) };
            if let Ok(mut snap) = self.shared.lock() {
                snap.day_notes = notes.clone();
            }
            crate::usage::record(|t| notes.apply(t));
        }
        if unsupported_changed {
            let ids: Vec<&str> = unsupported.iter().map(|k| k.id.as_str()).collect();
            tracing::info!(?ids, "unsupported keyboards changed");
            if let Err(e) = self.app.emit(EVENT_UNSUPPORTED_CHANGED, &unsupported) {
                tracing::warn!("emit failed: {e}");
            }
        }
        if changed {
            // By model, never by name: a name over Bluetooth is its owner's.
            let shown: Vec<_> =
                infos.iter().map(|k| (k.key.as_str(), if k.present() { "here" } else { "away" })).collect();
            tracing::info!(count = infos.len(), keyboards = ?shown, "keyboards changed");
            if let Err(e) = self.app.emit(EVENT_KEYBOARDS_CHANGED, &infos) {
                tracing::warn!("emit failed: {e}");
            }
        }
    }
}

impl Actor {
    /// The paired Bluetooth devices changed (Windows' events, or the
    /// simulator). A keyboard that just connected gets its battery read at
    /// once; the keyboards are listed again now, not at the next turn. The
    /// log hears of it there ("keyboards changed"): these are all of the
    /// user's devices, a phone or a hearing aid too.
    fn set_peers(&mut self, peers: Vec<BlePeer>) {
        for p in &peers {
            let was = self.peers.iter().find(|o| o.address == p.address).is_some_and(|o| o.connected);
            if p.connected && !was {
                self.batteries.remove(&p.address);
            }
        }
        self.peers = peers;
        self.last_ble_scan = Some(Instant::now());
        self.next_enumerate = Instant::now();
    }

    /// The battery level over Bluetooth (the standard battery service); the
    /// simulator's own in its mode.
    fn read_battery_of(&self, address: u64) -> Option<Battery> {
        if self.ports.simulated() {
            return self.ports.sim_battery().map(|percent| Battery { percent, read_at_ms: now_ms() });
        }
        read_battery(address)
    }

    /// The keyboard on the cable, when its settings page ("04 xx") is known,
    /// and what its maker's program offers on it.
    fn settings_page(&self) -> Result<(UsbKeyboard, SettingsSpec), String> {
        let usb = self.usb.clone().ok_or_else(|| NO_USB.to_string())?;
        let offered = !usb.protocol().facts().reports_settings
            && kb_core::detect::mode_capabilities(usb.model, usb.mode).contains(&kb_devices::Capability::Options);
        let spec = usb.mode.settings.filter(|_| offered).ok_or("this keyboard has no known settings page")?;
        Ok((usb, spec))
    }

    /// Write the settings the user chose. What the guide had put aside is
    /// theirs no longer: this is.
    fn write_keyboard_settings(&mut self, s: KeyboardSettings) -> Result<StoredKeyboardSettings, String> {
        let (usb, spec) = self.settings_page()?;
        self.may_write()?;
        let s = self.write_settings_page(&usb, &spec, s, || ())?;
        let stored = self.record_settings(&usb, s);
        self.settings_chosen(|_| true)?;
        Ok(stored)
    }

    /// The user chose: what the guide had put aside goes back no more, on
    /// whatever firmware the model had then. `here`: whether what the guide
    /// set is what this is about, on a keyboard that says what it holds;
    /// another one's way back stays.
    fn settings_chosen(&mut self, here: impl Fn(&crate::trial::SettingsBefore) -> bool) -> Result<(), String> {
        let Some(model) = self.usb.as_ref().map(|u| u.model) else { return Ok(()) };
        let mut over = false;
        for (key, t) in &mut self.trials.keyboards {
            if crate::trial::is_of(key, &model.id) && t.settings_before.as_ref().is_some_and(&here) {
                t.settings_before = None;
                over = true;
            }
        }
        if over {
            self.settings_tried = None;
            self.store_trials()?;
        }
        Ok(())
    }

    /// What the guide set on `model` on another firmware than `now`, and
    /// never changed back: after an update the keyboard's answers, and what
    /// was put aside, are no longer its.
    fn settings_left(&self, model: &Model, now: Option<u16>) -> Option<OwnSettings> {
        let now = crate::trial::key(&model.id, now);
        let mut others = self.trials.keyboards.iter().filter(|(key, _)| crate::trial::is_of(key, &model.id));
        others.find_map(|(key, t)| t.settings_before.filter(|_| *key != now)?.set)
    }

    /// The settings of a keyboard that says what it holds ("AA"), read now,
    /// and whether it has a sleep time.
    fn read_held_settings(&mut self) -> Result<(OwnSettings, bool), String> {
        let (held, wireless) = self.with_command(|d| match d.aa_mut() {
            Some(aa) => aa.read_settings(),
            None => Err(driver::Error::Refused("this keyboard can't say what it is set to".into())),
        })?;
        Ok((held.into(), wireless))
    }

    /// Change them on a keyboard that just said it holds `held`. The driver
    /// reads it right before, changes these two and no other, and reads it
    /// back; anything unexpected is an error. `going` is called right before
    /// they go.
    fn put_held_settings(&mut self, held: OwnSettings, choice: OwnChoice, going: impl FnOnce()) -> Result<(), String> {
        self.next_enumerate = Instant::now();
        self.with_command(|d| match d.aa_mut() {
            Some(aa) => aa.write_settings(held.into(), choice.into(), going),
            None => Err(driver::Error::Refused("this keyboard can't say what it is set to".into())),
        })?;
        tracing::info!(?held, ?choice, "the keyboard's own settings written and read back");
        Ok(())
    }

    /// Write what the user chose on a keyboard that says what it holds: of
    /// the sleep times only those offered. The other setting stays as it is
    /// there, unless it is the guide's: then it goes back with this.
    fn write_held_settings(&mut self, mut choice: OwnChoice) -> Result<(), String> {
        self.may_write()?;
        let (held, wireless) = self.read_held_settings()?;
        if !wireless {
            choice.sleep = None;
        }
        if let Some(sleep) = choice.sleep.filter(|s| *s != held.sleep && !OwnSettings::SLEEP.contains(s)) {
            return Err(format!("a sleep time of {sleep} minutes is not offered"));
        }
        let aside = self.settings_aside().filter(|b| b.set == Some(held)).and_then(|b| b.held);
        let then = choice.onto(aside.unwrap_or(held));
        self.put_held_settings(held, OwnChoice::between(held, then), || ())?;
        self.settings_chosen(|b| b.set == Some(held) || b.set == Some(then))
    }

    /// The guide tries the keyboard's own settings: what it says it holds,
    /// or else what was last saved from here, is put aside (on disk before
    /// anything is sent), and a value the user can tell is written. That is
    /// the shortest sleep time; without one, the slowest key response.
    /// [`Self::run_settings_back`] ends it.
    fn try_settings(&mut self) -> Result<(), String> {
        if self.usb.as_ref().is_some_and(|u| u.protocol().facts().reports_settings) {
            return self.try_held_settings();
        }
        let (usb, spec) = self.settings_page()?;
        self.may_write()?;
        let key = self.trial_key().ok_or_else(|| NO_USB.to_string())?;
        // A record from a backup file says nothing about what this keyboard
        // holds: as good as none.
        let record = self.keyboard_settings.models.get(&usb.record_id);
        let saved = record.filter(|s| s.written_ms.is_some()).map(|s| s.settings);
        let t = self.trials.keyboards.entry(key.clone()).or_default();
        let was = t.settings_before;
        // A second try: what it had before the first is kept.
        let saved = was.map_or(saved, |b| b.saved);
        let mut s = saved.unwrap_or_else(|| KeyboardSettings::default_of(&spec));
        match spec.sleep {
            Some(_) => s.sleep = crate::dto::SleepTime::OneMinute,
            None => s.response_level = kb_protocol::sonix::settings::MAX_RESPONSE_LEVEL,
        }
        let sleep = spec.sleep.map_or(0, |[shortest, ..]| shortest);
        let set = Some(OwnSettings { sleep, response_level: s.response_level });
        t.settings_before = Some(crate::trial::SettingsBefore { saved, held: None, set, answered: false });
        self.store_trials()?;
        self.settings_tried = None;
        self.settings_back = None;
        self.next_enumerate = Instant::now();
        let mut went = false;
        // Not recorded: the card shows what is the user's, not the guide's.
        let written = self.write_settings_page(&usb, &spec, s, || went = true);
        if written.is_err() && !went {
            self.keep_settings_before(&key, was)?;
        }
        written.map(|_| ())
    }

    /// [`Self::try_settings`] on a keyboard that says what it holds.
    fn try_held_settings(&mut self) -> Result<(), String> {
        self.may_write()?;
        let key = self.trial_key().ok_or_else(|| NO_USB.to_string())?;
        let (now, wireless) = self.read_held_settings()?;
        let t = self.trials.keyboards.entry(key.clone()).or_default();
        let was = t.settings_before;
        // A second try: what it held before the first is kept. Not where it
        // holds something else by now; there this is the first.
        let held = was.filter(|b| b.set == Some(now)).and_then(|b| b.held).unwrap_or(now);
        let set = held.guides(wireless);
        t.settings_before =
            Some(crate::trial::SettingsBefore { saved: None, held: Some(held), set: Some(set), answered: false });
        self.store_trials()?;
        self.settings_tried = None;
        self.settings_back = None;
        let mut went = false;
        let written = self.put_held_settings(now, OwnChoice::between(now, set), || went = true);
        if went {
            self.settings_on = Some(key);
        } else if written.is_err() {
            self.keep_settings_before(&key, was)?;
        }
        written
    }

    /// Nothing was sent: what was put aside before is what counts.
    fn keep_settings_before(&mut self, key: &str, was: Option<crate::trial::SettingsBefore>) -> Result<(), String> {
        if let Some(t) = self.trials.keyboards.get_mut(key) {
            t.settings_before = was;
        }
        self.store_trials()
    }

    /// What the guide put aside on the keyboard on the cable.
    fn settings_aside(&self) -> Option<crate::trial::SettingsBefore> {
        self.trials.keyboards.get(&self.trial_key()?)?.settings_before
    }

    /// ... when it is to go back now: the keyboard is on the cable, and the
    /// guide is done with it or shows another step.
    fn settings_due(&self) -> Option<crate::trial::SettingsBefore> {
        self.command_path.as_ref()?;
        let key = self.trial_key()?;
        let at_it = self.trying.as_ref().is_some_and(|(k, s)| *k == key && *s == UnlockStep::Settings);
        self.settings_aside().filter(|b| b.answered || !at_it)
    }

    /// The guide is done with the settings: they go back as soon as the
    /// keyboard is on the cable ([`Self::enumerate`] for one that is not).
    fn settings_go_back(&mut self, wait: Duration) {
        let Some(key) = self.trial_key().filter(|_| self.command_path.is_some()) else { return };
        if self.settings_back.is_none() && self.settings_aside().is_some() {
            self.settings_back = Some(SettingsBack { key, due: Some(Instant::now() + wait), failed: 0, sent: 0 });
        }
    }

    /// Whether what was on the keyboard before may go back now.
    fn may_undo_settings(&self, usb: &UsbKeyboard) -> Result<(), String> {
        self.may_undo(usb, &[UnlockStep::Settings])
    }

    /// Whether what `steps` changed on the keyboard may be undone now. No
    /// lock and no question about its firmware: the user agreed when it was
    /// changed.
    fn may_undo(&self, usb: &UsbKeyboard, steps: &[UnlockStep]) -> Result<(), String> {
        let firmware = self.usb_firmware.map(kb_devices::firmware_text).unwrap_or_default();
        let paused = |f: &FeatureId| crate::remote::paused(*f, &usb.model.id, &firmware);
        let mut features = steps.iter().flat_map(|step| self.pause_features(WriteKind::Memory, Some(*step)));
        if let Some(by) = features.find(paused) {
            return Err(WriteBlock::Paused(by).to_string());
        }
        match write_gate_for(WriteKind::Memory, self.wired, self.read_only(), None, || self.program_at_usb()) {
            Some(b) => Err(b.to_string()),
            None => Ok(()),
        }
    }

    /// The user wants back what the keyboard held before a change that was
    /// cut off: exactly the block kept from it.
    fn put_settings_back(&mut self, at_ms: u64) -> Result<(), String> {
        let usb = self.usb.clone().ok_or_else(|| NO_USB.to_string())?;
        self.may_undo_settings(&usb)?;
        self.next_enumerate = Instant::now();
        let cut = self.with_command(|d| match d.aa_mut() {
            Some(aa) => aa.put_settings_back(at_ms),
            None => Err(driver::Error::Refused("this keyboard can't say what it is set to".into())),
        })?;
        tracing::info!(at_ms, "the keyboard's own settings were cut off; the ones before are back");
        // Where the guide's own way back was the one, that starts anew.
        self.settings_back = None;
        // Where the guide's try was, nothing is left to put back. Both of its
        // values tell: another keyboard's way back is not this one's.
        let (held, new): (OwnSettings, OwnSettings) = (cut.held.into(), cut.new.into());
        self.settings_chosen(|b| b.held == Some(held) && b.set == Some(new))
    }

    /// Put back what the guide had put aside; where nothing was ever saved
    /// from here, the maker's own default, since the keyboard can't say what
    /// it held. One that can is asked first, and written to only if it holds
    /// exactly what the guide set: anything else was chosen meanwhile, or is
    /// another keyboard of the model, and what was put aside stays for the
    /// one it belongs to. Its lock doesn't hold this back (the answer may
    /// have been "didn't work"): the user agreed to both writes when the
    /// first went.
    fn run_settings_back(&mut self, now: Instant) {
        let waits = |b: &SettingsBack| b.due.is_none_or(|due| now < due);
        if self.quiet != Quiet::Off || self.settings_back.as_ref().is_none_or(waits) {
            return;
        }
        // Not while an "AA" keyboard takes no write yet ([`Self::run_clock_due`]).
        let settling = self.aa_driver().and_then(crate::aa::AaDriver::settling);
        if let (Some(left), Some(back)) = (settling, &mut self.settings_back) {
            back.due = Some(Instant::now() + left);
            return;
        }
        if let (Some(until), Some(back)) = (self.stalled_until(), &mut self.settings_back) {
            back.due = Some(until);
            return;
        }
        let Some(mut back) = self.settings_back.take() else { return };
        let Some(before) = self.settings_due().filter(|_| self.trial_key().as_ref() == Some(&back.key)) else { return };
        let key = back.key.clone();
        let mut went = false;
        let done = self.usb.clone().ok_or_else(|| NO_USB.to_string()).and_then(|usb| {
            self.may_undo_settings(&usb)?;
            let _write = self.flash.begin(FlashWrite::Settings);
            if let (Some(held), Some(set)) = (before.held, before.set) {
                let (now, _) = self.read_held_settings()?;
                if now == set {
                    self.put_held_settings(set, OwnChoice::between(set, held), || went = true)?;
                    return Ok(true);
                }
                // The guide's write did not land on the keyboard it went to,
                // and that is the one still here: over.
                return Ok(now == held && self.settings_on.as_ref() == Some(&key));
            }
            let (usb, spec) = self.settings_page()?;
            let s = before.saved.unwrap_or_else(|| KeyboardSettings::default_of(&spec));
            let s = self.write_settings_page(&usb, &spec, s, || went = true)?;
            self.record_settings(&usb, s);
            Ok(true)
        });
        match done {
            Ok(false) => {
                tracing::info!(keyboard = %key, "guide: it doesn't hold what the guide set; left alone");
                back.due = None;
                self.settings_back = Some(back);
                self.next_enumerate = Instant::now();
            }
            Ok(true) => {
                let known = before.held.is_some() || before.saved.is_some();
                let how = if known { crate::dto::SettingsTry::Back } else { crate::dto::SettingsTry::Default };
                self.settings_are_back(key, how);
            }
            Err(e) => {
                back.failed = back.failed.saturating_add(1);
                back.sent += u8::from(went);
                if back.failed <= SETTINGS_BACK_SOON {
                    tracing::warn!(failed = back.failed, went, "the keyboard's own settings not put back: {e}");
                } else {
                    tracing::debug!(failed = back.failed, went, "the keyboard's own settings still not put back: {e}");
                }
                let wait = if back.failed < SETTINGS_BACK_SOON { SETTINGS_BACK_RETRY } else { SETTINGS_BACK_LATER };
                // One that says what it holds was read back otherwise: looked
                // at again at the next connection, not written over.
                let most = if before.held.is_some() { 1 } else { SETTINGS_BACK_SOON };
                back.due = (back.sent < most).then(|| Instant::now() + wait);
                self.settings_back = Some(back);
                // The card and the guide say so.
                self.next_enumerate = Instant::now();
            }
        }
    }

    /// What the guide set is no longer on the keyboard.
    fn settings_are_back(&mut self, key: String, how: crate::dto::SettingsTry) {
        tracing::info!(keyboard = %key, ?how, "guide: the keyboard's own settings put back");
        if let Some(t) = self.trials.keyboards.get_mut(&key) {
            t.settings_before = None;
        }
        if let Err(e) = self.store_trials() {
            tracing::warn!("{e}");
        }
        self.settings_tried = Some((key, how));
        self.next_enumerate = Instant::now();
    }

    /// Write the settings page of the keyboard on the cable, and give back
    /// what went in it. The keyboard echoes the page's byte sum (checked by
    /// the driver). `going` is called right before the page goes.
    fn write_settings_page(
        &mut self,
        usb: &UsbKeyboard,
        spec: &SettingsSpec,
        s: KeyboardSettings,
        going: impl FnOnce(),
    ) -> Result<KeyboardSettings, String> {
        // Whatever a record says (a backup file can be edited): where its
        // program offers no sleep time the page carries the one the program
        // sends, and nothing here offers the key locks.
        let sleep = if spec.sleep.is_some() { s.sleep } else { KeyboardSettings::default_of(spec).sleep };
        let s = KeyboardSettings { sleep, lock_windows_key: false, lock_alt_f4: false, lock_alt_tab: false, ..s };
        let page = s.to_protocol();
        kb_protocol::sonix::settings::settings_data(&page).map_err(|e| e.to_string())?;
        self.settle_live();
        let mut going = Some(going);
        self.with_save(false, |d| {
            d.write_settings(&page, || {
                if let Some(going) = going.take() {
                    going();
                }
            })
        })?;
        tracing::info!(?s, record = %usb.record_id, "keyboard settings written");
        Ok(s)
    }

    /// Record what was written: the keyboard cannot report its settings, so
    /// this is all there is of them.
    fn record_settings(&mut self, usb: &UsbKeyboard, settings: KeyboardSettings) -> StoredKeyboardSettings {
        let stored = StoredKeyboardSettings { settings, written_ms: Some(now_ms()) };
        self.keyboard_settings.models.insert(usb.record_id.clone(), stored);
        self.store_keyboard_settings();
        stored
    }

    /// Records from a backup file replace this computer's, marked as not
    /// written from here: the keyboard may hold others.
    fn import_keyboard_settings(&mut self, record: KeyboardSettingsRecord) -> Result<(), String> {
        for (id, stored) in record.models {
            self.keyboard_settings
                .models
                .insert(id, StoredKeyboardSettings { settings: stored.settings, written_ms: None });
        }
        self.store_keyboard_settings();
        Ok(())
    }

    fn store_keyboard_settings(&mut self) {
        if let Ok(mut snap) = self.shared.lock() {
            snap.keyboard_settings = self.keyboard_settings.clone();
        }
        if let Some(dir) = &self.config_dir {
            if let Err(e) = settings::save_keyboard_settings(dir, &self.keyboard_settings) {
                // The keyboard has the page; only the record on disk is stale.
                tracing::warn!("keyboard settings record not saved: {e}");
            }
        }
    }

    /// The support request text for the unsupported keyboard `id`: what
    /// Windows reports, whether AJAZZ's list knows it, its fingerprint, and
    /// its identity when the user had it read.
    fn describe_unsupported(&self, id: &str) -> Result<String, String> {
        let k = self.unknown.iter().find(|k| k.key() == id).ok_or("unsupported keyboard not found")?;
        let descriptors: Vec<Result<Vec<u8>, String>> =
            k.paths.iter().map(|p| self.ports.report_descriptor_at(p)).collect();
        let mut text = crate::diagnostics::keyboard_details(k, &descriptors);
        let known: Vec<Option<Vec<u8>>> = descriptors.into_iter().map(Result::ok).collect();
        let table = crate::recognition::current();
        let ajazz = table.usb(k.vid, k.pid, k.product.as_deref());
        text.push_str(&format!(
            "\nIn AJAZZ's list: {}\nFingerprint: {}\n",
            ajazz.map_or_else(|| "no".to_string(), |e| format!("yes ({})", e.name)),
            crate::catch::fingerprint(k, &known)
        ));
        if let Some(Some(identity)) = self.identities.get(id) {
            text.push_str(&crate::catch::identity_lines(identity));
        }
        if let Some(family) = k.speaks {
            text.push_str(&format!("Command family: {family}\n"));
        }
        if let Some(told) = self.told.get(id) {
            text.push_str(told);
        }
        Ok(text)
    }

    /// The vendor collections' report descriptors of an unknown keyboard,
    /// one per collection (`None`: a standard one, or not readable). From
    /// Windows; nothing is sent to the keyboard.
    fn unknown_descriptors(&mut self, k: &kb_core::UnknownKeyboard) -> Vec<Option<Vec<u8>>> {
        k.collections
            .iter()
            .zip(&k.paths)
            .map(|(&(page, _, _), path)| {
                if page < 0xFF00 {
                    return None;
                }
                read_layout(&self.ports, &mut self.layouts, path, k.release, page)
            })
            .collect()
    }

    /// The card's facts about an unknown keyboard.
    fn unsupported_info(
        &mut self,
        k: &kb_core::UnknownKeyboard,
        table: &kb_devices::recognition::Recognition,
    ) -> UnsupportedKeyboard {
        let descriptors = self.unknown_descriptors(k);
        let ajazz_name = table.usb(k.vid, k.pid, k.product.as_deref()).map(|e| e.name.clone());
        let identity = self.identities.get(&k.key()).cloned();
        let choices = match k.bus {
            kb_transport::hid::Bus::Usb => kb_devices::choices::of(k.vid, k.pid, k.product.as_deref(), |page| {
                k.collections.iter().any(|c| c.0 == page)
            }),
            _ => Vec::new(),
        };
        let maker_ajazz = identity.as_ref().and_then(|i| i.as_ref()).map(|i| i.maker.is_some());
        let ajazz = maker_ajazz.unwrap_or(ajazz_name.is_some() || crate::catch::named_ajazz(k));
        UnsupportedKeyboard {
            id: k.key(),
            name: k.name().map(str::to_string),
            firmware: kb_devices::firmware_text(k.release),
            receiver: k.receiver,
            receiver_of: k.receiver_of().map(str::to_string),
            family: k.family,
            known_kind: k.speaks.is_some(),
            tells_itself: k.speaks.is_some_and(|p| p.facts().reports_itself),
            waiting: k.waiting.map(str::to_string),
            makers_page: k.speaks.filter(|_| ajazz).and_then(|p| p.facts().makers_page).map(str::to_string),
            ajazz,
            ajazz_name,
            aa_shaped: crate::catch::aa_shaped(k, &descriptors),
            identity_failed: matches!(identity, Some(None)),
            identity: identity.flatten(),
            fingerprint: crate::catch::fingerprint(k, &descriptors),
            choices: choices.iter().filter_map(|m| KeyboardChoice::new(m, &choices)).collect(),
        }
    }

    /// The user picked `model` for the unsupported keyboard `id`: from the
    /// next look on it is that keyboard, every way of writing locked.
    fn choose(&mut self, id: &str, model: &str) -> Result<(), String> {
        let k = self.unknown.iter().find(|k| k.key() == id).ok_or("unsupported keyboard not found")?;
        self.choices.choose(k.vid, k.pid, k.product.as_deref(), model)?;
        tracing::info!(keyboard = id, model, "the user picked their keyboard");
        self.next_enumerate = Instant::now();
        self.store_choices()
    }

    fn unchoose(&mut self, model: &str) -> Result<(), String> {
        if !self.choices.forget(model) {
            return Err(format!("{model} was not picked"));
        }
        tracing::info!(model, "the pick was taken back");
        self.next_enumerate = Instant::now();
        self.store_choices()
    }

    fn store_choices(&self) -> Result<(), String> {
        match &self.config_dir {
            Some(dir) => self.choices.save(dir).map_err(|e| format!("pick not saved: {e}")),
            None => Ok(()),
        }
    }

    /// Read an unsupported "AA"-shaped keyboard's identity: its device
    /// information and nothing else, on the user's request. A keyboard
    /// whose command collection hasn't that layout is never asked.
    fn read_identity(&mut self, id: &str) -> Result<IdentityInfo, String> {
        let k = self.unknown.iter().find(|k| k.key() == id).cloned().ok_or("unsupported keyboard not found")?;
        let descriptors = self.unknown_descriptors(&k);
        let path = crate::catch::aa_command_path(&k, &descriptors).ok_or("not an \"AA\" keyboard")?.to_string();
        let result = self
            .ports
            .open_identity(&path)
            .and_then(|mut port| kb_core::aa::read_identity(&mut port).map_err(|e| e.to_string()));
        tracing::info!(keyboard = id, ok = result.is_ok(), "identity read on the user's request");
        let info = result.map(|i| crate::catch::identity_info(&i, &crate::recognition::current()));
        self.identities.insert(id.to_string(), info.as_ref().ok().cloned());
        self.next_enumerate = Instant::now();
        info
    }

    /// [`Request::AskUnsupported`]. Not while another program talks to it:
    /// each would take the other's answers for its own.
    fn ask_unsupported(&mut self, id: &str) -> Result<(), String> {
        let k = self.unknown.iter().find(|k| k.key() == id).cloned().ok_or("unsupported keyboard not found")?;
        let told = match in_the_way(self.programs, k.speaks) {
            Some(c) => Err(WriteBlock::Program(c).to_string()),
            None => self.ports.ask_kind(&k),
        };
        tracing::info!(keyboard = id, asked = told.is_ok(), "asked what it is, on its owner's request");
        self.told.insert(id.to_string(), told_line(&told, k.command_paths().count()));
        told.map(|_| ())
    }

    /// Whether `step` is locked on the keyboard on the cable: an untested
    /// model, not opened by its model file, the user's answers or the
    /// guide showing that step now (trial.rs).
    fn step_locked(&self, step: UnlockStep) -> bool {
        let Some(usb) = &self.usb else { return false };
        // What the keyboard doesn't have stays shut however well known it
        // is: a profile may still hold it (a design key by key, for lights
        // of one colour).
        if !crate::trial::offered(usb.model, usb.mode, step) {
            return true;
        }
        let tried = self.tried(usb);
        // Some steps wait for its owner on a keyboard that is otherwise
        // known.
        let waits = tried.waits(step);
        if tried.standing() != crate::trial::Standing::Untested && !waits {
            return false;
        }
        let key = crate::trial::key(&usb.model.id, self.usb_firmware);
        if !usb.protocol().facts().results_carry {
            // The guide's steps are its own there (guide.rs): none of them
            // opens the pages.
            if self.guide.stopped_by(&key).is_some() {
                return true;
            }
        } else if self.trying.as_ref().is_some_and(|(k, s)| *k == key && *s == step) {
            return false;
        }
        !tried.open().contains(&step)
    }

    /// The keyboard on the cable, for trial.rs.
    fn tried<'a>(&'a self, usb: &'a UsbKeyboard) -> crate::trial::Tried<'a> {
        crate::trial::Tried {
            model: usb.model,
            mode: usb.mode,
            firmware: self.usb_firmware,
            kept: self.trials.keyboards.get(&crate::trial::key(&usb.model.id, self.usb_firmware)),
            screen: self.usb_screen_bytes(),
        }
    }

    /// Whether every way of writing to the keyboard on the cable is locked.
    /// Where the guide opens a restore as its way out, that one alone is none:
    /// nobody has seen a step work.
    fn all_locked(&self) -> bool {
        let way_out = |step| step == UnlockStep::Restore && self.facts().is_some_and(|f| !f.results_carry);
        UnlockStep::ALL.iter().all(|&step| way_out(step) || self.step_locked(step))
    }

    /// The trial key of the keyboard on the cable.
    fn trial_key(&self) -> Option<String> {
        self.usb.as_ref().map(|u| crate::trial::key(&u.model.id, self.usb_firmware))
    }

    fn trial_try(&mut self, key: String, step: Option<UnlockStep>) -> Result<(), String> {
        match step {
            Some(step) => {
                if self.trial_key().as_deref() != Some(key.as_str()) {
                    return Err(ERR_ANOTHER_KEYBOARD.into());
                }
                tracing::info!(keyboard = %key, step = step.as_str(), "guide: step open for the session");
                // The same step again, after the cable was out: what was done
                // on it still counts.
                if !self.guide_at.as_ref().is_some_and(|g| g.key == key && g.step == step) {
                    self.guide_at = Some(GuideAt { key: key.clone(), step, saved: None, live: None });
                }
                self.trying = Some((key, step));
                if step != UnlockStep::Settings {
                    self.settings_go_back(Duration::ZERO);
                }
            }
            None => {
                self.settings_go_back(Duration::ZERO);
                self.guide_at = None;
                if self.trying.take().is_some() {
                    tracing::info!("guide: no step open");
                }
            }
        }
        self.next_enumerate = Instant::now();
        Ok(())
    }

    /// The guide has the keyboard on the cable to itself: one of its steps is
    /// open there on a family that is tried that way (guide.rs), something of
    /// it runs, or it stopped.
    fn guide_holds(&self) -> bool {
        self.guide.next_due().is_some()
            || self.guide_stopped()
            || self.trial_key().is_some_and(|key| self.guide.waits_for_kept(&key))
            || (self.trying.is_some() && self.facts().is_some_and(|f| !f.results_carry))
    }

    /// The guide stopped on the keyboard on the cable.
    fn guide_stopped(&self) -> bool {
        self.trial_key().is_some_and(|key| self.guide.stopped_by(&key).is_some())
    }

    /// Whether what the guide or a live stream left changed on a keyboard
    /// that can't be asked may be put back now: not while Keymotion pauses
    /// the way of writing one of them needs, next to a second keyboard on the
    /// cable or while another program talks to it ([`Self::may_undo`]).
    fn may_put_back(&self) -> Result<(), String> {
        self.may_undo_steps(&self.left())
    }

    /// [`Self::may_undo`] on the keyboard on the cable.
    fn may_undo_steps(&self, steps: &[UnlockStep]) -> Result<(), String> {
        let usb = self.usb.as_ref().ok_or_else(|| NO_USB.to_string())?;
        self.may_undo(usb, steps)
    }

    /// What the open driver has to put back on the keyboard.
    fn left(&self) -> Vec<UnlockStep> {
        self.command.as_ref().map(|c| c.driver.left()).unwrap_or_default()
    }

    /// [`Self::left`] as the pages name it.
    fn changed(&self) -> Vec<UnlockStep> {
        self.command.as_ref().map(|c| c.driver.changed()).unwrap_or_default()
    }

    /// [`Driver::waits_elsewhere`].
    fn waits_elsewhere(&self) -> Option<Option<u8>> {
        self.command.as_ref().and_then(|c| c.driver.waits_elsewhere())
    }

    fn something_left(&self) -> bool {
        !self.left().is_empty()
    }

    /// Open the keyboard on the cable if an earlier connection left
    /// something on it that has to be put back: the driver then does it
    /// ([`Self::driver_due`]). Nothing is sent by opening it.
    fn open_to_put_back(&mut self) {
        if self.command.is_some() || !self.may_be_written() || self.guide_holds() {
            return;
        }
        let (Some(usb), Some(dir)) = (&self.usb, &self.config_dir) else { return };
        // One that is read when it is opened says what is still to be put
        // back; nothing of it goes then ([`Driver::give_up`]).
        if self.wants_replug.is_some() && !usb.protocol().facts().read_when_opened {
            return;
        }
        if !driver::left_behind(usb.protocol(), dir, &usb.record_id, self.usb_firmware) {
            return;
        }
        if let Err(e) = self.with_open_background(|_| Ok(())) {
            tracing::info!("something has to be put back on the keyboard, and it can't be opened: {e}");
        }
    }

    /// [`Request::PutBack`]. Nothing is opened for it: what this connection
    /// didn't leave behind, the next one sees to, and where the guide stopped
    /// nothing is sent.
    fn put_back_now(&mut self) -> Result<(), String> {
        self.guide.finish(Ok(GuideAnswer::not_now()));
        if self.guide_stopped() {
            return Ok(());
        }
        self.end_live();
        if !self.command.as_mut().is_some_and(|c| c.driver.guide().is_some()) {
            return Ok(());
        }
        self.guide_undo().map(|_| ()).map_err(|end| match *end {
            Ok(stopped) => format!("stopped: {:?}", stopped.why),
            Err(e) => e,
        })
    }

    /// The guide's live keys end, always; what else it changed goes back if
    /// that may go now. If not, the answer says why, and
    /// [`Self::driver_due`] sees to it later. The light the keyboard then
    /// has.
    fn guide_undo(&mut self) -> Result<Option<GuideLight>, Box<Result<GuideAnswer, String>>> {
        let _write = self.flash.begin(FlashWrite::Settings);
        self.guide_do(|s| s.end_show())?;
        let may = self.may_put_back();
        let light = self.guide_do(|s| {
            if may.is_ok() {
                s.undo()?;
            }
            Ok(s.light())
        })?;
        match may {
            Err(why) if self.something_left() => Err(Box::new(Err(why))),
            Ok(()) | Err(_) => Ok(light),
        }
    }

    /// Whether the guide's `action` may go to the keyboard `key` now:
    /// `Ok(None)`; else the answer. `Err`: the app's usual refusals.
    fn guide_may(&self, key: &str, action: &GuideAction) -> Result<Option<GuideAnswer>, String> {
        if self.usb.is_none() {
            return Ok(Some(GuideAnswer::stopped(&Stop::UNPLUGGED)));
        }
        if self.trial_key().as_deref() != Some(key) {
            return Err(ERR_ANOTHER_KEYBOARD.into());
        }
        if !self.may_be_written() {
            return Err(WriteBlock::NoWriter.to_string());
        }
        if *action == GuideAction::OwnChange {
            // The way out of exactly this, whether the guide is open or not.
            let why = self.guide.stopped_by(key).map(|s| s.why);
            let locked = self.read_only().is_some_and(|r| matches!(r, ReadOnly::MagneticChanged(_)));
            let may = locked || matches!(why, Some(StopReason::MagneticChanged | StopReason::MagneticDiffers));
            if let Some(block) = write_block(self.wired, None, || self.program_at_usb()).filter(|_| may) {
                return Err(block.to_string());
            }
            return Ok((!may).then(GuideAnswer::not_now));
        }
        if let Some(stop) = self.guide.stopped_by(key) {
            return Ok(Some(GuideAnswer::stopped(stop)));
        }
        if *action == GuideAction::MacroGone {
            // Nothing is sent for it.
            return Ok((!self.macro_unseen()).then(GuideAnswer::not_now));
        }
        let step = action.step();
        let kind = if step == Some(UnlockStep::Live) { WriteKind::Live } else { WriteKind::Memory };
        // A macro may go off its key by another way of writing than it came.
        let takes_off = matches!(action, GuideAction::MacroBack | GuideAction::KeyAnew);
        if let Some(by) = self.paused(kind, step).filter(|_| !takes_off) {
            return Err(WriteBlock::Paused(by).to_string());
        }
        if let Some(block) = write_block(self.wired, None, || self.program_at_usb()) {
            return Err(block.to_string());
        }
        // Nothing is changed whose way back is paused.
        let back = self.way_back(action);
        if !back.is_empty() {
            self.may_undo_steps(&back)?;
        }
        if self.something_left() {
            // The step may begin with that.
            self.may_put_back()?;
        }
        // Whatever the page shows: no step for what the model files don't have.
        let offered = |step| self.usb.as_ref().is_some_and(|u| crate::trial::offered(u.model, u.mode, step));
        let showing = |step| self.trying.as_ref().is_some_and(|(k, s)| k == key && *s == step);
        let open = |step| offered(step) && (showing(step) || !self.step_locked(step));
        let asked = *action == GuideAction::Ask || self.guide.asked(key);
        let on_steps = action.on_steps();
        let shows = on_steps.is_empty() || on_steps.into_iter().any(open);
        let may = asked && self.guide.next_due().is_none() && shows;
        Ok((!may).then(GuideAnswer::not_now))
    }

    /// The ways of writing that `action`, or what undoes it, needs besides its
    /// step's.
    fn way_back(&self, action: &GuideAction) -> Vec<UnlockStep> {
        let driver = self.command.as_ref().map(|c| &c.driver);
        match action {
            GuideAction::LightDimmer
            | GuideAction::LightSteady
            | GuideAction::LightSame
            | GuideAction::LightOther
            | GuideAction::LiveShow
            | GuideAction::LiveAlone
            | GuideAction::LiveUnplug
            | GuideAction::PaintEsc => {
                let painted = driver.is_some_and(Driver::paints_again).then_some(UnlockStep::PerKey);
                [UnlockStep::Effect].into_iter().chain(painted).collect()
            }
            GuideAction::KeyChange | GuideAction::MacroPut | GuideAction::MacroBack | GuideAction::KeyAnew => {
                let plays = *action != GuideAction::KeyChange;
                let held = self.held(Layer::Base);
                driver.map_or_else(|| driver::page_down_goes_by(plays), |d| d.page_down_goes_by(plays, &held))
            }
            GuideAction::Ask
            | GuideAction::Listen
            | GuideAction::OldLight { .. }
            | GuideAction::LightBack
            | GuideAction::KeyBack
            | GuideAction::Backup
            | GuideAction::Compare
            | GuideAction::AfterReplug
            | GuideAction::PaintBack
            | GuideAction::OwnChange
            | GuideAction::ColorsOff
            | GuideAction::MacroGone => Vec::new(),
        }
    }

    /// [`Request::GuideStep`].
    fn guide_step(&mut self, key: &str, action: &GuideAction, reply: Reply<GuideAnswer>) {
        let refused = match self.guide_may(key, action) {
            Ok(None) => None,
            Ok(Some(answer)) => Some(Ok(answer)),
            Err(e) => Some(Err(e)),
        };
        if let Some(refused) = refused {
            tracing::info!(action = action.name(), ?refused, "guide: not done");
            let _ = reply.send(refused);
            return;
        }
        if *action != GuideAction::MacroGone {
            self.end_live();
        }
        let held = self.held(Layer::Base);
        let page_down = self.page_down(&held);
        let macros = || GuideAnswer { page_down, ..GuideAnswer::done() };
        // Whether "Worked" can be about it.
        let mut counts = *action != GuideAction::KeyAnew;
        // What can't go now is refused before anything is sent.
        let ready = self.guide_do(|s| {
            let hears = *action != GuideAction::Listen || s.tells_its_light();
            Ok(hears && (!action.needs_light() || s.light().is_some()))
        });
        let answer = match ready {
            Err(end) => *end,
            Ok(false) => Ok(GuideAnswer::not_now()),
            Ok(true) => {
                if let Some(run) = action.run() {
                    tracing::info!(action = action.name(), "guide: started");
                    // Another look begins: the one before has no answer.
                    self.guide.unanswered = None;
                    self.guide.kept = (run == Run::Unplug).then(|| KeptAsked {
                        key: key.to_string(),
                        lit: false,
                        out: false,
                        since: Instant::now(),
                    });
                    return self.guide.start(run, reply);
                }
                let light = |l| GuideAnswer::with_light(Some(l));
                let backup =
                    |(at, drawing)| GuideAnswer { backup: Some(at), drawing: Some(drawing), ..GuideAnswer::done() };
                let done = self.guide_do(|s| match action {
                    GuideAction::Ask => s.ask(),
                    GuideAction::OldLight { light: picked } => s.pick(picked).map(light),
                    GuideAction::LightDimmer => s.dimmer().map(light),
                    GuideAction::LightSteady => s.steady().map(light),
                    GuideAction::LightBack => s.back().map(light),
                    GuideAction::PaintEsc => s.paint_esc().map(|()| GuideAnswer::done()),
                    GuideAction::KeyChange => s.change_key(&held).map(|()| GuideAnswer::done()),
                    GuideAction::KeyBack => s.key_back().map(|()| GuideAnswer::done()),
                    GuideAction::Backup => s.backup().map(backup),
                    GuideAction::OwnChange => s.own_change().map(backup),
                    GuideAction::ColorsOff => s.colors_off().map(|()| GuideAnswer::done()),
                    GuideAction::LightSame => s.same_light().map(light),
                    GuideAction::LightOther => s.other_light().map(light),
                    GuideAction::AfterReplug => s.after_replug().map(light),
                    GuideAction::Compare => s.compare().map(|()| GuideAnswer::done()),
                    GuideAction::PaintBack => s
                        .paint_back()
                        .map(|back| GuideAnswer { esc_stays: (!back).then_some(true), ..GuideAnswer::done() }),
                    GuideAction::MacroPut => s.put_macro(&held).map(|()| macros()),
                    GuideAction::MacroBack => s.macro_back(&held).map(|first| {
                        counts = first;
                        macros()
                    }),
                    GuideAction::KeyAnew => s.key_anew(&held).map(|()| macros()),
                    GuideAction::MacroGone => s.macro_gone().map(|()| GuideAnswer::done()),
                    // They run, and were started above.
                    GuideAction::Listen | GuideAction::LiveShow | GuideAction::LiveAlone | GuideAction::LiveUnplug => {
                        Ok(GuideAnswer::not_now())
                    }
                });
                if done.is_ok() {
                    match action {
                        GuideAction::Ask => self.guide.was_asked(key),
                        GuideAction::OwnChange => {
                            self.guide.cleared_up(key);
                            self.next_enumerate = Instant::now();
                        }
                        // The pages say it is so at once.
                        GuideAction::ColorsOff
                        | GuideAction::MacroPut
                        | GuideAction::MacroBack
                        | GuideAction::KeyAnew
                        | GuideAction::MacroGone => self.next_enumerate = Instant::now(),
                        _ => {}
                    }
                    // Its own light, written as it was, read back: a save goes
                    // well on it, and what a restore needs is there.
                    let may_go_back =
                        *action == GuideAction::LightSame && self.open_driver().is_some_and(Driver::backed_up);
                    if may_go_back && self.trials.backed_up(key) {
                        self.follow_told(self.open_driver().and_then(Driver::told_firmware));
                        if let Err(e) = self.store_trials() {
                            tracing::warn!("{e}");
                        }
                    }
                    if counts {
                        self.guide_did(action);
                    } else {
                        // The pages take a macro off with one plain command,
                        // and that one wasn't enough.
                        self.step_undone(UnlockStep::Macros);
                    }
                }
                done.or_else(|end| *end)
            }
        };
        tracing::info!(action = action.name(), ?answer, "guide: answered");
        let _ = reply.send(answer);
    }

    /// `action` is done: where it changed something to look at, "Worked" can
    /// be about it ([`Self::may_have_worked`]).
    fn guide_did(&mut self, action: &GuideAction) {
        if let Some(step) = action.step().filter(|_| action.shows()) {
            self.step_done(step);
        }
    }

    /// What the app's record says Page Down does, unless it is itself.
    fn page_down(&self, held: &driver::Held) -> Option<KeyActionInfo> {
        let keys = &self.usb.as_ref()?.model.geometry.as_ref()?.keys;
        let led = keys.iter().find(|k| k.hid == PAGE_DOWN)?.led;
        held.keys.get(&led).copied().filter(|a| *a != KeyAction::Default).map(Into::into)
    }

    /// The guide's macro may still be on Page Down. Known without opening the
    /// keyboard too.
    fn macro_unseen(&self) -> bool {
        if let Some(d) = self.open_driver() {
            return d.macro_unseen();
        }
        let (Some(usb), Some(dir)) = (&self.usb, &self.config_dir) else { return false };
        driver::macro_unseen(usb.protocol(), dir, &usb.record_id, self.usb_firmware)
    }

    /// Have the driver do something of the guide's. An error of the
    /// keyboard's stops the guide; `Err` is what it is answered when nothing
    /// came of it.
    fn guide_do<T>(
        &mut self,
        f: impl FnOnce(&mut dyn Steps) -> driver::Result<T>,
    ) -> Result<T, Box<Result<GuideAnswer, String>>> {
        let (mut stop, mut not_now) = (None, false);
        let done = self.with_command(|d| {
            let Some(steps) = d.guide() else {
                return Err(driver::Error::Refused("the guide has no steps of its own on this keyboard".into()));
            };
            let r = f(steps);
            if let Some(why) = r.as_ref().err().and_then(driver::Error::stops) {
                stop = Some(Stop::of(why, &*steps));
            }
            not_now = matches!(r, Err(driver::Error::NotNow));
            r
        });
        if not_now {
            return Err(Box::new(Ok(GuideAnswer::not_now())));
        }
        let Some(mut stop) = stop else { return done.map_err(|e| Box::new(Err(e))) };
        // A write fails when the cable goes, before the next look says so.
        let path = self.command_path.clone();
        let there = self.ports.interfaces().iter().any(|i| Some(&i.path) == path.as_ref());
        if stop.why == StopReason::WriteFailed && !there {
            stop = Stop::UNPLUGGED;
        }
        tracing::warn!(why = ?stop.why, "guide: stopped; nothing more is sent until the keyboard is plugged in again");
        let answer = GuideAnswer::stopped(&stop);
        if let Some(key) = self.trial_key() {
            self.guide.stop(key, stop);
        }
        self.next_enumerate = Instant::now();
        Err(Box::new(Ok(answer)))
    }

    /// What the lights show changed: a frame as soon as the last one's turn is
    /// up ([`live_due`]), so that a colour dragged on a page keeps the rest.
    fn live_soon(&mut self) {
        self.next_live = live_due(Instant::now(), self.last_turn);
    }

    /// The next piece of what runs for the guide.
    fn run_guide(&mut self) {
        let Some((run, over)) = self.guide.piece() else { return };
        let start = Instant::now();
        let due = self.guide.next_due().unwrap_or(start);
        let piece = match run {
            Run::Listen if over => Ok(Some(None)),
            Run::Listen => self.guide_do(|s| Ok(s.listen(LISTEN_SLICE)?.map(Some))),
            Run::Alone if self.guide.is_silent() => Ok(Some(None)),
            Run::Alone if over => {
                // From here on not even a question.
                self.guide.falls_silent(ALONE_FOR);
                return;
            }
            Run::Show | Run::Alone | Run::Unplug => {
                // `false`: a light was chosen on the keyboard meanwhile.
                let shown = self.guide_do(|s| Ok(!over && s.show()?));
                match shown {
                    Ok(true) => {
                        self.guide.saw();
                        Ok(None)
                    }
                    Ok(false) => self.guide_undo().map(Some).and_then(|light| {
                        if over && run == Run::Show {
                            self.guide_do(|s| {
                                s.shown_to_the_end();
                                Ok(())
                            })?;
                        }
                        // The silence never came: there is nothing to answer.
                        if run == Run::Alone {
                            return Err(Box::new(Ok(GuideAnswer::not_now())));
                        }
                        Ok(light)
                    }),
                    Err(end) => Err(end),
                }
            }
        };
        match piece {
            Ok(None) => {
                let now = Instant::now();
                // A light keeps the pace it has outside the guide: what its
                // owner says of it is about that one.
                self.guide.goes_on(if run == Run::Listen {
                    now + LISTEN_EVERY
                } else {
                    live_turn(due, start, now, false)
                });
            }
            Ok(Some(light)) => {
                if run == Run::Show && self.guide.seen() {
                    self.guide_did(&GuideAction::LiveShow);
                }
                match (run, self.trial_key()) {
                    (Run::Alone, Some(key)) => {
                        self.guide.looked_at(&key, LightTrial::Returns);
                        self.guide.unanswered = Some(Instant::now() + KEPT_WAIT);
                    }
                    // The cable stayed in.
                    (Run::Unplug, _) => self.guide.kept = None,
                    _ => {}
                }
                self.guide.finish(Ok(GuideAnswer::with_light(light)));
            }
            Err(end) => {
                // Not when it was the cable: that is what it waits for.
                if !matches!(&*end, Ok(a) if a.why == Some(StopReason::Unplugged)) {
                    self.guide.kept = None;
                }
                self.guide.finish(*end);
            }
        }
    }

    /// The light from before the guide's silent seconds goes back even if
    /// nobody ever answers (the window was loaded anew).
    fn run_unanswered_light(&mut self) {
        if self.guide.unanswered.is_some_and(|until| Instant::now() >= until) {
            self.guide.unanswered = None;
            // Another step has closed it since.
            if !self.command.as_ref().is_some_and(|c| c.driver.live_open()) {
                return;
            }
            if let Err(end) = self.guide_undo() {
                tracing::info!(?end, "guide: the light from before is still to come back");
            }
        }
    }

    /// [`Request::GuideLightAnswer`].
    fn guide_light_answer(&mut self, key: &str, trial: LightTrial, answer: LightSeen) -> Result<GuideAnswer, String> {
        if self.usb.is_none() {
            return Ok(GuideAnswer::stopped(&Stop::UNPLUGGED));
        }
        if self.trial_key().as_deref() != Some(key) {
            return Err(ERR_ANOTHER_KEYBOARD.into());
        }
        if !self.may_be_written() {
            return Err(WriteBlock::NoWriter.to_string());
        }
        if let Some(stop) = self.guide.stopped_by(key) {
            return Ok(GuideAnswer::stopped(stop));
        }
        if !self.guide.had_a_look(key, trial) || self.guide.next_due().is_some() {
            return Ok(GuideAnswer::not_now());
        }
        (self.guide.kept, self.guide.unanswered) = (None, None);
        let answered = match answer {
            LightSeen::Yes => self.guide_do(|s| s.light_answer(trial, true)),
            LightSeen::No | LightSeen::Unsure => self.guide_do(|s| s.light_answer(trial, false)),
            LightSeen::Lit => Ok(()),
        };
        let answer = answered.and_then(|()| self.guide_undo()).map(GuideAnswer::with_light).or_else(|end| *end);
        self.next_enumerate = Instant::now();
        answer
    }

    /// [`Request::GuideStop`]. What ran is answered the same.
    fn guide_stop(&mut self, key: &str) -> Result<GuideAnswer, String> {
        (self.guide.kept, self.guide.unanswered) = (None, None);
        let answer = if self.usb.is_none() {
            // Whatever is left is put back when it is plugged in again.
            Ok(GuideAnswer::stopped(&Stop::UNPLUGGED))
        } else if let Some(stop) = self.guide.stopped_by(key) {
            Ok(GuideAnswer::stopped(stop))
        } else if self.trial_key().as_deref() != Some(key) || !self.may_be_written() {
            Ok(GuideAnswer::done())
        } else {
            self.guide_undo().map(GuideAnswer::with_light).or_else(|end| *end)
        };
        self.guide.finish(answer.clone());
        answer
    }

    /// [`Request::GuideLights`]. Nothing is sent.
    fn guide_lights(&mut self, key: &str) -> Result<Vec<crate::dto::EffectRequest>, String> {
        if self.trial_key().as_deref() != Some(key) {
            return Err(ERR_ANOTHER_KEYBOARD.into());
        }
        if !self.may_be_written() {
            return Err(WriteBlock::NoWriter.to_string());
        }
        self.guide_do(|s| Ok(s.lights())).map_err(|end| end.err().unwrap_or_default())
    }

    /// A light saved on the Lighting page that the keyboard took and answered
    /// otherwise: only its owner can say whether it is right, so the error
    /// asks. Nobody looks for a save from anywhere else: that one failed.
    fn or_ask(&mut self, by: FeatureId, r: Result<(), String>) -> Result<(), String> {
        self.asked_light = None;
        r.map_err(|e| {
            let page = matches!(by, FeatureId::LightingEffect | FeatureId::LightingPerKey);
            if !page || !self.open_driver().is_some_and(Driver::odd_light) {
                return e;
            }
            self.asked_light = self.write_step;
            format!("{ERR_ODD_LIGHT} ({e})")
        })
    }

    /// Send the answer to a write, which may count for its step
    /// ([`Self::count_write`]).
    fn reply_write<T>(&mut self, reply: Reply<T>, r: Result<T, String>) {
        self.count_write(r.is_ok());
        let _ = reply.send(r);
    }

    /// The request's write ended, `well` or not. It counts for its step when
    /// it went out to the keyboard and its owner made it on a page: nobody
    /// looks at the keyboard for what a per-app rule or an agent saves.
    fn count_write(&mut self, well: bool) {
        let Some(step) = self.write_step else { return };
        if well {
            self.keep_used(step);
        }
        if matches!(self.write_by, Some(FeatureId::ProfilesByApp | FeatureId::Agents)) {
            return;
        }
        // A light that counts by its owner's word did not read back as written.
        let lights = [UnlockStep::Effect, UnlockStep::MoreEffects, UnlockStep::PerKey, UnlockStep::Restore];
        let word = lights.contains(&step) && self.open_driver().is_some_and(Driver::by_owners_word);
        if well && !word {
            self.step_done(step);
        } else if well || self.went_out {
            self.step_failed(step);
        }
    }

    /// A save of `step` went well, whoever asked for it. Was it open without
    /// the user's answer, it stays open here ([`Trials::used`]); on the step
    /// the guide shows, the answer decides.
    ///
    /// [`Trials::used`]: crate::trial::Trials::used
    fn keep_used(&mut self, step: UnlockStep) {
        let Some(usb) = self.usb.as_ref().filter(|u| !u.model.tested() && !crate::trial::OWN.contains(&step)) else {
            return;
        };
        let key = crate::trial::key(&usb.model.id, self.usb_firmware);
        if self.trying.as_ref().is_some_and(|(k, s)| *k == key && *s == step) {
            return;
        }
        if self.trials.used(&key, &[step]) {
            if let Err(e) = self.store_trials() {
                tracing::warn!("{e}");
            }
        }
    }

    /// The keyboard tells its firmware itself: answers given on another one
    /// are gone ([`crate::trial::Trials::told`]). Whether there were any.
    fn follow_told(&mut self, told: Option<String>) -> bool {
        let (Some(told), Some(key)) = (told, self.trial_key()) else { return false };
        if !self.trials.told(&key, &told) {
            return false;
        }
        tracing::warn!(keyboard = %key, firmware = %told, "another firmware than its answers are about; asked again");
        self.written_steps.retain(|(of, _)| *of != key);
        self.next_enumerate = Instant::now();
        if let Err(e) = self.store_trials() {
            tracing::warn!("{e}");
        }
        true
    }

    /// The same for what was saved before [`Self::keep_used`] was: the app's
    /// records of this keyboard's keys and macros say when it last wrote
    /// them. Only for what owners' results open: on any other keyboard, a save
    /// was the guide's, and its answer counts. They don't say on which
    /// firmware, so they count for the first one seen: after an update of the
    /// keyboard, its keys are asked about like anybody's. Whether anything
    /// changed.
    fn bring_used(&mut self) -> bool {
        let Some(usb) = self.usb.as_ref().filter(|u| !u.model.tested() && self.usb_firmware.is_some()) else {
            return false;
        };
        let first = self.trials.used_since_ms == 0;
        if first {
            self.trials.used_since_ms = now_ms();
        }
        let since = self.trials.used_since_ms;
        let before = |at: Option<u64>| at.is_some_and(|ms| ms < since);
        let keys = self.keymaps.models.get(&usb.record_id);
        let macros = self.macros.models.get(&usb.record_id);
        let mut steps = Vec::new();
        if keys.is_some_and(|k| before(k.base.written_ms) || before(k.fn_layer.written_ms)) {
            steps.push(UnlockStep::Keymap);
        }
        if macros.is_some_and(|m| before(m.written_ms)) {
            steps.push(UnlockStep::Macros);
        }
        let key = crate::trial::key(&usb.model.id, self.usb_firmware);
        let free = self.tried(usb).free();
        steps.retain(|&s| free.contains(&s) && !self.trials.elsewhere(&key, &usb.model.id, s));
        self.trials.used(&key, &steps) || first
    }

    /// Something was written, or shown, the way `step` is about.
    fn step_done(&mut self, step: UnlockStep) {
        let Some(key) = self.trial_key() else { return };
        let at = self.guide_at.as_mut().filter(|g| g.saved != Some(Saved::Well) && g.key == key && g.step == step);
        if let Some(g) = at {
            g.saved = Some(Saved::Well);
            self.next_enumerate = Instant::now();
        }
        self.written_steps.insert((key, step));
    }

    /// What was done for `step` doesn't count any more: its owner says that it
    /// didn't come out right.
    fn step_undone(&mut self, step: UnlockStep) {
        let Some(key) = self.trial_key() else { return };
        if let Some(g) = self.guide_at.as_mut().filter(|g| g.key == key && g.step == step) {
            g.saved = None;
            self.next_enumerate = Instant::now();
        }
        self.written_steps.remove(&(key, step));
    }

    /// A save for `step` went out and ended in an error. The keyboard may
    /// have done it all the same: its owner can say so, and the results say
    /// what it followed.
    fn step_failed(&mut self, step: UnlockStep) {
        let Some(key) = self.trial_key() else { return };
        if let Some(g) = self.guide_at.as_mut().filter(|g| g.saved.is_none() && g.key == key && g.step == step) {
            g.saved = Some(Saved::WithError);
            self.next_enumerate = Instant::now();
        }
    }

    /// A live frame went out. On the guide's step about them they count once
    /// they have been there to be seen ([`LIVE_SEEN`]), without a gap.
    fn live_shown(&mut self, now: Instant) {
        let at = self.guide_at.as_mut().filter(|g| g.saved.is_none() && g.step == UnlockStep::Live);
        let Some(g) = at else { return };
        let running = g.live.filter(|(_, last)| now.duration_since(*last) <= LIVE_GAP);
        let from = running.map_or(now, |(from, _)| from);
        g.live = Some((from, now));
        if now.duration_since(from) >= LIVE_SEEN {
            self.step_done(UnlockStep::Live);
        }
    }

    /// Whether `step` can have worked on the keyboard `key`: something was
    /// written for it since the guide opened it, or, asked about after a save
    /// on a page, in this session. Answers are evidence for other owners'
    /// keyboards (proofs.toml); one given without a save says nothing.
    fn may_have_worked(&self, key: &str, step: UnlockStep) -> bool {
        match self.guide_at.as_ref().filter(|g| g.key == key && g.step == step) {
            Some(g) => g.saved.is_some(),
            None => self.written_steps.contains(&(key.to_string(), step)),
        }
    }

    /// What `step` changed is not back yet. On Shinetek's keyboards a painted
    /// key goes with the light that is put back, and only that is named.
    fn step_left(&self, step: UnlockStep) -> bool {
        let left = self.left();
        left.contains(&step) || (step == UnlockStep::PerKey && left.contains(&UnlockStep::Effect))
    }

    fn trial_answer(&mut self, key: &str, step: UnlockStep, answer: crate::trial::StepAnswer) -> Result<(), String> {
        use crate::trial::{FailedHow, StepAnswer};
        let worked = answer == StepAnswer::Worked;
        // Choosing an effect or a color changes nothing on the keyboard by
        // itself (some makers' programs save on the click): "nothing
        // happened" says nothing about the keyboard then.
        let only_chosen = answer == StepAnswer::Failed(FailedHow::Nothing)
            && matches!(step, UnlockStep::Effect | UnlockStep::PerKey | UnlockStep::MoreEffects);
        // Its own settings can't have worked before the guide tried them.
        if step == UnlockStep::Settings && worked {
            let kept = self.trials.keyboards.get(key);
            let aside = kept.is_some_and(|t| t.settings_before.is_some() || t.unlocked.contains(&step));
            if !aside && self.settings_tried.as_ref().is_none_or(|(k, _)| k != key) {
                return Err("the guide has not tried this keyboard's own settings yet".into());
            }
        } else if worked && self.trial_key().as_deref() == Some(key) && self.step_left(step) {
            tracing::info!(keyboard = %key, step = step.as_str(), "guide: answer refused, what it changed is not back");
            return Err(format!("what this step changed is not back yet: {}", step.as_str()));
        } else if (worked || only_chosen) && !self.may_have_worked(key, step) {
            let answer = answer.label();
            tracing::info!(keyboard = %key, step = step.as_str(), %answer, "guide: answer refused, nothing was written");
            return Err(format!("nothing was saved on this step yet: {}", step.as_str()));
        }
        self.trials.answer(key, step, answer, now_ms());
        if self.trial_key().as_deref() == Some(key) {
            self.follow_told(self.open_driver().and_then(Driver::told_firmware));
            if step == UnlockStep::Screen {
                self.trials.screen_was(key, self.usb_screen_bytes());
            }
        }
        if step == UnlockStep::Settings {
            if let Some(b) = self.trials.keyboards.get_mut(key).and_then(|t| t.settings_before.as_mut()) {
                b.answered = true;
            }
            self.settings_go_back(Duration::ZERO);
        }
        let after_error = |g: &GuideAt| g.key == key && g.step == step && g.saved == Some(Saved::WithError);
        let answer = match worked && self.guide_at.as_ref().is_some_and(after_error) {
            true => "worked-after-error".to_string(),
            false => answer.label(),
        };
        tracing::info!(keyboard = %key, step = step.as_str(), %answer, "guide: step answered");
        let of = Some(step.of_feature());
        if let Some(feature) = kb_features::REGISTRY.iter().find(|s| s.guide_step == of).map(|s| s.id) {
            let value = format!("{}:{}:{answer}", key.replace('@', "/"), step.as_str());
            crate::usage::record(|t| t.note_guide_step(feature, &value));
        }
        self.next_enumerate = Instant::now();
        self.store_trials()
    }

    fn store_trials(&self) -> Result<(), String> {
        match &self.config_dir {
            Some(dir) => self.trials.save(dir).map_err(|e| format!("answers not saved: {e}")),
            None => Ok(()),
        }
    }

    /// Writes go through the 2.4 GHz receiver: no keyboard on the cable, and
    /// a receiver the app asks.
    fn over_receiver(&self) -> bool {
        self.command_path.is_none() && self.receiver.is_some()
    }

    /// The keyboard behind the receiver comes before one on the cable that
    /// nobody has tried: it answers, it is the model we take it for (other
    /// brands' receivers have the same ids), and the user hasn't started
    /// the test of the one on the cable.
    fn receiver_first(&self) -> bool {
        let answers = self
            .radio
            .zip(self.receiver.as_ref())
            .is_some_and(|((model, mode), link)| link.answering() && link.identity_is(cable_ids(model, mode)));
        answers && !self.testing()
    }

    /// The test of the untried keyboard on the cable is under way: a step is
    /// open, or one worked before.
    fn testing(&self) -> bool {
        let Some(key) = self.trial_key().filter(|_| self.usb.as_ref().is_some_and(|k| !k.model.tested())) else {
            return false;
        };
        self.trying.as_ref().is_some_and(|(k, _)| *k == key)
            || self.trials.keyboards.get(&key).is_some_and(|t| !t.unlocked.is_empty())
    }

    /// The firmware the keyboard behind the receiver reported, while it
    /// answers.
    fn radio_firmware(&self) -> Option<u16> {
        self.receiver.as_ref().filter(|l| l.answering()).and_then(|l| l.identity).map(|id| id.firmware)
    }

    /// The clock syncs through the receiver: no keyboard on the cable, the
    /// registry offers the clock there and the keyboard answers.
    fn receiver_clock(&self) -> bool {
        self.command_path.is_none()
            && self.receiver.as_ref().is_some_and(crate::receiver::Link::answering)
            && kb_features::offered_on(FeatureId::Clock, ConnectionKind::Dongle)
    }

    /// Open the link to the keyboard behind the 2.4 GHz receiver, keep it,
    /// or let it go. The app asks only one receiver whose keyboard is not
    /// on the cable: with the keyboard on USB nothing would answer, and
    /// with two receivers which one answered would be unknown.
    fn keep_receiver(
        &mut self,
        detected: &[kb_core::DetectedKeyboard],
        interfaces: &[kb_transport::hid::HidInterface],
    ) {
        let dongle = detected.iter().find(|k| k.connection == ConnectionKind::Dongle && k.command.is_some());
        let on_cable = dongle
            .is_some_and(|d| detected.iter().any(|k| k.connection == ConnectionKind::Usb && k.model.id == d.model.id));
        let Some(d) = dongle.filter(|d| d.units() == 1 && !on_cable) else {
            if self.receiver.take().is_some() {
                tracing::info!(on_cable, "2.4 GHz receiver no longer asked");
            }
            self.radio = None;
            return;
        };
        self.radio = Some((d.model, d.mode));
        let path = d.command.as_ref().map(|c| c.path.clone()).unwrap_or_default();
        let same = self.receiver.as_ref().is_some_and(|l| l.path == path);
        if same && self.receiver.as_ref().is_some_and(|l| !l.broken()) {
            return;
        }
        match self.ports.open_receiver(&path) {
            Ok(port) => {
                // The same receiver's `FFFF` collection: its notice says the
                // keyboard joined the radio.
                let notices = interfaces
                    .iter()
                    .find(|i| {
                        i.bus == kb_transport::hid::Bus::Usb
                            && (i.vid, i.pid) == (d.mode.vid, d.mode.pid)
                            && i.usage_page == 0xFFFF
                            && i.product == d.product
                    })
                    .and_then(|i| {
                        self.ports
                            .open_receiver_notices(&i.path)
                            .map_err(|e| tracing::debug!("receiver notices not opened: {e}"))
                            .ok()
                    });
                match self.receiver.as_mut().filter(|_| same) {
                    // Opened again after a failure: what the link knows and
                    // its pace stay.
                    Some(link) => link.reopen(port, notices),
                    None => {
                        tracing::info!(notices = notices.is_some(), "2.4 GHz receiver opened");
                        self.receiver = Some(crate::receiver::Link::new(path, port, notices));
                    }
                }
            }
            Err(e) => {
                tracing::debug!("2.4 GHz receiver not opened: {e}");
                if !same {
                    self.receiver = None;
                }
            }
        }
    }

    /// Ask the keyboard behind the receiver what is due (receiver.rs), not
    /// while another program talks to it. A change goes to the UI with the
    /// next look for keyboards (at once); a battery reading is kept for the
    /// cable; a keyboard that just joined gets its clock set when due.
    fn run_receiver_due(&mut self, now: Instant) {
        let programs = self.programs;
        let Some(link) = self.receiver.as_mut() else { return };
        let was = link.answering();
        if !link.poll(now, now_ms(), &mut || in_the_way(programs, None).is_some()) {
            return;
        }
        let (answering, battery) = (link.answering(), link.battery.clone());
        if let (Some(b), Some((model, _))) = (battery, self.radio) {
            self.remember_battery(&model.id, &b);
        }
        if answering && !was && self.receiver_clock() && self.clock_sync_due() && self.clock_due.is_none() {
            tracing::debug!("keyboard joined the radio; clock sync due");
            self.clock_due = Some((Instant::now() + CLOCK_SETTLE, CLOCK_ATTEMPTS));
        }
        self.next_enumerate = Instant::now();
    }

    /// Why a write through the receiver may not go now: a pause in
    /// Keymotion's signed document, another program on the keyboard (not
    /// for the clock), or a firmware nobody tested over the receiver that
    /// the user has not said yes to this session.
    fn receiver_block(&self, kind: WriteKind, by: FeatureId, model: &Model, mode: &ModeSpec) -> Option<WriteBlock> {
        let release = self.radio_firmware();
        let firmware = release.map(kb_devices::firmware_text).unwrap_or_default();
        if crate::remote::paused(by, &model.id, &firmware) {
            return Some(WriteBlock::Paused(by));
        }
        // Another program on the keyboard blocks the clock here too: the
        // receiver's own reads wait for it as well.
        if let Some(c) = in_the_way(self.programs, Some(model.protocol_of(mode))) {
            return Some(WriteBlock::Program(c));
        }
        let check = release.map(|release| FirmwareCheck {
            release,
            verified: mode.firmware_verified(release),
            confirmed: self.firmware_confirmed.is_some_and(|(m, r)| m == model.id && r == release),
        });
        write_gate(kind, 1, check, || None)
    }

    /// Write `req` (the clock or an effect) through the receiver, for `by`,
    /// which the registry must offer there.
    fn receiver_write(&mut self, by: FeatureId, kind: WriteKind, req: RxRequest) -> Result<(), String> {
        if !kb_features::offered_on(by, ConnectionKind::Dongle) {
            return Err(crate::receiver::ERR_NOT_OFFERED.into());
        }
        let (model, mode) = self.radio.ok_or_else(|| NO_USB.to_string())?;
        // The model file names what was verified over its receiver: the
        // registry offering a feature there is not enough for a model whose
        // receiver nobody tried it on.
        if !mode.verified_features.iter().any(|v| v == by.as_str()) {
            return Err(crate::receiver::ERR_NOT_OFFERED.into());
        }
        if self.radio_firmware().is_none() {
            // Not asked yet, silent, or it named no keyboard.
            return Err(if self.receiver.as_ref().is_some_and(crate::receiver::Link::answering) {
                crate::receiver::ERR_OTHER_KEYBOARD
            } else {
                crate::receiver::ERR_SILENT
            }
            .into());
        }
        if let Some(block) = self.receiver_block(kind, by, model, mode) {
            note_block(&self.app, kind, Some(by), &block, 1);
            return Err(block.to_string());
        }
        let expect = cable_ids(model, mode);
        let link = self.receiver.as_mut().ok_or_else(|| NO_USB.to_string())?;
        let r = link.write(req, expect, &mut self.receiver_budget, now_ms() / 86_400_000);
        crate::usage::record(|t| t.note_write(if r.is_ok() { "rx:done" } else { "rx:cut" }));
        self.next_enumerate = Instant::now();
        r
    }

    /// Keep a battery reading for when the keyboard is on the cable. Written
    /// to disk when the level changes or every half hour.
    fn remember_battery(&mut self, model_id: &str, b: &Battery) {
        let write = self
            .last_battery
            .get(model_id)
            .is_none_or(|old| old.percent != b.percent || b.read_at_ms.saturating_sub(old.read_at_ms) >= 30 * 60_000);
        self.last_battery.insert(model_id.to_string(), b.clone());
        if let (true, Some(dir)) = (write, &self.config_dir) {
            if let Err(e) = settings::save_batteries(dir, &self.last_battery) {
                tracing::warn!("battery reading not saved: {e}");
            }
        }
    }
}

/// Windows' events about the paired Bluetooth devices.
#[cfg(windows)]
type BleWatch = kb_transport::ble::PairedWatch;
#[cfg(not(windows))]
type BleWatch = ();

#[cfg(windows)]
fn peer_of(d: kb_transport::ble::BleDevice) -> BlePeer {
    BlePeer { address_text: d.address_string(), name: d.name, address: d.address, connected: d.connected }
}

/// Follow the paired Bluetooth devices by Windows' events (Konu 5b.1: the
/// "connected" property, no polling): each change reaches the actor as
/// [`Request::BlePeers`]. `None` when it cannot start: then they are
/// scanned every [`BLE_RESCAN`] as before.
#[cfg(windows)]
fn watch_ble(tx: mpsc::Sender<Request>) -> Option<BleWatch> {
    let tx = Mutex::new(tx);
    match kb_transport::ble::PairedWatch::start(move |list| {
        let peers = list.into_iter().map(peer_of).collect();
        if let Ok(tx) = tx.lock() {
            let _ = tx.send(Request::BlePeers(peers));
        }
    }) {
        Ok(w) => Some(w),
        Err(e) => {
            tracing::warn!("Bluetooth events unavailable, scanning instead: {e}");
            None
        }
    }
}

#[cfg(not(windows))]
fn watch_ble(_tx: mpsc::Sender<Request>) -> Option<BleWatch> {
    None
}

#[cfg(windows)]
fn ble_watch_running(w: &BleWatch) -> bool {
    w.running()
}

#[cfg(not(windows))]
fn ble_watch_running(_w: &BleWatch) -> bool {
    false
}

#[cfg(windows)]
fn scan_ble() -> Vec<BlePeer> {
    match kb_transport::ble::paired_devices() {
        Ok(list) => list.into_iter().map(peer_of).collect(),
        Err(e) => {
            tracing::warn!("BLE scan failed: {e}");
            Vec::new()
        }
    }
}

#[cfg(not(windows))]
fn scan_ble() -> Vec<BlePeer> {
    Vec::new()
}

#[cfg(windows)]
fn read_battery(address: u64) -> Option<Battery> {
    match kb_transport::ble::read_battery(address) {
        Ok(percent) => Some(Battery {
            percent,
            read_at_ms: SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or_default(),
        }),
        Err(e) => {
            tracing::warn!("battery read failed: {e}");
            None
        }
    }
}

#[cfg(not(windows))]
fn read_battery(_address: u64) -> Option<Battery> {
    let _ = (SystemTime::now(), UNIX_EPOCH);
    None
}

#[cfg(test)]
mod guided_tests;

#[cfg(test)]
mod tests {
    #[test]
    fn a_key_held_in_most_samples_counts_as_stuck() {
        use super::stuck_keys;
        use kb_winsys::held::Modifier::{LeftCtrl, LeftShift, RightCtrl};
        assert_eq!(stuck_keys(&[vec![], vec![], vec![], vec![], vec![]]), None);
        // Pressed once, as when the user clicked Save with Ctrl down a moment.
        assert_eq!(stuck_keys(&[vec![LeftCtrl], vec![LeftCtrl], vec![], vec![], vec![]]), None);
        // A macro pressing and releasing Ctrl: held most of the time.
        assert_eq!(
            stuck_keys(&[vec![LeftCtrl], vec![], vec![LeftCtrl], vec![LeftCtrl], vec![]]).as_deref(),
            Some("Ctrl")
        );
        // Left and right are one name; two keys are both named.
        let both = vec![LeftCtrl, RightCtrl, LeftShift];
        assert_eq!(stuck_keys(&[both.clone(), both.clone(), both]).as_deref(), Some("Ctrl, Shift"));
        assert_eq!(stuck_keys(&[]), None);
    }

    #[test]
    fn a_light_ends_by_hand_when_it_is_off_stopped_or_only_tried() {
        // It is on and comes and goes: by itself.
        let mut by = ByHand::default();
        for shows in [false, true, false, true] {
            assert!(!by.ended(true, false, shows));
        }
        // Turned off or stopped: then, and once more when its last blink goes.
        assert!(by.ended(false, false, true));
        assert!(!by.ended(false, false, true));
        assert!(by.ended(false, false, false));
        assert!(!by.ended(false, false, false));
        // Only tried, with the feature off and with it on.
        for on in [false, true] {
            assert!(!by.ended(on, true, true));
            assert!(by.ended(on, false, false), "on {on}");
            assert!(!by.ended(on, false, false));
        }
        // A try over which the game's own light follows: that one goes on.
        assert!(!by.ended(true, true, true) && !by.ended(true, false, true) && !by.ended(true, false, false));
    }

    #[test]
    fn a_write_within_another_ends_nothing() {
        let flash = FlashState::new(Ui(None));
        let outer = flash.begin(FlashWrite::Settings);
        drop(flash.begin(FlashWrite::Settings));
        assert_eq!(flash.current(), Some(FlashWrite::Settings));
        drop(outer);
        assert_eq!(flash.current(), None);
        drop(flash.begin(FlashWrite::Screen));
        assert_eq!(flash.current(), None);
    }

    #[test]
    fn only_ff13_saves_wait_after_a_live_stream() {
        use kb_devices::Protocol;
        assert!(Protocol::SonixFf13.facts().rest_after_live.is_some());
        assert_eq!(Protocol::AjazzAa.facts().rest_after_live, None);
    }

    #[test]
    fn every_light_layer_belongs_to_a_live_feature() {
        use kb_features::{spec_of, Write};
        use LightLayer::*;
        for layer in [Profile, Gauges, Music, Game, Timer, Agent, Alerts, Reminders, Nudges] {
            assert!(
                spec_of(layer.feature()).writes.contains(&Write::Live),
                "{layer:?}: its feature writes live frames"
            );
        }
    }

    use super::*;

    /// In the order the lights come in.
    fn compose(live: Option<&LiveFrame>, l: &Layers) -> Option<Vec<LitKey>> {
        super::compose(live, l, &LightOrder::default())
    }

    /// The user's order (1.4.2): what is below a light of the whole keyboard
    /// waits, whatever it is.
    #[test]
    fn the_order_the_user_chose_is_the_one_drawn() {
        use LightLayer::{Music, Nudges};
        let l = Layers {
            music: Some(frame(&[(1, 10), (2, 10)], 1.0)),
            gauges: Some(frame(&[(1, 20), (2, 20)], 1.0)),
            nudges: Some(frame(&[(2, 99)], 1.0)),
            ..Layers::default()
        };
        assert_eq!(compose(None, &l), Some(vec![(1, [10; 3], 1.0), (2, [99; 3], 1.0)]));
        let music_first = LightOrder::of(&[Music, Nudges]);
        assert_eq!(super::compose(None, &l, &music_first), Some(vec![(1, [10; 3], 1.0), (2, [10; 3], 1.0)]));
        let mut gauges_first = LightLayer::DEFAULT_ORDER.to_vec();
        gauges_first.swap(6, 7);
        let gauges_first = LightOrder::of(&gauges_first);
        assert_eq!(super::compose(None, &l, &gauges_first), Some(vec![(1, [20; 3], 1.0), (2, [99; 3], 1.0)]));
    }

    fn frame(keys: &[(u8, u8)], level: f32) -> LiveFrame {
        LiveFrame { colors: keys.iter().map(|&(l, v)| (l, [v, v, v])).collect(), level }
    }

    #[test]
    fn the_timer_hides_the_gauges_and_alerts_go_on_top() {
        let gauges = frame(&[(1, 10), (2, 10), (3, 10)], 0.5);
        let timer = frame(&[(1, 20), (2, 20), (3, 20)], 0.8);
        let alerts = frame(&[(2, 99), (9, 99)], 1.0);
        let only_gauges = Layers { gauges: Some(gauges.clone()), ..Layers::default() };
        assert_eq!(compose(None, &only_gauges), Some(vec![(1, [10; 3], 0.5), (2, [10; 3], 0.5), (3, [10; 3], 0.5)]));
        let all = Layers {
            profile: None,
            gauges: Some(gauges),
            music: None,
            game: None,
            timer: Some(timer),
            agent: None,
            alerts: Some(alerts.clone()),
            reminders: Some(frame(&[(9, 7)], 1.0)),
            nudges: Some(frame(&[(3, 50)], 1.0)),
        };
        // A reminder's wave goes over everything; a meeting's key over the alerts.
        assert_eq!(
            compose(None, &all),
            Some(vec![(1, [20; 3], 0.8), (2, [99; 3], 1.0), (3, [50; 3], 1.0), (9, [7; 3], 1.0)])
        );
        // Alerts alone light only their keys.
        let only_alerts = Layers { alerts: Some(alerts), ..Layers::default() };
        assert_eq!(compose(None, &only_alerts), Some(vec![(2, [99; 3], 1.0), (9, [99; 3], 1.0)]));
        assert_eq!(compose(None, &Layers::default()), None);
    }

    #[test]
    fn a_game_hides_the_gauges_and_the_profile_lies_under_everything() {
        let profile = frame(&[(1, 5), (2, 5)], 1.0);
        let gauges = frame(&[(1, 10), (2, 10)], 0.5);
        let game = frame(&[(1, 30), (2, 30)], 1.0);
        let mic = frame(&[(2, 99)], 1.0);
        let only_profile = Layers { profile: Some(profile.clone()), ..Layers::default() };
        assert_eq!(compose(None, &only_profile), Some(vec![(1, [5; 3], 1.0), (2, [5; 3], 1.0)]));
        let gauges_over_profile =
            Layers { profile: Some(profile.clone()), gauges: Some(gauges.clone()), ..Layers::default() };
        assert_eq!(compose(None, &gauges_over_profile), Some(vec![(1, [10; 3], 0.5), (2, [10; 3], 0.5)]));
        let in_game = Layers {
            profile: Some(profile),
            gauges: Some(gauges),
            game: Some(game),
            alerts: Some(mic),
            ..Layers::default()
        };
        // The muted microphone stays on top of the game.
        assert_eq!(compose(None, &in_game), Some(vec![(1, [30; 3], 1.0), (2, [99; 3], 1.0)]));
    }

    #[test]
    fn several_keyboards_refuse_before_anything_else() {
        let untested = Some(FirmwareCheck { release: 0x0107, verified: false, confirmed: false });
        let scanned = std::cell::Cell::new(false);
        let scan = || {
            scanned.set(true);
            Some(Conflict::SignalRgb)
        };
        assert_eq!(write_block(2, untested, scan), Some(WriteBlock::SeveralKeyboards));
        assert!(!scanned.get(), "no process scan when the answer is already no");
        assert_eq!(WriteBlock::SeveralKeyboards.to_string(), "more than one keyboard on the USB cable");
        assert_eq!(write_block(1, None, || None), None);
        assert_eq!(write_block(0, None, || None), None, "no keyboard: the write fails on its own");
    }

    #[test]
    fn a_program_on_the_channel_refuses_writes() {
        let tested = Some(FirmwareCheck { release: 0x0106, verified: true, confirmed: false });
        let block = write_block(1, tested, || Some(Conflict::AjazzDriver));
        assert_eq!(block, Some(WriteBlock::Program(Conflict::AjazzDriver)));
        assert_eq!(block.unwrap().to_string(), "another program is using the keyboard (ajazz-driver)");
    }

    #[test]
    fn a_support_request_says_which_of_two_like_keyboards_was_asked() {
        let said = Ok("status (0E): battery 80 %\n  AA55\n".to_string());
        let one = "Asked with the user's go-ahead, questions only: status (0E): battery 80 %\n  AA55\n";
        assert_eq!(told_line(&said, 1), one);
        assert!(
            told_line(&said, 2).contains("only: 2 keyboards like this are connected, this is the first of them: st")
        );
        assert_eq!(told_line(&Err("keyboard disconnected".into()), 2), "Not asked what it is: keyboard disconnected\n");
    }

    #[test]
    fn untested_firmware_needs_the_users_go_ahead() {
        let check = |verified, confirmed| Some(FirmwareCheck { release: 0x0107, verified, confirmed });
        let block = write_block(1, check(false, false), || None);
        assert_eq!(block, Some(WriteBlock::UnverifiedFirmware("1.07".into())));
        assert_eq!(block.unwrap().to_string(), "untested keyboard firmware 1.07");
        assert_eq!(write_block(1, check(false, true), || None), None, "confirmed this session");
        assert_eq!(write_block(1, check(true, false), || None), None, "tested");
        // A program on the channel is reported first: asking about the
        // firmware would not help while it runs.
        assert_eq!(
            write_block(1, check(false, false), || Some(Conflict::OpenRgb)),
            Some(WriteBlock::Program(Conflict::OpenRgb))
        );
    }

    #[test]
    fn on_untested_firmware_the_clock_waits_and_live_frames_do_not() {
        let untested = Some(FirmwareCheck { release: 0x0107, verified: false, confirmed: false });
        let asked = Some(WriteBlock::UnverifiedFirmware("1.07".into()));
        // The clock sync (on connect or "Sync now") waits for the same
        // go-ahead a save does; live frames (RAM only) go on.
        assert_eq!(write_gate(WriteKind::Memory, 1, untested, || None), asked);
        assert_eq!(write_gate(WriteKind::Clock, 1, untested, || None), asked);
        assert_eq!(write_gate(WriteKind::Live, 1, untested, || None), None);
        let clock = write_gate(WriteKind::Clock, 1, untested, || None).map(|b| b.to_string());
        assert_eq!(clock.as_deref(), Some("untested keyboard firmware 1.07"), "the UI asks on this text");

        // A yes this session, or a tested version: everything goes.
        let confirmed = Some(FirmwareCheck { release: 0x0107, verified: false, confirmed: true });
        let tested = Some(FirmwareCheck { release: 0x0106, verified: true, confirmed: false });
        for kind in [WriteKind::Memory, WriteKind::Clock, WriteKind::Live] {
            assert_eq!(write_gate(kind, 1, confirmed, || None), None, "{kind:?} confirmed");
            assert_eq!(write_gate(kind, 1, tested, || None), None, "{kind:?} tested");
            assert_eq!(write_gate(kind, 1, None, || None), None, "{kind:?} version unknown");
        }

        // Only saves stop for several keyboards or another program; the
        // clock never looked for those, and it does not list programs.
        assert_eq!(write_gate(WriteKind::Memory, 2, tested, || None), Some(WriteBlock::SeveralKeyboards));
        assert_eq!(write_gate(WriteKind::Clock, 2, tested, || panic!("programs listed")), None);
        assert_eq!(write_gate(WriteKind::Live, 2, untested, || panic!("programs listed")), None);
    }

    #[test]
    fn a_new_layer_frame_waits_for_the_last_ones_turn() {
        let now = Instant::now();
        // Nothing sent lately: at once.
        assert_eq!(live_due(now, None), now);
        assert_eq!(live_due(now, Some(now - LIVE_EVERY)), now);
        // The resend went out 10 ms ago: the new frame takes the next turn,
        // not a second slot in the same 50 ms.
        let sent = now - Duration::from_millis(10);
        assert_eq!(live_due(now, Some(live_turn(sent, sent, sent, false))), sent + LIVE_EVERY);
    }

    #[test]
    fn a_frames_time_on_the_cable_does_not_slow_the_stream() {
        let start = Instant::now();
        let ms = Duration::from_millis;
        // 26 ms on the cable: the next one still goes 50 ms after this began.
        assert_eq!(live_turn(start, start, start + ms(26), false), start + LIVE_EVERY);
        // Slower than a turn: the keyboard gets a short rest.
        assert_eq!(live_turn(start, start, start + ms(80), false), start + ms(80) + LIVE_REST);
        // Close to a turn: no less rest than that either.
        assert_eq!(live_turn(start, start, start + ms(45), false), start + ms(45) + LIVE_REST);
        // Refused: a whole turn without a packet.
        assert_eq!(live_turn(start, start, start + ms(26), true), start + ms(26) + LIVE_EVERY);
    }

    #[test]
    fn late_wakes_do_not_add_up_and_missed_turns_are_dropped() {
        let due = Instant::now();
        let ms = Duration::from_millis;
        assert_eq!(next_turn(due, due + ms(15), ms(50)), due + ms(50), "woken late: the beat stays");
        assert_eq!(next_turn(due + ms(20), due, ms(50)), due + ms(20), "woken early: the turn stays");
        assert_eq!(next_turn(due, due + ms(500), ms(50)), due + ms(550), "no burst after a pause");
    }

    #[test]
    fn a_beat_takes_the_pass_off_the_sleep() {
        let ms = Duration::from_millis;
        let t = Instant::now();
        let mut beat = Beat { every: ms(50), due: t };
        // 12 ms of work, then 50 ms after the pass began.
        assert_eq!(beat.sleep_at(t, t + ms(12), ms(50)), ms(38));
        // Woken 15 ms late: the next one is not later for it.
        assert_eq!(beat.sleep_at(t + ms(65), t + ms(77), ms(50)), ms(23));
        // Woken early by a message: the turn stays.
        assert_eq!(beat.sleep_at(t + ms(80), t + ms(82), ms(50)), ms(18));
        // A pass longer than its turn still sleeps a little.
        assert_eq!(beat.sleep_at(t + ms(100), t + ms(190), ms(50)), BEAT_REST);
        // Nothing to show: the loop's own wait, and no burst afterwards.
        assert_eq!(beat.sleep_at(t + ms(200), t + ms(201), ms(5_000)), ms(5_000));
        assert_eq!(beat.sleep_at(t + ms(5_200), t + ms(5_210), ms(50)), ms(40));
    }

    #[test]
    fn a_clock_sync_due_while_quiet_lets_the_loop_sleep() {
        let now = Instant::now();
        let enumerate = now + Duration::from_secs(5);
        // Overdue by the time the loop looks.
        let due = Some(now);
        assert_eq!(wake_at(enumerate, None, due, Quiet::Off), now);
        assert_eq!(wake_at(enumerate, None, due, Quiet::All), enumerate, "no busy loop while quiet");
        assert_eq!(wake_at(enumerate, None, due, Quiet::ButReminders), enumerate);
        // Frames still go on time.
        let frame = now + Duration::from_millis(50);
        assert_eq!(wake_at(enumerate, Some(frame), due, Quiet::ButReminders), frame);
        assert_eq!(wake_at(enumerate, None, None, Quiet::Off), enumerate);
    }

    #[test]
    fn the_users_try_shows_while_a_game_wants_quiet() {
        let layers = Layers {
            gauges: Some(frame(&[(1, 10)], 1.0)),
            game: Some(frame(&[(1, 30), (2, 30)], 1.0)),
            reminders: Some(frame(&[(2, 7)], 1.0)),
            ..Layers::default()
        };
        // The game's own lights wait; the meeting's key goes through.
        assert_eq!(
            compose(None, &quiet_layers(&layers, Quiet::ButReminders, false, false)),
            Some(vec![(2, [7; 3], 1.0)])
        );
        assert_eq!(compose(None, &quiet_layers(&layers, Quiet::All, false, false)), None);
        // "Try on the keyboard" shows, under the meeting's key.
        assert_eq!(
            compose(None, &quiet_layers(&layers, Quiet::ButReminders, true, false)),
            Some(vec![(1, [30; 3], 1.0), (2, [7; 3], 1.0)])
        );
        assert_eq!(
            compose(None, &quiet_layers(&layers, Quiet::All, true, false)),
            Some(vec![(1, [30; 3], 1.0), (2, [30; 3], 1.0)])
        );
    }

    #[test]
    fn the_lighting_preview_goes_over_every_layer() {
        let live = frame(&[(5, 50)], 1.0);
        let timer = frame(&[(1, 20)], 0.8);
        let alerts = frame(&[(2, 99)], 1.0);
        let layers = Layers { timer: Some(timer), alerts: Some(alerts), ..Layers::default() };
        assert_eq!(compose(Some(&live), &layers), Some(vec![(5, [50; 3], 1.0)]));
    }

    #[test]
    fn music_lies_between_the_gauges_and_the_game() {
        let with = |l: &Layers| compose(None, l);
        let playing = Layers {
            profile: Some(frame(&[(1, 5), (2, 5)], 1.0)),
            gauges: Some(frame(&[(1, 10), (2, 10)], 0.5)),
            music: Some(frame(&[(1, 40), (2, 40)], 0.8)),
            alerts: Some(frame(&[(2, 99)], 1.0)),
            ..Layers::default()
        };
        // Over the gauges and the profile; the volume bar over the music.
        assert_eq!(with(&playing), Some(vec![(1, [40; 3], 0.8), (2, [99; 3], 1.0)]));
        // The game's lights and the focus timer cover it.
        let in_game = Layers { game: Some(frame(&[(1, 30), (2, 30)], 1.0)), ..playing.clone() };
        assert_eq!(with(&in_game), Some(vec![(1, [30; 3], 1.0), (2, [99; 3], 1.0)]));
        let timer = Layers { timer: Some(frame(&[(1, 20), (2, 20)], 0.8)), ..playing.clone() };
        assert_eq!(with(&timer), Some(vec![(1, [20; 3], 0.8), (2, [99; 3], 1.0)]));
        // A reminder's wave goes over it too.
        let wave = Layers { nudges: Some(frame(&[(1, 77)], 1.0)), ..playing.clone() };
        assert_eq!(with(&wave), Some(vec![(1, [77; 3], 1.0), (2, [99; 3], 1.0)]));
        // When the music stops, the gauges show again.
        let stopped = Layers { music: None, alerts: None, ..playing.clone() };
        assert_eq!(with(&stopped), Some(vec![(1, [10; 3], 0.5), (2, [10; 3], 0.5)]));
        // Alone, it is the whole frame.
        let alone = Layers { music: playing.music.clone(), ..Layers::default() };
        assert!(alone.any());
        assert_eq!(with(&alone), Some(vec![(1, [40; 3], 0.8), (2, [40; 3], 0.8)]));
    }

    #[test]
    fn a_game_that_wants_quiet_hides_the_music() {
        let mut layers = Layers::default();
        *layers.slot(LightLayer::Music) = Some(frame(&[(1, 40)], 1.0));
        assert_eq!(compose(None, &layers), Some(vec![(1, [40; 3], 1.0)]));
        assert_eq!(compose(None, &quiet_layers(&layers, Quiet::All, false, false)), None);
        assert_eq!(compose(None, &quiet_layers(&layers, Quiet::ButReminders, false, false)), None);
        // The user's try of the game's lights is not the music.
        assert_eq!(compose(None, &quiet_layers(&layers, Quiet::All, true, false)), None);
    }

    #[test]
    fn the_agents_lie_over_every_base_and_under_the_alerts() {
        let agent_all = frame(&[(1, 60), (2, 60), (3, 60)], 1.0);
        let agent_some = frame(&[(3, 60)], 1.0);
        // Over each base layer alone: the whole keyboard, or only its keys.
        for base in [LightLayer::Profile, LightLayer::Gauges, LightLayer::Music, LightLayer::Game, LightLayer::Timer] {
            let mut layers = Layers::default();
            *layers.slot(base) = Some(frame(&[(1, 10), (2, 10), (3, 10)], 0.5));
            *layers.slot(LightLayer::Agent) = Some(agent_all.clone());
            assert_eq!(
                compose(None, &layers),
                Some(vec![(1, [60; 3], 1.0), (2, [60; 3], 1.0), (3, [60; 3], 1.0)]),
                "{base:?}"
            );
            *layers.slot(LightLayer::Agent) = Some(agent_some.clone());
            assert_eq!(
                compose(None, &layers),
                Some(vec![(1, [10; 3], 0.5), (2, [10; 3], 0.5), (3, [60; 3], 1.0)]),
                "{base:?}"
            );
        }
        // The muted microphone, a meeting's key and a reminder's wave stay on
        // top of an agent that covers the keyboard.
        let layers = Layers {
            timer: Some(frame(&[(1, 20), (2, 20), (3, 20), (4, 20)], 0.8)),
            agent: Some(frame(&[(1, 60), (2, 60), (3, 60), (4, 60)], 1.0)),
            alerts: Some(frame(&[(2, 99)], 1.0)),
            reminders: Some(frame(&[(3, 7)], 1.0)),
            nudges: Some(frame(&[(4, 50)], 1.0)),
            ..Layers::default()
        };
        assert_eq!(
            compose(None, &layers),
            Some(vec![(1, [60; 3], 1.0), (2, [99; 3], 1.0), (3, [7; 3], 1.0), (4, [50; 3], 1.0)])
        );
        // Alone it lights only its keys; the Lighting page's preview covers it.
        let alone = Layers { agent: Some(agent_some.clone()), ..Layers::default() };
        assert!(alone.any());
        assert_eq!(compose(None, &alone), Some(vec![(3, [60; 3], 1.0)]));
        assert_eq!(compose(Some(&frame(&[(5, 1)], 1.0)), &alone), Some(vec![(5, [1; 3], 1.0)]));
    }

    #[test]
    fn a_game_that_wants_quiet_hides_the_agents_unless_the_user_lets_them_show() {
        let layers = Layers {
            game: Some(frame(&[(1, 30), (2, 30)], 1.0)),
            agent: Some(frame(&[(1, 60), (2, 60)], 1.0)),
            reminders: Some(frame(&[(2, 7)], 1.0)),
            ..Layers::default()
        };
        let shown = |quiet, agent_in_quiet| compose(None, &quiet_layers(&layers, quiet, false, agent_in_quiet));
        // "Hide while playing" on (the default): gone, the meeting's key stays.
        assert_eq!(shown(Quiet::All, false), None);
        assert_eq!(shown(Quiet::ButReminders, false), Some(vec![(2, [7; 3], 1.0)]));
        // Off: the agent shows (the game's own lights still wait), under the
        // meeting's key.
        assert_eq!(shown(Quiet::All, true), Some(vec![(1, [60; 3], 1.0), (2, [60; 3], 1.0)]));
        assert_eq!(shown(Quiet::ButReminders, true), Some(vec![(1, [60; 3], 1.0), (2, [7; 3], 1.0)]));
        // Not quiet: the flag changes nothing.
        assert_eq!(compose(None, &layers), Some(vec![(1, [60; 3], 1.0), (2, [7; 3], 1.0)]));
    }

    #[test]
    fn a_layer_shows_exactly_when_quiet_mode_lets_one_through() {
        let f = || Some(frame(&[(1, 9)], 1.0));
        let all = [
            LightLayer::Profile,
            LightLayer::Gauges,
            LightLayer::Music,
            LightLayer::Game,
            LightLayer::Timer,
            LightLayer::Agent,
            LightLayer::Alerts,
            LightLayer::Reminders,
            LightLayer::Nudges,
        ];
        // Every set of layers, every quiet mode and both flags: the actor
        // streams exactly when something would be on the keys.
        for mask in 0..(1u32 << all.len()) {
            let mut layers = Layers::default();
            for (i, l) in all.iter().enumerate() {
                if mask & (1 << i) != 0 {
                    *layers.slot(*l) = f();
                }
            }
            for quiet in [Quiet::Off, Quiet::ButReminders, Quiet::All] {
                for (tried, agent) in [(false, false), (true, false), (false, true), (true, true)] {
                    let shown = if quiet == Quiet::Off {
                        compose(None, &layers)
                    } else {
                        compose(None, &quiet_layers(&layers, quiet, tried, agent))
                    };
                    assert_eq!(
                        shows_a_layer(&layers, quiet, tried, agent),
                        shown.is_some(),
                        "layers {mask:09b}, {quiet:?}, tried {tried}, agent {agent}"
                    );
                }
            }
        }
        // The cases the agents' layer adds, by name.
        let agent = Layers { agent: f(), ..Layers::default() };
        assert!(shows_a_layer(&agent, Quiet::Off, false, false));
        assert!(!shows_a_layer(&agent, Quiet::All, false, false), "hidden while playing");
        assert!(!shows_a_layer(&agent, Quiet::ButReminders, false, false));
        assert!(shows_a_layer(&agent, Quiet::All, false, true), "the user lets it show");
        assert!(shows_a_layer(&agent, Quiet::ButReminders, false, true));
    }

    /// Past the maker's limit, an upload can reach the keyboard's own menus.
    #[test]
    fn an_upload_keeps_to_the_makers_frame_limit() {
        for (id, most) in [("ajazz-ak820-pro", 140), ("aula-f75-max", 255), ("ajazz-ak980-pro", 140)] {
            let m = kb_devices::catalogue().unwrap().iter().find(|m| m.id == id).unwrap();
            let screen = m.screen.as_ref().unwrap();
            assert_eq!(most_frames(screen, Panel::new(screen.width, screen.height).unwrap()), most, "{id}");
        }
    }

    fn layer(layer: LightLayer, v: u8) -> Request {
        Request::SetLayer(layer, Some(frame(&[(1, v)], 1.0)))
    }

    fn upload(id: &str) -> Request {
        let pages = vec![(kb_protocol::sonix::screen::Frame::filled(0), 10)];
        let anim = ScreenAnimation::new(pages).expect("one frame");
        Request::UploadScreen {
            id: id.into(),
            anim: Box::new(anim),
            by: FeatureId::ScreenPicture,
            reply: mpsc::channel().0,
        }
    }

    fn per_key(brightness: u8) -> Request {
        Request::ApplyPerKey { colors: Vec::new(), brightness, by: FeatureId::LightingPerKey, reply: mpsc::channel().0 }
    }

    /// What a request is, to compare queues (requests hold replies).
    fn label(r: &Request) -> String {
        match r {
            Request::SetLayer(l, Some(f)) => format!("{l:?}={}", f.colors[0].1[0]),
            Request::SetLayer(l, None) => format!("{l:?}=off"),
            Request::SetLive(Some(f), _) => format!("live={}", f.colors[0].1[0]),
            Request::SetLive(None, _) => "live=off".into(),
            Request::SetQuiet(q) => format!("quiet={q:?}"),
            Request::SetGameTried(on) => format!("tried={on}"),
            Request::SetAgentInQuiet(on) => format!("agent-in-quiet={on}"),
            Request::SetClockAuto(on, _) => format!("clock-auto={on}"),
            Request::SyncClock(_) => "sync-clock".into(),
            Request::UploadScreen { id, .. } => format!("upload {id}"),
            Request::ApplyPerKey { brightness, .. } => format!("per-key {brightness}"),
            _ => "other".into(),
        }
    }

    /// The turns `requests` are handled in, if they were all waiting.
    fn turns(requests: Vec<Request>) -> Vec<Vec<String>> {
        let mut waiting: VecDeque<Request> = requests.into();
        let mut out = Vec::new();
        while !waiting.is_empty() {
            out.push(next_batch(&mut waiting).iter().map(label).collect());
        }
        out
    }

    #[test]
    fn piled_up_frames_apply_only_the_newest() {
        // Music frames that came in during a screen upload, and a game
        // asking for quiet in the middle of them: one turn, and the quiet
        // is not lost.
        let mut queue: Vec<Request> = (0..100).map(|v| layer(LightLayer::Music, v)).collect();
        queue.insert(50, Request::SetQuiet(Quiet::All));
        assert_eq!(turns(queue), [["quiet=All", "Music=99"]]);
    }

    #[test]
    fn each_layer_and_the_preview_keep_their_newest_in_order() {
        let preview = |v| Request::SetLive(Some(frame(&[(1, v)], 1.0)), FeatureId::LightingPreview);
        let queue = vec![
            layer(LightLayer::Music, 1),
            layer(LightLayer::Game, 1),
            preview(1),
            layer(LightLayer::Music, 2),
            Request::SetGameTried(true),
            layer(LightLayer::Game, 2),
            Request::SetLive(None, FeatureId::LightingPreview),
            Request::SetClockAuto(true, mpsc::channel().0),
            layer(LightLayer::Gauges, 1),
        ];
        assert_eq!(turns(queue), [["Music=2", "tried=true", "Game=2", "live=off", "clock-auto=true", "Gauges=1"]]);
    }

    #[test]
    fn taking_a_layer_away_is_a_frame_too() {
        use LightLayer::{Game, Music};
        // The newest wins, whether it sets a frame or takes the layer away:
        // a frame from before the clear never lands after it.
        let queue = vec![layer(Music, 1), layer(Music, 2), Request::SetLayer(Music, None)];
        assert_eq!(turns(queue), [["Music=off"]]);
        let queue = vec![Request::SetLayer(Music, None), layer(Music, 3)];
        assert_eq!(turns(queue), [["Music=3"]]);
        // Another layer's clear leaves this one's frames alone.
        let queue = vec![layer(Music, 1), Request::SetLayer(Game, None), layer(Music, 2)];
        assert_eq!(turns(queue), [["Game=off", "Music=2"]]);
    }

    #[test]
    fn frames_never_cross_a_request_that_uses_the_keyboard() {
        use LightLayer::Music;
        let queue = vec![
            layer(Music, 1),
            layer(Music, 2),
            upload("song card"),
            layer(Music, 3),
            layer(Music, 4),
            Request::SetLayer(Music, None),
            Request::SyncClock(mpsc::channel().0),
            per_key(3),
            layer(Music, 5),
            per_key(4),
        ];
        assert_eq!(
            turns(queue),
            vec![
                vec!["Music=2"],
                vec!["upload song card"],
                vec!["Music=off"],
                vec!["sync-clock"],
                vec!["per-key 3"],
                vec!["Music=5"],
                vec!["per-key 4"],
            ]
        );
    }

    /// The state requests set, as the actor holds it.
    #[derive(Default)]
    struct Held {
        live: Option<LiveFrame>,
        layers: Layers,
        quiet: Quiet,
        tried: bool,
        agent_in_quiet: bool,
    }

    impl Held {
        fn apply(&mut self, r: &Request) {
            match r {
                Request::SetLive(f, _) => self.live = f.clone(),
                Request::SetLayer(l, f) => *self.layers.slot(*l) = f.clone(),
                Request::SetQuiet(q) => self.quiet = *q,
                Request::SetGameTried(on) => self.tried = *on,
                Request::SetAgentInQuiet(on) => self.agent_in_quiet = *on,
                _ => {}
            }
        }

        /// What the keys show (as `send_live` composes it).
        fn shown(&self) -> Option<Vec<LitKey>> {
            if self.quiet == Quiet::Off {
                compose(self.live.as_ref(), &self.layers)
            } else {
                compose(self.live.as_ref(), &quiet_layers(&self.layers, self.quiet, self.tried, self.agent_in_quiet))
            }
        }
    }

    /// A made-up stream of requests, mostly music frames (the same for the
    /// same seed).
    fn random_requests(seed: u64, count: usize) -> Vec<Request> {
        use LightLayer::{Agent, Game, Gauges, Music, Timer};
        let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut next = move |n: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x % n
        };
        (0..count)
            .map(|i| {
                let v = (i % 250) as u8;
                let pick = [Music, Game, Gauges, Timer, Agent][next(5) as usize];
                match next(17) {
                    0..=7 => layer(Music, v),
                    8 | 9 => layer(pick, v),
                    10 => Request::SetLayer(pick, None),
                    11 => Request::SetLive((next(2) == 0).then(|| frame(&[(1, v)], 1.0)), FeatureId::LightingPreview),
                    12 => Request::SetQuiet([Quiet::Off, Quiet::ButReminders, Quiet::All][next(3) as usize]),
                    13 => Request::SetGameTried(next(2) == 0),
                    14 => Request::SyncClock(mpsc::channel().0),
                    15 => Request::SetAgentInQuiet(next(2) == 0),
                    _ => upload("x"),
                }
            })
            .collect()
    }

    #[test]
    fn batched_turns_show_what_one_at_a_time_would() {
        // What the keys show going into each request that uses the
        // keyboard, and at the end: handled one at a time, and in turns.
        for seed in 1..=25 {
            let mut held = Held::default();
            let mut one_at_a_time = Vec::new();
            for r in random_requests(seed, 400) {
                if r.uses_keyboard() {
                    one_at_a_time.push(held.shown());
                }
                held.apply(&r);
            }
            one_at_a_time.push(held.shown());

            let mut held = Held::default();
            let mut batched = Vec::new();
            let mut handled = 0;
            let mut waiting: VecDeque<Request> = random_requests(seed, 400).into();
            while !waiting.is_empty() {
                for r in next_batch(&mut waiting) {
                    handled += 1;
                    if r.uses_keyboard() {
                        batched.push(held.shown());
                    }
                    held.apply(&r);
                }
            }
            batched.push(held.shown());
            assert_eq!(one_at_a_time, batched, "seed {seed}");
            assert!(handled < 350, "seed {seed}: {handled} of 400 handled");
        }
    }

    #[test]
    fn a_read_only_keyboard_takes_no_memory_write_and_no_clock() {
        let insane = || Some(ReadOnly::NotSane(vec!["unknown effect mode 99".into()]));
        let tested = Some(FirmwareCheck { release: 0x0301, verified: true, confirmed: false });
        for kind in [WriteKind::Memory, WriteKind::Clock] {
            let block = write_gate_for(kind, 1, insane(), tested, || panic!("programs listed"));
            assert_eq!(block, Some(WriteBlock::NotSane(vec!["unknown effect mode 99".into()])), "{kind:?}");
        }
        assert_eq!(
            WriteBlock::NotSane(vec!["a".into(), "b".into()]).to_string(),
            "the keyboard does not look as expected, so nothing is written: a; b"
        );
        assert_eq!(
            write_gate_for(WriteKind::Clock, 1, Some(ReadOnly::NoBackup("disk full".into())), tested, || None),
            Some(WriteBlock::NoBackup("disk full".into()))
        );
        assert_eq!(
            WriteBlock::NoBackup("disk full".into()).to_string(),
            "no backup of the keyboard could be saved, so nothing is written: disk full"
        );
        // Live frames are the "AA" arm's business (RAM only, a read-only
        // keyboard shows them too); several keyboards still come first.
        assert_eq!(write_gate_for(WriteKind::Live, 1, insane(), tested, || None), None);
        assert_eq!(write_gate_for(WriteKind::Memory, 2, insane(), tested, || None), Some(WriteBlock::SeveralKeyboards));
        // A keyboard that is not read-only: the gate as before.
        let untested = Some(FirmwareCheck { release: 0x0301, verified: false, confirmed: false });
        for kind in [WriteKind::Memory, WriteKind::Clock, WriteKind::Live] {
            assert_eq!(
                write_gate_for(kind, 1, None, untested, || None),
                write_gate(kind, 1, untested, || None),
                "{kind:?}"
            );
        }
    }

    /// The actor with the simulated keyboard: everything but the windows.
    mod with_the_simulator {
        use super::*;
        use crate::aa::tests::TempDir;
        use crate::dto::ScreenItemKind;
        use crate::sim::SimBoard;
        use crate::trial::Trials;
        use kb_core::aa::sim::Sim;
        use kb_protocol::aa::cmd;
        use kb_protocol::sonix::macros::{MacroStep, StepKind};
        use std::path::Path;
        use std::sync::atomic::AtomicUsize;

        const RECORD: &str = "ajazz-ak980-pro.aa";

        fn actor(dir: &Path, faults: &str) -> (Actor, Sim) {
            actor_with(dir, faults, |_| {})
        }

        /// [`actor`], the simulated keyboard set up by `prepare` first (as
        /// another program left it).
        fn actor_with(dir: &Path, faults: &str, prepare: impl FnOnce(&Sim)) -> (Actor, Sim) {
            actor_on("aa769", dir, faults, prepare)
        }

        /// [`actor_with`] on the simulated keyboard `name` (sim.rs).
        fn actor_on(name: &str, dir: &Path, faults: &str, prepare: impl FnOnce(&Sim)) -> (Actor, Sim) {
            crate::trial::NO_PROOFS.set(true);
            let board = SimBoard::new(name, faults).unwrap();
            let sim = board.sim().clone();
            prepare(&sim);
            let shared = Arc::new(Mutex::new(Snapshot::default()));
            let mut a = Actor::new(
                Ui(None),
                shared,
                LedCalibration::RAW,
                ClockSettings::default(),
                Keymaps::default(),
                MacroRecord::default(),
                Some(dir.to_path_buf()),
            );
            a.ports = Ports::Sim(board);
            a.programs = || None;
            // Twice: an unknown keyboard is counted once two looks agree.
            a.enumerate();
            a.enumerate();
            (a, sim)
        }

        #[test]
        fn a_drawing_the_keyboard_told_takes_the_models_place() {
            use kb_devices::drawn::{model, Told, ToldKey};
            let dir = TempDir::new("drawn");
            let (mut a, _) = actor(&dir.0, "");
            let (listed, record) = a.usb.as_ref().map(|u| (u.model, u.record_id.clone())).unwrap();
            let key =
                |led, hid| ToldKey { led, hid, place: kb_devices::Rect { x: led.into(), y: 0.0, w: 1.0, h: 1.0 } };
            let told = Told { keys: vec![key(0, 0x29), key(1, 0x3A), key(2, 0x3B)], ..Told::default() };
            let drawn = model(listed, &told).unwrap();
            a.drawings.insert(record.clone(), drawn);
            a.enumerate();
            let usb = a.usb.as_ref().unwrap();
            assert!(std::ptr::eq(usb.model, drawn) && drawn.modes.iter().any(|m| std::ptr::eq(m, usb.mode)));
            let shown = a.shared.lock().unwrap().keyboards[0].clone();
            assert_eq!((shown.geometry.unwrap().keys.len(), &shown.model_id, shown.record_id), (3, &listed.id, record));
        }

        fn call<T>(a: &mut Actor, make: impl FnOnce(Reply<T>) -> Request) -> Result<T, String> {
            let (tx, rx) = mpsc::channel();
            a.handle(make(tx));
            rx.try_recv().expect("answered")
        }

        fn upload(a: &mut Actor, id: &str) -> ScreenUploadResult {
            let (tx, rx) = mpsc::channel();
            let anim = ScreenAnimation::still(kb_protocol::sonix::screen::test_pattern());
            a.handle(Request::UploadScreen {
                id: id.into(),
                anim: Box::new(anim),
                by: FeatureId::ScreenPicture,
                reply: tx,
            });
            rx.try_recv().expect("answered")
        }

        fn info(a: &Actor) -> KeyboardInfo {
            let snap = a.shared.lock().unwrap();
            assert_eq!(snap.keyboards.len(), 1, "the simulated keyboard alone");
            snap.keyboards[0].clone()
        }

        fn writes(sim: &Sim) -> usize {
            let changes = [cmd::SET_KEYMAP, cmd::SET_EFFECT, cmd::SET_PER_KEY, cmd::SET_MACROS, cmd::SET_FN_KEYMAP];
            sim.state().packets.iter().filter(|p| changes.contains(&p[2]) || p[2] == cmd::CLOCK).count()
        }

        fn settings() -> EffectSettings {
            EffectSettings { mode: 2, color: [255, 0, 0], rainbow: false, brightness: 4, speed: 2, direction: 0 }
        }

        /// An actor whose only keyboard is one of the "04 xx" family nobody
        /// tried (`ff13-aks075`), and that keyboard.
        fn ff13_actor(dir: &Path) -> (Actor, Ff13) {
            ff13_actor_on("ff13-aks075", dir)
        }

        type Ff13 = kb_core::sonix::sim::Sim;

        /// The same with another one of the family, `name` (sim.rs).
        fn ff13_actor_on(name: &str, dir: &Path) -> (Actor, Ff13) {
            crate::trial::NO_PROOFS.set(true);
            let board = SimBoard::new(name, "").unwrap();
            let sim = board.ff13().expect("the \"04 xx\" board").clone();
            let mut a = Actor::new(
                Ui(None),
                Arc::new(Mutex::new(Snapshot::default())),
                LedCalibration::RAW,
                ClockSettings { auto_sync: false, ..ClockSettings::default() },
                Keymaps::default(),
                MacroRecord::default(),
                Some(dir.to_path_buf()),
            );
            a.ports = Ports::Sim(board);
            a.programs = || None;
            a.enumerate();
            (a, sim)
        }

        fn write_own(a: &mut Actor, settings: KeyboardSettings) -> Result<StoredKeyboardSettings, String> {
            call(a, |reply| Request::WriteKeyboardSettings { settings, by: FeatureId::KeyboardSettings, reply })
        }

        /// Sleep and key response, as the last page has them.
        fn page(sim: &Ff13) -> Option<(u8, u8)> {
            sim.state().settings.map(|p| (p[6], p[8]))
        }

        fn cable(a: &mut Actor, on: bool) {
            call(a, |r| Request::SimRadio(crate::sim::SimRadio { cable: on, bluetooth: None }, r)).unwrap();
            a.enumerate();
        }

        const SETTINGS: UnlockStep = UnlockStep::Settings;

        /// One key that does something else: a keymap layer to save.
        fn save_keys(a: &mut Actor, layer: Layer) -> Result<(), String> {
            save_keys_checked(a, layer, false)
        }

        fn save_keys_checked(a: &mut Actor, layer: Layer, check_keys: bool) -> Result<(), String> {
            let keys = &a.usb.as_ref().unwrap().model.geometry.as_ref().unwrap().keys;
            let led = keys.iter().find(|k| k.id == "a").unwrap().led;
            call(a, |reply| Request::ApplyKeymap {
                layer,
                entries: vec![(led, KeyAction::key(0x05))],
                base: None,
                check_keys,
                by: FeatureId::Keymap,
                reply,
            })
            .map(drop)
        }

        fn save_a_macro(a: &mut Actor) -> Result<(), String> {
            save_a_macro_checked(a, false)
        }

        fn save_a_macro_checked(a: &mut Actor, check_keys: bool) -> Result<(), String> {
            let steps = [StepKind::KeyDown, StepKind::KeyUp].map(|k| StoredStep(MacroStep::new(k, 0x04, 20)));
            call(a, |reply| Request::ApplyMacros {
                slots: vec![Some(StoredMacro { name: "a".into(), steps: steps.to_vec() })],
                base: None,
                check_keys,
                by: FeatureId::Macros,
                reply,
            })
            .map(drop)
        }

        /// A live light shows on the keys.
        fn light_up(a: &mut Actor, sim: &Ff13) {
            a.live = Some(frame(&[(1, 50)], 1.0));
            a.stream_rests_until = None;
            a.send_live();
            assert!(sim.state().live_until.is_some_and(|t| t > Instant::now()));
        }

        /// As if `by` more had gone by since, for the app and the keyboard.
        fn time_goes_by(a: &mut Actor, sim: &Ff13, by: Duration) {
            let earlier = |t: &mut Option<Instant>| *t = t.and_then(|t| t.checked_sub(by));
            earlier(&mut a.last_live_frame);
            earlier(&mut a.live_state_until);
            earlier(&mut sim.state().live_until);
        }

        /// Report 121 (AK980 PRO, firmware 1.06): while live light shows the
        /// keyboard takes nothing of a save and says so with a sum of 0.
        #[test]
        fn a_save_waits_until_the_keyboard_has_left_its_live_light() {
            type Save = fn(&mut Actor) -> Result<(), String>;
            let saves: [(&str, u8, Save); 4] = [
                ("the keys", 0x11, |a| save_keys(a, Layer::Base)),
                ("the keys with Fn", 0x27, |a| save_keys(a, Layer::Fn)),
                ("macros", 0x15, save_a_macro),
                ("its own settings", 0x17, |a| write_own(a, KeyboardSettings::driver_default()).map(drop)),
            ];
            let dir = TempDir::new("actor-live-then-save");
            let (mut a, sim) = ff13_actor_on("ff13-ak980", &dir.0);
            for (what, op, save) in saves {
                light_up(&mut a, &sim);
                // All but the last second of it.
                time_goes_by(&mut a, &sim, Duration::from_secs(5));
                assert_eq!(save(&mut a), Ok(()), "{what}");
                assert_eq!(sim.state().stored.last().map(|(op, _)| *op), Some(op), "{what}");
            }
            // A profile saves its light first, which goes at once; to the
            // keyboard that is one more command in the live state.
            light_up(&mut a, &sim);
            time_goes_by(&mut a, &sim, Duration::from_secs(5));
            call(&mut a, |r| Request::ApplyEffect(settings(), None, FeatureId::Profiles, r)).unwrap();
            let left = a.live_state_until.unwrap().saturating_duration_since(Instant::now());
            assert!(left > Duration::from_secs(5), "{left:?}");
            time_goes_by(&mut a, &sim, Duration::from_secs(5));
            assert_eq!(save_keys(&mut a, Layer::Base), Ok(()));
            // Long after the last light nothing waits.
            let began = Instant::now();
            save_keys(&mut a, Layer::Base).unwrap();
            assert!(began.elapsed() < Duration::from_secs(4) && a.live_state_until.is_none());
        }

        /// A light the keyboard takes and answers otherwise to: its owner says
        /// whether it is right, once for each answer, and nobody is asked for
        /// a save from anywhere else.
        #[test]
        fn a_light_answered_otherwise_waits_for_its_owners_word() {
            let dir = TempDir::new("actor-odd-light");
            let light = |a: &mut Actor, mode: u8, by: FeatureId| {
                call(a, |r| Request::ApplyEffect(EffectSettings { mode, ..settings() }, None, by, r))
            };
            let answer = |a: &mut Actor, right: bool| call(a, |reply| Request::LightAnswer { right, reply });
            let sent = |sim: &Sim| sim.state().sent(kb_protocol::aa::cmd::SET_EFFECT).len();
            let page = FeatureId::LightingEffect;
            let (mut a, sim) = actor(&dir.0, "odd-light");
            a.handle(Request::ConfirmFirmware("3.01".into()));
            assert!(answer(&mut a, true).is_err(), "nothing was asked");
            // From a program's profile: an error as before, and no question.
            let e = light(&mut a, 7, FeatureId::ProfilesByApp).unwrap_err();
            assert!(!e.contains(ERR_ODD_LIGHT) && crate::profiles::read_otherwise(&e), "{e}");
            assert!(answer(&mut a, true).is_err());
            // On the page it asks. "No": it isn't saved, and asks again.
            for _ in 0..2 {
                let e = light(&mut a, 7, page).unwrap_err();
                assert!(e.starts_with(ERR_ODD_LIGHT) && crate::profiles::read_otherwise(&e), "{e}");
                answer(&mut a, false).unwrap();
                assert!(answer(&mut a, true).is_err(), "answered once");
            }
            // "Yes": it is, with nothing more sent, and isn't asked again,
            // not by a program's profile either, nor after a restart.
            light(&mut a, 7, page).unwrap_err();
            let n = sent(&sim);
            answer(&mut a, true).unwrap();
            assert_eq!(sent(&sim), n);
            light(&mut a, 7, page).unwrap();
            light(&mut a, 7, FeatureId::ProfilesByApp).unwrap();
            // None of it is a proof that the light reads back: not for the
            // guide's own check, and not for what its results say of a save.
            let read_back = |a: &mut Actor| {
                a.enumerate();
                info(a).aa_status.unwrap().read_back.effect.is_some()
            };
            assert!(!read_back(&mut a) && a.written_steps.is_empty());
            sim.state().faults.effect_reads = None;
            light(&mut a, 7, page).unwrap();
            assert!(read_back(&mut a) && !a.written_steps.is_empty(), "as written: now it is");
            drop(a);
            let (mut a, _sim) = actor(&dir.0, "odd-light");
            a.handle(Request::ConfirmFirmware("3.01".into()));
            light(&mut a, 7, page).unwrap();
            // Another light gives another answer.
            assert!(light(&mut a, 5, page).unwrap_err().starts_with(ERR_ODD_LIGHT));
        }

        /// The saves of a per-app profile, as they reach the actor.
        struct ByApp<'a>(&'a mut Actor);

        impl crate::profiles::Writer for ByApp<'_> {
            fn effect(&mut self, e: EffectSettings) -> Result<(), String> {
                call(self.0, |r| Request::ApplyEffect(e, None, FeatureId::ProfilesByApp, r))
            }
            fn per_key(&mut self, colors: Vec<(u8, [u8; 3])>, brightness: u8) -> Result<(), String> {
                call(self.0, |reply| Request::ApplyPerKey { colors, brightness, by: FeatureId::ProfilesByApp, reply })
            }
            fn keymap(&mut self, layer: Layer, entries: Vec<(u8, KeyAction)>) -> Result<(), String> {
                let by = FeatureId::ProfilesByApp;
                call(self.0, |reply| Request::ApplyKeymap { layer, entries, base: None, check_keys: false, by, reply })
                    .map(drop)
            }
            fn macros(&mut self, slots: Vec<Option<StoredMacro>>) -> Result<(), String> {
                let by = FeatureId::ProfilesByApp;
                call(self.0, |reply| Request::ApplyMacros { slots, base: None, check_keys: false, by, reply }).map(drop)
            }
            fn lighting_stored(&mut self, _: &crate::profiles::ProfileLighting) -> Result<(), String> {
                Ok(())
            }
        }

        /// A per-app profile through the real driver: a light that reads back
        /// otherwise lets the keys and the macro go; keys the keyboard dropped
        /// keep the macro away.
        #[test]
        fn a_programs_profile_goes_on_after_its_light_and_after_nothing_else() {
            let steps = [StepKind::KeyDown, StepKind::KeyUp].map(|k| StoredStep(MacroStep::new(k, 0x04, 20)));
            for (name, light_odd, went) in [("light", true, [1, 1]), ("keys", false, [1, 0])] {
                let dir = TempDir::new(&format!("actor-by-app-{name}"));
                let (mut a, sim) = actor(&dir.0, "");
                a.handle(Request::ConfirmFirmware("3.01".into()));
                // Opened and read.
                call(&mut a, |r| Request::ApplyEffect(settings(), None, FeatureId::LightingEffect, r)).unwrap();
                let usb = a.usb.as_ref().unwrap();
                let model_id = usb.model.id.clone();
                let led = usb.model.geometry.as_ref().unwrap().keys.iter().find(|k| k.id == "a").unwrap().led;
                let key = crate::settings::StoredLayer::new(&[(led, KeyAction::key(0x05))].into(), 1).entries;
                let profile = crate::profiles::Profile {
                    id: "work".into(),
                    name: "Work".into(),
                    created_ms: 1.0,
                    updated_ms: 1.0,
                    model_id: model_id.clone(),
                    lighting: Some(crate::profiles::ProfileLighting::Effect {
                        mode: 7,
                        color: "#ff0000".into(),
                        rainbow: false,
                        brightness: 3,
                        speed: 3,
                        direction: 0,
                    }),
                    keymap: Some(crate::profiles::ProfileKeymap { base: key, ..Default::default() }),
                    macros: Some(vec![Some(StoredMacro { name: "a".into(), steps: steps.to_vec() })]),
                    screen: None,
                };
                let bare = crate::profiles::Current { model_id, ..Default::default() };
                {
                    let mut s = sim.state();
                    s.packets.clear();
                    s.faults.effect_reads = light_odd.then_some(254);
                    s.faults.ignore_writes = (!light_odd).then_some(cmd::SET_KEYMAP);
                }
                let e = crate::profiles::load_for_program(&profile, || Ok(bare.clone()), &mut ByApp(&mut a))
                    .expect_err(name);
                assert_eq!(crate::profiles::light_read_otherwise(&e), light_odd, "{name}: {e}");
                let sent = |c: u8| usize::from(!sim.state().sent(c).is_empty());
                assert_eq!([sent(cmd::SET_KEYMAP), sent(cmd::SET_MACROS)], went, "{name}: keys, macros");
            }
        }

        /// A per-app rule's keys and macros are cut off: nobody is sure then
        /// what the keyboard has, and the way back writes, though the record
        /// says it is all there.
        #[test]
        fn what_was_cut_off_is_written_on_the_way_back() {
            use crate::profiles::{load_part, Current, PartLoaded, Profile, ProfileKeymap, ProfilePart, Unsure};
            const PARTS: [ProfilePart; 2] = [ProfilePart::Keymap, ProfilePart::Macros];
            let dir = TempDir::new("actor-cut-off");
            let (mut a, sim) = ff13_actor_on("ff13-ak980", &dir.0);
            save_keys(&mut a, Layer::Base).unwrap();
            save_a_macro(&mut a).unwrap();
            let usb = a.usb.clone().unwrap();
            let current = |keymaps: &Keymaps, macros: &MacroRecord| {
                let (keys, macros) = (keymaps.models.get(&usb.record_id), macros.models.get(&usb.record_id));
                Current {
                    model_id: usb.model.id.clone(),
                    keymap: ProfileKeymap::from_record(keys),
                    macros: macros.map(|m| m.slots.clone()).unwrap_or_default(),
                    unsure: Unsure::of(keys, macros),
                    ..Current::default()
                }
            };
            let load = |a: &mut Actor, profile: &Profile, part| {
                let now = current(&a.keymaps, &a.macros);
                load_part(profile, part, &now, &mut ByApp(a))
            };
            let before = current(&a.keymaps, &a.macros);
            let own = Profile {
                model_id: usb.model.id.clone(),
                keymap: Some(before.keymap.clone()),
                macros: Some(before.macros.clone()),
                lighting: None,
                ..crate::profiles::default_profile()
            };
            let game = Profile { keymap: Some(ProfileKeymap::default()), macros: Some(Vec::new()), ..own.clone() };
            assert!(own.on_keyboard(&before) && before.unsure == Unsure::default());
            let cuts = |a: &Actor| a.shared.lock().unwrap().cut_saves;
            // It can't even begin: the keyboard is as it was.
            sim.state().busy = true;
            load(&mut a, &game, ProfilePart::Keymap).unwrap_err();
            assert!(own.on_keyboard(&current(&a.keymaps, &a.macros)));
            sim.state().busy = false;

            assert_eq!(cuts(&a), 0);

            sim.state().garbles = true;
            for part in PARTS {
                load(&mut a, &game, part).unwrap_err();
            }
            sim.state().garbles = false;
            assert_eq!(cuts(&a), 2);
            // One that fails before anything went is none, though the mark of
            // those stands.
            sim.state().busy = true;
            load(&mut a, &game, ProfilePart::Keymap).unwrap_err();
            sim.state().busy = false;
            assert_eq!(cuts(&a), 2);
            let cut = current(&a.keymaps, &a.macros);
            assert_eq!((&cut.keymap, &cut.macros), (&before.keymap, &before.macros), "the record of old");
            assert!(cut.unsure.base && cut.unsure.macros && !cut.unsure.fn_layer);
            let page = crate::dto::KeymapState::from(&a.keymaps.models[&usb.record_id]);
            assert!(page.base.unsure && !page.fn_layer.unsure, "the page offers to save them again");
            assert!(crate::dto::MacrosState::from(&a.macros.models[&usb.record_id]).unsure);
            assert!(!own.on_keyboard(&cut));
            // Also after the app was started again, for the next one.
            assert_eq!(settings::load_keymaps(&dir.0), a.keymaps);
            assert_eq!(settings::load_macros(&dir.0), a.macros);
            let stored = sim.state().stored.len();
            for part in PARTS {
                assert_eq!(load(&mut a, &own, part), Ok(PartLoaded::Written), "{part}");
            }
            assert_eq!(sim.state().stored.len(), stored + 2);
            assert!(own.on_keyboard(&current(&a.keymaps, &a.macros)), "sure again");
            for part in PARTS {
                assert_eq!(load(&mut a, &own, part), Ok(PartLoaded::Same), "{part}");
            }
        }

        /// A pause of a live feature ends the stream that runs: the last frame
        /// doesn't stay. Once, and the next one comes when it is over.
        #[test]
        fn a_pause_ends_a_live_light_that_runs() {
            let dir = TempDir::new("actor-live-paused");
            let (mut a, sim) = ff13_actor_on("ff13-ak980", &dir.0);
            light_up(&mut a, &sim);
            let runs = |a: &Actor| a.command.as_ref().is_some_and(|c| c.live);
            assert!(runs(&a));
            a.live = None;
            a.handle(Request::SetLayer(LightLayer::Gauges, Some(frame(&[(1, 9)], 1.0))));
            crate::remote::PAUSED.set(Some(FeatureId::Gauges));
            a.send_live();
            assert!(!runs(&a) && a.streaming());
            let rests = a.mirror_rest_until;
            a.send_live();
            assert!(rests.is_some() && a.mirror_rest_until == rests, "once");
            crate::remote::PAUSED.set(None);
            a.send_live();
            assert!(runs(&a));
        }

        /// A restore writes keys, macros and lights: a pause of one of them
        /// holds it, and so the page says.
        #[test]
        fn a_pause_of_what_a_restore_writes_holds_the_restore() {
            let dir = TempDir::new("actor-restore-paused");
            let (mut a, sim) = actor(&dir.0, "");
            a.handle(Request::ConfirmFirmware("3.01".into()));
            call(&mut a, |r| Request::ApplyEffect(settings(), None, FeatureId::LightingEffect, r)).unwrap();
            let file = a.keyboard_backups().first().unwrap().file.clone();
            let restore = |a: &mut Actor| {
                let file = file.clone();
                call(a, |reply| Request::RestoreKeyboard { file, color: None, reply }).map(drop)
            };
            let sent = writes(&sim);
            let held = [FeatureId::Keymap, FeatureId::Macros, FeatureId::LightingEffect, FeatureId::LightingPerKey];
            for by in held {
                crate::remote::PAUSED.set(Some(by));
                assert_eq!(restore(&mut a).unwrap_err(), WriteBlock::Paused(by).to_string());
                a.enumerate();
                assert_eq!(reason(&a, FeatureId::BackupRestore), Some(Reason::Paused), "{by:?}");
            }
            assert_eq!(writes(&sim), sent);
            // Not by one of something else.
            crate::remote::PAUSED.set(Some(FeatureId::ScreenPicture));
            restore(&mut a).unwrap();
            crate::remote::PAUSED.set(None);
        }

        #[test]
        fn a_save_the_keyboard_took_nothing_of_goes_once_more() {
            type Save = fn(&mut Actor) -> Result<(), String>;
            let saves: [(u8, Save); 3] = [
                (0x11, |a| save_keys(a, Layer::Base)),
                (0x15, save_a_macro),
                (0x13, |a| call(a, |r| Request::ApplyEffect(settings(), None, FeatureId::LightingEffect, r))),
            ];
            let dir = TempDir::new("actor-took-nothing");
            let (mut a, sim) = ff13_actor_on("ff13-ak980", &dir.0);
            let went = |op: u8| sim.state().ops.iter().filter(|o| **o == op).count();
            for (op, save) in saves {
                sim.state().deaf = 1;
                assert_eq!(save(&mut a), Ok(()), "{op:02X}");
                assert_eq!((went(op), sim.state().stored.len()), (2, 1), "{op:02X}");
                // Once, not for as long as it takes.
                sim.state().deaf = 5;
                let e = save(&mut a).unwrap_err();
                assert!(e.contains("checksum 0x0000"), "{op:02X}: {e}");
                assert_eq!((went(op), sim.state().stored.len()), (4, 1), "{op:02X}");
                // Something arrived, and not what was sent: not again.
                sim.state().deaf = 0;
                sim.state().garbles = true;
                assert!(save(&mut a).is_err());
                assert_eq!(went(op), 5, "{op:02X}");
                sim.state().garbles = false;
                sim.state().stored.clear();
            }
            // In the live state it may be half of it: the light, which
            // doesn't wait, goes once more then.
            let light =
                |a: &mut Actor| call(a, |r| Request::ApplyEffect(settings(), None, FeatureId::LightingEffect, r));
            light_up(&mut a, &sim);
            sim.state().garbles = true;
            assert!(light(&mut a).is_err());
            assert_eq!(went(0x13), 7);
        }

        /// The parts of a profile, or the two layers of the page, come one by
        /// one, and the run loop sends the next live frame in between.
        #[test]
        fn the_parts_of_a_profile_wait_once() {
            type Part = fn(&mut Actor) -> Result<(), String>;
            let parts: [Part; 4] = [
                |a| save_keys(a, Layer::Base),
                |a| save_keys(a, Layer::Fn),
                save_a_macro,
                |a| call(a, |r| Request::ApplyEffect(settings(), None, FeatureId::Profiles, r)),
            ];
            let dir = TempDir::new("actor-live-parts");
            let (mut a, sim) = ff13_actor_on("ff13-ak980", &dir.0);
            let frames = || sim.state().ops.iter().filter(|o| **o == 0x20).count();
            light_up(&mut a, &sim);
            time_goes_by(&mut a, &sim, Duration::from_secs(5));
            for part in parts {
                assert_eq!(part(&mut a), Ok(()));
                a.send_live();
                assert_eq!((frames(), a.live_state_until), (1, None));
            }
            // Then the light comes back.
            a.stream_rests_until = Some(Instant::now());
            a.send_live();
            assert_eq!((frames(), a.stream_rests_until), (2, None));
        }

        #[test]
        fn the_clock_set_by_itself_waits_for_the_live_light() {
            let dir = TempDir::new("actor-live-clock");
            let (mut a, sim) = ff13_actor_on("ff13-ak980", &dir.0);
            let went = |op: u8| sim.state().ops.iter().filter(|o| **o == op).count();
            light_up(&mut a, &sim);
            a.clock_due = Some((Instant::now(), CLOCK_ATTEMPTS));
            a.run_clock_due(Instant::now());
            assert_eq!((went(0x28), a.clock_due), (0, a.live_state_until.map(|t| (t, CLOCK_ATTEMPTS))));
            a.send_live();
            assert_eq!(went(0x20), 1, "the stream rests, or the time would never come");
            time_goes_by(&mut a, &sim, Duration::from_secs(6));
            a.clock_due = Some((Instant::now(), CLOCK_ATTEMPTS));
            a.run_clock_due(Instant::now());
            assert_eq!((went(0x28), a.clock_due), (1, None));
        }

        /// A macro can start to play while the save waits.
        #[test]
        fn held_keys_are_looked_at_right_before_each_write() {
            type Save = fn(&mut Actor) -> Result<(), String>;
            let saves: [(u8, Save); 2] =
                [(0x11, |a| save_keys_checked(a, Layer::Base, true)), (0x15, |a| save_a_macro_checked(a, true))];
            for (op, save) in saves {
                let dir = TempDir::new("actor-held-after-live");
                let (mut a, sim) = ff13_actor_on("ff13-ak980", &dir.0);
                let Ports::Sim(board) = &a.ports else { unreachable!("simulated") };
                let held = board.held.clone();
                light_up(&mut a, &sim);
                time_goes_by(&mut a, &sim, Duration::from_secs(5));
                assert_eq!(save(&mut a), Ok(()), "{op:02X}");
                let first = held.lock().unwrap().asked[0];
                assert!(sim.state().live_until.is_some_and(|until| first >= until), "after the wait, {op:02X}");
                // Held from the second look of the next save on.
                held.lock().unwrap().from = Some(2 * STUCK_SAMPLES);
                sim.state().deaf = 1;
                let e = save(&mut a).unwrap_err();
                assert!(e.starts_with(STUCK_KEYS), "{e}");
                assert_eq!(sim.state().ops.iter().filter(|o| **o == op).count(), 2, "{op:02X}");
            }
        }

        #[test]
        fn a_keyboards_own_settings_wait_for_its_owner_and_go_back_after_the_guide() {
            use crate::dto::{SettingsTry, SleepTime};
            let dir = TempDir::new("actor-own-settings");
            let (mut a, sim) = ff13_actor(&dir.0);
            let k = info(&a);
            assert_eq!(k.settings.as_ref().map(|s| s.sleep.as_slice()), Some(&[0, 1, 5, 30][..]));
            let t = k.trial.expect("nobody tried it");
            assert!(!t.open.contains(&SETTINGS) && t.settings.is_none());
            let mine = KeyboardSettings { response_level: 3, ..KeyboardSettings::driver_default() };
            assert_eq!(write_own(&mut a, mine), Err("not tried on this keyboard yet: settings".into()));
            assert_eq!(
                call(&mut a, |reply| Request::TrySettings { reply }).unwrap_err(),
                "not tried on this keyboard yet: settings"
            );
            assert_eq!(page(&sim), None, "nothing sent");

            // The guide shows the step: its value goes to the keyboard.
            a.handle(Request::ConfirmFirmware("1.10".into()));
            a.trial_try(t.key.clone(), Some(SETTINGS)).unwrap();
            call(&mut a, |reply| Request::TrySettings { reply }).unwrap();
            assert_eq!(page(&sim), Some((1, 2)), "one minute");
            a.enumerate();
            assert_eq!(info(&a).trial.unwrap().settings, Some(SettingsTry::Set));
            // The guide's value is nobody's choice: no record of it, after a
            // restart either.
            assert!(a.keyboard_settings.models.is_empty());
            assert!(settings::load_keyboard_settings(&dir.0).models.is_empty());
            // While the step is up nothing takes it back.
            a.settings_go_back(Duration::ZERO);
            a.run_settings_back(Instant::now());
            assert_eq!(page(&sim), Some((1, 2)));

            // Answered: nothing was ever saved from here, so the maker's own
            // default is what it gets.
            a.trial_answer(&t.key, SETTINGS, crate::trial::StepAnswer::Worked).unwrap();
            a.run_settings_back(Instant::now());
            assert_eq!(page(&sim), Some((2, 2)));
            a.enumerate();
            let now = info(&a).trial.unwrap();
            assert_eq!(now.settings, Some(SettingsTry::Default));
            assert!(now.open.contains(&SETTINGS));
            a.trial_try(t.key.clone(), None).unwrap();
            a.run_settings_back(Instant::now());
            assert_eq!(sim.state().settings_written.len(), 2, "once");

            // Open now, after a restart too; a second try gives back what
            // was saved meanwhile.
            let saved = write_own(&mut a, mine).unwrap();
            assert_eq!(page(&sim), Some((2, 3)));
            a.trial_try(t.key.clone(), Some(SETTINGS)).unwrap();
            call(&mut a, |reply| Request::TrySettings { reply }).unwrap();
            assert_eq!(page(&sim), Some((1, 3)));
            a.trial_try(t.key.clone(), None).unwrap();
            a.run_settings_back(Instant::now());
            assert_eq!(page(&sim), Some((2, 3)));
            a.enumerate();
            assert_eq!(info(&a).trial.unwrap().settings, Some(SettingsTry::Back));
            assert_eq!(a.keyboard_settings.models["board-aks075"].settings, saved.settings);
            let (a, _) = ff13_actor(&dir.0);
            assert!(info(&a).trial.unwrap().open.contains(&SETTINGS));
            assert_eq!(saved.settings.sleep, SleepTime::FiveMinutes);
        }

        /// "Worked" is about something: a save since the guide opened the
        /// step, lights that were there to be seen, or the save a page asks
        /// about. "Didn't work" and "Skip" need none.
        #[test]
        fn worked_needs_something_to_have_been_saved() {
            use crate::trial::{FailedHow, StepAnswer};
            const EFFECT: UnlockStep = UnlockStep::Effect;
            let dir = TempDir::new("actor-worked");
            let (mut a, sim) = actor_on("aa8802", &dir.0, "", |_| {});
            let key = info(&a).trial.unwrap().key;
            a.handle(Request::ConfirmFirmware("1.29".into()));
            let save = |a: &mut Actor| {
                call(a, |r| Request::ApplyEffect(settings(), None, FeatureId::LightingEffect, r)).unwrap()
            };
            let refused = |step: UnlockStep| Err(format!("nothing was saved on this step yet: {}", step.as_str()));
            let done = |a: &mut Actor| {
                a.enumerate();
                info(a).trial.unwrap().done
            };
            // Ten seconds through every step, as report 113.
            for &step in UnlockStep::ALL.iter().filter(|s| !crate::trial::OWN.contains(s)) {
                a.trial_try(key.clone(), Some(step)).unwrap();
                assert_eq!(a.trial_answer(&key, step, StepAnswer::Worked), refused(step));
                assert_eq!(done(&mut a), None);
                // An effect or a color that was only chosen did nothing either.
                let chosen = matches!(step, UnlockStep::Effect | UnlockStep::PerKey);
                let nothing = a.trial_answer(&key, step, StepAnswer::Failed(FailedHow::Nothing));
                assert_eq!(nothing, if chosen { refused(step) } else { Ok(()) });
                a.trial_answer(&key, step, StepAnswer::Failed(FailedHow::Stuck)).unwrap();
                a.trial_answer(&key, step, StepAnswer::Skipped).unwrap();
            }
            let kept = |a: &Actor| a.trials.keyboards.get(&key).map(|t| t.unlocked.len());
            assert_eq!(kept(&a), Some(0), "nothing opened");

            // A save on the step, and the step again after the cable was out.
            a.trial_try(key.clone(), Some(EFFECT)).unwrap();
            save(&mut a);
            assert_eq!(done(&mut a), Some(EFFECT));
            cable(&mut a, false);
            cable(&mut a, true);
            a.trial_try(key.clone(), Some(EFFECT)).unwrap();
            assert_eq!(done(&mut a), Some(EFFECT));
            a.trial_answer(&key, EFFECT, StepAnswer::Worked).unwrap();
            // Opened anew, it is about what is saved from then on.
            a.trial_try(key.clone(), Some(UnlockStep::Live)).unwrap();
            a.trial_try(key.clone(), Some(EFFECT)).unwrap();
            assert_eq!(a.trial_answer(&key, EFFECT, StepAnswer::Worked), refused(EFFECT));
            // A per-app rule's or an agent's save is none its owner looks for.
            for by in [FeatureId::ProfilesByApp, FeatureId::Agents] {
                call(&mut a, |r| Request::ApplyEffect(settings(), None, by, r)).unwrap();
            }
            assert_eq!(a.trial_answer(&key, EFFECT, StepAnswer::Worked), refused(EFFECT));

            // Lights that were on already pass through the step at once; they
            // count once they could be seen.
            a.trial_try(key.clone(), Some(UnlockStep::Live)).unwrap();
            let now = Instant::now();
            let frames = |a: &mut Actor, from: Duration, to: Duration| {
                let mut at = from;
                while at <= to {
                    a.live_shown(now + at);
                    at += LIVE_GAP / 2;
                }
            };
            // Off in between: counted from the start again.
            let again = LIVE_SEEN + LIVE_GAP;
            frames(&mut a, Duration::ZERO, LIVE_SEEN / 2);
            frames(&mut a, again, again + LIVE_SEEN / 2);
            assert_eq!(done(&mut a), None);
            frames(&mut a, again + LIVE_SEEN / 2, again + LIVE_SEEN);
            assert_eq!(done(&mut a), Some(UnlockStep::Live));
            a.trial_answer(&key, UnlockStep::Live, StepAnswer::Worked).unwrap();

            // With the guide closed, a page asks after its save.
            a.trial_try(key.clone(), None).unwrap();
            assert_eq!(a.trial_answer(&key, UnlockStep::Macros, StepAnswer::Worked), refused(UnlockStep::Macros));
            a.trial_answer(&key, EFFECT, StepAnswer::Worked).unwrap();

            // A save that went out and ended in an error: its owner may have
            // seen it work, or nothing happen.
            a.trial_try(key.clone(), Some(EFFECT)).unwrap();
            sim.state().faults.ignore_writes = Some(cmd::SET_EFFECT);
            let other = EffectSettings { mode: 3, ..settings() };
            let e = call(&mut a, |r| Request::ApplyEffect(other, None, FeatureId::LightingEffect, r)).unwrap_err();
            assert!(e.contains("read back differs"), "{e}");
            a.enumerate();
            let t = info(&a).trial.unwrap();
            assert_eq!((t.done, t.errored), (None, Some(EFFECT)));
            a.trial_answer(&key, EFFECT, StepAnswer::Failed(FailedHow::Nothing)).unwrap();
            a.trial_answer(&key, EFFECT, StepAnswer::Worked).unwrap();
        }

        /// The makers' extra effects open for their own answer only: not with
        /// the others', and "didn't work" closes nothing else.
        #[test]
        fn extra_effects_are_saved_in_the_guide_and_once_its_owner_saw_one() {
            use crate::trial::{FailedHow, StepAnswer};
            const MORE: UnlockStep = UnlockStep::MoreEffects;
            let dir = TempDir::new("actor-more-effects");
            let (mut a, sim) = actor_on("aa-sk98", &dir.0, "", |_| {});
            let k = info(&a);
            assert_eq!((k.model_id.as_str(), k.effects.len()), ("board-ajazz-sk98-aa", 6 + 8));
            let t = k.trial.expect("nobody tried it");
            assert!(!t.open.contains(&MORE) && !t.proven.contains(&MORE));
            let key = t.key;
            a.handle(Request::ConfirmFirmware("1.00".into()));
            let save = |a: &mut Actor, mode| {
                call(a, |r| {
                    Request::ApplyEffect(EffectSettings { mode, ..settings() }, None, FeatureId::LightingEffect, r)
                })
            };
            let locked = || Err("not tried on this keyboard yet: moreEffects".to_string());
            let on_it = || {
                let s = sim.state();
                s.effect[0]
            };
            assert_eq!(save(&mut a, 26), locked());
            a.trial_try(key.clone(), Some(UnlockStep::Effect)).unwrap();
            save(&mut a, 2).unwrap();
            assert_eq!((save(&mut a, 26), on_it()), (locked(), 2), "the others' step is not its own");
            a.trial_answer(&key, UnlockStep::Effect, StepAnswer::Worked).unwrap();
            assert_eq!(save(&mut a, 26), locked());

            a.trial_try(key.clone(), Some(MORE)).unwrap();
            save(&mut a, 26).unwrap();
            assert_eq!(on_it(), 26);
            a.trial_answer(&key, MORE, StepAnswer::Failed(FailedHow::Nothing)).unwrap();
            save(&mut a, 27).expect("second thoughts, while the step is shown");
            a.trial_try(key.clone(), None).unwrap();
            assert_eq!(save(&mut a, 27), locked());
            save(&mut a, 2).unwrap();
            assert_eq!(on_it(), 2);

            a.trial_try(key.clone(), Some(MORE)).unwrap();
            save(&mut a, 33).unwrap();
            a.trial_answer(&key, MORE, StepAnswer::Worked).unwrap();
            a.trial_try(key, None).unwrap();
            save(&mut a, 28).unwrap();
            assert_eq!(on_it(), 28);
            // One the maker doesn't list for it is not sent, whoever asks.
            assert!(save(&mut a, 23).is_err() && save(&mut a, 7).is_err());
            assert_eq!(on_it(), 28);
            drop(a);
            let (mut a, sim) = actor_on("aa-sk98", &dir.0, "", |_| {});
            assert!(info(&a).trial.unwrap().open.contains(&MORE), "after a restart too");
            a.handle(Request::ConfirmFirmware("1.00".into()));
            save(&mut a, 30).unwrap();
            assert_eq!(sim.state().effect[0], 30);
        }

        fn put_held(a: &mut Actor, sleep: u8, response_level: u8) -> Result<(), String> {
            let choice = OwnChoice { sleep: Some(sleep), response_level: Some(response_level) };
            call(a, |reply| Request::WriteHeldSettings { choice, reply })
        }

        /// The "AA" options block with these three bytes (sleep time, key
        /// response, report rate) and nothing else in it.
        fn block(three: [u8; 3]) -> [u8; 56] {
            let mut b = [0u8; 56];
            b[3..6].copy_from_slice(&three);
            b
        }

        /// The same guide on a keyboard that says what it holds: that goes
        /// back, whatever this computer had saved, and nothing else on the
        /// keyboard changes meanwhile.
        #[test]
        fn an_aa_keyboards_own_settings_go_back_as_it_said_them() {
            use crate::dto::SettingsTry;
            let dir = TempDir::new("actor-held-settings");
            let (mut a, sim) = actor_with(&dir.0, "", |sim| sim.state().options = block([20, 4, 6]));
            let offer = info(&a).settings.expect("read when it was opened");
            assert_eq!(offer.sleep, [0, 1, 5, 10, 20, 30]);
            assert_eq!(offer.held, Some(OwnSettings { sleep: 20, response_level: 4 }));
            assert_eq!(offer.guide, Some(OwnSettings { sleep: 1, response_level: 4 }));
            let t = info(&a).trial.expect("a firmware nobody tried");
            assert!(!t.open.contains(&SETTINGS) && t.settings.is_none());
            let locked = Err("not tried on this keyboard yet: settings".into());
            assert_eq!(put_held(&mut a, 5, 2), locked);
            assert_eq!(call(&mut a, |reply| Request::TrySettings { reply }), locked);
            assert!(sim.state().sent(cmd::SET_OPTIONS).is_empty());

            a.handle(Request::ConfirmFirmware("3.01".into()));
            a.trial_try(t.key.clone(), Some(SETTINGS)).unwrap();
            call(&mut a, |reply| Request::TrySettings { reply }).unwrap();
            assert_eq!(sim.state().options, block([1, 4, 6]));
            a.enumerate();
            assert_eq!(info(&a).trial.unwrap().settings, Some(SettingsTry::Set));
            assert_eq!(info(&a).settings.unwrap().held, Some(OwnSettings { sleep: 1, response_level: 4 }));
            // Asked for again: what it held at first is not forgotten.
            call(&mut a, |reply| Request::TrySettings { reply }).unwrap();
            assert_eq!(sim.state().sent(cmd::SET_OPTIONS).len(), 1, "it holds that already");
            a.trial_answer(&t.key, SETTINGS, crate::trial::StepAnswer::Worked).unwrap();
            a.run_settings_back(Instant::now());
            assert_eq!(sim.state().options, block([20, 4, 6]));
            a.enumerate();
            let k = info(&a);
            let now = k.trial.unwrap();
            assert!(now.settings == Some(SettingsTry::Back) && now.open.contains(&SETTINGS));
            assert!(k.aa_status.unwrap().read_back.settings.is_some());
            a.trial_try(t.key.clone(), None).unwrap();

            // The card: what its maker's driver offers, and nothing else.
            put_held(&mut a, 10, 2).unwrap();
            assert_eq!(sim.state().options, block([10, 2, 6]));
            assert_eq!(put_held(&mut a, 7, 2), Err("a sleep time of 7 minutes is not offered".into()));
            assert!(put_held(&mut a, 10, 6).is_err() && put_held(&mut a, 10, 0).is_err());
            assert_eq!(sim.state().options, block([10, 2, 6]));

            // A write that does not land is not sent again on this
            // connection, and said so; what it held is not forgotten.
            a.trial_try(t.key.clone(), Some(SETTINGS)).unwrap();
            call(&mut a, |reply| Request::TrySettings { reply }).unwrap();
            sim.state().faults.ignore_writes = Some(cmd::SET_OPTIONS);
            a.trial_try(t.key.clone(), None).unwrap();
            let sent = sim.state().sent(cmd::SET_OPTIONS).len();
            for _ in 0..3 {
                a.run_settings_back(Instant::now() + SETTINGS_BACK_LATER);
                a.enumerate();
            }
            assert_eq!(sim.state().sent(cmd::SET_OPTIONS).len(), sent + 1);
            assert_eq!(info(&a).trial.unwrap().settings, Some(SettingsTry::Waiting));
            assert_eq!(a.settings_aside().and_then(|b| b.held), Some(OwnSettings { sleep: 10, response_level: 2 }));
            sim.state().faults.ignore_writes = None;
            cable(&mut a, false);
            cable(&mut a, true);
            a.run_settings_back(Instant::now() + CLOCK_SETTLE);
            assert_eq!(sim.state().options, block([10, 2, 6]));

            // Keymotion closed with the guide's value on it: back when it
            // starts again.
            a.trial_try(t.key.clone(), Some(SETTINGS)).unwrap();
            call(&mut a, |reply| Request::TrySettings { reply }).unwrap();
            assert_eq!(sim.state().options, block([1, 2, 6]));
            drop(a);
            let (mut a, sim) = actor_with(&dir.0, "", |sim| sim.state().options = block([1, 2, 6]));
            a.run_settings_back(Instant::now() + CLOCK_SETTLE);
            assert_eq!(sim.state().options, block([10, 2, 6]));
            assert!(a.settings_aside().is_none());
        }

        /// What was put aside goes back to the keyboard the guide set, and
        /// only as long as it holds that: not to another one of its model,
        /// nor over a choice made meanwhile in its maker's program.
        #[test]
        fn what_the_guide_did_not_set_is_not_taken_back() {
            use crate::dto::SettingsTry;
            let dir = TempDir::new("actor-others-settings");
            let held = |a: &Actor| a.settings_aside().and_then(|b| b.held);
            let state = |a: &mut Actor| {
                a.enumerate();
                info(a).trial.unwrap().settings
            };
            let later = || Instant::now() + SETTINGS_BACK_LATER;
            let (mut a, sim) = actor_with(&dir.0, "", |sim| sim.state().options = block([20, 4, 6]));
            let key = info(&a).trial.unwrap().key;
            a.handle(Request::ConfirmFirmware("3.01".into()));
            a.trial_try(key.clone(), Some(SETTINGS)).unwrap();
            call(&mut a, |reply| Request::TrySettings { reply }).unwrap();
            let mine = Some(OwnSettings { sleep: 20, response_level: 4 });
            drop((a, sim));

            // Another keyboard of the model, whatever it holds: one that
            // holds what the first one held (the maker's default, say) is no
            // proof that it is the first.
            for (other, says) in [([5, 2, 6], SettingsTry::Other), ([20, 4, 6], SettingsTry::Back)] {
                let (mut a, sim) = actor_with(&dir.0, "", |sim| sim.state().options = block(other));
                assert_eq!(state(&mut a), Some(says));
                for _ in 0..3 {
                    a.run_settings_back(later());
                    a.enumerate();
                }
                assert!(sim.state().sent(cmd::SET_OPTIONS).is_empty(), "{other:?}");
                assert_eq!((held(&a), state(&mut a)), (mine, Some(says)));
                // Its owner's choice there is no word about the first one.
                a.handle(Request::ConfirmFirmware("3.01".into()));
                a.trials.answer(&key, SETTINGS, crate::trial::StepAnswer::Worked, 1);
                a.enumerate();
                put_held(&mut a, other[0], 3).unwrap();
                assert_eq!(sim.state().options, block([other[0], 3, 6]));
                assert_eq!(held(&a), mine);
            }

            // The first one again.
            let (mut a, sim) = actor_with(&dir.0, "", |sim| sim.state().options = block([1, 4, 6]));
            assert_eq!(state(&mut a), Some(SettingsTry::Set));
            a.run_settings_back(later());
            assert_eq!(sim.state().options, block([20, 4, 6]));
            assert!(held(&a).is_none());

            // Changed in its maker's program while the guide's value was on
            // it: that stays, on this connection and the next.
            a.handle(Request::ConfirmFirmware("3.01".into()));
            a.trial_try(key.clone(), Some(SETTINGS)).unwrap();
            call(&mut a, |reply| Request::TrySettings { reply }).unwrap();
            sim.state().options = block([10, 1, 6]);
            a.trial_try(key.clone(), None).unwrap();
            let sent = sim.state().sent(cmd::SET_OPTIONS).len();
            a.run_settings_back(later());
            cable(&mut a, false);
            cable(&mut a, true);
            a.run_settings_back(later());
            assert_eq!(sim.state().options, block([10, 1, 6]));
            assert_eq!(sim.state().sent(cmd::SET_OPTIONS).len(), sent);
            assert_eq!((held(&a), state(&mut a)), (mine, Some(SettingsTry::Other)));
            // The guide again on what it holds now: that is what comes back.
            a.trial_try(key.clone(), Some(SETTINGS)).unwrap();
            call(&mut a, |reply| Request::TrySettings { reply }).unwrap();
            assert_eq!(sim.state().options, block([1, 1, 6]));
            a.trial_try(key, None).unwrap();
            a.run_settings_back(later());
            assert_eq!(sim.state().options, block([10, 1, 6]));
            assert!(held(&a).is_none());
        }

        /// The cable out while the guide writes: the keyboard is left
        /// without a whole block. Nothing goes to it by itself; what it held
        /// goes back when the user says so, and then the guide's own way
        /// back has nothing left to do.
        #[test]
        fn a_change_that_was_cut_off_is_put_back_when_the_user_says_so() {
            let mend = |a: &mut Actor, at_ms| call(a, |reply| Request::PutSettingsBack { at_ms, reply });
            for through in [0, 28, 56] {
                let dir = TempDir::new(&format!("actor-cut-settings-{through}"));
                let (mut a, sim) = actor_with(&dir.0, "", |sim| sim.state().options = block([20, 4, 6]));
                let key = info(&a).trial.unwrap().key;
                a.handle(Request::ConfirmFirmware("3.01".into()));
                a.trial_try(key, Some(SETTINGS)).unwrap();
                sim.state().faults.cut_options = Some(through);
                assert!(call(&mut a, |reply| Request::TrySettings { reply }).is_err());
                let left = sim.state().options;
                drop((a, sim));

                // Keymotion closed in between; another keyboard of the model
                // is on the cable first. It is whole: not offered anything.
                let (mut a, sim) = actor_with(&dir.0, "", |_| ());
                let k = info(&a);
                assert!(k.settings.is_some() && k.settings_cut.is_none());
                a.run_settings_back(Instant::now() + SETTINGS_BACK_LATER);
                assert!(mend(&mut a, 1).is_err());
                assert!(sim.state().sent(cmd::SET_OPTIONS).is_empty(), "{through}");
                drop((a, sim));

                // The one it belongs to.
                let cut = kb_core::aa::OptionsChange::kept(&block([20, 4, 6]), &block([1, 4, 6]));
                let (mut a, sim) = actor_with(&dir.0, "", |sim| {
                    sim.state().options = left;
                    sim.state().cut = cut;
                });
                if through == 56 {
                    assert!(info(&a).settings_cut.is_none(), "it went through");
                    a.run_settings_back(Instant::now() + SETTINGS_BACK_LATER);
                    assert_eq!(sim.state().options, block([20, 4, 6]));
                    continue;
                }
                let k = info(&a);
                assert!(k.settings.is_none());
                let c = k.settings_cut.expect("what it held is kept");
                let held = OwnSettings { sleep: 20, response_level: 4 };
                assert_eq!((c.held, c.fits, c.wireless, c.same), (held, true, true, true));
                a.run_settings_back(Instant::now() + SETTINGS_BACK_LATER);
                assert!(mend(&mut a, c.at_ms + 1).is_err(), "not the change it was asked about");
                assert!(sim.state().sent(cmd::SET_OPTIONS).is_empty(), "nothing by itself");
                mend(&mut a, c.at_ms).unwrap();
                assert_eq!(sim.state().options, block([20, 4, 6]), "{through}");
                a.enumerate();
                let k = info(&a);
                assert!(k.settings_cut.is_none());
                assert_eq!(k.settings.unwrap().held, Some(held));
                assert!(a.settings_aside().is_none());
                a.run_settings_back(Instant::now() + SETTINGS_BACK_LATER);
                assert_eq!(sim.state().sent(cmd::SET_OPTIONS).len(), 1);
                assert!(mend(&mut a, c.at_ms).is_err(), "once");
            }
        }

        /// A keyboard with a block that could have been left so, and other
        /// keys than the one it happened on: said, for the user to decide.
        #[test]
        fn a_cut_off_change_says_when_it_may_be_another_keyboards() {
            let dir = TempDir::new("actor-cut-other");
            let (mut a, sim) = actor_with(&dir.0, "", |_| ());
            let key = info(&a).trial.unwrap().key;
            a.handle(Request::ConfirmFirmware("3.01".into()));
            a.trial_try(key, Some(SETTINGS)).unwrap();
            sim.state().faults.cut_options = Some(0);
            assert!(call(&mut a, |reply| Request::TrySettings { reply }).is_err());
            drop((a, sim));
            let (a, sim) = actor_with(&dir.0, "", |sim| {
                let mut s = sim.state();
                s.options = [0xFF; 56];
                s.per_key[5] ^= 1;
            });
            assert_eq!(info(&a).settings_cut.map(|c| c.same), Some(false));
            assert!(sim.state().sent(cmd::SET_OPTIONS).is_empty());
            // One that is odd in another way: said, and left alone.
            let (mut a, sim) = actor_with(&dir.0, "", |sim| sim.state().options[9] = 1);
            assert!(info(&a).settings.is_none());
            let c = info(&a).settings_cut.expect("a change that may have left it so");
            assert!(!c.fits);
            assert!(call(&mut a, |reply| Request::PutSettingsBack { at_ms: c.at_ms, reply }).is_err());
            assert!(sim.state().sent(cmd::SET_OPTIONS).is_empty());
            // Where nothing was ever written there is nothing to say.
            let dir = TempDir::new("actor-cut-never");
            let (a, _sim) = actor_with(&dir.0, "", |sim| sim.state().options[9] = 1);
            assert!(info(&a).settings.is_none() && info(&a).settings_cut.is_none());
        }

        /// The cable out while the guide's setting goes back: the card says
        /// the user's own, and that is what the keyboard has in the end.
        #[test]
        fn the_guides_way_back_goes_on_after_it_was_cut_off() {
            let dir = TempDir::new("actor-cut-way-back");
            let (mut a, sim) = actor_with(&dir.0, "", |sim| sim.state().options = block([20, 4, 6]));
            let key = info(&a).trial.unwrap().key;
            a.handle(Request::ConfirmFirmware("3.01".into()));
            a.trial_try(key.clone(), Some(SETTINGS)).unwrap();
            call(&mut a, |reply| Request::TrySettings { reply }).unwrap();
            sim.state().faults.cut_options = Some(28);
            a.trial_try(key, None).unwrap();
            a.run_settings_back(Instant::now());
            let (left, cut) = {
                let s = sim.state();
                (s.options, s.cut)
            };
            assert_eq!((left[3], left[55]), (20, 0xFF));
            drop((a, sim));

            let (mut a, sim) = actor_with(&dir.0, "", |sim| {
                sim.state().options = left;
                sim.state().cut = cut;
            });
            let c = info(&a).settings_cut.expect("cut off");
            let mine = OwnSettings { sleep: 20, response_level: 4 };
            assert_eq!((c.held, c.fits), (mine, true));
            for _ in 0..4 {
                a.run_settings_back(Instant::now() + SETTINGS_BACK_LATER);
            }
            assert!(sim.state().sent(cmd::SET_OPTIONS).is_empty());
            call(&mut a, |reply| Request::PutSettingsBack { at_ms: c.at_ms, reply }).unwrap();
            assert_eq!(sim.state().options, block([1, 4, 6]), "exactly as it was");
            a.enumerate();
            a.run_settings_back(Instant::now() + CLOCK_SETTLE);
            assert_eq!(sim.state().options, block([20, 4, 6]));
            a.enumerate();
            assert!(a.settings_aside().is_none() && info(&a).settings_cut.is_none());
        }

        /// A repair on one keyboard is no word about what the guide left on
        /// another of its model, though both held the same.
        #[test]
        fn a_repair_leaves_another_keyboards_way_back() {
            let dir = TempDir::new("actor-cut-two");
            let (mut a, sim) = actor_with(&dir.0, "", |sim| sim.state().options = block([20, 4, 6]));
            let key = info(&a).trial.unwrap().key;
            a.handle(Request::ConfirmFirmware("3.01".into()));
            a.trial_try(key.clone(), Some(SETTINGS)).unwrap();
            call(&mut a, |reply| Request::TrySettings { reply }).unwrap();
            let aside = a.settings_aside();
            assert!(aside.is_some());
            drop((a, sim));

            let (mut a, sim) = actor_with(&dir.0, "", |sim| sim.state().options = block([20, 4, 6]));
            a.handle(Request::ConfirmFirmware("3.01".into()));
            a.trials.answer(&key, SETTINGS, crate::trial::StepAnswer::Worked, 1);
            a.enumerate();
            sim.state().faults.cut_options = Some(0);
            assert!(put_held(&mut a, 10, 4).is_err());
            let cut = sim.state().cut;
            drop((a, sim));

            let (mut a, sim) = actor_with(&dir.0, "", |sim| {
                sim.state().options = [0xFF; 56];
                sim.state().cut = cut;
            });
            let c = info(&a).settings_cut.expect("cut off");
            call(&mut a, |reply| Request::PutSettingsBack { at_ms: c.at_ms, reply }).unwrap();
            assert_eq!(sim.state().options, block([20, 4, 6]));
            assert_eq!(a.settings_aside(), aside);
        }

        /// The card changes what the user changed: the other one is the
        /// keyboard's, or what it was before the guide.
        #[test]
        fn a_choice_changes_the_one_setting() {
            let dir = TempDir::new("actor-one-setting");
            let (mut a, sim) = actor_with(&dir.0, "", |sim| sim.state().options = block([20, 4, 6]));
            let key = info(&a).trial.unwrap().key;
            a.handle(Request::ConfirmFirmware("3.01".into()));
            a.trials.answer(&key, SETTINGS, crate::trial::StepAnswer::Worked, 1);
            a.enumerate();
            let choose = |a: &mut Actor, sleep, response_level| {
                let choice = OwnChoice { sleep, response_level };
                call(a, |reply| Request::WriteHeldSettings { choice, reply })
            };
            // Changed in its maker's program since the card read it.
            sim.state().options = block([20, 1, 6]);
            choose(&mut a, Some(5), None).unwrap();
            assert_eq!(sim.state().options, block([5, 1, 6]));
            // The guide's sleep time is on it: not left there by a choice of
            // the other setting.
            a.trial_try(key, Some(SETTINGS)).unwrap();
            call(&mut a, |reply| Request::TrySettings { reply }).unwrap();
            assert_eq!(sim.state().options, block([1, 1, 6]));
            choose(&mut a, None, Some(3)).unwrap();
            assert_eq!(sim.state().options, block([5, 3, 6]));
            assert!(a.settings_aside().is_none());
        }

        /// New firmware between the guide's try and the way back: another
        /// keyboard as far as its answers go. Nothing is written, and the
        /// card says what the guide may have left.
        #[test]
        fn what_stays_after_a_firmware_update_is_said() {
            let set = Some(OwnSettings { sleep: 1, response_level: 2 });
            let old = |t: &mut Trials, key: &str| {
                let model = key.rsplit_once('@').unwrap().0;
                let before = t.keyboards.remove(key).expect("tried");
                t.keyboards.insert(format!("{model}@0.99"), before);
            };
            let stays = |a: &mut Actor| {
                a.enumerate();
                info(a).settings.unwrap().stays
            };
            let dir = TempDir::new("actor-update-held");
            let (mut a, sim) = actor_with(&dir.0, "", |sim| sim.state().options = block([20, 2, 6]));
            let key = info(&a).trial.unwrap().key;
            a.handle(Request::ConfirmFirmware("3.01".into()));
            a.trial_try(key.clone(), Some(SETTINGS)).unwrap();
            call(&mut a, |reply| Request::TrySettings { reply }).unwrap();
            assert_eq!(stays(&mut a), None, "on its way back");
            a.trial_try(key.clone(), None).unwrap();
            old(&mut a.trials, &key);
            a.settings_back = None;
            assert_eq!(stays(&mut a), set);
            a.run_settings_back(Instant::now() + SETTINGS_BACK_LATER);
            assert_eq!(sim.state().options, block([1, 2, 6]));
            // Something else on it: the guide left nothing there.
            sim.state().options = block([10, 2, 6]);
            cable(&mut a, false);
            cable(&mut a, true);
            assert_eq!(stays(&mut a), None);

            // One that can't say: it may have, until the user chooses.
            let dir = TempDir::new("actor-update-own");
            let (mut a, _sim) = ff13_actor(&dir.0);
            let key = info(&a).trial.unwrap().key;
            a.handle(Request::ConfirmFirmware("1.10".into()));
            a.trial_try(key.clone(), Some(SETTINGS)).unwrap();
            call(&mut a, |reply| Request::TrySettings { reply }).unwrap();
            a.trial_try(key.clone(), None).unwrap();
            old(&mut a.trials, &key);
            a.settings_back = None;
            assert_eq!(stays(&mut a), set);
            a.trials.answer(&key, SETTINGS, crate::trial::StepAnswer::Worked, 1);
            a.enumerate();
            write_own(&mut a, KeyboardSettings::driver_default()).unwrap();
            assert_eq!(stays(&mut a), None);
        }

        /// A block that holds anything this project does not know, and an id
        /// its maker's driver offers no settings on: neither card nor write.
        #[test]
        fn settings_nobody_knows_are_not_offered_nor_written() {
            let mut odd = block([5, 2, 0]);
            odd[8] = 0x1E;
            for (name, firmware, options) in [("aa769", "3.01", odd), ("aa8802", "1.29", block([5, 3, 6]))] {
                let dir = TempDir::new(&format!("actor-odd-settings-{name}"));
                let (mut a, sim) = actor_on(name, &dir.0, "", |sim| sim.state().options = options);
                let k = info(&a);
                assert!(k.settings.is_none(), "{name}");
                a.handle(Request::ConfirmFirmware(firmware.into()));
                let _ = a.trial_try(k.trial.unwrap().key, Some(SETTINGS));
                assert!(call(&mut a, |reply| Request::TrySettings { reply }).is_err(), "{name}");
                assert!(put_held(&mut a, 1, 2).is_err(), "{name}");
                assert!(sim.state().sent(cmd::SET_OPTIONS).is_empty(), "{name}");
                assert_eq!(sim.state().options, options, "{name}");
            }
        }

        /// Nothing is put aside for a page that never went, nor "worked"
        /// taken for a keyboard nothing was tried on; and a record from a
        /// backup file, which can be edited, is no word of this keyboard's.
        #[test]
        fn settings_that_were_never_sent_leave_nothing_behind() {
            let dir = TempDir::new("actor-own-settings-busy");
            let (mut a, sim) = ff13_actor(&dir.0);
            let key = info(&a).trial.unwrap().key;
            a.handle(Request::ConfirmFirmware("1.10".into()));
            a.trial_try(key.clone(), Some(SETTINGS)).unwrap();
            let worked = crate::trial::StepAnswer::Worked;
            assert!(a.trial_answer(&key, SETTINGS, worked).is_err());
            assert!(!a.trials.keyboards.get(&key).is_some_and(|t| t.unlocked.contains(&SETTINGS)));
            sim.state().busy = true;
            assert!(call(&mut a, |reply| Request::TrySettings { reply }).is_err());
            assert!(a.settings_aside().is_none() && page(&sim).is_none());
            sim.state().busy = false;

            let s =
                KeyboardSettings { lock_windows_key: true, response_level: 4, ..KeyboardSettings::driver_default() };
            let mut record = KeyboardSettingsRecord::default();
            record.models.insert("board-aks075".into(), StoredKeyboardSettings { settings: s, written_ms: Some(5) });
            call(&mut a, |r| Request::ImportKeyboardSettings(record, r)).unwrap();
            call(&mut a, |reply| Request::TrySettings { reply }).unwrap();
            a.trial_answer(&key, SETTINGS, worked).unwrap();
            a.run_settings_back(Instant::now());
            assert_eq!(page(&sim), Some((2, 2)), "its maker's own, not the file's");
            // Written by the user, a lock in it is left out all the same.
            write_own(&mut a, s).unwrap();
            assert_eq!(sim.state().settings.map(|p| (p[2], p[3], p[4], p[5], p[8])), Some((0, 0, 0, 0, 4)));
        }

        /// The sleep time shows only over the radio: the cable is out while
        /// the user looks, and may be when they answer or close the app.
        #[test]
        fn settings_put_aside_go_back_when_the_cable_does() {
            let dir = TempDir::new("actor-own-settings-cable");
            let (mut a, sim) = ff13_actor(&dir.0);
            let key = info(&a).trial.unwrap().key;
            a.handle(Request::ConfirmFirmware("1.10".into()));
            let start = |a: &mut Actor| {
                a.trial_try(key.clone(), Some(SETTINGS)).unwrap();
                call(a, |reply| Request::TrySettings { reply }).unwrap();
            };
            let later = || Instant::now() + CLOCK_SETTLE;

            // "Didn't work" said over the radio: back all the same, though
            // the way of writing is locked again.
            start(&mut a);
            cable(&mut a, false);
            a.trial_answer(&key, SETTINGS, crate::trial::StepAnswer::Failed(crate::trial::FailedHow::Nothing)).unwrap();
            a.run_settings_back(later());
            assert_eq!(page(&sim), Some((1, 2)), "nobody to write to");
            cable(&mut a, true);
            // The guide still shows the step.
            a.trial_try(key.clone(), Some(SETTINGS)).unwrap();
            a.run_settings_back(later());
            assert_eq!(page(&sim), Some((2, 2)));
            a.trial_try(key.clone(), None).unwrap();
            let mine = KeyboardSettings::driver_default();
            assert_eq!(write_own(&mut a, mine), Err("not tried on this keyboard yet: settings".into()));

            // A keyboard that opens no session: tried again and again, soon and
            // then now and then, for as long as it takes; the card says so.
            start(&mut a);
            sim.state().busy = true;
            a.trial_try(key.clone(), None).unwrap();
            let failed = |a: &Actor| a.settings_back.as_ref().map(|b| (b.failed, b.sent));
            for n in 1..=4 {
                a.run_settings_back(later() + SETTINGS_BACK_LATER);
                assert_eq!(failed(&a), Some((n, 0)));
            }
            let due = a.settings_back.as_ref().and_then(|b| b.due).expect("not given up");
            assert!(due.saturating_duration_since(Instant::now()) > SETTINGS_BACK_RETRY, "now and then from then on");
            a.enumerate();
            assert_eq!(info(&a).trial.unwrap().settings, Some(crate::dto::SettingsTry::Waiting));
            sim.state().busy = false;
            a.run_settings_back(later() + SETTINGS_BACK_LATER);
            assert_eq!(page(&sim), Some((2, 2)));
            assert!(a.settings_back.is_none() && a.settings_aside().is_none());

            // One that says it got something else: a page that went is not
            // sent for ever, and is kept for the next connection.
            start(&mut a);
            sim.state().garbles = true;
            a.trial_try(key.clone(), None).unwrap();
            let sent = |sim: &kb_core::sonix::sim::Sim| sim.state().ops.iter().filter(|op| **op == 0x17).count();
            let before = sent(&sim);
            for _ in 0..6 {
                a.run_settings_back(later() + SETTINGS_BACK_LATER);
                a.enumerate();
            }
            assert_eq!(sent(&sim) - before, usize::from(SETTINGS_BACK_SOON));
            assert_eq!(failed(&a), Some((3, 3)));
            assert!(a.settings_aside().is_some());
            assert_eq!(info(&a).trial.unwrap().settings, Some(crate::dto::SettingsTry::Waiting));
            assert_eq!(page(&sim), Some((1, 2)));
            // Another keyboard was on the cable for a while: this one being
            // there again is enough.
            a.settings_back.as_mut().unwrap().key = "another@1.00".into();
            a.enumerate();
            assert_eq!(failed(&a), Some((0, 0)));
            drop(a);

            // Keymotion starts again with the keyboard on its cable.
            let (mut a, sim) = ff13_actor(&dir.0);
            assert_eq!(page(&sim), None);
            a.run_settings_back(later());
            assert_eq!(page(&sim), Some((2, 2)));
            assert!(a.settings_aside().is_none() && Trials::load(&dir.0).keyboards[&key].settings_before.is_none());
        }

        /// An actor whose only keyboard is the AK980 PRO behind its 2.4 GHz
        /// receiver (`rx980`), and that keyboard.
        fn receiver_actor(dir: &Path, faults: &str) -> (Actor, kb_core::receiver::sim::Sim) {
            let board = SimBoard::new("rx980", faults).unwrap();
            let rx = board.receiver().expect("the receiver board").clone();
            rx.state().wait = Duration::from_millis(20);
            let mut a = Actor::new(
                Ui(None),
                Arc::new(Mutex::new(Snapshot::default())),
                LedCalibration::RAW,
                ClockSettings::default(),
                Keymaps::default(),
                MacroRecord::default(),
                Some(dir.to_path_buf()),
            );
            a.ports = Ports::Sim(board);
            a.programs = || None;
            a.enumerate();
            (a, rx)
        }

        /// How far the key codes go comes with the keyboard, for the
        /// connection it is on; where Windows doesn't say, nothing is said.
        #[test]
        fn the_keyboard_says_how_far_its_key_codes_go() {
            for (board, key) in [("aa769", 0x65), ("aa8802", 0xFF)] {
                let dir = TempDir::new("actor-reach");
                let (a, _) = actor_on(board, &dir.0, "", |_| {});
                let k = info(&a);
                assert_eq!((k.top_key, k.top_media), (Some(key), Some(0x33C)), "{board}");
            }
            let dir = TempDir::new("actor-reach");
            let k = info(&receiver_actor(&dir.0, "").0);
            assert_eq!((k.top_key, k.top_media), (Some(0xFF), Some(0x33C)), "the receiver's own report");
            // Over Bluetooth the simulator has no descriptor to give.
            let (mut a, _) = actor(&dir.0, "unplugged");
            let radio = crate::sim::SimRadio { cable: false, bluetooth: Some(true) };
            call(&mut a, |r| Request::SimRadio(radio, r)).unwrap();
            a.enumerate();
            let k = info(&a);
            assert_eq!(k.connection, crate::dto::Connection::Bluetooth);
            assert_eq!((k.top_key, k.top_media), (None, None));
        }

        /// The commands the simulated receiver got, in order.
        fn sent(rx: &kb_core::receiver::sim::Sim) -> Vec<u8> {
            rx.state().sent.iter().map(|w| w[1]).collect()
        }

        #[test]
        fn the_keyboard_behind_the_receiver_is_asked_and_shown() {
            let dir = TempDir::new("actor-receiver");
            let (mut a, rx) = receiver_actor(&dir.0, "");
            let k = info(&a);
            assert_eq!(
                (k.connection, k.link),
                (crate::dto::Connection::Dongle, Some(crate::dto::ReceiverLink::Checking))
            );
            assert_eq!(k.battery, None, "no reading from elsewhere stands in");
            a.run_receiver_due(Instant::now());
            a.enumerate();
            let k = info(&a);
            assert_eq!(k.link, Some(crate::dto::ReceiverLink::Answering));
            assert_eq!(k.firmware.as_deref(), Some("1.06"));
            assert_eq!(k.battery.map(|b| b.percent), Some(100));
            assert!(k.features.contains(&crate::dto::Feature::Battery));
            assert_eq!(sent(&rx), vec![0x02, 0x20], "who it is, then its battery");
            // The reading is kept for the cable.
            assert_eq!(a.last_battery.get("ajazz-ak980-pro").map(|b| b.percent), Some(100));
        }

        /// Which comes first when an untried keyboard is on the cable too.
        #[test]
        fn the_keyboard_behind_the_receiver_keeps_its_place_unless_a_test_is_under_way() {
            let dir = TempDir::new("actor-receiver-first");
            let (mut a, _rx) = receiver_actor(&dir.0, "");
            assert!(!a.receiver_first(), "it hasn't answered yet");
            a.run_receiver_due(Instant::now());
            assert!(a.receiver_first());
            // Another brand's keyboard behind a receiver with the same ids.
            let link = a.receiver.as_mut().unwrap();
            let ours = link.identity.expect("it said who it is");
            link.identity = Some(kb_core::receiver::Identity { pid: 0x800A, ..ours });
            assert!(!a.receiver_first());

            let dir = TempDir::new("actor-testing");
            let (mut a, _sim) = actor_on("aa8802", &dir.0, "", |_| {});
            assert!(!a.testing(), "nothing tried yet");
            let key = info(&a).trial.unwrap().key;
            let step = |s| Request::TrialTry { key: key.clone(), step: s, reply: mpsc::channel().0 };
            a.handle(step(Some(UnlockStep::Effect)));
            assert!(a.testing());
            a.step_done(UnlockStep::Effect);
            a.handle(step(None));
            assert!(!a.testing());
            a.trial_answer(&key, UnlockStep::Effect, crate::trial::StepAnswer::Worked).unwrap();
            assert!(a.testing(), "what worked stays in use");
        }

        #[test]
        fn writes_over_the_receiver_wait_for_the_registry_and_the_model_file() {
            let dir = TempDir::new("actor-receiver-writes");
            let (mut a, rx) = receiver_actor(&dir.0, "");
            a.run_receiver_due(Instant::now());
            for (by, offered) in [
                (FeatureId::LightingEffect, kb_features::offered_on(FeatureId::LightingEffect, ConnectionKind::Dongle)),
                (FeatureId::Clock, kb_features::offered_on(FeatureId::Clock, ConnectionKind::Dongle)),
            ] {
                let r = if by == FeatureId::Clock {
                    call(&mut a, Request::SyncClock).map(|_| ())
                } else {
                    call(&mut a, |r| Request::ApplyEffect(settings(), None, by, r))
                };
                if offered {
                    // Verified over the receiver (K4): it goes, and the
                    // keyboard behind the receiver holds it.
                    assert_eq!(r, Ok(()), "{by:?}");
                } else {
                    assert_eq!(r, Err(crate::receiver::ERR_NOT_OFFERED.into()), "{by:?}");
                }
            }
            // Profiles, by-app profiles and agents load effects too: never
            // over the receiver.
            for by in [FeatureId::Profiles, FeatureId::ProfilesByApp, FeatureId::Agents] {
                let r = call(&mut a, |r| Request::ApplyEffect(settings(), None, by, r));
                assert_eq!(r, Err(crate::receiver::ERR_NOT_OFFERED.into()), "{by:?}");
            }
            if kb_features::offered_on(FeatureId::Clock, ConnectionKind::Dongle) {
                assert!(rx.state().clock.is_some(), "the clock went through the receiver");
            }
            if kb_features::offered_on(FeatureId::LightingEffect, ConnectionKind::Dongle) {
                let mode = rx.state().effect.map(|e| e.mode);
                assert_eq!(mode, Some(settings().mode), "the effect went through the receiver");
            }
            if !kb_features::offered_on(FeatureId::Clock, ConnectionKind::Dongle)
                && !kb_features::offered_on(FeatureId::LightingEffect, ConnectionKind::Dongle)
            {
                assert_eq!(sent(&rx), vec![0x02, 0x20], "nothing but the two reads went out");
                let st = rx.state();
                assert_eq!((st.clock, st.effect), (None, None));
            }
        }

        #[test]
        fn a_keyboard_off_the_radio_shows_silent_until_its_notice() {
            let dir = TempDir::new("actor-receiver-away");
            let (mut a, rx) = receiver_actor(&dir.0, "away");
            a.run_receiver_due(Instant::now());
            a.enumerate();
            let k = info(&a);
            assert_eq!((k.link, k.battery, k.firmware), (Some(crate::dto::ReceiverLink::Silent), None, None));
            assert_eq!(sent(&rx), vec![0x02, 0x02], "asked twice");
            rx.state().join();
            a.run_receiver_due(Instant::now());
            a.enumerate();
            assert_eq!(info(&a).link, Some(crate::dto::ReceiverLink::Answering));
        }

        #[test]
        fn nothing_goes_to_the_receiver_while_another_program_talks_to_the_keyboard() {
            let dir = TempDir::new("actor-receiver-conflict");
            let (mut a, rx) = receiver_actor(&dir.0, "");
            a.programs = || Some(Conflict::AjazzDriver);
            a.run_receiver_due(Instant::now());
            rx.state().join();
            a.run_receiver_due(Instant::now());
            assert!(sent(&rx).is_empty());
            assert!(call(&mut a, Request::SyncClock).is_err(), "the clock waits for the other program too");
            assert!(sent(&rx).is_empty());
        }

        /// Konu 5b.1: the Bluetooth keyboard's state follows the events
        /// (here the simulator's, the path Windows' take), with no scan: it
        /// connects (battery read at once), goes away (said so, no reading
        /// counted as now), and the cable is preferred whenever it is in.
        #[test]
        fn bluetooth_follows_the_events_and_the_cable_comes_first() {
            use crate::sim::SimRadio;
            let dir = TempDir::new("actor-bluetooth");
            let (mut a, _sim) = actor(&dir.0, "unplugged");
            assert!(a.shared.lock().unwrap().keyboards.is_empty(), "nothing on the cable, nothing paired");
            let shown = |a: &Actor| {
                let snap = a.shared.lock().unwrap();
                snap.keyboards.iter().min_by_key(|k| k.focus_rank()).cloned()
            };
            call(&mut a, |r| Request::SimRadio(SimRadio { cable: false, bluetooth: Some(true) }, r)).unwrap();
            a.enumerate();
            let k = shown(&a).expect("the Bluetooth keyboard");
            assert_eq!((k.connection, k.ble_connected), (crate::dto::Connection::Bluetooth, true));
            assert_eq!(k.battery.as_ref().map(|b| b.percent), Some(87), "read as it connected");
            assert_eq!(k.features, vec![crate::dto::Feature::Battery]);
            // Another channel, asleep or off: still listed, said so.
            call(&mut a, |r| Request::SimRadio(SimRadio { cable: false, bluetooth: Some(false) }, r)).unwrap();
            a.enumerate();
            let k = shown(&a).expect("still listed");
            assert_eq!((k.connection, k.ble_connected), (crate::dto::Connection::Bluetooth, false));
            assert!(k.features.is_empty());
            // The cable comes back: it is the one shown.
            call(&mut a, |r| Request::SimRadio(SimRadio { cable: true, bluetooth: Some(false) }, r)).unwrap();
            a.enumerate();
            assert_eq!(shown(&a).unwrap().connection, crate::dto::Connection::Usb);
            assert!(a.ble_watch.is_none(), "the simulator never starts Windows' watch");
        }

        /// The log has the keyboards by model, and nothing of the user's
        /// other Bluetooth devices.
        #[test]
        fn the_log_names_no_bluetooth_device() {
            let dir = TempDir::new("actor-bluetooth-log");
            let (mut a, _sim) = actor(&dir.0, "unplugged");
            let peer = |name: &str, address, connected| BlePeer {
                name: name.into(),
                address,
                address_text: String::new(),
                connected,
            };
            let lines = crate::logging::file_lines(|| {
                for on in [true, false] {
                    a.handle(Request::BlePeers(vec![
                        peer("Ayşe's phone", 1, on),
                        peer("Hearing aid L", 2, on),
                        peer("AK980 PRO-1", 3, on),
                    ]));
                    a.enumerate();
                }
            });
            assert!(!lines.contains("Ayşe") && !lines.contains("Hearing aid"), "{lines}");
            let told = |what: &str| lines.contains(&format!(":Bluetooth\", \"{what}\")]"));
            assert!(told("here") && told("away"), "{lines}");
        }

        /// The settings page is the "04 xx" family's: an "AA" keyboard on
        /// the cable gets nothing written, and nothing is recorded.
        #[test]
        fn keyboard_settings_are_refused_where_the_page_is_unknown() {
            let dir = TempDir::new("actor-kbset");
            let (mut a, sim) = actor(&dir.0, "");
            let before = sim.state().packets.len();
            let s = KeyboardSettings { lock_windows_key: true, ..KeyboardSettings::driver_default() };
            let e = call(&mut a, |reply| Request::WriteKeyboardSettings {
                settings: s,
                by: FeatureId::KeyboardSettings,
                reply,
            });
            assert_eq!(e, Err("this keyboard has no known settings page".into()));
            assert_eq!(sim.state().packets.len(), before, "nothing sent");
            assert!(a.keyboard_settings.models.is_empty());
            // A backup's records replace this computer's, marked as not written here.
            let mut record = KeyboardSettingsRecord::default();
            record.models.insert("ajazz-ak980-pro".into(), StoredKeyboardSettings { settings: s, written_ms: Some(5) });
            call(&mut a, |r| Request::ImportKeyboardSettings(record, r)).unwrap();
            let stored = a.shared.lock().unwrap().keyboard_settings.models["ajazz-ak980-pro"];
            assert_eq!((stored.settings, stored.written_ms), (s, None));
            assert_eq!(
                settings::load_keyboard_settings(&dir.0).models["ajazz-ak980-pro"].written_ms,
                None,
                "on disk too"
            );
        }

        #[test]
        fn the_keyboard_is_listed_read_and_backed_up_with_its_own_battery() {
            let dir = TempDir::new("actor-listed");
            let (mut a, sim) = actor(&dir.0, "");
            let k = info(&a);
            assert_eq!((k.record_id.as_str(), k.firmware.as_deref()), (RECORD, Some("3.01")));
            let status = k.aa_status.clone().expect("read when it appeared");
            assert_eq!(status.read_only, None);
            assert!(status.backup.as_deref().is_some_and(|f| f.starts_with("aa-8039-0301-")));
            assert_eq!(k.device.as_ref().and_then(|d| d.battery), Some(100));
            assert_eq!(k.battery.as_ref().map(|b| b.percent), Some(100), "the keyboard's own report");
            assert_eq!(writes(&sim), 0, "nothing written by connecting");
            assert!(a.shared.lock().unwrap().aa_diagnostics.iter().any(|l| l == "writes: allowed"));
            let json = serde_json::to_value(&k).unwrap();
            assert_eq!(json["aaStatus"]["readOnly"], serde_json::Value::Null);
            assert!(json["aaStatus"].get("liveArmed").is_none() && json["device"].get("updatePending").is_none());
            assert_eq!(json["aaStatus"]["otherProgramSuspected"], false);

            // An older Bluetooth reading never stands in on the cable.
            a.last_battery.insert("ajazz-ak980-pro".into(), Battery { percent: 12, read_at_ms: 1 });
            a.enumerate();
            assert_eq!(info(&a).battery.map(|b| b.percent), Some(100));
            let dir = TempDir::new("actor-silent");
            let (mut a, _) = actor(&dir.0, "silent");
            a.last_battery.insert("ajazz-ak980-pro".into(), Battery { percent: 12, read_at_ms: 1 });
            a.enumerate();
            let k = info(&a);
            assert_eq!(k.battery, None, "no report: no battery, not the old reading");
            let why =
                |k: &KeyboardInfo| k.feature_states.iter().find(|s| s.id == FeatureId::LightingEffect).unwrap().reason;
            assert_eq!(why(&k), Some(Reason::NoResponse));
            assert!(matches!(k.aa_status.unwrap().read_only, Some(crate::dto::ReadOnlyReason::NotSane { .. })));
            // One that answered, and not as expected, is no silent keyboard.
            let dir = TempDir::new("actor-insane");
            let (a, _) = actor(&dir.0, "insane");
            assert_eq!(why(&info(&a)), Some(Reason::Error));
            let parts = |a: &Actor| a.shared.lock().unwrap().day_notes.read_only.clone();
            assert!(!parts(&a).is_empty(), "and the day's counts have the part");
            let dir = TempDir::new("actor-sane");
            let (a, _) = actor(&dir.0, "");
            assert!(parts(&a).is_empty());
        }

        #[test]
        fn an_untested_model_takes_a_write_only_while_its_guide_step_is_open_or_worked() {
            use crate::trial::{FailedHow, Standing, StepAnswer, Trials};
            let dir = TempDir::new("actor-trial");
            let (mut a, sim) = actor_on("aa8802", &dir.0, "", |_| {});
            let k = info(&a);
            let trial = k.trial.clone().expect("a model nobody tried");
            assert_eq!((trial.standing, trial.key.as_str()), (Standing::Untested, "ajazz-ak980-v2-pro@1.29"));
            assert!(trial.open.is_empty() && trial.trying.is_none());
            let reason = |k: &KeyboardInfo, f: FeatureId| k.feature_states.iter().find(|s| s.id == f).unwrap().reason;
            assert_eq!(reason(&k, FeatureId::Macros), Some(Reason::Untested));
            assert_eq!(reason(&k, FeatureId::Mirror), None, "reading stays free");
            assert_eq!(reason(&k, FeatureId::Profiles), Some(Reason::Untested), "nothing it writes through is open");
            let notes = a.shared.lock().unwrap().day_notes.clone();
            assert!(notes.seen.iter().any(|v| v.starts_with("untested/0C45:8802/1.29/usb/")), "{:?}", notes.seen);
            assert!(notes.feature_map.contains(&(FeatureId::Macros, "ajazz-ak980-v2-pro/1.29/usb:untested".into())));

            // Locked first, before the firmware question.
            let e = call(&mut a, |r| Request::ApplyEffect(settings(), None, FeatureId::LightingEffect, r)).unwrap_err();
            assert_eq!(e, "not tried on this keyboard yet: effect");
            assert_eq!(writes(&sim), 0);

            // The guide shows the step: open for the session, the usual
            // question still asked once.
            let key = trial.key.clone();
            call(&mut a, |reply| Request::TrialTry { key: key.clone(), step: Some(UnlockStep::Effect), reply })
                .unwrap();
            a.enumerate();
            assert_eq!(info(&a).trial.unwrap().trying, Some(UnlockStep::Effect));
            assert_eq!(reason(&info(&a), FeatureId::LightingEffect), None);
            let map = crate::catch::feature_map(&info(&a));
            assert!(
                map.contains(&(FeatureId::LightingEffect, "ajazz-ak980-v2-pro/1.29/usb:untested".into())),
                "a step only being tried is not on the map: {map:?}"
            );
            let e = call(&mut a, |r| Request::ApplyEffect(settings(), None, FeatureId::LightingEffect, r)).unwrap_err();
            assert_eq!(e, "untested keyboard firmware 1.29");
            a.handle(Request::ConfirmFirmware("1.29".into()));
            call(&mut a, |r| Request::ApplyEffect(settings(), None, FeatureId::LightingEffect, r)).unwrap();
            assert_eq!(sim.state().effect[0], 2);
            // Only that step: per-key colours stay locked.
            let e = call(&mut a, |reply| Request::ApplyPerKey {
                colors: vec![(1, [1, 2, 3])],
                brightness: 5,
                by: FeatureId::LightingPerKey,
                reply,
            })
            .unwrap_err();
            assert_eq!(e, "not tried on this keyboard yet: perKey");

            // "Worked" keeps it open, on this computer too.
            call(&mut a, |reply| Request::TrialAnswer {
                key: key.clone(),
                step: UnlockStep::Effect,
                answer: StepAnswer::Worked,
                reply,
            })
            .unwrap();
            call(&mut a, |reply| Request::TrialTry { key: key.clone(), step: None, reply }).unwrap();
            a.enumerate();
            assert_eq!(info(&a).trial.unwrap().open, [UnlockStep::Effect]);
            call(&mut a, |r| Request::ApplyEffect(settings(), None, FeatureId::LightingEffect, r)).unwrap();
            assert!(Trials::load(&dir.0).keyboards[&key].unlocked.contains(&UnlockStep::Effect));
            assert_eq!(reason(&info(&a), FeatureId::Profiles), None, "a profile's lighting part is open now");

            // "Didn't work" locks the step again once the guide leaves it;
            // until then its owner can think again and save.
            call(&mut a, |reply| Request::TrialTry { key: key.clone(), step: Some(UnlockStep::Macros), reply })
                .unwrap();
            let answer = StepAnswer::Failed(FailedHow::Stuck);
            call(&mut a, |reply| Request::TrialAnswer { key: key.clone(), step: UnlockStep::Macros, answer, reply })
                .unwrap();
            a.enumerate();
            let t = info(&a).trial.unwrap();
            assert_eq!((t.trying, t.failed.as_slice()), (Some(UnlockStep::Macros), &[UnlockStep::Macros][..]));
            call(&mut a, |reply| Request::TrialTry { key: key.clone(), step: None, reply }).unwrap();
            a.enumerate();
            let t = info(&a).trial.unwrap();
            assert_eq!((t.trying, t.open.as_slice()), (None, &[UnlockStep::Effect][..]));

            // A step for another keyboard is refused.
            assert!(call(&mut a, |reply| Request::TrialTry {
                key: "other@1.00".into(),
                step: Some(UnlockStep::Keymap),
                reply
            })
            .is_err());

            // The answers come back after a restart.
            let (a2, _) = actor_on("aa8802", &dir.0, "", |_| {});
            assert_eq!(info(&a2).trial.unwrap().open, [UnlockStep::Effect]);
        }

        #[test]
        fn an_untested_model_takes_no_live_light_until_it_is_open() {
            let dir = TempDir::new("actor-trial-live");
            let (mut a, sim) = actor_on("aa8802", &dir.0, "", |_| {});
            a.handle(Request::SetLive(
                Some(LiveFrame { colors: vec![(1, [255, 0, 0])], level: 1.0 }),
                FeatureId::Music,
            ));
            let before = sim.state().packets.len();
            a.send_live();
            a.send_live();
            assert_eq!(sim.state().packets.len(), before, "no live frame went out");
            let key = info(&a).trial.unwrap().key;
            call(&mut a, |reply| Request::TrialTry { key, step: Some(UnlockStep::Live), reply }).unwrap();
            a.send_live();
            assert!(sim.state().packets.len() > before, "the guide's live step lets it through");
        }

        /// What owners saw work goes without the guide and without the
        /// firmware question; the keys of the V2 PRO, which nobody has yet
        /// seen work twice, still wait.
        #[test]
        fn what_owners_saw_work_is_written_without_being_asked() {
            use crate::trial::{FailedHow, StepAnswer};
            let dir = TempDir::new("actor-proven");
            let (mut a, sim) = actor_on("aa8802", &dir.0, "", |_| {});
            crate::trial::NO_PROOFS.set(false);
            a.enumerate();
            let k = info(&a);
            let trial = k.trial.expect("its keys are still to be tried");
            assert!(trial.open.contains(&UnlockStep::Effect) && !trial.open.contains(&UnlockStep::Keymap));
            assert_eq!(trial.open, trial.proven);
            let ask = k.ask.expect("asked once, after the first save");
            assert_eq!((ask.key.as_str(), ask.steps.contains(&UnlockStep::Effect)), (trial.key.as_str(), true));
            assert!(ask.closes);
            call(&mut a, |r| Request::ApplyEffect(settings(), None, FeatureId::LightingEffect, r)).unwrap();
            assert_eq!(sim.state().effect[0], 2);
            call(&mut a, Request::SyncClock).unwrap();
            let key_a = Sim::model().geometry.as_ref().unwrap().keys.iter().find(|k| k.id == "a").unwrap().led;
            let e = call(&mut a, |reply| Request::ApplyKeymap {
                layer: Layer::Base,
                entries: vec![(key_a, KeyAction::key(0x05))],
                base: None,
                check_keys: true,
                by: FeatureId::Keymap,
                reply,
            })
            .unwrap_err();
            assert_eq!(e, "not tried on this keyboard yet: keymap");
            // "No" closes it on this computer.
            let answer = StepAnswer::Failed(FailedHow::Other);
            call(&mut a, |reply| Request::TrialAnswer { key: ask.key, step: UnlockStep::Effect, answer, reply })
                .unwrap();
            a.enumerate();
            assert!(!info(&a).ask.unwrap().steps.contains(&UnlockStep::Effect));
            let e = call(&mut a, |r| Request::ApplyEffect(settings(), None, FeatureId::LightingEffect, r)).unwrap_err();
            assert_eq!(e, "not tried on this keyboard yet: effect");
            // The guide has that step again: it is the way back.
            let trial = info(&a).trial.unwrap();
            assert!(!trial.proven.contains(&UnlockStep::Effect) && trial.failed.contains(&UnlockStep::Effect));
        }

        /// What owners' results opened and somebody uses stays open for them
        /// when a later version takes the results back. For saves from before,
        /// the app's own records tell; not where only the guide can have made
        /// them: there the answer counts.
        #[test]
        fn what_was_saved_before_stays_open_when_its_proof_goes() {
            use crate::trial::{FailedHow, StepAnswer, NO_PROOFS};
            let dir = TempDir::new("actor-used-before");
            let (mut a, _) = actor_on("aa-he80", &dir.0, "", |_| {});
            let usb = a.usb.as_ref().unwrap();
            let (record, key) = (usb.record_id.clone(), crate::trial::key(&usb.model.id, a.usb_firmware));
            let led = usb.model.geometry.as_ref().unwrap().keys.iter().find(|k| k.hid == 4).unwrap().led;
            // A key saved by 1.4.2, which never heard whether it was right.
            a.keymaps.models.entry(record).or_default().base.written_ms = Some(5);
            let state = |a: &Actor| {
                let t = info(a).trial.unwrap();
                (t.open, t.used, t.proven)
            };
            // No owner saw this keyboard work (`actor_on`): the guide's save.
            a.enumerate();
            assert_eq!(state(&a), (vec![], vec![], vec![]), "never confirmed, so not opened");

            NO_PROOFS.set(false);
            a.enumerate();
            assert_eq!(Trials::load(&dir.0).keyboards[&key].used, [UnlockStep::Keymap].into());
            NO_PROOFS.set(true);
            a.enumerate();
            let key_step = vec![UnlockStep::Keymap];
            assert_eq!(state(&a), (key_step.clone(), key_step.clone(), vec![]), "its keys alone");
            call(&mut a, |reply| Request::ApplyKeymap {
                layer: Layer::Base,
                entries: vec![(led, KeyAction::key(0x05))],
                base: None,
                check_keys: false,
                by: FeatureId::Keymap,
                reply,
            })
            .expect("without the guide, and without the question about its firmware");

            // "Skip" in the guide takes nothing away; "Didn't work" does.
            a.trial_answer(&key, UnlockStep::Keymap, StepAnswer::Skipped).unwrap();
            a.enumerate();
            assert_eq!(state(&a).0, key_step);
            a.trial_answer(&key, UnlockStep::Keymap, StepAnswer::Failed(FailedHow::Wrong)).unwrap();
            a.enumerate();
            assert!(state(&a).0.is_empty());
            drop(a);
            let (a, _) = actor_on("aa-he80", &dir.0, "", |_| {});
            assert!(state(&a).0.is_empty(), "after a restart too");
        }

        /// From now on each save tells, but for those of the guide's step and
        /// of what the user answered for: there the answer alone counts.
        #[test]
        fn what_is_saved_here_stays_open_when_its_proof_goes() {
            use crate::trial::{StepAnswer, NO_PROOFS};
            const EFFECT: UnlockStep = UnlockStep::Effect;
            let dir = TempDir::new("actor-used");
            let (mut a, _) = actor_on("aa8802", &dir.0, "", |_| {});
            let key = info(&a).trial.unwrap().key;
            let open = |a: &Actor| info(a).trial.unwrap().open;
            let save = |a: &mut Actor, by| call(a, |r| Request::ApplyEffect(settings(), None, by, r));
            a.handle(Request::ConfirmFirmware("1.29".into()));
            a.trial_try(key.clone(), Some(EFFECT)).unwrap();
            save(&mut a, FeatureId::LightingEffect).unwrap();
            a.trial_answer(&key, EFFECT, StepAnswer::Worked).unwrap();
            a.trial_try(key.clone(), None).unwrap();
            save(&mut a, FeatureId::LightingEffect).unwrap();
            a.enumerate();
            assert_eq!(open(&a), [EFFECT]);
            a.trial_answer(&key, EFFECT, StepAnswer::Skipped).unwrap();
            a.enumerate();
            assert!(open(&a).is_empty(), "\"Skip\" closes what only the answer opened");

            // Open because owners saw it work, and saved, whoever asked.
            NO_PROOFS.set(false);
            a.enumerate();
            save(&mut a, FeatureId::ProfilesByApp).unwrap();
            let kept = Trials::load(&dir.0).keyboards[&key].clone();
            assert!(kept.used == [EFFECT].into() && kept.unlocked.is_empty());
            a.enumerate();
            assert!(info(&a).trial.unwrap().used.is_empty(), "owners' results open it, as long as they stand");
            drop(a);
            let (a, _) = actor_on("aa8802", &dir.0, "", |_| {});
            assert_eq!(open(&a), [EFFECT]);
        }

        #[test]
        fn a_known_model_on_a_new_firmware_has_no_lock() {
            let dir = TempDir::new("actor-trial-b");
            let (a, _) = actor(&dir.0, "");
            let t = info(&a).trial.expect("3.01 is a firmware nobody tried");
            assert_eq!(t.standing, crate::trial::Standing::NewFirmware);
            assert_eq!(
                t.open.len(),
                UnlockStep::ALL.len() - 2,
                "all but its own settings, and it has no extra effects"
            );
            let states = info(&a).feature_states;
            let locked: Vec<_> = states.iter().filter(|s| s.reason == Some(Reason::Untested)).map(|s| s.id).collect();
            assert_eq!(locked, [FeatureId::KeyboardSettings]);
        }

        #[test]
        fn an_unknown_aa_keyboard_has_its_identity_read_only_when_asked() {
            let dir = TempDir::new("actor-identity");
            let (mut a, sim) = actor_on("aa-unknown", &dir.0, "", |_| {});
            let unsupported = a.shared.lock().unwrap().unsupported.clone();
            assert_eq!(unsupported.len(), 1);
            let u = &unsupported[0];
            assert_eq!((u.id.as_str(), u.ajazz_name.as_deref(), u.firmware.as_str()), ("0C45:8047:usb", None, "1.19"));
            assert!(u.aa_shaped && u.ajazz && !u.receiver && u.identity.is_none());
            assert_eq!(sim.state().packets.len(), 0, "nothing is sent to it by itself");
            let notes = a.shared.lock().unwrap().day_notes.clone();
            assert_eq!(notes.keyboard, crate::usage::tally::Keyboard::Unknown);
            assert_eq!(notes.unsupported, ["0C45:8047"]);
            assert!(
                notes
                    .seen
                    .iter()
                    .any(|v| v.starts_with("unknown/0C45:8047/1.19/usb/") && v.ends_with("AJAZZ_TEST_BOARD")),
                "{:?}",
                notes.seen
            );

            let id = u.id.clone();
            let i = call(&mut a, |reply| Request::ReadIdentity { id: id.clone(), reply }).unwrap();
            assert_eq!(
                (i.model_code, i.maker_code, i.ajazz_name.as_deref(), i.maker.as_deref()),
                (18, 1, Some("MK87"), Some("AJAZZ"))
            );
            assert_eq!(sim.state().packets.len(), 1, "the one read");
            a.enumerate();
            let u = a.shared.lock().unwrap().unsupported[0].clone();
            assert_eq!(u.identity.map(|i| i.model_code), Some(18));
            let text = a.describe_unsupported(&id).unwrap();
            assert!(text.contains("In AJAZZ's list: no"), "{text}");
            assert!(
                text.contains("Fingerprint: ") && text.contains("Identity (read with the user's go-ahead"),
                "{text}"
            );
            assert!(call(&mut a, |reply| Request::ReadIdentity { id: "0C45:9999:usb".into(), reply }).is_err());
        }

        /// Recognised, and nothing sent to it until its owner sends its
        /// details; then questions only, and the answers in the text.
        #[test]
        fn a_keyboard_of_a_known_family_is_asked_only_with_its_details() {
            for (name, id, tells) in
                [("shinetek-other", "1A2C:A036:usb", true), ("sparklink-other", "1CA6:5405:usb", true)]
            {
                let dir = TempDir::new("actor-kind");
                let (mut a, _) = actor_on(name, &dir.0, "", |_| {});
                let received = |a: &Actor| match &a.ports {
                    Ports::Sim(b) => b.kind().expect("a keyboard of a new family").received(),
                    Ports::Hid(_) => unreachable!("simulated"),
                };
                for _ in 0..3 {
                    a.enumerate();
                    a.send_mirror();
                    a.send_live();
                }
                let u = a.shared.lock().unwrap().unsupported.clone();
                assert_eq!((u.len(), u[0].id.as_str(), u[0].known_kind, u[0].tells_itself), (1, id, true, tells));
                assert!(a.shared.lock().unwrap().keyboards.is_empty() && !u[0].aa_shaped);
                let page = u[0].makers_page.as_deref().expect("one of AJAZZ's");
                assert!(crate::notify::makers_page(page), "{page}");
                assert!(call(&mut a, |reply| Request::ReadIdentity { id: id.into(), reply }).is_err());
                let before = a.describe_unsupported(id).unwrap();
                assert!(before.contains("Command family: ") && !before.contains("Asked with"), "{before}");
                assert_eq!(received(&a), 0, "{name}: nothing by itself");

                // Another program at the keyboard: not asked, and the text
                // says why.
                a.programs = || Some(Conflict::AjazzDriver);
                assert!(call(&mut a, |reply| Request::AskUnsupported { id: id.into(), reply }).is_err());
                assert!(a.describe_unsupported(id).unwrap().contains("Not asked what it is: another program"));
                // AJAZZ's music helper talks to its Shinetek keyboards alone.
                a.programs = || Some(Conflict::AjazzMusic);
                let _ = call(&mut a, |reply| Request::AskUnsupported { id: id.into(), reply });
                let text = a.describe_unsupported(id).unwrap();
                assert_eq!(text.contains("what it is: another program"), name.starts_with("shinetek"), "{text}");
                a.programs = || None;
                let asked = call(&mut a, |reply| Request::AskUnsupported { id: id.into(), reply });
                assert_eq!((asked.is_ok(), received(&a) > 0), (tells, tells), "{name}: {asked:?}");
                let text = a.describe_unsupported(id).unwrap();
                assert_eq!(text.contains("questions only: "), tells, "{text}");
                assert_eq!(text.contains("firmware 0.37"), name == "shinetek-other", "{text}");
                assert!(!text.contains("SERIALNUMBER"), "{text}");
                let sent = received(&a);
                a.enumerate();
                assert_eq!(received(&a), sent, "asked once");
            }
        }

        #[test]
        fn a_keyboard_that_does_not_say_its_name_is_the_one_the_user_picks() {
            let dir = TempDir::new("actor-choice");
            let (mut a, sim) = actor_on("aa-nameless", &dir.0, "", |_| {});
            let asked = a.shared.lock().unwrap().unsupported.clone();
            assert_eq!(asked.len(), 1);
            let (id, choices) = (asked[0].id.clone(), &asked[0].choices);
            assert_eq!(choices.len(), 2, "two keyboards with this name and these ids");
            assert!(choices.iter().all(|c| c.ask.len() == 3 && !c.geometry.keys.is_empty()));
            assert_eq!(sim.state().packets.len(), 0, "nothing is sent to ask");

            let model = choices[1].model_id.clone();
            let pick = |a: &mut Actor, model: &str| {
                let (id, model) = (id.clone(), model.to_string());
                call(a, |reply| Request::Choose { id, model, reply })
            };
            assert!(pick(&mut a, "ajazz-ak980-pro").is_err(), "not one of them");
            pick(&mut a, &model).unwrap();
            a.enumerate();
            assert!(a.shared.lock().unwrap().unsupported.is_empty());
            let k = info(&a);
            assert_eq!((k.model_id.as_str(), k.by_choice, k.key_count), (model.as_str(), true, choices[1].key_count));
            // Picked is not tried: every way of writing is still locked.
            assert_eq!(k.trial.map(|t| (t.standing, t.open.len())), Some((crate::trial::Standing::Untested, 0)));

            // The next start knows it, until the pick is taken back.
            drop(a);
            let (mut a, _) = actor_on("aa-nameless", &dir.0, "", |_| {});
            assert_eq!(info(&a).model_id, model);
            call(&mut a, |reply| Request::Unchoose { model: model.clone(), reply }).unwrap();
            a.enumerate();
            assert_eq!(a.shared.lock().unwrap().unsupported.len(), 1);
            assert!(call(&mut a, |reply| Request::Unchoose { model, reply }).is_err(), "only once");
        }

        #[test]
        fn every_write_asks_the_firmware_question_then_goes() {
            let dir = TempDir::new("actor-writes");
            let (mut a, sim) = actor(&dir.0, "");
            let e = call(&mut a, |r| Request::ApplyEffect(settings(), None, FeatureId::LightingEffect, r)).unwrap_err();
            assert_eq!(e, "untested keyboard firmware 3.01");
            assert_eq!(writes(&sim), 0);
            a.handle(Request::ConfirmFirmware("3.01".into()));

            call(&mut a, |r| Request::ApplyEffect(settings(), None, FeatureId::LightingEffect, r)).unwrap();
            assert_eq!(sim.state().effect[0], 2);
            let esc = Sim::model().geometry.as_ref().unwrap().keys[0].led;
            call(&mut a, |reply| Request::ApplyPerKey {
                colors: vec![(esc, [7, 8, 9])],
                brightness: 5,
                by: FeatureId::LightingPerKey,
                reply,
            })
            .unwrap();
            assert_eq!(sim.state().effect[0], kb_protocol::aa::effect::MODE_PER_KEY);
            let a_key = Sim::model().geometry.as_ref().unwrap().keys.iter().find(|k| k.id == "a").unwrap().led;
            let stored = call(&mut a, |reply| Request::ApplyKeymap {
                layer: Layer::Base,
                entries: vec![(a_key, KeyAction::key(0x05))],
                base: None,
                check_keys: true,
                by: FeatureId::Keymap,
                reply,
            })
            .unwrap();
            assert_eq!(stored.base.entries.len(), 1, "the record of the {RECORD} keyboard");
            assert!(a.keymaps.models.contains_key(RECORD));
            use kb_protocol::sonix::macros::{MacroStep, StepKind};
            let steps = vec![
                crate::settings::StoredStep(MacroStep::new(StepKind::KeyDown, 4, 20)),
                crate::settings::StoredStep(MacroStep::new(StepKind::KeyUp, 4, 20)),
            ];
            let slots = vec![Some(StoredMacro { name: "x".into(), steps })];
            call(&mut a, |reply| Request::ApplyMacros {
                slots,
                base: None,
                check_keys: true,
                by: FeatureId::Macros,
                reply,
            })
            .unwrap();
            assert!(!sim.state().sent(cmd::SET_MACROS).is_empty());
            call(&mut a, Request::SyncClock).unwrap();
            assert!(sim.state().clock.is_some());
            assert!(call(&mut a, |r| Request::WriteBlocked(Some(1), r)).unwrap().is_none());
        }

        #[test]
        fn the_v2_pro_is_listed_asks_about_its_firmware_and_takes_writes() {
            let dir = TempDir::new("actor-v2-pro");
            let (mut a, sim) = actor_on("aa8802", &dir.0, "", |_| {});
            let k = info(&a);
            assert_eq!((k.model_id.as_str(), k.model_name.as_str()), ("ajazz-ak980-v2-pro", "AJAZZ AK980 V2 PRO"));
            assert_eq!((k.record_id.as_str(), k.firmware.as_deref()), ("ajazz-ak980-v2-pro.aa", Some("1.29")));
            assert_eq!(k.screen.as_ref().map(|s| (s.width, s.height)), Some((240, 135)));
            assert!(!k.has_knob, "none was seen");
            let status = k.aa_status.clone().expect("read when it appeared");
            assert_eq!(status.read_only, None);
            assert!(status.backup.as_deref().is_some_and(|f| f.starts_with("aa-8802-0129-")));
            assert_eq!(k.battery.as_ref().map(|b| b.percent), Some(100), "the keyboard's own report");
            assert_eq!(writes(&sim), 0, "nothing written by connecting");

            // Nobody tried this model: its writes wait for the test guide
            // (trial.rs; its own test). Here every way of writing is open,
            // as after a guide answered "Worked" all through.
            let e = call(&mut a, |r| Request::ApplyEffect(settings(), None, FeatureId::LightingEffect, r)).unwrap_err();
            assert_eq!(e, "not tried on this keyboard yet: effect");
            let key = k.trial.as_ref().expect("an untested model").key.clone();
            call(&mut a, |reply| Request::TrialBringIn { key, steps: UnlockStep::ALL.to_vec(), reply }).unwrap();

            // Firmware 1.29 was never tried: the first write asks, once.
            let e = call(&mut a, |r| Request::ApplyEffect(settings(), None, FeatureId::LightingEffect, r)).unwrap_err();
            assert_eq!(e, "untested keyboard firmware 1.29");
            assert_eq!(writes(&sim), 0);
            a.handle(Request::ConfirmFirmware("1.29".into()));

            call(&mut a, |r| Request::ApplyEffect(settings(), None, FeatureId::LightingEffect, r)).unwrap();
            assert_eq!(sim.state().effect[0], 2);
            let keys = &Sim::v2_pro_model().geometry.as_ref().unwrap().keys;
            let led = |id: &str| keys.iter().find(|k| k.id == id).unwrap().led;
            call(&mut a, |reply| Request::ApplyPerKey {
                colors: vec![(led("esc"), [7, 8, 9])],
                brightness: 5,
                by: FeatureId::LightingPerKey,
                reply,
            })
            .unwrap();
            assert_eq!(kb_protocol::aa::perkey::get(&sim.state().per_key, 0), [7, 8, 9], "Esc is slot 0");
            let stored = call(&mut a, |reply| Request::ApplyKeymap {
                layer: Layer::Base,
                entries: vec![(led("a"), KeyAction::key(0x05))],
                base: None,
                check_keys: true,
                by: FeatureId::Keymap,
                reply,
            })
            .unwrap();
            assert_eq!(stored.base.entries.len(), 1);
            assert!(a.keymaps.models.contains_key("ajazz-ak980-v2-pro.aa"), "its own record");
            assert_eq!(kb_protocol::aa::keymap::entry(&sim.state().keymap, 49), [2, 0, 5, 0], "A is slot 49");
            use kb_protocol::sonix::macros::{MacroStep, StepKind};
            let steps = vec![
                crate::settings::StoredStep(MacroStep::new(StepKind::KeyDown, 4, 20)),
                crate::settings::StoredStep(MacroStep::new(StepKind::KeyUp, 4, 20)),
            ];
            let slots = vec![Some(StoredMacro { name: "x".into(), steps })];
            call(&mut a, |reply| Request::ApplyMacros {
                slots,
                base: None,
                check_keys: true,
                by: FeatureId::Macros,
                reply,
            })
            .unwrap();
            assert!(!sim.state().sent(cmd::SET_MACROS).is_empty());
            call(&mut a, Request::SyncClock).unwrap();
            assert!(sim.state().clock.is_some());
            assert!(call(&mut a, |r| Request::WriteBlocked(Some(1), r)).unwrap().is_none());
            assert_eq!(info(&a).aa_status.unwrap().read_only, None, "every write read back");
        }

        /// An MK87 whose screen is as `faults` say, every way of writing open.
        fn mk87(dir: &Path, faults: &str) -> (Actor, Sim) {
            let (mut a, sim) = actor_on("aa-mk87", dir, faults, |_| {});
            let key = info(&a).trial.expect("a keyboard nobody tried").key;
            call(&mut a, |reply| Request::TrialBringIn { key, steps: UnlockStep::ALL.to_vec(), reply }).unwrap();
            a.handle(Request::ConfirmFirmware("1.19".into()));
            a.enumerate();
            (a, sim)
        }

        /// A still picture of `w`×`h` with one red pixel in its first corner.
        fn send_red(a: &mut Actor, w: u32, h: u32) -> ScreenUploadResult {
            use kb_protocol::sonix::screen::{rgb565, Frame};
            let panel = Panel::new(w, h).unwrap();
            let mut frame = Frame::on(panel, vec![0; panel.pixels()]).unwrap();
            frame.set(0, 0, rgb565(255, 0, 0));
            let (tx, rx) = mpsc::channel();
            a.handle(Request::UploadScreen {
                id: "red".into(),
                anim: Box::new(ScreenAnimation::still(frame)),
                by: FeatureId::ScreenPicture,
                reply: tx,
            });
            rx.try_recv().expect("answered")
        }

        fn reason(a: &Actor, id: FeatureId) -> Option<Reason> {
            info(a).feature_states.iter().find(|s| s.id == id).unwrap().reason
        }

        /// The first pixel the screen got.
        fn first_pixel(sim: &Sim) -> Vec<u8> {
            sim.state().screen[0][264..266].to_vec()
        }

        fn size(a: &Actor) -> Option<(u32, u32)> {
            info(a).screen.map(|s| (s.width, s.height))
        }

        #[test]
        fn a_screen_gets_its_pictures_the_way_the_keyboard_says_it_takes_them() {
            for (faults, own, other, red) in [
                ("", (240, 135), (135, 240), [0x00, 0xF8]),
                ("high-first", (240, 135), (135, 240), [0xF8, 0x00]),
                ("turned", (135, 240), (240, 135), [0x00, 0xF8]),
                ("turned,high-first", (135, 240), (240, 135), [0xF8, 0x00]),
                // Not a value the makers' tools look for: sent as for 0.
                ("odd-screen", (240, 135), (135, 240), [0x00, 0xF8]),
            ] {
                let dir = TempDir::new("actor-screen");
                let (mut a, sim) = mk87(&dir.0, faults);
                assert_eq!(size(&a), Some(own), "{faults}: what the pages draw for");
                assert_eq!(info(&a).limits.screen.max_frames, 140, "{faults}");
                let key = a.trial_key().unwrap();
                let cards_fit = own == (240, 135);
                if red != [0x00, 0xF8] || own != (240, 135) {
                    // Everything was opened here before, pictures among it:
                    // they went out another way then, so they wait again.
                    assert_eq!(reason(&a, FeatureId::ScreenPicture), Some(Reason::Untested), "{faults}");
                    assert_eq!(reason(&a, FeatureId::Keymap), None, "{faults}: nothing else waits");
                    assert!(!crate::catch::takes_cards(&info(&a)), "{faults}: no card is tried again and again");
                    let r = send_red(&mut a, own.0, own.1);
                    assert_eq!(r.error.as_deref(), Some("not tried on this keyboard yet: screen"), "{faults}");
                    assert!(!r.flash_written && sim.state().screen.is_empty(), "{faults}");
                    a.trial_try(key.clone(), Some(UnlockStep::Screen)).unwrap();
                }
                let r = send_red(&mut a, other.0, other.1);
                assert_eq!((r.error.as_deref(), r.flash_written), (Some(ERR_OTHER_SCREEN), false), "{faults}");
                assert!(sim.state().screen.is_empty(), "{faults}");
                let r = send_red(&mut a, own.0, own.1);
                assert_eq!((r.error, r.flash_written), (None, true), "{faults}");
                assert_eq!(first_pixel(&sim), red, "{faults}");

                // "Worked": open from now on, after a restart too.
                a.trial_answer(&key, UnlockStep::Screen, crate::trial::StepAnswer::Worked).unwrap();
                a.trial_try(key, None).unwrap();
                a.enumerate();
                assert_eq!(reason(&a, FeatureId::ScreenPicture), None, "{faults}");
                assert_eq!(crate::catch::takes_cards(&info(&a)), cards_fit, "{faults}: the cards lie down");
                let (a, _) = actor_on("aa-mk87", &dir.0, faults, |_| {});
                assert_eq!(reason(&a, FeatureId::ScreenPicture), None, "{faults}");
            }
        }

        #[test]
        fn a_known_keyboard_waits_with_its_pictures_alone() {
            let dir = TempDir::new("actor-known-screen");
            let (mut a, _) = actor(&dir.0, "high-first");
            let t = info(&a).trial.expect("its screen is to be tried");
            assert_eq!(t.standing, crate::trial::Standing::Untested);
            // Its own settings are its owner's to try on every keyboard; it
            // has no extra effects.
            let waits = [UnlockStep::Screen, UnlockStep::Settings, UnlockStep::MoreEffects];
            let but_screen: Vec<_> = UnlockStep::ALL.iter().copied().filter(|s| !waits.contains(s)).collect();
            assert_eq!((&t.open, &t.proven), (&but_screen, &but_screen), "the guide asks about the pictures only");
            assert!(info(&a).ask.is_none_or(|ask| !ask.steps.contains(&UnlockStep::Screen)));
            // Tried and right: as any AK980 PRO on this firmware again.
            a.step_done(UnlockStep::Screen);
            a.trial_answer(&t.key, UnlockStep::Screen, crate::trial::StepAnswer::Worked).unwrap();
            a.enumerate();
            assert_eq!(info(&a).trial.map(|t| t.standing), Some(crate::trial::Standing::NewFirmware));
        }

        #[test]
        fn how_a_screen_stands_is_remembered_without_the_cable() {
            let dir = TempDir::new("actor-screen-kept");
            let file = dir.0.join("screens.json");
            drop(mk87(&dir.0, ""));
            assert!(!file.exists(), "nothing to keep about a screen as listed");
            drop(mk87(&dir.0, "turned"));
            assert!(file.exists());
            // It doesn't answer this time: pictures are still made upright.
            let (mut a, sim) = actor_on("aa-mk87", &dir.0, "silent", |_| {});
            assert!(info(&a).device.is_none());
            assert_eq!(size(&a), Some((135, 240)));
            assert!(send_red(&mut a, 135, 240).error.is_some() && sim.state().screen.is_empty());
            // A firmware that says otherwise is believed.
            let (a, _) = actor_on("aa-mk87", &dir.0, "", |_| {});
            assert_eq!(size(&a), Some((240, 135)));
            let (a, _) = actor_on("aa-mk87", &dir.0, "silent", |_| {});
            assert_eq!(size(&a), Some((240, 135)));

            // Over Bluetooth, where the keyboard goes by its model's name.
            let dir = TempDir::new("actor-screen-radio");
            let (mut a, _) = actor(&dir.0, "turned");
            assert_eq!(size(&a), Some((135, 240)));
            let radio = crate::sim::SimRadio { cable: false, bluetooth: Some(true) };
            call(&mut a, |r| Request::SimRadio(radio, r)).unwrap();
            a.enumerate();
            assert_eq!(info(&a).connection, crate::dto::Connection::Bluetooth);
            assert_eq!(size(&a), Some((135, 240)));
        }

        #[test]
        fn a_keyboard_that_says_it_has_no_screen_has_none() {
            let dir = TempDir::new("actor-no-screen");
            let (a, _) = actor_on("aa-mk87", &dir.0, "", |s| s.state().info[28] = 255);
            assert_eq!((size(&a), reason(&a, FeatureId::ScreenPicture)), (None, Some(Reason::Unsupported)));
            assert!(!crate::catch::takes_cards(&info(&a)));
            assert!(info(&a).features.contains(&crate::dto::Feature::Clock), "its clock is none of this");
        }

        #[test]
        fn a_read_only_keyboard_refuses_every_write_path() {
            for (faults, text) in [("insane", "the keyboard does not look as expected, so nothing is written")] {
                let dir = TempDir::new(&format!("actor-{faults}"));
                let (mut a, sim) = actor(&dir.0, faults);
                a.handle(Request::ConfirmFirmware("3.01".into()));
                assert!(info(&a).aa_status.unwrap().read_only.is_some(), "{faults}");
                let refused = [
                    call(&mut a, |r| Request::ApplyEffect(settings(), None, FeatureId::LightingEffect, r)).unwrap_err(),
                    call(&mut a, |reply| Request::ApplyPerKey {
                        colors: vec![],
                        brightness: 5,
                        by: FeatureId::LightingPerKey,
                        reply,
                    })
                    .unwrap_err(),
                    call(&mut a, |reply| Request::ApplyKeymap {
                        layer: Layer::Fn,
                        entries: vec![],
                        base: None,
                        check_keys: true,
                        by: FeatureId::Keymap,
                        reply,
                    })
                    .unwrap_err(),
                    call(&mut a, |reply| Request::ApplyMacros {
                        slots: vec![],
                        base: None,
                        check_keys: true,
                        by: FeatureId::Macros,
                        reply,
                    })
                    .unwrap_err(),
                    call(&mut a, Request::SyncClock).unwrap_err(),
                    upload(&mut a, "0123456789abcdef").error.unwrap(),
                ];
                for e in refused {
                    assert!(e.starts_with(text), "{faults}: {e}");
                }
                let block = call(&mut a, |r| Request::WriteBlocked(Some(1), r)).unwrap().unwrap();
                assert!(block.to_string().starts_with(text), "{faults}");
                // Live lights store nothing: they show all the same.
                a.handle(Request::SetLayer(LightLayer::Gauges, Some(frame(&[(1, 9)], 1.0))));
                a.send_live();
                a.enumerate();
                assert_eq!(info(&a).aa_status.unwrap().live_lights_off, None, "{faults}");
                assert_eq!(writes(&sim), 0, "{faults}: nothing written");
                assert!(!sim.state().sent(cmd::REALTIME).is_empty(), "{faults}: frames shown");
                assert!(sim.state().screen.is_empty());
            }
        }

        #[test]
        fn every_upload_path_stops_at_the_clock_page_until_the_user_says_yes() {
            let dir = TempDir::new("actor-clock-page");
            let (mut a, sim) = actor(&dir.0, "");
            let library = Arc::new(Mutex::new(crate::screen_lib::ScreenLibrary::open(Some(&dir.0))));
            a.screen_hook = crate::screen_journal(&library);
            a.handle(Request::ConfirmFirmware("3.01".into()));
            assert!(library.lock().unwrap().clock_page_at_risk(RECORD));
            // A library item (`screen_upload`), a live card, the live
            // screen going back to the own picture: one path, one guard.
            for id in ["0123456789abcdef", "live:music", "fedcba9876543210"] {
                let r = upload(&mut a, id);
                assert_eq!(r.error.as_deref(), Some(crate::ERR_CLOCK_PAGE), "{id}");
                assert!(!r.flash_written, "{id}");
                assert_eq!(r.record_id.as_deref(), Some(RECORD));
            }
            assert!(sim.state().screen.is_empty(), "nothing reached the screen channel");
            assert!(library.lock().unwrap().state(RECORD).incomplete.is_none(), "no upload began");
            // The user said yes.
            library.lock().unwrap().ack_clock_page(RECORD).unwrap();
            let r = upload(&mut a, "live:music");
            assert_eq!(r.error, None);
            assert!(r.flash_written && !sim.state().screen.is_empty());
            // A "04 xx" keyboard's record is never at risk.
            assert!(!library.lock().unwrap().clock_page_at_risk("ajazz-ak980-pro"));
        }

        #[test]
        fn the_clock_on_connect_waits_until_the_keyboard_takes_writes() {
            let dir = TempDir::new("actor-clock-settle");
            let (mut a, sim) = actor(&dir.0, "");
            // Untested firmware: the user said yes this session.
            a.firmware_confirmed = a.confirmable();
            fn settle(a: &mut Actor, d: Duration) {
                a.command.as_mut().unwrap().driver.aa_mut().unwrap().keyboard_mut().set_settle(d);
            }
            settle(&mut a, Duration::from_secs(5));
            let now = Instant::now();
            a.clock_due = Some((now, CLOCK_ATTEMPTS));
            a.run_clock_due(now);
            assert!(sim.state().clock.is_none(), "not sent, and the actor did not sleep");
            assert!(now.elapsed() < Duration::from_secs(1));
            let (due, attempts) = a.clock_due.expect("still due");
            assert!(due > now + Duration::from_secs(4) && attempts == CLOCK_ATTEMPTS);
            // Once the keyboard takes writes, it goes.
            settle(&mut a, Duration::ZERO);
            a.run_clock_due(due);
            assert!(sim.state().clock.is_some());
            assert_eq!(a.clock_due, None);
        }

        #[test]
        fn live_lights_go_through_the_actor_and_switch_nothing() {
            let dir = TempDir::new("actor-live");
            let (mut a, sim) = actor(&dir.0, "");
            // Untested firmware, not confirmed: frames store nothing, so
            // nobody is asked; the effect stays as it is.
            a.handle(Request::SetLayer(LightLayer::Gauges, Some(frame(&[(1, 9)], 1.0))));
            a.send_live();
            a.enumerate();
            let status = info(&a).aa_status.unwrap();
            assert_eq!(status.live_lights_off, None);
            assert!(sim.state().frames.last().is_some_and(|f| f.1), "shown");
            assert_eq!(sim.state().effect[0], 1);
            assert!(sim.state().sent(cmd::SET_EFFECT).is_empty());
            // The layer goes: nothing is due afterwards.
            a.handle(Request::SetLayer(LightLayer::Gauges, None));
            a.end_live();
            assert_eq!(a.driver_due(), None);
            assert!(sim.state().sent(cmd::SET_EFFECT).is_empty());
            assert_eq!(a.mirror_rest_until, None, "\"AA\": the mirror does not rest");
        }

        #[test]
        fn turning_the_mirror_on_waits_out_its_rest_after_live_lights() {
            let dir = TempDir::new("actor-mirror-rest");
            let (mut a, _sim) = actor(&dir.0, "");
            let until = Instant::now() + Duration::from_secs(6);
            a.mirror_rest_until = Some(until);
            a.handle(Request::SetMirror(Some(MirrorExpect::default())));
            assert!(a.next_mirror >= until, "the rest is not cut short");
            a.mirror_rest_until = Some(Instant::now() - Duration::from_secs(1));
            a.handle(Request::SetMirror(Some(MirrorExpect::default())));
            assert!(a.next_mirror <= Instant::now(), "a rest that is over delays nothing");
        }

        #[test]
        fn an_aa_keyboard_is_asked_its_battery_only_while_the_window_shows_it() {
            // Every command but frames and the colour read-back stops a macro
            // that plays on firmware 769: no device information every minute
            // in the background.
            let dir = TempDir::new("actor-battery");
            let (mut a, sim) = actor(&dir.0, "");
            let asked = || sim.state().sent(cmd::DEVICE_INFO).len();
            let n = asked();
            a.device_read = Some(Instant::now() - Duration::from_secs(3600));
            for _ in 0..3 {
                a.enumerate();
            }
            assert_eq!(asked(), n, "hidden or on another page: not asked");
            // The window shows the keyboard's colours (Overview): asked once,
            // then not again for five minutes.
            a.handle(Request::SetMirror(Some(MirrorExpect::default())));
            a.enumerate();
            assert_eq!(asked(), n + 1);
            a.device_read = Some(Instant::now() - Duration::from_secs(120));
            a.enumerate();
            assert_eq!(asked(), n + 1, "not every minute");
            a.device_read = Some(Instant::now() - AA_DEVICE_REFRESH);
            a.enumerate();
            assert_eq!(asked(), n + 2);
            assert_eq!(info(&a).device.and_then(|d| d.battery), Some(100));
        }

        #[test]
        fn backups_are_listed_and_restored_through_the_actor() {
            let dir = TempDir::new("actor-restore");
            let (mut a, sim) = actor(&dir.0, "");
            a.handle(Request::ConfirmFirmware("3.01".into()));
            let list = a.keyboard_backups();
            assert_eq!(list.len(), 1);
            let first = &list[0];
            assert!(first.matches && first.color_known);
            assert_eq!(first.reason, KeyboardBackupReason::FirstConnect);
            assert_eq!((first.record_id.as_str(), first.firmware.as_str()), (RECORD, "3.01"));
            call(&mut a, |r| Request::ApplyEffect(settings(), None, FeatureId::LightingEffect, r)).unwrap();
            let file = first.file.clone();
            let result =
                call(&mut a, |reply| Request::RestoreKeyboard { file: file.clone(), color: None, reply }).unwrap();
            assert_eq!(result.written, ["effect"]);
            assert!(result.kept.is_empty());
            // The Lighting page's record follows: the effect that went back,
            // its colour known.
            let e = result.effect.as_ref().expect("its colour is known");
            assert_eq!((e.mode, e.color.as_str(), e.rainbow), (1, "#0080ff", false));
            assert_eq!(sim.state().effect[0], 1);
            let list = a.keyboard_backups();
            assert_eq!(list.len(), 2);
            assert_eq!(list[1].reason, KeyboardBackupReason::BeforeRestore);
            // Only a backup of the keyboard on the cable, and only a backup.
            for bad in ["../keymap.json", "aa-8009-0301-1.json"] {
                assert!(
                    call(&mut a, |reply| Request::RestoreKeyboard { file: bad.into(), color: None, reply }).is_err()
                );
            }
            let other = crate::aa::backups::KeyboardBackup {
                pid: 0x8009,
                ..crate::aa::backups::load(&crate::aa::backups::dir(&dir.0), &file).unwrap()
            };
            let name = crate::aa::backups::save(&crate::aa::backups::dir(&dir.0), &other).unwrap();
            let e = call(&mut a, |reply| Request::RestoreKeyboard { file: name, color: None, reply }).unwrap_err();
            assert_eq!(e, ERR_BACKUP_OTHER_KEYBOARD);
        }

        // ------------------------------------------------------------ review of #195

        fn errors_noted(a: &Actor) -> usize {
            a.aa_driver().map_or(0, |d| d.diagnostics().iter().filter(|l| l.starts_with("error at")).count())
        }

        #[test]
        fn a_handle_left_from_another_keyboard_says_nothing_about_the_one_on_the_cable() {
            let dir = TempDir::new("actor-stale-handle");
            let (mut a, _) = actor(&dir.0, "insane");
            assert!(matches!(a.read_only(), Some(ReadOnly::NotSane(_))));
            // The "04 xx" AK980 PRO takes the cable before a listing in
            // between drops the "AA" handle.
            let model = Sim::model();
            let ff13 = model.modes.iter().find(|m| model.protocol_of(m) == Protocol::SonixFf13).unwrap();
            a.usb = Some(UsbKeyboard { model, mode: ff13, record_id: "ajazz-ak980-pro".into() });
            a.command_path = Some("ff13-command".into());
            assert_eq!(a.read_only(), None);
            a.firmware_confirmed = a.confirmable();
            let block = a.gate_block(WriteKind::Memory);
            assert!(!matches!(block, Some(WriteBlock::NotSane(_) | WriteBlock::NoBackup(_))), "{block:?}");

            // A listing drops a handle whose path is gone.
            let dir = TempDir::new("actor-gone-path");
            let (mut a, _) = actor(&dir.0, "");
            a.command.as_mut().expect("opened when listed").path = "gone".into();
            a.enumerate();
            assert!(a.command.as_ref().is_none_or(|c| c.path != "gone"));
        }

        #[test]
        fn the_key_and_macro_records_follow_the_keyboard() {
            use kb_core::keymap::LayerMap;
            use kb_protocol::aa::keymap as aa_keymap;
            use kb_protocol::sonix::macros::{MacroStep, StepKind};
            let dir = TempDir::new("actor-records");
            let key = |id: &str| {
                let k = Sim::model().geometry.as_ref().unwrap().keys.iter().find(|k| k.id == id).unwrap();
                (k.led, k.aa.unwrap())
            };
            let ((b_led, b_aa), (d_led, d_aa), (a_led, _)) = (key("b"), key("d"), key("a"));
            let func = [aa_keymap::page::FUNC, 0, 0, 2];
            // Set in AJAZZ's tool: B runs a firmware function, D types "b".
            let (mut a, sim) = actor_with(&dir.0, "", |sim| {
                let mut st = sim.state();
                aa_keymap::set_entry(&mut st.keymap, b_aa, func);
                aa_keymap::set_entry(&mut st.keymap, d_aa, [aa_keymap::page::KEYBOARD, 0, 0x05, 0]);
            });
            // Taken when it connected: what the Key mapping page starts
            // from, on disk and in what the UI reads.
            let k = a.keymaps.models[RECORD].clone();
            assert!(k.read_ms.is_some());
            assert_eq!(k.base.actions(), LayerMap::from([(d_led, KeyAction::key(0x05))]));
            assert_eq!(k.base.fixed, [b_led]);
            assert_eq!(settings::load_keymaps(&dir.0).models[RECORD], k);
            assert_eq!(a.shared.lock().unwrap().keymaps.models[RECORD], k);
            let m = &a.macros.models[RECORD];
            assert!(m.read_ms.is_some() && m.slots.is_empty() && m.fixed.is_empty());

            // A save of the page as shown (D kept, A added): B stays, and
            // the record is what the keyboard holds.
            a.handle(Request::ConfirmFirmware("3.01".into()));
            let stored = call(&mut a, |reply| Request::ApplyKeymap {
                layer: Layer::Base,
                entries: vec![(d_led, KeyAction::key(0x05)), (a_led, KeyAction::key(0x06))],
                base: None,
                check_keys: true,
                by: FeatureId::Keymap,
                reply,
            })
            .unwrap();
            assert_eq!(aa_keymap::entry(&sim.state().keymap, b_aa), func);
            assert_eq!(stored.base.actions().len(), 2);
            assert_eq!(stored.base.fixed, [b_led]);
            assert!(stored.base.written_ms.is_some());
            assert_eq!(a.keymaps.models[RECORD], stored);

            // Macros keep the names given, against the keyboard's steps.
            let steps = vec![
                crate::settings::StoredStep(MacroStep::new(StepKind::KeyDown, 4, 20)),
                crate::settings::StoredStep(MacroStep::new(StepKind::KeyUp, 4, 20)),
            ];
            let slots = vec![Some(StoredMacro { name: "x".into(), steps: steps.clone() })];
            let stored = call(&mut a, |reply| Request::ApplyMacros {
                slots,
                base: None,
                check_keys: true,
                by: FeatureId::Macros,
                reply,
            })
            .unwrap();
            assert_eq!(stored.slots[0].as_ref().map(|m| (m.name.as_str(), m.steps.clone())), Some(("x", steps)));
            assert!(stored.written_ms.is_some() && stored.read_ms.is_some());
            assert_eq!(
                settings::load_macros(&dir.0).models[RECORD],
                stored,
                "the names and the write time on disk too"
            );
            assert_eq!(settings::load_keymaps(&dir.0).models[RECORD], a.keymaps.models[RECORD]);

            // A restore of the backup from the first connection: the records
            // follow what went back (A and the macro gone, B and D there).
            let file = a.keyboard_backups()[0].file.clone();
            call(&mut a, |reply| Request::RestoreKeyboard { file, color: None, reply }).unwrap();
            let k = &a.keymaps.models[RECORD];
            assert_eq!(k.base.actions(), LayerMap::from([(d_led, KeyAction::key(0x05))]));
            assert_eq!(k.base.fixed, [b_led]);
            assert!(a.macros.models[RECORD].slots.iter().all(Option::is_none));
            assert_eq!(settings::load_macros(&dir.0).models[RECORD], a.macros.models[RECORD]);
        }

        #[test]
        fn reading_the_keyboard_again_brings_the_records_up_to_it() {
            use kb_core::keymap::LayerMap;
            use kb_protocol::aa::keymap as aa_keymap;
            let dir = TempDir::new("actor-reread");
            let (mut a, sim) = actor(&dir.0, "");
            let d = Sim::model().geometry.as_ref().unwrap().keys.iter().find(|k| k.id == "d").unwrap();
            let before = a.keymaps.models[RECORD].clone();
            // AJAZZ's tool sets D to B while Keymotion runs: the records
            // don't know until the keyboard is read again (plan D4: the
            // per-app profiles' copy to go back to).
            aa_keymap::set_entry(&mut sim.state().keymap, d.aa.unwrap(), [aa_keymap::page::KEYBOARD, 0, 0x05, 0]);
            assert_eq!(a.keymaps.models[RECORD], before);
            call(&mut a, Request::RereadKeyboard).unwrap();
            let k = &a.keymaps.models[RECORD];
            assert_eq!(k.base.actions(), LayerMap::from([(d.led, KeyAction::key(0x05))]));
            assert_ne!(k.source, before.source);
            // Nothing was written.
            assert!(sim.state().sent(kb_protocol::aa::cmd::SET_KEYMAP).is_empty());
        }

        #[test]
        fn a_stale_save_is_refused_and_the_records_catch_up() {
            use kb_core::keymap::LayerMap;
            use kb_protocol::aa::keymap as aa_keymap;
            let dir = TempDir::new("actor-stale");
            let (mut a, sim) = actor(&dir.0, "");
            a.handle(Request::ConfirmFirmware("3.01".into()));
            let key = |id: &str| {
                let k = Sim::model().geometry.as_ref().unwrap().keys.iter().find(|k| k.id == id).unwrap();
                (k.led, k.aa.unwrap())
            };
            let ((a_led, _), (d_led, d_aa)) = (key("a"), key("d"));
            let source = a.keymaps.models[RECORD].source.clone();
            assert!(source.is_some(), "the page gets it with the record");
            // AJAZZ's tool sets D while the page shows the old keys.
            aa_keymap::set_entry(&mut sim.state().keymap, d_aa, [aa_keymap::page::KEYBOARD, 0, 0x05, 0]);
            let before = sim.state().keymap.clone();
            let e = call(&mut a, |reply| Request::ApplyKeymap {
                layer: Layer::Base,
                entries: vec![(a_led, KeyAction::key(0x06))],
                base: source.clone(),
                check_keys: true,
                by: FeatureId::Keymap,
                reply,
            })
            .unwrap_err();
            assert_eq!(e, crate::aa::ERR_KEYS_CHANGED);
            assert_eq!(sim.state().keymap, before, "nothing written");
            // The records (and the file) show D now, with a new source.
            let k = a.keymaps.models[RECORD].clone();
            assert_eq!(k.base.actions(), LayerMap::from([(d_led, KeyAction::key(0x05))]));
            assert_ne!(k.source, source);
            assert_eq!(settings::load_keymaps(&dir.0).models[RECORD], k);
            // Against it, the save goes.
            call(&mut a, |reply| Request::ApplyKeymap {
                layer: Layer::Base,
                entries: vec![(a_led, KeyAction::key(0x06)), (d_led, KeyAction::key(0x05))],
                base: k.source.clone(),
                check_keys: true,
                by: FeatureId::Keymap,
                reply,
            })
            .unwrap();
            // Macros: one made meanwhile is not deleted by a stale save.
            let m = a.macros.models[RECORD].source.clone();
            let steps = vec![
                crate::settings::StoredStep(kb_protocol::sonix::macros::MacroStep::new(
                    kb_protocol::sonix::macros::StepKind::KeyDown,
                    4,
                    20,
                )),
                crate::settings::StoredStep(kb_protocol::sonix::macros::MacroStep::new(
                    kb_protocol::sonix::macros::StepKind::KeyUp,
                    4,
                    20,
                )),
            ];
            let slots = vec![Some(StoredMacro { name: "x".into(), steps })];
            call(&mut a, |reply| Request::ApplyMacros {
                slots: slots.clone(),
                base: m.clone(),
                check_keys: true,
                by: FeatureId::Macros,
                reply,
            })
            .unwrap();
            let m = a.macros.models[RECORD].source.clone();
            let e = call(&mut a, |reply| Request::ApplyMacros {
                slots: vec![],
                base: Some("0".into()),
                check_keys: true,
                by: FeatureId::Macros,
                reply,
            });
            assert_eq!(e.unwrap_err(), crate::aa::ERR_MACROS_CHANGED);
            assert_eq!(a.macros.models[RECORD].slots.len(), 1, "still there");
            assert_eq!(a.macros.models[RECORD].source, m);
        }

        #[test]
        fn live_frames_refused_in_the_quiet_time_are_no_failures() {
            let dir = TempDir::new("actor-quiet-live");
            let (mut a, _sim) = actor(&dir.0, "");
            a.handle(Request::ConfirmFirmware("3.01".into()));
            a.handle(Request::SetLayer(LightLayer::Gauges, Some(frame(&[(1, 9)], 1.0))));
            a.send_live();
            assert_eq!(a.live_failures, 0);
            // An upload cut part-way (after its first part): the keyboard
            // takes nothing for a while.
            struct CutAfterFirstPart(Arc<UploadCancels>);
            impl UiSink for CutAfterFirstPart {
                fn emit(&self, event: &str, payload: serde_json::Value) -> Result<(), String> {
                    if event == EVENT_SCREEN_PROGRESS && payload["done"] == 1 {
                        self.0.cancel(payload["id"].as_str().unwrap_or_default());
                    }
                    Ok(())
                }
                fn hold_shutdown(&self, _: Option<String>) {}
            }
            a.app = Ui(Some(Arc::new(CutAfterFirstPart(a.uploads.clone()))));
            let r = upload(&mut a, "cut");
            assert!(r.error.as_deref().is_some_and(|e| e.starts_with("screen upload cancelled")), "{r:?}");
            for _ in 0..=LIVE_FAILURES_WARN {
                a.send_live();
            }
            assert!(a.aa_driver().is_some_and(crate::aa::AaDriver::in_quiet_time));
            assert_eq!(a.live_failures, 0, "refused on purpose: no failure, no warning");
        }

        #[test]
        fn a_cancel_reaches_only_its_own_upload() {
            let dir = TempDir::new("actor-cancel");
            let (mut a, sim) = actor(&dir.0, "");
            a.handle(Request::ConfirmFirmware("3.01".into()));
            // Two uploads wait their turn; the second is cancelled.
            a.uploads.queued("first");
            a.uploads.queued("second");
            assert!(a.uploads.cancel("second"));
            assert!(!a.uploads.cancel("never-sent"));
            let r = upload(&mut a, "first");
            assert_eq!(r.error, None, "the one not cancelled runs to its end");
            let parts = sim.state().screen.len();
            let r = upload(&mut a, "second");
            assert_eq!(r.error.as_deref(), Some(ERR_UPLOAD_CANCELLED));
            assert!(!r.flash_written);
            assert_eq!(sim.state().screen.len(), parts, "it did not start");
            // The one that runs stops before its next part.
            let uploads = a.uploads.clone();
            a.screen_hook = Box::new(move |step: ScreenWriteStep<'_>| {
                if let ScreenWriteStep::Starting { label, .. } = step {
                    uploads.cancel(label);
                }
                Ok(())
            });
            let r = upload(&mut a, "third");
            assert!(r.error.as_deref().is_some_and(|e| e.starts_with("screen upload cancelled after 0 of")), "{r:?}");
            // Nothing left waiting or running.
            assert!(!a.uploads.cancel("first") && !a.uploads.cancel("third"));
        }

        /// The actor with its simulated keyboard, and the live screen, each on
        /// its own thread as in the app.
        struct Running {
            device: Arc<DeviceHandle>,
            live: Arc<crate::live::LiveHandle>,
            library: Arc<Mutex<crate::screen_lib::ScreenLibrary>>,
            sim: Sim,
            /// How many live frames the keyboard had got when each upload
            /// began, and which it was.
            uploads: Arc<Mutex<Vec<(String, usize)>>>,
            /// So many of the next uploads are cut after their first part.
            cuts: Arc<AtomicUsize>,
        }

        /// Cuts uploads short ([`Running::cuts`]).
        struct Cuts(Arc<UploadCancels>, Arc<AtomicUsize>);

        impl UiSink for Cuts {
            fn emit(&self, event: &str, payload: serde_json::Value) -> Result<(), String> {
                let first = event == EVENT_SCREEN_PROGRESS && payload["done"] == 1;
                let one_less = |n: usize| n.checked_sub(1);
                if first && self.1.try_update(Ordering::SeqCst, Ordering::SeqCst, one_less).is_ok() {
                    self.0.cancel(payload["id"].as_str().unwrap_or_default());
                }
                Ok(())
            }
            fn hold_shutdown(&self, _: Option<String>) {}
        }

        /// `takes`: an upload keeps the cable at least so long.
        fn running(dir: &Path, takes: Duration) -> Running {
            use crate::screen_lib::ScreenLibrary;
            let library = Arc::new(Mutex::new(ScreenLibrary::open(Some(dir))));
            {
                let mut lib = library.lock().unwrap();
                lib.ack_clock_page(RECORD).unwrap();
                lib.live_mut().enabled = true;
            }
            let uploads = Arc::new(Mutex::new(Vec::new()));
            let (tx, rx) = mpsc::channel();
            let (ready, started) = mpsc::channel();
            let cuts = Arc::new(AtomicUsize::new(0));
            let (path, begun, left) = (dir.to_path_buf(), uploads.clone(), cuts.clone());
            let journal = crate::screen_journal(&library);
            std::thread::spawn(move || {
                let (mut a, sim) = actor(&path, "");
                a.handle(Request::ConfirmFirmware("3.01".into()));
                a.enumerate();
                a.app = Ui(Some(Arc::new(Cuts(a.uploads.clone(), left))));
                let keyboard = sim.clone();
                a.screen_hook = Box::new(move |step: ScreenWriteStep<'_>| {
                    if let ScreenWriteStep::Starting { label, .. } = &step {
                        let frames = keyboard.state().frames.len();
                        begun.lock().unwrap().push((label.to_string(), frames));
                        std::thread::sleep(takes);
                    }
                    journal(step)
                });
                let device = DeviceHandle {
                    snapshot: a.shared.clone(),
                    flash: a.flash.clone(),
                    lights: LightFirst::default(),
                    tx,
                    uploads: a.uploads.clone(),
                    config_dir: None,
                };
                ready.send((device, sim)).unwrap();
                a.run(rx);
            });
            let (device, sim) = started.recv().unwrap();
            assert!(device.takes_cards() && device.usb_record().as_deref() == Some(RECORD));
            let device = Arc::new(device);
            let live = crate::live::LiveHandle::start(Box::new(|_| ()), library.clone(), device.clone());
            Running { device, live, library, sim, uploads, cuts }
        }

        impl Running {
            /// The user uploads a picture of their own (lib.rs `screen_upload`).
            fn own_picture(&self, color: u16) -> String {
                use kb_protocol::sonix::screen::Frame;
                let anim = ScreenAnimation::still(Frame::filled(color));
                let id = self.library.lock().unwrap().add("mine", ScreenItemKind::Image, &anim).unwrap().id;
                let r = self.device.upload_screen(id.clone(), anim, FeatureId::ScreenPicture);
                assert_eq!(r.error, None);
                // The worker may look before this thread gets on.
                std::thread::sleep(Duration::from_millis(300));
                self.library.lock().unwrap().uploaded(RECORD, &id).unwrap();
                self.live.changed();
                id
            }

            fn cable(&self, on: bool) {
                let radio = crate::sim::SimRadio { cable: on, bluetooth: None };
                self.device.call(|reply| Request::SimRadio(radio, reply)).unwrap();
                self.until("the cable", |r| r.device.usb_record().is_some() == on);
                // As the app hears of it (`EVENT_KEYBOARDS_CHANGED`).
                self.live.changed();
            }

            /// The worker's passes in the next `ms`.
            fn passes(&self, ms: u64) -> usize {
                let before = self.live.passes.load(Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(ms));
                self.live.passes.load(Ordering::SeqCst) - before
            }

            fn card(&self, source: &str, color: u16) {
                use kb_protocol::sonix::screen::Frame;
                self.live.submit(ScreenAnimation::still(Frame::filled(color)), source, "card").unwrap();
            }

            fn until(&self, what: &str, done: impl Fn(&Self) -> bool) {
                let end = Instant::now() + Duration::from_secs(20);
                while !done(self) {
                    assert!(Instant::now() < end, "timed out: {what}");
                    std::thread::sleep(Duration::from_millis(5));
                }
            }

            fn shown(&self) -> Option<String> {
                self.library.lock().unwrap().state(RECORD).shown
            }

            /// A light as the reminders show their wave (reminders.rs): told
            /// first, a new frame every few milliseconds, gone at the end.
            /// Returns how many frames it had.
            fn wave(&self, mut wave: crate::light_first::Moment) -> usize {
                let mut frames = 0;
                loop {
                    let since = wave.since(crate::live::now_ms(), self.device.covers_lights());
                    let Some(since) = since else { break };
                    self.device.lights.says(LightLayer::Nudges, wave.until());
                    let level = 1 + (since / 4.0) as u8;
                    self.device.send(Request::SetLayer(LightLayer::Nudges, Some(frame(&[(1, level)], 1.0)))).unwrap();
                    frames += usize::from(since > 0.0);
                    std::thread::sleep(Duration::from_millis(20));
                }
                self.device.send(Request::SetLayer(LightLayer::Nudges, None)).unwrap();
                frames
            }

            /// The different pictures the keys showed from live frame `from` on.
            fn pictures(&self, from: usize) -> usize {
                let state = self.sim.state();
                let mut all: Vec<&Vec<u8>> = state.frames[from..].iter().map(|f| &f.0).collect();
                all.dedup();
                all.len()
            }
        }

        fn a_wave() -> crate::light_first::Moment {
            crate::light_first::Moment::new(crate::live::now_ms(), 600.0)
        }

        /// The owner's keyboard, 2027-01-02: a reminder's wave and its card at
        /// the same moment. The card took the cable, and only the wave's end
        /// was seen.
        #[test]
        fn all_of_a_wave_goes_out_before_the_card_that_came_with_it() {
            let dir = TempDir::new("light-first-wave");
            let on = running(&dir.0, Duration::from_millis(100));
            let wave = a_wave();
            on.device.lights.says(LightLayer::Nudges, wave.until());
            on.card("reminder", 1);
            assert!(on.wave(wave) > 5);
            on.until("the card on the screen", |on| on.shown().as_deref() == Some("live"));
            let (label, before) = on.uploads.lock().unwrap()[0].clone();
            assert_eq!(label, "live:reminder");
            assert!(on.pictures(0) > 5, "the keys showed it");
            assert_eq!(on.sim.state().frames.len(), before, "no frame of it came after the upload began");
        }

        /// A light that meets an upload shows from its beginning after it, and
        /// the next card waits for that too.
        #[test]
        fn a_light_that_met_an_upload_shows_after_it_before_the_next_card() {
            let dir = TempDir::new("light-first-met");
            let on = running(&dir.0, Duration::from_millis(500));
            on.card("now-playing", 1);
            on.until("the first upload", |on| !on.uploads.lock().unwrap().is_empty());
            let wave = a_wave();
            on.device.lights.says(LightLayer::Nudges, wave.until());
            on.card("reminder", 2);
            on.wave(wave);
            on.until("the second upload", |on| on.uploads.lock().unwrap().len() == 2);
            let (first, second) = {
                let uploads = on.uploads.lock().unwrap();
                (uploads[0].1, uploads[1].1)
            };
            assert!(on.pictures(first) > 5, "whole, after the first upload");
            assert_eq!(on.sim.state().frames.len(), second, "and before the second");
        }

        #[test]
        fn a_card_does_not_wait_for_a_light_that_never_ends() {
            let dir = TempDir::new("light-first-endless");
            let on = running(&dir.0, Duration::ZERO);
            let from = Instant::now();
            on.device.lights.says(LightLayer::Agent, crate::live::now_ms() + 3_600_000.0);
            on.card("calendar", 1);
            on.until("the card on the screen", |on| on.shown().as_deref() == Some("live"));
            let waited = from.elapsed().as_millis() as f64;
            assert!(waited >= crate::light_first::CARD_WAITS, "{waited}");
        }

        /// Nothing was ever uploaded from the app: the still comes after the
        /// card, and after one that was on its way when the live screen was
        /// turned off.
        #[test]
        fn a_card_goes_also_where_nobody_knows_what_was_there() {
            use crate::screen_lib::STILL_ID;
            let dir = TempDir::new("light-first-still");
            let on = running(&dir.0, Duration::from_millis(100));
            on.card("reminder", 1);
            on.until("the card on the screen", |on| on.shown().as_deref() == Some("live"));
            on.live.return_after("reminder", Duration::from_millis(50));
            on.until("the still", |on| on.shown().as_deref() == Some(STILL_ID));
            // Counted a moment after it is known to show.
            on.until("both counted", |on| on.library.lock().unwrap().state(RECORD).uploads_today == 2);

            on.card("reminder", 2);
            on.until("the next upload", |on| on.uploads.lock().unwrap().len() == 3);
            on.live.configure(Some(false), None, None, None, None).unwrap();
            on.until("the still again", |on| on.uploads.lock().unwrap().len() == 4);
            on.until("the screen", |on| on.shown().as_deref() == Some(STILL_ID));
        }

        /// A card's time ends while the user's own picture goes up: the
        /// picture stays, and later cards bring that one back.
        #[test]
        fn a_picture_the_user_uploads_over_a_card_stays() {
            let dir = TempDir::new("live-own-over-card");
            let on = running(&dir.0, Duration::from_millis(900));
            on.card("reminder", 1);
            on.until("the card on the screen", |on| on.shown().as_deref() == Some("live"));
            on.live.return_after("reminder", Duration::from_millis(300));
            let mine = on.own_picture(9);
            std::thread::sleep(Duration::from_millis(700));
            assert_eq!(on.shown().as_deref(), Some(mine.as_str()));
            assert_eq!(on.uploads.lock().unwrap().len(), 2, "the card and the picture, nothing else");

            on.card("reminder", 2);
            on.until("the next card", |on| on.shown().as_deref() == Some("live"));
            on.live.return_after("reminder", Duration::from_millis(50));
            on.until("the user's picture", |on| on.shown().as_deref() == Some(mine.as_str()));
            assert_eq!(on.uploads.lock().unwrap().len(), 4);
        }

        /// A card's upload is cut and the budget is used up: the card waits for
        /// the budget, and the worker sleeps meanwhile.
        #[test]
        fn a_cut_card_waits_for_the_budget_without_a_busy_loop() {
            let dir = TempDir::new("live-cut-budget");
            let on = running(&dir.0, Duration::ZERO);
            {
                let (mut lib, now) = (on.library.lock().unwrap(), crate::live::now_ms());
                while lib.live_mut().budget.tokens(now) > 1.5 {
                    assert!(lib.live_mut().budget.try_take(now));
                }
            }
            on.cuts.store(1, Ordering::SeqCst);
            on.card("reminder", 1);
            on.until("the cut", |on| on.live.has_card_from("reminder") && on.cuts.load(Ordering::SeqCst) == 0);
            // Past the next try.
            std::thread::sleep(Duration::from_millis(700));
            assert!(on.live.card_waiting("reminder"), "it waits for the budget");
            let passes = on.passes(1_500);
            assert!(passes <= 8, "{passes} passes");
            assert_eq!(on.uploads.lock().unwrap().len(), 1);
        }

        /// The time of a card whose upload was cut ends before the next try:
        /// the part of it that is there goes as well.
        #[test]
        fn a_card_cut_short_leaves_the_screen_without_a_busy_loop() {
            use crate::screen_lib::STILL_ID;
            let dir = TempDir::new("live-cut-back");
            let on = running(&dir.0, Duration::ZERO);
            on.cuts.store(1, Ordering::SeqCst);
            on.card("reminder", 1);
            on.until("the cut", |on| on.live.card_shown("reminder"));
            on.live.drop_pending("reminder");
            on.live.return_after("reminder", Duration::from_millis(1));
            let passes = on.passes(300);
            assert!(passes <= 8, "{passes} passes");
            // The keyboard takes nothing for some seconds after a cut upload.
            on.until("the still", |on| on.shown().as_deref() == Some(STILL_ID));
        }

        #[test]
        fn a_keyboard_unplugged_under_a_card_gets_its_picture_back_later() {
            use crate::screen_lib::STILL_ID;
            let dir = TempDir::new("live-unplugged");
            let on = running(&dir.0, Duration::ZERO);
            // A tried card with the cable out: its return falls due before it
            // could go.
            on.cable(false);
            on.card("reminder", 1);
            let _ = on.live.send_now();
            on.live.return_after("reminder", Duration::from_millis(100));
            let passes = on.passes(2_000);
            assert!(passes <= 40, "{passes} passes");
            assert!(on.uploads.lock().unwrap().is_empty());
            on.cable(true);
            on.until("the card, then the still", |on| {
                on.shown().as_deref() == Some(STILL_ID) && on.uploads.lock().unwrap().len() >= 2
            });

            // Out while the card is on the screen.
            on.card("calendar", 2);
            on.until("the card on the screen", |on| on.shown().as_deref() == Some("live"));
            on.cable(false);
            on.live.return_after("calendar", Duration::from_millis(10));
            let passes = on.passes(1_500);
            assert!(passes <= 30, "{passes} passes");
            on.cable(true);
            on.until("the still again", |on| on.shown().as_deref() == Some(STILL_ID));
        }

        /// The card is on another keyboard than the one on the cable now.
        #[test]
        fn nothing_comes_after_a_card_on_a_keyboard_it_is_not_on() {
            use kb_protocol::sonix::screen::Frame;
            let dir = TempDir::new("live-switched");
            let on = running(&dir.0, Duration::ZERO);
            let item = crate::dto::LiveItem { source: "reminder".into(), name: "x".into() };
            let card = ScreenAnimation::still(Frame::filled(1));
            on.library.lock().unwrap().live_uploaded("ajazz-ak980-pro", &card, "c0", &item).unwrap();
            on.live.return_after("reminder", Duration::from_millis(1));
            assert_eq!(on.live.state().unwrap().restore, None, "not offered here");
            on.live.configure(None, None, None, Some(true), None).unwrap();
            let passes = on.passes(1_000);
            assert!(passes <= 8, "{passes} passes");
            assert!(on.uploads.lock().unwrap().is_empty());
            // A card for this keyboard goes, and stays its time.
            on.card("calendar", 2);
            on.until("the card on the screen", |on| on.shown().as_deref() == Some("live"));
            std::thread::sleep(Duration::from_millis(700));
            assert_eq!(on.uploads.lock().unwrap().len(), 1);
        }

        #[test]
        fn the_mirror_leaves_a_silent_or_waiting_keyboard_alone() {
            for faults in ["silent"] {
                let dir = TempDir::new(&format!("actor-mirror-{faults}"));
                let (mut a, sim) = actor(&dir.0, faults);
                a.handle(Request::SetMirror(Some(MirrorExpect::default())));
                let sent = sim.state().packets.len();
                let errors = errors_noted(&a);
                for _ in 0..3 {
                    a.send_mirror();
                }
                assert_eq!(sim.state().packets.len(), sent, "{faults}: nothing asked");
                assert_eq!(errors_noted(&a), errors, "{faults}: nothing noted");
            }
            // A keyboard that answers is mirrored.
            let dir = TempDir::new("actor-mirror-ok");
            let (mut a, sim) = actor(&dir.0, "");
            a.handle(Request::SetMirror(Some(MirrorExpect::default())));
            let sent = sim.state().packets.len();
            a.send_mirror();
            assert!(sim.state().packets.len() > sent);
        }

        fn save(a: &mut Actor) -> Result<(), String> {
            call(a, |r| Request::ApplyEffect(settings(), None, FeatureId::LightingEffect, r))
        }

        /// How often the simulated keyboard's command channel was opened.
        fn opens(a: &Actor) -> usize {
            let Ports::Sim(board) = &a.ports else { unreachable!() };
            board.opened.load(Ordering::SeqCst)
        }

        /// The wait before background work opens the channel again is over.
        fn wait_over(a: &mut Actor) {
            a.channel_failed.as_mut().expect("a channel that failed").until = Instant::now();
        }

        /// An owner's AK980 PRO (report 117): on the cable, and its command
        /// channel takes nothing. It is said so, with what helps, and it
        /// works once the cable was out.
        #[test]
        fn a_keyboard_that_takes_nothing_works_after_a_replug() {
            let dir = TempDir::new("actor-stalled");
            let (mut a, sim) = actor(&dir.0, "stalled");
            a.handle(Request::ConfirmFirmware("3.01".into()));
            // The first try to read it, and one more on a new handle.
            assert_eq!(opens(&a), 2);
            let k = info(&a);
            assert!(k.stalled && k.aa_status.is_none());
            let why = |k: &KeyboardInfo, id| k.feature_states.iter().find(|s| s.id == id).unwrap().reason;
            assert_eq!(why(&k, FeatureId::LightingEffect), Some(Reason::NoResponse));
            // The user's save tries at once, and says what is the matter.
            let e = save(&mut a).unwrap_err();
            assert!(e.contains("took no report"), "{e}");
            assert_eq!(opens(&a), 3, "once: it is known by now");
            assert!(sim.state().packets.is_empty(), "nothing reached it");
            assert!(!a.went_out, "so nobody is asked whether it worked");
            cable(&mut a, false);
            assert!(a.channel_failed.is_none());
            cable(&mut a, true);
            let k = info(&a);
            assert!(!k.stalled && k.aa_status.is_some(), "read at once, with nobody asking for it");
            assert_eq!(why(&k, FeatureId::LightingEffect), None);
            save(&mut a).unwrap();
            assert!(!sim.state().sent(cmd::SET_EFFECT).is_empty());
        }

        #[test]
        fn a_keyboard_that_takes_nothing_is_asked_less_and_less() {
            let dir = TempDir::new("actor-stalled-waits");
            let (mut a, sim) = actor(&dir.0, "stalled");
            let left = |a: &Actor| a.stalled_until().expect("left alone").saturating_duration_since(Instant::now());
            a.handle(Request::ConfirmFirmware("3.01".into()));
            a.handle(Request::SetLayer(LightLayer::Gauges, Some(frame(&[(1, 9)], 1.0))));
            a.handle(Request::SetMirror(Some(MirrorExpect::default())));
            let mut tried = opens(&a);
            for wait in [30, 120, 120] {
                let now = left(&a);
                assert!(now <= Duration::from_secs(wait) && now > Duration::from_secs(wait - 5), "{wait}: {now:?}");
                // Neither frames, the mirror, the clock nor a look at what is
                // plugged in open it meanwhile.
                a.clock_due = Some((Instant::now(), CLOCK_ATTEMPTS));
                a.run_clock_due(Instant::now());
                assert_eq!(a.clock_due.map(|(_, left)| left), Some(CLOCK_ATTEMPTS), "no attempt is used up");
                for _ in 0..3 {
                    a.send_live();
                    a.send_mirror();
                    a.enumerate();
                }
                assert_eq!(opens(&a), tried, "{wait}");
                // The user's own try goes at once and changes none of that.
                assert!(save(&mut a).unwrap_err().contains("took no report"));
                tried += 1;
                assert_eq!(opens(&a), tried, "{wait}: the save");
                assert!(left(&a) <= now && a.channel_failed.as_ref().unwrap().stalls <= 3);
                wait_over(&mut a);
                a.enumerate();
                tried += 1;
                assert_eq!(opens(&a), tried, "{wait}: asked once");
            }
            assert!(info(&a).stalled);
            // It answers without the cable having been out: known by the
            // next question, the app's own or the user's.
            sim.state().faults.stalls = 0;
            call(&mut a, Request::AskAgain).unwrap();
            let k = info(&a);
            assert!(!k.stalled && k.aa_status.is_some() && a.channel_failed.is_none());
            sim.state().faults.stalls = usize::MAX;
            assert!(save(&mut a).is_err());
            a.enumerate();
            assert!(info(&a).stalled);
            assert!(call(&mut a, Request::AskAgain).unwrap_err().contains("took no report"));
            sim.state().faults.stalls = 0;
            wait_over(&mut a);
            a.enumerate();
            assert!(!info(&a).stalled);
        }

        /// It is asked at once when the window comes on screen and when the
        /// computer was asleep.
        #[test]
        fn a_keyboard_that_takes_nothing_is_asked_when_someone_is_back() {
            let dir = TempDir::new("actor-stalled-back");
            let (mut a, sim) = actor(&dir.0, "stalled");
            let tried = opens(&a);
            a.enumerate();
            assert_eq!(opens(&a), tried);
            a.handle(Request::LookedAt);
            a.enumerate();
            assert_eq!(opens(&a), tried + 1, "the window");
            a.enumerate();
            assert_eq!(opens(&a), tried + 1);
            a.enumerated_ms -= 60_000;
            sim.state().faults.stalls = 0;
            a.enumerate();
            assert_eq!(opens(&a), tried + 2, "the computer slept");
            assert!(!info(&a).stalled);
            // One that answers is not asked for it.
            let asked = sim.state().packets.len();
            a.handle(Request::LookedAt);
            a.enumerated_ms -= 60_000;
            a.enumerate();
            assert_eq!((opens(&a), sim.state().packets.len()), (tried + 2, asked));
        }

        /// However long it takes nothing, the clock sync is only put off.
        #[test]
        fn the_clock_waits_for_a_keyboard_that_takes_nothing() {
            let dir = TempDir::new("actor-stalled-clock");
            let (mut a, sim) = actor(&dir.0, "stalled");
            a.handle(Request::ConfirmFirmware("3.01".into()));
            a.clock_due = Some((Instant::now(), CLOCK_ATTEMPTS));
            for _ in 0..5 {
                wait_over(&mut a);
                a.run_clock_due(Instant::now() + Duration::from_secs(600));
                let (due, attempts) = a.clock_due.expect("put off");
                assert_eq!(attempts, CLOCK_ATTEMPTS);
                assert!(due > Instant::now(), "not at once again");
            }
            assert!(sim.state().sent(cmd::CLOCK).is_empty());
            sim.state().faults.stalls = 0;
            wait_over(&mut a);
            a.enumerate();
            assert!(!a.is_stalled() && a.clock_due.is_some());
        }

        /// Where opening sends nothing, opening is no answer: the pages
        /// stop saying it once the keyboard took something. "Try again" on
        /// one that can't be asked leaves it to the next save.
        #[test]
        fn opening_a_keyboard_that_takes_nothing_is_no_answer() {
            let dir = TempDir::new("actor-stalled-open");
            let (mut a, _sim) = ff13_actor(&dir.0);
            let stall = |a: &mut Actor| {
                a.command = None;
                let path = a.command_path.clone().unwrap();
                a.note_channel_failed(path, false, true);
                assert!(a.is_stalled());
            };
            stall(&mut a);
            assert!(a.with_open_background(|_| Ok(())).is_err(), "not before its time");
            a.with_open(|_| Ok(())).unwrap();
            assert!(a.is_stalled() && a.command.is_some());
            a.enumerate();
            assert!(info(&a).stalled);
            a.with_command(|d| d.apply_effect(&settings(), None)).unwrap();
            assert!(!a.is_stalled(), "it took something");
            stall(&mut a);
            call(&mut a, Request::AskAgain).unwrap();
            assert!(!info(&a).stalled);
        }

        /// A first read that stalls gets a second handle; a write that
        /// stalls is the user's to send again.
        #[test]
        fn a_read_is_tried_once_more_and_a_write_never() {
            let dir = TempDir::new("actor-stalled-once");
            let (mut a, sim) = actor_with(&dir.0, "", |sim| sim.state().faults.stalls = 1);
            assert_eq!(opens(&a), 2);
            assert!(!info(&a).stalled && info(&a).aa_status.is_some(), "nobody noticed");
            a.handle(Request::ConfirmFirmware("3.01".into()));
            // One write of a save: the keyboard is asked on a new handle, and
            // answers. The save failed, and nobody is told to pull a cable.
            sim.state().faults.stalls = 1;
            let e = save(&mut a).unwrap_err();
            assert!(e.contains("no answer to a write") && !kb_transport::stalled(&e), "{e}");
            assert_eq!(opens(&a), 3);
            assert!(sim.state().sent(cmd::SET_EFFECT).is_empty(), "not sent again");
            a.enumerate();
            assert!(!info(&a).stalled && info(&a).aa_status.is_some());
            save(&mut a).unwrap();
            // It doesn't answer there either: now it is said.
            let sent = sim.state().sent(cmd::SET_EFFECT).len();
            sim.state().faults.stalls = 2;
            let e = save(&mut a).unwrap_err();
            assert!(kb_transport::stalled(&e), "{e}");
            assert_eq!((opens(&a), sim.state().sent(cmd::SET_EFFECT).len()), (4, sent));
            a.enumerate();
            assert!(info(&a).stalled);
            save(&mut a).unwrap();
            a.enumerate();
            assert!(!info(&a).stalled);
        }

        #[test]
        fn a_failing_aa_channel_is_not_opened_again_with_every_frame() {
            let dir = TempDir::new("actor-reopen");
            let (mut a, sim) = actor(&dir.0, "");
            a.handle(Request::ConfirmFirmware("3.01".into()));
            let first = a.keyboard_backups()[0].file.clone();
            a.handle(Request::SetLayer(LightLayer::Gauges, Some(frame(&[(1, 9)], 1.0))));
            a.send_live();
            let Ports::Sim(board) = &a.ports else { unreachable!() };
            let (dead, opened) = (board.dead.clone(), board.opened.clone());
            // The keyboard stays listed, but its channel dies: the next frame
            // fails, and every open after it fails in the full read.
            dead.store(true, Ordering::SeqCst);
            let next = sim.state().packets.len() + 1;
            sim.state().faults.fail_write = Some(next);
            a.send_live();
            assert!(a.command.is_none(), "the failed handle went");
            let opens = opened.load(Ordering::SeqCst);
            a.handle(Request::SetMirror(Some(MirrorExpect::default())));
            for _ in 0..10 {
                a.send_live();
                a.send_mirror();
            }
            assert_eq!(opened.load(Ordering::SeqCst), opens, "frames and the mirror wait");
            // The user's own write tries once, and says why it failed.
            let e = call(&mut a, |r| Request::ApplyEffect(settings(), None, FeatureId::LightingEffect, r)).unwrap_err();
            assert!(e.contains("the handle died"), "{e}");
            assert_eq!(opened.load(Ordering::SeqCst), opens + 1);
            a.send_live();
            assert_eq!(opened.load(Ordering::SeqCst), opens + 1, "and frames wait again");
            // A restore says no keyboard could be read, not that the backup
            // is another keyboard's.
            let e = call(&mut a, |reply| Request::RestoreKeyboard { file: first, color: None, reply }).unwrap_err();
            assert!(e.starts_with(ERR_KEYBOARD_NOT_READ), "{e}");
            // Once the wait is over, a frame opens it again.
            let path = a.command_path.clone().unwrap();
            a.channel_failed = Some(ChannelFailed { path, until: Instant::now(), stalls: 0 });
            a.send_live();
            assert_eq!(opened.load(Ordering::SeqCst), opens + 3);
        }
    }
}
