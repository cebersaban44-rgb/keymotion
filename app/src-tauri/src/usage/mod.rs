//! Usage data (1.4.0 tracking skeleton; plan: Konu 1, 2 and 10 stage 2).
//!
//! A day is counted on this PC ([`tally`]) while the user allows it
//! ([`consent`]); when the day is over it waits in `usage-state.json`
//! until the Worker takes it ([`client`]). The last 100 events sent are
//! kept for "Show what was sent". Every event carries the device number
//! ([`identity`]).
//!
//! Turning usage data off stops counting at once and drops what was
//! counted but not sent.

pub mod client;
pub mod consent;
pub mod identity;
pub mod tally;

use consent::{Choice, Consent, Prompt};
use identity::Identity;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tally::{Event, Tally, MAX_EVENTS};
use ts_rs::TS;

/// Sent to the UI when replies to this PC's reports arrived (their count).
pub const EVENT_REPLIES: &str = "usage://replies";

const CONSENT_FILE: &str = "usage.json";
/// Today's counts, the finished days waiting and the sent log.
const STATE_FILE: &str = "usage-state.json";
const VERSION: u32 = 1;
/// Finished days kept while the Worker cannot be reached.
const MAX_PENDING_DAYS: usize = 14;
/// Events kept for "Show what was sent".
const SENT_KEPT: usize = 100;

/// One event that was sent, for "Show what was sent".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "UsageSent")]
pub struct Sent {
    /// When it was sent (ms since 1970).
    pub at_ms: f64,
    /// The day it counts for.
    pub day: String,
    pub event: Event,
}

/// What Settings › About shows.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "UsageStatus")]
pub struct Status {
    /// `KM-XXXX-XXXX`.
    pub device_number: String,
    pub choice: Choice,
    /// Counting and sending are on now.
    pub allowed: bool,
    /// Everything counted now was agreed to. `false` while only what an
    /// earlier wording named is counted (consent.rs), or nothing.
    pub counts_all: bool,
    pub prompt: Prompt,
    /// The Windows region (two letters), if known.
    pub region: Option<String>,
    /// Days counted but not sent yet.
    pub pending_days: u32,
    pub last_sent_ms: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct State {
    today: Option<Tally>,
    pending: Vec<Tally>,
    sent: VecDeque<Sent>,
    /// Reports sent from this PC: whether to ask for replies at all.
    reports: Vec<SentReport>,
    /// The newest reply already shown (its time), for "There's a reply".
    replies_seen_at: Option<String>,
}

/// A report sent from this PC (only what decides whether to ask for replies).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SentReport {
    id: u64,
    at_ms: f64,
    notify_supported: bool,
}

/// Replies are asked for while a report is younger than this (Konu 2.5b):
/// the Worker deletes it then. That a keyboard is supported now comes with
/// the inbox's messages, however long it takes.
const REPLIES_FOR_MS: f64 = 180.0 * 86_400_000.0;

/// One report and what we answered, for "Your reports".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "MyReport")]
pub struct MyReport {
    #[ts(type = "number")]
    pub id: u64,
    pub kind: String,
    /// When it was sent (ISO 8601).
    pub sent: String,
    /// `received`, `read`, `answered` or `solved`.
    pub status: String,
    pub replies: Vec<MyReply>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "MyReply")]
pub struct MyReply {
    pub text: String,
    /// ISO 8601.
    pub at: String,
    /// The version with the fix, for "solved".
    #[ts(optional)]
    pub solved_in: Option<String>,
    /// It asks something: an answer is awaited.
    #[serde(default)]
    pub asks: bool,
}

#[derive(Default)]
struct Inner {
    consent: Consent,
    state: State,
}

/// The app's usage state (managed by Tauri).
pub struct Usage {
    dir: Option<PathBuf>,
    identity: Identity,
    region: Option<String>,
    inner: Mutex<Inner>,
    /// The UI's language (`tr`, `en`, `ru`, `zh-CN`), as the UI last said.
    locale: Mutex<String>,
}

/// The fields every request repeats.
#[derive(Debug, Clone, Serialize)]
pub struct AppInfo {
    pub device: String,
    pub version: String,
    pub channel: &'static str,
    pub locale: String,
}

#[derive(Serialize)]
struct Batch<'a> {
    v: u8,
    #[serde(flatten)]
    app: &'a AppInfo,
    /// `yes` or `card` (consent.rs `basis`): the Worker drops card-only
    /// batches that come from where the question is asked.
    consent: &'static str,
    events: &'a [Event],
}

/// How a send went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing was waiting, or sending is off.
    Nothing,
    /// Everything waiting was taken.
    Sent(usize),
    /// The Worker could not be reached or is busy: try again later.
    Later,
}

/// Where this copy came from, as the Worker names it.
pub fn channel() -> &'static str {
    if crate::channel::store() {
        "store"
    } else if tauri::is_dev() {
        "dev"
    } else {
        "github"
    }
}

impl Usage {
    pub fn open(dir: Option<PathBuf>) -> Self {
        let identity = match &dir {
            Some(d) => identity::load(d),
            None => identity::without_folder(),
        };
        Self::with(dir, identity, consent::windows_region())
    }

    /// As kept, nothing made; `None` without a kept identity ([`identity::kept`]).
    pub fn open_kept(dir: &Path) -> Option<Self> {
        let identity = identity::kept(dir)?;
        Some(Self::with(Some(dir.to_path_buf()), identity, consent::windows_region()))
    }

    fn with(dir: Option<PathBuf>, identity: Identity, region: Option<String>) -> Self {
        let consent = dir.as_deref().and_then(|d: &Path| crate::settings::load(d, CONSENT_FILE, VERSION));
        let state: Option<State> = dir.as_deref().and_then(|d: &Path| crate::settings::load(d, STATE_FILE, VERSION));
        let inner = Inner { consent: consent.unwrap_or_default(), state: state.unwrap_or_default() };
        tracing::info!(device = %identity.number, source = ?identity.source, region = ?region, "usage: identity");
        Usage { dir, identity, region, inner: Mutex::new(inner), locale: Mutex::new("en".into()) }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn identity(&self) -> &Identity {
        &self.identity
    }

    pub fn locale(&self) -> String {
        self.locale.lock().map(|l| l.clone()).unwrap_or_else(|_| "en".into())
    }

    /// The UI's language; anything that is not a plain language tag is kept out.
    pub fn set_locale(&self, locale: &str) {
        let ok = matches!(locale.len(), 2 | 5)
            && locale.chars().enumerate().all(|(i, c)| match i {
                0 | 1 => c.is_ascii_lowercase(),
                2 => c == '-',
                _ => c.is_ascii_uppercase(),
            });
        if ok {
            if let Ok(mut l) = self.locale.lock() {
                *l = locale.to_string();
            }
        }
    }

    fn save<T: Serialize>(&self, file: &str, value: T) {
        if let Some(d) = &self.dir {
            if let Err(e) = crate::settings::save(d, file, VERSION, value) {
                tracing::warn!("{file} not saved: {e}");
            }
        }
    }

    fn save_state(&self, inner: &Inner) {
        self.save(STATE_FILE, &inner.state);
    }

    fn allowed(&self, inner: &Inner) -> bool {
        inner.consent.allowed(self.region.as_deref())
    }

    pub fn status(&self) -> Status {
        let inner = self.lock();
        Status {
            device_number: self.identity.number.clone(),
            choice: inner.consent.choice,
            allowed: self.allowed(&inner),
            counts_all: inner.consent.covers_all(self.region.as_deref()),
            prompt: inner.consent.prompt(self.region.as_deref()),
            region: self.region.clone(),
            pending_days: inner.state.pending.len() as u32,
            last_sent_ms: inner.state.sent.back().map(|s| s.at_ms),
        }
    }

    /// The user's answer, or the switch in Settings. Off drops what was
    /// counted but not sent.
    pub fn set_choice(&self, choice: Choice, now_ms: f64) {
        let mut inner = self.lock();
        inner.consent.choose(choice, now_ms);
        if choice == Choice::Off {
            inner.state.today = None;
            inner.state.pending.clear();
            self.save_state(&inner);
        }
        self.save(CONSENT_FILE, &inner.consent);
        tracing::info!(?choice, "usage: choice");
    }

    /// The one-time card (outside the asking countries) was shown.
    pub fn card_shown(&self) {
        let mut inner = self.lock();
        inner.consent.saw_card();
        self.save(CONSENT_FILE, &inner.consent);
    }

    /// "No" to the new wording, from someone who said yes to an earlier one:
    /// it goes on as they agreed.
    pub fn keep_as_it_was(&self) {
        let mut inner = self.lock();
        inner.consent.keep_as_it_was();
        self.save(CONSENT_FILE, &inner.consent);
        tracing::info!("usage: the earlier agreement stays");
    }

    /// Count something for `day` (local `YYYY-MM-DD`). Does nothing while
    /// usage data is off. A new day moves the last one to the waiting list.
    /// Only what the user agreed to is kept.
    pub fn note(&self, day: &str, f: impl FnOnce(&mut Tally)) {
        let mut inner = self.lock();
        if !self.allowed(&inner) {
            return;
        }
        self.roll(&mut inner, day);
        let all = inner.consent.covers_all(self.region.as_deref());
        let today = inner.state.today.get_or_insert_with(|| Tally::new(day));
        f(today);
        if !all {
            today.keep_to_the_first_wording();
        }
        self.save_state(&inner);
    }

    /// A new day moves the last one (if it counted anything or said the
    /// app ran) to the waiting list.
    fn roll(&self, inner: &mut Inner, day: &str) {
        if inner.state.today.as_ref().is_some_and(|t| t.day.as_str() < day) {
            let done = inner.state.today.take().expect("checked");
            inner.state.pending.push(done);
            let extra = inner.state.pending.len().saturating_sub(MAX_PENDING_DAYS);
            inner.state.pending.drain(..extra);
            self.save_state(inner);
        }
    }

    /// Send the finished days. `send` posts one JSON batch (tests pass a
    /// fake; the app [`client::post_json`]). Runs without holding the lock
    /// during requests.
    pub fn send_pending(
        &self,
        day: &str,
        app: &AppInfo,
        now_ms: f64,
        send: impl Fn(&str) -> Result<client::Reply, String>,
    ) -> Outcome {
        let (days, consent) = {
            let mut inner = self.lock();
            if !self.allowed(&inner) {
                return Outcome::Nothing;
            }
            self.roll(&mut inner, day);
            (inner.state.pending.clone(), inner.consent.basis())
        };
        if days.is_empty() {
            return Outcome::Nothing;
        }
        let mut done = 0;
        for tally in &days {
            let events = tally.events();
            for (i, chunk) in events.chunks(MAX_EVENTS).enumerate() {
                // Parts that went in an earlier try aren't sent twice.
                if (i as u32) < tally.sent_chunks {
                    continue;
                }
                // Turned off meanwhile, or the day dropped: stop here.
                if !self.still_waiting(&tally.day) {
                    self.finish(done, &days);
                    return Outcome::Nothing;
                }
                let body = serde_json::to_string(&Batch { v: 1, app, consent, events: chunk }).expect("plain data");
                match send(&body) {
                    Ok(r) if r.status == 200 => self.chunk_sent(&tally.day, chunk, now_ms),
                    Ok(r) if (400..500).contains(&r.status) && r.status != 429 => {
                        // The Worker will never take it (a bug on our side):
                        // drop it rather than send it forever. It still
                        // left this PC, so it is logged as sent.
                        tracing::warn!(status = r.status, body = %r.body.chars().take(200).collect::<String>(), "usage: batch refused");
                        self.chunk_sent(&tally.day, chunk, now_ms);
                    }
                    Ok(r) => {
                        tracing::debug!(status = r.status, "usage: try later");
                        self.finish(done, &days);
                        return Outcome::Later;
                    }
                    Err(e) => {
                        tracing::debug!("usage: not sent ({e})");
                        self.finish(done, &days);
                        return Outcome::Later;
                    }
                }
            }
            done += 1;
        }
        self.finish(done, &days);
        Outcome::Sent(done)
    }

    /// Sending is still on and `day` still waits.
    fn still_waiting(&self, day: &str) -> bool {
        let inner = self.lock();
        self.allowed(&inner) && inner.state.pending.iter().any(|p| p.day == day)
    }

    /// One part of `day` went: into the sent log at once (sending turned
    /// off before the day is done doesn't take back what went), and
    /// remembered, so a later try starts after it.
    fn chunk_sent(&self, day: &str, events: &[Event], now_ms: f64) {
        let mut inner = self.lock();
        if let Some(p) = inner.state.pending.iter_mut().find(|p| p.day == day) {
            p.sent_chunks += 1;
        }
        for event in events {
            inner.state.sent.push_back(Sent { at_ms: now_ms, day: day.to_string(), event: event.clone() });
        }
        let extra = inner.state.sent.len().saturating_sub(SENT_KEPT);
        inner.state.sent.drain(..extra);
        self.save_state(&inner);
    }

    /// The first `done` of `days` were sent: off the waiting list (their
    /// parts went into the sent log as they went, [`Self::chunk_sent`]).
    /// Days counted meanwhile stay.
    fn finish(&self, done: usize, days: &[Tally]) {
        if done == 0 {
            return;
        }
        let mut inner = self.lock();
        for tally in &days[..done] {
            let Some(i) = inner.state.pending.iter().position(|p| p.day == tally.day) else { continue };
            inner.state.pending.remove(i);
        }
        self.save_state(&inner);
    }

    fn note_report(&self, id: u64, notify_supported: bool) {
        let mut inner = self.lock();
        let at_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as f64)
            .unwrap_or_default();
        inner.state.reports.push(SentReport { id, at_ms, notify_supported });
        self.save_state(&inner);
    }

    /// Whether this PC has a report young enough to ask for replies.
    pub fn asks_replies(&self, now_ms: f64) -> bool {
        self.lock().state.reports.iter().any(|r| now_ms - r.at_ms < REPLIES_FOR_MS)
    }

    /// This PC's reports and our replies, from the Worker. Replies not shown
    /// yet are counted in the second value.
    pub fn my_reports(
        &self,
        post: impl Fn(&str) -> Result<client::Reply, String>,
    ) -> Result<(Vec<MyReport>, u32), String> {
        let body = serde_json::json!({ "device": self.identity.number, "key": self.identity.inbox_key }).to_string();
        let reply = post(&body)?;
        if reply.status != 200 {
            return Err(format!("http {}", reply.status));
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Row {
            report: u64,
            kind: String,
            sent: String,
            status: String,
            reply: Option<String>,
            answered: Option<String>,
            solved_in: Option<String>,
            /// 0 or 1.
            #[serde(default)]
            asks: Option<u8>,
        }
        #[derive(Deserialize)]
        struct Answer {
            items: Vec<Row>,
        }
        let rows = serde_json::from_str::<Answer>(&reply.body).map_err(|e| e.to_string())?.items;
        let mut out: Vec<MyReport> = Vec::new();
        for r in rows {
            if out.last().is_none_or(|l| l.id != r.report) {
                out.push(MyReport { id: r.report, kind: r.kind, sent: r.sent, status: r.status, replies: Vec::new() });
            }
            if let (Some(text), Some(at)) = (r.reply, r.answered) {
                let solved_in = r.solved_in.filter(|v| !v.is_empty());
                let asks = r.asks.unwrap_or(0) != 0;
                out.last_mut().expect("pushed").replies.push(MyReply { text, at, solved_in, asks });
            }
        }
        let seen = self.lock().state.replies_seen_at.clone().unwrap_or_default();
        let unseen = out.iter().flat_map(|r| &r.replies).filter(|p| p.at > seen).count() as u32;
        Ok((out, unseen))
    }

    /// The newest reply already seen (its time).
    pub fn replies_seen_at(&self) -> Option<String> {
        self.lock().state.replies_seen_at.clone()
    }

    /// The replies up to `at` (the newest shown) were seen.
    pub fn replies_seen(&self, at: &str) {
        let mut inner = self.lock();
        if inner.state.replies_seen_at.as_deref().is_none_or(|s| at > s) {
            inner.state.replies_seen_at = Some(at.to_string());
        }
        self.save_state(&inner);
    }

    /// "Delete my data": the Worker deletes this PC's reports, replies and
    /// e-mail address; here the counts not sent yet, the sent log and the
    /// list of reports go. The choice itself stays.
    pub fn forget(&self, post: impl Fn(&str) -> Result<client::Reply, String>) -> Result<u64, String> {
        let body = serde_json::json!({ "device": self.identity.number, "key": self.identity.inbox_key }).to_string();
        let reply = post(&body)?;
        if reply.status != 200 {
            return Err(format!("http {}", reply.status));
        }
        let deleted = serde_json::from_str::<serde_json::Value>(&reply.body)
            .ok()
            .and_then(|v| v["deleted"].as_u64())
            .unwrap_or(0);
        let mut inner = self.lock();
        inner.state = State::default();
        self.save_state(&inner);
        tracing::info!(deleted, "usage: data deleted on request");
        Ok(deleted)
    }

    /// The last events sent, newest first.
    pub fn sent(&self) -> Vec<Sent> {
        self.lock().state.sent.iter().rev().cloned().collect()
    }
}

/// A report as the user sends it from the report window (Konu 2.4).
#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "ReportDraft")]
pub struct ReportDraft {
    /// `problem`, `unsupported`, `firmware`, `crash`, `guide` or `translation`.
    pub kind: String,
    /// The full text the user saw in step 2.
    pub body: String,
    #[ts(optional)]
    pub model: Option<String>,
    #[ts(optional)]
    pub firmware: Option<String>,
    #[ts(optional)]
    pub fingerprint: Option<String>,
    #[ts(optional)]
    pub error_key: Option<String>,
    #[ts(optional)]
    pub email: Option<String>,
    pub notify_supported: bool,
}

/// The most text a report carries, in UTF-8 bytes: the Worker refuses a
/// longer one (services/keymotion-api `MAX_REPORT_BYTES`).
const REPORT_BODY_MAX: usize = 60 * 1024;
/// Added to a report cut to fit.
const REPORT_CUT: &str = "\n[cut to fit]";
/// Left free under [`REPORT_BODY_MAX`] when a report is cut.
const REPORT_CUT_MARGIN: usize = 64;

/// The report's text as sent: whole when it fits; otherwise cut at a
/// character, so that with [`REPORT_CUT`] added it stays [`REPORT_CUT_MARGIN`]
/// under the limit.
fn fit_report(mut body: String) -> String {
    if body.len() <= REPORT_BODY_MAX {
        return body;
    }
    let mut cut = REPORT_BODY_MAX - REPORT_CUT.len() - REPORT_CUT_MARGIN;
    while !body.is_char_boundary(cut) {
        cut -= 1;
    }
    body.truncate(cut);
    body.push_str(REPORT_CUT);
    body
}

/// Send a report. `Ok(id)`, or an error the UI words: `report offline`,
/// `report too many`, `report paused`, `report refused: …`.
pub fn send_report(
    usage: &Usage,
    draft: ReportDraft,
    locale: &str,
    post: impl Fn(&str) -> Result<client::Reply, String>,
) -> Result<u64, String> {
    let notify = draft.notify_supported;
    let body = fit_report(draft.body);
    let short = |v: Option<String>| v.map(|s| s.chars().take(120).collect::<String>()).filter(|s| !s.trim().is_empty());
    let json = serde_json::json!({
        "v": 1,
        "device": usage.identity().number,
        "version": env!("CARGO_PKG_VERSION"),
        "channel": channel(),
        "locale": locale,
        "inboxHash": usage.identity().inbox_hash(),
        "kind": draft.kind,
        "model": short(draft.model),
        "firmware": short(draft.firmware),
        "fingerprint": short(draft.fingerprint),
        "errorKey": short(draft.error_key),
        "body": body,
        "email": draft.email.filter(|e| !e.trim().is_empty()),
        "notifySupported": draft.notify_supported,
    });
    // The Worker refuses nulls for optional fields: leave them out.
    let json = match json {
        serde_json::Value::Object(m) => {
            serde_json::Value::Object(m.into_iter().filter(|(_, v)| !v.is_null()).collect())
        }
        v => v,
    };
    let reply = post(&json.to_string()).map_err(|e| format!("report offline: {e}"))?;
    match reply.status {
        200 => {
            let id =
                serde_json::from_str::<serde_json::Value>(&reply.body).ok().and_then(|v| v["id"].as_u64()).unwrap_or(0);
            tracing::info!(id, "report sent");
            usage.note_report(id, notify);
            Ok(id)
        }
        429 => Err("report too many".into()),
        503 if reply.body.contains("paused") => Err("report paused".into()),
        500..=599 => Err("report busy".into()),
        s => Err(format!("report refused: {s} {}", reply.body.chars().take(200).collect::<String>())),
    }
}

/// The app's usage state, for code that has no `AppHandle` (the device
/// actor): set once at start.
static GLOBAL: std::sync::OnceLock<std::sync::Arc<Usage>> = std::sync::OnceLock::new();

pub fn install(usage: std::sync::Arc<Usage>) {
    let _ = GLOBAL.set(usage);
}

/// Today's local date, `YYYY-MM-DD`.
pub fn today() -> String {
    crate::zones::now().date().to_string()
}

/// Count something for today (nothing while usage data is off or before
/// the app set it up).
pub fn record(f: impl FnOnce(&mut Tally)) {
    if let Some(u) = GLOBAL.get() {
        u.note(&today(), f);
    }
}

/// How long features run (live layers, previews): started when they show,
/// counted when they stop.
#[derive(Debug, Default)]
pub struct Stopwatch(std::collections::HashMap<kb_features::FeatureId, std::time::Instant>);

impl Stopwatch {
    pub fn start(&mut self, f: kb_features::FeatureId) {
        self.0.entry(f).or_insert_with(std::time::Instant::now);
    }

    pub fn stop(&mut self, f: kb_features::FeatureId) {
        if let Some(t) = self.0.remove(&f) {
            let secs = t.elapsed().as_secs();
            record(|tally| tally.note_feature(f, secs));
        }
    }
}

/// Replies to this PC's reports are first asked for this long after start:
/// someone who opens the app for a moment should get theirs too.
const REPLIES_AFTER: std::time::Duration = std::time::Duration::from_secs(15);
/// The day is first counted and sent this long after start.
const SEND_AFTER: std::time::Duration = std::time::Duration::from_secs(60);
/// Both again this often (the replies sooner after a failure).
const HOUR: std::time::Duration = std::time::Duration::from_secs(3600);

/// Count the day and send the finished ones: a minute after start, then
/// every hour. `now` looks at what is connected and how the app runs, and
/// gives what notes it (so a new day hears it too): in two steps, as the
/// second runs with the counts locked. `on_replies` gets
/// this PC's reports and replies, and how many replies weren't seen yet,
/// each time they are read ([`REPLIES_AFTER`] the start, then every hour).
pub fn spawn_sender<N: FnOnce(&mut Tally) + 'static>(
    usage: std::sync::Arc<Usage>,
    now: impl Fn() -> N + Send + 'static,
    on_replies: impl Fn(&[MyReport], u32) + Send + 'static,
) {
    use std::time::Instant;
    let now_ms = || {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as f64)
            .unwrap_or_default()
    };
    let spawned = std::thread::Builder::new().name("usage".into()).spawn(move || {
        let start = Instant::now();
        let (mut replies_at, mut send_at) = (start + REPLIES_AFTER, start + SEND_AFTER);
        let mut retry = crate::messages::Retry::default();
        loop {
            std::thread::sleep(replies_at.min(send_at).saturating_duration_since(Instant::now()));
            if Instant::now() >= replies_at {
                // Replies to this PC's reports (whatever the usage switch
                // says: the user asked for them by sending a report).
                let mut failed = false;
                if usage.asks_replies(now_ms()) {
                    match usage.my_reports(|body| client::post_json("/v1/inbox/mine", body)) {
                        Ok((reports, unseen)) => on_replies(&reports, unseen),
                        Err(e) => {
                            tracing::debug!("usage: replies not read ({e})");
                            // Refused (4xx) is an answer: the usual time.
                            failed = !e.starts_with("http 4");
                        }
                    }
                }
                replies_at = Instant::now() + retry.after(failed, HOUR);
            }
            if Instant::now() >= send_at {
                let day = today();
                usage.note(&day, now());
                let app = AppInfo {
                    device: usage.identity().number.clone(),
                    version: env!("CARGO_PKG_VERSION").to_string(),
                    channel: channel(),
                    locale: usage.locale(),
                };
                let outcome = usage.send_pending(&day, &app, now_ms(), |body| client::post_json("/v1/events", body));
                tracing::debug!(?outcome, "usage: send");
                send_at = Instant::now() + HOUR;
            }
        }
    });
    if let Err(e) = spawned {
        tracing::warn!("usage thread not started: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use client::Reply;
    use kb_features::FeatureId;
    use std::cell::RefCell;

    fn usage(region: &str) -> Usage {
        let dir = std::env::temp_dir().join(format!(
            "km-usage-{region}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Usage::with(Some(dir), Identity::from_secret(b"test pc", identity::Source::Seed), Some(region.into()))
    }

    fn app() -> AppInfo {
        AppInfo { device: "KM-TEST-0001".into(), version: "1.4.0".into(), channel: "dev", locale: "tr".into() }
    }

    fn ok() -> Result<Reply, String> {
        Ok(Reply { status: 200, body: r#"{"ok":true}"#.into() })
    }

    #[test]
    fn nothing_is_counted_before_yes_in_the_eu() {
        let u = usage("PL");
        u.note("2026-12-13", |t| t.note_page("lighting"));
        assert_eq!(u.status().prompt, Prompt::Ask);
        assert!(u.lock().state.today.is_none());
        u.set_choice(Choice::On, 1.0);
        u.note("2026-12-13", |t| t.note_page("lighting"));
        assert!(u.lock().state.today.is_some());
    }

    #[test]
    fn the_newer_counts_wait_until_their_wording_was_agreed_to() {
        use tally::{NoticeNote, RunNote, UpdateNote};
        let all = |t: &mut Tally| {
            t.note_page("lighting");
            t.note_update(UpdateNote::Found);
            t.note_notice(NoticeNote::Shown("reply"));
            t.note_run(RunNote::Tray);
        };
        let names = |u: &Usage| -> Vec<String> {
            let inner = u.lock();
            let today = inner.state.today.as_ref().expect("a day");
            today.events().into_iter().map(|e| e.name).collect()
        };
        let first = ["active", "pages"];
        let now = ["active", "pages", "update", "notice", "run"];
        // Yes to 1.4.0's question.
        for region in ["PL", "TR"] {
            let u = usage(region);
            u.lock().consent.choice = Choice::On;
            u.note("2026-12-13", all);
            assert_eq!(names(&u), first, "{region}: what they agreed to goes on");
            assert!(u.status().allowed && !u.status().counts_all);
            if region == "PL" {
                assert_eq!(u.status().prompt, Prompt::AskAgain);
                u.keep_as_it_was();
                u.note("2026-12-13", all);
                assert_eq!((names(&u), u.status().prompt), (first.map(String::from).to_vec(), Prompt::None));
                u.set_choice(Choice::On, 2.0);
            } else {
                assert_eq!(u.status().prompt, Prompt::CardAgain);
                u.card_shown();
            }
            u.note("2026-12-13", all);
            assert_eq!(names(&u), now, "{region}");
            assert!(u.status().counts_all && u.status().prompt == Prompt::None);
        }
    }

    #[test]
    fn a_finished_day_is_sent_once_and_logged() {
        let u = usage("TR");
        u.card_shown();
        u.note("2026-12-12", |t| t.note_feature(FeatureId::Focus, 600));
        let bodies = RefCell::new(Vec::new());
        let send = |b: &str| {
            bodies.borrow_mut().push(b.to_string());
            ok()
        };
        assert_eq!(u.send_pending("2026-12-12", &app(), 5.0, send), Outcome::Nothing, "the day is not over");
        assert_eq!(u.send_pending("2026-12-13", &app(), 5.0, send), Outcome::Sent(1));
        assert_eq!(u.send_pending("2026-12-13", &app(), 6.0, send), Outcome::Nothing, "sent once");
        let body: serde_json::Value = serde_json::from_str(&bodies.borrow()[0]).unwrap();
        assert_eq!(body["v"], 1);
        assert_eq!(body["device"], "KM-TEST-0001");
        assert_eq!(body["events"][1]["feature"], "focus");
        let sent = u.sent();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0].day, "2026-12-12");
        assert_eq!(u.status().last_sent_ms, Some(5.0));
    }

    #[test]
    fn offline_days_wait_and_off_drops_them() {
        let u = usage("TR");
        u.card_shown();
        u.note("2026-12-11", |t| t.note_page("keymap"));
        u.note("2026-12-12", |t| t.note_page("macros"));
        let offline = |_: &str| Err::<Reply, String>("offline".into());
        assert_eq!(u.send_pending("2026-12-13", &app(), 1.0, offline), Outcome::Later);
        assert_eq!(u.status().pending_days, 2);
        let busy = |_: &str| Ok(Reply { status: 503, body: String::new() });
        assert_eq!(u.send_pending("2026-12-13", &app(), 1.0, busy), Outcome::Later);
        assert_eq!(u.status().pending_days, 2);
        u.set_choice(Choice::Off, 2.0);
        assert_eq!(u.status().pending_days, 0);
        assert!(!u.status().allowed);
        assert_eq!(u.send_pending("2026-12-13", &app(), 3.0, |_: &str| ok()), Outcome::Nothing);
    }

    #[test]
    fn turning_off_stops_a_send_and_parts_sent_are_not_sent_again() {
        let u = usage("TR");
        u.card_shown();
        u.note("2026-12-11", |t| {
            // 1 + 40 pages + 20 errors: 61 events, two parts.
            for i in 0..40 {
                t.note_page(&format!("page{i}"));
            }
            for i in 0..20 {
                t.note_error(&format!("err.e{i}"));
            }
        });
        u.note("2026-12-12", |t| t.note_page("keymap"));
        // First part goes, the second fails: the day waits with one part sent.
        let calls = RefCell::new(Vec::<String>::new());
        let flaky = |b: &str| {
            calls.borrow_mut().push(b.to_string());
            if calls.borrow().len() == 1 {
                ok()
            } else {
                Err::<Reply, String>("offline".into())
            }
        };
        assert_eq!(u.send_pending("2026-12-13", &app(), 1.0, flaky), Outcome::Later);
        let first: serde_json::Value = serde_json::from_str(&calls.borrow()[0]).unwrap();
        assert_eq!(first["consent"], "card");
        assert_eq!(first["events"].as_array().unwrap().len(), MAX_EVENTS);
        let rest = RefCell::new(Vec::<usize>::new());
        let counting = |b: &str| {
            let v: serde_json::Value = serde_json::from_str(b).unwrap();
            rest.borrow_mut().push(v["events"].as_array().unwrap().len());
            ok()
        };
        assert_eq!(u.send_pending("2026-12-13", &app(), 2.0, counting), Outcome::Sent(2));
        assert_eq!(rest.borrow()[0], 61 - MAX_EVENTS, "only the part not sent yet");
        // Turned off while sending: nothing after that goes.
        u.set_choice(Choice::On, 3.0);
        u.note("2026-12-13", |t| t.note_page("macros"));
        u.note("2026-12-14", |t| t.note_page("screen"));
        let stopper = |_: &str| {
            u.set_choice(Choice::Off, 4.0);
            ok()
        };
        let sent_before = u.sent().len();
        u.send_pending("2026-12-15", &app(), 5.0, stopper);
        assert_eq!(u.status().pending_days, 0);
        assert!(u.sent().len() <= sent_before + 2, "at most the one part already in flight is logged");
    }

    #[test]
    fn every_part_that_went_is_logged_once() {
        let u = usage("TR");
        u.card_shown();
        // 1 + 40 pages + 20 errors: 61 events, two parts.
        let busy_day = |t: &mut Tally| {
            for i in 0..40 {
                t.note_page(&format!("page{i}"));
            }
            for i in 0..20 {
                t.note_error(&format!("err.e{i}"));
            }
        };
        u.note("2026-12-11", busy_day);
        // The first part goes, then sending is turned off: what went shows.
        let stopper = |_: &str| {
            u.set_choice(Choice::Off, 2.0);
            ok()
        };
        assert_eq!(u.send_pending("2026-12-12", &app(), 1.0, stopper), Outcome::Nothing);
        let sent = u.sent();
        assert_eq!(sent.len(), MAX_EVENTS, "the part that went");
        assert!(sent.iter().all(|s| s.day == "2026-12-11" && s.at_ms == 1.0));

        // A day sent in two tries: every event once.
        u.set_choice(Choice::On, 3.0);
        u.note("2026-12-12", busy_day);
        let calls = std::cell::Cell::new(0);
        let flaky = |_: &str| {
            calls.set(calls.get() + 1);
            if calls.get() == 1 {
                ok()
            } else {
                Err::<Reply, String>("offline".into())
            }
        };
        assert_eq!(u.send_pending("2026-12-13", &app(), 4.0, flaky), Outcome::Later);
        let of_day = |at: f64| u.sent().iter().filter(|s| s.day == "2026-12-12" && s.at_ms == at).count();
        assert_eq!(of_day(4.0), MAX_EVENTS);
        assert_eq!(u.send_pending("2026-12-13", &app(), 5.0, |_: &str| ok()), Outcome::Sent(1));
        assert_eq!((of_day(4.0), of_day(5.0)), (MAX_EVENTS, 61 - MAX_EVENTS));
        assert_eq!(u.sent().len(), SENT_KEPT, "the oldest go past the limit");
    }

    #[test]
    fn a_long_report_is_cut_to_what_the_worker_takes() {
        // The Worker's limit (validate.ts `MAX_REPORT_BYTES`), in UTF-8 bytes.
        const WORKER_MAX: usize = 60 * 1024;
        let u = usage("TR");
        let draft = |body: String| ReportDraft {
            kind: "problem".into(),
            body,
            model: None,
            firmware: None,
            fingerprint: None,
            error_key: None,
            email: None,
            notify_supported: false,
        };
        let sent = RefCell::new(String::new());
        let post = |b: &str| {
            let v: serde_json::Value = serde_json::from_str(b).unwrap();
            *sent.borrow_mut() = v["body"].as_str().unwrap().to_string();
            Ok(Reply { status: 200, body: r#"{"ok":true,"id":1}"#.into() })
        };
        // Just over the limit, in characters of one to four bytes.
        for unit in ["a", "ş", "中", "🙂", "a中"] {
            send_report(&u, draft(unit.repeat(WORKER_MAX / unit.len() + 1)), "tr", post).unwrap();
            let body = sent.borrow();
            assert!(body.len() <= WORKER_MAX - REPORT_CUT_MARGIN, "{unit}: {}", body.len());
            assert!(body.ends_with(REPORT_CUT), "{unit}");
            assert!(body.len() > WORKER_MAX - REPORT_CUT_MARGIN - REPORT_CUT.len() - 4, "cut no shorter than needed");
        }
        // Up to the limit, whole; one byte over, cut.
        let whole = "a".repeat(WORKER_MAX);
        send_report(&u, draft(whole.clone()), "tr", post).unwrap();
        assert_eq!(*sent.borrow(), whole);
        send_report(&u, draft("a".repeat(WORKER_MAX + 1)), "tr", post).unwrap();
        assert!(sent.borrow().len() <= WORKER_MAX && sent.borrow().ends_with(REPORT_CUT));
    }

    #[test]
    fn a_refused_batch_is_dropped_not_retried_forever() {
        let u = usage("TR");
        u.card_shown();
        u.note("2026-12-12", |t| t.note_page("keymap"));
        let refused = |_: &str| Ok(Reply { status: 400, body: r#"{"ok":false,"error":"event name"}"#.into() });
        assert_eq!(u.send_pending("2026-12-13", &app(), 1.0, refused), Outcome::Sent(1));
        assert_eq!(u.status().pending_days, 0);
    }

    #[test]
    fn a_report_carries_the_number_and_the_key_hash_not_the_key() {
        let u = usage("PL");
        let seen = RefCell::new(String::new());
        let draft = ReportDraft {
            kind: "problem".into(),
            body: "Lights stay off".into(),
            model: Some("AJAZZ AK980 PRO".into()),
            firmware: None,
            fingerprint: None,
            error_key: Some("err.save".into()),
            email: Some("  ".into()),
            notify_supported: false,
        };
        let post = |b: &str| {
            *seen.borrow_mut() = b.to_string();
            Ok(Reply { status: 200, body: r#"{"ok":true,"id":7}"#.into() })
        };
        assert_eq!(send_report(&u, draft.clone(), "tr", post), Ok(7), "reports go even while usage data is off");
        let body: serde_json::Value = serde_json::from_str(&seen.borrow()).unwrap();
        assert_eq!(body["device"], u.identity().number);
        assert_eq!(body["inboxHash"], u.identity().inbox_hash());
        assert!(!seen.borrow().contains(&u.identity().inbox_key));
        assert!(body.get("email").is_none() && body.get("firmware").is_none(), "empty fields are left out");
        let busy = |_: &str| Ok(Reply { status: 429, body: String::new() });
        assert_eq!(send_report(&u, draft.clone(), "tr", busy), Err("report too many".into()));
        let offline = |_: &str| Err::<Reply, String>("no route".into());
        assert!(send_report(&u, draft, "tr", offline).unwrap_err().starts_with("report offline"));
    }

    /// The real thing, by hand: `cargo test -p keymotion live_staging -- --ignored`.
    /// Windows' HTTP client, the user agent and the staging Worker together.
    #[test]
    #[ignore = "talks to the staging Worker over the internet"]
    fn live_staging_report_and_events() {
        let u = usage("PL");
        let draft = ReportDraft {
            kind: "problem".into(),
            body: "Staging check from the app's own HTTP client (cargo test live_staging), please ignore.".into(),
            model: None,
            firmware: None,
            fingerprint: None,
            error_key: Some("err.generic".into()),
            email: None,
            notify_supported: false,
        };
        let sent = send_report(&u, draft, "tr", |b| client::post_json("/v1/reports", b));
        assert!(sent.is_ok(), "{sent:?}");
        let batch = format!(
            r#"{{"v":1,"device":"{}","version":"{}","channel":"dev","locale":"tr","consent":"yes","events":[{{"name":"active","value":"none"}}]}}"#,
            u.identity().number,
            env!("CARGO_PKG_VERSION")
        );
        let r = client::post_json("/v1/events", &batch).expect("reached the Worker");
        assert_eq!(r.status, 200, "{}", r.body);
    }

    #[test]
    fn replies_are_grouped_counted_and_forgotten() {
        let u = usage("TR");
        u.card_shown();
        u.note("2026-12-12", |t| t.note_page("keymap"));
        let now = 1_000_000_000_000.0;
        assert!(!u.asks_replies(now), "no report, no question");
        u.note_report(3, false);
        assert!(u.asks_replies(now + 1000.0));
        let body = r#"{"ok":true,"items":[
            {"report":3,"kind":"problem","sent":"2026-12-13T00:00:00Z","status":"solved","reply":"Looking","answered":"2026-12-13T01:00:00Z","solvedIn":null,"asks":1},
            {"report":3,"kind":"problem","sent":"2026-12-13T00:00:00Z","status":"solved","reply":"Fixed","answered":"2026-12-13T02:00:00Z","solvedIn":"1.4.1"},
            {"report":4,"kind":"unsupported","sent":"2026-12-13T03:00:00Z","status":"received","reply":null,"answered":null,"solvedIn":null}]}"#;
        let mine = |_: &str| Ok(Reply { status: 200, body: body.into() });
        let (list, unseen) = u.my_reports(mine).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].replies.len(), 2);
        assert_eq!(list[0].replies[1].solved_in.as_deref(), Some("1.4.1"));
        assert!(list[0].replies[0].asks && !list[0].replies[1].asks);
        assert!(list[1].replies.is_empty());
        assert_eq!(unseen, 2);
        u.replies_seen("2026-12-13T02:00:00Z");
        assert_eq!(u.my_reports(mine).unwrap().1, 0);
        let gone = |b: &str| {
            assert!(b.contains(&u.identity().inbox_key), "the key itself proves the PC");
            Ok(Reply { status: 200, body: r#"{"ok":true,"deleted":2}"#.into() })
        };
        assert_eq!(u.forget(gone), Ok(2));
        assert!(!u.asks_replies(now + 1000.0));
        assert_eq!(u.status().pending_days, 0);
        assert!(u.sent().is_empty());
        assert!(u.status().allowed, "the choice stays");
    }

    /// `usage-state.json` as 1.4.2 reads it: its own structs and lists
    /// (usage/tally.rs, usage/mod.rs and kb-features at 66a5e292).
    #[allow(dead_code)]
    mod v1_4_2 {
        use serde::Deserialize;
        use std::collections::{BTreeMap, BTreeSet, VecDeque};

        #[derive(Default, Deserialize)]
        #[serde(rename_all = "camelCase", default)]
        pub struct State {
            pub today: Option<Tally>,
            pub pending: Vec<Tally>,
            pub sent: VecDeque<super::Sent>,
            pub reports: Vec<SentReport>,
            pub replies_seen_at: Option<String>,
        }

        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub struct SentReport {
            pub id: u64,
            pub at_ms: f64,
            pub notify_supported: bool,
        }

        #[derive(Default, Deserialize)]
        #[serde(rename_all = "camelCase", default)]
        pub struct Tally {
            pub day: String,
            pub keyboard: Keyboard,
            pub features: BTreeMap<FeatureId, u64>,
            pub pages: BTreeSet<String>,
            pub errors: BTreeMap<String, u32>,
            pub writes: BTreeMap<String, u32>,
            pub unsupported: BTreeSet<String>,
            pub connections: BTreeSet<Connection>,
            pub conflicts: BTreeSet<Conflict>,
            pub firmware_question: BTreeSet<String>,
            pub updates: BTreeSet<String>,
            pub crashes: BTreeSet<String>,
            pub resources: Option<String>,
            pub seen: BTreeSet<String>,
            pub feature_map: BTreeSet<(FeatureId, String)>,
            pub feature_off: BTreeSet<(FeatureId, Reason)>,
            pub guide_steps: BTreeSet<(FeatureId, String)>,
            pub inbox: BTreeSet<(String, String)>,
            pub sent_chunks: u32,
        }

        #[derive(Default, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub enum Keyboard {
            #[default]
            None,
            Unknown,
            Known,
        }

        #[derive(PartialEq, Eq, PartialOrd, Ord, Deserialize)]
        #[serde(rename_all = "kebab-case")]
        pub enum Connection {
            Usb,
            Dongle,
            Bluetooth,
        }

        #[derive(PartialEq, Eq, PartialOrd, Ord, Deserialize)]
        #[serde(rename_all = "kebab-case")]
        pub enum Conflict {
            AjazzDriver,
            Signalrgb,
            Openrgb,
        }

        #[derive(PartialEq, Eq, PartialOrd, Ord, Deserialize)]
        #[serde(rename_all = "kebab-case")]
        pub enum Reason {
            Untested,
            Unsupported,
            Connection,
            NoResponse,
            Conflict,
            Paused,
            Error,
        }

        #[derive(PartialEq, Eq, PartialOrd, Ord, Deserialize)]
        pub enum FeatureId {
            #[serde(rename = "lighting.effect")]
            LightingEffect,
            #[serde(rename = "lighting.per-key")]
            LightingPerKey,
            #[serde(rename = "lighting.preview")]
            LightingPreview,
            #[serde(rename = "mirror")]
            Mirror,
            #[serde(rename = "calibration")]
            Calibration,
            #[serde(rename = "keymap")]
            Keymap,
            #[serde(rename = "macros")]
            Macros,
            #[serde(rename = "screen.picture")]
            ScreenPicture,
            #[serde(rename = "screen.live")]
            ScreenLive,
            #[serde(rename = "clock")]
            Clock,
            #[serde(rename = "battery")]
            Battery,
            #[serde(rename = "profiles")]
            Profiles,
            #[serde(rename = "profiles.by-app")]
            ProfilesByApp,
            #[serde(rename = "focus")]
            Focus,
            #[serde(rename = "gauges")]
            Gauges,
            #[serde(rename = "music")]
            Music,
            #[serde(rename = "reminders")]
            Reminders,
            #[serde(rename = "calendar")]
            Calendar,
            #[serde(rename = "games")]
            Games,
            #[serde(rename = "agents")]
            Agents,
            #[serde(rename = "backup.restore")]
            BackupRestore,
            #[serde(rename = "keyboard.settings")]
            KeyboardSettings,
        }
    }

    /// 1.4.2 reads this file whole or not at all, the list of reports with
    /// it: every feature it doesn't know is kept where it doesn't look.
    #[test]
    fn the_version_before_reads_the_file() {
        use kb_features::Reason;
        // What `actions` among the features did to it.
        let before = serde_json::from_str::<v1_4_2::Tally>(r#"{"features":{"focus":60,"actions":5}}"#);
        assert!(before.is_err());

        let u = usage("TR");
        u.card_shown();
        u.note_report(3, true);
        for day in ["2026-12-12", "2026-12-13"] {
            u.note(day, |t| {
                t.note_keyboard(tally::Keyboard::Known);
                t.note_connection(tally::Connection::Usb);
                t.note_run(tally::RunNote::Tray);
                for &f in FeatureId::ALL {
                    t.note_feature(f, 60);
                    t.note_feature_state(f, "ajazz-ak980-pro/1.07/usb:on");
                    t.note_feature_off(f, Reason::Untested);
                    t.note_guide_step(f, "ajazz-ak980-pro/1.07:keymap:worked");
                }
            });
        }
        let dir = u.dir.clone().unwrap();
        let then: v1_4_2::State = crate::settings::load(&dir, STATE_FILE, VERSION).expect("1.4.2 reads it");
        assert_eq!(then.reports.iter().map(|r| r.id).collect::<Vec<_>>(), [3], "its replies are still asked for");
        assert_eq!(then.pending.len(), 1);
        for day in then.pending.iter().chain(&then.today) {
            let counts = [day.features.len(), day.feature_map.len(), day.feature_off.len(), day.guide_steps.len()];
            assert_eq!(counts, [22; 4], "every feature it knows, {}", day.day);
        }
        // Nothing of it is lost here.
        let again =
            Usage::with(Some(dir), Identity::from_secret(b"test pc", identity::Source::Seed), Some("TR".into()));
        let (kept, now) = (again.lock(), u.lock());
        assert_eq!((&kept.state.today, &kept.state.pending), (&now.state.today, &now.state.pending));
        assert_eq!(kept.state.today.as_ref().unwrap().by_feature.used.len(), FeatureId::ALL.len());
    }

    #[test]
    fn the_state_survives_a_restart() {
        let u = usage("TR");
        u.card_shown();
        u.note("2026-12-12", |t| t.note_page("keymap"));
        let dir = u.dir.clone();
        drop(u);
        let again = Usage::with(dir, Identity::from_secret(b"test pc", identity::Source::Seed), Some("TR".into()));
        assert!(again.status().allowed);
        assert_eq!(again.lock().state.today.as_ref().unwrap().pages.len(), 1);
        assert_eq!(again.lock().state.today.as_ref().unwrap().day, "2026-12-12");
    }
}
