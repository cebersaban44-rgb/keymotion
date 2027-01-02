//! Hatırlatıcı (phase C, fourth source): reminders that go off once, every
//! day at a time, or every few minutes in working hours.
//!
//! Owner's choices (2026-11-11, after the preview in the chat):
//! * The light always shows: a wave of the reminder's colour sweeps over the
//!   keyboard twice (`LightLayer::Nudges`, RAM only, no live mode needed).
//! * A card (the time large, the title, when it comes again) goes on the
//!   screen only when the reminder asks for one, the live mode is on, no
//!   meeting's card holds the screen and the budget has an upload now. A
//!   late reminder means nothing, so its card never waits: the light alone
//!   goes off. The card stays `stay_min` (2), then what was under it comes
//!   back. Order: calendar → reminder → focus timer → song → own picture.
//! * The wave comes first, the card after it: the upload takes the cable, and
//!   no light moves meanwhile (light_first.rs).
//! * Repeating reminders wait while nobody is at the computer (no input for
//!   5 minutes, which a locked screen also gives) and count again from the
//!   return. Timed ones go off anyway.
//! * The card shows absolute times only, so it never goes stale.
//! * An AI agent may set one too, if the user lets it (agent/mod.rs): once,
//!   always with a notification (the user didn't set it and couldn't tell
//!   what the wave is about), without card or sound, and gone from the list
//!   when it went off. No wave where each light counts: those are the user's.
//! * A Windows notification comes too when the user turns it on, and always
//!   while the keyboard is not on the USB cable (the keys cannot light up).
//!   It says why when the reminder's card could not go on the screen.
//!
//! Titles are the user's own words: they are not logged.

use crate::device::{DeviceHandle, LightLayer, LiveFrame, Request};
use crate::dto::{
    AlertLightsInfo, AlertLightsState, CardSkip, CardSkipReason, Connection, Reminder, ReminderCard, ReminderInfo,
    ReminderSettings, ReminderState, ReminderWhen,
};
use crate::light_first::Moment;
use crate::live::{now_ms, LiveHandle};
use crate::notify;
use crate::pomodoro::{play_sound, KeyMap};
use crate::settings;
use jiff::civil::{Date, DateTime, Time};
use jiff::tz::{AmbiguousOffset, TimeZone};
use jiff::{Timestamp, ToSpan};
use kb_protocol::sonix::{level_factor, Rgb};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

/// Why a reminder's card cannot go on the screen now, `None` if it can.
/// Away from the USB cable the upload would fail and be dropped when the
/// card's time ends, so it is not tried (K5).
fn card_skip_reason(
    cards_on: bool,
    live_on: bool,
    on_cable: bool,
    meeting: bool,
    budget: bool,
) -> Option<CardSkipReason> {
    if !cards_on {
        Some(CardSkipReason::CardsOff)
    } else if !live_on {
        Some(CardSkipReason::LiveOff)
    } else if !on_cable {
        Some(CardSkipReason::NoCable)
    } else if meeting {
        Some(CardSkipReason::Meeting)
    } else if !budget {
        Some(CardSkipReason::Budget)
    } else {
        None
    }
}

/// The notification's words: the reminder's note, that today's lights are used
/// up, and why its picture didn't come, each on its own line.
fn notice_body(note: &str, full: Option<&str>, no_picture: Option<&str>) -> String {
    [Some(note), full, no_picture].into_iter().flatten().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n")
}

/// Live mode source id of the reminder cards.
pub const SOURCE: &str = "reminder";
pub const EVENT_REMINDERS: &str = "reminders";
pub const EVENT_REMINDER_CARD: &str = "reminder-card";
const FILE: &str = "reminders.json";
const VERSION: u32 = 1;

const MINUTE_MS: f64 = 60_000.0;
const DAY_MIN: u16 = 24 * 60;
/// A reminder missed while the app was closed or the PC slept still goes
/// off this late; later, it is skipped.
const GRACE_MS: f64 = 10.0 * MINUTE_MS;
/// No input this long: nobody is at the computer.
const AWAY_MS: u64 = 5 * 60_000;
/// The wave: one pass from left to right, twice.
const PASS_MS: f64 = 1_500.0;
const PASSES: f64 = 2.0;
/// Width of the wave's band, as a share of the keyboard's width.
const WAVE_WIDTH: f32 = 0.10;
/// A card left from before the start goes this soon.
const BACK_AFTER: Duration = Duration::from_secs(5);
/// "Klavyede 1 dk göster": the tried card stays this long.
const TRY_CARD_BACK: Duration = Duration::from_secs(60);
const TICK: Duration = Duration::from_secs(1);
const TICK_WAVE: Duration = Duration::from_millis(33);
/// The user's own. Agents' are counted apart ([`AGENT_WAITING`]): neither
/// takes the other's room.
const MAX_REMINDERS: usize = 20;
/// Reminders of agents that may wait at a time, all agents together.
pub const AGENT_WAITING: usize = 5;
/// Agents' reminders nobody was there for stay in the list; of more than so
/// many the oldest go.
const AGENT_MISSED: usize = 10;
/// The colour of their wave.
const AGENT_COLOR: Rgb = [255, 176, 32];
const MAX_TITLE: usize = 40;
const MAX_NOTE: usize = 60;

// ----------------------------------------------------------------- stored

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Stored {
    settings: ReminderSettings,
    reminders: Vec<Reminder>,
    /// When each reminder last went off (or was saved): a timed one goes
    /// off once per time, also across a restart.
    fired: HashMap<String, f64>,
}

fn kind_of(when: &ReminderWhen) -> &'static str {
    match when {
        ReminderWhen::Once { .. } => "once",
        ReminderWhen::Daily { .. } => "daily",
        ReminderWhen::Every { .. } => "every",
    }
}

/// The user's reminder, checked: a title, a sane time. Errors are words the
/// UI looks up.
fn clean(mut r: Reminder, now: f64) -> Result<Reminder, String> {
    r.title = r.title.trim().chars().take(MAX_TITLE).collect();
    if r.title.is_empty() {
        return Err("title empty".into());
    }
    r.note = r.note.trim().chars().take(MAX_NOTE).collect();
    r.when = match r.when {
        ReminderWhen::Once { at } => {
            if !at.is_finite() || at <= 0.0 {
                return Err("bad time".into());
            }
            // The pages know minutes: one saved within its own minute goes off
            // at once ([`RemindersHandle::save_reminder`]).
            if r.enabled && at + MINUTE_MS <= now {
                return Err("time passed".into());
            }
            ReminderWhen::Once { at }
        }
        ReminderWhen::Daily { minute, days } => {
            let days = days & 0x7F;
            if minute >= DAY_MIN || days == 0 {
                return Err("bad time".into());
            }
            ReminderWhen::Daily { minute, days }
        }
        ReminderWhen::Every { every, from, to, days } => {
            let days = days & 0x7F;
            if !(5..=240).contains(&every) || from >= to || to > DAY_MIN || days == 0 {
                return Err("bad time".into());
            }
            ReminderWhen::Every { every, from, to, days }
        }
    };
    Ok(r)
}

/// A reminder as agents see it: one that agents set.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentReminder {
    pub id: String,
    pub title: String,
    pub at_ms: f64,
    /// Who set it, by its own word.
    pub agent: String,
}

/// Those that wait at `now`. One whose time went by while reminders were off
/// waits for nothing.
fn of_agents(list: &[Reminder], now: f64) -> Vec<AgentReminder> {
    let mut out: Vec<AgentReminder> = list
        .iter()
        .filter(|r| r.enabled)
        .filter_map(|r| match (&r.by, &r.when) {
            (Some(agent), ReminderWhen::Once { at }) if *at + GRACE_MS > now => {
                Some(AgentReminder { id: r.id.clone(), title: r.title.clone(), at_ms: *at, agent: agent.clone() })
            }
            _ => None,
        })
        .collect();
    out.sort_by(|a, b| a.at_ms.total_cmp(&b.at_ms));
    out
}

/// Put an agent's reminder in `stored`, for `at`. `None`: as many as may wait
/// do already.
fn add_of_agent(stored: &mut Stored, title: &str, at: f64, agent: &str, now: f64) -> Option<AgentReminder> {
    if of_agents(&stored.reminders, now).len() >= AGENT_WAITING {
        return None;
    }
    let id = (0..).map(|n| format!("a{:x}{n}", now as u64)).find(|id| stored.reminders.iter().all(|r| r.id != *id))?;
    stored.reminders.push(Reminder {
        id: id.clone(),
        title: title.to_string(),
        color: AGENT_COLOR,
        when: ReminderWhen::Once { at },
        card: false,
        by: Some(agent.to_string()),
        ..Reminder::default()
    });
    stored.fired.insert(id.clone(), now);
    Some(AgentReminder { id, title: title.to_string(), at_ms: at, agent: agent.to_string() })
}

/// Take an agent's reminder that waits out of `stored`: whether it was there.
/// One of the user's own, or one they have changed, is not there for an agent;
/// nor is one that was missed, which only the user has not seen yet.
fn cancel_of_agent(stored: &mut Stored, id: &str) -> bool {
    let before = stored.reminders.len();
    stored.reminders.retain(|r| r.by.is_none() || !r.enabled || r.id != id);
    let gone = stored.reminders.len() < before;
    if gone {
        stored.fired.remove(id);
    }
    gone
}

/// Agents' reminders that `came` leave the list: nobody would tidy it up after
/// them. One that was missed (the PC asleep, Keymotion closed) stays there, as
/// the user's own does: it is how they learn of it.
fn drop_done_of_agents(stored: &mut Stored, came: &[String]) {
    let Stored { reminders, fired, .. } = stored;
    let at = |r: &Reminder| if let ReminderWhen::Once { at } = r.when { at } else { 0.0 };
    let mut missed: Vec<(f64, String)> = reminders
        .iter()
        .filter(|r| r.by.is_some() && !r.enabled && !came.contains(&r.id))
        .map(|r| (at(r), r.id.clone()))
        .collect();
    missed.sort_by(|a, b| b.0.total_cmp(&a.0));
    missed.truncate(AGENT_MISSED);
    reminders.retain(|r| {
        let keep = r.by.is_none() || r.enabled || missed.iter().any(|(_, id)| *id == r.id);
        if !keep {
            fired.remove(&r.id);
        }
        keep
    });
}

/// The user's own reminders go (a backup brings others); what agents set
/// stays.
fn drop_own(stored: &mut Stored) {
    let Stored { reminders, fired, .. } = stored;
    reminders.retain(|r| r.by.is_some());
    fired.retain(|id, _| reminders.iter().any(|r| r.id == *id));
}

/// A reminder's title where it stands alone (the menu beside the clock, the
/// lights on the keys), with the agent that set it.
pub fn title_of(words: &crate::dto::AgentWords, title: &str, by: Option<&str>) -> String {
    match by {
        Some(agent) => format!("{}: {title}", crate::alert_lights::agent_name(words, agent)),
        None => title.to_string(),
    }
}

/// The line under an agent's reminder in its notification: the words above it
/// are an agent's, not Keymotion's.
fn agent_line(texts: &crate::dto::TrayTexts, agent: &str) -> String {
    let agent = crate::alert_lights::agent_name(&texts.agent_words, agent);
    crate::i18n::fill(&texts.locale, &texts.reminder_by_agent, &[("agent", agent)])
}

/// When the clock shows `minute` (after midnight) today, or on `date`; `None`
/// for a day or a time there is not (30 February, a skipped hour).
pub fn at_clock(tz: &TimeZone, now: f64, date: Option<(i16, i8, i8)>, minute: u16) -> Option<f64> {
    let day = match date {
        Some((y, m, d)) => Date::new(y, m, d).ok()?,
        None => date_of(tz, now)?,
    };
    at_minute(tz, day, minute)
}

/// Since when a saved reminder counts: its times up to then are over. That is
/// now, but for a one-time reminder saved within its own minute, which goes off
/// then. `fired`: when it last went off, so that turning one on again right
/// after that doesn't repeat it.
fn counts_from(when: &ReminderWhen, now: f64, fired: Option<f64>) -> f64 {
    match *when {
        ReminderWhen::Once { at } if at <= now && now < at + MINUTE_MS && fired != Some(at) => at - 1.0,
        _ => now,
    }
}

// --------------------------------------------------------------- schedule

fn date_of(tz: &TimeZone, ms: f64) -> Option<Date> {
    Some(tz.to_datetime(Timestamp::from_millisecond(ms as i64).ok()?).date())
}

/// The first time a wall clock shows `t`; none when a clock change skips it.
fn earliest(tz: &TimeZone, t: DateTime) -> Option<Timestamp> {
    let at = tz.to_ambiguous_timestamp(t);
    match at.offset() {
        AmbiguousOffset::Gap { .. } => None,
        _ => at.earlier().ok(),
    }
}

/// `minute` (after midnight; 1440 is the next midnight) of `day`, local.
fn at_minute(tz: &TimeZone, day: Date, minute: u16) -> Option<f64> {
    let m = minute.min(DAY_MIN);
    let t = if m == DAY_MIN {
        day.tomorrow().ok()?.to_datetime(Time::midnight())
    } else {
        day.to_datetime(Time::new((m / 60) as i8, (m % 60) as i8, 0, 0).ok()?)
    };
    earliest(tz, t).map(|t| t.as_millisecond() as f64)
}

fn day_on(days: u8, day: Date) -> bool {
    days & (1 << day.weekday().to_monday_zero_offset()) != 0
}

/// A timed reminder's latest time at or before `now` (within a week).
fn last_due(when: &ReminderWhen, tz: &TimeZone, now: f64) -> Option<f64> {
    match *when {
        ReminderWhen::Once { at } => (at <= now).then_some(at),
        ReminderWhen::Daily { minute, days } => {
            let today = date_of(tz, now)?;
            (0..8)
                .filter_map(|i: i64| today.checked_sub(i.days()).ok())
                .filter(|d| day_on(days, *d))
                .filter_map(|d| at_minute(tz, d, minute))
                .find(|&t| t <= now)
        }
        ReminderWhen::Every { .. } => None,
    }
}

/// A timed reminder's first time after `after` (within a week).
fn next_timed(when: &ReminderWhen, tz: &TimeZone, after: f64) -> Option<f64> {
    match *when {
        ReminderWhen::Once { at } => (at > after).then_some(at),
        ReminderWhen::Daily { minute, days } => {
            let first = date_of(tz, after)?;
            (0..8)
                .filter_map(|i: i64| first.checked_add(i.days()).ok())
                .filter(|d| day_on(days, *d))
                .filter_map(|d| at_minute(tz, d, minute))
                .find(|&t| t > after)
        }
        ReminderWhen::Every { .. } => None,
    }
}

/// A repeating reminder's next time: `every` after the anchor (the last
/// time it went off, or the user's return), inside a chosen day's window,
/// whose start also counts as an anchor. `None` for timed reminders.
fn next_every(when: &ReminderWhen, tz: &TimeZone, anchor: f64) -> Option<f64> {
    let ReminderWhen::Every { every, from, to, days } = *when else { return None };
    let step = f64::from(every.max(1)) * MINUTE_MS;
    let mut day = date_of(tz, anchor)?;
    let mut a = anchor;
    for _ in 0..9 {
        if day_on(days, day) {
            let start = at_minute(tz, day, from)?;
            let end = at_minute(tz, day, to)?;
            let t = a.max(start) + step;
            if t <= end {
                return Some(t);
            }
        }
        day = day.tomorrow().ok()?;
        a = f64::NEG_INFINITY;
    }
    None
}

/// What a reminder does at `now`.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Check {
    Quiet,
    /// It goes off for this time.
    Fire(f64),
    /// Its time went by too long ago (app closed, PC asleep): skip it.
    Missed(f64),
}

/// `fired`: when it last went off or was saved; `anchor`: a repeating one's
/// anchor.
fn check(when: &ReminderWhen, tz: &TimeZone, now: f64, fired: f64, anchor: f64) -> Check {
    let due = match when {
        ReminderWhen::Every { .. } => next_every(when, tz, anchor).filter(|&t| t <= now),
        _ => last_due(when, tz, now).filter(|&t| t > fired),
    };
    match due {
        Some(t) if now - t <= GRACE_MS => Check::Fire(t),
        Some(t) => Check::Missed(t),
        None => Check::Quiet,
    }
}

/// When it goes off after `t` (the card's "Sonraki").
fn next_after(when: &ReminderWhen, tz: &TimeZone, t: f64) -> Option<f64> {
    match when {
        ReminderWhen::Every { .. } => next_every(when, tz, t),
        _ => next_timed(when, tz, t),
    }
}

// ------------------------------------------------------------------ light

fn scale(c: Rgb, k: f32) -> Rgb {
    let k = k.clamp(0.0, 1.0);
    c.map(|v| (f32::from(v) * k).round() as u8)
}

/// The wave `since` ms after it started: a band of `color` sweeping from
/// left to right, twice. Only the keys it lights, so the layers under it
/// show around the band. `None` once it is over.
fn wave_frame(map: &KeyMap, color: Rgb, since: f64) -> Option<Vec<(u8, Rgb)>> {
    if !(0.0..PASS_MS * PASSES).contains(&since) {
        return None;
    }
    let pos = ((since % PASS_MS) / PASS_MS) as f32 * 1.4 - 0.2;
    Some(
        map.keys
            .iter()
            .filter_map(|&(led, x, _)| {
                let a = (-((x - pos) / WAVE_WIDTH).powi(2)).exp();
                (a > 0.04).then(|| (led, scale(color, a)))
            })
            .collect(),
    )
}

// ----------------------------------------------------------------- worker

struct Inner {
    stored: Stored,
    /// Repeating reminders: the anchor their next time counts from.
    anchors: HashMap<String, f64>,
    /// The wave: its colour and its time.
    wave: Option<(Rgb, Moment)>,
    /// The wave was tried on the page: it is about no reminder.
    tried: bool,
    wave_sent: Option<Vec<(u8, Rgb)>>,
    /// The reminder whose card holds the screen, and until when.
    showing: Option<(String, f64)>,
    /// The last card that could not go on the screen, and why.
    card_skip: Option<CardSkip>,
    startup_checked: bool,
    away: bool,
    model: Option<(String, KeyMap)>,
    last_state: Option<ReminderState>,
}

enum Msg {
    Wake,
}

/// Handle to the reminder worker (managed Tauri state).
pub struct RemindersHandle {
    tx: Sender<Msg>,
    inner: Arc<Mutex<Inner>>,
    app: AppHandle,
    live: Arc<LiveHandle>,
    config_dir: Option<PathBuf>,
    /// The app id Windows notifications are shown under.
    app_id: String,
}

impl RemindersHandle {
    pub fn spawn(
        app: AppHandle,
        live: Arc<LiveHandle>,
        device: Arc<DeviceHandle>,
        config_dir: Option<PathBuf>,
    ) -> Arc<Self> {
        let mut stored =
            config_dir.as_deref().and_then(|d| settings::load::<Stored>(d, FILE, VERSION)).unwrap_or_default();
        stored.settings = stored.settings.sanitized();
        if !stored.reminders.is_empty() {
            tracing::info!(reminders = stored.reminders.len(), "reminders");
        }
        let now = now_ms();
        let anchors = stored.reminders.iter().map(|r| (r.id.clone(), now)).collect();
        let inner = Arc::new(Mutex::new(Inner {
            stored,
            anchors,
            wave: None,
            tried: false,
            wave_sent: None,
            showing: None,
            card_skip: None,
            startup_checked: false,
            away: false,
            model: None,
            last_state: None,
        }));
        let (tx, rx) = mpsc::channel();
        let app_id = notify::app_id(&app.config().identifier);
        let handle = Arc::new(Self { tx, inner, app, live, config_dir, app_id });
        let worker = handle.clone();
        std::thread::Builder::new()
            .name("reminders".into())
            .spawn(move || loop {
                let wait = worker.tick(&device);
                match rx.recv_timeout(wait) {
                    Ok(Msg::Wake) | Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            })
            .expect("spawn reminders thread");
        handle
    }

    fn wake(&self) {
        let _ = self.tx.send(Msg::Wake);
    }

    pub fn state(&self) -> Result<ReminderState, String> {
        let inner = self.inner.lock().map_err(|_| "reminders unavailable")?;
        Ok(Self::state_of(&inner, &crate::zones::pc_zone()))
    }

    fn state_of(inner: &Inner, tz: &TimeZone) -> ReminderState {
        let s = &inner.stored.settings;
        let now = now_ms();
        ReminderState {
            settings: s.clone(),
            reminders: inner
                .stored
                .reminders
                .iter()
                .map(|r| {
                    let repeating = matches!(r.when, ReminderWhen::Every { .. });
                    let next_ms = if !s.enabled || !r.enabled || (repeating && inner.away && s.away_wait) {
                        None
                    } else if repeating {
                        next_every(&r.when, tz, inner.anchors.get(&r.id).copied().unwrap_or(now))
                    } else {
                        next_timed(&r.when, tz, now)
                    };
                    ReminderInfo { reminder: r.clone(), next_ms }
                })
                .collect(),
            showing: inner.showing.as_ref().map(|(id, _)| id.clone()),
            showing_until_ms: inner.showing.as_ref().map(|(_, until)| *until),
            away: inner.away,
            card_skip: inner.card_skip.clone(),
        }
    }

    fn emit(&self) {
        if let Ok(mut inner) = self.inner.lock() {
            let state = Self::state_of(&inner, &crate::zones::pc_zone());
            inner.last_state = Some(state.clone());
            let _ = self.app.emit(EVENT_REMINDERS, state);
        }
    }

    fn save(&self, stored: &Stored) -> Result<(), String> {
        match &self.config_dir {
            Some(dir) => settings::save(dir, FILE, VERSION, stored).map_err(|e| e.to_string()),
            None => Ok(()),
        }
    }

    pub fn configure(&self, settings: ReminderSettings) -> Result<ReminderState, String> {
        let stored = {
            let mut inner = self.inner.lock().map_err(|_| "reminders unavailable")?;
            inner.stored.settings = settings.sanitized();
            inner.stored.clone()
        };
        self.save(&stored)?;
        self.wake();
        self.emit();
        self.state()
    }

    /// Add a reminder (empty id) or change one: the user's own from then on.
    /// Its times count from now: a time that went by today does not go off.
    pub fn save_reminder(&self, reminder: Reminder) -> Result<ReminderState, String> {
        let now = now_ms();
        let mut r = Reminder { by: None, ..clean(reminder, now)? };
        let stored = {
            let mut inner = self.inner.lock().map_err(|_| "reminders unavailable")?;
            let from = counts_from(&r.when, now, inner.stored.fired.get(&r.id).copied());
            if r.enabled && matches!(r.when, ReminderWhen::Once { at } if at <= from) {
                return Err("time passed".into());
            }
            let list = &mut inner.stored.reminders;
            match list.iter_mut().find(|x| !r.id.is_empty() && x.id == r.id) {
                Some(slot) => *slot = r.clone(),
                None => {
                    if list.iter().filter(|x| x.by.is_none()).count() >= MAX_REMINDERS {
                        return Err("too many reminders".into());
                    }
                    r.id = format!("r{:x}{}", now as u64, list.len());
                    list.push(r.clone());
                }
            }
            inner.stored.fired.insert(r.id.clone(), from);
            inner.anchors.insert(r.id.clone(), now);
            tracing::info!(id = %r.id, kind = kind_of(&r.when), card = r.card, on = r.enabled, "reminder saved");
            inner.stored.clone()
        };
        self.save(&stored)?;
        self.wake();
        self.emit();
        self.state()
    }

    /// What agents set and has not come yet, and whether reminders go off at
    /// all.
    pub fn of_agents(&self) -> Result<(Vec<AgentReminder>, bool), String> {
        let inner = self.inner.lock().map_err(|_| "reminders unavailable")?;
        Ok((of_agents(&inner.stored.reminders, now_ms()), inner.stored.settings.enabled))
    }

    /// An agent's reminder, checked by the caller (agent/mod.rs). `None`: as
    /// many as may wait do already.
    pub fn add_of_agent(&self, title: &str, at: f64, agent: &str) -> Result<Option<AgentReminder>, String> {
        let now = now_ms();
        let (added, stored) = {
            let mut inner = self.inner.lock().map_err(|_| "reminders unavailable")?;
            let Some(added) = add_of_agent(&mut inner.stored, title, at, agent, now) else { return Ok(None) };
            (added, inner.stored.clone())
        };
        tracing::info!(id = %added.id, "an agent set a reminder");
        if let Err(e) = self.save(&stored) {
            // It would be lost with the next start: not set, then.
            if let Ok(mut inner) = self.inner.lock() {
                cancel_of_agent(&mut inner.stored, &added.id);
            }
            return Err(e);
        }
        self.wake();
        self.emit();
        Ok(Some(added))
    }

    /// Take an agent's reminder away: whether it was there.
    pub fn cancel_of_agent(&self, id: &str) -> Result<bool, String> {
        let stored = {
            let mut inner = self.inner.lock().map_err(|_| "reminders unavailable")?;
            if !cancel_of_agent(&mut inner.stored, id) {
                return Ok(false);
            }
            inner.anchors.remove(id);
            inner.stored.clone()
        };
        tracing::info!(%id, "an agent took its reminder away");
        self.save(&stored)?;
        self.wake();
        self.emit();
        Ok(true)
    }

    /// The user's own go, for those of a backup to come.
    pub fn remove_own(&self) -> Result<(), String> {
        let stored = {
            let mut guard = self.inner.lock().map_err(|_| "reminders unavailable")?;
            let inner = &mut *guard;
            drop_own(&mut inner.stored);
            let left = &inner.stored.reminders;
            inner.anchors.retain(|id, _| left.iter().any(|r| r.id == *id));
            inner.card_skip = None;
            inner.stored.clone()
        };
        tracing::info!("the user's own reminders removed");
        self.save(&stored)?;
        self.wake();
        self.emit();
        Ok(())
    }

    pub fn remove(&self, id: &str) -> Result<ReminderState, String> {
        let stored = {
            let mut inner = self.inner.lock().map_err(|_| "reminders unavailable")?;
            inner.stored.reminders.retain(|r| r.id != id);
            inner.stored.fired.remove(id);
            if inner.card_skip.as_ref().is_some_and(|k| k.id == id) {
                inner.card_skip = None;
            }
            inner.anchors.remove(id);
            inner.stored.clone()
        };
        tracing::info!(%id, "reminder removed");
        self.save(&stored)?;
        self.wake();
        self.emit();
        self.state()
    }

    /// "Dene": the wave in this colour (and the sound), now.
    pub fn try_light(&self, color: [u8; 3], sound: bool) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.wave = Some((color, Moment::new(now_ms(), PASS_MS * PASSES)));
            inner.tried = true;
        }
        if sound {
            play_sound();
        }
        self.wake();
    }

    /// The UI handed in a card to try on the keyboard: it goes now (counted
    /// like a manual upload) and the own picture comes back after a minute.
    pub fn try_card(&self) {
        tracing::info!("reminder card tried on the keyboard");
        let _ = self.live.send_now();
        self.live.return_after(SOURCE, TRY_CARD_BACK);
    }

    // ----------------------------------------------------------- ticking

    fn tick(&self, device: &DeviceHandle) -> Duration {
        let now = now_ms();
        let live_on = self.live.enabled();
        let idle = kb_winsys::idle_ms();
        // How bright an agent's wave may be: as its other lights, which a game
        // or the night can hide.
        let agents = self.app.try_state::<Arc<crate::agent::AgentHandle>>().map_or(1.0, |a| a.light_level());
        let Ok(mut guard) = self.inner.lock() else { return TICK };
        let inner = &mut *guard;
        let s = inner.stored.settings.clone();

        if !std::mem::replace(&mut inner.startup_checked, true) && live_on && self.live.has_card_from(SOURCE) {
            // A reminder's card left from before the app started.
            tracing::info!("a reminder card from before the start is on the screen");
            self.live.return_after(SOURCE, BACK_AFTER);
        }

        // Nobody at the computer: repeating reminders count from the return.
        let away = idle.is_some_and(|ms| ms >= AWAY_MS);
        if away != inner.away {
            tracing::debug!(away, "at the computer");
            inner.away = away;
        }
        if away && s.away_wait {
            for r in inner.stored.reminders.iter().filter(|r| matches!(r.when, ReminderWhen::Every { .. })) {
                inner.anchors.insert(r.id.clone(), now);
            }
        }

        // What goes off now.
        let mut fired: Vec<(Reminder, f64)> = Vec::new();
        let mut changed = false;
        if s.enabled {
            let (stored, anchors) = (&mut inner.stored, &mut inner.anchors);
            for r in stored.reminders.iter_mut().filter(|r| r.enabled) {
                let last = stored.fired.get(&r.id).copied().unwrap_or(0.0);
                let anchor = *anchors.entry(r.id.clone()).or_insert(now);
                let (t, went_off) = match check(&r.when, &crate::zones::pc_zone(), now, last, anchor) {
                    Check::Quiet => continue,
                    Check::Fire(t) => (t, true),
                    Check::Missed(t) => {
                        tracing::info!(id = %r.id, late_min = ((now - t) / MINUTE_MS).round(), "reminder missed");
                        (t, false)
                    }
                };
                if went_off {
                    fired.push((r.clone(), t));
                }
                stored.fired.insert(r.id.clone(), t);
                // A repeating one counts on from this time; one missed long
                // ago counts from now.
                anchors.insert(r.id.clone(), if went_off { t } else { now });
                if matches!(r.when, ReminderWhen::Once { .. }) {
                    // A one-time reminder is done once its time has gone by.
                    r.enabled = false;
                }
                changed = true;
            }
        }
        if changed {
            // Nobody reads one whose notification Windows doesn't show: it
            // stays in the list.
            let told = fired.iter().any(|(r, _)| r.by.is_some()) && !notify::blocked(&self.app_id);
            let came: Vec<String> = fired.iter().filter(|_| told).map(|(r, _)| r.id.clone()).collect();
            drop_done_of_agents(&mut inner.stored, &came);
            let stored = inner.stored.clone();
            if let Err(e) = self.save(&stored) {
                tracing::warn!("reminders not saved: {e}");
            }
        }

        // The keys light up only on the USB cable; otherwise a notification
        // says it instead.
        let map = self.key_map(inner, device);
        if std::mem::take(&mut inner.tried) {
            let _ = device.send(Request::LightAbout(LightLayer::Nudges, None));
        }
        // Once today's lights are used up, too: who turned alert lights on was
        // told so (alert_lights.rs). Anything else leaves the setting alone.
        let full = no_light_left(device);
        let notify = s.notify || map.is_none() || full;
        // An agent's takes none of the lights that are counted.
        let counted = lights_are_counted(device);
        let waves = |r: &Reminder| r.by.is_none() || (!counted && agents > 0.0);
        // Before the card is asked for: it waits for the wave.
        if let (Some((r, _)), Some(_)) = (fired.iter().rev().find(|(r, _)| waves(r)), &map) {
            let wave = Moment::new(now, PASS_MS * PASSES);
            device.lights.says(LightLayer::Nudges, wave.until());
            let color = if r.by.is_some() { scale(r.color, agents) } else { r.color };
            inner.wave = Some((color, wave));
        }
        // The last one with a card is the one shown.
        let with_card = fired.iter().rev().find(|(r, _)| r.card);
        let why_not = with_card.and_then(|_| {
            card_skip_reason(
                s.screen,
                live_on,
                map.is_some(),
                self.live.held_by(crate::calendar::SOURCE),
                self.live.budget_ready(),
            )
        });
        let cards = why_not.is_some() && !nowhere_for_cards(device);
        for (r, t) in &fired {
            tracing::info!(id = %r.id, card = r.card, sound = r.sound, notify, late_s = ((now - t) / 1000.0).round(), "reminder went off");
            if waves(r) {
                let words = self.app.try_state::<Arc<crate::tray::Background>>().map(|b| b.texts().agent_words);
                let about = title_of(&words.unwrap_or_default(), &r.title, r.by.as_deref());
                let _ = device.send(Request::LightAbout(LightLayer::Nudges, Some(about)));
            }
            if r.sound {
                play_sound();
            }
            if notify || r.by.is_some() {
                self.notify(r, full && waves(r), why_not.filter(|_| cards && r.card));
            }
        }
        if let Some((r, t)) = with_card {
            match why_not {
                Some(reason) => {
                    tracing::info!(id = %r.id, ?reason, "reminder card skipped");
                    inner.card_skip = Some(CardSkip { id: r.id.clone(), reason, at_ms: *t });
                }
                None => {
                    inner.card_skip = None;
                    let card = ReminderCard {
                        reminder: r.clone(),
                        at_ms: *t,
                        next_ms: next_after(&r.when, &crate::zones::pc_zone(), *t),
                    };
                    self.live.set_hold(SOURCE, true);
                    self.live.cancel_return(SOURCE);
                    let _ = self.app.emit(EVENT_REMINDER_CARD, card);
                    inner.showing = Some((r.id.clone(), now + f64::from(s.stay_min) * MINUTE_MS));
                }
            }
        }

        // The card's time is over, or it should not be there any more.
        if let Some((id, until)) = inner.showing.clone() {
            let still = inner.stored.reminders.iter().any(|r| r.id == id);
            if now >= until || !live_on || !s.screen || !s.enabled || !still {
                // What was under the card comes back by itself (a meeting's
                // card, the timer's, the song), or else the own picture.
                inner.showing = None;
                self.live.leave(SOURCE);
            }
        }

        // The wave; one that came while the keyboard was written to begins
        // after that.
        let covered = device.covers_lights();
        let since = inner.wave.as_mut().filter(|_| map.is_some()).and_then(|(_, wave)| wave.since(now, covered));
        let frame = match (since, inner.wave, &map) {
            (Some(since), Some((color, wave)), Some(map)) => {
                device.lights.says(LightLayer::Nudges, wave.until());
                wave_frame(map, color, since)
            }
            _ => None,
        };
        if frame.is_none() {
            inner.wave = None;
        }
        if frame != inner.wave_sent {
            if frame.is_some() != inner.wave_sent.is_some() {
                tracing::debug!(on = frame.is_some(), "reminder wave");
            }
            let _ = device.send(Request::SetLayer(
                LightLayer::Nudges,
                frame.clone().map(|colors| LiveFrame { colors, level: level_factor(5) }),
            ));
            inner.wave_sent = frame;
        }
        let waving = inner.wave_sent.is_some();

        let state = Self::state_of(inner, &crate::zones::pc_zone());
        if inner.last_state.as_ref() != Some(&state) {
            inner.last_state = Some(state.clone());
            let _ = self.app.emit(EVENT_REMINDERS, state);
        }

        if waving || inner.wave.is_some() {
            TICK_WAVE
        } else {
            TICK
        }
    }

    /// A Windows notification with the reminder's title and note, off this
    /// thread (the first one can take a moment). `full`: its light didn't
    /// come, for today's are used up; the first of the day says so.
    /// `no_picture`: why its card didn't go on the screen.
    fn notify(&self, r: &Reminder, full: bool, no_picture: Option<CardSkipReason>) {
        let (app_id, title, note, id) = (self.app_id.clone(), r.title.clone(), r.note.clone(), r.id.clone());
        let (app, by) = (self.app.clone(), r.by.clone());
        let spawned = std::thread::Builder::new().name("reminder-notification".into()).spawn(move || {
            let first = full
                && app.try_state::<Arc<DeviceHandle>>().and_then(|d| d.call(Request::AlertsFull).ok()).unwrap_or(false);
            let texts = app.try_state::<Arc<crate::tray::Background>>().map(|b| b.texts()).unwrap_or_default();
            let why = no_picture.and_then(|reason| texts.card_skip_words.why(reason));
            let note = by.map_or(note, |agent| agent_line(&texts, &agent));
            let body = notice_body(&note, first.then_some(texts.alerts_full.as_str()), why);
            if let Err(e) = notify::show(&app_id, &title, &body) {
                tracing::warn!(%id, "reminder notification not shown: {e}");
            }
        });
        if let Err(e) = spawned {
            tracing::warn!("reminder notification not shown: {e}");
        }
    }

    /// Key layout of the keyboard on the USB cable, cached per model.
    fn key_map(&self, inner: &mut Inner, device: &DeviceHandle) -> Option<KeyMap> {
        let model_id = device.snapshot.lock().ok().and_then(|s| {
            s.keyboards
                .iter()
                .find(|k| k.connection == Connection::Usb && k.has_command_channel)
                .map(|k| k.model_id.clone())
        })?;
        if inner.model.as_ref().is_none_or(|(id, _)| *id != model_id) {
            let model = kb_devices::catalogue().ok()?.iter().find(|m| m.id == model_id)?;
            inner.model = Some((model_id, KeyMap::of(model)));
        }
        inner.model.as_ref().map(|(_, m)| m.clone())
    }
}

/// The keyboards here have no screen the cards are drawn for: one set on a
/// reminder is for another keyboard, and nobody misses it.
fn nowhere_for_cards(device: &DeviceHandle) -> bool {
    let Ok(snap) = device.snapshot.lock() else { return false };
    let has = |k: &crate::dto::KeyboardInfo| k.screen.as_ref().is_some_and(crate::catch::card_size);
    !snap.keyboards.is_empty() && !snap.keyboards.iter().any(has)
}

/// On the keyboard on the cable, lights that come by themselves are turned on
/// and today's are used up.
fn no_light_left(device: &DeviceHandle) -> bool {
    let Ok(snap) = device.snapshot.lock() else { return false };
    let here = snap.keyboards.iter().find(|k| k.connection == Connection::Usb && k.has_command_channel);
    here.and_then(|k| k.alert_lights.as_ref()).is_some_and(used_up)
}

/// On the keyboard on the cable each light that comes by itself counts now.
fn lights_are_counted(device: &DeviceHandle) -> bool {
    let Ok(snap) = device.snapshot.lock() else { return false };
    let here = snap.keyboards.iter().find(|k| k.connection == Connection::Usb && k.has_command_channel);
    here.and_then(|k| k.alert_lights.as_ref()).is_some_and(|a| a.limit.is_some() && !a.over)
}

fn used_up(a: &AlertLightsInfo) -> bool {
    // Over a light that is on it shows all the same.
    a.state == AlertLightsState::Full && !a.shows
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    /// A notification comes against the setting only once the day's lights are
    /// used up: not with them off, over painted keys, or where there are none.
    #[test]
    fn only_the_days_limit_overrides_the_notification_setting() {
        use AlertLightsState::{Full, Locked, Off, On, Painted, Paused};
        let info = |state, shows| AlertLightsInfo {
            state,
            used: 20,
            limit: Some(20),
            agents: Some(10),
            agents_left: Some(0),
            over: false,
            shows,
        };
        for state in [Locked, Painted, Paused, Off, On] {
            for shows in [false, true] {
                assert!(!used_up(&info(state, shows)), "{state:?}");
            }
        }
        assert!(used_up(&info(Full, false)));
        assert!(!used_up(&info(Full, true)), "over a light that is on");
    }

    #[test]
    fn the_notification_says_why_the_picture_did_not_come() {
        let words = crate::dto::CardSkipWords::default();
        let why = words.why(CardSkipReason::LiveOff);
        assert_eq!(
            notice_body("Two glasses", None, why),
            "Two glasses\nThe picture didn't come on the keyboard's screen: Live screen is off."
        );
        assert_eq!(notice_body("", Some("Lights are used up."), None), "Lights are used up.");
        assert_eq!(notice_body("", None, None), "");
        assert_eq!(words.why(CardSkipReason::CardsOff), None, "turned off by the user: nobody waits for one");
        for reason in [CardSkipReason::NoCable, CardSkipReason::Meeting, CardSkipReason::Budget] {
            assert!(words.why(reason).is_some_and(|t| !t.contains('\n') && t.ends_with('.')), "{reason:?}");
        }
    }

    fn ist() -> TimeZone {
        TimeZone::fixed(jiff::tz::offset(3))
    }

    /// November 2026, Istanbul time. The 11th is a Wednesday.
    fn at(day: i8, h: i8, m: i8) -> f64 {
        date(2026, 11, day).at(h, m, 0, 0).to_zoned_datetime(ist()).unwrap().timestamp().as_millisecond() as f64
    }

    const WEEKDAYS: u8 = 0b001_1111;

    #[test]
    fn a_skipped_card_says_why() {
        use CardSkipReason::*;
        assert_eq!(card_skip_reason(true, true, true, false, true), None);
        assert_eq!(card_skip_reason(false, true, true, false, true), Some(CardsOff));
        assert_eq!(card_skip_reason(true, false, true, false, true), Some(LiveOff));
        assert_eq!(card_skip_reason(true, true, false, false, true), Some(NoCable));
        assert_eq!(card_skip_reason(true, true, true, true, true), Some(Meeting));
        assert_eq!(card_skip_reason(true, true, true, false, false), Some(Budget));
    }

    #[test]
    fn a_daily_reminder_goes_off_once_at_its_time_on_its_days() {
        let w = ReminderWhen::Daily { minute: 14 * 60, days: WEEKDAYS };
        let tz = ist();
        let saved = at(11, 10, 0);
        assert_eq!(check(&w, &tz, at(11, 13, 59), saved, saved), Check::Quiet);
        assert_eq!(check(&w, &tz, at(11, 14, 0), saved, saved), Check::Fire(at(11, 14, 0)));
        // Once it went off, not again that day.
        assert_eq!(check(&w, &tz, at(11, 14, 1), at(11, 14, 0), saved), Check::Quiet);
        // A few minutes late (the app just opened) it still goes off; much later it is missed.
        assert_eq!(check(&w, &tz, at(11, 14, 9), saved, saved), Check::Fire(at(11, 14, 0)));
        assert_eq!(check(&w, &tz, at(11, 14, 30), saved, saved), Check::Missed(at(11, 14, 0)));
        // Saved after its time today: from tomorrow on.
        assert_eq!(check(&w, &tz, at(11, 14, 5), at(11, 14, 3), at(11, 14, 3)), Check::Quiet);
        assert_eq!(next_timed(&w, &tz, at(11, 14, 3)), Some(at(12, 14, 0)));
        // Friday afternoon, then Monday (the weekend is off).
        assert_eq!(next_timed(&w, &tz, at(13, 15, 0)), Some(at(16, 14, 0)));
    }

    #[test]
    fn a_daily_reminder_across_clock_changes() {
        let tz = TimeZone::get("Europe/Warsaw").unwrap();
        let utc = |t: Option<f64>| t.map(|ms| Timestamp::from_millisecond(ms as i64).unwrap().to_string());
        let noon = |m: i8, d: i8| date(2026, m, d).at(12, 0, 0, 0).to_zoned_datetime(tz.clone()).unwrap().timestamp();
        let after = |m: i8, d: i8| noon(m, d).as_millisecond() as f64;
        let daily = |h: u16, mi: u16| ReminderWhen::Daily { minute: h * 60 + mi, days: 0b111_1111 };
        // 02:30 does not happen on 29 March (02:00 → 03:00): that day is skipped.
        assert_eq!(utc(next_timed(&daily(2, 30), &tz, after(3, 28))), Some("2026-03-30T00:30:00Z".into()));
        // It happens twice on 25 October (03:00 → 02:00): the first counts.
        assert_eq!(utc(next_timed(&daily(2, 30), &tz, after(10, 24))), Some("2026-10-25T00:30:00Z".into()));
        // 03:00 that night happens once, in winter time.
        assert_eq!(utc(next_timed(&daily(3, 0), &tz, after(10, 24))), Some("2026-10-25T02:00:00Z".into()));
    }

    #[test]
    fn a_repeating_reminder_counts_from_the_last_time_inside_its_hours() {
        let w = ReminderWhen::Every { every: 45, from: 9 * 60, to: 18 * 60, days: WEEKDAYS };
        let tz = ist();
        // Before the hours: the first is 45 minutes after they start.
        assert_eq!(next_every(&w, &tz, at(11, 7, 0)), Some(at(11, 9, 45)));
        // Counted from the last time, or from the user's return.
        assert_eq!(next_every(&w, &tz, at(11, 9, 45)), Some(at(11, 10, 30)));
        assert_eq!(next_every(&w, &tz, at(11, 10, 10)), Some(at(11, 10, 55)));
        // The last one fits by 18:00; after it, the next working day.
        assert_eq!(next_every(&w, &tz, at(11, 17, 15)), Some(at(11, 18, 0)));
        assert_eq!(next_every(&w, &tz, at(11, 17, 16)), Some(at(12, 9, 45)));
        assert_eq!(next_every(&w, &tz, at(13, 17, 30)), Some(at(16, 9, 45)));
        // Due at its time; missed when the PC slept through it.
        assert_eq!(check(&w, &tz, at(11, 10, 29), 0.0, at(11, 9, 45)), Check::Quiet);
        assert_eq!(check(&w, &tz, at(11, 10, 30), 0.0, at(11, 9, 45)), Check::Fire(at(11, 10, 30)));
        assert_eq!(check(&w, &tz, at(11, 12, 0), 0.0, at(11, 9, 45)), Check::Missed(at(11, 10, 30)));
        assert_eq!(next_after(&w, &tz, at(11, 10, 30)), Some(at(11, 11, 15)));
    }

    #[test]
    fn a_one_time_reminder_goes_off_once() {
        let w = ReminderWhen::Once { at: at(11, 19, 30) };
        let tz = ist();
        let saved = at(11, 12, 0);
        assert_eq!(check(&w, &tz, at(11, 19, 29), saved, saved), Check::Quiet);
        assert_eq!(check(&w, &tz, at(11, 19, 30), saved, saved), Check::Fire(at(11, 19, 30)));
        assert_eq!(check(&w, &tz, at(11, 20, 0), saved, saved), Check::Missed(at(11, 19, 30)));
        assert_eq!(next_timed(&w, &tz, at(11, 19, 31)), None);
        assert_eq!(next_after(&w, &tz, at(11, 19, 30)), None);
    }

    /// "One minute ahead", set at 12:04:40 and saved at 12:05:10.
    #[test]
    fn a_time_that_came_while_it_was_being_set_goes_off_at_once() {
        let (tz, time) = (ist(), at(11, 12, 5));
        let w = ReminderWhen::Once { at: time };
        let r = Reminder { title: "Çay".into(), when: w.clone(), ..Reminder::default() };
        let now = time + 10_000.0;
        assert!(clean(r.clone(), now).is_ok());
        let from = counts_from(&w, now, None);
        assert_eq!(check(&w, &tz, now, from, now), Check::Fire(time));
        // Once: turned on again in that minute it doesn't come twice.
        assert_eq!(check(&w, &tz, now, counts_from(&w, now, Some(time)), now), Check::Quiet);
        // A minute later it is over, and a time ahead counts from now.
        assert_eq!(clean(r, time + MINUTE_MS), Err("time passed".into()));
        assert_eq!(counts_from(&w, time - 10_000.0, None), time - 10_000.0);
        assert_eq!(counts_from(&ReminderWhen::default(), now, None), now);
    }

    #[test]
    fn agents_see_and_cancel_only_what_agents_set() {
        let now = at(11, 12, 0);
        let mut stored = Stored {
            reminders: vec![Reminder {
                id: "r1".into(),
                title: "Doctor".into(),
                when: ReminderWhen::Once { at: now + 30.0 * MINUTE_MS },
                ..Reminder::default()
            }],
            ..Stored::default()
        };
        let later = now + 60.0 * MINUTE_MS;
        let first = add_of_agent(&mut stored, "Check the deploy", later, "codex", now).unwrap();
        let sooner = add_of_agent(&mut stored, "Tests", now + 5.0 * MINUTE_MS, "claude-code", now).unwrap();
        assert_ne!(first.id, sooner.id, "set in the same moment");
        let kept = stored.reminders.iter().find(|r| r.id == first.id).unwrap();
        assert!(kept.enabled && !kept.card && !kept.sound);
        assert_eq!(of_agents(&stored.reminders, now), [sooner.clone(), first.clone()], "the next one first");
        let waits: Vec<String> =
            of_agents(&stored.reminders, now + 20.0 * MINUTE_MS).into_iter().map(|r| r.id).collect();
        assert_eq!(waits, [first.id.as_str()], "reminders were off when the sooner one was due");
        // As many as may wait, whoever asks.
        for n in 2..AGENT_WAITING {
            assert!(add_of_agent(&mut stored, &format!("{n}"), later, "my-script", now).is_some());
        }
        assert_eq!(add_of_agent(&mut stored, "One more", later, "another", now), None);
        assert!(!cancel_of_agent(&mut stored, "r1"), "the user's own is not there for an agent");
        assert!(cancel_of_agent(&mut stored, &first.id) && !cancel_of_agent(&mut stored, &first.id));
        assert!(!stored.fired.contains_key(&first.id));
        // One that went off is gone; the user's stays in their list.
        for r in &mut stored.reminders {
            r.enabled &= r.id != "r1" && r.id != sooner.id;
        }
        drop_done_of_agents(&mut stored, std::slice::from_ref(&sooner.id));
        assert!(stored.reminders.iter().any(|r| r.id == "r1"));
        assert!(!stored.reminders.iter().any(|r| r.id == sooner.id) && !stored.fired.contains_key(&sooner.id));
        assert_eq!(of_agents(&stored.reminders, now).len(), AGENT_WAITING - 2);
        // One the user has changed is theirs: no agent sees it or takes it away.
        let theirs = of_agents(&stored.reminders, now)[0].id.clone();
        for r in stored.reminders.iter_mut().filter(|r| r.id == theirs) {
            r.by = None;
        }
        assert!(!cancel_of_agent(&mut stored, &theirs) && stored.reminders.iter().any(|r| r.id == theirs));
        assert_eq!(of_agents(&stored.reminders, now).len(), AGENT_WAITING - 3);
    }

    /// The PC was asleep when it was due: the user finds it in the list, and no
    /// agent can tidy it away.
    #[test]
    fn a_missed_one_of_an_agent_stays_for_the_user() {
        let now = at(11, 12, 0);
        let mut stored = Stored::default();
        let mut ids = Vec::new();
        for n in 0..AGENT_MISSED + 2 {
            let due = now + (1.0 + n as f64) * MINUTE_MS;
            ids.push(add_of_agent(&mut stored, &format!("{n}"), due, "codex", now).unwrap().id);
            let r = stored.reminders.last_mut().unwrap();
            let late = check(&r.when, &ist(), due + GRACE_MS + 1.0, now, now);
            assert_eq!(late, Check::Missed(due));
            r.enabled = false;
            drop_done_of_agents(&mut stored, &[]);
        }
        let left: Vec<&str> = stored.reminders.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(left, ids[2..].iter().map(String::as_str).collect::<Vec<_>>(), "the last ones");
        assert!(stored.reminders.iter().all(|r| r.by.as_deref() == Some("codex")));
        assert_eq!((stored.fired.len(), of_agents(&stored.reminders, now).len()), (AGENT_MISSED, 0));
        assert!(!cancel_of_agent(&mut stored, &ids[3]));
        // They take no agent's place.
        assert!(add_of_agent(&mut stored, "next", now + MINUTE_MS, "codex", now).is_some());
    }

    #[test]
    fn a_backup_brings_and_replaces_only_the_users_own() {
        let now = at(11, 12, 0);
        let own = Reminder { id: "r1".into(), title: "Doctor".into(), ..Reminder::default() };
        let mut stored = Stored { reminders: vec![own], ..Stored::default() };
        stored.fired.insert("r1".into(), now);
        let set = add_of_agent(&mut stored, "Tests", now + 5.0 * MINUTE_MS, "codex", now).unwrap();
        drop_own(&mut stored);
        assert_eq!(of_agents(&stored.reminders, now), std::slice::from_ref(&set));
        assert_eq!((stored.reminders.len(), stored.fired.keys().collect::<Vec<_>>()), (1, vec![&set.id]));
    }

    #[test]
    fn it_says_that_an_agent_set_it() {
        let texts = crate::dto::TrayTexts::default();
        assert_eq!(agent_line(&texts, "codex"), "A reminder from an AI agent: Codex");
        assert_eq!(agent_line(&texts, "my-script"), "A reminder from an AI agent: my-script");
        let body = notice_body(&agent_line(&texts, "claude-code"), None, None);
        assert_eq!(body, "A reminder from an AI agent: Claude Code");
        assert_eq!(title_of(&texts.agent_words, "Tests", Some("claude-code")), "Claude Code: Tests");
        assert_eq!(title_of(&texts.agent_words, "Doctor", None), "Doctor");
    }

    #[test]
    fn a_clock_time_is_today_or_on_a_date_there_is() {
        let (tz, now) = (ist(), at(11, 12, 0));
        assert_eq!(at_clock(&tz, now, None, 15 * 60 + 30), Some(at(11, 15, 30)));
        assert_eq!(at_clock(&tz, now, None, 9 * 60), Some(at(11, 9, 0)), "the caller says that it passed");
        let noon = date_of(&tz, now).unwrap();
        let (y, m) = (noon.year(), noon.month());
        assert_eq!(at_clock(&tz, now, Some((y, m, 12)), 9 * 60), Some(at(12, 9, 0)));
        for bad in [(y, 2, 30), (y, 13, 1), (y, 0, 1), (y, m, 0)] {
            assert_eq!(at_clock(&tz, now, Some(bad), 9 * 60), None, "{bad:?}");
        }
        // 02:30 is skipped where the clocks go forward that night.
        let berlin = TimeZone::get("Europe/Berlin").unwrap();
        assert_eq!(at_clock(&berlin, now, Some((2027, 3, 28)), 150), None);
    }

    #[test]
    fn reminders_are_checked_before_they_are_kept() {
        let now = at(11, 12, 0);
        let r = |title: &str, when| Reminder { title: title.into(), when, ..Reminder::default() };
        assert_eq!(clean(r("  ", ReminderWhen::default()), now), Err("title empty".into()));
        assert_eq!(clean(r("İlacını al", ReminderWhen::Once { at: at(11, 11, 0) }), now), Err("time passed".into()));
        let bad = [
            ReminderWhen::Every { every: 3, from: 540, to: 1080, days: WEEKDAYS },
            ReminderWhen::Every { every: 60, from: 1080, to: 540, days: WEEKDAYS },
            ReminderWhen::Daily { minute: 600, days: 0x80 },
            ReminderWhen::Daily { minute: 1440, days: WEEKDAYS },
        ];
        for when in bad {
            assert_eq!(clean(r("Su iç", when), now), Err("bad time".into()));
        }
        let long = clean(r(&"ş".repeat(80), ReminderWhen::default()), now).unwrap();
        assert_eq!(long.title.chars().count(), MAX_TITLE);
        // A one-time reminder that went by may stay in the list, turned off.
        let done = Reminder { enabled: false, ..r("Annemi ara", ReminderWhen::Once { at: at(11, 11, 0) }) };
        assert!(clean(done, now).is_ok());
    }

    #[test]
    fn the_wave_sweeps_left_to_right_twice_then_ends() {
        let map = KeyMap { keys: vec![(1, 0.0, 0.0), (2, 0.5, 0.0), (3, 1.0, 0.0)] };
        let lit = |since: f64| wave_frame(&map, [255, 0, 0], since).map(|f| f.iter().map(|k| k.0).collect::<Vec<_>>());
        // The band is at since / PASS_MS * 1.4 - 0.2 across the keyboard.
        assert_eq!(lit(PASS_MS * 0.2 / 1.4), Some(vec![1]));
        assert_eq!(lit(PASS_MS * 0.7 / 1.4), Some(vec![2]));
        assert_eq!(lit(PASS_MS + PASS_MS * 1.2 / 1.4), Some(vec![3]));
        assert_eq!(lit(PASS_MS * PASSES), None);
        // Full colour at the band's centre.
        assert_eq!(wave_frame(&map, [200, 100, 0], PASS_MS * 0.7 / 1.4).unwrap()[0].1, [200, 100, 0]);
    }
}
