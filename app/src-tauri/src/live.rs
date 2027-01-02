//! Live screen: cards that update the GIF page by themselves (phase C).
//!
//! Every upload erases flash sectors, so automatic uploads run on a budget
//! (token bucket: `plan.per_day()` a day, at most `plan.burst()` back to
//! back). Sources hand in finished cards; only the newest waiting card is
//! kept, the same content is not uploaded twice, and a card that cannot go
//! now (budget, no USB cable, another upload) waits and goes later.
//! Uploads the user starts by hand use the budget too but are never
//! blocked by it (docs site: developers/architecture).
//!
//! The focus timer's and the song's cards leave the last upload for a
//! reminder or a meeting, which rank above them and never wait (K5: after a
//! busy focus session a waiting timer card took every new upload, so no
//! reminder card could go).
//!
//! Whatever is due, a card or the picture that comes back, waits for a light
//! that says something (light_first.rs), and for a write to the keyboard that
//! runs: the light that met it comes first then.
//!
//! No card stays for ever: after it comes what was there before, or
//! Keymotion's still where nobody knows that (`ScreenLibrary::still`).

use crate::device::{DeviceHandle, Quiet};
use crate::dto::{LiveBack, LiveItem, LivePlan, LiveShown, LiveState, SongStop, TrackInfo};
use crate::light_first::CARD_WAITS;
use crate::screen_lib::{ScreenLibrary, STILL_ID};
use kb_features::FeatureId;
use kb_protocol::sonix::screen::ScreenAnimation;
use serde::{Deserialize, Serialize};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Listener};

pub const EVENT_LIVE: &str = "live-screen";
/// What `LiveState::uploading` names as the source while a picture is put back.
const RESTORING: &str = "restore";
/// Retry a waiting card this often while the keyboard is not reachable.
const RETRY_EVERY: Duration = if cfg!(test) { Duration::from_millis(400) } else { Duration::from_secs(10) };
/// The worker rests at least so long after a pass that did nothing, whatever
/// [`next_wait`] says: it can't spin.
const NOTHING_DONE: Duration = Duration::from_millis(250);
/// Going back to the user's own picture is tried so often when it fails after
/// it reached the flash: then it waits for the keyboard to be plugged in anew.
const BACK_TRIES: u8 = 3;
/// Longest idle wait of the worker.
const IDLE: Duration = Duration::from_secs(60);
/// While something else is written to the keyboard, what is due looks again
/// this often (ms).
const WRITE_LOOK: f64 = 250.0;
/// Going back after a source's card, when nobody else has something to show.
const BACK_SOON: Duration = Duration::from_secs(5);
/// The same when the focus timer or the song may bring its card: that one comes
/// instead, unless it has to wait for the budget.
const BACK_UNLESS_ANOTHER: Duration = Duration::from_secs(15);
const HOUR_MS: f64 = 3_600_000.0;

pub fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as f64).unwrap_or(0.0)
}

/// Token bucket for screen uploads.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Budget {
    pub plan: LivePlan,
    tokens: f64,
    /// When `tokens` was last brought up to date (0: never).
    updated_ms: f64,
}

impl Default for Budget {
    fn default() -> Self {
        let plan = LivePlan::default();
        Self { plan, tokens: plan.burst() as f64, updated_ms: 0.0 }
    }
}

impl Budget {
    fn per_hour(&self) -> f64 {
        self.plan.per_day() as f64 / 24.0
    }

    fn cap(&self) -> f64 {
        self.plan.burst() as f64
    }

    fn refill(&mut self, now: f64) {
        if self.updated_ms > 0.0 && now > self.updated_ms {
            let hours = (now - self.updated_ms) / HOUR_MS;
            self.tokens = (self.tokens + hours * self.per_hour()).min(self.cap());
        }
        self.updated_ms = now;
    }

    pub fn tokens(&mut self, now: f64) -> f64 {
        self.refill(now);
        self.tokens
    }

    /// Take one upload for the live mode, if one is available.
    #[cfg(test)]
    pub fn try_take(&mut self, now: f64) -> bool {
        self.try_take_keeping(now, 0.0)
    }

    /// Take one upload only if `keep` more stay available afterwards.
    pub fn try_take_keeping(&mut self, now: f64, keep: f64) -> bool {
        self.refill(now);
        if self.tokens >= 1.0 + keep {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }

    /// A manual upload: it uses the budget but is never refused. The debt
    /// is capped so the live mode is not locked out for long.
    pub fn charge(&mut self, now: f64) {
        self.refill(now);
        self.tokens = (self.tokens - 1.0).max(-self.cap());
    }

    /// Give back a token for an upload that never reached the flash.
    pub fn refund(&mut self, now: f64) {
        self.refill(now);
        self.tokens = (self.tokens + 1.0).min(self.cap());
    }

    /// Time until one upload is available, `None` if one is available now.
    pub fn ms_until_token(&mut self, now: f64) -> Option<f64> {
        self.ms_until(now, 1.0)
    }

    /// Time until `need` uploads are available, `None` if they are now.
    fn ms_until(&mut self, now: f64, need: f64) -> Option<f64> {
        self.refill(now);
        (self.tokens < need).then(|| (need - self.tokens) / self.per_hour() * HOUR_MS)
    }

    pub fn set_plan(&mut self, plan: LivePlan, now: f64) {
        self.refill(now);
        self.plan = plan;
        self.tokens = self.tokens.min(self.cap());
    }
}

/// Live settings and history, stored with the screen library.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LiveStored {
    pub enabled: bool,
    pub budget: Budget,
    pub now_playing: bool,
    /// Content id of the last live card on the GIF page.
    pub last_content: Option<String>,
    pub last_source: Option<String>,
    pub last_name: Option<String>,
    pub last_ms: Option<f64>,
    /// Library item the GIF page showed before the first live card.
    pub before: Option<String>,
    /// What "Çalan şarkı" does when the music stops.
    pub song_stop: SongStop,
    /// The user accepted, once, that live cards erase the factory animation
    /// for good when there is no backup of it.
    pub factory_ack: bool,
    /// The focus timer's last card is the summary the user wants to keep, not
    /// one of a phase, which tells nothing true once the app was closed.
    pub timer_done: bool,
}

impl Default for LiveStored {
    fn default() -> Self {
        Self {
            enabled: false,
            budget: Budget::default(),
            now_playing: true,
            last_content: None,
            last_source: None,
            last_name: None,
            last_ms: None,
            before: None,
            song_stop: SongStop::default(),
            factory_ack: false,
            // Older files don't say: a summary the user chose to keep stays.
            timer_done: true,
        }
    }
}

/// Uploads a source's card leaves for the sources above it: the focus
/// timer, a game and the song keep one for a reminder or a meeting. An
/// agent's card keeps two: the upload that puts the user's own picture
/// back after it, and one for a reminder or a meeting (it goes only with
/// three in the budget).
fn keep_for(source: &str) -> f64 {
    if source == crate::agent::CARD_SOURCE {
        2.0
    } else if source == crate::pomodoro::SOURCE
        || source == crate::games::SOURCE
        || source == crate::now_playing::SOURCE
    {
        1.0
    } else {
        0.0
    }
}

/// Time until the waiting card may go on the budget, `None` if it may now.
fn pending_wait(lib: &mut ScreenLibrary, pending: &Pending, now: f64) -> Option<f64> {
    lib.live_mut().budget.ms_until(now, 1.0 + keep_for(&pending.item.source))
}

/// The user asked for this now: a card sent with "Send now" or their own
/// picture put back. It goes even while a game wants quiet.
fn user_asked(rt: &Runtime) -> bool {
    rt.send_now || (rt.restore.is_some() && rt.restore_auto.is_none())
}

/// A game wants quiet: nothing goes but what the user asked for and, when
/// the user lets them, a meeting's or a reminder's card.
fn quieted(rt: &Runtime) -> bool {
    match rt.quiet {
        Quiet::Off => false,
        _ if user_asked(rt) => false,
        Quiet::ButReminders => !rt
            .pending
            .as_ref()
            .is_some_and(|p| p.item.source == crate::calendar::SOURCE || p.item.source == crate::reminders::SOURCE),
        Quiet::All => true,
    }
}

/// The source of the card on the screen (`showing`, put there at
/// `shown_ms`) when it was left there while `except` held the screen, from
/// `since_ms` on, and the screen is free to go back: nobody holds it, no
/// return is planned, nothing waits or goes but `except`'s own card (a game's
/// summary replacing its start card). A card from before (a focus session's
/// "Done") stays, so does `except`'s own (it goes back by itself) and the
/// song's ("Çalan şarkı"'s own business).
fn left_on_screen(
    showing: Option<String>,
    shown_ms: Option<f64>,
    since_ms: f64,
    except: &str,
    rt: &Runtime,
) -> Option<String> {
    let source = showing.filter(|s| s != except && s != crate::now_playing::SOURCE)?;
    if shown_ms.is_none_or(|t| t < since_ms) {
        return None;
    }
    let waiting = rt.pending.as_ref().is_some_and(|p| p.item.source != except);
    let busy = !rt.holders.is_empty() || waiting || rt.uploading.is_some() || rt.back.is_some();
    (!busy).then_some(source)
}

/// Turning the live mode on must ask first (see `LiveState::factory_ack_needed`).
fn factory_ack_needed(lib: &ScreenLibrary) -> bool {
    !lib.live().factory_ack && lib.factory_at_risk()
}

struct Pending {
    anim: ScreenAnimation,
    content: String,
    item: LiveItem,
}

#[derive(Default)]
struct Runtime {
    pending: Option<Pending>,
    uploading: Option<LiveItem>,
    last_error: Option<String>,
    /// The keyboard was not reachable: wait before trying again.
    retry_at: Option<f64>,
    track: Option<TrackInfo>,
    /// Library item to put back on the GIF page.
    restore: Option<String>,
    /// The put-back above is the live mode going back by itself, for this
    /// source's card; `None`: the user asked for it.
    restore_auto: Option<String>,
    /// How often in a row a put-back failed that had reached the flash
    /// ([`BACK_TRIES`]).
    back_failed: u8,
    /// The user asked to send the waiting card now, without waiting for
    /// the budget (it is still counted).
    send_now: bool,
    /// A source has nothing to show any more: go back to the user's own
    /// picture at this time, unless another card comes first.
    back: Option<LiveBack>,
    /// Sources holding the screen while they have something to show: the
    /// calendar (around a meeting) over a reminder's card, both over the
    /// focus timer, all over "Çalan şarkı", which waits while anyone holds.
    holders: Vec<String>,
    /// A game wants the keyboard left alone: no card goes and the screen
    /// doesn't go back by itself; what the user asks for still does.
    quiet: Quiet,
    /// Sources whose waiting card another source's card took the place of,
    /// not asked about yet ([`LiveHandle::take_dropped`]).
    dropped: Vec<String>,
    /// What is due has waited since then for lights that say something.
    light_since: Option<Instant>,
    /// The live mode was turned off while a card was on its way: the card goes
    /// again as soon as it is there.
    off_meanwhile: bool,
}

/// For how long (ms) what is due for the screen still waits for a light that
/// says something (`left`: for so long it does), [`CARD_WAITS`] in all at most.
/// `None`: it may go.
///
/// By `clock`, not by the time of day: a clock that is set back can't hold a
/// card.
fn light_wait(rt: &Runtime, left: Option<f64>, clock: Instant) -> Option<f64> {
    let waited = rt.light_since.map_or(0.0, |since| clock.duration_since(since).as_secs_f64() * 1_000.0);
    left.map(|ms| ms.min(CARD_WAITS - waited)).filter(|ms| *ms > 0.0)
}

/// How soon the screen goes back after a source's card. `game`: a game session
/// has the screen, which is left as it is until the game ends
/// ([`LiveHandle::back_when_free`]). `others`: the focus timer has it, or a
/// song plays.
fn back_after(game: bool, others: bool) -> Option<Duration> {
    (!game).then_some(if others { BACK_UNLESS_ANOTHER } else { BACK_SOON })
}

/// What to do about a scheduled return to the user's own picture.
#[derive(Debug, Clone, Copy, PartialEq)]
enum BackStep {
    /// Not yet: check again in this many ms.
    Wait(f64),
    /// Nothing to do any more (another card is coming, or the source's card
    /// is gone from the screen).
    Drop,
    /// Put the user's picture back now.
    Go,
}

/// `showing`: the source's card is on the GIF page; `busy`: an upload runs;
/// `ready`: another card waits and can go now (it replaces the screen
/// anyway). A card that waits for the budget does not stop the return: the
/// old card would stay on the screen until then (owner's test, 2026-11-10).
fn back_step(back: &LiveBack, now: f64, enabled: bool, showing: bool, busy: bool, ready: bool) -> BackStep {
    if !enabled || ready {
        return BackStep::Drop;
    }
    if now < back.at_ms {
        return BackStep::Wait(back.at_ms - now);
    }
    if busy {
        // The upload may be this source's card: decide when it is done.
        return BackStep::Wait(RETRY_EVERY.as_millis() as f64 / 10.0);
    }
    if showing {
        BackStep::Go
    } else {
        BackStep::Drop
    }
}

/// `back_step`'s `busy` and `ready` for a return of `back_source`. A card
/// about to go replaces the screen and makes the return needless, unless it
/// is the source's own card (one tried with "Dene", sent at once): then the
/// return waits for it like for an upload, and comes after its time
/// (owner's test, 2026-11-12: a tried reminder card stayed on the screen).
fn back_inputs(back_source: &str, pending_source: Option<&str>, card_ready: bool, uploading: bool) -> (bool, bool) {
    let mine = pending_source == Some(back_source);
    (uploading || (card_ready && mine), card_ready && !mine)
}

/// How long (ms) a scheduled return still waits: for its time, for the next
/// try after an upload that failed, and after a return that failed on the
/// flash for the budget too. `None`: for the keyboard to be plugged in anew.
fn back_wait(lib: &mut ScreenLibrary, rt: &Runtime, back: &LiveBack, now: f64) -> Option<f64> {
    let budget = match rt.back_failed {
        0 => None,
        n if n >= BACK_TRIES => return None,
        _ => lib.live_mut().budget.ms_until_token(now),
    };
    Some((back.at_ms - now).max(budget.map_or(0.0, |ms| ms + 50.0)).max(retry_wait(rt, now)))
}

/// How long (ms) until the next try after an upload that failed.
fn retry_wait(rt: &Runtime, now: f64) -> f64 {
    rt.retry_at.map_or(0.0, |t| (t - now).max(0.0))
}

/// Picture `id` goes on the GIF page next. `auto`: [`Runtime::restore_auto`].
fn put_back(rt: &mut Runtime, id: Option<String>, auto: Option<String>) {
    rt.restore = id;
    rt.restore_auto = auto;
    rt.light_since = None;
}

/// Putting picture `id` back failed, on the `flash` or before it. `auto`: it
/// was the live mode going back by itself, for this source.
fn put_back_failed(rt: &mut Runtime, id: String, auto: Option<String>, flash: bool, now: f64) {
    let at_ms = now + RETRY_EVERY.as_millis() as f64;
    rt.retry_at = Some(at_ms);
    rt.back_failed = rt.back_failed.saturating_add(flash.into());
    match auto {
        // Try again if still wanted then, and then through the budget.
        Some(source) => rt.back = Some(LiveBack { source, at_ms }),
        None if rt.back_failed < BACK_TRIES => rt.restore = Some(id),
        // The user can ask for it again.
        None => tracing::warn!("the previous picture is not put back by itself any more"),
    }
}

enum Msg {
    Wake,
}

/// Handle to the live worker (managed Tauri state).
pub struct LiveHandle {
    tx: Sender<Msg>,
    rt: Arc<Mutex<Runtime>>,
    library: Arc<Mutex<ScreenLibrary>>,
    /// Tells the pages.
    told: Box<dyn Fn(LiveState) + Send + Sync>,
    device: Arc<DeviceHandle>,
    /// The worker's passes so far.
    #[cfg(test)]
    pub(crate) passes: std::sync::atomic::AtomicUsize,
}

/// The keyboard on the cable (`record`) would lose its clock page with the
/// next upload and the user was not asked yet (plan K-13): no card goes and
/// the screen does not go back until then (`LiveState::clock_ack_needed`).
/// The device actor refuses such an upload anyway (lib.rs `screen_journal`);
/// this keeps the live mode from trying, and from charging the budget.
fn clock_ack_needed(lib: &ScreenLibrary, record: Option<&str>) -> bool {
    record.is_some_and(|r| lib.clock_page_at_risk(r))
}

/// How long the worker sleeps before it looks again: until the first thing
/// that can go now or later. Without a keyboard that shows the cards
/// (`takes_cards`) nothing can: whatever is due waits, and the worker with
/// it, until the keyboards change.
fn next_wait(lib: &mut ScreenLibrary, rt: &Runtime, record: Option<&str>, takes_cards: bool, now: f64) -> Duration {
    // The card is on a keyboard that isn't the one on the cable: what comes
    // after it waits until the keyboards change.
    let elsewhere = record.is_some_and(|r| lib.live_card_elsewhere(r));
    if !takes_cards || quieted(rt) || clock_ack_needed(lib, record) {
        // Another keyboard, `set_quiet`, the clock page's answer and a new
        // card wake the worker.
        return IDLE;
    }
    if rt.restore.is_some() && !elsewhere {
        return Duration::from_millis(retry_wait(rt, now) as u64);
    }
    let back = rt.back.as_ref().filter(|_| !elsewhere);
    if rt.pending.is_none() && lib.live().enabled {
        if let Some(b) = back {
            let wait = back_wait(lib, rt, b, now).unwrap_or(f64::INFINITY);
            return Duration::from_millis(wait.min(IDLE.as_millis() as f64) as u64);
        }
    }
    if rt.pending.is_none() || !lib.live().enabled {
        return IDLE;
    }
    let mut wait = IDLE.as_millis() as f64;
    if let Some(ms) = back.and_then(|b| back_wait(lib, rt, b, now)) {
        wait = wait.min(ms);
    }
    wait = wait.min(match rt.pending.as_ref().and_then(|p| pending_wait(lib, p, now)) {
        Some(ms) if !rt.send_now => ms + 50.0,
        // It can go: the worker sleeps only for what holds it up
        // ([`LiveHandle::held_up`]).
        _ => retry_wait(rt, now),
    });
    Duration::from_millis(wait.max(0.0) as u64)
}

impl LiveHandle {
    pub fn spawn(app: AppHandle, library: Arc<Mutex<ScreenLibrary>>, device: Arc<DeviceHandle>) -> Arc<Self> {
        let page = app.clone();
        let told = move |state| {
            let _ = page.emit(EVENT_LIVE, state);
        };
        let handle = Self::start(Box::new(told), library, device);
        // What waits for another keyboard, or for this one's screen to be
        // tried, goes as soon as it can.
        let waiting = handle.clone();
        app.listen_any(crate::device::EVENT_KEYBOARDS_CHANGED, move |_| waiting.wake());
        handle
    }

    /// [`Self::spawn`] without the app: `told` hears every change.
    pub(crate) fn start(
        told: Box<dyn Fn(LiveState) + Send + Sync>,
        library: Arc<Mutex<ScreenLibrary>>,
        device: Arc<DeviceHandle>,
    ) -> Arc<Self> {
        let (tx, rx) = mpsc::channel();
        let rt = Arc::new(Mutex::new(Runtime::default()));
        if let Ok(mut lib) = library.lock() {
            lib.forget_old_card(now_ms());
        }
        let handle = Arc::new(Self {
            tx,
            rt,
            library,
            told,
            device: device.clone(),
            #[cfg(test)]
            passes: Default::default(),
        });
        let worker = handle.clone();
        std::thread::Builder::new()
            .name("live-screen".into())
            .spawn(move || {
                let mut did = true;
                loop {
                    let wait = worker.next_wait();
                    match rx.recv_timeout(if did { wait } else { wait.max(NOTHING_DONE) }) {
                        Ok(Msg::Wake) | Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                    #[cfg(test)]
                    worker.passes.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    did = worker.try_upload(&device);
                }
            })
            .expect("spawn live-screen thread");
        handle
    }

    fn wake(&self) {
        let _ = self.tx.send(Msg::Wake);
    }

    /// A live card Keymotion put there is on the GIF page of the keyboard on
    /// the cable now (never the user's own picture or animation).
    pub fn card_on_screen(&self) -> bool {
        let Some(record) = self.device.usb_record() else { return false };
        self.library.lock().is_ok_and(|l| l.live_card_on(&record))
    }

    /// Current state for the UI.
    pub fn state(&self) -> Result<LiveState, String> {
        let record = self.device.usb_record();
        let mut lib = self.library.lock().map_err(|_| "screen library unavailable")?;
        let rt = self.rt.lock().map_err(|_| "live state unavailable")?;
        let clock = clock_ack_needed(&lib, record.as_deref());
        let mut state = snapshot(&mut lib, &rt, clock);
        // Not on a keyboard the card isn't on.
        if record.as_deref().is_some_and(|r| lib.live_card_elsewhere(r)) {
            state.restore = None;
        }
        Ok(state)
    }

    fn emit(&self) {
        if let Ok(s) = self.state() {
            (self.told)(s);
        }
    }

    /// `restore`: put back what the GIF page showed before the live mode,
    /// if a live card is there now (with `enabled: false`, or on its own
    /// while the live mode stays on).
    pub fn configure(
        &self,
        enabled: Option<bool>,
        plan: Option<LivePlan>,
        now_playing: Option<bool>,
        restore: Option<bool>,
        song_stop: Option<SongStop>,
    ) -> Result<LiveState, String> {
        let mut put_back = None;
        {
            let mut lib = self.library.lock().map_err(|_| "screen library unavailable")?;
            if enabled == Some(true) && !lib.live().enabled && factory_ack_needed(&lib) {
                return Err("live mode would erase the factory animation; not acknowledged".into());
            }
            if restore == Some(true) && enabled != Some(true) {
                put_back = lib.live_restore_target().map(|r| r.id);
            }
            let now = now_ms();
            let live = lib.live_mut();
            if let Some(e) = enabled {
                live.enabled = e;
            }
            if let Some(p) = plan {
                live.budget.set_plan(p, now);
            }
            if let Some(n) = now_playing {
                live.now_playing = n;
            }
            if let Some(k) = song_stop {
                live.song_stop = k;
            }
            lib.save().map_err(|e| e.to_string())?;
        }
        if let Ok(mut rt) = self.rt.lock() {
            if enabled == Some(false) {
                rt.pending = None;
                rt.back = None;
                // Nobody was asked about a card that isn't there yet.
                let coming = rt.uploading.as_ref().is_some_and(|u| u.source != RESTORING);
                rt.off_meanwhile = coming && restore.is_none();
            }
            let song_back = rt.back.as_ref().is_some_and(|b| b.source == crate::now_playing::SOURCE);
            if song_stop == Some(SongStop::Keep) && song_back {
                rt.back = None;
            }
            if put_back.is_some() {
                tracing::info!(live_off = enabled == Some(false), "putting the previous picture back");
                self::put_back(&mut rt, put_back, None);
                rt.back = None;
                rt.back_failed = 0;
                rt.retry_at = None;
            }
        }
        self.wake();
        self.emit();
        self.state()
    }

    /// The user accepted that live cards erase the factory animation (no
    /// backup of it): turning the live mode on no longer asks.
    pub fn ack_factory(&self) -> Result<LiveState, String> {
        {
            let mut lib = self.library.lock().map_err(|_| "screen library unavailable")?;
            lib.live_mut().factory_ack = true;
            lib.save().map_err(|e| e.to_string())?;
        }
        tracing::info!("factory animation loss acknowledged for the live mode");
        self.emit();
        self.state()
    }

    /// A finished card from a source. Ignored while the live mode is off
    /// or when the GIF page already shows exactly this content.
    pub fn submit(&self, anim: ScreenAnimation, source: &str, name: &str) -> Result<LiveState, String> {
        self.put(anim, source, name)?;
        self.state()
    }

    /// [`Self::submit`], saying whether the card took the place of one from
    /// the same source that was still waiting (that one never goes up now).
    pub fn submit_over_own(&self, anim: ScreenAnimation, source: &str, name: &str) -> Result<bool, String> {
        Ok(self.put(anim, source, name)?.is_some_and(|old| old.source == source))
    }

    /// [`Self::submit`]'s work: the waiting card this one replaced, if any.
    fn put(&self, anim: ScreenAnimation, source: &str, name: &str) -> Result<Option<LiveItem>, String> {
        let content = crate::screen_lib::content_id(&anim);
        {
            let lib = self.library.lock().map_err(|_| "screen library unavailable")?;
            if !lib.live().enabled {
                return Err("live mode is off".into());
            }
            if lib.live_is_showing(&content) {
                tracing::debug!(%source, "live card unchanged; not uploaded again");
                return Ok(None);
            }
        }
        let replaced = {
            let mut rt = self.rt.lock().map_err(|_| "live state unavailable")?;
            if rt.pending.as_ref().is_some_and(|p| p.content == content) {
                return Ok(None);
            }
            // A return that is due stays: if this card has to wait for the
            // budget, the old card should not stay on the screen meanwhile.
            // The newest card wins.
            let replaced = rt
                .pending
                .replace(Pending {
                    anim,
                    content,
                    item: LiveItem { source: source.to_string(), name: crate::screen_lib::clean_name(name) },
                })
                .map(|p| p.item);
            if replaced.is_none() {
                rt.light_since = None;
            }
            if let Some(old) = replaced.as_ref().filter(|old| old.source != source) {
                if !rt.dropped.contains(&old.source) {
                    rt.dropped.push(old.source.clone());
                }
            }
            replaced
        };
        tracing::info!(%source, "live card waiting");
        self.wake();
        self.emit();
        Ok(replaced)
    }

    /// A manual upload used the budget.
    pub fn changed(&self) {
        self.wake();
        self.emit();
    }

    pub fn set_track(&self, track: Option<TrackInfo>) {
        if let Ok(mut rt) = self.rt.lock() {
            rt.track = track;
        }
        self.emit();
    }

    pub fn now_playing_wanted(&self) -> bool {
        self.library.lock().map(|l| l.live().enabled && l.live().now_playing).unwrap_or(false)
    }

    pub fn enabled(&self) -> bool {
        self.library.lock().map(|l| l.live().enabled).unwrap_or(false)
    }

    /// A card could go now without waiting for the budget. A reminder's card
    /// that would have to wait is not sent at all: late, it means nothing.
    pub fn budget_ready(&self) -> bool {
        self.library.lock().map(|mut l| l.live_mut().budget.tokens(now_ms()) >= 1.0).unwrap_or(false)
    }

    /// `source` holds the screen (`on`) or lets go. Lower sources wait
    /// while a higher one holds: the calendar over the focus timer, both
    /// over "Çalan şarkı".
    pub fn set_hold(&self, source: &str, on: bool) {
        let changed = self
            .rt
            .lock()
            .map(|mut rt| {
                let has = rt.holders.iter().any(|h| h == source);
                if on && !has {
                    rt.holders.push(source.to_string());
                } else if !on && has {
                    rt.holders.retain(|h| h != source);
                }
                on != has
            })
            .unwrap_or(false);
        if changed {
            tracing::debug!(%source, on, "live screen hold");
            self.emit();
        }
    }

    /// Anyone holds the screen ("Çalan şarkı" waits).
    pub fn held(&self) -> bool {
        self.rt.lock().map(|rt| !rt.holders.is_empty()).unwrap_or(false)
    }

    pub fn held_by(&self, source: &str) -> bool {
        self.rt.lock().map(|rt| rt.holders.iter().any(|h| h == source)).unwrap_or(false)
    }

    /// Forget a card from `source` that has not gone yet.
    pub fn drop_pending(&self, source: &str) {
        let dropped = self
            .rt
            .lock()
            .map(|mut rt| {
                let mine = rt.pending.as_ref().is_some_and(|p| p.item.source == source);
                if mine {
                    rt.pending = None;
                }
                mine
            })
            .unwrap_or(false);
        if dropped {
            tracing::debug!(%source, "waiting live card dropped");
            self.emit();
        }
    }

    /// A card from `source` is on the GIF page, going there, or waiting.
    pub fn has_card_from(&self, source: &str) -> bool {
        self.card_shown(source) || self.card_waiting(source)
    }

    /// A card from `source` is on the GIF page.
    pub fn card_shown(&self, source: &str) -> bool {
        self.library.lock().map(|l| l.live_source_showing(source)).unwrap_or(false)
    }

    /// A card from `source` on the GIF page, a card from it waiting or
    /// going there, and a return to the user's own picture planned for it
    /// (or under way), read at one moment (the library, then the runtime,
    /// in the worker's order).
    pub fn card_status(&self, source: &str) -> (bool, bool, bool) {
        let Ok(lib) = self.library.lock() else { return (false, false, false) };
        let Ok(rt) = self.rt.lock() else { return (false, false, false) };
        let shown = lib.live_source_showing(source);
        let waiting = rt.pending.as_ref().is_some_and(|p| p.item.source == source)
            || rt.uploading.as_ref().is_some_and(|u| u.source == source);
        let back = rt.back.as_ref().is_some_and(|b| b.source == source) || rt.restore_auto.as_deref() == Some(source);
        (shown, waiting, back)
    }

    /// Whether a card of `source` waiting here was put aside for another
    /// source's card since the last time this was asked.
    pub fn take_dropped(&self, source: &str) -> bool {
        self.rt
            .lock()
            .map(|mut rt| {
                let had = rt.dropped.iter().any(|s| s == source);
                rt.dropped.retain(|s| s != source);
                had
            })
            .unwrap_or(false)
    }

    /// A card from `source` waits or is going to the keyboard.
    pub fn card_waiting(&self, source: &str) -> bool {
        self.rt
            .lock()
            .map(|rt| {
                rt.pending.as_ref().is_some_and(|p| p.item.source == source)
                    || rt.uploading.as_ref().is_some_and(|u| u.source == source)
            })
            .unwrap_or(false)
    }

    /// A song plays now (as the "Çalan şarkı" source last saw it).
    pub fn track_playing(&self) -> bool {
        self.rt.lock().map(|rt| rt.track.as_ref().is_some_and(|t| t.playing)).unwrap_or(false)
    }

    pub fn song_stop(&self) -> SongStop {
        self.library.lock().map(|l| l.live().song_stop).unwrap_or_default()
    }

    /// `source` has nothing to show any more: go back to the user's own
    /// picture after `delay`, unless another card comes first. Only when
    /// the source's card is on the screen (or going there) now.
    pub fn return_after(&self, source: &str, delay: Duration) {
        if !self.enabled() || !self.has_card_from(source) {
            return;
        }
        if let Ok(mut rt) = self.rt.lock() {
            rt.back = Some(LiveBack { source: source.to_string(), at_ms: now_ms() + delay.as_millis() as f64 });
        }
        tracing::info!(%source, secs = delay.as_secs(), "going back to the own picture soon");
        self.wake();
        self.emit();
    }

    /// Source `except` let go of the screen it held since `since_ms` (a game
    /// ended): a card another source left there meanwhile (a meeting's card
    /// during the game) goes after `delay`, back to the user's own picture.
    /// See [`left_on_screen`].
    pub fn back_when_free(&self, delay: Duration, since_ms: f64, except: &str) {
        if !self.enabled() {
            return;
        }
        let Some((showing, shown_ms)) = self.library.lock().ok().map(|l| (l.live_showing(), l.live().last_ms)) else {
            return;
        };
        let source = {
            let Ok(mut rt) = self.rt.lock() else { return };
            let Some(source) = left_on_screen(showing, shown_ms, since_ms, except, &rt) else { return };
            rt.back = Some(LiveBack { source: source.clone(), at_ms: now_ms() + delay.as_millis() as f64 });
            source
        };
        tracing::info!(%source, secs = delay.as_secs(), "a card left from a held screen: going back soon");
        self.wake();
        self.emit();
    }

    /// `source`'s card is over: it lets go of the screen, forgets a card still
    /// waiting, and what was there before the card comes back soon
    /// ([`back_after`]).
    pub fn leave(&self, source: &str) {
        self.set_hold(source, false);
        self.drop_pending(source);
        let song = self.track_playing() && self.now_playing_wanted();
        if let Some(delay) = back_after(self.held_by(crate::games::SOURCE), song || self.held()) {
            self.return_after(source, delay);
        }
    }

    /// Whether the focus timer's card on the screen may stay there after the
    /// app was closed ([`LiveStored::timer_done`]).
    pub fn timer_done(&self) -> bool {
        self.library.lock().is_ok_and(|l| l.live().timer_done)
    }

    pub fn set_timer_done(&self, done: bool) {
        if let Ok(mut lib) = self.library.lock() {
            if std::mem::replace(&mut lib.live_mut().timer_done, done) != done {
                let _ = lib.save();
            }
        }
    }

    /// The user does not want the waiting card on the keyboard: forget it.
    /// The keyboard keeps what it shows now.
    pub fn drop_waiting(&self) -> Result<LiveState, String> {
        let dropped = {
            let mut rt = self.rt.lock().map_err(|_| "live state unavailable")?;
            rt.send_now = false;
            rt.pending.take()
        };
        if let Some(p) = dropped {
            tracing::info!(source = %p.item.source, "waiting live card not sent (user)");
        }
        self.emit();
        self.state()
    }

    /// Send the waiting card now instead of waiting for the budget. Asked
    /// for by the user, so it is counted like a manual upload.
    pub fn send_now(&self) -> Result<LiveState, String> {
        {
            let mut rt = self.rt.lock().map_err(|_| "live state unavailable")?;
            if rt.pending.is_none() {
                return Err("no card is waiting".into());
            }
            rt.send_now = true;
            rt.retry_at = None;
        }
        tracing::info!("sending the waiting live card now");
        self.wake();
        self.state()
    }

    /// A game wants the keyboard left alone, or not any more.
    pub fn set_quiet(&self, quiet: Quiet) {
        let changed = self.rt.lock().is_ok_and(|mut rt| std::mem::replace(&mut rt.quiet, quiet) != quiet);
        if changed {
            tracing::info!(?quiet, "live screen quiet for a game");
            self.wake();
        }
    }

    /// `source` has something to show again: forget its return.
    pub fn cancel_return(&self, source: &str) {
        let cancelled = self
            .rt
            .lock()
            .map(|mut rt| {
                let mine = rt.back.as_ref().is_some_and(|b| b.source == source);
                if mine {
                    rt.back = None;
                }
                mine
            })
            .unwrap_or(false);
        if cancelled {
            tracing::debug!(%source, "return to the own picture cancelled");
            self.emit();
        }
    }

    fn next_wait(&self) -> Duration {
        let record = self.device.usb_record();
        let takes_cards = self.device.takes_cards();
        let Ok(mut lib) = self.library.lock() else { return IDLE };
        let Ok(rt) = self.rt.lock() else { return IDLE };
        let now = now_ms();
        let wait = next_wait(&mut lib, &rt, record.as_deref(), takes_cards, now);
        let held = self.held_up(&rt, now).map_or(Duration::ZERO, |ms| Duration::from_millis(ms.ceil() as u64));
        wait.max(held)
    }

    /// For how long (ms) nothing may be uploaded now, whatever is due: another
    /// write runs, or a light says something.
    fn held_up(&self, rt: &Runtime, now: f64) -> Option<f64> {
        if self.device.flash.current().is_some() {
            return Some(WRITE_LOOK);
        }
        light_wait(rt, self.device.lights.left(now), Instant::now())
    }

    /// [`Self::held_up`] for what would go now: how long it has waited for
    /// lights is noted.
    fn waits(&self, rt: &mut Runtime, now: f64) -> bool {
        if self.held_up(rt, now).is_none() {
            rt.light_since = None;
            return false;
        }
        if self.device.flash.current().is_none() && rt.light_since.is_none() {
            tracing::debug!("the screen waits for a light");
            rt.light_since = Some(Instant::now());
        }
        true
    }

    /// Put a picture back on the GIF page: asked for by the user, or
    /// the screen going back to the own picture. Counted like a manual
    /// upload; it does not wait for the budget.
    fn restore(&self, device: &DeviceHandle) -> bool {
        let now = now_ms();
        let record = device.usb_record();
        let (id, anim) = {
            let Ok(mut lib) = self.library.lock() else { return false };
            let Ok(mut rt) = self.rt.lock() else { return false };
            if rt.uploading.is_some() || rt.retry_at.is_some_and(|t| now < t) {
                return false;
            }
            if rt.restore.is_some() && clock_ack_needed(&lib, record.as_deref()) {
                // Waits for the user's answer (the state says so).
                return false;
            }
            // Only on the keyboard the card is on.
            if record.as_deref().is_some_and(|r| lib.live_card_elsewhere(r)) {
                return false;
            }
            if rt.restore.is_some() && lib.live_restore_target().is_none() {
                // The user put a picture of their own there meanwhile.
                tracing::info!("no card is on the screen any more; nothing to put back");
                put_back(&mut rt, None, None);
                return false;
            }
            if rt.restore.is_some() && self.waits(&mut rt, now) {
                return false;
            }
            let Some(id) = rt.restore.take() else { return false };
            if rt.restore_auto.is_some() && card_ready(&mut lib, &rt, now) {
                // A new card that can go came meanwhile: it replaces the
                // screen, so going back would be an upload for nothing.
                rt.restore_auto = None;
                tracing::debug!("going back skipped; a new card goes instead");
                return false;
            }
            let (id, anim, name) = match lib.picture(&id) {
                Ok((anim, name)) => (id, anim, name),
                Err(e) => {
                    tracing::warn!(%id, "previous picture is gone from the library, Keymotion's goes instead: {e}");
                    let (anim, name) = lib.picture(STILL_ID).expect("always there");
                    (STILL_ID.to_string(), anim, name)
                }
            };
            rt.uploading = Some(LiveItem { source: RESTORING.into(), name });
            (id, anim)
        };
        let auto = self.rt.lock().map(|rt| rt.restore_auto.clone()).unwrap_or(None);
        self.emit();
        let result = device.upload_screen(id.clone(), anim, FeatureId::ScreenLive);
        {
            let Ok(mut lib) = self.library.lock() else { return true };
            let Ok(mut rt) = self.rt.lock() else { return true };
            rt.uploading = None;
            rt.restore_auto = None;
            match &result.error {
                None => {
                    let record = result.record_id.clone().unwrap_or_default();
                    if let Err(e) = lib.uploaded(&record, &id) {
                        tracing::warn!("restore not recorded: {e}");
                    }
                    lib.live_mut().before = None;
                    let _ = lib.save();
                    rt.last_error = None;
                    rt.back_failed = 0;
                    tracing::info!(%id, auto = auto.is_some(), "previous picture put back");
                }
                Some(e) => {
                    tracing::warn!(flash = result.flash_written, "putting the previous picture back failed: {e}");
                    let now = now_ms();
                    if result.flash_written {
                        lib.count_upload(true);
                        let _ = lib.save();
                    }
                    rt.last_error = Some(e.clone());
                    put_back_failed(&mut rt, id, auto, result.flash_written, now);
                }
            }
        }
        self.emit();
        true
    }

    /// One pass: what can go now goes. Whether anything did, or changed.
    fn try_upload(&self, device: &DeviceHandle) -> bool {
        if device.usb_record().is_none() {
            if let Ok(mut rt) = self.rt.lock() {
                rt.back_failed = 0;
            }
        }
        if self.rt.lock().is_ok_and(|rt| quieted(&rt)) {
            return false;
        }
        // A keyboard without a screen of the cards' size: they wait for one
        // that has it, and nothing is charged or written.
        if !device.takes_cards() {
            return false;
        }
        if self.restore(device) {
            self.wake();
            return true;
        }
        let now = now_ms();
        let record = device.usb_record();
        let job = {
            let Ok(mut lib) = self.library.lock() else { return false };
            let Ok(mut rt) = self.rt.lock() else { return false };
            if clock_ack_needed(&lib, record.as_deref()) {
                // No card goes (and nothing is charged) until the user says
                // yes to losing the clock page.
                return false;
            }
            // A card on another keyboard waits for that one. Nor is anything
            // decided while the keyboard is written to: it may be a picture of
            // the user's own.
            let elsewhere = record.as_deref().is_some_and(|r| lib.live_card_elsewhere(r));
            if !elsewhere && device.flash.current().is_none() && go_back(&mut lib, &mut rt, now) {
                drop(rt);
                drop(lib);
                self.emit();
                self.wake();
                return true;
            }
            if !lib.live().enabled || rt.uploading.is_some() || rt.pending.is_none() {
                return false;
            }
            if rt.retry_at.is_some_and(|t| now < t) {
                return false;
            }
            if card_ready(&mut lib, &rt, now) && self.waits(&mut rt, now) {
                return false;
            }
            let keep = rt.pending.as_ref().map_or(0.0, |p| keep_for(&p.item.source));
            if std::mem::take(&mut rt.send_now) {
                // The user's choice: counted, never refused.
                lib.live_mut().budget.charge(now);
            } else if !lib.live_mut().budget.try_take_keeping(now, keep) {
                drop(rt);
                drop(lib);
                self.emit();
                return false;
            }
            let _ = lib.save();
            let job = rt.pending.take().expect("checked above");
            rt.uploading = Some(job.item.clone());
            rt.retry_at = None;
            // What waited to come after an older card (on another keyboard)
            // would take this one off.
            put_back(&mut rt, None, None);
            job
        };
        self.emit();
        tracing::info!(source = %job.item.source, "live upload starting");
        let by = source_feature(&job.item.source);
        let result = device.upload_screen(format!("live:{}", job.item.source), job.anim.clone(), by);
        {
            let Ok(mut lib) = self.library.lock() else { return true };
            let Ok(mut rt) = self.rt.lock() else { return true };
            rt.uploading = None;
            let now = now_ms();
            match &result.error {
                None => {
                    let record = result.record_id.clone().unwrap_or_default();
                    if let Err(e) = lib.live_uploaded(&record, &job.anim, &job.content, &job.item) {
                        tracing::warn!("live upload not recorded: {e}");
                    }
                    rt.last_error = None;
                    rt.back_failed = 0;
                    tracing::info!(source = %job.item.source, "live upload done");
                }
                Some(e) => {
                    tracing::warn!(source = %job.item.source, flash = result.flash_written, "live upload failed: {e}");
                    rt.last_error = Some(e.clone());
                    if result.flash_written {
                        // The flash was touched: it counts, and the page may
                        // be half written, so the card should go again. If it
                        // isn't wanted any more by then, the part of it that
                        // is there goes like a card.
                        let _ = lib.live_cut(result.record_id.as_deref().unwrap_or_default(), &job.item);
                    } else {
                        lib.live_mut().budget.refund(now);
                        let _ = lib.save();
                    }
                    if rt.pending.is_none() && lib.live().enabled {
                        rt.pending = Some(job);
                    }
                    rt.retry_at = Some(now + RETRY_EVERY.as_millis() as f64);
                }
            }
            if std::mem::take(&mut rt.off_meanwhile) && !lib.live().enabled {
                tracing::info!("the live mode was turned off meanwhile; the card goes again");
                put_back(&mut rt, lib.live_restore_target().map(|r| r.id), None);
            }
        }
        self.emit();
        // A newer card may be waiting already.
        self.wake();
        true
    }
}

/// A card waits and may go now (budget, or the user said "send now").
fn card_ready(lib: &mut ScreenLibrary, rt: &Runtime, now: f64) -> bool {
    rt.pending.as_ref().is_some_and(|p| rt.send_now || pending_wait(lib, p, now).is_none())
}

/// A scheduled return is due: turn it into a put-back. True when something
/// changed.
fn go_back(lib: &mut ScreenLibrary, rt: &mut Runtime, now: f64) -> bool {
    let Some(back) = rt.back.clone() else { return false };
    let showing = lib.live_source_showing(&back.source);
    let pending = rt.pending.as_ref().map(|p| p.item.source.as_str());
    let (busy, ready) = back_inputs(&back.source, pending, card_ready(lib, rt, now), rt.uploading.is_some());
    match back_step(&back, now, lib.live().enabled, showing, busy, ready) {
        BackStep::Wait(_) => false,
        BackStep::Drop => {
            tracing::debug!(source = %back.source, "return to the own picture no longer needed");
            rt.back = None;
            true
        }
        BackStep::Go => {
            let Some(target) = lib.live_restore_target() else {
                // No card is there.
                rt.back = None;
                return true;
            };
            if back_wait(lib, rt, &back, now).is_none_or(|ms| ms > 0.0) {
                return false;
            }
            // It does not wait for the budget: a card left on the screen
            // after its source ended is untrue ("Mola" after a stop), and
            // there is at most one return per series or music stop. It is
            // counted like a manual upload (owner's test, 2026-11-10: with
            // the budget empty the break card stayed for an hour). One that
            // failed on the flash does ([`back_wait`]).
            tracing::info!(source = %back.source, id = %target.id, "going back to the own picture");
            rt.back = None;
            put_back(rt, Some(target.id), Some(back.source));
            true
        }
    }
}

fn snapshot(lib: &mut ScreenLibrary, rt: &Runtime, clock_ack_needed: bool) -> LiveState {
    let now = now_ms();
    let live = lib.live_mut();
    let plan = live.budget.plan;
    let tokens = live.budget.tokens(now);
    let next_token_ms = live.budget.ms_until_token(now);
    let pending_wait_ms = rt.pending.as_ref().and_then(|p| pending_wait(lib, p, now));
    let live = lib.live();
    LiveState {
        enabled: live.enabled,
        plan,
        per_day: plan.per_day(),
        burst: plan.burst(),
        tokens,
        next_token_ms,
        pending: rt.pending.as_ref().map(|p| p.item.clone()),
        pending_wait_ms,
        uploading: rt.uploading.clone(),
        last: match (&live.last_source, &live.last_name, live.last_ms) {
            (Some(source), Some(name), Some(at_ms)) => {
                Some(LiveShown { source: source.clone(), name: name.clone(), at_ms })
            }
            _ => None,
        },
        last_error: rt.last_error.clone(),
        now_playing: live.now_playing,
        track: rt.track.clone(),
        // Not offered while it is being put back already.
        restore: if rt.restore.is_some() || rt.uploading.as_ref().is_some_and(|u| u.source == RESTORING) {
            None
        } else {
            lib.live_restore_target()
        },
        showing: lib.live_showing(),
        held: !rt.holders.is_empty(),
        holders: rt.holders.clone(),
        song_stop: live.song_stop,
        own: lib.live_own(),
        going_back: rt.back.clone(),
        factory_ack_needed: factory_ack_needed(lib),
        clock_ack_needed,
    }
}

/// The feature (feature registry) a live card's source belongs to, for the
/// screen upload it causes. A source not named here counts as the live
/// screen itself.
pub fn source_feature(source: &str) -> FeatureId {
    match source {
        crate::agent::cards::SOURCE | crate::agent::engine::TRY_SOURCE => FeatureId::Agents,
        crate::calendar::SOURCE => FeatureId::Calendar,
        crate::games::SOURCE => FeatureId::Games,
        crate::pomodoro::SOURCE => FeatureId::Focus,
        crate::reminders::SOURCE => FeatureId::Reminders,
        _ => FeatureId::ScreenLive,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn live_card_uploads_name_the_feature_of_their_source() {
        use kb_features::{spec_of, FeatureId, Write};
        assert_eq!(source_feature(crate::calendar::SOURCE), FeatureId::Calendar);
        assert_eq!(source_feature(crate::pomodoro::SOURCE), FeatureId::Focus);
        assert_eq!(source_feature(crate::agent::engine::TRY_SOURCE), FeatureId::Agents);
        assert_eq!(source_feature(crate::now_playing::SOURCE), FeatureId::ScreenLive);
        for source in ["agent", "calendar", "game", "now-playing", "pomodoro", "reminder", "restore", "unknown"] {
            assert!(
                spec_of(source_feature(source)).writes.contains(&Write::Screen),
                "{source}: its feature writes to the screen"
            );
        }
    }

    use super::*;

    const H: f64 = HOUR_MS;

    /// 1.4.1 and 1.4.2 asked again at once, for ever: each of these is due
    /// now, and a keyboard that can't show the cards lets none of them go.
    #[test]
    fn what_is_due_waits_quietly_for_a_keyboard_that_shows_the_cards() {
        let now = 1_000_000.0;
        let card = || Pending {
            anim: ScreenAnimation::still(kb_protocol::sonix::screen::Frame::filled(0)),
            content: "c".into(),
            item: LiveItem { source: crate::now_playing::SOURCE.into(), name: "x".into() },
        };
        let back = LiveBack { source: crate::now_playing::SOURCE.into(), at_ms: now - 1.0 };
        let due = [
            ("a put-back asked for", Runtime { restore: Some("own".into()), ..Runtime::default() }),
            ("a planned return", Runtime { back: Some(back), ..Runtime::default() }),
            ("a card", Runtime { pending: Some(card()), ..Runtime::default() }),
            (
                "a card to be tried again",
                Runtime { pending: Some(card()), retry_at: Some(now - 1.0), ..Runtime::default() },
            ),
        ];
        for (what, rt) in due {
            let mut lib = ScreenLibrary::open(None);
            lib.live_mut().enabled = true;
            let mut wait = |takes_cards| next_wait(&mut lib, &rt, None, takes_cards, now);
            assert_eq!(wait(true), Duration::ZERO, "{what}: goes now");
            assert_eq!(wait(false), IDLE, "{what}: nothing to do until the keyboards change");
        }
    }

    #[test]
    fn the_timer_and_the_song_leave_one_upload_for_reminders() {
        let mut b = Budget::default();
        let t0 = 1_000_000.0;
        let keep = keep_for(crate::pomodoro::SOURCE);
        assert_eq!(keep, 1.0);
        assert_eq!(keep_for(crate::now_playing::SOURCE), 1.0);
        assert_eq!(keep_for(crate::reminders::SOURCE), 0.0);
        assert_eq!(keep_for(crate::calendar::SOURCE), 0.0);
        for _ in 0..5 {
            assert!(b.try_take_keeping(t0, keep));
        }
        assert!(!b.try_take_keeping(t0, keep), "the last one is kept");
        assert_eq!(b.ms_until(t0, 1.0), None, "a reminder can still go");
        assert!(b.try_take(t0), "the reminder takes it");
        // One more for the timer needs two: two hours on 24 a day.
        let wait = b.ms_until(t0, 1.0 + keep).unwrap();
        assert!((wait - 2.0 * H).abs() < 1.0, "{wait}");
    }

    #[test]
    fn an_agents_card_goes_only_with_its_return_and_a_spare_in_the_budget() {
        let keep = keep_for(crate::agent::CARD_SOURCE);
        assert_eq!(keep, 2.0);
        let mut b = Budget::default();
        let t0 = 1_000_000.0;
        while b.tokens(t0) > 3.0 {
            assert!(b.try_take(t0));
        }
        assert_eq!(b.tokens(t0), 3.0);
        assert!(b.try_take_keeping(t0, keep), "three: the card goes");
        // Its return (the user's picture) then still leaves one for a
        // reminder.
        b.charge(t0);
        assert_eq!(b.tokens(t0), 1.0);
        assert!(!b.try_take_keeping(t0, keep), "the next card waits");
        assert_eq!(b.ms_until(t0, 1.0), None, "a reminder can still go");
    }

    #[test]
    fn bucket_starts_full_and_refills_hourly() {
        let mut b = Budget::default();
        let t0 = 1_000_000.0;
        assert_eq!(b.tokens(t0), 6.0);
        for _ in 0..6 {
            assert!(b.try_take(t0));
        }
        assert!(!b.try_take(t0), "burst of 6");
        // 24 a day = 1 an hour.
        let wait = b.ms_until_token(t0).unwrap();
        assert!((wait - H).abs() < 1.0, "{wait}");
        assert!(!b.try_take(t0 + 0.5 * H));
        assert!(b.try_take(t0 + H + 1.0));
        // Never above the burst, however long it waits.
        assert_eq!(b.tokens(t0 + 100.0 * H), 6.0);
    }

    #[test]
    fn manual_uploads_charge_but_are_capped_and_refunds_return() {
        let mut b = Budget::default();
        let t = 5.0 * H;
        for _ in 0..20 {
            b.charge(t);
        }
        assert_eq!(b.tokens(t), -6.0, "debt capped at one burst");
        b.refund(t);
        assert_eq!(b.tokens(t), -5.0);
        assert!(b.ms_until_token(t).unwrap() > 5.0 * H);
    }

    #[test]
    fn plans_change_rate_and_cap() {
        let mut b = Budget::default();
        let t = 2.0 * H;
        b.tokens(t);
        b.set_plan(LivePlan::Saver, t);
        assert_eq!(b.tokens(t), 3.0, "capped to the saver burst");
        for _ in 0..3 {
            assert!(b.try_take(t));
        }
        // 8 a day = one every 3 hours.
        assert!((b.ms_until_token(t).unwrap() - 3.0 * H).abs() < 1.0);
        b.set_plan(LivePlan::Heavy, t);
        assert!((b.ms_until_token(t).unwrap() - 0.5 * H).abs() < 1.0);
    }

    #[test]
    fn only_a_card_left_during_the_game_goes_back() {
        let free = Runtime::default();
        let game = crate::games::SOURCE;
        let calendar = || Some(crate::calendar::SOURCE.to_string());
        let start = 10_000.0;
        // A meeting's card that came during the game.
        assert_eq!(left_on_screen(calendar(), Some(start + 5.0), start, game, &free), calendar());
        // One from before the game (a focus session's "Done") stays.
        let done = Some(crate::pomodoro::SOURCE.to_string());
        assert_eq!(left_on_screen(done, Some(start - 5.0), start, game, &free), None);
        assert_eq!(left_on_screen(calendar(), None, start, game, &free), None);
        // The game's own card goes back by itself; the song's is its own.
        assert_eq!(left_on_screen(Some(game.into()), Some(start + 5.0), start, game, &free), None);
        let song = Some(crate::now_playing::SOURCE.to_string());
        assert_eq!(left_on_screen(song, Some(start + 5.0), start, game, &free), None);
        // Someone holds the screen.
        let held = Runtime { holders: vec![crate::pomodoro::SOURCE.into()], ..Runtime::default() };
        assert_eq!(left_on_screen(calendar(), Some(start + 5.0), start, game, &held), None);
        // The game's summary waiting doesn't stop it; another card does.
        let waiting = |source: &str| Runtime {
            pending: Some(Pending {
                anim: ScreenAnimation::still(kb_protocol::sonix::screen::Frame::filled(0)),
                content: String::new(),
                item: LiveItem { source: source.into(), name: String::new() },
            }),
            ..Runtime::default()
        };
        assert_eq!(left_on_screen(calendar(), Some(start + 5.0), start, game, &waiting(game)), calendar());
        let reminder = waiting(crate::reminders::SOURCE);
        assert_eq!(left_on_screen(calendar(), Some(start + 5.0), start, game, &reminder), None);
    }

    #[test]
    fn going_back_waits_its_time_and_gives_way_to_new_cards() {
        let b = LiveBack { source: "pomodoro".into(), at_ms: 1_000.0 };
        assert_eq!(back_step(&b, 400.0, true, true, false, false), BackStep::Wait(600.0));
        assert_eq!(back_step(&b, 1_000.0, true, true, false, false), BackStep::Go);
        // Another card is waiting and can go: it replaces the screen anyway.
        assert_eq!(back_step(&b, 400.0, true, true, false, true), BackStep::Drop);
        assert_eq!(back_step(&b, 2_000.0, true, true, false, true), BackStep::Drop);
        // The source's card is no longer on the page (the user uploaded
        // something, or another source took over).
        assert_eq!(back_step(&b, 2_000.0, true, false, false, false), BackStep::Drop);
        // An upload runs: decide after it.
        assert!(matches!(back_step(&b, 2_000.0, true, false, true, false), BackStep::Wait(_)));
        // Live mode off: nothing goes by itself.
        assert_eq!(back_step(&b, 2_000.0, false, true, false, false), BackStep::Drop);
    }

    /// Owner's test, 2026-11-12: "Dene" on a reminder sends its card at once
    /// and asks for the own picture back after a minute; the card itself,
    /// waiting to go, dropped that return and stayed on the screen.
    #[test]
    fn a_tried_card_still_goes_back_after_its_time() {
        let b = LiveBack { source: "reminder".into(), at_ms: 60_000.0 };
        // The source's own card is about to go: wait for it, do not drop.
        let (busy, ready) = back_inputs("reminder", Some("reminder"), true, false);
        assert!(busy && !ready);
        assert_eq!(back_step(&b, 10.0, true, false, busy, ready), BackStep::Wait(59_990.0));
        // Uploaded and on the page: back after the minute.
        let (busy, ready) = back_inputs("reminder", None, false, false);
        assert_eq!(back_step(&b, 60_000.0, true, true, busy, ready), BackStep::Go);
        // Another source's card about to go still replaces it.
        let (busy, ready) = back_inputs("reminder", Some("now-playing"), true, false);
        assert!(!busy && ready);
        assert_eq!(back_step(&b, 10.0, true, true, busy, ready), BackStep::Drop);
        // The source's own card waiting for the budget does not hold the
        // return (2026-11-10: the break card stayed for an hour).
        let (busy, ready) = back_inputs("reminder", Some("reminder"), false, false);
        assert_eq!(back_step(&b, 60_000.0, true, true, busy, ready), BackStep::Go);
    }

    /// Owner's test, 2026-11-10: the budget was empty, the timer was
    /// stopped, and its break card stayed for an hour. Going back to the own
    /// picture must not wait for the budget.
    #[test]
    fn going_back_does_not_wait_for_an_empty_budget() {
        use crate::dto::{LiveItem, ScreenItemKind};
        use kb_protocol::sonix::screen::{rgb565, Frame, ScreenAnimation};
        let dir = std::env::temp_dir().join(format!("klavye-live-back-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut lib = ScreenLibrary::open(Some(&dir));
        let mine = lib.add("cat", ScreenItemKind::Image, &ScreenAnimation::still(Frame::filled(0))).unwrap();
        lib.uploaded("m", &mine.id).unwrap();
        lib.live_mut().enabled = true;
        let card = ScreenAnimation::still(Frame::filled(rgb565(0, 200, 80)));
        let item = LiveItem { source: "pomodoro".into(), name: "Kısa mola".into() };
        lib.live_uploaded("m", &card, "c1", &item).unwrap();
        let now = now_ms();
        while lib.live_mut().budget.try_take(now) {}
        assert!(lib.live_mut().budget.ms_until_token(now).is_some(), "budget empty");

        let mut rt =
            Runtime { back: Some(LiveBack { source: "pomodoro".into(), at_ms: now - 1.0 }), ..Runtime::default() };
        assert!(go_back(&mut lib, &mut rt, now));
        assert_eq!(rt.restore.as_deref(), Some(mine.id.as_str()), "the own picture goes up now");
        assert_eq!(rt.restore_auto.as_deref(), Some("pomodoro"));
        assert!(rt.back.is_none());

        // A song card waits for the budget too: the return still goes, the
        // song follows when the budget allows (the owner's case at 20:08).
        let song = LiveItem { source: "now-playing".into(), name: "Şarkı".into() };
        let waiting = || Pending { anim: card.clone(), content: "c2".into(), item: song.clone() };
        let mut rt =
            Runtime { back: Some(LiveBack { source: "pomodoro".into(), at_ms: now - 1.0 }), ..Runtime::default() };
        rt.pending = Some(waiting());
        assert!(go_back(&mut lib, &mut rt, now));
        assert_eq!(rt.restore.as_deref(), Some(mine.id.as_str()));

        // The user sends it now: it replaces the screen, no return.
        let mut rt =
            Runtime { back: Some(LiveBack { source: "pomodoro".into(), at_ms: now - 1.0 }), ..Runtime::default() };
        rt.pending = Some(waiting());
        rt.send_now = true;
        assert!(go_back(&mut lib, &mut rt, now));
        assert!(rt.restore.is_none() && rt.back.is_none());

        // With budget left the waiting card goes first: no return either.
        lib.live_mut().budget.set_plan(LivePlan::Heavy, now);
        lib.live_mut().budget.refund(now);
        lib.live_mut().budget.refund(now);
        let mut rt =
            Runtime { back: Some(LiveBack { source: "pomodoro".into(), at_ms: now - 1.0 }), ..Runtime::default() };
        rt.pending = Some(waiting());
        assert!(go_back(&mut lib, &mut rt, now));
        assert!(rt.restore.is_none() && rt.back.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A keyboard whose uploads fail halfway gets its picture sent three times,
    /// the later ones on the budget, and then not before it was plugged in
    /// anew. One that can't be reached is tried as before.
    #[test]
    fn going_back_is_not_sent_for_ever() {
        use crate::dto::ScreenItemKind;
        use kb_protocol::sonix::screen::Frame;
        let dir = std::env::temp_dir().join(format!("klavye-live-back-fails-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut lib = ScreenLibrary::open(Some(&dir));
        let mine = lib.add("cat", ScreenItemKind::Image, &ScreenAnimation::still(Frame::filled(0))).unwrap();
        lib.uploaded("m", &mine.id).unwrap();
        lib.live_mut().enabled = true;
        let item = LiveItem { source: "pomodoro".into(), name: "Kısa mola".into() };
        lib.live_uploaded("m", &ScreenAnimation::still(Frame::filled(7)), "c1", &item).unwrap();
        let start = now_ms();
        while lib.live_mut().budget.try_take(start) {}

        // `hours` of the worker's turns: when something went out (ms).
        let turns = |lib: &mut ScreenLibrary, rt: &mut Runtime, from: f64, hours: f64, flash: bool| {
            let (mut now, mut went) = (from, Vec::new());
            while now < from + hours * HOUR_MS {
                if go_back(lib, rt, now) {
                    let (id, auto) = (rt.restore.take().unwrap(), rt.restore_auto.take());
                    went.push(now - from);
                    if flash {
                        lib.live_mut().budget.charge(now);
                    }
                    put_back_failed(rt, id, auto, flash, now);
                }
                let wait = next_wait(lib, rt, Some("m"), true, now);
                assert!(!wait.is_zero(), "no busy loop");
                now += wait.as_millis() as f64;
            }
            went
        };
        let back = || Some(LiveBack { source: "pomodoro".into(), at_ms: start });
        let mut rt = Runtime { back: back(), ..Runtime::default() };
        let went = turns(&mut lib, &mut rt, start, 24.0, true);
        assert_eq!(went.len(), usize::from(BACK_TRIES), "{went:?}");
        assert!(went[0] == 0.0 && went[1] > HOUR_MS / 4.0, "the first at once, the others on the budget: {went:?}");
        assert!(rt.back.is_some(), "it still waits");
        // The keyboard was out.
        rt.back_failed = 0;
        let went = turns(&mut lib, &mut rt, start + 24.0 * HOUR_MS, 24.0, true);
        assert_eq!(went.len(), usize::from(BACK_TRIES), "{went:?}");
        // Nothing reached the flash: at every retry.
        let mut rt = Runtime { back: back(), ..Runtime::default() };
        let went = turns(&mut lib, &mut rt, start + 48.0 * HOUR_MS, 1.0, false).len() as f64;
        let retries = HOUR_MS / RETRY_EVERY.as_millis() as f64;
        assert!((retries * 0.9..=retries + 1.0).contains(&went), "{went}");
        // What the user asked for is offered again after three.
        let mut rt = Runtime::default();
        for left in [true, true, false] {
            put_back_failed(&mut rt, mine.id.clone(), None, true, start);
            assert_eq!(rt.restore.take().is_some(), left);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A light is seen before the card, but one that never ends holds it up
    /// for no longer than [`CARD_WAITS`]; the next card waits anew.
    #[test]
    fn a_card_waits_for_a_light_but_not_for_ever() {
        let mut rt = Runtime::default();
        let start = Instant::now();
        assert_eq!(light_wait(&rt, None, start), None);
        assert_eq!(light_wait(&rt, Some(300.0), start), Some(300.0));
        rt.light_since = Some(start);
        // Also when the time of day was set back an hour: the light seems to
        // have an hour left.
        let at = |ms: f64| start + Duration::from_secs_f64(ms / 1_000.0);
        assert_eq!(light_wait(&rt, Some(3_600_000.0), at(0.0)), Some(CARD_WAITS));
        let rest = light_wait(&rt, Some(3_600_000.0), at(1_000.0)).unwrap();
        assert!((rest - (CARD_WAITS - 1_000.0)).abs() < 0.01, "{rest}");
        assert_eq!(light_wait(&rt, Some(3_600_000.0), at(CARD_WAITS)), None);
        put_back(&mut rt, Some("own".into()), None);
        assert_eq!(light_wait(&rt, Some(300.0), at(CARD_WAITS + 1.0)), Some(300.0));
    }

    /// The owner's keyboard: nothing was ever uploaded from the app, and
    /// AJAZZ's program is not installed. The card stayed for ever.
    #[test]
    fn with_nothing_known_keymotions_still_comes_after_a_card() {
        use crate::dto::ScreenItemKind;
        use kb_protocol::sonix::screen::{rgb565, Frame};
        let dir = std::env::temp_dir().join(format!("klavye-live-still-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut lib = ScreenLibrary::open(Some(&dir));
        lib.live_mut().enabled = true;
        let item = LiveItem { source: "reminder".into(), name: "Su molası".into() };
        let now = now_ms();
        let goes_back = |lib: &mut ScreenLibrary| {
            lib.live_uploaded("m", &ScreenAnimation::still(Frame::filled(7)), "c1", &item).unwrap();
            let back = Some(LiveBack { source: "reminder".into(), at_ms: now - 1.0 });
            let mut rt = Runtime { back, ..Runtime::default() };
            assert!(go_back(lib, &mut rt, now));
            rt.restore.expect("something comes")
        };
        assert_eq!(goes_back(&mut lib), STILL_ID);
        assert_eq!(lib.live_own(), None, "the pages don't call it the user's");
        let (still, _) = lib.picture(STILL_ID).unwrap();
        assert_eq!((still.frames().len(), still.pages() as u32), (1, lib.live_restore_target().unwrap().pages));
        assert!(still.frames()[0].0.pixels().contains(&rgb565(255, 138, 61)), "the logo's orange");
        // It is there, counted like a manual upload; the next card's place is
        // taken by it again.
        let tokens = lib.live_mut().budget.tokens(now);
        lib.uploaded("m", STILL_ID).unwrap();
        assert!(tokens - lib.live_mut().budget.tokens(now) > 0.99);
        assert_eq!((lib.live_restore_target(), lib.state("m").shown.as_deref()), (None, Some(STILL_ID)));
        assert!(lib.data(STILL_ID).is_ok(), "the pages can draw it");
        assert_eq!(goes_back(&mut lib), STILL_ID);

        // With Keymotion's animation in the library: the frame that shows
        // longest, the whole logo.
        let (dark, logo, faded) = (Frame::filled(1), Frame::filled(2), Frame::filled(3));
        let anim = ScreenAnimation::new(vec![(dark, 20), (logo.clone(), 250), (faded, 30)]).unwrap();
        lib.add("Keymotion", ScreenItemKind::Keymotion, &anim).unwrap();
        assert_eq!(lib.still().frames()[0].0.pixels(), logo.pixels());

        // The user uploaded a picture since: that one, also after it was
        // replaced by a card. Deleted from the library: the still.
        let mine = lib.add("cat", ScreenItemKind::Image, &ScreenAnimation::still(Frame::filled(9))).unwrap();
        lib.uploaded("m", &mine.id).unwrap();
        assert_eq!(goes_back(&mut lib), mine.id);
        lib.remove(&mine.id).unwrap();
        assert_eq!(goes_back(&mut lib), STILL_ID);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_card_whose_upload_was_cut_goes_like_one() {
        use kb_protocol::sonix::screen::Frame;
        let mut lib = ScreenLibrary::open(None);
        lib.live_mut().enabled = true;
        let item = LiveItem { source: "calendar".into(), name: "x".into() };
        let _ = lib.live_cut("m", &item);
        assert!(lib.live_source_showing("calendar") && !lib.live_is_showing("c1"), "the same card may come again");
        let now = now_ms();
        let back = Some(LiveBack { source: "calendar".into(), at_ms: now });
        let mut rt = Runtime { back, ..Runtime::default() };
        assert!(go_back(&mut lib, &mut rt, now));
        assert_eq!(rt.restore.as_deref(), Some(STILL_ID));
        // The next card doesn't take the cut one for the user's picture.
        let _ = lib.live_uploaded("m", &ScreenAnimation::still(Frame::filled(7)), "c1", &item);
        assert_eq!(lib.live_restore_target().unwrap().id, STILL_ID);
    }

    #[test]
    fn what_comes_after_a_card_waits_for_the_cards_keyboard() {
        use kb_protocol::sonix::screen::Frame;
        let mut lib = ScreenLibrary::open(None);
        lib.live_mut().enabled = true;
        let item = LiveItem { source: "calendar".into(), name: "x".into() };
        let _ = lib.live_uploaded("m", &ScreenAnimation::still(Frame::filled(7)), "c1", &item);
        let now = now_ms();
        for rt in [
            Runtime { back: Some(LiveBack { source: "calendar".into(), at_ms: now - 1.0 }), ..Runtime::default() },
            Runtime { restore: Some(STILL_ID.into()), restore_auto: Some("calendar".into()), ..Runtime::default() },
        ] {
            assert_eq!(next_wait(&mut lib, &rt, Some("m"), true, now), Duration::ZERO);
            assert_eq!(next_wait(&mut lib, &rt, Some("another"), true, now), IDLE, "not on that one");
        }
    }

    /// The worker asked again at once, for up to an hour: each of these has
    /// something due that can't go yet.
    #[test]
    fn what_cannot_go_yet_lets_the_worker_sleep() {
        let now = now_ms();
        let card = || {
            Some(Pending {
                anim: ScreenAnimation::still(kb_protocol::sonix::screen::Frame::filled(0)),
                content: "c".into(),
                item: LiveItem { source: "reminder".into(), name: "x".into() },
            })
        };
        let back = || Some(LiveBack { source: "reminder".into(), at_ms: now - 1.0 });
        let mut lib = ScreenLibrary::open(None);
        lib.live_mut().enabled = true;
        let wait = |lib: &mut ScreenLibrary, rt: Runtime| next_wait(lib, &rt, Some("m"), true, now);
        // A tried card whose cable is out, and its return that is due.
        let ahead = Some(now + 5_000.0);
        let rt = Runtime { pending: card(), retry_at: ahead, back: back(), ..Runtime::default() };
        assert_eq!(wait(&mut lib, rt), Duration::from_secs(5));
        // The return of a card whose upload was cut.
        let rt = Runtime { retry_at: ahead, back: back(), ..Runtime::default() };
        assert_eq!(wait(&mut lib, rt), Duration::from_secs(5));
        // A card that failed some time ago and waits for the budget.
        while lib.live_mut().budget.try_take(now) {}
        let rt = Runtime { pending: card(), retry_at: Some(now - 1.0), ..Runtime::default() };
        assert_eq!(wait(&mut lib, rt), IDLE);
    }

    #[test]
    fn a_card_makes_room_for_another_source_but_does_not_wait_for_it() {
        assert_eq!(back_after(false, false), Some(Duration::from_secs(5)));
        assert_eq!(back_after(false, true), Some(Duration::from_secs(15)));
        assert_eq!(back_after(true, true), None, "not during a game: when it ends");
        // The song's card waits for the budget: the reminder's goes all the
        // same when its time is up.
        let b = LiveBack { source: "reminder".into(), at_ms: 15_000.0 };
        let (busy, ready) = back_inputs("reminder", Some("now-playing"), false, false);
        assert_eq!(back_step(&b, 15_000.0, true, true, busy, ready), BackStep::Go);
    }

    #[test]
    fn stored_settings_tolerate_missing_fields() {
        let s: LiveStored = serde_json::from_str("{}").unwrap();
        assert!(!s.enabled && s.now_playing);
        assert!(!s.factory_ack, "older files: turning on asks about the factory animation");
        assert!(s.timer_done, "older files: a summary on the screen stays there");
        assert_eq!(s.song_stop, SongStop::Back, "older files: the own picture comes back");
        assert_eq!(s.budget.plan, LivePlan::Balanced);
        let s: LiveStored = serde_json::from_str(r#"{"enabled":true,"budget":{"plan":"heavy"}}"#).unwrap();
        assert!(s.enabled);
        assert_eq!(s.budget.plan, LivePlan::Heavy);
    }

    #[test]
    fn a_quiet_game_lets_meetings_through_if_the_user_wants() {
        use crate::dto::LiveItem;
        use kb_protocol::sonix::screen::{rgb565, Frame, ScreenAnimation};
        let card = |source: &str| Pending {
            anim: ScreenAnimation::still(Frame::filled(rgb565(0, 200, 80))),
            content: "c".into(),
            item: LiveItem { source: source.into(), name: "x".into() },
        };
        let rt = |quiet, source: &str| Runtime { quiet, pending: Some(card(source)), ..Runtime::default() };
        assert!(!quieted(&rt(Quiet::Off, "game")));
        assert!(quieted(&rt(Quiet::All, crate::calendar::SOURCE)));
        assert!(!quieted(&rt(Quiet::ButReminders, crate::calendar::SOURCE)));
        assert!(!quieted(&rt(Quiet::ButReminders, crate::reminders::SOURCE)));
        assert!(quieted(&rt(Quiet::ButReminders, crate::now_playing::SOURCE)));
        // What the user asks for always goes.
        let asked = Runtime { send_now: true, ..rt(Quiet::All, "now-playing") };
        assert!(!quieted(&asked));
    }
}
