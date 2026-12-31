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
//!   notification centre without appearing on screen, but not right after
//!   the computer slept or the app started ([`GRACE_MS`]): someone is
//!   probably coming back.
//! * Notifications are turned off in Windows: it waits until they are on.
//!   Windows takes them without showing them, so nothing would be told.
//! * What arrives together is one notification ("2 new replies").
//! * News that isn't meant for this person (a new version, an announcement)
//!   is at most one notification a day, all of it together; "no longer
//!   supported" once a day while it holds, and it takes the new version's
//!   place that day.
//! * Announcements, surveys and invitations are told only to who asked for
//!   it (messages/mod.rs `InboxSettings`), at most once a week, and their
//!   notification has a button that ends them.
//! * What was read in Keymotion leaves the notification centre too.

use crate::dto::TrayTexts;
use crate::messages::texts::{text, Text};
use crate::messages::{self, Inbox, Telling};
use crate::notify::{self, Notice};
use crate::settings;
use crate::updates::{Link, Updates};
use crate::usage::tally::NoticeNote;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

/// `notices.json`: when the once-a-day ones were shown last, since when the
/// version news waits, and an update installed but not told yet.
const FILE: &str = "notices.json";
const VERSION: u32 = 1;
const DAY_MS: f64 = 24.0 * 3_600_000.0;
const WEEK_MS: f64 = 7.0 * DAY_MS;
/// What arrives within this long of each other is told together.
const SETTLE_MS: f64 = 10_000.0;
/// News waits this long at most for someone to be there.
const HOLD_AT_MOST_MS: f64 = DAY_MS;
/// Nobody looked for longer than this: the computer slept.
const GAP_MS: f64 = 3.0 * 60_000.0;
/// After that, or after the app started, nothing goes to the notification
/// centre quietly for this long.
const GRACE_MS: f64 = 10.0 * 60_000.0;
/// That an update was installed is news for this long.
const INSTALLED_FOR_MS: f64 = 7.0 * DAY_MS;
/// Without mouse or keyboard input for this long, nobody is there.
const AWAY_AFTER: Duration = Duration::from_secs(5 * 60);
/// While something waits, it is looked at this often.
const LOOK_AGAIN: Duration = Duration::from_secs(10);
/// While it can't be shown soon (nobody there, turned off in Windows, held
/// back): less often, for the battery.
const LOOK_SLOWLY: Duration = Duration::from_secs(60);
/// Else this often ([`nudge`] comes sooner).
const LOOK_IDLE: Duration = Duration::from_secs(600);
/// A notification Windows didn't take is tried again after this long.
const TRY_AGAIN: Duration = Duration::from_secs(3600);
/// An announcement waits this long at most for the run's first look for a
/// new version.
const VERSION_WAIT: Duration = Duration::from_secs(60);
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
    /// An announcement to everyone.
    News,
    /// A survey for everyone.
    Survey,
    /// An invitation to try something.
    Invite,
    /// A new version is ready.
    Update,
    /// The new version runs.
    Updated,
}

/// What a notification that tells several messages is about, for usage data.
pub const SEVERAL: &str = "several";

impl Kind {
    #[cfg(test)]
    pub const ALL: [Kind; 10] = [
        Kind::Required,
        Kind::Alert,
        Kind::Reply,
        Kind::Question,
        Kind::Support,
        Kind::News,
        Kind::Survey,
        Kind::Invite,
        Kind::Update,
        Kind::Updated,
    ];

    /// Its name in usage data (the Worker's `NOTICE_KINDS`).
    pub fn name(self) -> &'static str {
        match self {
            Kind::Required => "required",
            Kind::Alert => "alert",
            Kind::Reply => "reply",
            Kind::Question => "question",
            Kind::Support => "support",
            Kind::News => "news",
            Kind::Survey => "survey",
            Kind::Invite => "invite",
            Kind::Update => "update",
            Kind::Updated => "updated",
        }
    }

    /// Sent to everyone from the message list, not to this person: told only
    /// to who asked for it.
    pub fn announcement(self) -> bool {
        matches!(self, Kind::News | Kind::Survey | Kind::Invite)
    }

    /// Not meant for this person alone: at most one a day, all of them
    /// together.
    fn daily(self) -> bool {
        self == Kind::Update || self.announcement()
    }
}

/// What the person would see now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Scene {
    /// Keymotion's window is in front.
    in_front: bool,
    /// Nobody there, or not to be disturbed ([`away`]).
    away: bool,
    /// Notifications are turned off in Windows.
    blocked: bool,
}

/// Whether a notification would go unseen or disturb: `welcome`, Windows'
/// own word (kb_winsys::notices_welcome); `playing`, a game session runs;
/// `idle_ms`, since the last input.
fn away(welcome: bool, playing: bool, idle_ms: Option<u64>) -> bool {
    !welcome || playing || idle_ms.is_some_and(|ms| ms >= AWAY_AFTER.as_millis() as u64)
}

/// The times a decision goes by (ms).
#[derive(Debug, Clone, Copy)]
struct Times {
    /// Since when the first of it waits.
    since: f64,
    /// When the last of it came.
    newest: f64,
    /// Since when it is looked at without a gap ([`awake`]).
    awake: f64,
    now: f64,
}

/// Since when the app looks without a gap: `awake` as before, or `now` after
/// a sleep (or when the clock was set back).
fn awake(awake: f64, last_look: f64, now: f64) -> f64 {
    if (0.0..GAP_MS).contains(&(now - last_look)) {
        awake
    } else {
        now
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Decision {
    Wait,
    Show,
    /// Into the notification centre, without appearing on screen.
    Quiet,
}

/// Whether to show news of `kind` now.
fn decide(kind: Kind, t: Times, scene: Scene) -> Decision {
    // Nothing in the window says that an update was installed.
    if scene.blocked || (scene.in_front && kind != Kind::Updated) {
        return Decision::Wait;
    }
    if (0.0..SETTLE_MS).contains(&(t.now - t.newest)) {
        return Decision::Wait;
    }
    if !scene.away {
        Decision::Show
    } else if t.now - t.since >= HOLD_AT_MOST_MS && t.now - t.awake >= GRACE_MS {
        Decision::Quiet
    } else {
        Decision::Wait
    }
}

/// One look at what is due, in its order: `show` (which, and whether quietly)
/// says whether it was shown. An announcement gives way to a version: they
/// share the day's one notification, so it isn't shown while a version waits
/// for its moment or its words, nor while the app is still `asking` whether
/// there is one. `allows` is asked again for each, as each one shown counts.
fn turn(
    due: &[(Kind, Times)],
    scene: Scene,
    asking: bool,
    allows: impl Fn(Kind) -> bool,
    mut show: impl FnMut(usize, bool) -> bool,
) {
    let mut version_first = asking;
    for (i, (kind, times)) in due.iter().enumerate() {
        if !allows(*kind) || (kind.announcement() && version_first) {
            continue;
        }
        let shown = match decide(*kind, *times, scene) {
            Decision::Wait => false,
            Decision::Show => show(i, false),
            Decision::Quiet => show(i, true),
        };
        version_first |= !shown && matches!(kind, Kind::Required | Kind::Update);
    }
}

/// How soon to look again.
fn pause(waits: bool, held_back: bool, scene: Scene) -> Duration {
    match (waits, held_back) {
        (false, false) => LOOK_IDLE,
        (true, _) if !scene.away && !scene.blocked => LOOK_AGAIN,
        _ => LOOK_SLOWLY,
    }
}

/// Since when a version's news waits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Since {
    version: String,
    at_ms: f64,
}

/// `notices.json`. A file of its own: an older version leaves it alone.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Past {
    /// When the once-a-day ones were shown last.
    news_ms: Option<f64>,
    required_ms: Option<f64>,
    /// When an announcement was shown last: at most one a week.
    announcement_ms: Option<f64>,
    /// Since when the version news waits. Kept, as a computer turned off
    /// every evening would never reach a day.
    update_waits: Option<Since>,
    required_waits: Option<Since>,
    /// An update installed and not told yet: the app may have been closed
    /// first.
    installed: Option<Installed>,
    /// The last notification about a version that wasn't clicked yet.
    told: Option<ToldVersion>,
}

/// A notification offered this version, or said it is needed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ToldVersion {
    version: String,
    /// "No longer supported": `version` is the lowest that is.
    required: bool,
}

impl Past {
    /// Whether today's share, and the week's, leave room for `kind`.
    fn allows(&self, kind: Kind, now_ms: f64) -> bool {
        // A time ahead of the clock (it was set back) doesn't count.
        let within = |t: Option<f64>, ms: f64| t.is_some_and(|t| (0.0..ms).contains(&(now_ms - t)));
        let today = |t: Option<f64>| within(t, DAY_MS);
        match kind {
            Kind::Required => !today(self.required_ms),
            k if k.daily() => {
                let week = k.announcement() && within(self.announcement_ms, WEEK_MS);
                !week && !today(self.news_ms) && !today(self.required_ms)
            }
            _ => true,
        }
    }

    /// Since when an announcement that came at `since_ms` could be told: not
    /// before the last one's week was over, nor the day of what was shown to
    /// everyone. Its day of waiting for a good moment ([`HOLD_AT_MOST_MS`])
    /// begins there.
    fn free_since(&self, since_ms: f64, now_ms: f64) -> f64 {
        let taken = [(self.announcement_ms, WEEK_MS), (self.news_ms, DAY_MS), (self.required_ms, DAY_MS)];
        let free = taken.iter().filter_map(|(shown, held)| shown.map(|t| t + held)).fold(since_ms, f64::max);
        free.min(now_ms)
    }

    fn waits_of(&mut self, kind: Kind) -> Option<&mut Option<Since>> {
        match kind {
            Kind::Required => Some(&mut self.required_waits),
            Kind::Update => Some(&mut self.update_waits),
            _ => None,
        }
    }

    /// Since when the news of `version` waits: noted the first time.
    fn since(&mut self, kind: Kind, version: &str, now_ms: f64) -> f64 {
        let Some(slot) = self.waits_of(kind) else { return now_ms };
        match slot {
            Some(s) if s.version == version && s.at_ms <= now_ms => s.at_ms,
            _ => {
                *slot = Some(Since { version: version.to_string(), at_ms: now_ms });
                now_ms
            }
        }
    }

    /// `kind` was shown now.
    fn note(&mut self, kind: Kind, now_ms: f64) {
        match kind {
            Kind::Required => self.required_ms = Some(now_ms),
            Kind::Updated => self.installed = None,
            k if k.daily() => {
                self.news_ms = Some(now_ms);
                if k.announcement() {
                    self.announcement_ms = Some(now_ms);
                }
            }
            _ => {}
        }
        if let Some(slot) = self.waits_of(kind) {
            *slot = None;
        }
    }

    /// What a click on a version's address was about: only what the last
    /// notification told, while it holds (`needed`, the lowest version
    /// supported; `offered`, the new one). An address can come from anywhere.
    fn clicked(&mut self, needed: Option<&str>, offered: Option<&str>) -> Option<Kind> {
        let told = self.told.take()?;
        let (kind, now) = if told.required { (Kind::Required, needed) } else { (Kind::Update, offered) };
        (now == Some(told.version.as_str())).then_some(kind)
    }

    /// The update to tell about, while `current` is what was installed and it
    /// is still news.
    fn installed(&self, current: &str, now_ms: f64) -> Option<&Installed> {
        self.installed.as_ref().filter(|i| i.version == current && now_ms - i.at_ms < INSTALLED_FOR_MS)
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

/// Since when the first of `messages` waits, and when the last of them came.
fn waiting_since(messages: &[Telling]) -> (f64, f64) {
    messages.iter().fold((f64::MAX, f64::MIN), |(a, b), t| (a.min(t.since_ms), b.max(t.since_ms)))
}

/// The address a notification for `messages` opens: the message, or the
/// inbox for several.
fn address(messages: &[Telling]) -> String {
    match messages {
        [only] => messages::address(Some(&only.id)),
        _ => messages::address(None),
    }
}

/// The tag of a notification for `messages` shown at `now_ms`. One with the
/// same tag takes another's place, so what is meant for this person and
/// announcements, both shown in one look, have their own.
fn tag_of(messages: &[Telling], now_ms: f64) -> String {
    let news = messages.first().is_some_and(|m| m.kind.announcement());
    format!("{}-{now_ms}", if news { "news" } else { "inbox" })
}

/// `address`, but not with the keyboard simulator: `keymotion:` belongs to
/// the installed copy, which drives a real keyboard.
fn own(address: &str) -> Option<&str> {
    (!crate::simulated()).then_some(address)
}

/// An update just installed, to tell about.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Installed {
    version: String,
    by_itself: bool,
    at_ms: f64,
}

/// One thing that waits.
enum Waiting {
    /// Messages meant for this person.
    Messages(Vec<Telling>),
    /// Announcements, for who asked for them.
    News(Vec<Telling>),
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
    /// See [`awake`].
    awake_ms: f64,
    last_look_ms: f64,
    /// What Windows refused, and when: a message's id or a kind's name. Only
    /// that waits, not everything.
    refused: HashMap<String, Instant>,
}

impl Run {
    fn new(now_ms: f64) -> Self {
        Run {
            started: Instant::now(),
            started_ms: now_ms,
            awake_ms: now_ms,
            last_look_ms: now_ms,
            refused: HashMap::new(),
        }
    }

    /// `key` was refused a moment ago.
    fn holds_back(&self, key: &str) -> bool {
        self.refused.get(key).is_some_and(|at| at.elapsed() < TRY_AGAIN)
    }
}

impl Waiting {
    fn kind(&self) -> Kind {
        match self {
            Waiting::Messages(m) => m.first().map_or(Kind::Alert, |m| m.kind),
            Waiting::News(m) => m.first().map_or(Kind::News, |m| m.kind),
            Waiting::Updated(_) => Kind::Updated,
            Waiting::Required(_) => Kind::Required,
            Waiting::Update(_) => Kind::Update,
        }
    }

    /// What it is held back by when Windows refuses it ([`Run::refused`]).
    fn keys(&self) -> Vec<String> {
        match self {
            Waiting::Messages(m) | Waiting::News(m) => m.iter().map(|m| m.id.clone()).collect(),
            _ => vec![format!("{:?}", self.kind())],
        }
    }

    /// Without what `run` holds back; `None` when that is all of it.
    fn without_refused(self, run: &Run) -> Option<Self> {
        let rest = |m: Vec<Telling>| -> Vec<Telling> { m.into_iter().filter(|m| !run.holds_back(&m.id)).collect() };
        match self {
            Waiting::Messages(m) => Some(rest(m)).filter(|m| !m.is_empty()).map(Waiting::Messages),
            Waiting::News(m) => Some(rest(m)).filter(|m| !m.is_empty()).map(Waiting::News),
            other => (!other.keys().iter().any(|k| run.holds_back(k))).then_some(other),
        }
    }
}

/// The gate (managed by Tauri).
pub struct Notices {
    app: AppHandle,
    dir: Option<PathBuf>,
    past: Mutex<Past>,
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
        Link::Update | Link::Install { .. } => {
            let needed = crate::remote::update_needed(env!("CARGO_PKG_VERSION"));
            let offered = app.try_state::<Arc<Updates>>().and_then(|u| u.offered());
            let mut kind = None;
            if let Some(n) = app.try_state::<Arc<Notices>>() {
                n.change(|p| kind = p.clicked(needed.as_deref(), offered.as_deref()));
            }
            kind.map(Kind::name)
        }
        Link::Open | Link::Background | Link::NewsOff { .. } => None,
    };
    if let Some(about) = about {
        crate::usage::record(|t| t.note_notice(NoticeNote::Clicked(about)));
    }
}

/// Show the notification about `m` (not empty), and note that it was.
fn tell_messages(app_id: &str, inbox: &Inbox, m: &[Telling], quiet: bool, now_ms: f64) -> Result<(), String> {
    let lang = inbox.notices().1;
    let (title, body) = words(&lang, m);
    let (open, tag) = (address(m), tag_of(m, now_ms));
    let off = m.first().filter(|m| m.kind.announcement()).map(|m| messages::quiet_address(&m.id, &tag));
    let buttons = off.as_deref().and_then(own).map(|a| (text(&lang, Text::NoticeNewsOff), Some(a)));
    let notice = Notice {
        title: &title,
        body: &body,
        open: own(&open),
        buttons: buttons.into_iter().collect(),
        tag: Some(&tag),
        quiet,
    };
    notify::show_notice(app_id, &notice)?;
    let ids: Vec<String> = m.iter().map(|t| t.id.clone()).collect();
    inbox.told(&ids, &tag);
    Ok(())
}

/// The notification about a new version, without the page's words and
/// without the app to install it: its button opens the app on the update.
fn tell_version(app_id: &str, lang: &str, version: &str) -> Result<(), String> {
    let open = own(crate::updates::ADDRESS_UPDATE);
    let install = open.map(|a| (text(lang, Text::UpdateInstall), Some(a)));
    notify::show_notice(
        app_id,
        &Notice {
            title: &text(lang, Text::UpdateTitle).replace("{version}", version),
            body: text(lang, Text::UpdateBody),
            open,
            buttons: install.into_iter().chain([(text(lang, Text::UpdateLater), None)]).collect(),
            tag: Some(TAG_UPDATE),
            quiet: false,
        },
    )
}

/// Tell what the look at sign-in found (look.rs), by the same rules as the
/// app: not over a full-screen program, and no more often. `version`: the
/// new one to tell; an error when the answer about it didn't come. Nothing
/// can wait here: what isn't told now, the app tells when it runs. Whether
/// the version was told.
pub fn tell_at_sign_in(dir: Option<&Path>, app_id: &str, inbox: &Inbox, version: Result<Option<&str>, ()>) -> bool {
    if away(kb_winsys::notices_welcome(), false, None) {
        tracing::info!("not a moment for a notification: the app tells it later");
        return false;
    }
    let now = crate::now_ms();
    let before: Past = dir.and_then(|d| settings::load(d, FILE, VERSION)).unwrap_or_default();
    let past = std::cell::RefCell::new(before.clone());
    let mut version_told = false;
    let (personal, news) = split(inbox.to_tell(now));
    let mut due = Vec::new();
    if !personal.is_empty() {
        due.push(Waiting::Messages(personal));
    }
    due.extend(version.unwrap_or_default().map(|v| Waiting::Update(v.to_string())));
    if !news.is_empty() {
        due.push(Waiting::News(news));
    }
    // All of it came just now, together, to someone who just signed in.
    let times = Times { since: now, newest: now - SETTLE_MS, awake: now, now };
    let kinds: Vec<(Kind, Times)> = due.iter().map(|w| (w.kind(), times)).collect();
    let allows = |kind| past.borrow().allows(kind, now);
    turn(&kinds, Scene::default(), version.is_err(), allows, |i, _| {
        let Some(w) = due.get(i) else { return false };
        let shown = match w {
            Waiting::Messages(m) | Waiting::News(m) => tell_messages(app_id, inbox, m, false, now),
            Waiting::Update(version) => tell_version(app_id, &inbox.notices().1, version),
            Waiting::Updated(_) | Waiting::Required(_) => return false,
        };
        let kind = w.kind();
        if let Err(e) = shown {
            tracing::warn!(?kind, "notification not shown: {e}");
            return false;
        }
        tracing::info!(?kind, "notification shown at sign-in");
        let mut past = past.borrow_mut();
        past.note(kind, now);
        if let Waiting::Update(version) = w {
            past.told = Some(ToldVersion { version: version.clone(), required: false });
            version_told = true;
        }
        true
    });
    let past = past.into_inner();
    if past != before {
        if let Some(Err(e)) = dir.map(|d| settings::save(d, FILE, VERSION, &past)) {
            tracing::warn!("{FILE} not saved: {e}");
        }
    }
    version_told
}

/// What waits of the inbox's messages: those for this person, and the
/// announcements.
fn split(messages: Vec<Telling>) -> (Vec<Telling>, Vec<Telling>) {
    messages.into_iter().partition(|m| !m.kind.announcement())
}

impl Notices {
    pub fn spawn(app: AppHandle, dir: Option<PathBuf>) -> Arc<Self> {
        let past = dir.as_deref().and_then(|d| settings::load(d, FILE, VERSION)).unwrap_or_default();
        let (wake, woken) = std::sync::mpsc::channel();
        let me = Arc::new(Self { app, dir, past: Mutex::new(past), done: Mutex::new(Vec::new()), wake });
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
        let installed = Installed { version: version.to_string(), by_itself, at_ms: crate::now_ms() };
        self.change(|p| p.installed = Some(installed));
        self.done(TAG_UPDATE);
    }

    /// What the notification `tag` told is known or over: it leaves the
    /// notification centre.
    pub fn done(&self, tag: &str) {
        if tag == TAG_UPDATE {
            // Told again some days later, it waits anew.
            self.change(|p| p.update_waits = None);
        }
        if let Ok(mut d) = self.done.lock() {
            d.push(tag.to_string());
        }
        let _ = self.wake.send(());
    }

    fn run(&self, woken: &Receiver<()>) {
        let mut run = Run::new(crate::now_ms());
        loop {
            self.take_back();
            match woken.recv_timeout(self.look(&mut run)) {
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
            tags.extend(inbox.notices_done(crate::now_ms()));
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
        let messages = inbox.as_ref().map(|i| i.to_tell(now_ms)).unwrap_or_default();
        let (personal, news) = split(messages);
        if !personal.is_empty() {
            out.push(Waiting::Messages(personal));
        }
        let current = self.app.package_info().version.to_string();
        out.extend(self.past().installed(&current, now_ms).cloned().map(Waiting::Updated));
        // "Windows notification: for replies and important notices", off:
        // this one is an important notice too. The window's card stays.
        if inbox.is_some_and(|i| i.notices().0) {
            out.extend(crate::remote::update_needed(env!("CARGO_PKG_VERSION")).map(Waiting::Required));
        }
        out.extend(self.app.try_state::<Arc<Updates>>().and_then(|u| u.to_tell()).map(Waiting::Update));
        // After the new version, whose notification has the day's share.
        if !news.is_empty() {
            out.push(Waiting::News(news));
        }
        out
    }

    /// Show what is due. How soon to look again.
    fn look(&self, run: &mut Run) -> Duration {
        let now = crate::now_ms();
        run.awake_ms = awake(run.awake_ms, run.last_look_ms, now);
        run.last_look_ms = now;
        let all = self.waiting(now);
        let many = all.len();
        let waiting: Vec<Waiting> = all.into_iter().filter_map(|w| w.without_refused(run)).collect();
        let mut held_back = waiting.len() < many;
        if waiting.is_empty() {
            return pause(false, held_back, Scene::default());
        }
        let scene = self.scene();
        let due: Vec<(Waiting, Times)> = waiting
            .into_iter()
            .filter(|w| self.past().allows(w.kind(), now))
            .map(|w| {
                let (since, newest) = match &w {
                    Waiting::Messages(m) => waiting_since(m),
                    Waiting::News(m) => {
                        let (since, newest) = waiting_since(m);
                        (self.past().free_since(since, now), newest)
                    }
                    Waiting::Updated(i) => (i.at_ms, i.at_ms),
                    Waiting::Required(version) | Waiting::Update(version) => {
                        let since = self.since(w.kind(), version, now);
                        (since, since)
                    }
                };
                (w, Times { since, newest: newest.max(run.started_ms), awake: run.awake_ms, now })
            })
            .collect();
        // Not known yet whether there is a new version: this run hasn't
        // asked. An announcement would take the day's share from it.
        let asking = run.started.elapsed() < VERSION_WAIT
            && self.app.try_state::<Arc<Updates>>().is_none_or(|u| u.first_look_runs());
        let kinds: Vec<(Kind, Times)> = due.iter().map(|(w, times)| (w.kind(), *times)).collect();
        let waits = !kinds.is_empty();
        let allows = |kind| self.past().allows(kind, now);
        turn(&kinds, scene, asking, allows, |i, quiet| {
            let Some((w, _)) = due.get(i) else { return false };
            let kind = w.kind();
            match self.show(w, quiet, now, run.started) {
                None => false,
                Some(Ok(())) => {
                    tracing::info!(?kind, quiet, "notification shown");
                    let about = match w {
                        Waiting::Messages(m) | Waiting::News(m) if m.len() > 1 => SEVERAL,
                        _ => kind.name(),
                    };
                    let note = if quiet { NoticeNote::Quiet(about) } else { NoticeNote::Shown(about) };
                    crate::usage::record(|t| t.note_notice(note));
                    let told = match w {
                        Waiting::Required(v) => Some(ToldVersion { version: v.clone(), required: true }),
                        Waiting::Update(v) => Some(ToldVersion { version: v.clone(), required: false }),
                        _ => None,
                    };
                    self.change(|p| {
                        p.note(kind, now);
                        if told.is_some() {
                            p.told = told;
                        }
                    });
                    true
                }
                Some(Err(e)) => {
                    tracing::warn!(?kind, "notification not shown: {e}");
                    run.refused.extend(w.keys().into_iter().map(|k| (k, Instant::now())));
                    held_back = true;
                    false
                }
            }
        });
        pause(waits, held_back, scene)
    }

    fn scene(&self) -> Scene {
        let in_front = self
            .app
            .get_webview_window("main")
            .is_some_and(|w| w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false));
        let away = away(kb_winsys::notices_welcome(), crate::playing(&self.app), kb_winsys::idle_ms());
        Scene { in_front, away, blocked: notify::blocked(&self.app_id()) }
    }

    fn past(&self) -> Past {
        self.past.lock().map(|p| p.clone()).unwrap_or_default()
    }

    /// Change what is kept, and write it if it changed.
    fn change(&self, f: impl FnOnce(&mut Past)) {
        let Ok(mut past) = self.past.lock() else { return };
        let before = past.clone();
        f(&mut past);
        if *past == before {
            return;
        }
        if let Some(Err(e)) = self.dir.as_deref().map(|d| settings::save(d, FILE, VERSION, &*past)) {
            tracing::warn!("{FILE} not saved: {e}");
        }
    }

    /// Since when `version`'s news waits, in this run or an earlier one.
    fn since(&self, kind: Kind, version: &str, now_ms: f64) -> f64 {
        let mut since = now_ms;
        self.change(|p| since = p.since(kind, version, now_ms));
        since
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
        if let Waiting::Messages(m) | Waiting::News(m) = w {
            let inbox = self.app.try_state::<Arc<Inbox>>()?;
            return Some(tell_messages(&app_id, &inbox, m, quiet, now_ms));
        }
        let t = self.texts(started)?;
        let fill = |template: &str, version: &str| template.replace("{version}", version);
        // The button only with an update to install.
        let install = updates.as_ref().and_then(|u| u.install_address());
        let button = install.as_deref().and_then(own).map(|a| (t.notice_install.as_str(), Some(a)));
        let shown = match w {
            Waiting::Messages(_) | Waiting::News(_) => return None,
            Waiting::Updated(i) => {
                let notes = crate::i18n::docs_page(&t.locale, crate::updates::NOTES_PAGE);
                notify::show_notice(
                    &app_id,
                    &Notice {
                        title: &fill(&t.notice_installed_title, &i.version),
                        body: if i.by_itself { &t.notice_installed_auto } else { "" },
                        open: own(crate::updates::ADDRESS_OPEN),
                        buttons: vec![(&t.notice_whats_new, Some(&notes))],
                        tag: Some(TAG_UPDATE),
                        quiet,
                    },
                )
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

    const THERE: Scene = Scene { in_front: false, away: false, blocked: false };
    const AWAY: Scene = Scene { away: true, ..THERE };
    const IN_FRONT: Scene = Scene { in_front: true, ..THERE };
    const NOW: f64 = 100.0 * DAY_MS;
    const HOUR_MS: f64 = 3_600_000.0;

    /// News that waits for `hours`, looked at all that time.
    fn waited(hours: f64) -> Times {
        let since = NOW - hours * HOUR_MS;
        Times { since, newest: since, awake: since, now: NOW }
    }

    #[test]
    fn someone_there_is_told_and_nobody_is_told_in_vain() {
        for kind in Kind::ALL {
            assert_eq!(decide(kind, waited(1.0), THERE), Decision::Show, "{kind:?}");
            assert_eq!(decide(kind, waited(1.0), AWAY), Decision::Wait, "{kind:?}");
            assert_eq!(decide(kind, waited(23.9), AWAY), Decision::Wait, "{kind:?}");
            // A day without a good moment: the notification centre, quietly.
            assert_eq!(decide(kind, waited(24.0), AWAY), Decision::Quiet, "{kind:?}");
            // Back after weeks: on screen, not quietly.
            assert_eq!(decide(kind, waited(24.0 * 30.0), THERE), Decision::Show, "{kind:?}");
        }
    }

    #[test]
    fn turned_off_in_windows_nothing_is_told_however_long() {
        for kind in Kind::ALL {
            for scene in [THERE, AWAY, IN_FRONT] {
                let off = Scene { blocked: true, ..scene };
                assert_eq!(decide(kind, waited(24.0 * 30.0), off), Decision::Wait, "{kind:?}");
            }
        }
    }

    #[test]
    fn after_a_weekend_asleep_it_waits_for_whoever_wakes_the_computer() {
        // Looked at every minute until Friday evening, then on Monday.
        let (friday, monday) = (NOW - 62.0 * HOUR_MS, NOW);
        assert_eq!(awake(friday - HOUR_MS, friday - 60_000.0, friday), friday - HOUR_MS, "no gap");
        let since_monday = awake(friday - HOUR_MS, friday, monday);
        assert_eq!(since_monday, monday);
        let at = |minutes: f64| Times {
            since: friday,
            newest: friday,
            awake: since_monday,
            now: monday + minutes * 60_000.0,
        };
        // At the lock screen it isn't put away quietly; signed in, it shows.
        assert_eq!(decide(Kind::Reply, at(1.0), AWAY), Decision::Wait);
        assert_eq!(decide(Kind::Reply, at(2.0), THERE), Decision::Show);
        // Nobody came after all.
        assert_eq!(decide(Kind::Reply, at(10.0), AWAY), Decision::Quiet);
        // The clock set back is a gap too.
        assert_eq!(awake(NOW, NOW, NOW - HOUR_MS), NOW - HOUR_MS);
    }

    #[test]
    fn the_window_in_front_says_it_itself() {
        for kind in Kind::ALL.into_iter().filter(|k| *k != Kind::Updated) {
            assert_eq!(decide(kind, waited(1.0), IN_FRONT), Decision::Wait, "{kind:?}");
            // Not spent, however long: the window is there.
            assert_eq!(decide(kind, waited(100.0), Scene { away: true, ..IN_FRONT }), Decision::Wait, "{kind:?}");
        }
        assert_eq!(decide(Kind::Updated, waited(1.0), IN_FRONT), Decision::Show, "nothing in the window says it");
    }

    #[test]
    fn what_arrives_together_waits_for_the_last_of_it() {
        let came = |newest: f64| Times { newest, ..waited(1.0) };
        assert_eq!(decide(Kind::Reply, came(NOW), THERE), Decision::Wait);
        assert_eq!(decide(Kind::Reply, came(NOW - SETTLE_MS + 1.0), THERE), Decision::Wait);
        assert_eq!(decide(Kind::Reply, came(NOW - SETTLE_MS), THERE), Decision::Show);
        // The clock was set back meanwhile: told rather than never.
        assert_eq!(decide(Kind::Reply, came(NOW + HOUR_MS), THERE), Decision::Show);
    }

    #[test]
    fn a_bad_moment_is_a_full_screen_a_game_a_lock_or_an_empty_chair() {
        let min = |m: u64| Some(m * 60_000);
        assert!(!away(true, false, min(0)) && !away(true, false, min(4)));
        assert!(!away(true, false, None), "Windows doesn't say: there");
        assert!(away(false, false, min(0)), "full screen, a presentation or locked");
        assert!(away(true, true, min(0)), "a game session");
        assert!(away(true, false, min(5)), "nobody there");
    }

    #[test]
    fn it_looks_often_only_while_it_could_show_something() {
        assert_eq!(pause(true, false, THERE), LOOK_AGAIN);
        assert_eq!(pause(true, false, IN_FRONT), LOOK_AGAIN);
        assert_eq!(pause(true, false, AWAY), LOOK_SLOWLY);
        assert_eq!(pause(true, false, Scene { blocked: true, ..THERE }), LOOK_SLOWLY);
        assert_eq!(pause(false, true, THERE), LOOK_SLOWLY, "only something Windows refused");
        assert_eq!(pause(false, false, THERE), LOOK_IDLE);
        // Looking slowly is no gap, or nothing would ever go quietly.
        assert!((LOOK_SLOWLY.as_millis() as f64) < GAP_MS);
    }

    #[test]
    fn news_for_everyone_is_at_most_one_notification_a_day() {
        let mut past = Past::default();
        assert!(Kind::ALL.into_iter().all(|k| past.allows(k, NOW)));
        past.note(Kind::Update, NOW);
        assert!(!past.allows(Kind::Update, NOW + 23.9 * HOUR_MS));
        assert!(past.allows(Kind::Update, NOW + DAY_MS));
        for kind in Kind::ALL {
            let everyones = matches!(kind, Kind::Update | Kind::News | Kind::Survey | Kind::Invite);
            assert_eq!(past.allows(kind, NOW), !everyones, "{kind:?}");
        }
        // Personal ones are not counted.
        past.note(Kind::Reply, NOW + DAY_MS);
        assert!(past.allows(Kind::Update, NOW + DAY_MS));
        // "No longer supported": once a day, and the new version's that day.
        past.note(Kind::Required, NOW + DAY_MS);
        assert!(!past.allows(Kind::Required, NOW + 1.5 * DAY_MS) && !past.allows(Kind::Update, NOW + 1.5 * DAY_MS));
        assert!(past.allows(Kind::Required, NOW + 2.0 * DAY_MS));
        // The clock was set back: not silent until it catches up.
        assert!(past.allows(Kind::Update, NOW - DAY_MS) && past.allows(Kind::Required, NOW - DAY_MS));
        // An empty file says nothing was shown.
        assert_eq!(serde_json::from_str::<Past>("{}").unwrap(), Past::default());
    }

    #[test]
    fn announcements_are_at_most_one_notification_a_week() {
        let mut past = Past::default();
        past.note(Kind::News, NOW);
        // The day's share is one for everything sent to everyone.
        assert!(!past.allows(Kind::Update, NOW + 23.0 * HOUR_MS) && past.allows(Kind::Update, NOW + DAY_MS));
        for kind in [Kind::News, Kind::Survey, Kind::Invite] {
            assert!(!past.allows(kind, NOW + 6.9 * DAY_MS), "{kind:?}");
            assert!(past.allows(kind, NOW + WEEK_MS), "{kind:?}");
        }
        // A new version that day comes first, and the announcement the day after.
        past.note(Kind::Update, NOW + WEEK_MS);
        assert!(!past.allows(Kind::News, NOW + WEEK_MS) && past.allows(Kind::News, NOW + 8.0 * DAY_MS));
        // The week is kept over a restart; set back, the clock ends it.
        let past = next_day(&past);
        assert!(!past.allows(Kind::Survey, NOW + 6.0 * DAY_MS) && past.allows(Kind::Survey, NOW - DAY_MS));
    }

    #[test]
    fn an_announcement_held_by_the_week_then_waits_a_day_for_someone() {
        let mut past = Past::default();
        assert_eq!(past.free_since(NOW, NOW + DAY_MS), NOW, "none was shown before");
        past.note(Kind::News, NOW);
        // Came two days later: free once the week is over, and not put away
        // quietly at that moment.
        let (came, free) = (NOW + 2.0 * DAY_MS, NOW + WEEK_MS);
        let since = past.free_since(came, free);
        assert_eq!(since, free);
        let t = Times { since, newest: came, awake: NOW, now: free };
        assert_eq!(decide(Kind::News, t, AWAY), Decision::Wait);
        assert_eq!(decide(Kind::News, t, THERE), Decision::Show);
        // Came after the week: from then on.
        assert_eq!(past.free_since(NOW + 9.0 * DAY_MS, NOW + 10.0 * DAY_MS), NOW + 9.0 * DAY_MS);
        // The clock was set back: never ahead of it.
        assert_eq!(past.free_since(came, NOW - DAY_MS), NOW - DAY_MS);
    }

    #[test]
    fn after_a_versions_day_an_announcement_has_its_own_day_of_waiting() {
        for (kind, came) in [(Kind::Update, NOW - 5.0 * HOUR_MS), (Kind::Required, NOW + HOUR_MS)] {
            let mut past = Past::default();
            past.note(kind, NOW);
            let free = NOW + DAY_MS;
            assert!(!past.allows(Kind::News, free - 1.0) && past.allows(Kind::News, free));
            assert_eq!(past.free_since(came, free + HOUR_MS), free, "{kind:?}");
            // Nobody there at that moment: it waits rather than going quietly.
            let t = Times { since: free, newest: came, awake: NOW, now: free + HOUR_MS };
            assert_eq!(decide(Kind::News, t, AWAY), Decision::Wait, "{kind:?}");
        }
    }

    /// The kinds shown in one look at `due`, through what [`Past`] allows.
    /// `refused`: Windows doesn't take it, or its words aren't there yet.
    fn look(past: &Mutex<Past>, due: &[(Kind, Times)], scene: Scene, asking: bool, refused: &[Kind]) -> Vec<Kind> {
        let mut shown = Vec::new();
        let allows = |kind| past.lock().unwrap().allows(kind, NOW);
        turn(due, scene, asking, allows, |i, _| {
            let kind = due[i].0;
            if refused.contains(&kind) {
                return false;
            }
            past.lock().unwrap().note(kind, NOW);
            shown.push(kind);
            true
        });
        shown
    }

    #[test]
    fn an_announcement_gives_way_to_a_version() {
        let settling = Times { newest: NOW - 1.0, since: NOW - 1.0, ..waited(1.0) };
        let fresh = || Mutex::new(Past::default());
        for version in [Kind::Update, Kind::Required] {
            let due = [(Kind::Reply, waited(1.0)), (version, waited(1.0)), (Kind::News, waited(1.0))];
            // Both due: the version takes the day's share.
            assert_eq!(look(&fresh(), &due, THERE, false, &[]), [Kind::Reply, version]);
            // It came a moment ago, or its words aren't there: not told in
            // its place.
            let came = [due[0], (version, settling), due[2]];
            assert_eq!(look(&fresh(), &came, THERE, false, &[]), [Kind::Reply]);
            assert_eq!(look(&fresh(), &due, THERE, false, &[version]), [Kind::Reply]);
        }
        // A version told this morning, or none: the announcement's turn.
        let news = [(Kind::News, waited(1.0))];
        assert_eq!(look(&fresh(), &news, THERE, false, &[]), [Kind::News]);
        let told = fresh();
        told.lock().unwrap().note(Kind::Update, NOW - DAY_MS);
        assert_eq!(look(&told, &news, THERE, false, &[]), [Kind::News]);
        // Just started, the app hasn't asked yet whether there is one. What
        // is meant for this person doesn't wait for that.
        let due = [(Kind::Reply, waited(1.0)), (Kind::Survey, waited(1.0))];
        assert_eq!(look(&fresh(), &due, THERE, true, &[]), [Kind::Reply]);
    }

    #[test]
    fn two_notifications_of_one_look_dont_take_each_others_place() {
        let (reply, news) = ([telling("reply:3:1", Kind::Reply, "x")], [telling("tip", Kind::News, "x")]);
        assert_ne!(tag_of(&reply, NOW), tag_of(&news, NOW));
        assert_eq!(tag_of(&news, 1_797_724_800_000.0), "news-1797724800000");
        // Nor the version's.
        assert!([tag_of(&reply, NOW), tag_of(&news, NOW)].iter().all(|t| t != TAG_UPDATE));
        // The news one's button carries the tag its address is checked by.
        let quiet = messages::quiet_address("tip", &tag_of(&news, NOW));
        assert!(quiet.ends_with(&tag_of(&news, NOW)));
    }

    /// Through the file, as a computer turned off every evening.
    fn next_day(past: &Past) -> Past {
        serde_json::from_str(&serde_json::to_string(past).unwrap()).unwrap()
    }

    #[test]
    fn a_versions_day_of_waiting_goes_on_over_a_restart() {
        let mut past = Past::default();
        assert_eq!(past.since(Kind::Update, "1.4.4", NOW), NOW);
        let mut past = next_day(&past);
        let later = NOW + 20.0 * HOUR_MS;
        assert_eq!(past.since(Kind::Update, "1.4.4", later), NOW, "the first time it waited");
        assert_eq!(past.since(Kind::Required, "1.4.4", later), later, "each on its own");
        assert_eq!(past.since(Kind::Update, "1.4.5", later), later, "another version");
        assert_eq!(past.since(Kind::Update, "1.4.5", NOW), NOW, "the clock was set back");
        // Shown: the reminder waits anew.
        past.note(Kind::Update, later);
        assert_eq!(past.update_waits, None);
        assert!(past.required_waits.is_some());
    }

    #[test]
    fn an_update_installed_is_told_even_if_the_app_was_closed_first() {
        let installed = Installed { version: "1.4.4".into(), by_itself: true, at_ms: NOW };
        let past = Past { installed: Some(installed), ..Past::default() };
        let mut past = next_day(&past);
        assert!(past.installed("1.4.4", NOW + DAY_MS).is_some_and(|i| i.by_itself));
        assert_eq!(past.installed("1.4.5", NOW + DAY_MS), None, "another version runs");
        assert_eq!(past.installed("1.4.4", NOW + 8.0 * DAY_MS), None, "no news any more");
        past.note(Kind::Updated, NOW + DAY_MS);
        assert_eq!(past.installed("1.4.4", NOW + DAY_MS), None, "told once");
    }

    #[test]
    fn a_click_counts_only_for_a_version_that_was_told() {
        let told = |version: &str, required| Past {
            told: Some(ToldVersion { version: version.into(), required }),
            ..Past::default()
        };
        assert_eq!(Past::default().clicked(Some("1.5.0"), Some("1.4.4")), None, "nothing was told");
        let mut past = told("1.4.4", false);
        assert_eq!(past.clicked(None, Some("1.4.4")), Some(Kind::Update));
        assert_eq!(past.clicked(None, Some("1.4.4")), None, "once for each notification");
        assert_eq!(told("1.4.4", false).clicked(None, Some("1.4.5")), None, "another version now");
        assert_eq!(told("1.4.4", false).clicked(None, None), None, "withdrawn or installed");
        assert_eq!(told("1.5.0", true).clicked(Some("1.5.0"), Some("1.5.1")), Some(Kind::Required));
        assert_eq!(told("1.4.4", false).clicked(Some("1.5.0"), Some("1.4.4")), Some(Kind::Update));
    }

    #[test]
    fn what_windows_refused_waits_alone() {
        let mut run = Run::new(NOW);
        run.refused.insert("bad".into(), Instant::now());
        let messages = |ids: &[&str]| Waiting::Messages(ids.iter().map(|id| telling(id, Kind::Reply, "x")).collect());
        let left = messages(&["bad", "good"]).without_refused(&run).map(|w| w.keys());
        assert_eq!(left, Some(vec!["good".to_string()]));
        let news = Waiting::News(vec![telling("bad", Kind::News, "x"), telling("fine", Kind::Survey, "x")]);
        assert!(matches!(news.without_refused(&run), Some(Waiting::News(m)) if m.len() == 1 && m[0].id == "fine"));
        assert!(messages(&["bad"]).without_refused(&run).is_none());
        assert!(Waiting::Update("1.4.4".into()).without_refused(&run).is_some());
        run.refused.extend(Waiting::Update("1.4.4".into()).keys().into_iter().map(|k| (k, Instant::now())));
        assert!(Waiting::Update("1.4.5".into()).without_refused(&run).is_none());
        assert!(Waiting::Required("1.4.4".into()).without_refused(&run).is_some());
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
        let mut past = Past { news_ms: Some(NOW - 30.0 * DAY_MS), ..Past::default() };
        let mut shown = Vec::new();
        for kind in [Kind::Reply, Kind::Required, Kind::Update] {
            if past.allows(kind, NOW) && decide(kind, waited(1.0), THERE) == Decision::Show {
                past.note(kind, NOW);
                shown.push(kind);
            }
        }
        assert_eq!(shown, [Kind::Reply, Kind::Required]);
    }
}
