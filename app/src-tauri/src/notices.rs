//! The one gate every Windows notification about news goes through: the
//! inbox's messages (messages/), a new version and an update just installed
//! (updates.rs), and "this version is no longer supported" (remote.rs).
//! Notifications about what the user does right now (the focus timer, a
//! reminder, the battery, "still running") don't: they are of that moment.
//!
//! What waits is asked of its owner each time ([`Inbox::to_tell`],
//! [`Updates::to_tell`]); this decides when it is shown, and tells the owner
//! once it was. The rules ([`decide`]):
//!
//! * Keymotion's window is in front: no notification, the card or the strip
//!   says it there. The news isn't spent.
//! * Nobody would see it, or now is a bad moment (a full-screen program, a
//!   presentation, a game session, a locked screen, nobody at the computer
//!   for [`AWAY_AFTER`]): it waits. After [`HOLD_AT_MOST_MS`] it goes to the
//!   notification centre without appearing on screen.
//! * What arrives together is one notification ("2 new replies").
//! * News that isn't meant for this person (a new version) is at most one
//!   notification a day; "no longer supported" once a day while it holds,
//!   and it takes the new version's place that day.
//! * What was read in Keymotion leaves the notification centre too.
//!
//! Announcements, surveys and invitations sent to everyone are not told as
//! notifications (messages/mod.rs `notice_kind`).

use crate::dto::TrayTexts;
use crate::messages::texts::{text, Text};
use crate::messages::{self, Inbox, Telling};
use crate::notify::{self, Notice};
use crate::settings;
use crate::updates::{Link, Updates};
use crate::usage::tally::NoticeNote;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

/// `notices.json`: when the once-a-day ones were shown last.
const FILE: &str = "notices.json";
const VERSION: u32 = 1;
const DAY_MS: f64 = 24.0 * 3_600_000.0;
/// What arrives within this long of each other is told together.
const SETTLE_MS: f64 = 10_000.0;
/// News waits this long at most for someone to be there.
const HOLD_AT_MOST_MS: f64 = DAY_MS;
/// Without mouse or keyboard input for this long, nobody is there.
const AWAY_AFTER: Duration = Duration::from_secs(5 * 60);
/// While something waits, it is looked at this often.
const LOOK_AGAIN: Duration = Duration::from_secs(10);
/// Else this often ([`nudge`] comes sooner).
const LOOK_IDLE: Duration = Duration::from_secs(600);
/// A notification Windows didn't take is tried again after this long.
const TRY_AGAIN: Duration = Duration::from_secs(3600);
/// The words that come from the UI are waited for this long at most.
const TEXTS_WAIT: Duration = Duration::from_secs(90);
/// The notifications about versions replace each other.
pub const TAG_UPDATE: &str = "update";

/// What a notification is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// This version is no longer supported.
    Required,
    /// An important notice.
    Alert,
    Reply,
    /// A question to this person.
    Question,
    /// A keyboard they asked about is supported now.
    Support,
    /// A new version is ready.
    Update,
    /// The new version runs.
    Updated,
}

/// What a notification that tells several messages is about, for usage data.
pub const SEVERAL: &str = "several";

impl Kind {
    #[cfg(test)]
    pub const ALL: [Kind; 7] =
        [Kind::Required, Kind::Alert, Kind::Reply, Kind::Question, Kind::Support, Kind::Update, Kind::Updated];

    /// Its name in usage data (the Worker's `NOTICE_KINDS`).
    pub fn name(self) -> &'static str {
        match self {
            Kind::Required => "required",
            Kind::Alert => "alert",
            Kind::Reply => "reply",
            Kind::Question => "question",
            Kind::Support => "support",
            Kind::Update => "update",
            Kind::Updated => "updated",
        }
    }

    /// Not meant for this person alone: at most one a day, all of them
    /// together (announcements would be here too).
    fn daily(self) -> bool {
        self == Kind::Update
    }
}

/// What the person would see now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Scene {
    /// Keymotion's window is in front.
    in_front: bool,
    /// Nobody there, or not to be disturbed ([`away`]).
    away: bool,
}

/// Whether a notification would go unseen or disturb: `welcome`, Windows'
/// own word (kb_winsys::notices_welcome); `playing`, a game session runs;
/// `idle_ms`, since the last input; `blocked`, notifications are turned off
/// in Windows.
fn away(welcome: bool, playing: bool, idle_ms: Option<u64>, blocked: bool) -> bool {
    !welcome || playing || blocked || idle_ms.is_some_and(|ms| ms >= AWAY_AFTER.as_millis() as u64)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Decision {
    Wait,
    Show,
    /// Into the notification centre, without appearing on screen.
    Quiet,
}

/// Whether to show news of `kind` now: the first of it waits since
/// `since_ms`, the last came at `newest_ms`.
fn decide(kind: Kind, since_ms: f64, newest_ms: f64, scene: Scene, now_ms: f64) -> Decision {
    // Nothing in the window says that an update was installed.
    if scene.in_front && kind != Kind::Updated {
        return Decision::Wait;
    }
    if (0.0..SETTLE_MS).contains(&(now_ms - newest_ms)) {
        return Decision::Wait;
    }
    if !scene.away {
        Decision::Show
    } else if now_ms - since_ms >= HOLD_AT_MOST_MS {
        Decision::Quiet
    } else {
        Decision::Wait
    }
}

/// When the once-a-day ones were shown last. A file of its own: an older
/// version leaves it alone.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Past {
    news_ms: Option<f64>,
    required_ms: Option<f64>,
}

impl Past {
    /// Whether today's share leaves room for `kind`.
    fn allows(&self, kind: Kind, now_ms: f64) -> bool {
        // A time ahead of the clock (it was set back) doesn't count.
        let today = |t: Option<f64>| t.is_some_and(|t| (0.0..DAY_MS).contains(&(now_ms - t)));
        match kind {
            Kind::Required => !today(self.required_ms),
            k if k.daily() => !today(self.news_ms) && !today(self.required_ms),
            _ => true,
        }
    }

    /// `kind` was shown now. Whether that is to be kept.
    fn note(&mut self, kind: Kind, now_ms: f64) -> bool {
        match kind {
            Kind::Required => self.required_ms = Some(now_ms),
            k if k.daily() => self.news_ms = Some(now_ms),
            _ => return false,
        }
        true
    }
}

/// One notification's title and line for `messages` (not empty, newest
/// first): the message itself, or how many came and the one that matters
/// most (an important notice, else the newest).
fn words(lang: &str, messages: &[Telling]) -> (String, String) {
    if let [only] = messages {
        return (only.title.to_string(), only.line.clone());
    }
    let replies = messages.iter().all(|m| m.kind == Kind::Reply);
    let title = text(lang, if replies { Text::NoticeReplies } else { Text::NoticeMessages });
    let first = messages.iter().find(|m| m.kind == Kind::Alert).or(messages.first());
    (title.replace("{n}", &messages.len().to_string()), first.map(|m| m.line.clone()).unwrap_or_default())
}

/// The address a notification for `messages` opens: the message, or the
/// inbox for several.
fn address(messages: &[Telling]) -> String {
    match messages {
        [only] => messages::address(Some(&only.id)),
        _ => messages::address(None),
    }
}

/// `address`, but not with the keyboard simulator: `keymotion:` belongs to
/// the installed copy, which drives a real keyboard.
fn own(address: &str) -> Option<&str> {
    (!crate::simulated()).then_some(address)
}

/// An update just installed, to tell about.
#[derive(Debug, Clone, PartialEq)]
struct Installed {
    version: String,
    by_itself: bool,
    at_ms: f64,
}

/// One thing that waits.
enum Waiting {
    Messages(Vec<Telling>),
    Updated(Installed),
    /// The lowest version still supported.
    Required(String),
    /// The new version.
    Update(String),
}

/// What the worker remembers between looks.
struct Run {
    started: Instant,
    /// The same as ms: what waits from an earlier run counts as come now. The
    /// window may be opening, and then it says it.
    started_ms: f64,
    /// Windows refused a notification then.
    refused: Option<Instant>,
    /// Since when the version news waits (ms).
    since: HashMap<Kind, f64>,
}

/// The gate (managed by Tauri).
pub struct Notices {
    app: AppHandle,
    dir: Option<PathBuf>,
    past: Mutex<Past>,
    installed: Mutex<Option<Installed>>,
    /// Tags to take back from the notification centre.
    done: Mutex<Vec<String>>,
    wake: Sender<()>,
}

/// Something may have come, or been read: look now.
pub fn nudge(app: &AppHandle) {
    if let Some(n) = app.try_state::<Arc<Notices>>() {
        let _ = n.wake.send(());
    }
}

/// Windows opened `link`: count the click, if a notification of ours told
/// what it opens (while usage data is on).
pub fn clicked(app: &AppHandle, link: &Link) {
    let about = match link {
        Link::Inbox { id } => app.try_state::<Arc<Inbox>>().and_then(|i| i.told_as(id.as_deref(), crate::now_ms())),
        Link::Update | Link::Install { .. } if crate::remote::update_needed(env!("CARGO_PKG_VERSION")).is_some() => {
            Some(Kind::Required.name())
        }
        Link::Update | Link::Install { .. } => {
            app.try_state::<Arc<Updates>>().filter(|u| u.install_address().is_some()).map(|_| Kind::Update.name())
        }
        Link::Open | Link::Background => None,
    };
    if let Some(about) = about {
        crate::usage::record(|t| t.note_notice(NoticeNote::Clicked(about)));
    }
}

impl Notices {
    pub fn spawn(app: AppHandle, dir: Option<PathBuf>) -> Arc<Self> {
        let past = dir.as_deref().and_then(|d| settings::load(d, FILE, VERSION)).unwrap_or_default();
        let (wake, woken) = std::sync::mpsc::channel();
        let me = Arc::new(Self {
            app,
            dir,
            past: Mutex::new(past),
            installed: Mutex::new(None),
            done: Mutex::new(Vec::new()),
            wake,
        });
        let worker = me.clone();
        let spawned = std::thread::Builder::new().name("notices".into()).spawn(move || worker.run(&woken));
        if let Err(e) = spawned {
            tracing::warn!("no notifications: {e}");
        }
        me
    }

    /// The new version runs: tell it. An older notification that offered it
    /// is of no use any more.
    pub fn updated(&self, version: &str, by_itself: bool) {
        if let Ok(mut i) = self.installed.lock() {
            *i = Some(Installed { version: version.to_string(), by_itself, at_ms: crate::now_ms() });
        }
        self.done(TAG_UPDATE);
    }

    /// What the notification `tag` told is known or over: it leaves the
    /// notification centre.
    pub fn done(&self, tag: &str) {
        if let Ok(mut d) = self.done.lock() {
            d.push(tag.to_string());
        }
        let _ = self.wake.send(());
    }

    fn run(&self, woken: &Receiver<()>) {
        let mut run =
            Run { started: Instant::now(), started_ms: crate::now_ms(), refused: None, since: HashMap::new() };
        loop {
            self.take_back();
            let pause = if self.look(&mut run) { LOOK_AGAIN } else { LOOK_IDLE };
            match woken.recv_timeout(pause) {
                Ok(()) => while woken.try_recv().is_ok() {},
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn app_id(&self) -> String {
        notify::app_id(&self.app.config().identifier)
    }

    /// Notifications whose news was read leave the notification centre.
    fn take_back(&self) {
        let mut tags = self.done.lock().map(|mut d| std::mem::take(&mut *d)).unwrap_or_default();
        if let Some(inbox) = self.app.try_state::<Arc<Inbox>>() {
            tags.extend(inbox.notices_done());
        }
        for tag in tags {
            if let Err(e) = notify::remove(&self.app_id(), &tag) {
                tracing::debug!(%tag, "notification not taken back: {e}");
            }
        }
    }

    /// Everything that waits, the most personal first.
    fn waiting(&self, now_ms: f64) -> Vec<Waiting> {
        let mut out = Vec::new();
        let inbox = self.app.try_state::<Arc<Inbox>>();
        if let Some(inbox) = &inbox {
            let messages = inbox.to_tell(now_ms);
            if !messages.is_empty() {
                out.push(Waiting::Messages(messages));
            }
        }
        if let Some(i) = self.installed.lock().ok().and_then(|i| i.clone()) {
            out.push(Waiting::Updated(i));
        }
        // "Windows notification: for replies and important notices", off:
        // this one is an important notice too. The window's card stays.
        if inbox.is_some_and(|i| i.notices().0) {
            out.extend(crate::remote::update_needed(env!("CARGO_PKG_VERSION")).map(Waiting::Required));
        }
        out.extend(self.app.try_state::<Arc<Updates>>().and_then(|u| u.to_tell()).map(Waiting::Update));
        out
    }

    /// Show what is due. Whether something still waits.
    fn look(&self, run: &mut Run) -> bool {
        if run.refused.is_some_and(|at| at.elapsed() < TRY_AGAIN) {
            return false;
        }
        let now = crate::now_ms();
        let waiting = self.waiting(now);
        let kind_of = |w: &Waiting| match w {
            Waiting::Messages(m) => m[0].kind,
            Waiting::Updated(_) => Kind::Updated,
            Waiting::Required(_) => Kind::Required,
            Waiting::Update(_) => Kind::Update,
        };
        run.since.retain(|k, _| waiting.iter().any(|w| kind_of(w) == *k));
        if waiting.is_empty() {
            return false;
        }
        let scene = self.scene();
        let mut waits = false;
        for w in waiting {
            let kind = kind_of(&w);
            if !self.past().allows(kind, now) {
                continue;
            }
            waits = true;
            let (since, newest) = match &w {
                Waiting::Messages(m) => {
                    m.iter().fold((f64::MAX, f64::MIN), |(a, b), t| (a.min(t.since_ms), b.max(t.since_ms)))
                }
                Waiting::Updated(i) => (i.at_ms, i.at_ms),
                Waiting::Required(_) | Waiting::Update(_) => {
                    let since = *run.since.entry(kind).or_insert(now);
                    (since, since)
                }
            };
            let quiet = match decide(kind, since, newest.max(run.started_ms), scene, now) {
                Decision::Wait => continue,
                Decision::Show => false,
                Decision::Quiet => true,
            };
            match self.show(&w, quiet, now, run.started) {
                None => {}
                Some(Ok(())) => {
                    tracing::info!(?kind, quiet, "notification shown");
                    let about = match &w {
                        Waiting::Messages(m) if m.len() > 1 => SEVERAL,
                        _ => kind.name(),
                    };
                    let note = if quiet { NoticeNote::Quiet(about) } else { NoticeNote::Shown(about) };
                    crate::usage::record(|t| t.note_notice(note));
                    self.note(kind, now);
                }
                Some(Err(e)) => {
                    tracing::warn!(?kind, "notification not shown: {e}");
                    run.refused = Some(Instant::now());
                    return false;
                }
            }
        }
        waits
    }

    fn scene(&self) -> Scene {
        let in_front = self
            .app
            .get_webview_window("main")
            .is_some_and(|w| w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false));
        let away = away(
            kb_winsys::notices_welcome(),
            crate::playing(&self.app),
            kb_winsys::idle_ms(),
            notify::blocked(&self.app_id()),
        );
        Scene { in_front, away }
    }

    fn past(&self) -> Past {
        self.past.lock().map(|p| *p).unwrap_or_default()
    }

    fn note(&self, kind: Kind, now_ms: f64) {
        let Ok(mut past) = self.past.lock() else { return };
        if past.note(kind, now_ms) {
            if let Some(Err(e)) = self.dir.as_deref().map(|d| settings::save(d, FILE, VERSION, *past)) {
                tracing::warn!("{FILE} not saved: {e}");
            }
        }
    }

    /// The UI's words, once it has sent them (a start with Windows loads
    /// the page in the hidden window); English if it hasn't for
    /// [`TEXTS_WAIT`].
    fn texts(&self, started: Instant) -> Option<TrayTexts> {
        let late = started.elapsed() >= TEXTS_WAIT;
        match self.app.try_state::<Arc<crate::tray::Background>>() {
            Some(bg) if late || bg.texts_received() => Some(bg.texts()),
            None if late => Some(TrayTexts::default()),
            _ => None,
        }
    }

    /// Show it, and tell its owner. `None`: its words aren't there yet.
    fn show(&self, w: &Waiting, quiet: bool, now_ms: f64, started: Instant) -> Option<Result<(), String>> {
        let app_id = self.app_id();
        let updates = self.app.try_state::<Arc<Updates>>();
        if let Waiting::Messages(m) = w {
            let inbox = self.app.try_state::<Arc<Inbox>>()?;
            let (title, body) = words(&inbox.notices().1, m);
            let (open, tag) = (address(m), format!("inbox-{now_ms}"));
            let notice =
                Notice { title: &title, body: &body, open: own(&open), tag: Some(&tag), quiet, ..Notice::default() };
            let shown = notify::show_notice(&app_id, &notice);
            if shown.is_ok() {
                let ids: Vec<String> = m.iter().map(|t| t.id.clone()).collect();
                inbox.told(&ids, &tag);
            }
            return Some(shown);
        }
        let t = self.texts(started)?;
        let fill = |template: &str, version: &str| template.replace("{version}", version);
        // The button only with an update to install.
        let install = updates.as_ref().and_then(|u| u.install_address());
        let button = install.as_deref().and_then(own).map(|a| (t.notice_install.as_str(), Some(a)));
        let shown = match w {
            Waiting::Messages(_) => return None,
            Waiting::Updated(i) => {
                let notes = crate::i18n::docs_page(&t.locale, crate::updates::NOTES_PAGE);
                let shown = notify::show_notice(
                    &app_id,
                    &Notice {
                        title: &fill(&t.notice_installed_title, &i.version),
                        body: if i.by_itself { &t.notice_installed_auto } else { "" },
                        open: own(crate::updates::ADDRESS_OPEN),
                        buttons: vec![(&t.notice_whats_new, Some(&notes))],
                        tag: Some(TAG_UPDATE),
                        quiet,
                    },
                );
                if let (Ok(()), Ok(mut installed)) = (&shown, self.installed.lock()) {
                    *installed = None;
                }
                shown
            }
            Waiting::Required(version) => notify::show_notice(
                &app_id,
                &Notice {
                    title: &t.notice_required_title,
                    body: &fill(&t.notice_required_body, version),
                    open: own(crate::updates::ADDRESS_UPDATE),
                    buttons: button.into_iter().collect(),
                    tag: Some(TAG_UPDATE),
                    quiet,
                },
            ),
            Waiting::Update(version) => {
                let later = (t.notice_later.as_str(), None);
                let shown = notify::show_notice(
                    &app_id,
                    &Notice {
                        title: &fill(&t.notice_ready_title, version),
                        body: &t.notice_ready_body,
                        open: own(crate::updates::ADDRESS_UPDATE),
                        buttons: button.into_iter().chain([later]).collect(),
                        tag: Some(TAG_UPDATE),
                        quiet,
                    },
                );
                if let (Ok(()), Some(u)) = (&shown, &updates) {
                    u.told(version);
                }
                shown
            }
        };
        Some(shown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const THERE: Scene = Scene { in_front: false, away: false };
    const AWAY: Scene = Scene { in_front: false, away: true };
    const IN_FRONT: Scene = Scene { in_front: true, away: false };
    const NOW: f64 = 100.0 * DAY_MS;
    const HOUR_MS: f64 = 3_600_000.0;

    /// [`decide`] for news that waits for `hours`.
    fn after(kind: Kind, hours: f64, scene: Scene) -> Decision {
        let since = NOW - hours * HOUR_MS;
        decide(kind, since, since, scene, NOW)
    }

    #[test]
    fn someone_there_is_told_and_nobody_is_told_in_vain() {
        for kind in Kind::ALL {
            assert_eq!(after(kind, 1.0, THERE), Decision::Show, "{kind:?}");
            assert_eq!(after(kind, 1.0, AWAY), Decision::Wait, "{kind:?}");
            assert_eq!(after(kind, 23.9, AWAY), Decision::Wait, "{kind:?}");
            // A day without a good moment: the notification centre, quietly.
            assert_eq!(after(kind, 24.0, AWAY), Decision::Quiet, "{kind:?}");
            // Back after weeks: on screen, not quietly.
            assert_eq!(after(kind, 24.0 * 30.0, THERE), Decision::Show, "{kind:?}");
        }
    }

    #[test]
    fn the_window_in_front_says_it_itself() {
        for kind in Kind::ALL.into_iter().filter(|k| *k != Kind::Updated) {
            assert_eq!(after(kind, 1.0, IN_FRONT), Decision::Wait, "{kind:?}");
            // Not spent, however long: the window is there.
            assert_eq!(after(kind, 100.0, Scene { in_front: true, away: true }), Decision::Wait, "{kind:?}");
        }
        assert_eq!(after(Kind::Updated, 1.0, IN_FRONT), Decision::Show, "nothing in the window says it");
    }

    #[test]
    fn what_arrives_together_waits_for_the_last_of_it() {
        let since = NOW - 60_000.0;
        assert_eq!(decide(Kind::Reply, since, NOW, THERE, NOW), Decision::Wait);
        assert_eq!(decide(Kind::Reply, since, NOW - SETTLE_MS + 1.0, THERE, NOW), Decision::Wait);
        assert_eq!(decide(Kind::Reply, since, NOW - SETTLE_MS, THERE, NOW), Decision::Show);
        // The clock was set back meanwhile: told rather than never.
        assert_eq!(decide(Kind::Reply, NOW + HOUR_MS, NOW + HOUR_MS, THERE, NOW), Decision::Show);
    }

    #[test]
    fn a_bad_moment_is_a_full_screen_a_game_a_lock_or_an_empty_chair() {
        let min = |m: u64| Some(m * 60_000);
        assert!(!away(true, false, min(0), false) && !away(true, false, min(4), false));
        assert!(!away(true, false, None, false), "Windows doesn't say: there");
        assert!(away(false, false, min(0), false), "full screen, a presentation or locked");
        assert!(away(true, true, min(0), false), "a game session");
        assert!(away(true, false, min(5), false), "nobody there");
        assert!(away(true, false, min(0), true), "turned off in Windows");
    }

    #[test]
    fn news_for_everyone_is_at_most_one_notification_a_day() {
        let mut past = Past::default();
        assert!(Kind::ALL.into_iter().all(|k| past.allows(k, NOW)));
        assert!(past.note(Kind::Update, NOW));
        assert!(!past.allows(Kind::Update, NOW + 23.9 * HOUR_MS));
        assert!(past.allows(Kind::Update, NOW + DAY_MS));
        for personal in [Kind::Required, Kind::Alert, Kind::Reply, Kind::Question, Kind::Support, Kind::Updated] {
            assert!(past.allows(personal, NOW), "{personal:?}");
        }
        // Personal ones are not counted, nor kept.
        assert!(!past.note(Kind::Reply, NOW + DAY_MS) && past.allows(Kind::Update, NOW + DAY_MS));
        // "No longer supported": once a day, and the new version's that day.
        assert!(past.note(Kind::Required, NOW + DAY_MS));
        assert!(!past.allows(Kind::Required, NOW + 1.5 * DAY_MS) && !past.allows(Kind::Update, NOW + 1.5 * DAY_MS));
        assert!(past.allows(Kind::Required, NOW + 2.0 * DAY_MS));
        // The clock was set back: not silent until it catches up.
        assert!(past.allows(Kind::Update, NOW - DAY_MS) && past.allows(Kind::Required, NOW - DAY_MS));
        // Through the file; an empty one says nothing was shown.
        let read: Past = serde_json::from_str(&serde_json::to_string(&past).unwrap()).unwrap();
        assert_eq!(read, past);
        assert_eq!(serde_json::from_str::<Past>("{}").unwrap(), Past::default());
    }

    fn telling(id: &str, kind: Kind, title: &'static str) -> Telling {
        Telling { id: id.into(), kind, since_ms: NOW, title, line: format!("{id}'s line") }
    }

    #[test]
    fn several_messages_are_one_notification() {
        let one = [telling("reply:3:1", Kind::Reply, "There's a reply from Keymotion")];
        assert_eq!(words("en", &one), ("There's a reply from Keymotion".into(), "reply:3:1's line".into()));
        assert_eq!(address(&one), "keymotion://inbox/reply:3:1");
        let replies = [telling("reply:3:2", Kind::Reply, "x"), telling("reply:3:1", Kind::Reply, "x")];
        assert_eq!(words("tr", &replies), ("Keymotion'dan 2 yeni cevap".into(), "reply:3:2's line".into()));
        assert_eq!(address(&replies), "keymotion://inbox", "the list");
        // Of any kind; an important notice is the one named.
        let mixed = [
            telling("reply:3:2", Kind::Reply, "x"),
            telling("fw", Kind::Alert, "x"),
            telling("supported", Kind::Support, "x"),
        ];
        assert_eq!(words("en", &mixed), ("3 new messages from Keymotion".into(), "fw's line".into()));
        assert_eq!(words("ru", &mixed).0, "Новых сообщений от Keymotion: 3");
        assert_eq!(words("zh-CN", &replies).0, "Keymotion 有 2 条新回复");
    }

    #[test]
    fn after_weeks_away_there_are_two_notifications_at_most() {
        // Whatever came, the messages are one; a new version is another; an
        // unsupported one takes its place.
        let mut past = Past { news_ms: Some(NOW - 30.0 * DAY_MS), required_ms: None };
        let mut shown = Vec::new();
        for kind in [Kind::Reply, Kind::Required, Kind::Update] {
            if past.allows(kind, NOW) && after(kind, 1.0, THERE) == Decision::Show {
                past.note(kind, NOW);
                shown.push(kind);
            }
        }
        assert_eq!(shown, [Kind::Reply, Kind::Required]);
    }
}
