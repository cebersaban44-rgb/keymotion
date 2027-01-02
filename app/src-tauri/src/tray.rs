//! Running in the background.
//!
//! Closing the window hides it, and the app goes on beside the clock: the
//! focus timer, reminders, calendar cards, the live screen and the key
//! gauges only work while it runs. The tray icon brings the window back
//! (left click) and has a menu:
//!
//! * while a new version waits, "Update available: Keymotion 1.1.0" (or,
//!   downloaded by "update by itself", "Install now: …"), which opens the
//!   update dialog;
//! * the keyboard and its connection (and battery, without the cable unless
//!   the keyboard reports it there);
//! * Open Keymotion;
//! * Inbox (and the unread count), which opens the window on the inbox;
//! * Focus timer ▸ the phase and the minutes left, start / pause / resume,
//!   skip to the next phase, stop;
//! * Reminders ▸ the next one, on / off;
//! * System gauges on the keys (on / off; RAM only, no flash write);
//! * Music mode (on / off; RAM only, no flash write);
//! * Profiles ▸ each profile, the keyboard's own ticked;
//! * Quit.
//!
//! The icon carries a green dot while Keymotion has something to tell (a new
//! version, an unread message), or an amber one while the keyboard's battery
//! is low (tray_icon.rs); the tooltip names all of it.
//!
//! "Quit" ends the app the way closing the window did before: it asks
//! about unsaved changes and waits for a flash write. A profile chosen in
//! the menu is not loaded from here: the window opens on the Profiles page
//! with that profile's confirmation, since every flash write needs the
//! user's yes.
//!
//! The menu's words come from the UI (`tray_texts`) in its language,
//! English until the UI has sent them. The menu is made once; later only
//! its items change (texts, ticks, the profile list), so an open menu stays
//! open and its minutes count down.

use crate::device::{DeviceHandle, EVENT_KEYBOARDS_CHANGED};
use crate::dto::{
    BackgroundSettings, Connection, PomodoroPhase, PomodoroState, PomodoroStatus, ReminderState, TrayTexts,
};
use crate::games::{GamesHandle, EVENT_GAMES};
use crate::gauges::{GaugesHandle, EVENT_GAUGES};
use crate::music::{MusicHandle, EVENT_MUSIC};
use crate::pomodoro::{PomodoroAction, PomodoroHandle, EVENT_POMODORO};
use crate::reminders::{RemindersHandle, EVENT_REMINDERS};
use crate::tray_icon::{self, Dot};
use crate::updates::{Updates, EVENT_UPDATE};
use crate::usage::tally::RunNote;
use crate::{notify, settings};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ZonedDateTime};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::menu::{CheckMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Listener, Manager, Wry};

const TRAY_ID: &str = "main";
/// Windows starts the app with this when it starts with Windows: the
/// window stays hidden, only the tray icon shows.
pub const ARG_HIDDEN: &str = "--hidden";
/// Beside [`ARG_HIDDEN`]: Windows starts the app only to look for new
/// messages (look.rs). The settings say so too; either is enough, so a
/// settings file that was lost doesn't leave the app running.
pub const ARG_LOOK: &str = "--look";
/// keymotion-cli started the app for an agent (or `keymotion://background`
/// did): the window stays hidden as with [`ARG_HIDDEN`], but this is not a
/// start with Windows. A running app that gets it shows nothing.
pub const ARG_BACKGROUND: &str = "--background";
/// The value's name in the `Run` key.
pub const RUN_NAME: &str = "Keymotion";
const FILE: &str = "background.json";
const VERSION: u32 = 1;

/// The UI opens the Profiles page on this profile's confirmation.
pub const EVENT_TRAY_PROFILE: &str = "tray-profile";
/// The window was shown (`true`) or hidden (`false`): hidden in the tray,
/// or minimized.
pub const EVENT_WINDOW_SHOWN: &str = "window-shown";

const PROFILE_PREFIX: &str = "profile:";
/// How often the minutes are brought up to date while the focus timer
/// runs; otherwise the menu changes when something happens (and hourly,
/// for the reminder's "tomorrow").
const TICK_RUNNING: Duration = Duration::from_secs(10);
const TICK_IDLE: Duration = Duration::from_secs(600);
/// Changes that come together (a profile load writes several parts) are
/// shown at once.
const SETTLE: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Stored {
    close_to_tray: bool,
    /// The user wants the look for new messages at sign-in (look.rs). Kept
    /// while "start with Windows" is on, for when it is turned off again.
    look: bool,
    /// What Windows starts at sign-in is that look, not the app.
    look_only: bool,
    // Older files also hold `noticeShown` (the notice used to come once per
    // computer); it is read and ignored.
}

impl Default for Stored {
    fn default() -> Self {
        Self { close_to_tray: true, look: false, look_only: false }
    }
}

/// What makes Windows start the app at sign-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Entry {
    there: bool,
    /// Turned off in Task Manager or Settings; it can be turned on again
    /// from here (GitHub's copy).
    off: bool,
    /// Only Windows' settings or a policy can change it (the Store's copy).
    locked: bool,
}

/// The settings as the page shows them.
fn shown(stored: Stored, entry: Entry) -> BackgroundSettings {
    let starts = entry.there && !stored.look_only;
    BackgroundSettings {
        close_to_tray: stored.close_to_tray,
        start_with_windows: starts,
        start_turned_off: starts && entry.off,
        start_locked: entry.locked,
        look_at_sign_in: entry.there && stored.look_only && !entry.off,
    }
}

/// What to keep for the settings `wanted`, and whether Windows' entry is to
/// be made (`true`; anew, if it was turned off) or taken away. An entry only
/// Windows can change stays, and so does what it is for.
fn plan(stored: Stored, entry: Entry, wanted: BackgroundSettings) -> (Stored, Option<bool>) {
    let now = shown(stored, entry);
    let mut next = Stored { close_to_tray: wanted.close_to_tray, ..stored };
    if entry.locked {
        return (next, None);
    }
    let look_changed = wanted.look_at_sign_in != now.look_at_sign_in;
    if look_changed {
        next.look = wanted.look_at_sign_in;
    } else if !entry.there {
        // Removed outside the app (uninstalled and installed again, a
        // cleaning tool): both show off, and stay off.
        next.look = false;
    }
    let made = wanted.start_with_windows || next.look;
    next.look_only = made && !wanted.start_with_windows;
    // Turned off in Task Manager, only the switch itself turns it on again,
    // not another setting changed beside it.
    let pressed = (wanted.start_with_windows && !wanted.start_turned_off) || (look_changed && next.look);
    // What it is for changed: the entry says that too.
    let other = !entry.off && next.look_only != stored.look_only;
    let change = if made && (!entry.there || (entry.off && pressed) || other) {
        Some(true)
    } else if !made && entry.there {
        Some(false)
    } else {
        None
    };
    (next, change)
}

/// Background settings and the tray's state (managed Tauri state).
pub struct Background {
    stored: Mutex<Stored>,
    texts: Mutex<TrayTexts>,
    dir: Option<PathBuf>,
    /// "Quit" was chosen: the next close ends the app instead of hiding it.
    quitting: AtomicBool,
    /// The "still running" notice was shown in this run of the app.
    notice_given: AtomicBool,
    /// The UI has sent its words (until then they are English).
    texts_received: AtomicBool,
    /// The window was minimized when last looked at.
    minimized: AtomicBool,
    refresh: Mutex<Option<Sender<()>>>,
    /// The keyboard simulator runs: starting with Windows belongs to the
    /// installed copy, whose `Run` value is neither read nor written.
    simulated: bool,
}

/// The keyboard simulator does not touch starting with Windows.
pub const ERR_START_SIMULATED: &str =
    "not with the keyboard simulator: starting with Windows belongs to the installed copy";

/// Do what [`plan`] says, so that a step that fails leaves settings and
/// Windows agreeing: an entry goes before the settings forget what it is
/// for, and one that can't be made leaves the settings as they were.
fn carry_out(
    stored: Stored,
    next: Stored,
    change: Option<bool>,
    save: impl Fn(Stored) -> Result<(), String>,
    set_entry: impl Fn(bool) -> Result<(), String>,
) -> Result<(), String> {
    if change == Some(false) {
        set_entry(false)?;
    }
    if next != stored {
        save(next)?;
    }
    if change == Some(true) {
        if let Err(e) = set_entry(true) {
            if next != stored {
                if let Err(e) = save(stored) {
                    tracing::warn!("background settings not put back: {e}");
                }
            }
            return Err(e);
        }
    }
    Ok(())
}

impl Background {
    pub fn open(dir: Option<PathBuf>) -> Arc<Self> {
        Self::open_as(dir, crate::simulated())
    }

    fn open_as(dir: Option<PathBuf>, simulated: bool) -> Arc<Self> {
        let stored = dir.as_deref().and_then(|d| settings::load::<Stored>(d, FILE, VERSION)).unwrap_or_default();
        Arc::new(Self {
            stored: Mutex::new(stored),
            texts: Mutex::new(TrayTexts::default()),
            dir,
            quitting: AtomicBool::new(false),
            notice_given: AtomicBool::new(false),
            texts_received: AtomicBool::new(false),
            minimized: AtomicBool::new(false),
            refresh: Mutex::new(None),
            simulated,
        })
    }

    fn stored(&self) -> Stored {
        self.stored.lock().map(|s| *s).unwrap_or_default()
    }

    fn save(&self, next: Stored) -> Result<(), String> {
        if let Some(dir) = &self.dir {
            settings::save(dir, FILE, VERSION, next).map_err(|e| format!("settings not saved: {e}"))?;
        }
        if let Ok(mut s) = self.stored.lock() {
            *s = next;
        }
        Ok(())
    }

    /// What Windows holds: the `Run` value, or in the Store build the
    /// package's startup task.
    fn entry(&self) -> Entry {
        if self.simulated {
            return Entry { there: false, off: false, locked: true };
        }
        if crate::channel::store() {
            use kb_winsys::startup::TaskState;
            let state = kb_winsys::startup::task_state(crate::channel::STARTUP_TASK)
                .map_err(|e| tracing::warn!("startup task not read: {e}"))
                .ok();
            return Entry {
                there: state.is_some_and(TaskState::starts),
                off: false,
                locked: matches!(state, Some(TaskState::OffByUser | TaskState::OffByPolicy | TaskState::OnByPolicy)),
            };
        }
        let entry = kb_winsys::startup::entry(RUN_NAME);
        Entry { there: entry.is_some(), off: entry.is_some_and(|e| e.disabled), locked: false }
    }

    pub fn settings(&self) -> BackgroundSettings {
        shown(self.stored(), self.entry())
    }

    /// Windows starts the app only to look for new messages.
    pub fn only_looks(&self) -> bool {
        self.stored().look_only
    }

    /// Make Windows start this exe, hidden, when the user signs in, or not;
    /// `look_only`: only to look for new messages.
    fn set_entry(&self, wanted: bool, look_only: bool) -> Result<(), String> {
        if crate::channel::store() {
            if wanted {
                let state = kb_winsys::startup::task_enable(crate::channel::STARTUP_TASK)?;
                tracing::info!(?state, "startup task");
            } else {
                kb_winsys::startup::task_disable(crate::channel::STARTUP_TASK)?;
                tracing::info!("startup task turned off");
            }
            return Ok(());
        }
        if wanted {
            let exe = std::env::current_exe().map_err(|e| format!("program path unknown: {e}"))?;
            let args: &[&str] = if look_only { &[ARG_HIDDEN, ARG_LOOK] } else { &[ARG_HIDDEN] };
            kb_winsys::startup::set(RUN_NAME, &kb_winsys::startup::command_line(&exe, args))
        } else {
            kb_winsys::startup::remove(RUN_NAME)
        }
    }

    /// The GitHub copy handed its start with Windows to this one (the Store
    /// build; handoff.rs): turn the startup task on, unless the user or a
    /// policy decides it. What it does then, start or only look, is in the
    /// settings both copies share.
    pub fn take_startup(&self) {
        let entry = self.entry();
        if !crate::channel::store() || entry.there || entry.locked {
            return;
        }
        match self.set_entry(true, self.only_looks()) {
            Ok(()) => {
                tracing::info!(entry = ?self.entry(), "start with Windows taken over from the GitHub copy");
            }
            Err(e) => tracing::warn!("start with Windows not taken over: {e}"),
        }
    }

    /// Store the choices. Starting with Windows, and the look for messages,
    /// share one entry in Windows (the `Run` value for this exe, started
    /// hidden, or the Store package's startup task); the settings say which
    /// of the two it is for.
    pub fn configure(&self, wanted: BackgroundSettings) -> Result<BackgroundSettings, String> {
        let (stored, entry) = (self.stored(), self.entry());
        if self.simulated && (wanted.start_with_windows || wanted.look_at_sign_in) {
            return Err(ERR_START_SIMULATED.into());
        }
        let (next, change) = plan(stored, entry, wanted);
        carry_out(stored, next, change, |s| self.save(s), |on| self.set_entry(on, next.look_only))?;
        if next != stored || change.is_some() {
            tracing::info!(?next, ?change, "background settings");
        }
        Ok(self.settings())
    }

    pub fn set_texts(&self, texts: TrayTexts) {
        if let Ok(mut t) = self.texts.lock() {
            if t.locale != texts.locale {
                tracing::info!(locale = %texts.locale, "tray menu language");
            }
            *t = texts;
        }
        self.texts_received.store(true, Ordering::SeqCst);
    }

    pub fn texts_received(&self) -> bool {
        self.texts_received.load(Ordering::SeqCst)
    }

    pub fn texts(&self) -> TrayTexts {
        self.texts.lock().map(|t| t.clone()).unwrap_or_default()
    }

    pub fn quitting(&self) -> bool {
        self.quitting.load(Ordering::SeqCst)
    }

    /// The user stayed after "Quit" asked about unsaved changes.
    pub fn quit_cancelled(&self) {
        self.quitting.store(false, Ordering::SeqCst);
    }

    /// Tell the coding agents' hooks: a Keymotion the user quit stays closed
    /// (the owner's decision, 2026-11-23); staying after all undoes it. The
    /// tray's "Quit", and closing the window when it is not kept in the tray:
    /// Windows shutting down or signing out is no quit (it closes no window
    /// through its close button).
    pub fn tell_agents(app: &AppHandle, quit: bool) {
        if let Some(agents) = app.try_state::<Arc<crate::agent::AgentHandle>>() {
            agents.quitting(quit);
        }
    }

    /// True once per run of the app: the first time the window is hidden
    /// (owner's decision, 2026-11-12). Started hidden with Windows, the
    /// window is not closed until the user opens it, so no notice comes then.
    fn take_notice(&self) -> bool {
        !self.notice_given.swap(true, Ordering::SeqCst)
    }

    /// The window is `minimized` now: whether that changed since the last
    /// look.
    fn minimized_changed(&self, minimized: bool) -> bool {
        self.minimized.swap(minimized, Ordering::SeqCst) != minimized
    }
}

/// The command line asks for the app without its window, for an agent
/// ([`ARG_BACKGROUND`] or `keymotion://background`). Not a start with
/// Windows: that is [`ARG_HIDDEN`].
pub fn background_start<S: AsRef<str>>(args: &[S]) -> bool {
    args.iter().any(|a| a.as_ref() == ARG_BACKGROUND)
        || crate::updates::link(args) == Some(crate::updates::Link::Background)
}

/// Bring the main window back: shown, restored, in front.
pub fn show_main(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else { return };
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
    window_shows(app);
    crate::usage::record(|t| t.note_run(RunNote::Window));
}

/// The window was resized or gained or lost the focus: when it was just
/// minimized or restored, tell the UI as for hiding it in the tray, so the
/// pages that read the sound or the gauges for the window stop while nobody
/// sees it. A window hidden in the tray was told already.
pub fn follow_minimized(window: &tauri::Window) {
    let app = window.app_handle();
    let Some(bg) = app.try_state::<Arc<Background>>() else { return };
    let minimized = window.is_minimized().unwrap_or(false);
    if !bg.minimized_changed(minimized) || !window.is_visible().unwrap_or(true) {
        return;
    }
    tracing::debug!(minimized, "window minimized or restored");
    if minimized {
        let _ = app.emit(EVENT_WINDOW_SHOWN, false);
    } else {
        window_shows(app);
    }
}

/// The window is on screen again. Someone looks: a keyboard that took
/// nothing so far is asked now ([`crate::device::Request::LookedAt`]).
fn window_shows(app: &AppHandle) {
    let _ = app.emit(EVENT_WINDOW_SHOWN, true);
    if let Some(device) = app.try_state::<Arc<DeviceHandle>>() {
        let _ = device.send(crate::device::Request::LookedAt);
    }
}

/// The window's close button (or Alt+F4): hide the window instead, when the
/// user keeps the app in the tray and has not chosen "Quit". Returns
/// whether it was hidden.
pub fn hide_on_close(window: &tauri::Window) -> bool {
    let app = window.app_handle();
    let Some(bg) = app.try_state::<Arc<Background>>() else { return false };
    if bg.quitting() || !bg.stored().close_to_tray {
        return false;
    }
    if let Err(e) = window.hide() {
        tracing::warn!("window not hidden: {e}");
        return false;
    }
    let _ = app.emit(EVENT_WINDOW_SHOWN, false);
    tracing::info!("window hidden; running in the tray");
    crate::usage::record(|t| t.note_run(RunNote::Tray));
    if bg.take_notice() {
        let texts = bg.texts();
        let app_id = notify::app_id(&app.config().identifier);
        std::thread::spawn(move || {
            if let Err(e) = notify::show(&app_id, &texts.hidden_title, &texts.hidden_body) {
                tracing::warn!("background notice not shown: {e}");
            }
        });
    }
    true
}

/// "Quit": close the window for real. Closing asks first when something is
/// unsaved or a flash write runs (`lib.rs`), so the window is shown then.
fn quit(app: &AppHandle) {
    let bg = app.state::<Arc<Background>>();
    bg.quitting.store(true, Ordering::SeqCst);
    tracing::info!("quit chosen in the tray");
    Background::tell_agents(app, true);
    let Some(window) = app.get_webview_window("main") else {
        app.exit(0);
        return;
    };
    if crate::close_needs_asking(app) {
        show_main(app);
    }
    if let Err(e) = window.close() {
        tracing::warn!("window not closed: {e}");
        app.exit(0);
    }
}

/// Bring the menu up to date soon (the profiles, the focus timer or the
/// words changed).
pub fn refresh(app: &AppHandle) {
    let Some(bg) = app.try_state::<Arc<Background>>() else { return };
    let tx = bg.refresh.lock().ok().and_then(|tx| tx.clone());
    if let Some(tx) = tx {
        let _ = tx.send(());
    }
}

// ------------------------------------------------------------------- view

/// The keyboard line's facts.
#[derive(Debug, Clone, PartialEq)]
struct KeyboardLine {
    model_id: String,
    name: String,
    connection: Connection,
    /// Bluetooth: Windows sees it connected (`KeyboardInfo::ble_connected`);
    /// always true on the other connections.
    connected: bool,
    /// On the cable, and it takes nothing (`KeyboardInfo::stalled`).
    stalled: bool,
    battery: Option<u8>,
    /// The keyboard reports its battery on the cable too
    /// (`KeyboardInfo::battery_over_usb`); else a reading there is the last
    /// Bluetooth one, and the menu leaves it out.
    battery_over_usb: bool,
}

/// What the menu is made from.
#[derive(Debug, Clone, Default)]
struct Facts {
    keyboard: Option<KeyboardLine>,
    pomodoro: Option<PomodoroState>,
    /// Reminders on, and the next one (when, title).
    reminders: Option<(bool, Option<(f64, String)>)>,
    gauges: Option<bool>,
    music: Option<bool>,
    /// Id, name (empty: the built-in one) and whether the keyboard has it.
    profiles: Vec<(String, String, bool)>,
    /// A new version waits: its number, and whether it is downloaded.
    update: Option<(String, bool)>,
    /// A game session runs: the game and when it started.
    game: Option<(String, f64)>,
    /// Per-app profiles run (on and not paused).
    auto: bool,
    /// Unread items in the inbox.
    inbox_unread: u32,
    /// One of them is worth the icon's dot (`Inbox::calls`).
    inbox_calls: bool,
}

/// Everything the menu shows, as text: what changed is set on its item.
#[derive(Debug, Clone, PartialEq, Default)]
struct View {
    /// The first line while a new version waits.
    update: Option<String>,
    keyboard: String,
    /// The line under the keyboard's while a game session runs.
    game: Option<String>,
    open: String,
    /// "Inbox (3)".
    inbox: String,
    focus: String,
    focus_status: String,
    focus_toggle: String,
    /// Skip and stop are usable (the timer runs or is paused).
    focus_active: bool,
    focus_skip: String,
    focus_stop: String,
    reminders: String,
    reminders_next: String,
    reminders_on_label: String,
    reminders_on: bool,
    gauges_label: String,
    gauges_on: bool,
    music_label: String,
    music_on: bool,
    profiles_label: String,
    profiles: Vec<(String, String, bool)>,
    auto_label: String,
    auto_on: bool,
    quit: String,
    tooltip: String,
    dot: Dot,
}

/// The keyboard's battery is low at this level or under (Konu 7.1a: a
/// notification at 15 % and at 5 %, the icon's amber dot while low)...
pub const BATTERY_LOW: u8 = 15;
pub const BATTERY_EMPTY: u8 = 5;
/// ... and warns again only after it was charged above this.
pub const BATTERY_REARM: u8 = 20;

/// The battery reading that counts for the warning: only away from the
/// cable (on the cable the keyboard charges, and an "04 xx" keyboard shows
/// its last Bluetooth reading there), and only while the keyboard is there
/// (a Bluetooth keyboard on another channel or asleep keeps an old reading).
fn wireless_battery(k: Option<&KeyboardLine>) -> Option<u8> {
    k.filter(|k| k.connection != Connection::Usb && k.connected).and_then(|k| k.battery)
}

/// A low battery notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BatteryAlert {
    Low,
    Empty,
}

/// Which notification a battery reading calls for: each level once, until
/// the battery was above [`BATTERY_REARM`] again. No reading (the cable, no
/// keyboard) changes nothing.
#[derive(Debug, Default)]
struct BatteryAlerts {
    given: Option<BatteryAlert>,
}

impl BatteryAlerts {
    fn next(&mut self, battery: Option<u8>) -> Option<BatteryAlert> {
        let n = battery?;
        if n > BATTERY_REARM {
            self.given = None;
            return None;
        }
        let due = if n <= BATTERY_EMPTY {
            BatteryAlert::Empty
        } else if n <= BATTERY_LOW {
            BatteryAlert::Low
        } else {
            return None;
        };
        match (self.given, due) {
            (Some(BatteryAlert::Empty), _) | (Some(BatteryAlert::Low), BatteryAlert::Low) => None,
            _ => {
                self.given = Some(due);
                Some(due)
            }
        }
    }
}

/// A template from the UI with its places filled in, plural forms chosen by
/// the UI's language (i18n.rs).
fn fill(t: &TrayTexts, template: &str, pairs: &[(&str, &str)]) -> String {
    crate::i18n::fill(&t.locale, template, pairs)
}

/// Minutes left in the phase, rounded up, at least 1 while it runs.
fn minutes_left(p: &PomodoroState, now_ms: f64) -> u32 {
    let left = if p.status == PomodoroStatus::Running { p.remaining_ms - (now_ms - p.at_ms) } else { p.remaining_ms };
    (left.max(0.0) / 60_000.0).ceil().max(1.0) as u32
}

/// "Focus · Block 3/6 · 18 min left", "Paused · Break · 3 min left",
/// "Ready: 6 blocks, 100 min".
fn focus_status(t: &TrayTexts, p: &PomodoroState, now_ms: f64) -> String {
    if p.status == PomodoroStatus::Idle {
        let (blocks, min) = (p.settings.blocks.len().to_string(), p.settings.total_minutes().to_string());
        return fill(t, &t.ready, &[("blocks", &blocks), ("min", &min)]);
    }
    let mut parts = Vec::new();
    if p.status == PomodoroStatus::Paused {
        parts.push(t.paused.clone());
    }
    parts.push(match p.phase {
        PomodoroPhase::Focus => t.phase_focus.clone(),
        PomodoroPhase::Break => t.phase_break.clone(),
    });
    if p.settings.blocks.len() > 1 {
        let (n, total) = (p.block.to_string(), p.settings.blocks.len().to_string());
        parts.push(fill(t, &t.round, &[("n", &n), ("total", &total)]));
    }
    parts.push(fill(t, &t.left, &[("min", &minutes_left(p, now_ms).to_string())]));
    parts.join(" · ")
}

/// "14:30" today, "tomorrow 09:00", then the date: "14.11 09:00" (Turkish,
/// Russian), "11月14日 09:00" (Chinese) or "Nov 14 09:00" (English).
fn when(t: &TrayTexts, at_ms: f64, now_ms: f64, tz: &TimeZone) -> String {
    let zoned = |ms: f64| -> Option<ZonedDateTime> {
        Some(Timestamp::from_millisecond(ms as i64).ok()?.to_zoned_datetime(tz.clone()))
    };
    let (Some(at), Some(now)) = (zoned(at_ms), zoned(now_ms)) else { return String::new() };
    let time = at.strftime("%H:%M").to_string();
    let days = at.date().since(now.date()).map_or(0, |s| s.get_days());
    match days {
        ..=0 => time,
        1 => format!("{} {time}", t.tomorrow),
        _ => match t.locale.as_str() {
            "tr" | "ru" => format!("{} {time}", at.strftime("%d.%m")),
            "zh-CN" => format!("{} {time}", at.strftime("%-m月%-d日")),
            _ => format!("{} {time}", at.strftime("%b %-d")),
        },
    }
}

fn connection_word(t: &TrayTexts, c: Connection) -> &str {
    match c {
        Connection::Usb => &t.conn_usb,
        Connection::Dongle => &t.conn_dongle,
        Connection::Bluetooth => &t.conn_bluetooth,
    }
}

fn view_of(t: &TrayTexts, f: &Facts, now_ms: f64, tz: &TimeZone) -> View {
    let keyboard = match &f.keyboard {
        None => t.no_keyboard.clone(),
        Some(k) => {
            // The name the UI gives the model in its language, if any.
            let name = t.model_names.get(&k.model_id).unwrap_or(&k.name).clone();
            if !k.connected {
                // Paired but not connected: an old reading would read as now.
                format!("{name} · {}", t.conn_bluetooth_off)
            } else {
                let mut parts = vec![name, connection_word(t, k.connection).to_string()];
                if k.stalled {
                    parts.push(t.conn_silent.clone());
                }
                if let Some(n) = k.battery.filter(|_| k.connection != Connection::Usb || k.battery_over_usb) {
                    parts.push(fill(t, &t.battery, &[("n", &n.to_string())]));
                }
                parts.join(" · ")
            }
        }
    };
    let status = f.pomodoro.as_ref().map(|p| p.status).unwrap_or_default();
    let focus_line = f.pomodoro.as_ref().map(|p| focus_status(t, p, now_ms)).unwrap_or_default();
    let (reminders_on, next) = f.reminders.clone().unwrap_or((false, None));
    let reminders_next = match (reminders_on, next) {
        (false, _) => t.reminders_off.clone(),
        (true, None) => t.reminders_none.clone(),
        (true, Some((at, title))) => {
            let title = if title.trim().is_empty() { "—".to_string() } else { title };
            fill(t, &t.reminders_next, &[("time", &when(t, at, now_ms, tz)), ("title", &title)])
        }
    };
    let update = f.update.as_ref().map(|(version, ready)| {
        fill(t, if *ready { &t.update_ready } else { &t.update_available }, &[("version", version)])
    });
    let game = f.game.as_ref().map(|(name, started)| {
        // As on the page: "1 h 5 min", "42 min", "under 1 min".
        let ms = (now_ms - started).max(0.0);
        let total = (ms / 60_000.0).floor() as u64;
        let (h, min) = ((total / 60).to_string(), (total % 60).to_string());
        let time = if ms < 60_000.0 {
            t.game_less.clone()
        } else if total >= 60 {
            fill(t, &t.game_hours, &[("h", &h), ("min", &min)])
        } else {
            fill(t, &t.game_minutes, &[("min", &min)])
        };
        fill(t, &t.game, &[("name", name), ("time", &time)])
    });
    let mut tooltip =
        if status == PomodoroStatus::Idle { "Keymotion".to_string() } else { format!("Keymotion — {focus_line}") };
    if let Some(g) = &game {
        tooltip = format!("{tooltip} · {g}");
    }
    // What the dot means, the battery first; the tooltip says all of it.
    let low = wireless_battery(f.keyboard.as_ref()).filter(|n| *n <= BATTERY_LOW);
    if let Some(n) = low {
        tooltip = format!("{tooltip} · {}", fill(t, &t.battery_low_tooltip, &[("n", &n.to_string())]));
    }
    if f.update.is_some() {
        tooltip = format!("{tooltip} · {}", t.update_tooltip);
    }
    if f.inbox_calls {
        tooltip = format!("{tooltip} · {}", fill(t, &t.unread_tooltip, &[("count", &f.inbox_unread.to_string())]));
    }
    let dot = if low.is_some() {
        Dot::Battery
    } else if f.update.is_some() || f.inbox_calls {
        Dot::News
    } else {
        Dot::None
    };
    View {
        update,
        keyboard,
        game,
        open: t.open.clone(),
        inbox: crate::messages::texts::tray_line(&t.locale, t.inbox.as_deref(), f.inbox_unread),
        focus: t.focus.clone(),
        focus_status: focus_line.clone(),
        focus_toggle: match status {
            PomodoroStatus::Idle => t.focus_start.clone(),
            PomodoroStatus::Running => t.focus_pause.clone(),
            PomodoroStatus::Paused => t.focus_resume.clone(),
        },
        focus_active: status != PomodoroStatus::Idle,
        focus_skip: t.focus_skip.clone(),
        focus_stop: t.focus_stop.clone(),
        reminders: t.reminders.clone(),
        reminders_next,
        reminders_on_label: t.reminders_on.clone(),
        reminders_on,
        gauges_label: t.gauges.clone(),
        gauges_on: f.gauges.unwrap_or(false),
        music_label: t.music.clone(),
        music_on: f.music.unwrap_or(false),
        profiles_label: t.profiles.clone(),
        profiles: f
            .profiles
            .iter()
            .map(|(id, name, on)| {
                (id.clone(), if name.is_empty() { t.default_profile.clone() } else { name.clone() }, *on)
            })
            .collect(),
        auto_label: t.auto_profile.clone(),
        auto_on: f.auto,
        quit: t.quit.clone(),
        tooltip,
        dot,
    }
}

/// Tell the user the keyboard's battery is low, as a Windows notification.
fn notify_battery(app: &AppHandle, t: &TrayTexts, k: &KeyboardLine, alert: BatteryAlert) {
    let Some(n) = k.battery else { return };
    let name = t.model_names.get(&k.model_id).unwrap_or(&k.name).clone();
    let (title, body) = match alert {
        BatteryAlert::Low => (&t.battery_low_title, &t.battery_low_body),
        BatteryAlert::Empty => (&t.battery_empty_title, &t.battery_empty_body),
    };
    let title = fill(t, title, &[("n", &n.to_string())]);
    let body = fill(t, body, &[("model", &name), ("n", &n.to_string())]);
    tracing::info!(battery = n, ?alert, "keyboard battery low; notified");
    let app_id = notify::app_id(&app.config().identifier);
    std::thread::spawn(move || {
        if let Err(e) = notify::show(&app_id, &title, &body) {
            tracing::warn!("battery notification not shown: {e}");
        }
    });
}

/// The keyboard the UI shows (`KeyboardInfo::focus_rank`, as
/// `useActiveKeyboard`): a receiver never hides a connected Bluetooth one.
fn keyboard_line(app: &AppHandle) -> Option<KeyboardLine> {
    let device = app.try_state::<Arc<DeviceHandle>>()?;
    let snap = device.snapshot.lock().ok()?;
    let k = snap.keyboards.iter().min_by_key(|k| k.focus_rank())?;
    let name = if k.model_name.starts_with(&k.vendor) {
        k.model_name.clone()
    } else {
        format!("{} {}", k.vendor, k.model_name)
    };
    Some(KeyboardLine {
        model_id: k.model_id.clone(),
        name,
        connection: k.connection,
        connected: k.connection != Connection::Bluetooth || k.ble_connected,
        stalled: k.stalled,
        battery: k.battery.as_ref().filter(|b| fresh_battery(b.read_at_ms, unix_ms())).map(|b| b.percent),
        battery_over_usb: k.battery_over_usb,
    })
}

/// A battery reading this recent counts for the warning and the tooltip.
/// An older one is remembered from another connection (the last Bluetooth
/// reading while on the receiver, or before charging on the cable) and
/// says nothing about now.
const BATTERY_FRESH_MS: u64 = 5 * 60_000;

fn fresh_battery(read_at_ms: u64, now_ms: u64) -> bool {
    now_ms.saturating_sub(read_at_ms) < BATTERY_FRESH_MS
}

fn unix_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn next_reminder(s: &ReminderState, words: &crate::dto::AgentWords) -> Option<(f64, String)> {
    s.reminders
        .iter()
        .filter(|r| r.reminder.enabled)
        .filter_map(|r| {
            let title = crate::reminders::title_of(words, &r.reminder.title, r.reminder.by.as_deref());
            r.next_ms.map(|at| (at, title))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

/// The new version waiting, if any (updates.rs).
fn update_line(app: &AppHandle) -> Option<(String, bool)> {
    match app.try_state::<Arc<Updates>>()?.status() {
        crate::dto::UpdateStatus::Available { version, .. } => Some((version, false)),
        crate::dto::UpdateStatus::Ready { version, .. } => Some((version, true)),
        _ => None,
    }
}

fn facts(app: &AppHandle) -> Facts {
    let inbox = app.try_state::<Arc<crate::messages::Inbox>>();
    Facts {
        update: update_line(app),
        game: app.try_state::<Arc<GamesHandle>>().and_then(|g| g.session()),
        auto: app.try_state::<Arc<crate::autoprofile::AutoProfiles>>().and_then(|a| a.running()).unwrap_or(false),
        inbox_unread: inbox.as_ref().map_or(0, |i| i.unread(crate::now_ms())),
        inbox_calls: inbox.is_some_and(|i| i.calls(crate::now_ms())),
        keyboard: keyboard_line(app),
        pomodoro: app.try_state::<Arc<PomodoroHandle>>().and_then(|p| p.state().ok()),
        reminders: app.try_state::<Arc<RemindersHandle>>().and_then(|r| r.state().ok()).map(|s| {
            let words = app.try_state::<Arc<Background>>().map(|b| b.texts().agent_words).unwrap_or_default();
            (s.settings.enabled, next_reminder(&s, &words))
        }),
        gauges: app.try_state::<Arc<GaugesHandle>>().and_then(|g| g.state().ok()).map(|s| s.settings.enabled),
        music: app.try_state::<Arc<MusicHandle>>().and_then(|m| m.state().ok()).map(|s| s.settings.enabled),
        profiles: crate::tray_profiles(app)
            .map(|(state, connected)| {
                std::iter::once(state.factory)
                    .chain(state.profiles)
                    .map(|p| (p.id, if p.built_in { String::new() } else { p.name }, connected && p.on_keyboard))
                    .collect()
            })
            .unwrap_or_default(),
    }
}

// ------------------------------------------------------------------- menu

/// `&` would underline the next letter in a Windows menu.
fn menu_text(s: &str) -> String {
    s.replace('&', "&&")
}

/// The menu's items, kept to change them in place.
struct Items {
    menu: Menu<Wry>,
    /// The update line and the line under it: in the menu only while a
    /// new version waits.
    update: MenuItem<Wry>,
    update_sep: PredefinedMenuItem<Wry>,
    keyboard: MenuItem<Wry>,
    /// Under the keyboard's line while a game session runs.
    game: MenuItem<Wry>,
    open: MenuItem<Wry>,
    inbox: MenuItem<Wry>,
    focus: Submenu<Wry>,
    focus_status: MenuItem<Wry>,
    focus_toggle: MenuItem<Wry>,
    focus_skip: MenuItem<Wry>,
    focus_stop: MenuItem<Wry>,
    reminders: Submenu<Wry>,
    reminders_next: MenuItem<Wry>,
    reminders_on: CheckMenuItem<Wry>,
    gauges: CheckMenuItem<Wry>,
    music: CheckMenuItem<Wry>,
    profiles: Submenu<Wry>,
    /// First in Profiles: the per-app profiles' switch.
    auto: CheckMenuItem<Wry>,
    profile_items: Vec<CheckMenuItem<Wry>>,
    quit: MenuItem<Wry>,
}

fn item(app: &AppHandle, id: &str, text: &str, enabled: bool) -> tauri::Result<MenuItem<Wry>> {
    MenuItem::with_id(app, id, menu_text(text), enabled, None::<&str>)
}

fn profile_items(app: &AppHandle, v: &View) -> tauri::Result<Vec<CheckMenuItem<Wry>>> {
    v.profiles
        .iter()
        .map(|(id, name, on)| {
            CheckMenuItem::with_id(app, format!("{PROFILE_PREFIX}{id}"), menu_text(name), true, *on, None::<&str>)
        })
        .collect()
}

fn build(app: &AppHandle, v: &View) -> tauri::Result<(Menu<Wry>, Items)> {
    let focus_status = item(app, "focus.status", &v.focus_status, false)?;
    let focus_toggle = item(app, "focus.toggle", &v.focus_toggle, true)?;
    let focus_skip = item(app, "focus.skip", &v.focus_skip, v.focus_active)?;
    let focus_stop = item(app, "focus.stop", &v.focus_stop, v.focus_active)?;
    let focus = Submenu::with_items(
        app,
        menu_text(&v.focus),
        true,
        &[&focus_status, &PredefinedMenuItem::separator(app)?, &focus_toggle, &focus_skip, &focus_stop],
    )?;
    let reminders_next = item(app, "reminders.next", &v.reminders_next, false)?;
    let reminders_on = CheckMenuItem::with_id(
        app,
        "reminders.on",
        menu_text(&v.reminders_on_label),
        true,
        v.reminders_on,
        None::<&str>,
    )?;
    let reminders = Submenu::with_items(
        app,
        menu_text(&v.reminders),
        true,
        &[&reminders_next, &PredefinedMenuItem::separator(app)?, &reminders_on],
    )?;
    let gauges = CheckMenuItem::with_id(app, "gauges", menu_text(&v.gauges_label), true, v.gauges_on, None::<&str>)?;
    let music = CheckMenuItem::with_id(app, "music", menu_text(&v.music_label), true, v.music_on, None::<&str>)?;
    let items = profile_items(app, v)?;
    let auto = CheckMenuItem::with_id(app, "auto", menu_text(&v.auto_label), true, v.auto_on, None::<&str>)?;
    let auto_sep = PredefinedMenuItem::separator(app)?;
    let mut refs: Vec<&dyn IsMenuItem<Wry>> = vec![&auto, &auto_sep];
    refs.extend(items.iter().map(|i| i as &dyn IsMenuItem<Wry>));
    let profiles = Submenu::with_items(app, menu_text(&v.profiles_label), true, &refs)?;
    let keyboard = item(app, "keyboard", &v.keyboard, false)?;
    let open = item(app, "open", &v.open, true)?;
    let inbox = item(app, "inbox", &v.inbox, true)?;
    let quit = item(app, "quit", &v.quit, true)?;
    let update = item(app, "update", v.update.as_deref().unwrap_or_default(), true)?;
    let update_sep = PredefinedMenuItem::separator(app)?;
    let game = item(app, "game", v.game.as_deref().unwrap_or_default(), false)?;
    let menu = Menu::with_items(
        app,
        &[
            &keyboard,
            &open,
            &inbox,
            &PredefinedMenuItem::separator(app)?,
            &focus,
            &reminders,
            &gauges,
            &music,
            &profiles,
            &PredefinedMenuItem::separator(app)?,
            &quit,
        ],
    )?;
    if v.game.is_some() {
        menu.insert(&game, 1)?;
    }
    if v.update.is_some() {
        menu.insert(&update, 0)?;
        menu.insert(&update_sep, 1)?;
    }
    Ok((
        menu.clone(),
        Items {
            menu,
            update,
            update_sep,
            keyboard,
            game,
            open,
            inbox,
            focus,
            focus_status,
            focus_toggle,
            focus_skip,
            focus_stop,
            reminders,
            reminders_next,
            reminders_on,
            gauges,
            music,
            profiles,
            auto,
            profile_items: items,
            quit,
        },
    ))
}

/// Change the items whose text or state differs from what is shown. Ticks
/// are set every time: a check item ticks itself when clicked.
fn apply(app: &AppHandle, items: &mut Items, old: &View, new: &View) -> tauri::Result<()> {
    macro_rules! text {
        ($item:expr, $field:ident) => {
            if old.$field != new.$field {
                $item.set_text(menu_text(&new.$field))?;
            }
        };
    }
    match (&old.update, &new.update) {
        (None, Some(line)) => {
            items.update.set_text(menu_text(line))?;
            items.menu.insert(&items.update, 0)?;
            items.menu.insert(&items.update_sep, 1)?;
        }
        (Some(_), None) => {
            items.menu.remove(&items.update)?;
            items.menu.remove(&items.update_sep)?;
        }
        (Some(a), Some(b)) if a != b => items.update.set_text(menu_text(b))?,
        _ => {}
    }
    match (&old.game, &new.game) {
        (None, Some(line)) => {
            items.game.set_text(menu_text(line))?;
            // Under the keyboard's line, which follows the update lines.
            items.menu.insert(&items.game, if new.update.is_some() { 3 } else { 1 })?;
        }
        (Some(_), None) => items.menu.remove(&items.game)?,
        (Some(a), Some(b)) if a != b => items.game.set_text(menu_text(b))?,
        _ => {}
    }
    text!(items.keyboard, keyboard);
    text!(items.open, open);
    text!(items.inbox, inbox);
    text!(items.focus, focus);
    text!(items.focus_status, focus_status);
    text!(items.focus_toggle, focus_toggle);
    text!(items.focus_skip, focus_skip);
    text!(items.focus_stop, focus_stop);
    text!(items.reminders, reminders);
    text!(items.reminders_next, reminders_next);
    text!(items.reminders_on, reminders_on_label);
    text!(items.gauges, gauges_label);
    text!(items.music, music_label);
    text!(items.profiles, profiles_label);
    text!(items.auto, auto_label);
    text!(items.quit, quit);
    if old.focus_active != new.focus_active {
        items.focus_skip.set_enabled(new.focus_active)?;
        items.focus_stop.set_enabled(new.focus_active)?;
    }
    items.reminders_on.set_checked(new.reminders_on)?;
    items.gauges.set_checked(new.gauges_on)?;
    items.music.set_checked(new.music_on)?;
    items.auto.set_checked(new.auto_on)?;
    let same_list = old.profiles.len() == new.profiles.len()
        && old.profiles.iter().zip(&new.profiles).all(|(a, b)| a.0 == b.0 && a.1 == b.1);
    if same_list {
        for (i, p) in items.profile_items.iter().zip(&new.profiles) {
            i.set_checked(p.2)?;
        }
    } else {
        for i in items.profile_items.drain(..) {
            items.profiles.remove(&i)?;
        }
        items.profile_items = profile_items(app, new)?;
        for i in &items.profile_items {
            items.profiles.append(i)?;
        }
    }
    Ok(())
}

fn focus_control(app: &AppHandle, action: PomodoroAction) {
    if let Err(e) = app.state::<Arc<PomodoroHandle>>().control(action) {
        tracing::warn!("focus timer from the tray: {e}");
    }
}

fn on_menu(app: &AppHandle, id: &str) {
    match id {
        "open" => show_main(app),
        "inbox" => crate::messages::open_inbox(app, None),
        "update" => {
            if let Some(updates) = app.try_state::<Arc<Updates>>() {
                updates.open_dialog();
            }
        }
        "quit" => quit(app),
        "focus.toggle" => {
            let running = app.state::<Arc<PomodoroHandle>>().state().is_ok_and(|s| s.status == PomodoroStatus::Running);
            focus_control(app, if running { PomodoroAction::Pause } else { PomodoroAction::Start });
        }
        "focus.skip" => focus_control(app, PomodoroAction::Skip),
        "focus.stop" => focus_control(app, PomodoroAction::Stop),
        "reminders.on" => {
            let reminders = app.state::<Arc<RemindersHandle>>();
            let result = reminders.state().and_then(|s| {
                let mut settings = s.settings;
                settings.enabled = !settings.enabled;
                tracing::info!(on = settings.enabled, "reminders from the tray");
                reminders.configure(settings)
            });
            if let Err(e) = result {
                tracing::warn!("reminders from the tray: {e}");
            }
        }
        "auto" => {
            if let Some(auto) = app.try_state::<Arc<crate::autoprofile::AutoProfiles>>() {
                let on = !auto.running().unwrap_or(false);
                tracing::info!(on, "per-app profiles from the tray");
                auto.set_running(on);
            }
        }
        "gauges" => {
            let gauges = app.state::<Arc<GaugesHandle>>();
            let result = gauges.state().and_then(|s| {
                let mut settings = s.settings;
                settings.enabled = !settings.enabled;
                gauges.configure(settings)
            });
            match result {
                // The UI's switch follows (it listens only while its page is open).
                Ok(state) => {
                    let _ = app.emit(EVENT_GAUGES, state);
                }
                Err(e) => tracing::warn!("gauges from the tray: {e}"),
            }
        }
        "music" => {
            let music = app.state::<Arc<MusicHandle>>();
            let result = music.state().and_then(|s| {
                let mut settings = s.settings;
                settings.enabled = !settings.enabled;
                music.configure(settings)
            });
            match result {
                // The page's switch follows (it listens only while open).
                Ok(state) => {
                    let _ = app.emit(EVENT_MUSIC, state);
                }
                Err(e) => tracing::warn!("music mode from the tray: {e}"),
            }
        }
        _ => {
            if let Some(profile) = id.strip_prefix(PROFILE_PREFIX) {
                tracing::info!("profile chosen in the tray");
                show_main(app);
                let _ = app.emit(EVENT_TRAY_PROFILE, profile);
            }
        }
    }
    refresh(app);
}

/// Keep the menu and the tooltip true: on each nudge, and every few
/// seconds while the focus timer runs.
fn keep_up(
    app: AppHandle,
    bg: Arc<Background>,
    tray: TrayIcon<Wry>,
    mut icon: (u32, Dot),
    mut items: Items,
    mut shown: View,
    rx: mpsc::Receiver<()>,
) {
    let mut alerts = BatteryAlerts::default();
    loop {
        match rx.recv_timeout(if shown.focus_active { TICK_RUNNING } else { TICK_IDLE }) {
            Ok(()) => {
                std::thread::sleep(SETTLE);
                while rx.try_recv().is_ok() {}
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        let texts = bg.texts();
        let facts = facts(&app);
        // Only once the UI has sent its words: a start with Windows warns in
        // the user's language, a moment later.
        if bg.texts_received() {
            if let Some(alert) = alerts.next(wireless_battery(facts.keyboard.as_ref())) {
                if let Some(k) = &facts.keyboard {
                    notify_battery(&app, &texts, k, alert);
                }
            }
        }
        let view = view_of(&texts, &facts, crate::now_ms(), &crate::zones::pc_zone());
        if let Err(e) = apply(&app, &mut items, &shown, &view) {
            tracing::warn!("tray menu not updated: {e}");
        }
        if view.tooltip != shown.tooltip {
            let _ = tray.set_tooltip(Some(&view.tooltip));
        }
        // The size too: the screen's scale was changed, or the taskbar moved.
        let wanted = (kb_winsys::tray_icon_size(), view.dot);
        if wanted != icon {
            match tray.set_icon(Some(tray_icon::draw(wanted.0, wanted.1))) {
                Ok(()) => icon = wanted,
                // Tried again at the next change, or look.
                Err(e) => tracing::warn!("tray icon not changed: {e}"),
            }
        }
        shown = view;
    }
}

/// Put the icon in the tray and keep its menu and tooltip up to date.
pub fn start(app: &AppHandle) -> tauri::Result<()> {
    let bg = app.state::<Arc<Background>>().inner().clone();
    let first = view_of(&bg.texts(), &facts(app), crate::now_ms(), &crate::zones::pc_zone());
    let (menu, items) = build(app, &first)?;
    let builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip(&first.tooltip)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| on_menu(app, event.id().as_ref()))
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_main(tray.app_handle());
            }
        });
    let icon = (kb_winsys::tray_icon_size(), first.dot);
    let tray = builder.icon(tray_icon::draw(icon.0, icon.1)).build(app)?;

    let (tx, rx) = mpsc::channel::<()>();
    if let Ok(mut r) = bg.refresh.lock() {
        *r = Some(tx);
    }
    for event in [
        EVENT_POMODORO,
        EVENT_KEYBOARDS_CHANGED,
        EVENT_REMINDERS,
        EVENT_UPDATE,
        EVENT_GAMES,
        crate::autoprofile::EVENT_AUTO_PROFILE,
        crate::messages::EVENT_CHANGED,
    ] {
        let app = app.clone();
        app.clone().listen_any(event, move |_| refresh(&app));
    }
    let app = app.clone();
    std::thread::Builder::new()
        .name("tray".into())
        .spawn(move || keep_up(app, bg, tray, icon, items, first, rx))
        .map_err(|e| tauri::Error::Anyhow(e.into()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_a_recent_battery_reading_counts() {
        let now = 10 * 60_000_000;
        assert!(fresh_battery(now - 60_000, now));
        assert!(!fresh_battery(now - 6 * 60_000, now), "remembered from another connection");
        assert!(fresh_battery(now + 1_000, now), "a clock step back is not stale");
    }

    use super::*;
    use jiff::civil::date;

    #[test]
    fn a_low_battery_warns_once_per_level_until_it_is_charged() {
        let mut a = BatteryAlerts::default();
        let seq: Vec<Option<BatteryAlert>> =
            [80, 16, 15, 14, 12, 15, 6, 5, 4, 3, 18, 15, 21, 15].into_iter().map(|n| a.next(Some(n))).collect();
        use BatteryAlert::{Empty, Low};
        assert_eq!(
            seq,
            [None, None, Some(Low), None, None, None, None, Some(Empty), None, None, None, None, None, Some(Low)]
        );
        // Straight to 4 %: the "almost empty" one, and no "low" after it.
        let mut a = BatteryAlerts::default();
        assert_eq!((a.next(Some(4)), a.next(Some(10))), (Some(Empty), None));
        // No reading (the cable): nothing changes, nothing is re-armed.
        assert_eq!((a.next(None), a.next(Some(5))), (None, None));
    }

    fn line(connection: Connection, battery: Option<u8>) -> KeyboardLine {
        KeyboardLine {
            model_id: "ajazz-ak980-pro".into(),
            name: "AJAZZ AK980 PRO".into(),
            connection,
            connected: true,
            stalled: false,
            battery,
            battery_over_usb: true,
        }
    }

    #[test]
    fn the_battery_counts_only_away_from_the_cable() {
        assert_eq!(wireless_battery(Some(&line(Connection::Bluetooth, Some(12)))), Some(12));
        assert_eq!(wireless_battery(Some(&line(Connection::Dongle, Some(9)))), Some(9));
        // On the cable it charges, even where the keyboard reports there.
        assert_eq!(wireless_battery(Some(&line(Connection::Usb, Some(12)))), None);
        assert_eq!(wireless_battery(None), None);
        // Paired but not connected (another channel, asleep): an old reading.
        let away = KeyboardLine { connected: false, ..line(Connection::Bluetooth, Some(12)) };
        assert_eq!(wireless_battery(Some(&away)), None);
        // The tooltip says it and the icon gets its dot.
        let t = TrayTexts::default();
        let f = Facts { keyboard: Some(line(Connection::Bluetooth, Some(12))), ..Facts::default() };
        let v = view_of(&t, &f, 0.0, &TimeZone::UTC);
        assert_eq!(v.dot, Dot::Battery);
        assert_eq!(v.tooltip, "Keymotion · keyboard battery 12%");
        let f = Facts { keyboard: Some(line(Connection::Bluetooth, Some(40))), ..Facts::default() };
        assert_eq!(view_of(&t, &f, 0.0, &TimeZone::UTC).dot, Dot::None);
    }

    #[test]
    fn the_simulator_leaves_starting_with_windows_alone() {
        let dir = std::env::temp_dir().join(format!("keymotion-tray-sim-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let b = Background::open_as(Some(dir.clone()), true);
        let s = b.settings();
        assert!(!s.start_with_windows && s.start_locked && !s.start_turned_off, "{s:?}");
        let wanted = BackgroundSettings { start_with_windows: true, ..s };
        assert_eq!(b.configure(wanted).unwrap_err(), ERR_START_SIMULATED);
        let wanted = BackgroundSettings { look_at_sign_in: true, ..s };
        assert_eq!(b.configure(wanted).unwrap_err(), ERR_START_SIMULATED);
        // Closing to the tray is the simulator's own setting.
        let wanted = BackgroundSettings { close_to_tray: !s.close_to_tray, ..s };
        assert_eq!(b.configure(wanted).unwrap().close_to_tray, !s.close_to_tray);
        assert_eq!(Background::open_as(Some(dir.clone()), true).settings().close_to_tray, !s.close_to_tray);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_start_for_an_agent_is_hidden_but_not_a_start_with_windows() {
        assert!(background_start(&["C:\\x\\keymotion.exe", "--background"]));
        assert!(background_start(&["C:\\x\\keymotion.exe", "keymotion://background"]));
        assert!(!background_start(&["C:\\x\\keymotion.exe", "--hidden"]));
        assert!(!background_start(&["C:\\x\\keymotion.exe", "keymotion://open"]));
        assert!(!background_start(&["C:\\x\\keymotion.exe"]));
    }

    /// The classic sequence (6 blocks, 100 minutes), at block `block`.
    fn pomodoro(status: PomodoroStatus, phase: PomodoroPhase, block: u8, remaining_ms: f64) -> PomodoroState {
        PomodoroState {
            settings: crate::dto::PomodoroSettings::default(),
            status,
            phase,
            block,
            round: 1,
            cycle: 1,
            phase_ms: 25.0 * 60_000.0,
            remaining_ms,
            at_ms: 1_000.0,
            focus_done: 0,
            last: None,
            trying: false,
            once: None,
        }
    }

    fn tr() -> TrayTexts {
        let s = |t: &str| t.to_string();
        TrayTexts {
            locale: s("tr"),
            tomorrow: s("yarın"),
            round: s("Blok {n}/{total}"),
            left: s("{min} dk kaldı"),
            ..TrayTexts::default()
        }
    }

    const UTC3: i8 = 3;

    #[test]
    fn focus_line_shows_phase_block_and_minutes() {
        let t = TrayTexts::default();
        let idle = pomodoro(PomodoroStatus::Idle, PomodoroPhase::Focus, 1, 0.0);
        assert_eq!(focus_status(&t, &idle, 0.0), "Ready: 6 blocks, 100 min");
        // 18 min 40 s left at 1 s; 20 s later 18 min 20 s: 19 (rounded up).
        let p = pomodoro(PomodoroStatus::Running, PomodoroPhase::Focus, 3, 18.0 * 60_000.0 + 40_000.0);
        assert_eq!(focus_status(&t, &p, 21_000.0), "Focus · Block 3/6 · 19 min left");
        let p = pomodoro(PomodoroStatus::Running, PomodoroPhase::Break, 2, 30_000.0);
        assert_eq!(focus_status(&t, &p, 1_000.0), "Break · Block 2/6 · 1 min left");
        // Ran past its end (the worker had not ticked yet): 1, not 0.
        assert_eq!(focus_status(&t, &p, 90_000.0), "Break · Block 2/6 · 1 min left");
        // Paused: the time does not run down.
        let p = pomodoro(PomodoroStatus::Paused, PomodoroPhase::Focus, 3, 12.0 * 60_000.0);
        assert_eq!(focus_status(&t, &p, 9e9), "Paused · Focus · Block 3/6 · 12 min left");
    }

    #[test]
    fn view_reads_like_the_menu() {
        let t = tr();
        let tz = TimeZone::fixed(jiff::tz::offset(UTC3));
        let ms = |d: i8, h: i8, m: i8| {
            date(2026, 11, d).at(h, m, 0, 0).to_zoned_datetime(tz.clone()).unwrap().timestamp().as_millisecond() as f64
        };
        // 2026-11-12 10:00 local.
        let now = ms(12, 10, 0);
        let at = ms;
        let mut f = Facts {
            keyboard: Some(KeyboardLine {
                model_id: "ajazz-ak980-pro".into(),
                name: "AJAZZ AK980 PRO".into(),
                connection: Connection::Bluetooth,
                connected: true,
                stalled: false,
                battery: Some(80),
                battery_over_usb: false,
            }),
            pomodoro: Some(pomodoro(PomodoroStatus::Running, PomodoroPhase::Focus, 1, 5.0 * 60_000.0)),
            reminders: Some((true, Some((at(12, 14, 30), "Su iç".into())))),
            gauges: Some(true),
            music: Some(true),
            profiles: vec![("default".into(), String::new(), false), ("p1".into(), "Oyun & iş".into(), true)],
            update: None,
            game: None,
            auto: false,
            inbox_unread: 0,
            inbox_calls: false,
        };
        let v = view_of(&t, &f, now, &tz);
        assert_eq!(v.keyboard, "AJAZZ AK980 PRO · Bluetooth · battery 80%");
        // The inbox's line: the backend's word in the UI language until the
        // UI sends its own, and the unread count.
        assert_eq!(v.inbox, "Gelen kutusu");
        f.inbox_unread = 3;
        assert_eq!(view_of(&t, &f, now, &tz).inbox, "Gelen kutusu (3)");
        let mut own = t.clone();
        own.inbox = Some("Kutu".into());
        assert_eq!(view_of(&own, &f, now, &tz).inbox, "Kutu (3)");
        f.inbox_unread = 0;
        // On another channel, asleep or off: said so, without an old reading.
        if let Some(k) = f.keyboard.as_mut() {
            k.connected = false;
        }
        assert_eq!(view_of(&t, &f, now, &tz).keyboard, "AJAZZ AK980 PRO · Bluetooth: not connected");
        assert_eq!(v.focus_toggle, "Pause");
        assert!(v.focus_active);
        assert_eq!(v.reminders_next, "Next: 14:30 · Su iç");
        assert!(v.gauges_on);
        assert!(v.music_on);
        assert_eq!(v.music_label, "Music mode");
        assert_eq!(v.profiles[0].1, "Factory settings");
        assert_eq!(v.tooltip, "Keymotion — Focus · Blok 1/6 · 1 dk kaldı");

        f.reminders = Some((true, Some((at(13, 9, 0), String::new()))));
        assert_eq!(view_of(&t, &f, now, &tz).reminders_next, "Next: yarın 09:00 · —");
        f.reminders = Some((true, Some((at(14, 9, 0), "x".into()))));
        assert_eq!(view_of(&t, &f, now, &tz).reminders_next, "Next: 14.11 09:00 · x");
        f.reminders = Some((false, None));
        assert_eq!(view_of(&t, &f, now, &tz).reminders_next, "Reminders off");

        // The cable: no battery; no keyboard; the timer idle.
        f.keyboard = Some(KeyboardLine {
            model_id: "ajazz-ak980-pro".into(),
            name: "AJAZZ AK980 PRO".into(),
            connection: Connection::Usb,
            connected: true,
            stalled: false,
            battery: Some(80),
            battery_over_usb: false,
        });
        f.pomodoro = Some(pomodoro(PomodoroStatus::Idle, PomodoroPhase::Focus, 1, 0.0));
        let v = view_of(&t, &f, now, &tz);
        assert_eq!(v.keyboard, "AJAZZ AK980 PRO · USB cable");
        // A keyboard that reports its battery on the cable: shown there too.
        if let Some(k) = f.keyboard.as_mut() {
            k.battery_over_usb = true;
        }
        assert_eq!(view_of(&t, &f, now, &tz).keyboard, "AJAZZ AK980 PRO · USB cable · battery 80%");
        if let Some(k) = f.keyboard.as_mut() {
            k.battery_over_usb = false;
        }
        // One that is on the cable and takes nothing.
        let silent = f.keyboard.clone().map(|k| KeyboardLine { stalled: true, ..k });
        let v = view_of(&t, &Facts { keyboard: silent, ..f.clone() }, now, &tz);
        assert_eq!(v.keyboard, "AJAZZ AK980 PRO · USB cable · no answer");
        // The UI's name for the model, in Chinese the name it is sold under.
        let mut zh = t.clone();
        zh.model_names.insert("ajazz-ak980-pro".into(), "黑爵 AK980 V2（带屏版）".into());
        zh.conn_usb = "USB 有线".into();
        assert_eq!(view_of(&zh, &f, now, &tz).keyboard, "黑爵 AK980 V2（带屏版） · USB 有线");
        assert_eq!((v.focus_toggle.as_str(), v.focus_active, v.tooltip.as_str()), ("Start", false, "Keymotion"));
        f.keyboard = None;
        assert_eq!(view_of(&t, &f, now, &tz).keyboard, "No keyboard connected");
        assert_eq!(view_of(&t, &f, now, &tz).update, None);

        // A new version waits: the first line, and a word in the tooltip.
        f.update = Some(("1.1.0".into(), false));
        let v = view_of(&t, &f, now, &tz);
        assert_eq!(v.update.as_deref(), Some("Update available: Keymotion 1.1.0"));
        assert_eq!(v.tooltip, "Keymotion · update available");
        f.update = Some(("1.1.0".into(), true));
        assert_eq!(view_of(&t, &f, now, &tz).update.as_deref(), Some("Install now: Keymotion 1.1.0"));

        // A game session: a line under the keyboard's, and in the tooltip.
        f.update = None;
        f.game = Some(("League of Legends".into(), now - 42.5 * 60_000.0));
        let v = view_of(&t, &f, now, &tz);
        assert_eq!(v.game.as_deref(), Some("Playing League of Legends · 42 min"));
        assert_eq!(v.tooltip, "Keymotion · Playing League of Legends · 42 min");
        // Hours, and under a minute, as on the page.
        f.game = Some(("League of Legends".into(), now - 135.0 * 60_000.0));
        assert_eq!(view_of(&t, &f, now, &tz).game.as_deref(), Some("Playing League of Legends · 2 h 15 min"));
        f.game = Some(("League of Legends".into(), now - 20_000.0));
        assert_eq!(view_of(&t, &f, now, &tz).game.as_deref(), Some("Playing League of Legends · under 1 min"));
    }

    #[test]
    fn one_dot_at_a_time_and_the_tooltip_names_all_of_it() {
        let t = TrayTexts::default();
        let seen = |f: &Facts| {
            let v = view_of(&t, f, 0.0, &TimeZone::UTC);
            (v.dot, v.tooltip)
        };
        let mut f = Facts::default();
        assert_eq!(seen(&f), (Dot::None, "Keymotion".into()));
        // Unread announcements alone: the menu counts them, the icon is quiet.
        f.inbox_unread = 2;
        assert_eq!(seen(&f), (Dot::None, "Keymotion".into()));
        f.inbox_calls = true;
        assert_eq!(seen(&f), (Dot::News, "Keymotion · 2 unread messages".into()));
        f.update = Some(("1.4.4".into(), false));
        assert_eq!(seen(&f), (Dot::News, "Keymotion · update available · 2 unread messages".into()));
        // The battery first; the news waits its turn.
        f.keyboard = Some(line(Connection::Bluetooth, Some(12)));
        f.inbox_unread = 1;
        assert_eq!(
            seen(&f),
            (Dot::Battery, "Keymotion · keyboard battery 12% · update available · 1 unread message".into())
        );
        f.keyboard = Some(line(Connection::Bluetooth, Some(80)));
        f.inbox_calls = false;
        assert_eq!(seen(&f), (Dot::News, "Keymotion · update available".into()));
        // Every state fits Windows' tooltip (127 characters), in Russian too.
        let ru = TrayTexts {
            locale: "ru".into(),
            update_tooltip: "доступно обновление".into(),
            battery_low_tooltip: "заряд клавиатуры {n}%".into(),
            unread_tooltip: "{count, plural, one {# непрочитанное сообщение} few {# непрочитанных сообщения} many {# непрочитанных сообщений} other {# непрочитанного сообщения}}".into(),
            ..TrayTexts::default()
        };
        f.keyboard = Some(line(Connection::Bluetooth, Some(12)));
        (f.inbox_unread, f.inbox_calls) = (25, true);
        let tooltip = view_of(&ru, &f, 0.0, &TimeZone::UTC).tooltip;
        assert!(tooltip.ends_with("25 непрочитанных сообщений"), "{tooltip}");
        assert!(tooltip.chars().count() <= 127, "{tooltip}");
    }

    #[test]
    fn dates_and_counts_in_each_language() {
        let tz = TimeZone::fixed(jiff::tz::offset(UTC3));
        let ms = |d: i8, h: i8| {
            date(2026, 11, d).at(h, 0, 0, 0).to_zoned_datetime(tz.clone()).unwrap().timestamp().as_millisecond() as f64
        };
        let (now, later) = (ms(12, 10), ms(14, 9));
        let s = |t: &str| t.to_string();
        let texts = |locale: &str| TrayTexts { locale: s(locale), ..TrayTexts::default() };
        assert_eq!(when(&texts("en"), later, now, &tz), "Nov 14 09:00");
        assert_eq!(when(&texts("tr"), later, now, &tz), "14.11 09:00");
        assert_eq!(when(&texts("ru"), later, now, &tz), "14.11 09:00");
        assert_eq!(when(&texts("zh-CN"), later, now, &tz), "11月14日 09:00");

        // The idle line counts blocks: English one/other, Russian one/few/many.
        let mut idle = pomodoro(PomodoroStatus::Idle, PomodoroPhase::Focus, 1, 0.0);
        let ru = TrayTexts {
            ready: s("Готово: {blocks, plural, one {# блок} few {# блока} many {# блоков} other {# блока}}, {min} мин"),
            ..texts("ru")
        };
        assert_eq!(focus_status(&ru, &idle, 0.0), "Готово: 6 блоков, 100 мин");
        idle.settings.blocks.truncate(2);
        assert_eq!(focus_status(&ru, &idle, 0.0), "Готово: 2 блока, 30 мин");
        idle.settings.blocks.truncate(1);
        assert_eq!(focus_status(&ru, &idle, 0.0), "Готово: 1 блок, 25 мин");
        assert_eq!(focus_status(&texts("en"), &idle, 0.0), "Ready: 1 block, 25 min");
    }

    #[test]
    fn ampersands_stay_visible_in_the_menu() {
        assert_eq!(menu_text("Rock & Roll"), "Rock && Roll");
    }

    #[test]
    fn stored_defaults_keep_the_app_in_the_tray() {
        let s: Stored = serde_json::from_str("{}").unwrap();
        assert!(s.close_to_tray);
    }

    #[test]
    fn one_entry_in_windows_is_the_start_or_the_look() {
        let none = Entry { there: false, off: false, locked: false };
        let there = Entry { there: true, ..none };
        let off = Entry { off: true, ..there };
        let first = Stored::default();
        let page = |stored: Stored, entry: Entry| {
            let s = shown(stored, entry);
            (s.start_with_windows, s.start_turned_off, s.look_at_sign_in)
        };
        assert_eq!(page(first, none), (false, false, false), "both off at first");
        // The look on: an entry that only looks.
        let look = |on: bool, s: BackgroundSettings| BackgroundSettings { look_at_sign_in: on, ..s };
        let start = |on: bool, s: BackgroundSettings| BackgroundSettings {
            start_with_windows: on,
            start_turned_off: false,
            ..s
        };
        let (looks, change) = plan(first, none, look(true, shown(first, none)));
        assert_eq!((page(looks, there), change), ((false, false, true), Some(true)));
        assert!(looks.look_only);
        // Start with Windows on: the same entry, and the look isn't needed.
        let (starts, change) = plan(looks, there, start(true, shown(looks, there)));
        assert_eq!((page(starts, there), change, starts.look_only), ((true, false, false), Some(true), false));
        // Off again: the look is back, as the user left it.
        let (back, change) = plan(starts, there, start(false, shown(starts, there)));
        assert_eq!((back, change), (looks, Some(true)), "the entry is told what it is for each time");
        let (gone, change) = plan(back, there, look(false, shown(back, there)));
        assert_eq!((gone, change), (first, Some(false)));
        // Never asked for: start with Windows off takes the entry away.
        let (plain, change) = plan(first, none, start(true, shown(first, none)));
        assert_eq!((plain, change), (first, Some(true)));
        assert_eq!(plan(plain, there, start(false, shown(plain, there))), (first, Some(false)));
        // Turned off in Task Manager: shown off, and another setting leaves
        // it so; its own switch turns it on.
        for stored in [first, looks] {
            let s = shown(stored, off);
            assert!(!s.look_at_sign_in && s.start_turned_off == s.start_with_windows);
            let (next, change) = plan(stored, off, BackgroundSettings { close_to_tray: false, ..s });
            assert_eq!((next, change), (Stored { close_to_tray: false, ..stored }, None));
        }
        assert_eq!(plan(looks, off, look(true, shown(looks, off))), (looks, Some(true)));
        assert_eq!(plan(first, off, start(true, shown(first, off))), (first, Some(true)));
        // The entry was removed outside the app: both show off, and changing
        // something else, or turning the start on and off, brings no look back.
        for stored in [looks, starts] {
            let s = shown(stored, none);
            assert_eq!(page(stored, none), (false, false, false));
            let (next, change) = plan(stored, none, BackgroundSettings { close_to_tray: false, ..s });
            assert_eq!((next, change), (Stored { close_to_tray: false, ..first }, None));
            let (on, change) = plan(stored, none, start(true, s));
            assert_eq!((on, change), (first, Some(true)));
            assert_eq!(plan(on, there, start(false, shown(on, there))), (first, Some(false)));
            assert_eq!(plan(stored, none, look(true, s)), (looks, Some(true)), "asked for again");
        }
        // Only Windows' settings can change it (the Store's copy).
        for entry in [Entry { locked: true, ..none }, Entry { locked: true, ..there }] {
            let wanted = BackgroundSettings { close_to_tray: false, ..look(true, start(false, shown(first, entry))) };
            assert_eq!(plan(first, entry, wanted), (Stored { close_to_tray: false, ..first }, None));
        }
        // 1.4.2's file, and what 1.4.2 reads of ours.
        assert_eq!(serde_json::from_str::<Stored>(r#"{"closeToTray":true}"#).unwrap(), first);
        assert_eq!(serde_json::to_value(looks).unwrap()["closeToTray"], serde_json::json!(true));
    }

    #[test]
    fn a_step_that_fails_leaves_settings_and_windows_agreeing() {
        let first = Stored::default();
        let looks = Stored { look: true, look_only: true, ..first };
        let run = |stored: Stored, next: Stored, change, save_fails: bool, entry_fails: bool| {
            let done = Mutex::new(Vec::new());
            let failed = |fails: bool| if fails { Err("no".to_string()) } else { Ok(()) };
            let result = carry_out(
                stored,
                next,
                change,
                |s| {
                    done.lock().unwrap().push(if s == next { "saved" } else { "put back" });
                    failed(save_fails)
                },
                |on| {
                    done.lock().unwrap().push(if on { "made" } else { "removed" });
                    failed(entry_fails)
                },
            );
            (result.is_ok(), done.into_inner().unwrap())
        };
        assert_eq!(run(first, looks, Some(true), false, false), (true, vec!["saved", "made"]));
        assert_eq!(run(looks, first, Some(false), false, false), (true, vec!["removed", "saved"]));
        // It can't be removed: the settings still say it only looks, so
        // Windows doesn't start the app for good.
        assert_eq!(run(looks, first, Some(false), false, true), (false, vec!["removed"]));
        assert_eq!(run(first, looks, Some(true), false, true), (false, vec!["saved", "made", "put back"]));
        assert_eq!(run(first, looks, Some(true), true, false), (false, vec!["saved"]));
        // Turning the start on again after Task Manager: nothing to save.
        assert_eq!(run(first, first, Some(true), false, true), (false, vec!["made"]));
    }

    #[test]
    fn older_settings_with_the_notice_flag_still_load() {
        let s: Stored = serde_json::from_str(r#"{"closeToTray":false,"noticeShown":true}"#).unwrap();
        assert!(!s.close_to_tray);
    }

    #[test]
    fn the_notice_comes_once_per_run() {
        let bg = Background::open(None);
        assert!(bg.take_notice());
        assert!(!bg.take_notice());
        assert!(!bg.take_notice());
        // A new run of the app (a new Background) shows it again.
        assert!(Background::open(None).take_notice());
    }

    #[test]
    fn minimizing_and_restoring_are_told_once_each() {
        let bg = Background::open(None);
        // Resized and focus events while it stays as it was: nothing new.
        assert!(!bg.minimized_changed(false));
        assert!(bg.minimized_changed(true));
        assert!(!bg.minimized_changed(true), "the focus going after the minimize");
        assert!(bg.minimized_changed(false));
        assert!(!bg.minimized_changed(false));
    }
}
