//! Keymotion desktop shell.
//!
//! This crate is deliberately thin: it wires Tauri commands and events to
//! the `kb-*` crates. All keyboard logic lives in those crates, and all
//! hardware access goes through the single device actor.

// The keyboard simulator is a development tool: a release build never has
// it (tools/sim-guard.test.mjs checks that no release script turns it on).
#[cfg(all(feature = "sim", not(debug_assertions)))]
compile_error!("the keyboard simulator (feature `sim`) is for debug builds only");

mod aa;
mod actions;
mod agent;
mod alert_lights;
mod autoprofile;
mod backup;
mod calendar;
mod catch;
mod channel;
mod choice;
mod device;
mod diagnostics;
mod driver;
mod dto;
mod front;
mod games;
mod gauges;
mod guide;
mod handoff;
mod i18n;
mod ics;
mod keyboard_backups;
mod kinds;
mod light_first;
mod lighting;
mod live;
mod logging;
mod lol;
mod look;
mod messages;
pub mod migrate;
mod music;
mod notices;
mod notify;
mod now_playing;
mod official_driver;
mod on_keys;
mod pomodoro;
mod profiles;
mod receiver;
mod recognition;
mod recur;
mod reminders;
mod remote;
mod rows;
mod screen_lib;
mod settings;
mod shinetek;
mod shortcuts;
#[cfg(any(test, feature = "sim"))]
mod sim;
mod spark;
mod spectrum;
mod tray;
mod tray_icon;
mod trial;
mod updates;
mod usage;
mod zones;

use actions::book::ActionJob;
use actions::rules::ActionOutcome;
use actions::{ActionsHandle, ActionsState, ChosenPath, InstalledApp};
use agent::AgentHandle;
use backup::{BackupExported, BackupImported, BackupSection, BackupSummary, PendingImport};
use calendar::CalendarHandle;
use device::{DeviceHandle, Expected, LiveFrame, MirrorExpect, Request, ScreenWriteStep};
use diagnostics::{AppFolder, LastExport};
use dto::{
    AgentApp, AgentAppPlan, AgentConnectOutcome, AgentConnectPlan, AgentConnections, AgentDisconnectOutcome,
    AgentKeysAnswer, AgentLook, AgentProposalNow, AgentProposalOutcome, AgentSettings, AgentsState,
    AutoProfileSettings, AutoProfileState, BackgroundSettings, CalendarSettings, CalendarState, Calibration,
    CalibrationInfo, ClockStatus, CrashNote, EffectInfo, EffectRequest, FlashWrite, GamesSettings, GamesState,
    GaugesSettings, GaugesState, IssueKind, KeyAssignment, KeyboardInfo, KeyboardSettings, KeyboardSettingsState,
    KeymapCatalog, KeymapLayer, KeymapState, LedColor, LivePlan, LiveState, MacroInfo, MacrosState, MirrorHint,
    MusicSettings, MusicState, OwnChoice, PomodoroSettings, PomodoroState, Reminder, ReminderSettings, ReminderState,
    ScreenItem, ScreenItemKind, ScreenState, SettingsReset, SongStop, ThemePreference, TrayTexts, UiEnvironment,
    UnsupportedKeyboard, UpdateMode, UpdateState, WindowsPage,
};
use games::GamesHandle;
use gauges::GaugesHandle;
use kb_core::color::{LedCalibration, GAMMA_MAX, GAMMA_MIN};
use kb_features::FeatureId;
use live::LiveHandle;
use music::MusicHandle;
use now_playing::NowPlaying;
use pomodoro::{PomodoroAction, PomodoroHandle};
use profiles::{PartLoaded, ProfileImported, ProfilePart, ProfileParts, ProfileSaved, ProfileStore, ProfilesState};
use reminders::RemindersHandle;
use screen_lib::ScreenLibrary;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};
use tray::Background;
use usage::tally::RunNote;

/// Event asking the UI to confirm closing while changes are unsaved.
const EVENT_CLOSE_REQUESTED: &str = "close-requested";
/// If the UI does not acknowledge a close request in time (for example a
/// crashed webview), the window closes anyway so the app can always quit;
/// a flash write in progress is waited for first.
const CLOSE_ACK_TIMEOUT: Duration = Duration::from_secs(2);

/// Whether the UI holds changes that are not stored on the keyboard yet.
#[derive(Default)]
struct CloseGuard {
    unsaved: AtomicBool,
    acked: AtomicBool,
}

/// A flash write runs (closing asks first, as with unsaved changes).
pub(crate) fn flash_busy(app: &AppHandle) -> bool {
    app.try_state::<Arc<DeviceHandle>>().is_some_and(|d| d.flash.current().is_some())
}

/// How the app runs now, for the day's usage counts: a day that begins with
/// the app already running hears it too.
struct HowItRuns {
    window: bool,
    update_mode: Option<UpdateMode>,
    notices_off: bool,
    notices_blocked: bool,
}

impl HowItRuns {
    fn of(app: &AppHandle) -> Self {
        Self {
            window: app.get_webview_window("main").is_some_and(|w| w.is_visible().unwrap_or(false)),
            update_mode: app.try_state::<Arc<updates::Updates>>().and_then(|u| u.mode()),
            notices_off: app.try_state::<Arc<messages::Inbox>>().is_some_and(|i| !i.notices().0),
            notices_blocked: notify::blocked(&notify::app_id(&app.config().identifier)),
        }
    }

    fn apply(&self, t: &mut usage::tally::Tally) {
        use usage::tally::{NoticeNote, UpdateNote};
        t.note_run(if self.window { RunNote::Window } else { RunNote::Tray });
        if let Some(mode) = self.update_mode {
            t.note_update(UpdateNote::Mode(mode));
        }
        if self.notices_off {
            t.note_notice(NoticeNote::OffApp);
        }
        if self.notices_blocked {
            t.note_notice(NoticeNote::OffWindows);
        }
    }
}

/// The UI holds changes that are not on the keyboard yet.
pub(crate) fn unsaved_changes(app: &AppHandle) -> bool {
    app.try_state::<CloseGuard>().is_some_and(|g| g.unsaved.load(Ordering::SeqCst))
}

/// Closing would ask first: changes not on the keyboard, or a flash write.
fn close_needs_asking(app: &AppHandle) -> bool {
    unsaved_changes(app) || flash_busy(app)
}

/// "Update by itself" waits: closing would ask first, the focus timer
/// runs or is paused (its place in the sequence is not kept over a
/// restart), or a game session runs.
pub(crate) fn busy_for_update(app: &AppHandle) -> bool {
    close_needs_asking(app)
        || app
            .try_state::<Arc<PomodoroHandle>>()
            .and_then(|p| p.state().ok())
            .is_some_and(|s| s.status != dto::PomodoroStatus::Idle)
        || app.try_state::<Arc<GamesHandle>>().is_some_and(|g| g.in_session())
}

/// A game runs: news that can wait does.
pub(crate) fn playing(app: &AppHandle) -> bool {
    app.try_state::<Arc<GamesHandle>>().is_some_and(|g| g.in_session())
}

/// The official driver's copy of the factory animation: searched once per
/// run, on first ask (`None` until then).
#[derive(Default)]
struct DriverGif(Mutex<Option<Option<PathBuf>>>);

/// Search for the official driver's GIF (blocking; the first call reads
/// the program folders, later calls return the answer kept).
fn driver_gif(found: &DriverGif) -> Option<PathBuf> {
    let mut kept = found.0.lock().ok()?;
    if let Some(path) = kept.as_ref() {
        return path.clone();
    }
    use kb_protocol::sonix::screen::{HEIGHT, WIDTH};
    let started = Instant::now();
    let path = official_driver::find_factory_gif(&official_driver::search_roots(), WIDTH as u16, HEIGHT as u16);
    tracing::info!(found = path.is_some(), ms = started.elapsed().as_millis() as u64, "official driver searched");
    *kept = Some(path.clone());
    path
}

type Device<'a> = State<'a, Arc<DeviceHandle>>;
type Library<'a> = State<'a, Arc<Mutex<ScreenLibrary>>>;
type Live<'a> = State<'a, Arc<LiveHandle>>;
type Pomodoro<'a> = State<'a, Arc<PomodoroHandle>>;
type Gauges<'a> = State<'a, Arc<GaugesHandle>>;
type Music<'a> = State<'a, Arc<MusicHandle>>;
type Calendar<'a> = State<'a, Arc<CalendarHandle>>;
type Reminders<'a> = State<'a, Arc<RemindersHandle>>;
type Profiles<'a> = State<'a, Arc<Mutex<ProfileStore>>>;
type Agents<'a> = State<'a, Arc<AgentHandle>>;

fn lock_library(lib: &Mutex<ScreenLibrary>) -> Result<std::sync::MutexGuard<'_, ScreenLibrary>, String> {
    lib.lock().map_err(|_| "screen library unavailable".to_string())
}

/// The screen library and what the GIF page of the keyboard with this
/// record id (`KeyboardInfo.recordId`) shows.
#[tauri::command]
fn screen_state(library: Library<'_>, record_id: String) -> Result<ScreenState, String> {
    Ok(lock_library(&library)?.state(&record_id))
}

/// Store an animation the UI prepared. The body is the blob (header +
/// RGB565 frames, kb-protocol `screen::blob`); headers `x-name` (URI
/// encoded), `x-size` (`128x128`; without it 240x135) and `x-kind` (`image`
/// | `animation` | `keymotion`, the app's own start-up animation, one per
/// library). Everything is validated
/// again here: the UI is not trusted with the keyboard's format.
#[tauri::command]
fn screen_add(library: Library<'_>, request: tauri::ipc::Request<'_>) -> Result<ScreenItem, String> {
    let tauri::ipc::InvokeBody::Raw(data) = request.body() else {
        return Err("expected binary data".into());
    };
    let header = |name: &str| request.headers().get(name).and_then(|v| v.to_str().ok()).unwrap_or("");
    let panel = picture_size(header("x-size")).ok_or("unknown picture size")?;
    let anim = kb_protocol::sonix::screen::from_blob_on(panel, data).map_err(|e| e.to_string())?;
    let name = percent_decode(header("x-name"));
    let kind = match header("x-kind") {
        "animation" => ScreenItemKind::Animation,
        "keymotion" => ScreenItemKind::Keymotion,
        _ if anim.frames().len() > 1 => ScreenItemKind::Animation,
        _ => ScreenItemKind::Image,
    };
    tracing::debug!(frames = anim.frames().len(), %name, "ipc: screen_add");
    lock_library(&library)?.add(&name, kind, &anim).map_err(|e| e.to_string())
}

/// The size in an `x-size` header; `None` when it is no screen's size.
fn picture_size(header: &str) -> Option<kb_protocol::sonix::screen::Panel> {
    use kb_protocol::sonix::screen::Panel;
    if header.is_empty() {
        return Some(Panel::AK980);
    }
    let (w, h) = header.split_once('x')?;
    Panel::new(w.parse().ok()?, h.parse().ok()?)
}

/// Decode `%XX` escapes (the UI sends names with `encodeURIComponent`).
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Stored data of a library item (header + frames), at most `frames`
/// frames, as raw bytes for previews.
#[tauri::command]
fn screen_data(library: Library<'_>, id: String, frames: Option<u32>) -> Result<tauri::ipc::Response, String> {
    let (mut data, panel) = {
        let lib = lock_library(&library)?;
        (lib.data(&id)?, lib.panel(&id))
    };
    if let Some(n) = frames {
        use kb_protocol::sonix::screen::HEADER_LEN;
        data.truncate(HEADER_LEN + n.max(1) as usize * panel.frame_bytes());
    }
    Ok(tauri::ipc::Response::new(data))
}

#[tauri::command]
fn screen_rename(library: Library<'_>, record_id: String, id: String, name: String) -> Result<ScreenState, String> {
    let mut lib = lock_library(&library)?;
    lib.rename(&id, &name).map_err(|e| e.to_string())?;
    Ok(lib.state(&record_id))
}

#[tauri::command]
fn screen_remove(library: Library<'_>, record_id: String, id: String) -> Result<ScreenState, String> {
    let mut lib = lock_library(&library)?;
    lib.remove(&id).map_err(|e| e.to_string())?;
    Ok(lib.state(&record_id))
}

/// Upload a library item to the USB keyboard's GIF page (flash write, up
/// to ~5 minutes; `screen-upload-progress` events report the pages).
#[tauri::command]
async fn screen_upload(
    device: Device<'_>,
    library: Library<'_>,
    live: Live<'_>,
    record_id: String,
    id: String,
) -> Result<ScreenState, String> {
    tracing::debug!(%id, "ipc: screen_upload");
    // The keyboard it goes to may lose its clock page with it (the first
    // upload to an "AA" keyboard; never "04 xx"): the upload is refused
    // before anything is written until the user said yes (`screen_journal`,
    // on the path every upload takes).
    let anim = lock_library(&library)?.animation(&id)?;
    let handle = device.inner().clone();
    let (result, id) = tauri::async_runtime::spawn_blocking(move || {
        (handle.upload_screen(id.clone(), anim, FeatureId::ScreenPicture), id)
    })
    .await
    .map_err(|e| e.to_string())?;
    let mut lib = lock_library(&library)?;
    let record = result.record_id.clone().unwrap_or(record_id.clone());
    match &result.error {
        None => lib.uploaded(&record, &id).map_err(|e| e.to_string())?,
        Some(_) if result.flash_written => {
            lib.count_upload(true);
            if let Err(e) = lib.save() {
                tracing::warn!("upload count not saved: {e}");
            }
        }
        Some(_) => {}
    }
    let state = lib.state(&record_id);
    drop(lib);
    // The upload used the live budget.
    live.changed();
    match result.error {
        None => Ok(state),
        Some(e) => Err(e),
    }
}

/// Refused upload: the keyboard's clock page would go, and the user was not
/// asked (`screen_ack_clock_page`).
const ERR_CLOCK_PAGE: &str = "screen upload would replace the keyboard's clock page; not acknowledged";

/// Stop the screen upload of library item `id` (what `screen_upload` was
/// given), and no other. Running: an "AA" keyboard stops before its next
/// part, and its screen stays incomplete until the next upload ("04 xx"
/// keyboards cannot stop and finish); the upload's call then fails with
/// "screen upload cancelled after N of M parts". Still waiting its turn: it
/// does not start, and fails with "screen upload cancelled before it
/// started". Returns whether there was such an upload.
#[tauri::command]
fn screen_upload_cancel(device: Device<'_>, id: String) -> bool {
    tracing::debug!(%id, "ipc: screen_upload_cancel");
    device.cancel_upload(&id)
}

/// The user said yes to losing the clock page of the keyboard with this
/// record id with the next upload (`ScreenState.clockPageAtRisk`, and the
/// live screen's `LiveState.clockAckNeeded`).
#[tauri::command]
fn screen_ack_clock_page(library: Library<'_>, live: Live<'_>, record_id: String) -> Result<ScreenState, String> {
    let state = {
        let mut lib = lock_library(&library)?;
        lib.ack_clock_page(&record_id).map_err(|e| e.to_string())?;
        lib.state(&record_id)
    };
    // A live card that waited for the answer may go now.
    live.changed();
    Ok(state)
}

/// The backups of "AA" keyboards in the data folder, oldest first: one
/// taken at the keyboard's first connection, one before every restore
/// (`matches`: of the keyboard on the cable, so restorable). Files only,
/// off the UI thread and without the device actor (busy for minutes during
/// a screen upload).
#[tauri::command]
async fn keyboard_backups(device: Device<'_>) -> Result<Vec<dto::KeyboardBackupInfo>, String> {
    let handle = device.inner().clone();
    tauri::async_runtime::spawn_blocking(move || handle.keyboard_backups()).await.map_err(|e| e.to_string())
}

/// Write a backup back to the "AA" keyboard on the cable (flash writes,
/// behind every check a save has). Keys the keyboard does not let the app
/// write keep the keyboard's entry (`kept`). `color` (`#rrggbb`) and
/// `rainbow`: the effect's colour, needed when the backup does not know it
/// and the effect differs (else the call fails with the "AA" driver's
/// "does not report its effect colour" error).
#[tauri::command]
async fn keyboard_backup_restore(
    device: Device<'_>,
    file: String,
    color: Option<String>,
    rainbow: Option<bool>,
) -> Result<dto::KeyboardRestoreResult, String> {
    tracing::debug!(%file, has_color = color.is_some(), "ipc: keyboard_backup_restore");
    let color = color.as_deref().map(dto::parse_hex).transpose()?.map(|c| (c, rainbow.unwrap_or(false)));
    let handle = device.inner().clone();
    // Behind a screen upload the restore waits its turn (minutes): it is
    // not reported as failed while it may still run.
    tauri::async_runtime::spawn_blocking(move || {
        handle.call_waiting(device::RESTORE_WAIT, |reply| Request::RestoreKeyboard { file, color, reply })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Whether AJAZZ's official driver left a copy of the factory animation on
/// this PC. The first call searches the program folders (off the UI
/// thread); the answer is kept for the run.
#[tauri::command]
async fn screen_find_driver_backup(found: State<'_, Arc<DriverGif>>) -> Result<bool, String> {
    let found = found.inner().clone();
    tauri::async_runtime::spawn_blocking(move || driver_gif(&found).is_some()).await.map_err(|e| e.to_string())
}

/// Back up the factory animation from the official driver's copy: kept as
/// the factory backup and added to the library as the factory item.
#[tauri::command]
async fn screen_backup_from_driver(
    found: State<'_, Arc<DriverGif>>,
    library: Library<'_>,
    live: Live<'_>,
    record_id: String,
) -> Result<ScreenState, String> {
    tracing::debug!("ipc: screen_backup_from_driver");
    let found = found.inner().clone();
    let (gif, anim) = tauri::async_runtime::spawn_blocking(move || {
        let path = driver_gif(&found).ok_or("no official driver copy found")?;
        let gif = std::fs::read(&path).map_err(|e| e.to_string())?;
        let anim = screen_lib::factory_animation(&gif)?;
        Ok::<_, String>((gif, anim))
    })
    .await
    .map_err(|e| e.to_string())??;
    let state = {
        let mut lib = lock_library(&library)?;
        lib.store_factory(&gif, &anim)?;
        lib.state(&record_id)
    };
    // The live mode no longer needs to ask about the factory animation.
    live.changed();
    Ok(state)
}

/// The flash write in progress, if any (`flash-write` events follow it).
#[tauri::command]
fn flash_write_state(device: Device<'_>) -> Option<FlashWrite> {
    device.flash.current()
}

/// The text Windows shows if the user shuts down during a flash write, in
/// the UI language.
#[tauri::command]
fn set_write_reason(device: Device<'_>, reason: String) {
    device.flash.set_reason(&reason);
}

/// Live mode, budget and sources.
#[tauri::command]
fn live_state(live: Live<'_>) -> Result<LiveState, String> {
    live.state()
}

/// The user accepted, once, that live cards erase the factory animation
/// (there is no backup of it).
#[tauri::command]
fn live_ack_factory(live: Live<'_>) -> Result<LiveState, String> {
    tracing::debug!("ipc: live_ack_factory");
    live.ack_factory()
}

/// Change the live mode switch, the budget plan or a source switch (fields
/// left out stay as they are). `restore` with `enabled: false` puts back
/// what the GIF page showed before the live mode (a flash write).
#[tauri::command]
fn live_configure(
    live: Live<'_>,
    enabled: Option<bool>,
    plan: Option<LivePlan>,
    now_playing: Option<bool>,
    restore: Option<bool>,
    song_stop: Option<SongStop>,
) -> Result<LiveState, String> {
    tracing::debug!(?enabled, ?plan, ?now_playing, ?restore, ?song_stop, "ipc: live_configure");
    live.configure(enabled, plan, now_playing, restore, song_stop)
}

/// Do not send the waiting live card: the keyboard keeps its picture.
#[tauri::command]
fn live_drop_waiting(live: Live<'_>) -> Result<LiveState, String> {
    tracing::debug!("ipc: live_drop_waiting");
    live.drop_waiting()
}

/// Send the waiting live card now instead of waiting for the budget.
#[tauri::command]
fn live_send_now(live: Live<'_>) -> Result<LiveState, String> {
    tracing::debug!("ipc: live_send_now");
    live.send_now()
}

/// A finished live card from the UI: the blob as body (validated here),
/// headers `x-source` and `x-name` (URI encoded). It waits for the budget
/// and the cable; the newest card wins.
#[tauri::command]
fn live_submit(live: Live<'_>, request: tauri::ipc::Request<'_>) -> Result<LiveState, String> {
    let tauri::ipc::InvokeBody::Raw(data) = request.body() else {
        return Err("expected binary data".into());
    };
    let anim = kb_protocol::sonix::screen::from_blob(data).map_err(|e| e.to_string())?;
    let header = |name: &str| request.headers().get(name).and_then(|v| v.to_str().ok()).unwrap_or("");
    let source = header("x-source").to_string();
    if source.is_empty() || source.len() > 32 || !source.bytes().all(|b| b.is_ascii_lowercase() || b == b'-') {
        return Err("bad live source".into());
    }
    live.submit(anim, &source, &percent_decode(header("x-name")))
}

/// Cover art of the announced track (JPEG or PNG bytes).
#[tauri::command]
fn now_playing_cover(now_playing: State<'_, Arc<NowPlaying>>) -> Result<tauri::ipc::Response, String> {
    now_playing.cover().map(tauri::ipc::Response::new).ok_or_else(|| "no cover".to_string())
}

/// The AI agents: their settings, lights, log and the pipe.
#[tauri::command]
fn agents_state(agents: Agents<'_>) -> AgentsState {
    agents.state()
}

/// New agent settings from the page (saved). Unlike agents, the page may
/// change any of them.
#[tauri::command]
fn agents_save(agents: Agents<'_>, settings: AgentSettings) -> Result<AgentsState, String> {
    tracing::debug!(access = settings.enabled, "ipc: agents_save");
    agents.save(settings)
}

/// "Try on the keyboard": one look for a few seconds (works with access off).
#[tauri::command]
fn agents_try(agents: Agents<'_>, look: AgentLook, keys: Option<String>) -> Result<AgentsState, String> {
    tracing::debug!(effect = ?look.effect, "ipc: agents_try");
    agents.try_look(look, keys)
}

/// "Turn off every agent light".
#[tauri::command]
fn agents_clear_all(agents: Agents<'_>) -> AgentsState {
    tracing::debug!("ipc: agents_clear_all");
    agents.clear_all()
}

/// "Undo" on an entry of the agents' log: the settings it changed go back.
#[tauri::command]
fn agents_undo(agents: Agents<'_>, seq: u32) -> Result<AgentsState, String> {
    tracing::debug!(seq, "ipc: agents_undo");
    agents.undo(seq)
}

/// An agent's screen card, drawn by the page (`agent-card` event): the
/// picture as the body (validated here), header `x-card` its id. It goes to
/// the live mode like any card.
#[tauri::command]
fn agents_card_drawn(
    agents: Agents<'_>,
    live: Live<'_>,
    request: tauri::ipc::Request<'_>,
) -> Result<LiveState, String> {
    let tauri::ipc::InvokeBody::Raw(data) = request.body() else {
        return Err("expected binary data".into());
    };
    let anim = kb_protocol::sonix::screen::from_blob(data).map_err(|e| e.to_string())?;
    let id = request.headers().get("x-card").and_then(|v| v.to_str().ok()).unwrap_or("");
    agents.card_drawn(id, anim)?;
    live.state()
}

/// The page could not draw an agent's card (`error`, for the agent).
#[tauri::command]
fn agents_card_failed(agents: Agents<'_>, id: String, error: String) {
    tracing::debug!(%id, "ipc: agents_card_failed");
    agents.card_failed(&id, &error);
}

/// The page listens for `agent-card` and can draw agents' cards (`ready`
/// left out or `true`), or stops (`false`). Until it says so, `card` is
/// refused (`unsupported`, "open Keymotion's window once") and a long
/// task puts no card up; a page that reloads or whose window closes is not
/// ready until it says so again.
#[tauri::command]
fn agents_card_drawer_ready(agents: Agents<'_>, ready: Option<bool>) {
    tracing::debug!(?ready, "ipc: agents_card_drawer_ready");
    agents.card_drawer(ready.unwrap_or(true));
}

/// The page's answer to an agent's question about the keys (`agent-keys`
/// event).
#[tauri::command]
fn agents_keys_answer(agents: Agents<'_>, id: u32, answer: AgentKeysAnswer) {
    tracing::debug!(id, "ipc: agents_keys_answer");
    agents.keys_answered(id, answer);
}

/// The proposal for the keys that waits for the user, or why none does any
/// more.
#[tauri::command]
fn agents_proposal(agents: Agents<'_>) -> AgentProposalNow {
    agents.proposal()
}

/// What became of proposal `id`: opened among the unsaved changes, saved, or
/// not wanted.
#[tauri::command]
fn agents_proposal_outcome(agents: Agents<'_>, id: String, outcome: AgentProposalOutcome) {
    tracing::debug!(%id, ?outcome, "ipc: agents_proposal_outcome");
    agents.proposal_outcome(&id, outcome);
}

/// The page that drew agents' cards is gone (a reload, its window closed).
fn agents_drawer_gone(app: &AppHandle) {
    if let Some(agents) = app.try_state::<Arc<AgentHandle>>() {
        agents.card_drawer(false);
    }
}

/// Run an agents' setup step off the main thread (it reads and writes the
/// coding apps' files, and PATH).
async fn agents_blocking<T: Send + 'static>(
    agents: Agents<'_>,
    work: impl FnOnce(&AgentHandle) -> T + Send + 'static,
) -> Result<T, String> {
    let handle = agents.inner().clone();
    tauri::async_runtime::spawn_blocking(move || work(&handle)).await.map_err(|e| e.to_string())
}

/// Claude Code and Codex: on this computer, connected, waiting for approval
/// in Codex, too old; the keymotion-cli this copy comes with; PATH.
#[tauri::command]
async fn agents_connections(agents: Agents<'_>) -> Result<AgentConnections, String> {
    agents_blocking(agents, |a| a.connections()).await
}

/// What turning agent access on would add, where (`apps`: which coding
/// apps, default every one found). Nothing is written.
#[tauri::command]
async fn agents_connect_plan(agents: Agents<'_>, apps: Option<Vec<AgentApp>>) -> Result<AgentConnectPlan, String> {
    agents_blocking(agents, move |a| a.connect_plan(apps.as_deref())).await
}

/// The user approved the plan with `token`: the coding apps are connected,
/// the GitHub copy's `bin` folder goes on PATH, agent access goes on.
#[tauri::command]
async fn agents_connect(
    agents: Agents<'_>,
    token: String,
    apps: Option<Vec<AgentApp>>,
) -> Result<AgentConnectOutcome, String> {
    tracing::debug!("ipc: agents_connect");
    agents_blocking(agents, move |a| a.connect(&token, apps.as_deref())).await
}

/// What disconnecting a coding app would take away. Nothing is written.
#[tauri::command]
async fn agents_disconnect_plan(agents: Agents<'_>, app: AgentApp) -> Result<AgentAppPlan, String> {
    agents_blocking(agents, move |a| a.disconnect_plan(app)).await
}

/// Take Keymotion's hooks, skill and rule away from a coding app.
#[tauri::command]
async fn agents_disconnect(agents: Agents<'_>, app: AgentApp) -> Result<AgentDisconnectOutcome, String> {
    tracing::debug!(?app, "ipc: agents_disconnect");
    agents_blocking(agents, move |a| a.disconnect(app)).await
}

/// The Pomodoro timer.
#[tauri::command]
fn pomodoro_state(pomodoro: Pomodoro<'_>) -> Result<PomodoroState, String> {
    pomodoro.state()
}

/// Start, pause, skip or stop the Pomodoro.
#[tauri::command]
fn pomodoro_control(pomodoro: Pomodoro<'_>, action: PomodoroAction) -> Result<PomodoroState, String> {
    tracing::debug!(?action, "ipc: pomodoro_control");
    pomodoro.control(action)
}

/// New Pomodoro settings (saved).
#[tauri::command]
fn pomodoro_configure(pomodoro: Pomodoro<'_>, settings: PomodoroSettings) -> Result<PomodoroState, String> {
    tracing::debug!(?settings, "ipc: pomodoro_configure");
    pomodoro.configure(settings)
}

/// The calendars and the meetings ahead.
#[tauri::command]
fn calendar_state(calendar: Calendar<'_>) -> Result<CalendarState, String> {
    calendar.state()
}

/// New calendar settings (saved).
#[tauri::command]
fn calendar_configure(calendar: Calendar<'_>, settings: CalendarSettings) -> Result<CalendarState, String> {
    tracing::debug!(?settings, "ipc: calendar_configure");
    calendar.configure(settings)
}

/// Add a calendar by its published (secret) address. The address is not
/// logged.
#[tauri::command]
fn calendar_add(calendar: Calendar<'_>, url: String, name: String) -> Result<CalendarState, String> {
    tracing::debug!("ipc: calendar_add");
    calendar.add(&url, &name)
}

/// Rename, recolour, or turn a calendar on or off.
#[tauri::command]
fn calendar_update(
    calendar: Calendar<'_>,
    id: String,
    name: Option<String>,
    color: Option<[u8; 3]>,
    enabled: Option<bool>,
) -> Result<CalendarState, String> {
    tracing::debug!(%id, ?enabled, "ipc: calendar_update");
    calendar.update(&id, name, color, enabled)
}

#[tauri::command]
fn calendar_remove(calendar: Calendar<'_>, id: String) -> Result<CalendarState, String> {
    tracing::debug!(%id, "ipc: calendar_remove");
    calendar.remove(&id)
}

/// Read every calendar now.
#[tauri::command]
fn calendar_refresh(calendar: Calendar<'_>) -> Result<CalendarState, String> {
    calendar.refresh()
}

/// Blink the reminder key for a few seconds.
#[tauri::command]
fn calendar_try_reminder(calendar: Calendar<'_>) {
    calendar.try_reminder();
}

/// A card the UI just handed to the live mode is a try: send it now and
/// bring the own picture back after a minute.
#[tauri::command]
fn calendar_try_card(calendar: Calendar<'_>) {
    calendar.try_card();
}

/// The reminders and when each goes off next.
#[tauri::command]
fn reminders_state(reminders: Reminders<'_>) -> Result<ReminderState, String> {
    reminders.state()
}

/// New reminder settings (saved).
#[tauri::command]
fn reminders_configure(reminders: Reminders<'_>, settings: ReminderSettings) -> Result<ReminderState, String> {
    tracing::debug!(?settings, "ipc: reminders_configure");
    reminders.configure(settings)
}

/// Add a reminder (empty id) or change one.
#[tauri::command]
fn reminders_save(reminders: Reminders<'_>, reminder: Reminder) -> Result<ReminderState, String> {
    reminders.save_reminder(reminder)
}

#[tauri::command]
fn reminders_remove(reminders: Reminders<'_>, id: String) -> Result<ReminderState, String> {
    reminders.remove(&id)
}

/// "Dene": the reminder's wave on the keys (and the sound), now.
#[tauri::command]
fn reminders_try(reminders: Reminders<'_>, color: [u8; 3], sound: bool) {
    reminders.try_light(color, sound);
}

/// A card the UI just handed to the live mode is a try: send it now and
/// bring the own picture back after a minute.
#[tauri::command]
fn reminders_try_card(reminders: Reminders<'_>) {
    reminders.try_card();
}

/// The system gauges.
#[tauri::command]
fn gauges_state(gauges: Gauges<'_>) -> Result<GaugesState, String> {
    gauges.state()
}

/// New system gauges settings (saved).
#[tauri::command]
fn gauges_configure(app: AppHandle, gauges: Gauges<'_>, settings: GaugesSettings) -> Result<GaugesState, String> {
    tracing::debug!(?settings, "ipc: gauges_configure");
    let state = gauges.configure(settings)?;
    // The tray menu's tick follows.
    tray::refresh(&app);
    Ok(state)
}

/// The gauges page opened or closed: it gets readings (`gauges` events)
/// while open, even with the gauges off.
#[tauri::command]
fn gauges_watch(gauges: Gauges<'_>, on: bool) {
    gauges.watch(on);
}

/// Music mode.
#[tauri::command]
fn music_state(music: Music<'_>) -> Result<MusicState, String> {
    music.state()
}

/// New music mode settings (saved).
#[tauri::command]
fn music_configure(app: AppHandle, music: Music<'_>, settings: MusicSettings) -> Result<MusicState, String> {
    // The output's id is Windows' own: logged only as chosen or not.
    let logged = MusicSettings { output: settings.output.as_ref().map(|_| "chosen".into()), ..settings.clone() };
    tracing::debug!(settings = ?logged, "ipc: music_configure");
    let state = music.configure(settings)?;
    // The tray menu's tick follows.
    tray::refresh(&app);
    Ok(state)
}

/// The sound outputs music mode can follow, as Windows lists them now
/// (outputs in use only).
#[tauri::command]
async fn music_outputs() -> Result<Vec<dto::MusicOutput>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let output = kb_winsys::loopback::Output::new().ok_or("Windows' sound system is not available")?;
        let devices = output.devices().map_err(|e| e.to_string())?;
        Ok(devices.into_iter().map(|d| dto::MusicOutput { id: d.id, name: d.name, default: d.default }).collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The music page opened or closed: it gets frames (`music` events) while
/// open, even with music mode off (the sound is read meanwhile).
#[tauri::command]
fn music_watch(music: Music<'_>, on: bool) {
    music.watch(on);
}

type Games<'a> = State<'a, Arc<GamesHandle>>;

/// The keyboard on the USB cable (the only connection that takes settings
/// and live frames).
pub(crate) fn usb_model(app: &AppHandle) -> Option<String> {
    let device = app.try_state::<Arc<DeviceHandle>>()?;
    let snap = device.snapshot.lock().ok()?;
    snap.keyboards
        .iter()
        .find(|k| k.connection == dto::Connection::Usb && k.has_command_channel)
        .map(|k| k.model_id.clone())
}

/// Usage data: the device number, the choice and what was sent (Settings ›
/// About, the first-start question).
#[tauri::command]
fn usage_status(usage: State<'_, Arc<usage::Usage>>) -> usage::Status {
    usage.status()
}

#[tauri::command]
fn usage_set_choice(usage: State<'_, Arc<usage::Usage>>, choice: usage::consent::Choice) {
    usage.set_choice(choice, now_ms());
}

/// The one-time "usage data is on" card was shown (outside the EU).
#[tauri::command]
fn usage_card_shown(usage: State<'_, Arc<usage::Usage>>) {
    usage.card_shown();
}

/// "No" to the question asked again: what was agreed before stays.
#[tauri::command]
fn usage_keep(usage: State<'_, Arc<usage::Usage>>) {
    usage.keep_as_it_was();
}

/// The last events sent, newest first ("Show what was sent").
#[tauri::command]
fn usage_sent(usage: State<'_, Arc<usage::Usage>>) -> Vec<usage::Sent> {
    usage.sent()
}

/// A feature the UI showed as not usable, and why.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
struct FeatureOff {
    feature: kb_features::FeatureId,
    reason: kb_features::Reason,
}

/// What the UI counts: a page opened, an error shown (its `errorRules`
/// key), a feature reached but not usable (the "reason" code), and the
/// UI's language for the events.
#[tauri::command]
fn usage_note(
    usage: State<'_, Arc<usage::Usage>>,
    page: Option<String>,
    error: Option<String>,
    feature_off: Option<FeatureOff>,
    locale: Option<String>,
) {
    if let Some(l) = locale {
        usage.set_locale(&l);
    }
    if page.is_none() && error.is_none() && feature_off.is_none() {
        return;
    }
    usage.note(&usage::today(), |t| {
        if let Some(p) = &page {
            t.note_page(p);
        }
        if let Some(e) = &error {
            t.note_error(e);
        }
        if let Some(f) = feature_off {
            t.note_feature_off(f.feature, f.reason);
        }
    });
}

/// Send a report from the report window to Keymotion's Worker. Reports
/// go whatever the usage data switch says: each is sent by pressing Send.
#[tauri::command]
async fn report_send(
    usage: State<'_, Arc<usage::Usage>>,
    inbox: State<'_, Arc<messages::Inbox>>,
    draft: usage::ReportDraft,
    locale: String,
) -> Result<u64, String> {
    let usage = usage.inner().clone();
    let inbox = inbox.inner().clone();
    // "Tell me when my keyboard is supported": remembered here for the
    // inbox's targeting (the Worker keeps reports 180 days).
    let requested = draft.notify_supported.then(|| (draft.model.clone(), draft.fingerprint.clone()));
    tauri::async_runtime::spawn_blocking(move || {
        let sent = usage::send_report(&usage, draft, &locale, |body| usage::client::post_json("/v1/reports", body));
        if let (Ok(_), Some((name, fingerprint))) = (&sent, requested) {
            inbox.note_requested(name.as_deref(), fingerprint.as_deref(), now_ms());
        }
        sent
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The lowest version Keymotion's signed document still supports, when
/// this one is older (the UI asks to update).
#[tauri::command]
fn update_required() -> Option<String> {
    remote::update_needed(env!("CARGO_PKG_VERSION"))
}

/// This PC's reports and our replies ("Your reports"), and how many
/// replies weren't shown yet.
#[derive(serde::Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
struct MyReports {
    reports: Vec<usage::MyReport>,
    unseen: u32,
}

#[tauri::command]
async fn my_reports(
    app: AppHandle,
    usage: State<'_, Arc<usage::Usage>>,
    inbox: State<'_, Arc<messages::Inbox>>,
) -> Result<MyReports, String> {
    let (usage, inbox) = (usage.inner().clone(), inbox.inner().clone());
    tauri::async_runtime::spawn_blocking(move || -> Result<MyReports, String> {
        let (reports, unseen) = usage.my_reports(|body| usage::client::post_json("/v1/inbox/mine", body))?;
        // Each reply is an item of the inbox too.
        if inbox.take_replies(&reports, usage.replies_seen_at().as_deref()) {
            messages::announce(&app, inbox.arrived(now_ms()));
        }
        Ok(MyReports { reports, unseen })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The replies up to `at` (the newest one shown, ISO time) were seen.
#[tauri::command]
fn replies_seen(
    app: AppHandle,
    usage: State<'_, Arc<usage::Usage>>,
    inbox: State<'_, Arc<messages::Inbox>>,
    at: String,
) {
    usage.replies_seen(&at);
    // Read in the inbox too.
    inbox.replies_seen(&at);
    messages::announce(&app, inbox.state(now_ms()).1);
}

/// "Delete my data" (Settings › About): on the Worker the reports, replies
/// and survey answers; here the same (usage/mod.rs `forget`,
/// messages/mod.rs `forget`).
#[tauri::command]
async fn usage_forget(
    app: AppHandle,
    usage: State<'_, Arc<usage::Usage>>,
    inbox: State<'_, Arc<messages::Inbox>>,
) -> Result<u64, String> {
    let (usage, inbox) = (usage.inner().clone(), inbox.inner().clone());
    tauri::async_runtime::spawn_blocking(move || -> Result<u64, String> {
        let deleted = usage.forget(|body| usage::client::post_json("/v1/forget", body))?;
        inbox.forget();
        messages::announce(&app, inbox.state(now_ms()).1);
        Ok(deleted)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The inbox page (plan gelen-kutusu §3): its items with their texts in
/// `lang`, newest first, the unread count and the settings.
#[tauri::command]
fn inbox_state(app: AppHandle, inbox: State<'_, Arc<messages::Inbox>>, lang: String) -> messages::InboxState {
    inbox.set_lang(&lang);
    let (state, change) = inbox.state_for_page(now_ms());
    messages::announce(&app, change);
    state
}

/// The new-message card of message `id` was on screen; without an id, the
/// inbox itself is in front. `known`: the user closed the card or has the
/// inbox in front, so no notification needs to say it any more.
/// Not believed of a window kept in the tray: right after a start with
/// Windows the page draws the card before it hears that nobody sees it (it
/// says so again once the window opens).
#[tauri::command]
fn inbox_card(window: WebviewWindow, inbox: State<'_, Arc<messages::Inbox>>, id: Option<String>, known: bool) {
    if window_shown(window.clone()) {
        inbox.card_seen(id.as_deref(), known);
        notices::nudge(window.app_handle());
    }
}

/// The inbox's state after a change, told to the UI and the tray.
fn told_inbox_state(app: &AppHandle, inbox: &messages::Inbox) -> messages::InboxState {
    let (state, change) = inbox.state(now_ms());
    messages::announce(app, change);
    state
}

/// Mark an item read (it was opened) or unread ("Mark as unread").
#[tauri::command]
fn inbox_mark(
    app: AppHandle,
    inbox: State<'_, Arc<messages::Inbox>>,
    usage: State<'_, Arc<usage::Usage>>,
    id: String,
    read: bool,
    lang: String,
) -> messages::InboxState {
    inbox.set_lang(&lang);
    inbox.mark(&id, read);
    if read {
        messages::count("inbox.open", &id);
        // "Your reports" counts a reply read here as seen.
        if let Some(at) = inbox.replies_read_up_to() {
            usage.replies_seen(&at);
        }
    }
    told_inbox_state(&app, &inbox)
}

/// "Remove from inbox" (from this PC's inbox only).
#[tauri::command]
fn inbox_remove(
    app: AppHandle,
    inbox: State<'_, Arc<messages::Inbox>>,
    id: String,
    lang: String,
) -> messages::InboxState {
    inbox.set_lang(&lang);
    inbox.remove(&id);
    told_inbox_state(&app, &inbox)
}

/// Send a survey answer (only on Send) and keep it. The error is a code
/// the UI words: `survey offline: …` and `survey busy` (try again later),
/// `survey closed`, `survey other account`, `survey too many`, `survey
/// unknown`, `survey options`, `survey refused: …`.
#[tauri::command]
async fn inbox_answer(
    app: AppHandle,
    inbox: State<'_, Arc<messages::Inbox>>,
    usage: State<'_, Arc<usage::Usage>>,
    id: String,
    options: Vec<String>,
    comment: Option<String>,
    lang: String,
) -> Result<messages::InboxState, String> {
    let (inbox, usage) = (inbox.inner().clone(), usage.inner().clone());
    tauri::async_runtime::spawn_blocking(move || {
        inbox.set_lang(&lang);
        let identity = usage.identity();
        let sent = inbox.answer(&id, options, comment, now_ms(), &identity.number, &identity.inbox_key, |body| {
            usage::client::post_json("/v1/survey", body)
        });
        if sent.is_ok() {
            messages::count("survey.answer", &id);
        }
        // A closed survey (410) is read-only now: the state changed either way.
        let state = told_inbox_state(&app, &inbox);
        sent.map(|()| state)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Write back to a reply (only on Send) and keep it (messages/mod.rs
/// `write_back`, with the codes of its errors).
#[tauri::command]
async fn inbox_write(
    app: AppHandle,
    inbox: State<'_, Arc<messages::Inbox>>,
    usage: State<'_, Arc<usage::Usage>>,
    id: String,
    text: String,
    lang: String,
) -> Result<messages::InboxState, String> {
    let (inbox, usage) = (inbox.inner().clone(), usage.inner().clone());
    tauri::async_runtime::spawn_blocking(move || {
        inbox.set_lang(&lang);
        let identity = usage.identity();
        inbox.write_back(&id, &text, now_ms(), &identity.number, &identity.inbox_key, |body| {
            usage::client::post_json("/v1/answer", body)
        })?;
        messages::count("inbox.answer", &id);
        Ok(told_inbox_state(&app, &inbox))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Settings › Inbox.
#[tauri::command]
fn inbox_settings(
    app: AppHandle,
    inbox: State<'_, Arc<messages::Inbox>>,
    settings: messages::InboxSettings,
) -> messages::InboxSettings {
    let settings = inbox.set_settings(settings, now_ms());
    messages::announce(&app, inbox.state(now_ms()).1);
    // The icon's dot follows the settings also where no count changes.
    tray::refresh(&app);
    settings
}

/// Whether Windows shows no notifications from Keymotion: turned off for it
/// or for every app (Settings says so).
#[tauri::command]
async fn notices_blocked(app: AppHandle) -> Result<bool, String> {
    let app_id = notify::app_id(&app.config().identifier);
    tauri::async_runtime::spawn_blocking(move || notify::blocked(&app_id)).await.map_err(|e| e.to_string())
}

/// A button was pressed on an item (for usage data, when it is on).
#[tauri::command]
fn inbox_action(id: String) {
    messages::count("inbox.action", &id);
}

/// How long quitting waits for the clock to be set (it takes about 0.3 s).
const QUIT_CLOCK_WAIT: Duration = Duration::from_secs(2);

/// How long the guide waits for one of its steps: listening takes 20
/// seconds, and what went before it its own time.
const GUIDE_STEP_WAIT: Duration = Duration::from_secs(45);

/// How long a save may take, and the guide's way out, where the keyboard says
/// nothing else ([`device::DeviceHandle::call_saving`]).
const SAVE_WAIT: Duration = Duration::from_secs(20);

/// The same for the keys: every key of a full-size keyboard that takes them
/// one by one.
const KEYS_WAIT: Duration = Duration::from_secs(45);

/// Keymotion is closing with one of its live cards on the screen of an
/// "04 xx" keyboard on the cable (a meeting, a reminder, the focus timer…):
/// the clock is set, which turns the screen to its clock page, so a card
/// that soon tells something no longer true is not what stays in view
/// (Konu 7.2b). RAM and the keyboard's battery-backed clock only, nothing
/// written for good; never over the user's own picture; an untested
/// firmware's clock write waits for the user and so does not happen here.
fn clock_page_on_quit(app: &AppHandle) {
    let Some(live) = app.try_state::<Arc<LiveHandle>>() else { return };
    if !live.card_on_screen() {
        return;
    }
    let device = app.state::<Arc<DeviceHandle>>();
    // Only when the user lets Keymotion set the clock, and judged on the
    // keyboard the write goes to (the first on the cable with a command
    // channel, as `usb_record`).
    let turns = device.snapshot.lock().ok().is_some_and(|s| {
        s.clock.auto_sync
            && s.keyboards
                .iter()
                .find(|k| k.connection == dto::Connection::Usb && k.has_command_channel)
                .is_some_and(|k| k.facts.clock_turns_the_screen)
    });
    if !turns {
        return;
    }
    match device.call_waiting(QUIT_CLOCK_WAIT, Request::SyncClock) {
        Ok(_) => tracing::info!("closing: the keyboard's screen went back to its clock page"),
        Err(e) => tracing::info!("closing: the clock page was not brought back: {e}"),
    }
}

/// What the per-app profiles need from the rest of the app.
struct AutoHost {
    app: AppHandle,
}

impl autoprofile::Host for AutoHost {
    fn profile(&self, id: &str) -> Option<profiles::Profile> {
        let store = self.app.try_state::<Arc<Mutex<ProfileStore>>>()?;
        let profile = lock_profiles(&store).ok()?.get(id)?;
        Some(profile)
    }

    fn reread(&self) {
        let device = self.app.state::<Arc<DeviceHandle>>();
        if let Err(e) = device.call(Request::RereadKeyboard) {
            tracing::debug!("keyboard not read again before a per-app profile: {e}");
        }
    }

    fn keyboard(&self) -> Option<profiles::Profile> {
        let model = usb_model(&self.app)?;
        let current = profile_current(&self.app, &model).ok()?;
        Some(profiles::Profile {
            id: String::new(),
            name: String::new(),
            created_ms: 0.0,
            updated_ms: 0.0,
            model_id: current.model_id,
            lighting: current.lighting,
            keymap: Some(current.keymap),
            macros: Some(current.macros),
            screen: None,
        })
    }

    fn cut_saves(&self) -> u32 {
        let device = self.app.state::<Arc<DeviceHandle>>();
        let snap = device.snapshot.lock();
        snap.map(|s| s.cut_saves).unwrap_or_default()
    }

    fn kept(&self) -> profiles::KeptOnKeyboard {
        let current = usb_model(&self.app).and_then(|model| profile_current(&self.app, &model).ok());
        current.map(|c| c.kept).unwrap_or_default()
    }

    fn per_key(&self, id: &str) -> Option<(Vec<profiles::LitKey>, u8)> {
        let model = usb_model(&self.app)?;
        let profile = self.profile(id)?;
        profile.fits(&model).then(|| profile.lighting.as_ref()?.per_key()).flatten()
    }

    fn leds(&self) -> Option<Vec<u8>> {
        let model = usb_model(&self.app)?;
        let m = kb_devices::catalogue().ok()?.iter().find(|m| m.id == model)?;
        Some(m.geometry.as_ref()?.keys.iter().map(|k| k.led).collect())
    }

    fn may_write(&self) -> bool {
        // Nor while the guide shows a step on an untried keyboard: the first
        // write there is the step's own.
        let in_guide = |d: State<'_, Arc<DeviceHandle>>| {
            d.snapshot
                .lock()
                .is_ok_and(|s| s.keyboards.iter().any(|k| k.trial.as_ref().is_some_and(|t| t.trying.is_some())))
        };
        usb_model(&self.app).is_some()
            && !close_needs_asking(&self.app)
            && !self.app.try_state::<Arc<DeviceHandle>>().is_some_and(in_guide)
    }

    fn write(&self, profile: &profiles::Profile) -> Result<u32, String> {
        let model = usb_model(&self.app).ok_or("no keyboard on the USB cable")?;
        let device = self.app.state::<Arc<DeviceHandle>>().inner().clone();
        let mut writer = DeviceWriter {
            device: &device,
            config_dir: self.app.path().app_config_dir().ok(),
            by: FeatureId::ProfilesByApp,
        };
        let written = profiles::load_for_program(profile, || profile_current(&self.app, &model), &mut writer);
        tray::refresh(&self.app);
        written
    }

    fn on_cable(&self) -> Option<String> {
        usb_model(&self.app)
    }

    fn game(&self, front: &kb_winsys::foreground::Front) -> Option<String> {
        self.app.try_state::<Arc<GamesHandle>>()?.game_of(front)
    }

    fn session(&self) -> Option<String> {
        self.app.try_state::<Arc<GamesHandle>>()?.session_key()
    }

    fn quiet(&self) -> bool {
        self.app.try_state::<Arc<GamesHandle>>().is_some_and(|g| g.quiet_now())
    }

    fn quiet_game(&self, game: &str) -> bool {
        self.app.try_state::<Arc<GamesHandle>>().is_some_and(|g| g.quiet_game(game))
    }
}

type Auto<'a> = State<'a, Arc<autoprofile::AutoProfiles>>;

/// Per-app profiles: the rules and what is in force.
#[tauri::command]
fn autoprofile_state(auto: Auto<'_>) -> Result<AutoProfileState, String> {
    auto.state()
}

#[tauri::command]
fn autoprofile_configure(auto: Auto<'_>, settings: AutoProfileSettings) -> Result<AutoProfileState, String> {
    tracing::debug!("ipc: autoprofile_configure");
    auto.configure(settings)
}

/// The game session: settings, the session that runs, games, history.
#[tauri::command]
fn games_state(games: Games<'_>) -> Result<GamesState, String> {
    games.state()
}

#[tauri::command]
fn games_configure(games: Games<'_>, settings: GamesSettings) -> Result<GamesState, String> {
    tracing::debug!("ipc: games_configure");
    games.configure(settings)
}

/// The user's word on a program: a game, not a game, or forget it (`null`).
#[tauri::command]
fn games_mark(games: Games<'_>, path: String, name: String, game: Option<bool>) -> Result<GamesState, String> {
    games.mark(path, name, game)
}

#[tauri::command]
fn games_clear_history(games: Games<'_>) -> Result<GamesState, String> {
    games.clear_history()
}

/// Show the game lights on the keyboard for a moment.
#[tauri::command]
fn games_try_lights(games: Games<'_>) -> Result<(), String> {
    games.try_lights()
}

/// Read the launchers' lists of games again.
#[tauri::command]
fn games_rescan(games: Games<'_>) {
    games.rescan();
}

/// Steam's picture of a game (JPEG bytes), for the start card.
#[tauri::command]
fn games_cover(app_id: u32) -> Result<tauri::ipc::Response, String> {
    GamesHandle::cover(app_id).map(tauri::ipc::Response::new).ok_or_else(|| "no cover".to_string())
}

/// League of Legends lights for the page's drawing: every frame of a scene
/// (`lol::PREVIEW_STEP_MS` apart) on keyboard model `model_id`.
#[tauri::command]
fn games_lol_preview(
    model_id: String,
    settings: GamesSettings,
    scene: dto::LolScene,
) -> Result<Vec<lol::Keys>, String> {
    GamesHandle::lol_preview(&model_id, &settings.sanitized(), scene)
}

/// Play a League of Legends scene on the keyboard for a moment (RAM only).
#[tauri::command]
fn games_try_lol(games: Games<'_>, scene: dto::LolScene) -> Result<(), String> {
    games.try_lol(scene)
}

/// A program's icon, `size`×`size` RGBA, read from its file (the program
/// isn't opened): lists of games and programs, a start card without a cover.
/// Only a program (`.exe`) on this computer: a shortcut's or a link's icon
/// could be fetched from elsewhere, and a network share can keep the call
/// waiting (`exe_icon` turns those away too).
#[tauri::command]
async fn program_icon(path: String, size: u32) -> Result<tauri::ipc::Response, String> {
    if !(16..=64).contains(&size) {
        return Err("icon size out of range".into());
    }
    if !kb_winsys::icon::is_local_program(&path) {
        return Err("not a program on this computer".into());
    }
    tauri::async_runtime::spawn_blocking(move || kb_winsys::icon::exe_icon(&path, size))
        .await
        .map_err(|e| e.to_string())?
        .map(tauri::ipc::Response::new)
        .ok_or_else(|| "no icon".to_string())
}

#[tauri::command]
fn keyboards(device: Device<'_>) -> Vec<KeyboardInfo> {
    device.snapshot.lock().map(|s| s.keyboards.clone()).unwrap_or_default()
}

/// Keyboards that look like SONiX or AJAZZ ones but aren't supported yet.
#[tauri::command]
fn unsupported_keyboards(device: Device<'_>) -> Vec<UnsupportedKeyboard> {
    device.snapshot.lock().map(|s| s.unsupported.clone()).unwrap_or_default()
}

/// A support request for the unsupported keyboard `id`: versions, the
/// keyboard's ids, names, collections and report descriptors (read from
/// Windows; nothing is sent to the keyboard).
#[tauri::command]
async fn unsupported_report(app: AppHandle, id: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let device = app.state::<Arc<DeviceHandle>>();
        let details = device.call(|reply| Request::DescribeUnsupported { id, reply })?;
        let windows = kb_winsys::os::windows_release()
            .map_or_else(|| format!("unknown (build {})", os_build()), |r| r.describe());
        Ok(diagnostics::support_request(
            &app.package_info().name,
            &channel::version_line(&app.package_info().version.to_string()),
            &windows,
            &kb_winsys::os::processor().describe(),
            &details,
        ))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Read an unsupported "AA"-shaped keyboard's identity (its device
/// information, one read and nothing else), because the user asked on its
/// card (plan Konu 3.4).
#[tauri::command]
async fn unsupported_read_identity(app: AppHandle, id: String) -> Result<dto::IdentityInfo, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let device = app.state::<Arc<DeviceHandle>>();
        device.call(|reply| Request::ReadIdentity { id, reply })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Open AJAZZ's own page for a keyboard in the browser: an unsupported one by
/// its `id`, a listed one by its key.
#[tauri::command]
fn open_makers_page(device: Device<'_>, id: String) -> Result<(), String> {
    let page = device.snapshot.lock().ok().and_then(|s| {
        let unsupported = s.unsupported.iter().find(|k| k.id == id).and_then(|k| k.makers_page.clone());
        unsupported
            .or_else(|| s.keyboards.iter().find(|k| k.key == id).and_then(|k| k.facts.makers_page.map(str::to_string)))
    });
    notify::open_makers_page(&page.ok_or("no page of its maker is known")?)
}

/// Ask an unsupported keyboard whose family is known what it is, because its
/// owner pressed "Send keyboard details" on its card. Questions only; the
/// answers are in the text they read before sending it.
#[tauri::command]
async fn unsupported_ask(app: AppHandle, id: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let device = app.state::<Arc<DeviceHandle>>();
        device.call(|reply| Request::AskUnsupported { id, reply })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The user picked `model` for the unsupported keyboard `id`, one of the
/// choices listed with it (choice.rs).
#[tauri::command]
fn keyboard_choose(device: Device<'_>, id: String, model: String) -> Result<(), String> {
    device.call(|reply| Request::Choose { id, model, reply })
}

/// Take the pick of `model` back: the keyboard is asked about again.
#[tauri::command]
fn keyboard_unchoose(device: Device<'_>, model: String) -> Result<(), String> {
    device.call(|reply| Request::Unchoose { model, reply })
}

/// The guide shows `step` (or none) on the keyboard `key` on the cable: on
/// an untested model, that way of writing is open while it does (trial.rs).
/// The window sends these one after the other (lib/inOrder.ts).
#[tauri::command]
async fn trial_try(device: Device<'_>, key: String, step: Option<kb_features::UnlockStep>) -> Result<(), String> {
    let handle = device.inner().clone();
    tauri::async_runtime::spawn_blocking(move || handle.call(|reply| Request::TrialTry { key, step, reply }))
        .await
        .map_err(|e| e.to_string())?
}

/// The user's answer to a guide step on the keyboard `key`.
#[tauri::command]
async fn trial_answer(
    device: Device<'_>,
    key: String,
    step: kb_features::UnlockStep,
    answer: trial::StepAnswer,
) -> Result<(), String> {
    let handle = device.inner().clone();
    tauri::async_runtime::spawn_blocking(move || handle.call(|reply| Request::TrialAnswer { key, step, answer, reply }))
        .await
        .map_err(|e| e.to_string())?
}

/// One thing the guide itself has the keyboard `key` do, on the families
/// that are tried that way (guide.rs). Listening for a light chosen on the
/// keyboard takes up to 20 seconds.
#[tauri::command]
async fn guide_step(device: Device<'_>, key: String, action: guide::GuideAction) -> Result<guide::GuideAnswer, String> {
    let handle = device.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        handle.call_saving(GUIDE_STEP_WAIT, |reply| Request::GuideStep { key, action, reply })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The guide is left on the keyboard `key`: what it changed and hasn't put
/// back is put back.
#[tauri::command]
async fn guide_stop(device: Device<'_>, key: String) -> Result<guide::GuideAnswer, String> {
    let handle = device.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        handle.call_saving(SAVE_WAIT, |reply| Request::GuideStop { key, reply })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// What the owner of the keyboard `key` saw of its light in one of the
/// guide's two looks at it. The light from before then goes back.
#[tauri::command]
async fn guide_light_answer(
    device: Device<'_>,
    key: String,
    trial: guide::LightTrial,
    answer: guide::LightSeen,
) -> Result<guide::GuideAnswer, String> {
    let handle = device.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        handle.call_saving(SAVE_WAIT, |reply| Request::GuideLightAnswer { key, trial, answer, reply })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Lights that come by themselves, on a keyboard where they cost writes: on
/// or off (alert_lights.rs).
#[tauri::command]
async fn set_alert_lights(device: Device<'_>, on: bool) -> Result<(), String> {
    let handle = device.inner().clone();
    tauri::async_runtime::spawn_blocking(move || handle.call(|reply| Request::SetAlertLights { on, reply }))
        .await
        .map_err(|e| e.to_string())?
}

/// The lights the keyboard `key` can have, each ready to be given back as
/// the one it has now (`GuideAction::OldLight`). Nothing is sent.
#[tauri::command]
async fn guide_lights(device: Device<'_>, key: String) -> Result<Vec<dto::EffectRequest>, String> {
    let handle = device.inner().clone();
    tauri::async_runtime::spawn_blocking(move || handle.call(|reply| Request::GuideLights { key, reply }))
        .await
        .map_err(|e| e.to_string())?
}

/// Unlocks from the 1.4.0 beta's guide ("Worked" answers kept in the
/// window's storage), brought in once (plan Konu 4.11).
#[tauri::command]
fn trial_bring_in(device: Device<'_>, key: String, steps: Vec<kb_features::UnlockStep>) -> Result<bool, String> {
    device.call(|reply| Request::TrialBringIn { key, steps, reply })
}

#[tauri::command]
fn refresh_keyboards(device: Device<'_>) -> Result<(), String> {
    device.send(Request::Refresh)
}

/// "Try again" on a keyboard that is connected and doesn't answer: ask it
/// now. Nothing is written to it.
#[tauri::command]
async fn ask_keyboard_again(device: Device<'_>) -> Result<(), String> {
    let handle = device.inner().clone();
    tauri::async_runtime::spawn_blocking(move || handle.call(Request::AskAgain)).await.map_err(|e| e.to_string())?
}

/// The user said to write on this untested firmware version ("1.07") for
/// the rest of the session (asked after a `firmware-unverified` refusal).
#[tauri::command]
fn confirm_firmware(device: Device<'_>, firmware: String) -> Result<(), String> {
    tracing::debug!(%firmware, "ipc: confirm_firmware");
    device.send(Request::ConfirmFirmware(firmware))
}

/// The untested firmware version the clock sync on connect waits on, if
/// any: the window may open after the question (`firmware-unverified`)
/// went out.
#[tauri::command]
fn firmware_question(device: Device<'_>) -> Option<String> {
    device.snapshot.lock().ok().and_then(|s| s.clock_waits_for.clone())
}

/// Settings files that could not be read at start-up and went back to
/// their defaults, not yet reported to the user.
#[tauri::command]
fn settings_resets() -> Vec<SettingsReset> {
    settings::unshown_resets().into_iter().map(SettingsReset::from).collect()
}

/// The UI showed the notice about the resets; do not report them again.
#[tauri::command]
fn dismiss_settings_resets() {
    settings::mark_resets_shown();
}

#[tauri::command]
fn lighting_catalog() -> Vec<EffectInfo> {
    EffectInfo::catalog()
}

/// Store a firmware effect (flash write). Runs off the main thread.
#[tauri::command]
async fn apply_effect(device: Device<'_>, request: EffectRequest) -> Result<(), String> {
    tracing::debug!(?request, "ipc: apply_effect");
    let settings = request.to_settings()?;
    let handle = device.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        handle.call_saving(SAVE_WAIT, |reply| {
            Request::ApplyEffect(settings, request.swatch, FeatureId::LightingEffect, reply)
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Store per-key colours (flash write). Runs off the main thread.
#[tauri::command]
async fn apply_per_key(device: Device<'_>, colors: Vec<LedColor>, brightness: u8) -> Result<(), String> {
    tracing::debug!(keys = colors.len(), brightness, "ipc: apply_per_key");
    let colors: Vec<(u8, [u8; 3])> = colors.into_iter().map(|c| (c.led, [c.r, c.g, c.b])).collect();
    let handle = device.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        handle.call_saving(SAVE_WAIT, |reply| Request::ApplyPerKey {
            colors,
            brightness,
            by: FeatureId::LightingPerKey,
            reply,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The light just saved is as wanted, or isn't: the keyboard had answered
/// otherwise. Nothing is sent to the keyboard.
#[tauri::command]
async fn light_answer(device: Device<'_>, right: bool) -> Result<(), String> {
    let handle = device.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        handle.call_saving(SAVE_WAIT, |reply| Request::LightAnswer { right, reply })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Take the keys' own colours off the keyboard, whoever gave them: the page
/// asked first, as they can't be brought back.
#[tauri::command]
async fn remove_key_colors(device: Device<'_>) -> Result<(), String> {
    let handle = device.inner().clone();
    tauri::async_runtime::spawn_blocking(move || handle.call_saving(SAVE_WAIT, Request::RemoveKeyColors))
        .await
        .map_err(|e| e.to_string())?
}

/// Start/update (`Some`) or stop (`None`) the RAM-only live frame.
/// `brightness` (0–5, default 5) dims after calibration with the
/// firmware's own brightness scale, so a preview matches the saved design.
/// `feature`: whose preview it is (the Lighting page or colour calibration).
#[tauri::command]
fn set_live_frame(
    device: Device<'_>,
    colors: Option<Vec<LedColor>>,
    brightness: Option<u8>,
    feature: FeatureId,
) -> Result<(), String> {
    tracing::trace!(
        keys = colors.as_ref().map(Vec::len),
        brightness,
        feature = feature.as_str(),
        "ipc: set_live_frame"
    );
    let level = kb_protocol::sonix::level_factor(brightness.unwrap_or(5));
    let frame = colors.map(|c| LiveFrame { colors: c.into_iter().map(|c| (c.led, [c.r, c.g, c.b])).collect(), level });
    device.send(Request::SetLive(frame, feature))
}

/// Everything a key can be assigned.
#[tauri::command]
fn keymap_catalog() -> KeymapCatalog {
    KeymapCatalog::build()
}

/// Windows' own shortcuts as a key would be given them, on the keyboard
/// layout in use now.
#[tauri::command]
fn windows_shortcuts() -> Vec<shortcuts::WindowsShortcut> {
    shortcuts::list(kb_winsys::layout::usage_of)
}

/// What the app last wrote to the keymap of the keyboards with this record
/// id (`KeyboardInfo.recordId`). The keyboard cannot report its keymap;
/// layers never written are the factory default.
#[tauri::command]
fn keymap_state(device: Device<'_>, record_id: String) -> KeymapState {
    let snap = device.snapshot.lock();
    snap.ok().and_then(|s| s.keymaps.models.get(&record_id).map(KeymapState::from)).unwrap_or_default()
}

/// Write one keymap layer of the USB keyboard (flash write) and record it.
/// The whole layer is replaced: keys not listed go back to the default.
/// `skip_key_check`: "Save anyway" after the held-key warning.
#[tauri::command]
async fn apply_keymap(
    device: Device<'_>,
    layer: KeymapLayer,
    assignments: Vec<KeyAssignment>,
    base: Option<String>,
    skip_key_check: Option<bool>,
) -> Result<KeymapState, String> {
    tracing::debug!(?layer, keys = assignments.len(), "ipc: apply_keymap");
    let entries = assignments.into_iter().map(|a| (a.led, a.action.into())).collect();
    let handle = device.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        // Key by key on some keyboards, five a second.
        handle.call_saving(KEYS_WAIT, |reply| Request::ApplyKeymap {
            layer: layer.into(),
            entries,
            base,
            check_keys: skip_key_check != Some(true),
            by: FeatureId::Keymap,
            reply,
        })
    })
    .await
    .map_err(|e| e.to_string())?
    .map(|k| KeymapState::from(&k))
}

/// What the app last wrote to the macro memory of the keyboards with this
/// record id (`KeyboardInfo.recordId`), with the limits.
#[tauri::command]
fn macros_state(device: Device<'_>, record_id: String) -> MacrosState {
    let snap = device.snapshot.lock();
    let stored = snap.ok().and_then(|s| s.macros.models.get(&record_id).cloned()).unwrap_or_default();
    MacrosState::from(&stored)
}

/// Write every macro of the USB keyboard (flash write) and record them.
/// Slot `i` is macro `i`; `null` leaves a slot unused so later slots keep
/// their numbers. `skip_key_check`: as for [`apply_keymap`].
#[tauri::command]
async fn apply_macros(
    device: Device<'_>,
    slots: Vec<Option<MacroInfo>>,
    base: Option<String>,
    skip_key_check: Option<bool>,
) -> Result<MacrosState, String> {
    tracing::debug!(slots = slots.len(), "ipc: apply_macros");
    let slots = slots.into_iter().map(|m| m.map(Into::into)).collect();
    let handle = device.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        handle.call_saving(SAVE_WAIT, |reply| Request::ApplyMacros {
            slots,
            base,
            check_keys: skip_key_check != Some(true),
            by: FeatureId::Macros,
            reply,
        })
    })
    .await
    .map_err(|e| e.to_string())?
    .map(|m| MacrosState::from(&m))
}

/// What the app last wrote to the settings page (sleep, key response, key
/// locks) of the keyboards with this record id; what their maker's program
/// starts with when it never did. The keyboard cannot report them.
#[tauri::command]
fn keyboard_settings_state(device: Device<'_>, record_id: String) -> KeyboardSettingsState {
    let snap = device.snapshot.lock();
    let stored = snap.ok().and_then(|s| s.keyboard_settings.models.get(&record_id).copied());
    KeyboardSettingsState::of_record(&record_id, stored.as_ref())
}

/// Write the whole settings page of the USB keyboard (flash write), checked
/// by the byte sum the keyboard echoes, and record it.
#[tauri::command]
async fn write_keyboard_settings(
    device: Device<'_>,
    settings: KeyboardSettings,
) -> Result<KeyboardSettingsState, String> {
    tracing::debug!(?settings, "ipc: write_keyboard_settings");
    let handle = device.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        handle.call_saving(SAVE_WAIT, |reply| Request::WriteKeyboardSettings {
            settings,
            by: FeatureId::KeyboardSettings,
            reply,
        })
    })
    .await
    .map_err(|e| e.to_string())?
    .map(|s| KeyboardSettingsState::of(Some(&s)))
}

/// Set the sleep time or key response time of a USB keyboard that says what
/// it holds (flash write, read back); the other stays as it is there. What it
/// holds then comes with the next `keyboards-changed`.
#[tauri::command]
async fn write_held_settings(device: Device<'_>, choice: OwnChoice) -> Result<(), String> {
    tracing::debug!(?choice, "ipc: write_held_settings");
    let handle = device.inner().clone();
    tauri::async_runtime::spawn_blocking(move || handle.call(|reply| Request::WriteHeldSettings { choice, reply }))
        .await
        .map_err(|e| e.to_string())?
}

/// A change of the keyboard's own settings was cut off: put back what it
/// held before the one made `at_ms` (flash write, read back).
#[tauri::command]
async fn put_settings_back(device: Device<'_>, at_ms: u64) -> Result<(), String> {
    tracing::debug!(at_ms, "ipc: put_settings_back");
    let handle = device.inner().clone();
    tauri::async_runtime::spawn_blocking(move || handle.call(|reply| Request::PutSettingsBack { at_ms, reply }))
        .await
        .map_err(|e| e.to_string())?
}

/// The guide tries the keyboard's own settings (flash write): it puts aside
/// what the keyboard holds, or what was last saved from here, and writes a value the user can tell. The
/// device actor puts back what was there once the guide is done with them.
#[tauri::command]
async fn try_keyboard_settings(device: Device<'_>) -> Result<(), String> {
    let handle = device.inner().clone();
    tauri::async_runtime::spawn_blocking(move || handle.call_saving(SAVE_WAIT, |reply| Request::TrySettings { reply }))
        .await
        .map_err(|e| e.to_string())?
}

/// The keyboard simulator only: put its keyboard on or off the cable, and
/// its Bluetooth keyboard nowhere (`null`), connected or away. Bluetooth
/// changes go the way Windows' events do.
#[tauri::command]
fn sim_radio(device: Device<'_>, cable: bool, bluetooth: Option<bool>) -> Result<(), String> {
    #[cfg(feature = "sim")]
    if SIMULATED.load(Ordering::Relaxed) {
        return device.call(|reply| Request::SimRadio(sim::SimRadio { cable, bluetooth }, reply));
    }
    let _ = (device, cable, bluetooth);
    Err("only in the keyboard simulator".into())
}

type Actions<'a> = State<'a, Arc<ActionsHandle>>;

/// Run `f` with the key actions, off the UI thread: it may write the file,
/// look at the disk or open something.
async fn with_actions<T: Send + 'static>(
    actions: Actions<'_>,
    f: impl FnOnce(&ActionsHandle) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let handle = actions.inner().clone();
    tauri::async_runtime::spawn_blocking(move || f(&handle)).await.map_err(|e| e.to_string())?
}

/// What keys do on this computer (`actions-changed` events report updates).
#[tauri::command]
async fn actions_state(actions: Actions<'_>) -> Result<ActionsState, String> {
    with_actions(actions, ActionsHandle::state).await
}

/// Add an action (`slot` null) or change one. Its slot; the key gets what
/// the state has for it. `shortcut`: a new one whose code did not arrive.
#[tauri::command]
async fn actions_save(
    actions: Actions<'_>,
    slot: Option<u8>,
    name: String,
    job: ActionJob,
    shortcut: bool,
) -> Result<u8, String> {
    with_actions(actions, move |a| a.save(slot, &name, job, shortcut)).await
}

/// Take out those of `slots` that no key sends any more.
#[tauri::command]
async fn actions_tidy(actions: Actions<'_>, slots: Vec<u8>) -> Result<(), String> {
    with_actions(actions, move |a| a.tidy(&slots)).await
}

/// Ask Windows again for the presses it did not give.
#[tauri::command]
async fn actions_listen_again(actions: Actions<'_>) -> Result<(), String> {
    with_actions(actions, |a| a.listen_again()).await
}

#[tauri::command]
async fn actions_set_on(actions: Actions<'_>, slot: u8, on: bool) -> Result<(), String> {
    with_actions(actions, move |a| a.set_on(slot, on)).await
}

/// The programs of the Start menu, to choose from.
#[tauri::command]
async fn actions_apps(actions: Actions<'_>) -> Result<Vec<InstalledApp>, String> {
    with_actions(actions, ActionsHandle::installed).await
}

/// The icon of one of them, `size`×`size` RGBA.
#[tauri::command]
async fn actions_app_icon(id: String, size: u32) -> Result<tauri::ipc::Response, String> {
    tauri::async_runtime::spawn_blocking(move || kb_winsys::launch::app_icon(&id, size))
        .await
        .map_err(|e| e.to_string())?
        .map(tauri::ipc::Response::new)
        .ok_or_else(|| "no icon".to_string())
}

/// Downloads, Documents, Pictures and the desktop, to choose from.
#[tauri::command]
async fn actions_folders(app: AppHandle) -> Result<Vec<ChosenPath>, String> {
    tauri::async_runtime::spawn_blocking(move || actions::usual_folders(&app)).await.map_err(|e| e.to_string())
}

/// Windows' window to choose a file or a folder; `null` when the user
/// leaves it. A type a key may not open is refused here already.
#[tauri::command]
async fn actions_choose(window: tauri::WebviewWindow, folder: bool) -> Result<Option<ChosenPath>, String> {
    let owner = window.hwnd().map_or(0, |h| h.0 as isize);
    tauri::async_runtime::spawn_blocking(move || {
        let Some(c) = kb_winsys::chooser::choose(owner, folder)? else { return Ok(None) };
        ActionJob::Path { path: c.path.clone(), folder }.checked()?;
        Ok(Some(ChosenPath { path: c.path, name: c.name }))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The keyboard simulator only: a key with this action's code is pressed.
#[tauri::command]
async fn sim_action_press(actions: Actions<'_>, slot: u8) -> Result<ActionOutcome, String> {
    if !simulated() {
        return Err("only in the keyboard simulator".into());
    }
    let at = std::time::Instant::now();
    with_actions(actions, move |a| a.pressed(slot, at, None).ok_or_else(|| actions::book::ERR_UNKNOWN.to_string()))
        .await
}

/// The keyboard simulator only: the kinds of raw reports Windows gives this
/// process (HID usage page and usage). The end-to-end run looks that the
/// keys that type are not among them.
#[tauri::command]
fn sim_raw_reports() -> Result<Vec<(u16, u16)>, String> {
    if !simulated() {
        return Err("only in the keyboard simulator".into());
    }
    Ok(kb_winsys::action_keys::registered())
}

/// Keyboard clock sync state (`clock-changed` events report updates).
#[tauri::command]
fn clock_status(device: Device<'_>) -> ClockStatus {
    ClockStatus::from(device.snapshot.lock().map(|s| s.clock).unwrap_or_default())
}

/// Set the keyboard clock to the PC's local time now (USB only). The
/// keyboard's screen switches to its clock page.
#[tauri::command]
async fn sync_clock(device: Device<'_>) -> Result<ClockStatus, String> {
    tracing::debug!("ipc: sync_clock");
    let handle = device.inner().clone();
    tauri::async_runtime::spawn_blocking(move || handle.call(Request::SyncClock))
        .await
        .map_err(|e| e.to_string())?
        .map(ClockStatus::from)
}

/// Who is on the keys now, and in what order the lights cover each other
/// (on_keys.rs; `on-keys` events follow).
#[tauri::command]
fn on_keys_state(device: Device<'_>) -> Result<on_keys::OnKeys, String> {
    device.snapshot.lock().map(|s| s.on_keys.clone()).map_err(|_| "device state unavailable".into())
}

/// Put the lights in this order, the top one first (`null`: as they come).
#[tauri::command]
async fn on_keys_order(device: Device<'_>, order: Option<Vec<device::LightLayer>>) -> Result<on_keys::OnKeys, String> {
    // It may wait behind a screen upload: not on the window's thread, and not
    // called failed while it waits.
    let handle = device.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        handle.call_waiting(device::RESTORE_WAIT, |reply| Request::SetLightOrder(order, reply))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Turn automatic clock sync (on USB connect, at most once a day) on or off.
#[tauri::command]
fn set_clock_auto(device: Device<'_>, enabled: bool) -> Result<ClockStatus, String> {
    tracing::debug!(enabled, "ipc: set_clock_auto");
    device.call(|reply| Request::SetClockAuto(enabled, reply)).map(ClockStatus::from)
}

/// Mirror the colours shown on the keyboard into the UI (`lighting-mirror`
/// events). `hint` says what the app last saved to the keyboard; it
/// resolves the read-back's ambiguous red channel. `glance`: only the menu's
/// small keyboard shows them.
#[tauri::command]
fn set_mirror(device: Device<'_>, enabled: bool, hint: Option<MirrorHint>, glance: Option<bool>) -> Result<(), String> {
    tracing::debug!(enabled, ?hint, "ipc: set_mirror");
    if !enabled {
        return device.send(Request::SetMirror(None));
    }
    let expect = match hint {
        None => MirrorExpect { level: kb_protocol::sonix::MAX_LEVEL, colors: Expected::Unknown },
        Some(h) => {
            let colors = if let Some(keys) = h.keys {
                Expected::PerKey(keys.into_iter().map(|c| (c.led, [c.r, c.g, c.b])).collect())
            } else if let Some(hex) = h.color {
                Expected::Uniform(dto::parse_hex(&hex)?)
            } else {
                Expected::Unknown
            };
            MirrorExpect { level: h.brightness, colors }
        }
    };
    device.send(Request::MirrorGlance(glance.unwrap_or(false)))?;
    device.send(Request::SetMirror(Some(expect)))
}

#[tauri::command]
fn calibration(device: Device<'_>) -> CalibrationInfo {
    let current = device.snapshot.lock().map(|s| s.calibration).unwrap_or_default();
    CalibrationInfo {
        current: current.into(),
        factory: LedCalibration::DEFAULT.into(),
        gamma_min: GAMMA_MIN,
        gamma_max: GAMMA_MAX,
    }
}

/// Use a new calibration at once; with `persist` also save it to disk.
/// The UI previews while a slider moves and persists when it settles.
#[tauri::command]
fn set_calibration(app: AppHandle, device: Device<'_>, calibration: Calibration, persist: bool) -> Result<(), String> {
    let cal = LedCalibration::from(calibration);
    if let Ok(mut s) = device.snapshot.lock() {
        s.calibration = cal;
    }
    device.send(Request::SetCalibration(cal))?;
    if persist {
        let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
        settings::save_calibration(&dir, cal).map_err(|e| format!("calibration not saved: {e}"))?;
        tracing::info!(?cal, "calibration saved");
    }
    Ok(())
}

/// The UI reports whether any page has changes not stored on the keyboard.
#[tauri::command]
fn set_unsaved(guard: State<'_, CloseGuard>, unsaved: bool) {
    guard.unsaved.store(unsaved, Ordering::SeqCst);
}

/// The UI is showing the unsaved-changes dialog for a close request.
#[tauri::command]
fn ack_close_request(guard: State<'_, CloseGuard>) {
    guard.acked.store(true, Ordering::SeqCst);
}

/// Close the window after the user chose to save or discard. `destroy`
/// skips the close-requested hook, so the dialog does not come back.
#[tauri::command]
fn close_window(window: WebviewWindow) -> Result<(), String> {
    // A quit, as the close request that asked first said already.
    Background::tell_agents(window.app_handle(), true);
    window.destroy().map_err(|e| e.to_string())
}

/// The user stayed after "Quit" in the tray asked about unsaved changes:
/// closing hides the window again.
#[tauri::command]
fn quit_cancelled(app: AppHandle, background: State<'_, Arc<Background>>) {
    background.quit_cancelled();
    Background::tell_agents(&app, false);
}

/// Whether the window is on screen (hidden: running in the tray; or
/// minimized).
#[tauri::command]
fn window_shown(window: WebviewWindow) -> bool {
    window.is_visible().unwrap_or(true) && !window.is_minimized().unwrap_or(false)
}

// Off the main thread: the Store build asks Windows for its startup task
// and waits for the answer.
#[tauri::command]
async fn background_state(background: State<'_, Arc<Background>>) -> Result<BackgroundSettings, String> {
    let background = background.inner().clone();
    tauri::async_runtime::spawn_blocking(move || background.settings()).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn background_configure(
    background: State<'_, Arc<Background>>,
    settings: BackgroundSettings,
) -> Result<BackgroundSettings, String> {
    let background = background.inner().clone();
    tauri::async_runtime::spawn_blocking(move || background.configure(settings)).await.map_err(|e| e.to_string())?
}

/// When `dir` was made (ms since 1970).
fn created_ms(dir: &Path) -> Option<f64> {
    let made = std::fs::metadata(dir).ok()?.created().ok()?;
    Some(made.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as f64)
}

/// Open one of Windows' own pages: its startup or notification settings, or
/// the Store's updates page or rating window (fixed addresses only).
#[tauri::command]
fn open_windows_page(page: WindowsPage) -> Result<(), String> {
    kb_winsys::shell::open_windows_page(match page {
        WindowsPage::StartupApps => kb_winsys::shell::WindowsPage::StartupApps,
        WindowsPage::StoreUpdates => kb_winsys::shell::WindowsPage::StoreUpdates,
        WindowsPage::InstalledApps => kb_winsys::shell::WindowsPage::InstalledApps,
        WindowsPage::StoreReview => kb_winsys::shell::WindowsPage::StoreReview,
        WindowsPage::Notifications => kb_winsys::shell::WindowsPage::Notifications,
    })
}

/// Updates: what the app knows about a newer version (updates.rs).
#[tauri::command]
fn update_state(updates: State<'_, Arc<updates::Updates>>) -> UpdateState {
    updates.state_for_page()
}

/// "Later" on the strip: no notification for this version for some days.
#[tauri::command]
fn update_later(updates: State<'_, Arc<updates::Updates>>) {
    updates.later();
}

/// Look on GitHub now.
#[tauri::command]
async fn update_check(updates: State<'_, Arc<updates::Updates>>) -> Result<UpdateState, String> {
    Ok(updates.check().await)
}

/// What the app does about new versions by itself.
#[tauri::command]
fn update_mode(updates: State<'_, Arc<updates::Updates>>, mode: UpdateMode) -> UpdateState {
    updates.set_mode(mode)
}

/// Download the update found and install it: the app closes, the installer
/// runs and opens the new version.
#[tauri::command]
fn update_install(updates: State<'_, Arc<updates::Updates>>) -> Result<UpdateState, String> {
    updates.install()
}

/// Stop the download.
#[tauri::command]
fn update_cancel(updates: State<'_, Arc<updates::Updates>>) -> UpdateState {
    updates.cancel()
}

/// The tray menu's words in the UI language.
#[tauri::command]
fn tray_texts(app: AppHandle, background: State<'_, Arc<Background>>, texts: TrayTexts) {
    background.set_texts(texts);
    tray::refresh(&app);
}

/// Open one of the project's own pages (the support list) in the browser.
#[tauri::command]
fn open_link(url: String) -> Result<(), String> {
    notify::open_project_page(&url)
}

/// Open a new issue on the project's GitHub page with its form, the title
/// and (for a keyboard) the model filled in.
#[tauri::command]
fn open_issue(kind: IssueKind, title: String, model: Option<String>) -> Result<(), String> {
    notify::open_issue_form(kind, &title, model.as_deref())
}

/// The newest crash note from an earlier run not offered yet, if any.
#[tauri::command]
fn crash_pending(app: AppHandle) -> Option<CrashNote> {
    let dir = app.path().app_log_dir().ok()?;
    logging::unseen_crash(&dir).map(|(name, text)| CrashNote { name, text })
}

/// The crash note `name` was offered: don't offer it again.
#[tauri::command]
fn crash_seen(app: AppHandle, name: String) -> Result<(), String> {
    let dir = app.path().app_log_dir().map_err(|e| e.to_string())?;
    logging::mark_crash_seen(&dir, &name).map_err(|e| format!("crash note not marked: {e}"))
}

#[tauri::command]
fn ui_environment(env: State<'_, UiEnvironment>) -> UiEnvironment {
    env.inner().clone()
}

#[tauri::command]
fn set_window_theme(window: WebviewWindow, theme: ThemePreference) -> Result<(), String> {
    let t = match theme {
        ThemePreference::System => None,
        ThemePreference::Dark => Some(tauri::Theme::Dark),
        ThemePreference::Light => Some(tauri::Theme::Light),
    };
    window.set_theme(t).map_err(|e| e.to_string())
}

// ------------------------------------------------------ data and diagnostics

/// The Lighting page's saved state (`lighting.ts`); `null` when none was
/// saved here yet (the UI then moves its old local copy over).
#[tauri::command]
fn lighting_state(app: AppHandle) -> Option<serde_json::Value> {
    let dir = app.path().app_config_dir().ok()?;
    lighting::load(&dir).map(serde_json::Value::Object)
}

#[tauri::command]
fn lighting_save(app: AppHandle, state: serde_json::Value) -> Result<(), String> {
    let state = lighting::check(state)?;
    let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    lighting::save(&dir, state).map_err(|e| format!("lighting not saved: {e}"))?;
    // Which profile the keyboard has may have changed.
    tray::refresh(&app);
    Ok(())
}

/// A UI failure (a page that crashed, an action that failed) for the log.
/// Situations the user can fix arrive as "action refused: …" and are logged
/// as warnings (lib/errors.ts `EXPECTED`).
#[tauri::command]
fn log_ui_error(message: String) {
    let message: String = message.chars().take(4_000).collect();
    if message.starts_with("action refused:") {
        tracing::warn!(target: "ui", "{message}");
    } else {
        tracing::error!(target: "ui", "{message}");
    }
}

/// The diagnostics report, plain text for the clipboard. A problem report
/// passes what happened (`context`: an error, a crash note) for the top.
#[tauri::command]
async fn diagnostics_report(app: AppHandle, language: String, context: Option<String>) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (keyboards, aa): (Vec<String>, Vec<String>) = app
            .state::<Arc<DeviceHandle>>()
            .snapshot
            .lock()
            .map(|s| (s.keyboards.iter().map(diagnostics::keyboard_line).collect(), s.aa_diagnostics.clone()))
            .unwrap_or_default();
        let facts = diagnostics::Facts {
            app_name: app.package_info().name.clone(),
            app_version: channel::version_line(&app.package_info().version.to_string()),
            time: {
                let now = crate::zones::now();
                now.timestamp().display_with_offset(now.offset()).to_string()
            },
            windows: kb_winsys::os::windows_release()
                .map_or_else(|| format!("unknown (build {})", os_build()), |r| r.describe()),
            processor: kb_winsys::os::processor().describe(),
            webview: tauri::webview_version().unwrap_or_else(|e| format!("unknown ({e})")),
            ui_language: language.chars().take(8).collect(),
            context,
            keyboards,
            aa,
            data_files: app.path().app_config_dir().map(|d| diagnostics::data_files(&d)).unwrap_or_default(),
            log_lines: app
                .path()
                .app_log_dir()
                .map(|d| logging::recent_lines(&d, diagnostics::LOG_LINES))
                .unwrap_or_default(),
        };
        diagnostics::report(&facts)
    })
    .await
    .map_err(|e| e.to_string())
}

/// Open the log or the data folder in Explorer.
#[tauri::command]
fn open_folder(app: AppHandle, folder: AppFolder) -> Result<(), String> {
    let dir = match folder {
        AppFolder::Logs => app.path().app_log_dir(),
        AppFolder::Data => app.path().app_config_dir(),
    }
    .map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("folder not opened: {e}"))?;
    diagnostics::reveal(&channel::shown_folder(&dir), false)
}

/// Write a backup file into the Downloads folder (`backup.rs` has the
/// format). Calendar addresses go in only with `with_addresses`.
#[tauri::command]
async fn backup_export(app: AppHandle, with_addresses: bool, file_name: String) -> Result<BackupExported, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = backup::collect(&app, with_addresses)?.encode()?;
        let downloads = app.path().download_dir().ok();
        let in_downloads = downloads.is_some();
        let dir = downloads
            .or_else(|| app.path().document_dir().ok())
            .or_else(|| app.path().home_dir().ok())
            .ok_or("no folder to save the backup in")?;
        let path = backup::write_new(&dir, &file_name, &bytes).map_err(|e| format!("backup not saved: {e}"))?;
        tracing::info!(bytes = bytes.len(), with_addresses, "backup exported");
        let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if let Ok(mut last) = app.state::<LastExport>().0.lock() {
            *last = Some(path);
        }
        Ok(BackupExported { file, in_downloads })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Show the last exported file in Explorer.
#[tauri::command]
fn backup_reveal(last: State<'_, LastExport>) -> Result<(), String> {
    let path = last.0.lock().map_err(|_| "export unavailable")?.clone().ok_or("nothing exported yet")?;
    diagnostics::reveal(&path, true)
}

/// Read and check a backup file (the body is its bytes) and keep it for
/// `backup_import`. Nothing changes yet.
#[tauri::command]
async fn backup_inspect(app: AppHandle, request: tauri::ipc::Request<'_>) -> Result<BackupSummary, String> {
    let tauri::ipc::InvokeBody::Raw(data) = request.body() else {
        return Err("expected binary data".into());
    };
    if data.len() > backup::MAX_BYTES {
        return Err(backup::ERR_TOO_LARGE.into());
    }
    let data = data.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let parsed = backup::parse(&data)?;
        drop(data);
        let library = app.state::<Arc<Mutex<ScreenLibrary>>>();
        let ids: std::collections::HashSet<String> =
            lock_library(&library)?.state("").items.into_iter().map(|i| i.id).collect();
        let (pending, mut summary) = backup::check(parsed, &|id| ids.contains(id))?;
        let profiles = app.state::<Arc<Mutex<ProfileStore>>>();
        summary.profiles_new = pending.new_profiles(lock_profiles(&profiles)?.profiles());
        *app.state::<PendingImport>().0.lock().map_err(|_| "import unavailable")? = Some(pending);
        tracing::info!(sections = summary.sections.len(), "backup read");
        Ok(summary)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Restore the chosen parts of the backup `backup_inspect` read. Nothing is
/// written to the keyboard (see `backup.rs`).
#[tauri::command]
async fn backup_import(app: AppHandle, sections: Vec<BackupSection>) -> Result<BackupImported, String> {
    let pending = app
        .state::<PendingImport>()
        .0
        .lock()
        .map_err(|_| "import unavailable")?
        .take()
        .ok_or(backup::ERR_NOTHING_PENDING)?;
    let handle = app.clone();
    let imported = tauri::async_runtime::spawn_blocking(move || backup::apply(&handle, pending, &sections))
        .await
        .map_err(|e| e.to_string());
    tray::refresh(&app);
    imported
}

/// The user closed the import without restoring anything.
#[tauri::command]
fn backup_cancel(pending: State<'_, PendingImport>) {
    if let Ok(mut p) = pending.0.lock() {
        *p = None;
    }
}

// ----------------------------------------------------------------- profiles

pub(crate) fn lock_profiles(p: &Mutex<ProfileStore>) -> Result<std::sync::MutexGuard<'_, ProfileStore>, String> {
    p.lock().map_err(|_| "profiles unavailable".to_string())
}

fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_millis() as f64)
}

/// The record id of the keyboard of `model_id` the app shows (the cable
/// first, as `useActiveKeyboard`): its records are kept per command family.
/// While none is connected, the model's own family's: the model id for an
/// "04 xx" model (the AK980 PRO, as before families), `<model>.aa` for a
/// model that speaks only "AA" (the AK980 V2 PRO).
fn record_of(keyboards: &[KeyboardInfo], model_id: &str) -> String {
    let own = || {
        kb_devices::catalogue()
            .ok()
            .and_then(|models| models.iter().find(|m| m.id == model_id))
            .map_or_else(|| model_id.to_string(), |m| m.protocol.record_id(model_id))
    };
    keyboards
        .iter()
        .filter(|k| k.model_id == model_id)
        .min_by_key(|k| k.focus_rank())
        .map_or_else(own, |k| k.record_id.clone())
}

/// What the keyboard of `model_id` has, as this computer recorded it: the
/// keymap and macro records, the Lighting page's record, the library item
/// on the GIF page (profiles.rs), under the keyboard's record id
/// ([`record_of`]). Editors' unsaved drafts are not in it. A profile still
/// fits by model id, so it goes to either family's keyboards.
pub(crate) fn profile_current(app: &AppHandle, model_id: &str) -> Result<profiles::Current, String> {
    let (keymap, macros, kept, lacks, unsure, record) = {
        let device = app.state::<Arc<DeviceHandle>>();
        let snap = device.snapshot.lock().map_err(|_| "device state unavailable")?;
        let record = record_of(&snap.keyboards, model_id);
        let stored = snap.keymaps.models.get(&record);
        let both = |l: &settings::StoredLayer| l.fixed.iter().chain(&l.builtin).copied().collect::<Vec<u8>>();
        let kept = profiles::KeptOnKeyboard {
            base: stored.map(|k| both(&k.base)).unwrap_or_default(),
            fn_layer: stored.map(|k| both(&k.fn_layer)).unwrap_or_default(),
            macros: snap
                .macros
                .models
                .get(&record)
                .map(|m| m.fixed.iter().map(|f| f.slot).collect())
                .unwrap_or_default(),
            base_pinned: stored.map(|k| k.base.pinned.clone()).unwrap_or_default(),
            fn_pinned: stored.map(|k| k.fn_layer.pinned.clone()).unwrap_or_default(),
            fn_factory: stored.map(|k| k.fn_layer.factory.clone()).unwrap_or_default(),
            fn_closed: snap
                .keyboards
                .iter()
                .any(|k| k.record_id == record && k.aa_status.as_ref().is_some_and(|s| s.fn_layer_closed)),
        };
        (
            profiles::ProfileKeymap::from_record(stored),
            snap.macros.models.get(&record).map(|m| m.slots.clone()).unwrap_or_default(),
            kept,
            // Over Bluetooth or its receiver a keyboard has less to offer
            // than on the cable, where profiles are loaded.
            snap.keyboards
                .iter()
                .find(|k| k.model_id == model_id && k.connection == dto::Connection::Usb)
                .map(|k| {
                    let mut lacks = profiles::Lacks::of(&k.features, &k.effects);
                    lacks.macros |= k.aa_status.as_ref().is_some_and(|s| s.macros_closed);
                    lacks
                })
                .unwrap_or_default(),
            profiles::Unsure::of(stored, snap.macros.models.get(&record)),
            record,
        )
    };
    let lighting = app
        .path()
        .app_config_dir()
        .ok()
        .and_then(|dir| lighting::load(&dir))
        .and_then(|state| profiles::ProfileLighting::from_record(&state));
    let screen = {
        let library = app.state::<Arc<Mutex<ScreenLibrary>>>();
        let state = lock_library(&library)?.state(&record);
        let shown = state.shown.as_deref();
        state
            .items
            .iter()
            .find(|i| Some(i.id.as_str()) == shown)
            .map(|i| profiles::ProfileScreen { id: i.id.clone(), name: i.name.clone() })
    };
    Ok(profiles::Current {
        model_id: model_id.to_string(),
        lighting,
        keymap,
        macros: profiles::trimmed(macros),
        screen,
        kept,
        lacks,
        unsure,
    }
    .without_lacking())
}

fn profiles_of(app: &AppHandle, model_id: &str) -> Result<ProfilesState, String> {
    let current = profile_current(app, model_id)?;
    let items: std::collections::HashMap<String, (String, u32)> = {
        let library = app.state::<Arc<Mutex<ScreenLibrary>>>();
        let state = lock_library(&library)?.state("");
        state.items.into_iter().map(|i| (i.id, (i.name, i.pages))).collect()
    };
    let lookup =
        |id: &str| items.get(id).map(|(name, pages)| profiles::LibraryItem { name: name.clone(), pages: *pages });
    let store = app.state::<Arc<Mutex<ProfileStore>>>();
    let state = lock_profiles(&store)?.state(&current, &lookup);
    Ok(state)
}

/// The profiles for the tray menu, for the keyboard the UI shows (USB
/// first, as `useActiveKeyboard`); `true` when one is connected.
fn tray_profiles(app: &AppHandle) -> Option<(ProfilesState, bool)> {
    let model_id = {
        let device = app.try_state::<Arc<DeviceHandle>>()?;
        let snap = device.snapshot.lock().ok()?;
        let rank = |k: &&KeyboardInfo| match k.connection {
            dto::Connection::Usb => 0,
            dto::Connection::Dongle => 1,
            dto::Connection::Bluetooth => 2,
        };
        snap.keyboards.iter().min_by_key(rank).map(|k| k.model_id.clone())
    };
    let connected = model_id.is_some();
    profiles_of(app, model_id.as_deref().unwrap_or_default()).ok().map(|s| (s, connected))
}

/// The profiles for the keyboard of `model_id`: which one it has, what
/// loading each would write.
#[tauri::command]
fn profiles_state(app: AppHandle, model_id: String) -> Result<ProfilesState, String> {
    profiles_of(&app, &model_id)
}

/// A new profile from what the keyboard has (the chosen parts).
#[tauri::command]
fn profiles_create(
    app: AppHandle,
    profiles: Profiles<'_>,
    model_id: String,
    name: String,
    parts: ProfileParts,
) -> Result<ProfileSaved, String> {
    tracing::debug!(?parts, "ipc: profiles_create");
    let current = profile_current(&app, &model_id)?;
    let p = lock_profiles(&profiles)?.create(&name, parts, &current, now_ms())?;
    tracing::info!(parts = ?p.parts(), "profile created");
    tray::refresh(&app);
    Ok(ProfileSaved { id: p.id, name: p.name })
}

/// The profile's parts from what the keyboard has now.
#[tauri::command]
fn profiles_update(app: AppHandle, profiles: Profiles<'_>, model_id: String, id: String) -> Result<(), String> {
    tracing::debug!(%id, "ipc: profiles_update");
    let current = profile_current(&app, &model_id)?;
    lock_profiles(&profiles)?.update(&id, &current, now_ms())?;
    tray::refresh(&app);
    Ok(())
}

#[tauri::command]
fn profiles_rename(app: AppHandle, profiles: Profiles<'_>, id: String, name: String) -> Result<(), String> {
    tracing::debug!(%id, "ipc: profiles_rename");
    lock_profiles(&profiles)?.rename(&id, &name, now_ms())?;
    tray::refresh(&app);
    Ok(())
}

/// A copy named `name` (made unique when taken).
#[tauri::command]
fn profiles_duplicate(
    app: AppHandle,
    profiles: Profiles<'_>,
    id: String,
    name: String,
) -> Result<ProfileSaved, String> {
    tracing::debug!(%id, "ipc: profiles_duplicate");
    let p = lock_profiles(&profiles)?.duplicate(&id, &name, now_ms())?;
    tray::refresh(&app);
    Ok(ProfileSaved { id: p.id, name: p.name })
}

#[tauri::command]
fn profiles_delete(app: AppHandle, profiles: Profiles<'_>, id: String) -> Result<(), String> {
    tracing::debug!(%id, "ipc: profiles_delete");
    lock_profiles(&profiles)?.delete(&id)?;
    tray::refresh(&app);
    Ok(())
}

/// Write one profile to a file in the Downloads folder, its screen picture
/// with it (profiles.rs has the format).
#[tauri::command]
async fn profiles_export(
    app: AppHandle,
    profiles: Profiles<'_>,
    id: String,
    file_name: String,
) -> Result<BackupExported, String> {
    if id == profiles::DEFAULT_ID {
        return Err(profiles::ERR_BUILT_IN.into());
    }
    let profile = lock_profiles(&profiles)?.get(&id).ok_or(profiles::ERR_UNKNOWN)?;
    tauri::async_runtime::spawn_blocking(move || {
        let picture = profile.screen.as_ref().and_then(|s| {
            let library = app.state::<Arc<Mutex<ScreenLibrary>>>();
            let lib = library.lock().ok()?;
            let item = lib.state("").items.into_iter().find(|i| i.id == s.id)?;
            let data = lib.data(&s.id).map_err(|e| tracing::warn!("profile picture left out: {e}")).ok()?;
            Some((item, data))
        });
        let screen = picture.as_ref().map(|(item, data)| (item, data.as_slice()));
        let bytes = profiles::export(&profile, screen, &app.package_info().version.to_string(), now_ms())?;
        let downloads = app.path().download_dir().ok();
        let in_downloads = downloads.is_some();
        let dir = downloads
            .or_else(|| app.path().document_dir().ok())
            .or_else(|| app.path().home_dir().ok())
            .ok_or("no folder to save the profile in")?;
        let path = backup::write_new(&dir, &file_name, &bytes).map_err(|e| format!("profile not saved: {e}"))?;
        tracing::info!(bytes = bytes.len(), "profile exported");
        let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if let Ok(mut last) = app.state::<LastExport>().0.lock() {
            *last = Some(path);
        }
        Ok(BackupExported { file, in_downloads })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Add the profile in a file (the body is its bytes). It is checked whole
/// first; its screen picture goes into the library.
#[tauri::command]
async fn profiles_import(app: AppHandle, request: tauri::ipc::Request<'_>) -> Result<ProfileImported, String> {
    let tauri::ipc::InvokeBody::Raw(data) = request.body() else {
        return Err("expected binary data".into());
    };
    if data.len() > profiles::MAX_FILE_BYTES {
        return Err(profiles::ERR_TOO_LARGE.into());
    }
    let data = data.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let imported = profiles::check_import(profiles::parse(&data)?)?;
        let action_keys = imported.action_keys;
        drop(data);
        let mut profile = imported.profile;
        if let Some((name, kind, anim)) = imported.picture {
            let library = app.state::<Arc<Mutex<ScreenLibrary>>>();
            let item =
                lock_library(&library)?.add(&name, kind, &anim).map_err(|e| format!("picture not saved: {e}"))?;
            profile.screen = Some(profiles::ProfileScreen { id: item.id, name: item.name });
        }
        let store = app.state::<Arc<Mutex<ProfileStore>>>();
        let p = lock_profiles(&store)?.add(profile, now_ms())?;
        tracing::info!(parts = ?p.parts(), action_keys, "profile imported");
        tray::refresh(&app);
        Ok(ProfileImported { id: p.id, name: p.name, action_keys })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Writes of a profile load, through the device actor's requests: every
/// check before a write applies (several keyboards, other programs,
/// untested firmware) and each is announced as a flash write.
pub(crate) struct DeviceWriter<'a> {
    pub(crate) device: &'a DeviceHandle,
    pub(crate) config_dir: Option<PathBuf>,
    /// The feature loading the profile (a profile, a per-app profile, an
    /// agent's `profile apply`).
    pub(crate) by: FeatureId,
}

impl profiles::Writer for DeviceWriter<'_> {
    fn effect(&mut self, effect: kb_protocol::sonix::EffectSettings) -> Result<(), String> {
        self.device.call_saving(SAVE_WAIT, |reply| Request::ApplyEffect(effect, None, self.by, reply))
    }

    fn per_key(&mut self, colors: Vec<(u8, [u8; 3])>, brightness: u8) -> Result<(), String> {
        self.device.call_saving(SAVE_WAIT, |reply| Request::ApplyPerKey { colors, brightness, by: self.by, reply })
    }

    fn keymap(
        &mut self,
        layer: kb_protocol::sonix::keymap::Layer,
        entries: Vec<(u8, kb_protocol::sonix::keymap::KeyAction)>,
    ) -> Result<(), String> {
        // Profiles are not checked for held keys: the editors' save bars
        // are where the warning and "Save anyway" are.
        self.device
            .call_saving(KEYS_WAIT, |reply| Request::ApplyKeymap {
                layer,
                entries,
                base: None,
                check_keys: false,
                by: self.by,
                reply,
            })
            .map(|_| ())
    }

    fn macros(&mut self, slots: Vec<Option<settings::StoredMacro>>) -> Result<(), String> {
        self.device
            .call_saving(SAVE_WAIT, |reply| Request::ApplyMacros {
                slots,
                base: None,
                check_keys: false,
                by: self.by,
                reply,
            })
            .map(|_| ())
    }

    fn lighting_stored(&mut self, l: &profiles::ProfileLighting) -> Result<(), String> {
        let dir = self.config_dir.as_deref().ok_or("no config directory")?;
        let state = lighting::after_store(lighting::load(dir), l.stored());
        lighting::save(dir, state).map_err(|e| format!("lighting not saved: {e}"))
    }
}

/// Put one part of a profile on the USB keyboard (flash writes), unless it
/// has it already. The UI runs the parts in order and stops at a failure;
/// the screen part is a library upload (`screen_upload`).
#[tauri::command]
async fn profiles_load(
    app: AppHandle,
    device: Device<'_>,
    profiles: Profiles<'_>,
    model_id: String,
    id: String,
    part: ProfilePart,
) -> Result<PartLoaded, String> {
    tracing::debug!(%id, ?part, "ipc: profiles_load");
    let profile = lock_profiles(&profiles)?.get(&id).ok_or(profiles::ERR_UNKNOWN)?;
    let handle = device.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let current = profile_current(&app, &model_id)?;
        let mut writer =
            DeviceWriter { device: &handle, config_dir: app.path().app_config_dir().ok(), by: FeatureId::Profiles };
        let result = profiles::load_part(&profile, part, &current, &mut writer);
        match &result {
            Ok(r) => tracing::info!(?part, ?r, "profile part loaded"),
            Err(e) => tracing::warn!(?part, "profile part not loaded: {e}"),
        }
        result
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(windows)]
fn os_build() -> u32 {
    windows_version::OsVersion::current().build
}

#[cfg(not(windows))]
fn os_build() -> u32 {
    0
}

/// Shrink the (still hidden) main window when its configured size does not
/// fit the screen's work area, as on 1920×1080 at 125 % or 150 % scale,
/// then center it again. The configured size stays the upper bound and the
/// minimum size still applies.
fn fit_to_screen(window: &WebviewWindow) {
    let Ok(Some(monitor)) = window.current_monitor() else { return };
    let (Ok(outer), Ok(inner)) = (window.outer_size(), window.inner_size()) else { return };
    let area = monitor.work_area().size;
    // The frame (title bar, borders) sits around the inner size.
    let frame_w = outer.width.saturating_sub(inner.width);
    let frame_h = outer.height.saturating_sub(inner.height);
    let margin = (monitor.scale_factor() * 16.0) as u32;
    let max_w = area.width.saturating_sub(frame_w + 2 * margin);
    let max_h = area.height.saturating_sub(frame_h + 2 * margin);
    if inner.width <= max_w && inner.height <= max_h {
        return;
    }
    let size = tauri::PhysicalSize::new(inner.width.min(max_w), inner.height.min(max_h));
    tracing::info!(width = size.width, height = size.height, "window shrunk to fit the screen");
    let _ = window.set_size(size);
    let _ = window.center();
}

/// Apply the Windows 11 Mica backdrop when the OS supports it.
fn apply_backdrop(window: &WebviewWindow, build: u32) -> bool {
    if !cfg!(windows) || build < 22000 {
        return false;
    }
    use tauri::window::{Effect, EffectsBuilder};
    match window.set_effects(EffectsBuilder::new().effect(Effect::Mica).build()) {
        Ok(()) => true,
        Err(e) => {
            tracing::warn!("Mica unavailable: {e}");
            false
        }
    }
}

/// Keeps the library's "incomplete" mark in step with the device actor's
/// screen uploads, and refuses an upload that would cost the keyboard its
/// clock page before the user said yes (plan K-13): every upload passes
/// here, a library item (`screen_upload`), a live card and the live screen
/// going back to the own picture alike. The item to offer again: the one
/// uploaded, or for a live card the user's own picture.
fn screen_journal(library: &Arc<Mutex<ScreenLibrary>>) -> device::ScreenWriteHook {
    let library = library.clone();
    Box::new(move |step: ScreenWriteStep<'_>| {
        let Ok(mut lib) = library.lock() else { return Err("screen library unavailable".into()) };
        match step {
            ScreenWriteStep::Starting { label, record_id } => {
                if record_id.is_some_and(|r| lib.clock_page_at_risk(r)) {
                    return Err(ERR_CLOCK_PAGE.into());
                }
                let retry =
                    if label.starts_with("live:") { lib.live_own().map(|o| o.id) } else { Some(label.to_string()) };
                lib.write_starting(record_id, retry);
                if let Some(record) = record_id.filter(|_| !label.starts_with("live:")) {
                    lib.write_shows(record, label);
                }
            }
            ScreenWriteStep::Ended { flash_written, ok } => lib.write_ended(flash_written, ok),
        }
        Ok(())
    })
}

/// The GitHub copy handed its start with Windows over (handoff.rs). Off the
/// UI thread: turning the startup task on waits for Windows.
/// A `keymotion:` address from a notification's button or its click
/// (updates.rs), or keymotion-cli's `keymotion://background`. Every address
/// but a valid "Update now", "Turn off these notifications" and that one opens the
/// window.
fn open_app_link(app: &AppHandle, link: updates::Link) {
    notices::clicked(app, &link);
    if link == updates::Link::Background {
        // keymotion-cli asked for the app, which already runs (perhaps
        // still starting).
        tracing::debug!("asked to run in the background: already running");
        return;
    }
    if let updates::Link::Inbox { id } = &link {
        messages::open_inbox(app, id.as_deref());
        return;
    }
    if let updates::Link::NewsOff { id, tag } = &link {
        messages::quiet_news(app, id, tag);
        return;
    }
    let Some(updates) = app.try_state::<Arc<updates::Updates>>() else {
        tray::show_main(app);
        return;
    };
    match link {
        updates::Link::Open => tray::show_main(app),
        updates::Link::Update => updates.open_dialog(),
        updates::Link::Install { token } => updates.install_from_notice(&token),
        updates::Link::Keymap => {
            tray::show_main(app);
            let _ = app.emit(messages::EVENT_OPEN_PAGE, "keymap");
        }
        updates::Link::Background | updates::Link::Inbox { .. } | updates::Link::NewsOff { .. } => {}
    }
}

fn take_startup(app: &AppHandle) {
    let Some(background) = app.try_state::<Arc<Background>>().map(|b| b.inner().clone()) else {
        tracing::warn!("start with Windows not taken over: the app is not ready");
        return;
    };
    std::thread::spawn(move || background.take_startup());
}

/// The app runs with the simulated keyboard (`KEYMOTION_SIM`).
static SIMULATED: AtomicBool = AtomicBool::new(false);

/// The app runs with the simulated keyboard (sim.rs): nothing of an
/// installed copy may be reached (the agents' pipe gets its own name).
pub(crate) fn simulated() -> bool {
    SIMULATED.load(Ordering::Relaxed)
}

/// This copy runs beside an installed one and leaves alone what is that
/// one's: the `keymotion:` address, starting with Windows, the agents' pipe
/// and folders, updates. It talks to the staging Worker only.
pub(crate) fn beside() -> bool {
    simulated() || cfg!(feature = "beside")
}

/// The data folders of the build to try out.
#[cfg(feature = "beside")]
const TRY_IDENTIFIER: &str = "dev.keymotion.deneme";

type PortsMaker = Box<dyn FnOnce() -> driver::Ports + Send>;

/// Where the device actor finds keyboards: the HID subsystem, or in a
/// debug build with the simulator the keyboard `KEYMOTION_SIM` names
/// (then `true`). `Err`: the variable asks for a simulator this build does
/// not have, and the app does not start, so no real keyboard is reached by
/// mistake.
fn keyboard_source() -> Result<(PortsMaker, bool), String> {
    #[cfg(feature = "sim")]
    if let Some(board) = sim::SimBoard::from_env() {
        let board = board?;
        return Ok((Box::new(move || driver::Ports::Sim(board)), true));
    }
    #[cfg(not(feature = "sim"))]
    if cfg!(debug_assertions) && std::env::var("KEYMOTION_SIM").is_ok_and(|v| !v.trim().is_empty()) {
        return Err("KEYMOTION_SIM is set, but this build has no keyboard simulator (build with `--features sim`); \
                    not starting, so no real keyboard is reached"
            .into());
    }
    Ok((Box::new(driver::Ports::hid), false))
}

pub fn run() {
    logging::init();
    let (ports, simulated) = match keyboard_source() {
        Ok(source) => source,
        Err(e) => {
            tracing::error!("{e}");
            eprintln!("{e}");
            return;
        }
    };
    SIMULATED.store(simulated, Ordering::Relaxed);
    #[cfg_attr(not(any(feature = "sim", feature = "beside")), allow(unused_mut))]
    let mut context = tauri::generate_context!();
    if simulated {
        // Its own data and log folders and single-instance lock, beside an
        // installed copy.
        #[cfg(feature = "sim")]
        {
            context.config_mut().identifier = sim::IDENTIFIER.to_string();
            if let Some(args) = sim::browser_args() {
                for window in &mut context.config_mut().app.windows {
                    window.additional_browser_args = Some(args.clone());
                }
            }
        }
        tracing::warn!(identifier = %context.config().identifier, "keyboard simulator: no real keyboard is reached");
    }
    // Two copies would both send commands to the keyboard.
    #[cfg(feature = "beside")]
    if !simulated {
        if handoff::running() {
            tracing::error!("the installed Keymotion runs: quit it first");
            return;
        }
        context.config_mut().identifier = TRY_IDENTIFIER.to_string();
    }
    // The GitHub copy steps aside for an installed Store copy; a second
    // start with Windows ends here, and so does a look for new messages at
    // sign-in. Not with the simulator.
    if !beside() && (handoff::before_start() || handoff::news_off_while_closed() || look::run()) {
        return;
    }

    tauri::Builder::default()
        // The window library would ask Windows for the raw reports of mice
        // and keyboards while the window is in front. Nothing here uses
        // them, and the app promises not to see what is typed.
        .device_event_filter(tauri::DeviceEventFilter::Always)
        // One app at a time: two would send commands to the keyboard at
        // once. A second launch brings the open window forward instead,
        // unless Windows started it (it stays in the tray) or keymotion-cli
        // did (nothing changes).
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            // A notification's button or click: Windows started a second
            // copy with the app's own address.
            if let Some(link) = updates::link(&args) {
                open_app_link(app, link);
                return;
            }
            if args.iter().any(|a| a == handoff::ARG_TAKE_STARTUP) {
                take_startup(app);
            }
            if !args.iter().any(|a| a == tray::ARG_HIDDEN) && !tray::background_start(&args) {
                tray::show_main(app);
            }
        }))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(CloseGuard::default())
        .manage(Arc::new(DriverGif::default()))
        .manage(PendingImport::default())
        .manage(LastExport::default())
        .on_page_load(|webview, payload| {
            if payload.event() == tauri::webview::PageLoadEvent::Started {
                agents_drawer_gone(webview.app_handle());
            }
        })
        .on_window_event(|window, event| {
            match event {
                tauri::WindowEvent::Destroyed => {
                    agents_drawer_gone(window.app_handle());
                    return;
                }
                // The icon beside the clock is drawn for the screen's scale.
                tauri::WindowEvent::ScaleFactorChanged { .. } => {
                    tray::refresh(window.app_handle());
                    return;
                }
                tauri::WindowEvent::Resized(_) | tauri::WindowEvent::Focused(_) => {
                    tray::follow_minimized(window);
                    return;
                }
                _ => {}
            }
            let tauri::WindowEvent::CloseRequested { api, .. } = event else { return };
            // Kept in the tray: hiding loses nothing, so nothing to ask.
            if tray::hide_on_close(window) {
                api.prevent_close();
                return;
            }
            // Not kept in the tray: closing quits Keymotion, and the agents'
            // hooks leave it closed. Staying at the unsaved-changes question
            // undoes it (`quit_cancelled`).
            Background::tell_agents(window.app_handle(), true);
            let guard = window.state::<CloseGuard>();
            // A flash write (a live card, going back to the own picture)
            // asks too, even if the UI has not heard of it yet.
            let writing = flash_busy(window.app_handle());
            if !guard.unsaved.load(Ordering::SeqCst) && !writing {
                return;
            }
            api.prevent_close();
            guard.acked.store(false, Ordering::SeqCst);
            if let Err(e) = window.emit(EVENT_CLOSE_REQUESTED, ()) {
                tracing::warn!("close request not delivered: {e}");
            }
            let window = window.clone();
            std::thread::spawn(move || {
                std::thread::sleep(CLOSE_ACK_TIMEOUT);
                if !window.state::<CloseGuard>().acked.load(Ordering::SeqCst) {
                    // Never cut a write short: wait for it, then close.
                    let since = Instant::now();
                    while flash_busy(window.app_handle()) && since.elapsed() < device::SCREEN_UPLOAD_TIMEOUT {
                        std::thread::sleep(Duration::from_millis(250));
                    }
                    tracing::warn!("UI did not answer the close request; closing anyway");
                    let _ = window.destroy();
                }
            });
        })
        .setup(move |app| {
            let version = app.package_info().version.to_string();
            match app.path().app_log_dir() {
                Ok(dir) => logging::set_dir(&dir, &version),
                Err(e) => tracing::warn!("no log folder: {e}"),
            }
            // Notifications carry the app's name and logo (before anything
            // can show one).
            match app.path().app_local_data_dir() {
                Ok(dir) => notify::register(&app.config().identifier, &dir),
                Err(e) => tracing::warn!("no local data folder: {e}"),
            }
            let window = app.get_webview_window("main").expect("main window is declared in tauri.conf.json");
            fit_to_screen(&window);
            let build = os_build();
            tracing::info!(%version, os_build = build, "app started");
            let mica = apply_backdrop(&window, build);
            let config_dir = app.path().app_config_dir().map_err(|e| tracing::warn!("no config directory: {e}")).ok();
            app.manage(UiEnvironment {
                app_version: app.package_info().version.to_string(),
                mica,
                os_build: build,
                data_since_ms: config_dir.as_deref().and_then(created_ms),
            });
            let calibration = config_dir.as_deref().map(settings::load_calibration).unwrap_or_default();
            let library = Arc::new(Mutex::new(ScreenLibrary::open(config_dir.as_deref())));
            app.manage(Arc::new(Mutex::new(ProfileStore::open(config_dir.as_deref()))));
            let actions_dir = config_dir.clone();
            app.manage(Background::open(config_dir.clone()));
            // Before anything that has something to tell.
            app.manage(notices::Notices::spawn(app.handle().clone(), config_dir.clone()));
            {
                let app = app.handle().clone();
                remote::spawn_fetch(config_dir.clone(), move || notices::nudge(&app));
            }
            // The inbox: the message list beside the notice list, and the
            // replies to this PC's reports (messages/).
            let inbox = Arc::new(messages::Inbox::open(config_dir.clone()));
            messages::start(app.handle(), inbox.clone());
            app.manage(inbox.clone());
            let usage = Arc::new(usage::Usage::open(config_dir.clone()));
            usage::install(usage.clone());
            {
                let app = app.handle().clone();
                let notify = app.clone();
                let replies_usage = usage.clone();
                usage::spawn_sender(
                    usage.clone(),
                    move || {
                        let keyboards = app
                            .try_state::<Arc<DeviceHandle>>()
                            .and_then(|d| d.snapshot.lock().ok().map(|s| s.day_notes.clone()));
                        let runs = HowItRuns::of(&app);
                        move |t: &mut usage::tally::Tally| {
                            if let Some(notes) = keyboards {
                                notes.apply(t);
                            }
                            runs.apply(t);
                        }
                    },
                    move |reports, unseen| {
                        if unseen > 0 {
                            let _ = notify.emit(usage::EVENT_REPLIES, unseen);
                        }
                        if inbox.take_replies(reports, replies_usage.replies_seen_at().as_deref()) {
                            messages::announce(&notify, inbox.arrived(now_ms()));
                        }
                    },
                );
            }
            app.manage(usage);
            let device = Arc::new(device::spawn(
                app.handle().clone(),
                calibration,
                config_dir.clone(),
                screen_journal(&library),
                ports,
            ));
            if simulated {
                let _ = window.set_title("Keymotion (keyboard simulator)");
            }
            #[cfg(feature = "beside")]
            if !simulated {
                let _ = window.set_title("Keymotion (deneme)");
                // Something started the installed copy (an agent, the user):
                // this one goes, once no write is under way.
                let app = app.handle().clone();
                std::thread::spawn(move || loop {
                    std::thread::sleep(Duration::from_secs(1));
                    if handoff::running() {
                        while flash_busy(&app) {
                            std::thread::sleep(Duration::from_millis(250));
                        }
                        tracing::warn!("the installed Keymotion started: closing");
                        app.exit(0);
                        return;
                    }
                });
            }
            let live = LiveHandle::spawn(app.handle().clone(), library.clone(), device.clone());
            app.manage(now_playing::spawn(app.handle().clone(), live.clone()));
            app.manage(PomodoroHandle::spawn(app.handle().clone(), live.clone(), device.clone(), config_dir.clone()));
            app.manage(GaugesHandle::spawn(app.handle().clone(), device.clone(), config_dir.clone()));
            app.manage(CalendarHandle::spawn(app.handle().clone(), live.clone(), device.clone(), config_dir.clone()));
            let updates = updates::Updates::spawn(app.handle().clone(), config_dir.clone());
            let after_update = updates.start_hidden();
            // The Store starts the new version hidden, as at sign-in.
            let just_updated = updates.just_updated();
            app.manage(updates);
            // Windows started the app for a click on a message's
            // notification: the page opens it. Not after an update, which
            // starts the new version with the old one's arguments.
            let args: Vec<String> = std::env::args().collect();
            if let (None, Some(link)) = (after_update, updates::link(&args)) {
                notices::clicked(app.handle(), &link);
                if let updates::Link::Inbox { id } = link {
                    app.state::<Arc<messages::Inbox>>().ask_open(id.as_deref(), now_ms());
                }
            }
            app.manage(RemindersHandle::spawn(app.handle().clone(), live.clone(), device.clone(), config_dir.clone()));
            let front = front::FrontHub::new();
            let games = GamesHandle::spawn(
                app.handle().clone(),
                live.clone(),
                device.clone(),
                front.clone(),
                config_dir.clone(),
            );
            app.manage(MusicHandle::spawn(app.handle().clone(), device.clone(), games.clone(), config_dir.clone()));
            app.manage(games);
            app.manage(AgentHandle::spawn(app.handle().clone(), device.clone(), config_dir.clone()));
            let host: Arc<dyn autoprofile::Host> = Arc::new(AutoHost { app: app.handle().clone() });
            app.manage(autoprofile::AutoProfiles::spawn(
                app.handle().clone(),
                device.clone(),
                front.clone(),
                host,
                config_dir,
            ));
            app.manage(front);
            app.manage(library);
            app.manage(device);
            app.manage(live);
            // After what an action may need: the timer, the keymap records.
            app.manage(ActionsHandle::spawn(app.handle().clone(), actions_dir));
            tray::start(app.handle())?;
            if std::env::args().any(|a| a == handoff::ARG_TAKE_STARTUP) {
                take_startup(app.handle());
            }
            // Started with Windows: only the tray icon shows. The GitHub
            // build's `Run` value passes `--hidden`; the Store build's
            // startup task passes nothing, Windows tells how it started.
            let at_sign_in = std::env::args().any(|a| a == tray::ARG_HIDDEN)
                || (channel::store() && kb_winsys::package::started_at_sign_in());
            // keymotion-cli started it for an agent: the tray icon only, and
            // not a start with Windows.
            let hidden = tray::background_start(&args) || after_update.unwrap_or(at_sign_in);
            usage::record(|t| {
                t.note_run(if hidden { RunNote::Tray } else { RunNote::Window });
                if at_sign_in && !just_updated {
                    t.note_run(RunNote::SignIn);
                }
            });
            if tray::background_start(&args) {
                tracing::info!("started in the background for an agent, in the tray");
            // Just updated: the window as the last version left it.
            } else if after_update.unwrap_or(at_sign_in) {
                tracing::info!(after_update = after_update.is_some(), "started hidden, in the tray");
            } else {
                window.show()?;
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            keyboard_settings_state,
            write_keyboard_settings,
            write_held_settings,
            try_keyboard_settings,
            put_settings_back,
            sim_radio,
            sim_action_press,
            sim_raw_reports,
            actions_state,
            actions_save,
            actions_tidy,
            actions_app_icon,
            actions_folders,
            actions_choose,
            actions_set_on,
            actions_listen_again,
            actions_apps,
            usage_status,
            usage_set_choice,
            usage_card_shown,
            usage_keep,
            usage_sent,
            usage_note,
            report_send,
            update_required,
            my_reports,
            replies_seen,
            usage_forget,
            inbox_state,
            inbox_card,
            notices_blocked,
            inbox_mark,
            inbox_remove,
            inbox_answer,
            inbox_write,
            inbox_settings,
            inbox_action,
            keyboards,
            refresh_keyboards,
            ask_keyboard_again,
            confirm_firmware,
            firmware_question,
            settings_resets,
            dismiss_settings_resets,
            lighting_catalog,
            apply_effect,
            apply_per_key,
            remove_key_colors,
            light_answer,
            set_live_frame,
            set_mirror,
            calibration,
            set_calibration,
            set_unsaved,
            ack_close_request,
            close_window,
            quit_cancelled,
            window_shown,
            background_state,
            background_configure,
            tray_texts,
            update_state,
            update_check,
            update_mode,
            update_install,
            update_cancel,
            update_later,
            open_windows_page,
            ui_environment,
            open_link,
            open_issue,
            crash_pending,
            crash_seen,
            unsupported_keyboards,
            unsupported_report,
            unsupported_read_identity,
            unsupported_ask,
            open_makers_page,
            keyboard_choose,
            keyboard_unchoose,
            trial_try,
            trial_answer,
            guide_step,
            guide_stop,
            guide_light_answer,
            set_alert_lights,
            guide_lights,
            trial_bring_in,
            set_window_theme,
            clock_status,
            sync_clock,
            on_keys_state,
            on_keys_order,
            set_clock_auto,
            keymap_catalog,
            windows_shortcuts,
            keymap_state,
            apply_keymap,
            macros_state,
            apply_macros,
            screen_state,
            screen_add,
            screen_data,
            screen_rename,
            screen_remove,
            screen_upload,
            screen_upload_cancel,
            screen_ack_clock_page,
            keyboard_backups,
            keyboard_backup_restore,
            screen_find_driver_backup,
            screen_backup_from_driver,
            flash_write_state,
            set_write_reason,
            live_state,
            live_ack_factory,
            live_configure,
            live_submit,
            live_send_now,
            live_drop_waiting,
            now_playing_cover,
            agents_state,
            agents_save,
            agents_try,
            agents_clear_all,
            agents_undo,
            agents_connections,
            agents_connect_plan,
            agents_connect,
            agents_disconnect_plan,
            agents_disconnect,
            agents_card_drawn,
            agents_card_failed,
            agents_card_drawer_ready,
            agents_keys_answer,
            agents_proposal,
            agents_proposal_outcome,
            pomodoro_state,
            pomodoro_control,
            pomodoro_configure,
            gauges_state,
            gauges_configure,
            gauges_watch,
            music_state,
            music_configure,
            music_outputs,
            music_watch,
            games_state,
            games_configure,
            games_mark,
            games_clear_history,
            games_try_lights,
            games_rescan,
            games_cover,
            program_icon,
            games_lol_preview,
            games_try_lol,
            autoprofile_state,
            autoprofile_configure,
            calendar_state,
            calendar_configure,
            calendar_add,
            calendar_update,
            calendar_remove,
            calendar_refresh,
            calendar_try_reminder,
            calendar_try_card,
            reminders_state,
            reminders_configure,
            reminders_save,
            reminders_remove,
            reminders_try,
            reminders_try_card,
            lighting_state,
            lighting_save,
            log_ui_error,
            diagnostics_report,
            open_folder,
            backup_export,
            backup_reveal,
            backup_inspect,
            backup_import,
            backup_cancel,
            profiles_state,
            profiles_create,
            profiles_update,
            profiles_rename,
            profiles_duplicate,
            profiles_delete,
            profiles_export,
            profiles_import,
            profiles_load
        ])
        .build(context)
        .expect("error while building Keymotion")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                clock_page_on_quit(app);
                app.state::<Arc<DeviceHandle>>().put_back(QUIT_CLOCK_WAIT);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::{percent_decode, record_of};
    use crate::dto::KeyboardInfo;
    use kb_core::detect::BlePeer;
    use kb_transport::hid::{Bus, HidInterface};

    #[test]
    fn records_go_with_the_keyboard_the_app_shows() {
        let collection = |pid, usage_page, bus, product: Option<&str>| HidInterface {
            vid: 0x0C45,
            pid,
            release: 0x0106,
            usage_page,
            usage: 1,
            interface_number: -1,
            bus,
            manufacturer: None,
            product: product.map(str::to_string),
            product_stored: false,
            serial: None,
            path: format!("p-{pid:x}-{usage_page:x}"),
        };
        let peer = BlePeer { name: "AK980 PRO-1".into(), address: 1, address_text: "1".into(), connected: true };
        let cable = collection(0x8009, 0xFF13, Bus::Usb, Some("AK980 PRO"));
        let bluetooth = collection(0xFEFE, 0x0001, Bus::Bluetooth, None);
        let keyboards: Vec<KeyboardInfo> = kb_core::detect(&[cable, bluetooth], &[peer])
            .iter()
            .map(|k| KeyboardInfo::from_detected(k, None, None))
            .collect();
        assert_eq!(keyboards.len(), 2);
        // A "04 xx" keyboard's records are its model's, as before families.
        assert_eq!(record_of(&keyboards, "ajazz-ak980-pro"), "ajazz-ak980-pro");
        // Nothing connected: the model's own family's, the model id for
        // the AK980 PRO; the V2 PRO speaks only "AA".
        assert_eq!(record_of(&[], "ajazz-ak980-pro"), "ajazz-ak980-pro");
        assert_eq!(record_of(&keyboards, "ajazz-ak980-v2-pro"), "ajazz-ak980-v2-pro.aa");
        assert_eq!(record_of(&[], "ajazz-ak980-v2-pro"), "ajazz-ak980-v2-pro.aa");
        assert_eq!(record_of(&[], "no-such-model"), "no-such-model");
        // The cable comes first.
        let mut aa = keyboards.clone();
        let usb = aa.iter_mut().find(|k| k.connection == crate::dto::Connection::Usb).unwrap();
        usb.record_id = "ajazz-ak980-pro.aa".into();
        assert_eq!(record_of(&aa, "ajazz-ak980-pro"), "ajazz-ak980-pro.aa");
    }

    #[test]
    fn decodes_names_from_the_ui() {
        // encodeURIComponent("Kedi ğüşıöç 1/2") in the UI.
        assert_eq!(percent_decode("Kedi%20%C4%9F%C3%BC%C5%9F%C4%B1%C3%B6%C3%A7%201%2F2"), "Kedi ğüşıöç 1/2");
        assert_eq!(percent_decode("plain"), "plain");
        assert_eq!(percent_decode("bad%zz%4"), "bad%zz%4", "broken escapes stay as they are");
    }
}
