//! Updates (roadmap stage 6). The release pipeline puts `latest.json` on
//! GitHub's release page; the updater plugin reads it, checks the download
//! against the public key in `tauri.conf.json` and runs the installer.
//!
//! What the app does by itself is the user's choice (Settings › About;
//! owner's decision after the preview of 2026-11-16):
//!
//! * **Notify** (the default): it looks once a day (the first look a little
//!   after it starts, then whether a day has passed, as it may run in the
//!   tray for days). A look that fails is tried again soon, and a version
//!   found stays known when the app closes: the next start shows it at once
//!   and asks again whether it is still there. A new version shows as a
//!   Windows notification with "Update now" and "Later" (when notices.rs
//!   finds the moment right, and once more after three days), the first line
//!   of the tray menu with a dot on the icon, a card at the bottom of the
//!   sidebar and the strip above the page. The user installs it.
//! * **Auto**: it looks the same way, downloads the new version in the
//!   background and installs it once the computer has not been used for a
//!   while. It never does so during a write to the keyboard, while the
//!   focus timer runs or with changes not yet on the keyboard. A version
//!   that couldn't be installed that way is left alone for a day.
//! * **Off**: it never looks by itself; the button still does.
//!
//! Installing waits for a write to the keyboard to finish; on Windows the
//! app then closes, the installer runs with a small progress window and
//! opens the new version. Before it closes, the app notes whether its
//! window was open, and the new version opens the same way. Once a new
//! version runs, a notification says so, with "What's new".
//!
//! Buttons on notifications open the app's own `keymotion:` addresses
//! (kb_winsys::protocol): Windows starts the app with the address, and the
//! running app gets it through its single-instance lock (lib.rs). "Update
//! now" carries a token made at start, so only this run's notification can
//! start an install; `keymotion://background` (keymotion-cli starting the
//! app for an agent) opens nothing; `keymotion://inbox` and
//! `keymotion://inbox/<id>` (new messages' notifications) open the window on
//! the inbox, on that message if the inbox holds it; `keymotion://keymap`
//! (an agent's proposal for the keys) on Key mapping; `…/<id>/quiet/<tag>`
//! ("Turn off these notifications" on an announcement's notification) ends
//! those notifications, if the one with that tag told that message; any
//! other address only opens the window. Anyone can open these addresses, so
//! none does more than that. The Store's package declares the scheme
//! (store/AppxManifest.xml).
//!
//! A test version ("0.1.0-rc.1") also looks at GitHub's pre-releases, so
//! an update from one test version to the next can be tried for real; a
//! normal version only ever sees normal releases.
//!
//! The Microsoft Store build never looks: the Store updates it (its rules
//! allow no other way), and the settings say so (channel.rs). Windows closes
//! the running app to install a Store update; the app asks to be started
//! again afterwards (hidden, in the tray) and then says it was updated.

use crate::dto::{UpdateFailure, UpdateMode, UpdateState, UpdateStatus};
use crate::settings;
use crate::usage::tally::UpdateNote;
use serde::{Deserialize, Serialize};
use std::hash::{BuildHasher, Hasher};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, Updater, UpdaterExt};

pub const EVENT_UPDATE: &str = "update-state";
/// The UI opens the update dialog (a notification or the tray menu asked).
pub const EVENT_UPDATE_OPEN: &str = "update-open";

/// The app's own address scheme: `keymotion://…` (kb_winsys::protocol).
pub const SCHEME: &str = "keymotion";
pub(crate) const ADDRESS_OPEN: &str = "keymotion://open";
pub(crate) const ADDRESS_UPDATE: &str = "keymotion://update";
pub(crate) const ADDRESS_KEYMAP: &str = "keymotion://keymap";

/// GitHub's own address for the latest release's manifest (also in
/// tauri.conf.json), the fall-back when Keymotion's Worker can't be reached.
const LATEST_MANIFEST: &str = "https://github.com/cebersaban44-rgb/keymotion/releases/latest/download/latest.json";

/// A new staged-update bucket, 0–99.
fn new_bucket() -> u8 {
    let mut b = [0u8; 1];
    if getrandom::fill(&mut b).is_err() {
        b[0] = (now_ms() as u64 % 251) as u8;
    }
    b[0] % 100
}

const FILE: &str = "updates.json";
const VERSION: u32 = 1;
const DAY_MS: f64 = 24.0 * 3_600_000.0;
/// The first look waits until the app has settled after starting. Short:
/// someone who opens the app for a moment should hear of a new version too.
const FIRST_LOOK_AFTER: Duration = Duration::from_secs(5);
/// A look that failed (no network yet, say) is tried again after this long,
/// then after twice as long each time, up to [`RETRY_AT_MOST`].
const RETRY_FIRST: Duration = Duration::from_secs(120);
const RETRY_AT_MOST: Duration = Duration::from_secs(4 * 3600);
/// A download that failed stays on screen this long; then the version is
/// offered again.
const FAILED_SHOWS: Duration = Duration::from_secs(300);
/// A version told about and still not installed is told about once more.
const REMIND_AFTER_MS: f64 = 3.0 * DAY_MS;
/// While the app runs, whether to look or to install is checked this often.
const TICK: Duration = Duration::from_secs(60);
/// "Update by itself" installs after this long without mouse or keyboard
/// input (a locked screen counts as not in use).
const IDLE_BEFORE_INSTALL_MS: u64 = 10 * 60_000;
/// A background download that failed is tried again after this long.
const PREFETCH_RETRY: Duration = Duration::from_secs(3600);
/// The note left before installing is only believed this long: the new
/// version starts within seconds.
const RESTART_NOTE_MS: f64 = 10.0 * 60_000.0;
/// A version "update by itself" couldn't install is left alone this long.
const LEAVE_ALONE_MS: f64 = DAY_MS;
/// One request to GitHub, at most.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Download progress goes to the UI at most this often.
const PROGRESS_EVERY: Duration = Duration::from_millis(150);
/// GitHub's list of releases, newest first (test versions only).
const RELEASES_API: &str = "https://api.github.com/repos/cebersaban44-rgb/keymotion/releases?per_page=10";
/// The release notes on the documentation site (in the UI language's folder).
pub(crate) const NOTES_PAGE: &str = "about/release-notes/";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Stored {
    /// `None` in files from before the choice: `auto_check` decides.
    mode: Option<UpdateMode>,
    /// The older on/off switch. Still written, so an older version reads
    /// the same choice.
    auto_check: bool,
    last_check_ms: Option<f64>,
    /// A newer version found and not installed yet: the next start knows it.
    waiting: Option<String>,
    /// The version the user was told about (the notification was shown, or
    /// they looked themselves), when, and whether they were reminded.
    notified: Option<String>,
    notified_ms: Option<f64>,
    reminded: bool,
    /// The version that ran last: a newer one says it was installed.
    last_run: Option<String>,
    /// Left just before installing, for the new version.
    restart: Option<RestartNote>,
    /// A version "update by itself" couldn't install, and when.
    not_installed: Option<NotInstalled>,
    /// A random 0–99 kept for staged updates (plan C1): the Worker gives a
    /// new version to the PCs under the rollout's share first. 100 values,
    /// so it tells nobody apart.
    bucket: Option<u8>,
}

impl Default for Stored {
    fn default() -> Self {
        Self {
            mode: None,
            auto_check: true,
            last_check_ms: None,
            waiting: None,
            notified: None,
            notified_ms: None,
            reminded: false,
            last_run: None,
            restart: None,
            not_installed: None,
            bucket: None,
        }
    }
}

impl Stored {
    fn mode(&self) -> UpdateMode {
        self.mode.unwrap_or(if self.auto_check { UpdateMode::Notify } else { UpdateMode::Off })
    }

    /// The version an earlier look found, while it is newer than `current`
    /// (a test version only for another one: a normal version never sees
    /// them).
    fn waiting(&self, current: &str) -> Option<&str> {
        self.waiting.as_deref().filter(|v| newer(v, current) && (!is_test(v) || is_test(current)))
    }

    /// Whether "update by itself" may download and install `version` now:
    /// not within [`LEAVE_ALONE_MS`] of failing to. (By hand it always may.)
    fn may_try(&self, version: &str, now_ms: f64) -> bool {
        !self
            .not_installed
            .as_ref()
            .is_some_and(|n| n.version == version && (0.0..LEAVE_ALONE_MS).contains(&(now_ms - n.at_ms)))
    }

    /// The note an install by itself left before it closed the app, when
    /// `current` isn't what it installed: the installer failed.
    fn install_failed(&self, current: &str) -> Option<NotInstalled> {
        let n = self.restart.as_ref().filter(|n| n.by_itself && newer(&n.version, current))?;
        Some(NotInstalled { version: n.version.clone(), at_ms: n.at_ms })
    }

    /// Whether to tell the user about `version` now: not told yet, or told
    /// [`REMIND_AFTER_MS`] ago and not reminded.
    fn tells(&self, version: &str, now_ms: f64) -> bool {
        if self.notified.as_deref() != Some(version) {
            return true;
        }
        !self.reminded && self.notified_ms.is_some_and(|t| now_ms - t >= REMIND_AFTER_MS)
    }

    /// The user knows of `version` as of now (they looked, or said "Later"):
    /// the notification waits [`REMIND_AFTER_MS`].
    fn knows(&mut self, version: &str, now_ms: f64) {
        if self.notified.as_deref() != Some(version) {
            self.reminded = false;
        }
        self.notified = Some(version.to_string());
        self.notified_ms = Some(now_ms);
    }

    /// The notification for `version` was shown: the first, or the reminder.
    fn told(&mut self, version: &str, now_ms: f64) {
        let again = self.notified.as_deref() == Some(version);
        self.knows(version, now_ms);
        self.reminded = again;
    }
}

/// A version with a pre-release part ("1.5.0-rc.2").
fn is_test(version: &str) -> bool {
    semver::Version::parse(version).is_ok_and(|v| !v.pre.is_empty())
}

/// What is shown before this run has asked: the version an earlier run
/// found, unless the app doesn't look by itself (`looks`: this copy updates
/// itself at all).
fn start_status(stored: &Stored, current: &str, looks: bool) -> UpdateStatus {
    match stored.waiting(current) {
        Some(v) if looks && stored.mode() != UpdateMode::Off => available(v),
        _ => UpdateStatus::Idle,
    }
}

/// A version known by its number alone (its notes come with this run's look).
fn available(version: &str) -> UpdateStatus {
    UpdateStatus::Available { version: version.to_string(), notes: None, date_ms: None }
}

/// The page opens the update dialog at start: Windows started the app for a
/// click on the notification, and there is an update to show. The updater
/// starts the new version with the old one's arguments, so the address
/// alone says nothing.
fn asked<S: AsRef<str>>(args: &[S], status: &UpdateStatus) -> bool {
    matches!(link(args), Some(Link::Update | Link::Install { .. })) && matches!(status, UpdateStatus::Available { .. })
}

/// Whether the worker asks now. `ask_again`: a version of an earlier run
/// hasn't been asked about in this one, or a message in the inbox says there
/// is a new one ([`Updates::look_soon`]). `failed`: looks failed in a row,
/// and how long ago the last one was.
fn wants_look(stored: &Stored, now_ms: f64, ask_again: bool, failed: Option<(u32, Duration)>) -> bool {
    let wanted = due(stored, now_ms) || (ask_again && stored.mode() != UpdateMode::Off);
    wanted && failed.is_none_or(|(n, ago)| ago >= retry_after(n))
}

/// How long to wait after `failures` looks in a row failed.
fn retry_after(failures: u32) -> Duration {
    RETRY_FIRST.saturating_mul(1 << failures.saturating_sub(1).min(16)).min(RETRY_AT_MOST)
}

/// How the app was when it closed to install a new version.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RestartNote {
    version: String,
    /// The window was not on screen: the new version starts in the tray.
    hidden: bool,
    /// Installed by "update by itself", not by the user's click.
    by_itself: bool,
    at_ms: f64,
}

/// A version "update by itself" couldn't install.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NotInstalled {
    version: String,
    at_ms: f64,
}

/// The status, and when it was set: a failure stays on screen for a while
/// from then.
struct Shown {
    status: UpdateStatus,
    since: Instant,
}

impl Shown {
    fn set(&mut self, status: UpdateStatus, now: Instant) {
        *self = Shown { status, since: now };
    }

    /// A failure that was on screen for [`FAILED_SHOWS`].
    fn failure_over(&self, now: Instant) -> bool {
        matches!(self.status, UpdateStatus::Failed { .. }) && now.duration_since(self.since) >= FAILED_SHOWS
    }
}

/// The note, if it is about `version` and was left a moment ago.
fn fresh_note(note: Option<RestartNote>, version: &str, now_ms: f64) -> Option<RestartNote> {
    note.filter(|n| n.version == version && n.at_ms <= now_ms && now_ms - n.at_ms < RESTART_NOTE_MS)
}

/// `current` is a newer version than `last`.
fn newer(current: &str, last: &str) -> bool {
    match (semver::Version::parse(current), semver::Version::parse(last)) {
        (Ok(c), Ok(l)) => c > l,
        _ => false,
    }
}

/// A day has passed since the last look (or the clock went back), and the
/// user lets the app look by itself.
fn due(stored: &Stored, now_ms: f64) -> bool {
    stored.mode() != UpdateMode::Off && stored.last_check_ms.is_none_or(|t| now_ms - t >= DAY_MS || now_ms < t)
}

/// "Update by itself" may install now: the computer has not been used for
/// a while and the app is not in the middle of something.
fn quiet_enough(idle_ms: Option<u64>, app_in_use: bool) -> bool {
    idle_ms.is_some_and(|ms| ms >= IDLE_BEFORE_INSTALL_MS) && !app_in_use
}

fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as f64).unwrap_or(0.0)
}

/// Count it for usage data (nothing while that is off).
fn count(note: UpdateNote) {
    crate::usage::record(|t| t.note_update(note));
}

/// What a `keymotion:` address asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    /// Open the window.
    Open,
    /// Open the window on the update dialog.
    Update,
    /// Install the update found now ("Update now" on the notification). The
    /// token must be this run's.
    Install { token: String },
    /// Run without opening the window (`keymotion://background`, what
    /// keymotion-cli opens through Explorer to start the app for an agent).
    /// A running app does nothing.
    Background,
    /// Open the window on the inbox (`keymotion://inbox`, a notification
    /// about new messages), on one message (`keymotion://inbox/<id>`) if
    /// there is one by that id.
    Inbox { id: Option<String> },
    /// Open the window on Key mapping (`keymotion://keymap`, the notification
    /// of an agent's proposal).
    Keymap,
    /// No more notifications about announcements ("Turn off these
    /// notifications" on the one with `tag`, which told announcement `id`).
    /// No window opens.
    NewsOff { id: String, tag: String },
}

impl Link {
    /// The address, for another copy of Keymotion to open (handoff.rs):
    /// written anew, so nothing of what came in goes along. `None` for one
    /// that only opens the window. An install's token is this copy's.
    pub fn address(&self) -> Option<String> {
        match self {
            Link::Open | Link::Background => None,
            Link::Update | Link::Install { .. } => Some(ADDRESS_UPDATE.to_string()),
            Link::Keymap => Some(ADDRESS_KEYMAP.to_string()),
            Link::Inbox { id } => Some(crate::messages::address(id.as_deref())),
            Link::NewsOff { id, tag } => Some(crate::messages::quiet_address(id, tag)),
        }
    }
}

/// The address among a program's arguments, if any.
pub fn link<S: AsRef<str>>(args: &[S]) -> Option<Link> {
    args.iter().find_map(|a| parse_link(a.as_ref()))
}

fn parse_link(arg: &str) -> Option<Link> {
    let (scheme, rest) = arg.split_once(':')?;
    if !scheme.eq_ignore_ascii_case(SCHEME) {
        return None;
    }
    let rest = rest.trim_start_matches('/');
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let path = path.trim_end_matches('/');
    if let Some((_, id)) = path.split_once('/').filter(|(page, _)| page.eq_ignore_ascii_case("inbox")) {
        if let Some((id, tag)) = crate::messages::quiet_of(id) {
            return Some(Link::NewsOff { id, tag });
        }
        return Some(Link::Inbox { id: crate::messages::address_id(id) });
    }
    Some(match path.to_ascii_lowercase().as_str() {
        "update" => Link::Update,
        "background" => Link::Background,
        "inbox" => Link::Inbox { id: None },
        "keymap" => Link::Keymap,
        "update/install" => {
            Link::Install { token: query.split('&').find_map(|p| p.strip_prefix("t=")).unwrap_or_default().to_string() }
        }
        // Anything else only opens the window.
        _ => Link::Open,
    })
}

/// The words of the error the UI can say.
fn failure(e: &tauri_plugin_updater::Error) -> UpdateFailure {
    use tauri_plugin_updater::Error as E;
    match e {
        E::Reqwest(r) if r.is_connect() || r.is_timeout() || r.is_request() => UpdateFailure::Offline,
        E::Network(_) => UpdateFailure::Offline,
        E::ReleaseNotFound => UpdateFailure::NoRelease,
        E::Minisign(_) | E::Base64(_) | E::SignatureUtf8(_) => UpdateFailure::Signature,
        _ => UpdateFailure::Other,
    }
}

/// `latest.json` of the release with the highest version that is not a
/// draft, pre-releases included, from GitHub's list of releases (by version,
/// not by the list's order, which follows when each was created).
fn newest_manifest(releases_json: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Asset {
        name: String,
        browser_download_url: String,
    }
    #[derive(Deserialize)]
    struct Release {
        tag_name: String,
        draft: bool,
        assets: Vec<Asset>,
    }
    let releases: Vec<Release> = serde_json::from_str(releases_json).ok()?;
    releases
        .into_iter()
        .filter(|r| !r.draft)
        .filter_map(|r| {
            let version = semver::Version::parse(r.tag_name.trim_start_matches('v')).ok()?;
            let url = r.assets.into_iter().find(|a| a.name == "latest.json")?.browser_download_url;
            Some((version, url))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, url)| url)
}

/// Something is under way that another look or install must not cross.
fn is_busy(status: &UpdateStatus) -> bool {
    matches!(status, UpdateStatus::Checking | UpdateStatus::Downloading { .. } | UpdateStatus::Installing { .. })
}

/// An install under way that can still be cancelled.
fn is_downloading(status: &UpdateStatus) -> bool {
    matches!(status, UpdateStatus::Downloading { .. })
}

/// The status for an update found: ready once it is downloaded.
fn found_status(update: &Update, ready: bool) -> UpdateStatus {
    let (version, notes) = (update.version.clone(), update.body.clone());
    let date_ms = update.date.map(|d| d.unix_timestamp() as f64 * 1000.0);
    if ready {
        UpdateStatus::Ready { version, notes, date_ms }
    } else {
        UpdateStatus::Available { version, notes, date_ms }
    }
}

/// This program's version.
const CURRENT: &str = env!("CARGO_PKG_VERSION");

/// The version a manifest of the Worker's offers (`/v1/update/latest.json`:
/// 204 when there is none for this PC), if it is newer than this one. An
/// error is no answer: worth asking again.
pub fn offered_in(reply: &crate::usage::client::Reply) -> Result<Option<String>, String> {
    #[derive(Deserialize)]
    struct Manifest {
        version: String,
    }
    match reply.status {
        200 => {
            let m: Manifest = serde_json::from_str(&reply.body).map_err(|e| format!("update manifest: {e}"))?;
            Ok(Some(m.version).filter(|v| newer(v, CURRENT) && !is_test(v)))
        }
        204 => Ok(None),
        s => Err(format!("update look: http {s}")),
    }
}

/// Updates as the look at sign-in needs them (look.rs): the kept settings,
/// without the app, its updater and its worker. It only asks and tells; a
/// version is installed by the app, which checks its signature.
pub struct AtSignIn {
    dir: Option<PathBuf>,
    stored: Stored,
    /// The version to tell ([`Self::answered`]).
    tells: Option<String>,
}

impl AtSignIn {
    pub fn open(dir: Option<PathBuf>) -> Self {
        let stored = dir.as_deref().and_then(|d| settings::load::<Stored>(d, FILE, VERSION)).unwrap_or_default();
        Self { dir, stored, tells: None }
    }

    /// The app has just installed this version and starts again, as it was.
    pub fn just_installed(&self) -> bool {
        fresh_note(self.stored.restart.clone(), CURRENT, now_ms()).is_some()
    }

    /// The app looks for new versions by itself, or not
    /// ([`crate::messages::Inbox::set_looks_for_updates`]).
    pub fn looks(&self) -> bool {
        !crate::channel::store() && self.stored.mode() != UpdateMode::Off
    }

    /// Where to ask for a new version; `None` when the app wouldn't ask now,
    /// or wouldn't tell ("by itself" installs while the app runs).
    pub fn question(&self) -> Option<String> {
        let looks = !crate::simulated() && !crate::channel::store() && !is_test(CURRENT);
        (looks && self.asks(now_ms()))
            .then(|| format!("/v1/update/latest.json?bucket={}&version={CURRENT}", self.stored.bucket.unwrap_or(0)))
    }

    fn asks(&self, now_ms: f64) -> bool {
        let known = self.stored.waiting(CURRENT).is_some();
        self.stored.mode() == UpdateMode::Notify && wants_look(&self.stored, now_ms, known, None)
    }

    /// The answer, kept for the app; the version to tell now, if any.
    pub fn answered(&mut self, version: Option<String>) -> Option<String> {
        let now = now_ms();
        self.stored.last_check_ms = Some(now);
        self.stored.waiting = version.clone();
        self.save();
        self.tells = version.filter(|v| self.stored.tells(v, now));
        self.tells.clone()
    }

    /// Its notification was shown.
    pub fn told(&mut self) {
        if let Some(version) = self.tells.take() {
            self.stored.told(&version, now_ms());
            self.save();
        }
    }

    fn save(&self) {
        if let Some(Err(e)) = self.dir.as_deref().map(|d| settings::save(d, FILE, VERSION, &self.stored)) {
            tracing::warn!("update settings not saved: {e}");
        }
    }
}

/// Updates (managed Tauri state).
pub struct Updates {
    app: AppHandle,
    dir: Option<PathBuf>,
    stored: Mutex<Stored>,
    status: Mutex<Shown>,
    /// The update found by the last look, ready to install.
    found: Mutex<Option<Update>>,
    /// Its installer, downloaded in the background ("update by itself").
    ready: Mutex<Option<(String, Vec<u8>)>>,
    /// The download the user started (it can be cancelled).
    task: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    /// The background download, and when it last started.
    prefetch: Mutex<Option<(tauri::async_runtime::JoinHandle<()>, Instant)>>,
    /// Only this run's "Update now" notification carries it.
    token: String,
    /// This is the first run of a new version.
    updated: bool,
    /// From the last run's note: start with the window hidden (`Some(true)`)
    /// or shown, whatever the command line says.
    start_hidden: Option<bool>,
    /// The page opens the update dialog when it first asks ([`asked`]).
    asked: AtomicBool,
    /// A look is wanted before the day's ([`Updates::look_soon`]).
    soon: AtomicBool,
    /// Wakes the worker.
    wake: Sender<()>,
    /// This run's first look for a version is over, or none was due.
    looked: AtomicBool,
}

impl Updates {
    /// Load the settings, tell about an update just installed and start the
    /// daily look.
    pub fn spawn(app: AppHandle, dir: Option<PathBuf>) -> Arc<Self> {
        let mut stored = dir.as_deref().and_then(|d| settings::load::<Stored>(d, FILE, VERSION)).unwrap_or_default();
        let current = app.package_info().version.to_string();
        if stored.restart.as_ref().is_some_and(|n| newer(&n.version, &current)) {
            count(UpdateNote::Failed(UpdateFailure::Other));
        }
        if let Some(failed) = stored.install_failed(&current) {
            tracing::warn!(version = %failed.version, "the update did not install by itself; not tried again for a day");
            stored.not_installed = Some(failed);
        }
        let left_note = stored.restart.is_some();
        let note = fresh_note(stored.restart.take(), &current, now_ms());
        let updated = stored.last_run.as_deref().is_some_and(|last| newer(&current, last));
        let changed = stored.last_run.as_deref() != Some(current.as_str()) || note.is_some() || left_note;
        stored.last_run = Some(current.clone());
        let changed = changed || stored.bucket.is_none();
        stored.bucket.get_or_insert_with(new_bucket);
        let token = format!("{:016x}", std::collections::hash_map::RandomState::new().build_hasher().finish());
        if stored.waiting(&current).is_none() {
            stored.waiting = None;
        }
        let looks = !crate::simulated() && !crate::channel::store();
        let status = start_status(&stored, &current, looks);
        let args: Vec<String> = std::env::args().collect();
        let (wake, woken) = std::sync::mpsc::channel();
        let me = Arc::new(Self {
            app,
            dir,
            stored: Mutex::new(stored),
            found: Mutex::new(None),
            ready: Mutex::new(None),
            task: Mutex::new(None),
            prefetch: Mutex::new(None),
            token,
            updated,
            start_hidden: note.as_ref().map(|n| n.hidden),
            asked: AtomicBool::new(asked(&args, &status)),
            soon: AtomicBool::new(false),
            wake,
            looked: AtomicBool::new(!looks),
            status: Mutex::new(Shown { status, since: Instant::now() }),
        });
        if changed {
            me.change(|_| {});
        }
        me.tell_inbox();
        if updated {
            count(UpdateNote::Done);
            tracing::info!(version = %current, by_itself = note.as_ref().is_some_and(|n| n.by_itself), "updated");
            if let Some(notices) = me.notices() {
                notices.updated(&current, note.is_some_and(|n| n.by_itself));
            }
        }
        // The keyboard simulator is a development run beside the installed
        // copy: it neither takes over the `keymotion:` link (the installed
        // copy's, or a later start of this debug program would drive a real
        // keyboard) nor looks for, downloads or installs an update.
        if crate::simulated() {
            tracing::info!("keyboard simulator: no update look, the keymotion: link left alone");
            return me;
        }
        if crate::channel::store() {
            tracing::info!("updates come from the Microsoft Store");
            // Windows closes the app to install a Store update: come back
            // afterwards, in the tray.
            if let Err(e) = kb_winsys::package::restart_after_update(crate::tray::ARG_HIDDEN) {
                tracing::warn!("{e}");
            }
            return me;
        }
        match std::env::current_exe() {
            Ok(exe) => {
                if let Err(e) = kb_winsys::protocol::register(SCHEME, "Keymotion", &exe) {
                    tracing::warn!("{e}");
                }
            }
            Err(e) => tracing::warn!("own program not found; notification buttons do nothing: {e}"),
        }
        let worker = me.clone();
        let spawned = std::thread::Builder::new().name("updates".into()).spawn(move || {
            std::thread::sleep(FIRST_LOOK_AFTER);
            let mut failed: Option<(u32, Instant)> = None;
            loop {
                let since = failed.map(|(n, at)| (n, at.elapsed()));
                let stored = worker.stored();
                // A version from an earlier run is asked about again,
                // whatever the day's look said.
                let soon = worker.soon.load(Ordering::SeqCst);
                let ask_again = soon || (stored.waiting.is_some() && worker.found().is_none());
                if wants_look(&stored, now_ms(), ask_again, since) {
                    worker.soon.store(false, Ordering::SeqCst);
                    if tauri::async_runtime::block_on(worker.look(false)) {
                        failed = None;
                    } else {
                        // Tried again as any failed look, also when the
                        // day's look was done before.
                        worker.soon.fetch_or(soon, Ordering::SeqCst);
                        failed = Some((failed.map_or(1, |(n, _)| n.saturating_add(1)), Instant::now()));
                    }
                }
                if failed.is_none() {
                    worker.looked.store(true, Ordering::SeqCst);
                }
                worker.offer_again();
                if worker.to_tell().is_some() {
                    crate::notices::nudge(&worker.app);
                }
                worker.keep_prefetching();
                worker.install_when_quiet();
                // Never disconnected: `worker` holds the sender.
                let _ = woken.recv_timeout(TICK);
                while woken.try_recv().is_ok() {}
            }
        });
        if let Err(e) = spawned {
            tracing::warn!("no daily update look: {e}");
        }
        me
    }

    /// Whether the app looks by itself decides who tells a new version: the
    /// app, or the message about it (messages/).
    fn tell_inbox(&self) {
        if let Some(inbox) = self.app.try_state::<Arc<crate::messages::Inbox>>() {
            let looks = !crate::channel::store() && self.stored().mode() != UpdateMode::Off;
            inbox.set_looks_for_updates(looks);
        }
    }

    /// A message in the inbox says there is a new version: ask now, unless
    /// "Off" (the app never looks by itself then).
    pub fn look_soon(&self) {
        self.soon.store(true, Ordering::SeqCst);
        let _ = self.wake.send(());
    }

    /// This run hasn't heard yet whether there is a new version. Never so in
    /// a copy that doesn't look.
    pub fn first_look_runs(&self) -> bool {
        !self.looked.load(Ordering::SeqCst)
    }

    /// This is the first run of a new version, whoever installed it.
    pub fn just_updated(&self) -> bool {
        self.updated
    }

    /// Settings › Updates; `None` in the Store's copy, which has none.
    pub fn mode(&self) -> Option<UpdateMode> {
        (!crate::channel::store()).then(|| self.stored().mode())
    }

    /// The window as the last run left it before an update: `Some(true)`,
    /// keep it hidden; `Some(false)`, show it; `None`, as usual.
    pub fn start_hidden(&self) -> Option<bool> {
        self.start_hidden
    }

    fn stored(&self) -> Stored {
        self.stored.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// Change what is stored, and write it. In one step: the worker, the
    /// page's commands and an install change it side by side.
    fn change(&self, f: impl FnOnce(&mut Stored)) {
        let Ok(mut stored) = self.stored.lock() else { return };
        f(&mut stored);
        if let Some(dir) = &self.dir {
            if let Err(e) = settings::save(dir, FILE, VERSION, &*stored) {
                tracing::warn!("update settings not saved: {e}");
            }
        }
    }

    pub fn state(&self) -> UpdateState {
        let stored = self.stored();
        UpdateState {
            current: self.app.package_info().version.to_string(),
            mode: stored.mode(),
            last_check_ms: stored.last_check_ms,
            status: self.status(),
            store: crate::channel::store(),
            github_copy: crate::handoff::github_copy_beside(),
            waiting: stored.waiting,
            asked: false,
        }
    }

    /// [`Self::state`] for the page's first question: whether to open the
    /// dialog is told once, so a page that loads again doesn't.
    pub fn state_for_page(&self) -> UpdateState {
        UpdateState { asked: self.asked.swap(false, Ordering::AcqRel), ..self.state() }
    }

    pub fn status(&self) -> UpdateStatus {
        self.status.lock().map(|s| s.status.clone()).unwrap_or(UpdateStatus::Idle)
    }

    fn set(&self, status: UpdateStatus) {
        if let Ok(mut s) = self.status.lock() {
            s.set(status, Instant::now());
        }
        self.tell_page();
    }

    /// After a failure was on screen for a while, the version is offered
    /// again.
    fn offer_again(&self) {
        let Some(known) = self.known() else { return };
        {
            let Ok(mut s) = self.status.lock() else { return };
            if !s.failure_over(Instant::now()) {
                return;
            }
            s.set(known, Instant::now());
        }
        self.tell_page();
    }

    fn tell_page(&self) {
        if let Err(e) = self.app.emit(EVENT_UPDATE, self.state()) {
            tracing::warn!("update state not sent: {e}");
        }
    }

    fn busy(&self) -> bool {
        is_busy(&self.status())
    }

    /// Set the status, if `from` still holds for the one there now.
    fn set_if(&self, from: impl Fn(&UpdateStatus) -> bool, next: UpdateStatus) -> bool {
        {
            let Ok(mut s) = self.status.lock() else { return false };
            if !from(&s.status) {
                return false;
            }
            s.set(next, Instant::now());
        }
        self.tell_page();
        true
    }

    /// Take `next` on, unless something is already under way: two clicks
    /// start one install.
    fn begin(&self, next: UpdateStatus) -> bool {
        self.set_if(|s| !is_busy(s), next)
    }

    /// What is known of a newer version now: this run's answer, else an
    /// earlier run's.
    fn known(&self) -> Option<UpdateStatus> {
        if let Some(u) = self.found() {
            return Some(found_status(&u, false));
        }
        let status = start_status(&self.stored(), &self.app.package_info().version.to_string(), true);
        (status != UpdateStatus::Idle).then_some(status)
    }

    fn found(&self) -> Option<Update> {
        self.found.lock().ok().and_then(|f| f.clone())
    }

    pub fn set_mode(self: &Arc<Self>, mode: UpdateMode) -> UpdateState {
        if crate::channel::store() {
            return self.state();
        }
        let now = self.stored();
        if now.mode() != mode || now.mode.is_none() {
            self.change(|s| {
                s.mode = Some(mode);
                s.auto_check = mode != UpdateMode::Off;
            });
            tracing::info!(?mode, "update setting");
            self.tell_inbox();
        }
        // A version already found starts downloading now.
        if mode == UpdateMode::Auto && matches!(self.status(), UpdateStatus::Available { .. }) {
            if let Some(update) = self.found() {
                self.start_prefetch(update);
            }
        }
        self.state()
    }

    /// "Later" on the strip: the user knows of the version, so the
    /// notification waits like after one it showed.
    pub fn later(&self) {
        if let UpdateStatus::Available { version, .. } | UpdateStatus::Ready { version, .. } = self.status() {
            self.change(|s| s.knows(&version, now_ms()));
            self.notice_done();
        }
    }

    /// Look now (the "check for updates" button).
    pub async fn check(self: &Arc<Self>) -> UpdateState {
        self.look(true).await;
        self.state()
    }

    /// The updater: GitHub's latest release, or for a test version the
    /// newest release pre-releases included.
    async fn updater(&self) -> tauri_plugin_updater::Result<Updater> {
        let mut builder = self.app.updater_builder().timeout(REQUEST_TIMEOUT).on_before_exit(|| {
            tracing::info!("the update's installer starts; the app closes");
        });
        let current = self.app.package_info().version.clone();
        if current.pre.is_empty() {
            // Keymotion's Worker first (staged updates; 204 is "not yet"),
            // GitHub itself when the Worker can't be reached.
            let bucket = self.stored.lock().map(|s| s.bucket.unwrap_or(0)).unwrap_or(0);
            // The version, so nothing older is offered and an unsupported
            // version isn't told "not yet".
            let base = crate::usage::client::base_url();
            let staged = format!("{base}/v1/update/latest.json?bucket={bucket}&version={current}");
            match (staged.parse(), LATEST_MANIFEST.parse()) {
                (Ok(a), Ok(b)) => builder = builder.endpoints(vec![a, b])?,
                _ => tracing::warn!("update addresses not valid; using the built-in one"),
            }
        } else {
            let list = tauri::async_runtime::spawn_blocking(|| crate::calendar::http_get(RELEASES_API)).await;
            match list.ok().map(|r| r.map(|text| newest_manifest(&text))) {
                Some(Ok(Some(url))) => match url.parse() {
                    Ok(url) => builder = builder.endpoints(vec![url])?,
                    Err(e) => tracing::warn!("pre-release manifest address not valid: {e}"),
                },
                Some(Ok(None)) => tracing::info!("no release with an update manifest on GitHub"),
                Some(Err(e)) => tracing::warn!("GitHub's release list not read: {e}"),
                None => tracing::warn!("GitHub's release list not read"),
            }
        }
        builder.build()
    }

    /// The one question: is there a newer version?
    async fn ask(&self) -> tauri_plugin_updater::Result<Option<Update>> {
        self.updater().await?.check().await
    }

    /// Note an answer: when it came, and the version found, if any.
    fn note_answer(&self, update: Option<&Update>, by_hand: bool) {
        if by_hand || (update.is_none() && self.stored().waiting.is_some()) {
            // The user sees the answer, or it was withdrawn: a notification
            // must not offer it any more.
            self.notice_done();
        }
        if let Ok(mut f) = self.found.lock() {
            *f = update.cloned();
        }
        if update.is_some() {
            count(UpdateNote::Found);
        }
        self.change(|s| {
            s.last_check_ms = Some(now_ms());
            s.waiting = update.map(|u| u.version.clone());
            if let (true, Some(u)) = (by_hand, update) {
                s.knows(&u.version, now_ms());
            }
        });
    }

    /// Ask GitHub. `by_hand`: the user pressed the button, so the window is
    /// in front and needs no notification. `false`: no answer, try again
    /// later (only an answer counts as the day's look).
    async fn look(self: &Arc<Self>, by_hand: bool) -> bool {
        if crate::simulated() {
            return true;
        }
        let before = self.status();
        // A downloaded update waits to be installed: nothing to ask.
        if self.busy() || crate::channel::store() || matches!(before, UpdateStatus::Ready { .. }) {
            return true;
        }
        // What is known already stays on screen while it is asked about again.
        let shows = by_hand || !matches!(before, UpdateStatus::Available { .. });
        if shows && !self.set_if(|s| *s == before, UpdateStatus::Checking) {
            return true;
        }
        let result = self.ask().await;
        // The user may have started installing meanwhile: that goes on.
        let undisturbed = |s: &UpdateStatus| *s == before || *s == UpdateStatus::Checking;
        if !undisturbed(&self.status()) {
            return result.is_ok();
        }
        let answered = result.is_ok();
        match result {
            Ok(Some(update)) => {
                let version = update.version.clone();
                tracing::info!(%version, "update available");
                self.note_answer(Some(&update), by_hand);
                if self.set_if(undisturbed, found_status(&update, false)) && self.stored().mode() == UpdateMode::Auto {
                    self.start_prefetch(update);
                }
            }
            Ok(None) => {
                tracing::info!("no newer version");
                self.note_answer(None, by_hand);
                self.set_if(undisturbed, UpdateStatus::UpToDate);
            }
            Err(e) => {
                tracing::warn!("update look failed: {e}");
                // A daily look that fails keeps what an earlier one found;
                // the button says what went wrong.
                let failed = UpdateStatus::Failed { reason: failure(&e) };
                self.set_if(undisturbed, if by_hand { failed } else { self.known().unwrap_or(failed) });
            }
        }
        answered
    }

    // ------------------------------------------------------- notifications

    fn notices(&self) -> Option<tauri::State<'_, Arc<crate::notices::Notices>>> {
        self.app.try_state::<Arc<crate::notices::Notices>>()
    }

    /// What the notification offered is known, chosen or gone: it leaves the
    /// notification centre.
    fn notice_done(&self) {
        if let Some(n) = self.notices() {
            n.done(crate::notices::TAG_UPDATE);
        }
    }

    /// "Let me know": the version to tell about as a Windows notification,
    /// once, and once more after some days. Only one this run has asked
    /// about: it may have been withdrawn. When is up to notices.rs.
    pub fn to_tell(&self) -> Option<String> {
        let stored = self.stored();
        if stored.mode() != UpdateMode::Notify || !matches!(self.status(), UpdateStatus::Available { .. }) {
            return None;
        }
        let version = self.found()?.version;
        stored.tells(&version, now_ms()).then_some(version)
    }

    /// The notification about `version` was shown.
    pub fn told(&self, version: &str) {
        self.change(|s| s.told(version, now_ms()));
    }

    /// The new version there is to install, if any.
    pub fn offered(&self) -> Option<String> {
        match self.status() {
            UpdateStatus::Available { version, .. } | UpdateStatus::Ready { version, .. } => Some(version),
            _ => None,
        }
    }

    /// The address of "Update now" on a notification, while there is an
    /// update to install.
    pub fn install_address(&self) -> Option<String> {
        self.offered().map(|_| format!("{ADDRESS_UPDATE}/install?t={}", self.token))
    }

    // ------------------------------------------------------------- install

    /// "Update by itself": download the update found in the background.
    fn start_prefetch(self: &Arc<Self>, update: Update) {
        if !self.stored().may_try(&update.version, now_ms()) {
            return;
        }
        let Ok(mut slot) = self.prefetch.lock() else { return };
        if slot.as_ref().is_some_and(|(t, _)| !t.inner().is_finished()) {
            return;
        }
        let me = self.clone();
        let task = tauri::async_runtime::spawn(async move {
            let version = update.version.clone();
            tracing::info!(%version, "downloading the update in the background");
            let bytes = match update.download(|_, _| {}, || {}).await {
                Ok(bytes) => bytes,
                Err(e) => {
                    tracing::warn!(%version, "background download failed: {e}");
                    count(UpdateNote::Failed(failure(&e)));
                    return;
                }
            };
            if let Err(e) = update.verify(&bytes) {
                tracing::warn!(%version, "background download does not match its signature: {e}");
                count(UpdateNote::Failed(UpdateFailure::Signature));
                return;
            }
            // Still the update found, and nobody started installing meanwhile.
            let same = me.found().is_some_and(|f| f.version == version);
            if !same || !matches!(me.status(), UpdateStatus::Available { .. }) {
                return;
            }
            tracing::info!(%version, bytes = bytes.len(), "update downloaded; it installs when the computer is not in use");
            if let Ok(mut r) = me.ready.lock() {
                *r = Some((version, bytes));
            }
            let installing = |s: &UpdateStatus| matches!(s, UpdateStatus::Installing { .. }) || is_downloading(s);
            me.set_if(|s| !installing(s), found_status(&update, true));
        });
        *slot = Some((task, Instant::now()));
    }

    /// A background download that failed is tried again now and then.
    fn keep_prefetching(self: &Arc<Self>) {
        if self.stored().mode() != UpdateMode::Auto || !matches!(self.status(), UpdateStatus::Available { .. }) {
            return;
        }
        let waiting = self
            .prefetch
            .lock()
            .map(|p| p.as_ref().is_some_and(|(t, at)| !t.inner().is_finished() || at.elapsed() < PREFETCH_RETRY))
            .unwrap_or(true);
        if !waiting {
            if let Some(update) = self.found() {
                self.start_prefetch(update);
            }
        }
    }

    /// "Update by itself": install the downloaded update once the computer
    /// has not been used for a while and the app is free.
    fn install_when_quiet(self: &Arc<Self>) {
        if self.stored().mode() != UpdateMode::Auto || !matches!(self.status(), UpdateStatus::Ready { .. }) {
            return;
        }
        if !quiet_enough(kb_winsys::idle_ms(), crate::busy_for_update(&self.app)) {
            return;
        }
        let (Some(update), UpdateStatus::Ready { version, .. }) = (self.found(), self.status()) else { return };
        if update.version != version || !self.stored().may_try(&version, now_ms()) {
            return;
        }
        if !self.begin(self.downloaded(&version)) {
            return;
        }
        let ready = self.ready.lock().ok().and_then(|mut r| r.take()).filter(|(v, _)| *v == version);
        let Some((_, bytes)) = ready else {
            self.set(found_status(&update, false));
            return;
        };
        tracing::info!(%version, "the computer is not in use; installing the update");
        tauri::async_runtime::block_on(self.install_bytes(update, bytes, true));
    }

    /// The status an install of `version` begins with: how much of it is
    /// here already. Not "installing" yet: a write to the keyboard may still
    /// have to end, and until then the user can cancel.
    fn downloaded(&self, version: &str) -> UpdateStatus {
        let ready = self.ready.lock().ok().and_then(|r| r.as_ref().filter(|(v, _)| v == version).map(|(_, b)| b.len()));
        let bytes = ready.map(|n| n as f64);
        UpdateStatus::Downloading { version: version.to_string(), done: bytes.unwrap_or(0.0), total: bytes }
    }

    /// Install the update found (the app closes): at once when it is
    /// downloaded already, otherwise after downloading it.
    pub fn install(self: &Arc<Self>) -> Result<UpdateState, String> {
        if crate::channel::store() {
            return Ok(self.state());
        }
        self.notice_done();
        let Some(update) = self.found() else {
            // Found by an earlier run and not asked about yet in this one:
            // ask first, as part of the download (it can be cancelled).
            let UpdateStatus::Available { version, .. } = self.status() else {
                return if self.busy() { Ok(self.state()) } else { Err("no update to install".into()) };
            };
            if !self.begin(self.downloaded(&version)) {
                return Ok(self.state());
            }
            let me = self.clone();
            let task = tauri::async_runtime::spawn(async move {
                let answer = me.ask().await;
                if let Ok(found) = &answer {
                    me.note_answer(found.as_ref(), true);
                }
                match answer {
                    Ok(Some(update)) => me.download_and_install(update).await,
                    Ok(None) => {
                        tracing::info!("the version found earlier is no longer offered");
                        me.set_if(is_downloading, UpdateStatus::UpToDate);
                    }
                    Err(e) => {
                        tracing::warn!("update look failed: {e}");
                        me.fail(failure(&e));
                    }
                }
            });
            if let Ok(mut t) = self.task.lock() {
                *t = Some(task);
            }
            return Ok(self.state());
        };
        let version = update.version.clone();
        if !self.begin(self.downloaded(&version)) {
            return Ok(self.state());
        }
        let ready = self.ready.lock().ok().and_then(|mut r| r.take()).filter(|(v, _)| *v == update.version);
        if let Some((task, _)) = self.prefetch.lock().ok().and_then(|mut p| p.take()) {
            task.abort();
        }
        let me = self.clone();
        let task = tauri::async_runtime::spawn(async move {
            match ready {
                Some((_, bytes)) => me.install_bytes(update, bytes, false).await,
                None => me.download_and_install(update).await,
            }
        });
        if let Ok(mut t) = self.task.lock() {
            *t = Some(task);
        }
        Ok(self.state())
    }

    /// "Update now" on the notification: install when the token is this
    /// run's and an update is found; otherwise open the update dialog. A
    /// failure shows in the window.
    pub fn install_from_notice(self: &Arc<Self>, token: &str) {
        let found = matches!(self.status(), UpdateStatus::Available { .. } | UpdateStatus::Ready { .. });
        if token != self.token || !found {
            tracing::info!("update address without this run's token; opening the window");
            self.open_dialog();
            return;
        }
        tracing::info!("update chosen on the notification");
        if let Err(e) = self.install() {
            tracing::warn!("update not started: {e}");
            self.open_dialog();
            return;
        }
        // The download runs without a window; a failure needs one.
        let me = self.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(500));
            match me.status() {
                UpdateStatus::Downloading { .. } | UpdateStatus::Installing { .. } => {}
                UpdateStatus::Failed { .. } => {
                    me.open_dialog();
                    break;
                }
                // No longer offered: the window says the app is up to date.
                UpdateStatus::UpToDate => {
                    crate::tray::show_main(&me.app);
                    break;
                }
                _ => break,
            }
        });
    }

    /// The window in front, on the update dialog.
    pub fn open_dialog(&self) {
        crate::tray::show_main(&self.app);
        let _ = self.app.emit(EVENT_UPDATE_OPEN, ());
    }

    /// The download or install under way failed (unless it was cancelled).
    fn fail(&self, reason: UpdateFailure) {
        if self.set_if(is_downloading, UpdateStatus::Failed { reason }) {
            count(UpdateNote::Failed(reason));
        }
    }

    async fn download_and_install(&self, update: Update) {
        let version = update.version.clone();
        tracing::info!(%version, "update download starting");
        // Every way here has begun it; cancelled meanwhile, it ends.
        if !self.set_if(is_downloading, UpdateStatus::Downloading { version: version.clone(), done: 0.0, total: None })
        {
            return;
        }
        let mut done = 0usize;
        let mut sent = Instant::now();
        let bytes = update
            .download(
                |chunk, total| {
                    done += chunk;
                    if sent.elapsed() >= PROGRESS_EVERY {
                        sent = Instant::now();
                        let (done, total) = (done as f64, total.map(|t| t as f64));
                        self.set_if(
                            is_downloading,
                            UpdateStatus::Downloading { version: version.clone(), done, total },
                        );
                    }
                },
                || {},
            )
            .await;
        match bytes {
            Ok(bytes) => self.install_bytes(update, bytes, false).await,
            Err(e) => {
                tracing::warn!(%version, "update download failed: {e}");
                self.fail(failure(&e));
            }
        }
    }

    /// Run the installer: the app closes, and the new version opens the
    /// way this one is now (window shown or not).
    async fn install_bytes(&self, update: Update, bytes: Vec<u8>, by_itself: bool) {
        let version = update.version.clone();
        // Never cut a write to the keyboard short (the installer closes the app).
        let app = self.app.clone();
        let free = tauri::async_runtime::spawn_blocking(move || {
            let since = Instant::now();
            while crate::flash_busy(&app) {
                if since.elapsed() >= crate::device::SCREEN_UPLOAD_TIMEOUT {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
            true
        })
        .await
        .unwrap_or(false);
        if !free {
            tracing::warn!(%version, "a write to the keyboard did not finish; update not installed");
            self.note_not_installed(&version, by_itself);
            self.fail(UpdateFailure::KeyboardBusy);
            return;
        }
        if !self.set_if(is_downloading, UpdateStatus::Installing { version: version.clone() }) {
            tracing::info!(%version, "cancelled; update not installed");
            return;
        }
        let hidden = !self.app.get_webview_window("main").is_some_and(|w| w.is_visible().unwrap_or(false));
        let note = RestartNote { version: version.clone(), hidden, by_itself, at_ms: now_ms() };
        self.change(|s| s.restart = Some(note));
        tracing::info!(%version, bytes = bytes.len(), hidden, by_itself, "installing the update");
        if let Err(e) = update.install(bytes) {
            tracing::warn!(%version, "update not installed: {e}");
            self.change(|s| s.restart = None);
            self.note_not_installed(&version, by_itself);
            count(UpdateNote::Failed(failure(&e)));
            self.set(UpdateStatus::Failed { reason: failure(&e) });
        }
    }

    /// An install failed: one "update by itself" began isn't tried again
    /// for a while.
    fn note_not_installed(&self, version: &str, by_itself: bool) {
        if by_itself {
            self.change(|s| s.not_installed = Some(NotInstalled { version: version.to_string(), at_ms: now_ms() }));
        }
    }

    /// Stop the download; the update stays available.
    pub fn cancel(&self) -> UpdateState {
        if matches!(self.status(), UpdateStatus::Downloading { .. }) {
            if let Some(task) = self.task.lock().ok().and_then(|mut t| t.take()) {
                task.abort();
            }
            tracing::info!("update download cancelled");
            self.set_if(is_downloading, self.known().unwrap_or(UpdateStatus::Idle));
        }
        self.state()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_bucket_is_one_of_a_hundred() {
        for _ in 0..200 {
            assert!(new_bucket() < 100);
        }
        let old: Stored = serde_json::from_str(r#"{"autoCheck":true}"#).unwrap();
        assert_eq!(old.bucket, None, "a file from before gets one at the next start");
    }

    use super::*;

    fn with(mode: Option<UpdateMode>, auto_check: bool, last: Option<f64>) -> Stored {
        Stored { mode, auto_check, last_check_ms: last, ..Stored::default() }
    }

    #[test]
    fn looks_once_a_day_unless_off() {
        let day = DAY_MS;
        assert!(due(&with(None, true, None), 0.0));
        let today = with(Some(UpdateMode::Notify), true, Some(10.0 * day));
        assert!(!due(&today, 10.5 * day));
        assert!(due(&today, 11.0 * day));
        // The clock went back: look again rather than wait for days.
        assert!(due(&today, 9.0 * day));
        assert!(due(&with(Some(UpdateMode::Auto), true, None), 0.0));
        assert!(!due(&with(Some(UpdateMode::Off), false, None), 0.0));
    }

    #[test]
    fn a_version_found_stays_known_until_it_runs() {
        let s = Stored { waiting: Some("1.4.3".into()), ..Stored::default() };
        assert_eq!(s.waiting("1.4.2"), Some("1.4.3"));
        assert_eq!(s.waiting("1.4.3"), None, "installed");
        assert_eq!(s.waiting("1.5.0"), None);
        // Through the file, and from a file of before.
        let read: Stored = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(read, s);
        let old: Stored = serde_json::from_str(r#"{"mode":"notify","notified":"1.4.2"}"#).unwrap();
        assert_eq!((old.waiting, old.notified_ms, old.reminded), (None, None, false));
    }

    #[test]
    fn a_normal_version_never_waits_for_a_test_version() {
        let s = Stored { waiting: Some("1.5.0-rc.2".into()), ..Stored::default() };
        assert_eq!(s.waiting("1.4.3"), None);
        assert_eq!(s.waiting("1.5.0-rc.1"), Some("1.5.0-rc.2"));
    }

    #[test]
    fn what_shows_before_this_run_has_asked() {
        let found = Stored { waiting: Some("1.4.3".into()), ..Stored::default() };
        assert_eq!(start_status(&found, "1.4.2", true), available("1.4.3"));
        assert_eq!(start_status(&found, "1.4.3", true), UpdateStatus::Idle, "just updated");
        assert_eq!(start_status(&found, "1.4.2", false), UpdateStatus::Idle, "the Store copy, the simulator");
        let off = Stored { mode: Some(UpdateMode::Off), ..found };
        assert_eq!(start_status(&off, "1.4.2", true), UpdateStatus::Idle);
        assert_eq!(start_status(&Stored::default(), "1.4.2", true), UpdateStatus::Idle);
    }

    #[test]
    fn the_dialog_opens_at_start_only_with_an_update_to_show() {
        let there = available("1.4.3");
        assert!(asked(&["x.exe", "keymotion://update"], &there));
        assert!(asked(&["x.exe", "keymotion://update/install?t=0"], &there));
        assert!(!asked(&["x.exe"], &there) && !asked(&["x.exe", "keymotion://inbox"], &there));
        assert!(!asked(&["x.exe", "keymotion://inbox/update"], &there));
        // The new version starts with the old one's arguments.
        assert!(!asked(&["x.exe", "keymotion://update"], &UpdateStatus::Idle));
    }

    #[test]
    fn when_the_worker_asks() {
        let now = 100.0 * DAY_MS;
        let today = with(Some(UpdateMode::Notify), true, Some(now - 60_000.0));
        assert!(!wants_look(&today, now, false, None));
        assert!(wants_look(&today, now, true, None), "a version of an earlier run, or one a message told of");
        let secs = Duration::from_secs;
        assert!(!wants_look(&today, now, true, Some((1, secs(60)))));
        assert!(wants_look(&today, now, true, Some((1, secs(120)))));
        let off = with(Some(UpdateMode::Off), false, None);
        assert!(!wants_look(&off, now, true, None));
    }

    #[test]
    fn told_once_and_once_more_after_three_days() {
        let mut s = Stored::default();
        let t = 100.0 * DAY_MS;
        assert!(s.tells("1.4.3", t));
        s.told("1.4.3", t);
        assert!(!s.tells("1.4.3", t + 2.9 * DAY_MS));
        assert!(s.tells("1.4.3", t + 3.0 * DAY_MS));
        s.told("1.4.3", t + 3.0 * DAY_MS);
        assert!(!s.tells("1.4.3", t + 30.0 * DAY_MS), "reminded once only");
        // The next version starts over.
        assert!(s.tells("1.4.4", t + 30.0 * DAY_MS));
        s.told("1.4.4", t + 30.0 * DAY_MS);
        assert!(!s.reminded && !s.tells("1.4.4", t + 31.0 * DAY_MS));
        // "Later", or a look by hand, moves the reminder and doesn't use it.
        s.knows("1.4.4", t + 32.0 * DAY_MS);
        assert!(!s.tells("1.4.4", t + 34.0 * DAY_MS));
        assert!(s.tells("1.4.4", t + 35.0 * DAY_MS));
        // Never notified, only said "Later": the reminder is the one there is.
        let mut later = Stored::default();
        later.knows("1.4.4", t);
        assert!(later.tells("1.4.4", t + 3.0 * DAY_MS));
        later.told("1.4.4", t + 3.0 * DAY_MS);
        assert!(!later.tells("1.4.4", t + 9.0 * DAY_MS));
        // Told by a version that didn't note when: no reminder out of the blue.
        let old = Stored { notified: Some("1.4.3".into()), ..Stored::default() };
        assert!(!old.tells("1.4.3", t));
    }

    #[test]
    fn at_sign_in_a_version_is_asked_about_and_told_as_by_the_app() {
        let reply = |status, body: &str| crate::usage::client::Reply { status, body: body.into() };
        assert_eq!(offered_in(&reply(200, r#"{"version":"99.0.0","notes":"x"}"#)), Ok(Some("99.0.0".into())));
        assert_eq!(offered_in(&reply(200, &format!(r#"{{"version":"{CURRENT}"}}"#))), Ok(None), "the same");
        assert_eq!(offered_in(&reply(200, r#"{"version":"99.0.0-beta.1"}"#)), Ok(None), "a test version");
        assert_eq!(offered_in(&reply(204, "")), Ok(None));
        assert!(offered_in(&reply(502, "")).is_err() && offered_in(&reply(200, "<html>")).is_err());

        let dir = std::env::temp_dir().join(format!("km-updates-sign-in-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let open = || AtSignIn::open(Some(dir.clone()));
        let mut u = open();
        assert!(u.asks(now_ms()) && !u.just_installed(), "never asked");
        assert_eq!(u.answered(Some("99.0.0".into())).as_deref(), Some("99.0.0"));
        // Not shown (a full-screen program): told at the next look.
        let mut u = open();
        assert!(u.asks(now_ms()), "a version is known: asked again, whatever the day");
        assert_eq!(u.stored.waiting.as_deref(), Some("99.0.0"), "the app finds it at its start");
        assert!(u.answered(Some("99.0.0".into())).is_some());
        u.told();
        let mut u = open();
        assert_eq!(u.answered(Some("99.0.0".into())), None, "told once, again after three days");
        // Withdrawn: forgotten, and not asked about again today.
        assert_eq!(u.answered(None), None);
        assert!(!open().asks(now_ms()));
        // Only with "Let me know".
        for mode in [UpdateMode::Off, UpdateMode::Auto] {
            let u = AtSignIn { dir: None, stored: with(Some(mode), true, None), tells: None };
            assert!(!u.asks(now_ms()), "{mode:?}");
        }
        // Just installed: the app comes back as it was.
        let restart = RestartNote { version: CURRENT.into(), hidden: true, by_itself: true, at_ms: now_ms() };
        let stored = Stored { restart: Some(restart), ..Stored::default() };
        assert!(AtSignIn { dir: None, stored, tells: None }.just_installed());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_look_is_tried_again_ever_more_rarely() {
        let minutes: Vec<u64> = (1..=9).map(|n| retry_after(n).as_secs() / 60).collect();
        assert_eq!(minutes, [2, 4, 8, 16, 32, 64, 128, 240, 240]);
        assert_eq!(retry_after(u32::MAX), RETRY_AT_MOST);
    }

    #[test]
    fn the_older_switch_becomes_the_choice() {
        assert_eq!(serde_json::from_str::<Stored>("{}").unwrap(), Stored::default());
        assert_eq!(Stored::default().mode(), UpdateMode::Notify);
        let older: Stored = serde_json::from_str(r#"{"autoCheck": false, "lastCheckMs": 5}"#).unwrap();
        assert_eq!(older.mode(), UpdateMode::Off);
        let older: Stored = serde_json::from_str(r#"{"autoCheck": true}"#).unwrap();
        assert_eq!(older.mode(), UpdateMode::Notify);
        // The choice wins over the switch once there is one.
        assert_eq!(with(Some(UpdateMode::Auto), true, None).mode(), UpdateMode::Auto);
        let saved = serde_json::to_string(&with(Some(UpdateMode::Off), false, None)).unwrap();
        assert!(saved.contains(r#""mode":"off""#) && saved.contains(r#""autoCheck":false"#), "{saved}");
    }

    #[test]
    fn only_a_fresh_note_about_this_version_counts() {
        let note = |version: &str, at_ms: f64| {
            Some(RestartNote { version: version.into(), hidden: true, by_itself: true, at_ms })
        };
        let now = 100.0 * 60_000.0;
        assert!(fresh_note(note("1.1.0", now - 30_000.0), "1.1.0", now).is_some());
        // The install failed and an old note lingers, or another version runs.
        assert!(fresh_note(note("1.1.0", now - 11.0 * 60_000.0), "1.1.0", now).is_none());
        assert!(fresh_note(note("1.1.0", now - 30_000.0), "1.0.0", now).is_none());
        assert!(fresh_note(note("1.1.0", now + 60_000.0), "1.1.0", now).is_none());
        assert!(fresh_note(None, "1.1.0", now).is_none());
    }

    #[test]
    fn a_newer_version_than_the_last_run_says_it_was_installed() {
        assert!(newer("1.1.0", "1.0.0"));
        assert!(newer("1.0.0", "1.0.0-rc.2"));
        assert!(!newer("1.0.0", "1.0.0"));
        // Going back (a test version, an older copy) says nothing.
        assert!(!newer("1.0.0", "1.1.0"));
        assert!(!newer("1.0.0", "not a version"));
    }

    #[test]
    fn installs_by_itself_only_when_the_computer_is_quiet() {
        assert!(quiet_enough(Some(IDLE_BEFORE_INSTALL_MS), false));
        assert!(!quiet_enough(Some(IDLE_BEFORE_INSTALL_MS - 1), false));
        // A write to the keyboard, the focus timer or unsaved changes.
        assert!(!quiet_enough(Some(IDLE_BEFORE_INSTALL_MS * 6), true));
        assert!(!quiet_enough(None, false));
    }

    #[test]
    fn notification_addresses() {
        assert_eq!(link(&["--hidden"]), None);
        assert_eq!(link(&["C:\\x\\keymotion.exe", "keymotion://update"]), Some(Link::Update));
        assert_eq!(link(&["keymotion://update/"]), Some(Link::Update));
        assert_eq!(link(&["KEYMOTION://Update/Install?t=00ab"]), Some(Link::Install { token: "00ab".into() }));
        assert_eq!(link(&["keymotion://update/install"]), Some(Link::Install { token: String::new() }));
        assert_eq!(link(&["keymotion://open"]), Some(Link::Open));
        assert_eq!(link(&["C:\\x\\keymotion.exe", "keymotion://inbox"]), Some(Link::Inbox { id: None }));
        assert_eq!(link(&["x.exe", ADDRESS_KEYMAP]), Some(Link::Keymap));
        assert_eq!(Link::Keymap.address().as_deref(), Some(ADDRESS_KEYMAP), "another copy opens it there too");
        assert_eq!(link(&["KEYMOTION://Inbox/"]), Some(Link::Inbox { id: None }));
        assert_eq!(link(&["C:\\x\\keymotion.exe", "keymotion://background"]), Some(Link::Background));
        assert_eq!(link(&["KEYMOTION://Background/"]), Some(Link::Background));
        assert_eq!(link(&["--background"]), None);
        // Anything else of ours only opens the window; other schemes are not ours.
        assert_eq!(link(&["keymotion:whatever/../x"]), Some(Link::Open));
        assert_eq!(link(&["https://example.com/keymotion://update"]), None);
        assert_eq!(link(&["C:\\Users\\a\\file.txt"]), None);
    }

    #[test]
    fn an_address_of_a_message_carries_a_plain_id_and_nothing_else() {
        let id = |a: &str| match link(&[a]) {
            Some(Link::Inbox { id }) => id,
            other => panic!("{a}: {other:?}"),
        };
        assert_eq!(id("keymotion://inbox/2026-12-15-tip").as_deref(), Some("2026-12-15-tip"));
        assert_eq!(id("KEYMOTION://Inbox/reply:3:1797210000000/").as_deref(), Some("reply:3:1797210000000"));
        assert_eq!(id("keymotion://inbox/reply%3A3%3a20261214T020000Z").as_deref(), Some("reply:3:20261214T020000Z"));
        assert_eq!(id("keymotion://inbox/a?do=update").as_deref(), Some("a"), "a query is not looked at");
        // "Turn off these notifications" on an announcement's notification.
        let address = "keymotion://inbox/2026-12-15-tip/quiet/news-1797724800000";
        let quiet = link(&["x.exe", &format!("{address}/")]);
        assert_eq!(quiet, Some(Link::NewsOff { id: "2026-12-15-tip".into(), tag: "news-1797724800000".into() }));
        assert_eq!(quiet.and_then(|l| l.address()).as_deref(), Some(address));
        assert_eq!(link(&["x.exe", "keymotion://inbox/a/quiet"]), Some(Link::Inbox { id: None }), "without its tag");
        assert_eq!(link(&["x.exe", "keymotion://inbox/quiet"]), Some(Link::Inbox { id: Some("quiet".into()) }));
        // Anything else is the inbox itself.
        for odd in [
            "/",
            "/a b",
            "/a/b",
            "/..%2Fx",
            "/<script>",
            "/a\"--hidden",
            "/ç",
            format!("/{}", "a".repeat(121)).as_str(),
        ] {
            assert_eq!(id(&format!("keymotion://inbox{odd}")), None, "{odd}");
        }
        // Handed to another copy, an address is written anew.
        let again = |a: &str| link(&[a]).unwrap().address();
        assert_eq!(again("KEYMOTION://Inbox/a-1/?x=y").as_deref(), Some("keymotion://inbox/a-1"));
        assert_eq!(again("keymotion://inbox/a b").as_deref(), Some("keymotion://inbox"));
        assert_eq!(again("keymotion://update/install?t=00ab").as_deref(), Some("keymotion://update"));
        assert_eq!(
            (again("keymotion://open"), again("keymotion://background"), again("keymotion:x y")),
            (None, None, None)
        );
    }

    #[test]
    fn a_version_that_did_not_install_by_itself_is_left_alone_for_a_day() {
        let t = 100.0 * DAY_MS;
        let mut s = Stored::default();
        assert!(s.may_try("1.4.4", t));
        s.not_installed = Some(NotInstalled { version: "1.4.4".into(), at_ms: t });
        assert!(!s.may_try("1.4.4", t) && !s.may_try("1.4.4", t + 0.9 * DAY_MS));
        assert!(s.may_try("1.4.4", t + DAY_MS));
        assert!(s.may_try("1.4.5", t), "the next version is another matter");
        assert!(s.may_try("1.4.4", t - DAY_MS), "the clock went back");
        // The installer ran, and the old version runs again.
        let note =
            |version: &str, by_itself| Some(RestartNote { version: version.into(), hidden: true, by_itself, at_ms: t });
        let s = Stored { restart: note("1.4.4", true), ..Stored::default() };
        assert_eq!(s.install_failed("1.4.3"), Some(NotInstalled { version: "1.4.4".into(), at_ms: t }));
        assert_eq!(s.install_failed("1.4.4"), None, "it did install");
        let by_hand = Stored { restart: note("1.4.4", false), ..Stored::default() };
        assert_eq!(by_hand.install_failed("1.4.3"), None, "by hand may be tried again at once");
        assert_eq!(Stored::default().install_failed("1.4.3"), None);
    }

    #[test]
    fn a_failure_stays_on_screen_from_the_time_it_happened() {
        let failed = || UpdateStatus::Failed { reason: UpdateFailure::Offline };
        let start = Instant::now();
        let after = |s: u64| start + Duration::from_secs(s);
        let mut shown = Shown { status: failed(), since: start };
        assert!(!shown.failure_over(after(299)) && shown.failure_over(after(300)));
        // The same failure again, shortly before: its own five minutes.
        shown.set(failed(), after(290));
        assert!(!shown.failure_over(after(310)) && shown.failure_over(after(590)));
        shown.set(available("1.4.4"), after(600));
        assert!(!shown.failure_over(after(6000)), "not a failure");
    }

    #[test]
    fn the_file_reads_in_1_4_2_and_back() {
        /// `Stored` of 1.4.2.
        #[derive(Debug, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase", default)]
        struct Old {
            mode: Option<UpdateMode>,
            auto_check: bool,
            last_check_ms: Option<f64>,
            notified: Option<String>,
            last_run: Option<String>,
            restart: Option<RestartNote>,
            bucket: Option<u8>,
        }
        impl Default for Old {
            fn default() -> Self {
                let (mode, notified, last_run) = (None, None, None);
                Old { mode, auto_check: true, last_check_ms: None, notified, last_run, restart: None, bucket: None }
            }
        }
        let new = Stored {
            mode: Some(UpdateMode::Auto),
            last_check_ms: Some(5.0),
            waiting: Some("1.4.4".into()),
            notified: Some("1.4.4".into()),
            notified_ms: Some(6.0),
            reminded: true,
            last_run: Some("1.4.3".into()),
            not_installed: Some(NotInstalled { version: "1.4.4".into(), at_ms: 7.0 }),
            bucket: Some(42),
            ..Stored::default()
        };
        let old: Old = serde_json::from_str(&serde_json::to_string(&new).unwrap()).unwrap();
        assert_eq!((old.mode, old.bucket, old.notified.as_deref()), (Some(UpdateMode::Auto), Some(42), Some("1.4.4")));
        let back: Stored = serde_json::from_str(&serde_json::to_string(&old).unwrap()).unwrap();
        assert_eq!((back.mode(), back.bucket, back.last_run.as_deref()), (UpdateMode::Auto, Some(42), Some("1.4.3")));
        // Told by 1.4.2: told, and no reminder out of the blue.
        assert!(back.waiting.is_none() && back.not_installed.is_none() && !back.tells("1.4.4", 100.0 * DAY_MS));
    }

    #[test]
    fn a_test_version_takes_the_highest_published_manifest() {
        let list = r#"[
            {"tag_name": "v0.2.0", "draft": true, "assets": [{"name": "latest.json", "browser_download_url": "https://x/draft/latest.json"}]},
            {"tag_name": "v0.1.0-rc.1", "draft": false, "assets": [
                {"name": "Keymotion_0.1.0-rc.1_x64-setup.exe", "browser_download_url": "https://x/rc1/setup.exe"},
                {"name": "latest.json", "browser_download_url": "https://x/rc1/latest.json"}
            ]},
            {"tag_name": "v0.1.0-rc.3", "draft": false, "assets": [{"name": "Keymotion_0.1.0-rc.3_x64-setup.exe", "browser_download_url": "https://x/rc3/setup.exe"}]},
            {"tag_name": "v0.1.0-rc.2", "draft": false, "assets": [{"name": "latest.json", "browser_download_url": "https://x/rc2/latest.json"}]},
            {"tag_name": "nightly", "draft": false, "assets": [{"name": "latest.json", "browser_download_url": "https://x/nightly/latest.json"}]}
        ]"#;
        // Listed after rc.1 but higher; rc.3 has no manifest; drafts and tags
        // that are not versions do not count.
        assert_eq!(newest_manifest(list).as_deref(), Some("https://x/rc2/latest.json"));
        assert_eq!(newest_manifest("[]"), None);
        assert_eq!(newest_manifest("not json"), None);
    }
}
