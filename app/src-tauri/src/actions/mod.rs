//! Keys that do something on this computer: open a program, a file, a
//! folder or a web page, or start the focus timer ("Quick actions").
//!
//! The keyboard sends a code no one uses and knows nothing more
//! (`kb_winsys::action_keys`); what the code stands for is in `actions.json`
//! ([`book`]), and what a press may lead to is in [`rules`]. This module
//! ties them to the app: the listener, the opening, the notifications and
//! the UI.
//!
//! * The listener exists only while some action is on. With none, nothing
//!   of the kind runs.
//! * What the user types is never read (`action_keys` says how that is
//!   kept). The log has the kind of an action and what came of it, never a
//!   name, a path or an address; usage data has none of it either.
//! * Nobody but the user makes, changes or starts one: no command of
//!   keymotion-cli or its pipe touches this module.
//! * With the keyboard simulator the real keyboard is not listened to and
//!   nothing is opened.
//!
//! Until the measurement on a real keyboard has decided how the presses
//! come in ([`book::WAY`]), no page of the app offers any of this.

pub mod book;
pub mod rules;

use crate::device::DeviceHandle;
use crate::dto::{PomodoroStatus, TrayTexts};
use crate::pomodoro::{PomodoroAction, PomodoroHandle};
use crate::profiles::ProfileStore;
use crate::settings::Keymaps;
use book::{Action, ActionJob, ActionsBackup, Book, Merged};
use kb_winsys::action_keys::{code_of, Listener, Press, SLOTS};
use kb_winsys::launch::{self, OpenError};
use rules::{ActionOutcome, Hands, Rules, Tell};
use serde::Serialize;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use ts_rs::TS;

const EVENT_ACTIONS: &str = "actions-changed";
const EVENT_PRESSED: &str = "action-pressed";
/// Presses that wait their turn at most, those of a stuck key among them.
const WAITING: usize = 32;
/// How long a held Ctrl, Shift, Alt or Win is waited for.
const MODIFIERS_UP_WITHIN: Duration = Duration::from_secs(1);

/// One action, for the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ActionInfo {
    pub slot: u8,
    /// The media code a key with it sends: the key's action in the keymap
    /// is `{ kind: "media", usage }`.
    pub usage: u16,
    pub name: String,
    pub on: bool,
    pub job: ActionJob,
    /// Its file or folder is not there. Looked at only for one that is on
    /// and on this computer's own drives.
    pub missing: bool,
}

/// An action of a later version of the app: kept, never run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NewerAction {
    pub slot: u8,
    pub usage: u16,
    /// Empty when it has none this version can read.
    pub name: String,
}

/// Whether presses are heard.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum ActionsListening {
    /// No action is on: nothing listens.
    #[default]
    Off,
    On,
    /// Windows did not allow it.
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ActionsState {
    pub actions: Vec<ActionInfo>,
    pub newer: Vec<NewerAction>,
    /// No room for another one.
    pub full: bool,
    pub listening: ActionsListening,
}

/// A key with an action code was pressed (`action-pressed`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ActionPressed {
    pub slot: u8,
    pub usage: u16,
    pub outcome: ActionOutcome,
}

/// A program of the Start menu, to choose from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct InstalledApp {
    /// Windows' id of it.
    pub id: String,
    pub name: String,
}

#[derive(Default)]
struct Inner {
    book: Book,
    listener: Option<Listener>,
    listening: ActionsListening,
}

pub struct ActionsHandle {
    app: AppHandle,
    dir: Option<PathBuf>,
    inner: Mutex<Inner>,
    rules: Mutex<Rules>,
    /// The Start menu's programs as last read: an id opens only when it is
    /// among them, and reading them takes a moment.
    apps: Mutex<Vec<launch::App>>,
    presses: SyncSender<Press>,
}

/// A keyboard whose key may stand for an action: SONiX's own ids, and every
/// id of a keyboard on the app's list (receivers of other makers' ids among
/// them). The codes mean nothing on any keyboard, so this only keeps the
/// others' reports from being read at all.
fn ours(vid: u16, pid: u16) -> bool {
    /// A receiver sold with some of these keyboards.
    const RECEIVER: (u16, u16) = (0x05AC, 0x024F);
    vid == kb_core::detect::SONIX_VID
        || (vid, pid) == RECEIVER
        || kb_devices::catalogue()
            .is_ok_and(|all| all.iter().any(|m| m.modes.iter().any(|mode| (mode.vid, mode.pid) == (vid, pid))))
}

/// Slots that keys send now, by the keymap records and the profiles.
fn slots_on_keys<'a>(entries: impl Iterator<Item = &'a String>) -> BTreeSet<u8> {
    entries.filter_map(|e| book::slot_in(e)).collect()
}

fn keymap_entries(k: &Keymaps) -> impl Iterator<Item = &String> {
    k.models.values().flat_map(|m| [&m.base, &m.fn_layer]).flat_map(|l| l.entries.values())
}

/// The cap of the first key that sends `slot`, as Windows names it
/// ("Num +", "Pause"), from the keymap records.
fn key_name(k: &Keymaps, slot: u8) -> Option<String> {
    k.models.iter().find_map(|(record, m)| {
        let led = [&m.base, &m.fn_layer].into_iter().find_map(|l| {
            l.entries.iter().find(|(_, e)| book::slot_in(e) == Some(slot)).and_then(|(led, _)| led.parse::<u8>().ok())
        })?;
        let id = record.strip_suffix(".aa").unwrap_or(record);
        let model = kb_devices::catalogue().ok()?.iter().find(|m| m.id == id)?;
        let key = model.geometry.as_ref()?.keys.iter().find(|key| key.led == led)?;
        Some(kb_protocol::sonix::keymap::usage(key.hid).map_or_else(|| key.label.clone(), |u| u.label.to_owned()))
    })
}

impl ActionsHandle {
    pub fn spawn(app: AppHandle, dir: Option<PathBuf>) -> Arc<Self> {
        let (presses, rx) = sync_channel::<Press>(WAITING);
        let book = dir.as_deref().map(Book::load).unwrap_or_default();
        let handle = Arc::new(Self {
            app,
            dir,
            inner: Mutex::new(Inner { book, ..Default::default() }),
            rules: Mutex::default(),
            apps: Mutex::default(),
            presses,
        });
        let runner = handle.clone();
        let started = std::thread::Builder::new().name("actions".into()).spawn(move || {
            for press in rx {
                if press.down {
                    runner.pressed(press.slot, press.at);
                }
            }
        });
        if let Err(e) = started {
            tracing::error!("key actions do not run: {e}");
        }
        if let Ok(mut inner) = handle.inner.lock() {
            handle.listen(&mut inner);
        }
        handle
    }

    /// Listen exactly while some action is on.
    fn listen(&self, inner: &mut Inner) {
        if !inner.book.any_on() {
            if inner.listener.take().is_some() {
                tracing::info!("no key action is on: not listening any more");
            }
            inner.listening = ActionsListening::Off;
            return;
        }
        if inner.listener.is_some() {
            return;
        }
        if crate::simulated() {
            inner.listening = ActionsListening::On;
            return;
        }
        match Listener::start(ours, self.presses.clone()) {
            Ok(l) => {
                tracing::info!("listening for the keys with an action");
                inner.listener = Some(l);
                inner.listening = ActionsListening::On;
            }
            Err(e) => {
                tracing::warn!("keys with an action are not heard: {e}");
                inner.listening = ActionsListening::Failed;
            }
        }
    }

    /// A key with an action code went down at `at`. A code no keymap record
    /// or profile here has was put on the keyboard by another computer: it
    /// stands for something there, not here.
    pub fn pressed(&self, slot: u8, at: Instant) -> Option<ActionOutcome> {
        let usage = code_of(slot)?;
        let action = self.inner.lock().ok()?.book.get(slot).cloned();
        let action = action.filter(|_| self.on_keys().contains(&slot));
        let outcome = rules::press(&self.rules, slot, at, action.as_ref(), self);
        tracing::info!(kind = action.as_ref().map_or("none", |a| a.job.kind()), ?outcome, "action key");
        let _ = self.app.emit(EVENT_PRESSED, ActionPressed { slot, usage, outcome });
        Some(outcome)
    }

    /// "Try" in the list: do it now, on or off. Takes a moment.
    pub fn run_now(&self, slot: u8) -> Result<ActionOutcome, String> {
        let action = self.inner.lock().map_err(|_| "actions unavailable")?.book.get(slot).cloned();
        let action = action.ok_or(book::ERR_UNKNOWN)?;
        let outcome = rules::run(&action, self);
        tracing::info!(kind = action.job.kind(), ?outcome, "action tried");
        Ok(outcome)
    }

    /// Everything the UI shows. Looks at the disk for files that are gone:
    /// not on the UI thread.
    pub fn state(&self) -> Result<ActionsState, String> {
        let (book, listening) = {
            let inner = self.inner.lock().map_err(|_| "actions unavailable")?;
            (inner.book.clone(), inner.listening)
        };
        Ok(state_of(&book, listening))
    }

    /// Change the book, keep it, and tell the UI. Nothing changes when it
    /// can't be kept.
    fn change<T>(&self, f: impl FnOnce(&mut Book) -> Result<T, String>) -> Result<T, String> {
        let out = {
            let mut inner = self.inner.lock().map_err(|_| "actions unavailable")?;
            let mut book = inner.book.clone();
            let out = f(&mut book)?;
            if book != inner.book {
                if let Some(dir) = &self.dir {
                    book.save(dir).map_err(|e| format!("actions not saved: {e}"))?;
                }
                inner.book = book;
            }
            self.listen(&mut inner);
            out
        };
        if let Ok(state) = self.state() {
            let _ = self.app.emit(EVENT_ACTIONS, state);
        }
        Ok(out)
    }

    /// Slots some key sends, here or in a profile.
    fn on_keys(&self) -> BTreeSet<u8> {
        let mut slots = BTreeSet::new();
        if let Some(d) = self.app.try_state::<Arc<DeviceHandle>>() {
            if let Ok(s) = d.snapshot.lock() {
                slots.extend(slots_on_keys(keymap_entries(&s.keymaps)));
            };
        }
        if let Some(p) = self.app.try_state::<Arc<Mutex<ProfileStore>>>() {
            if let Ok(p) = p.lock() {
                let entries = p.profiles().iter().filter_map(|p| p.keymap.as_ref());
                slots.extend(slots_on_keys(entries.flat_map(|k| k.base.values().chain(k.fn_layer.values()))));
            };
        }
        slots
    }

    /// Add an action, or change the one in `slot`. Its slot.
    pub fn save(&self, slot: Option<u8>, name: &str, job: ActionJob) -> Result<u8, String> {
        let on_keys = self.on_keys();
        let kind = job.kind();
        let slot = self.change(|b| b.put(slot, name, job, &on_keys))?;
        self.forget(slot);
        tracing::info!(slot, kind, "action saved");
        Ok(slot)
    }

    pub fn set_on(&self, slot: u8, on: bool) -> Result<(), String> {
        self.change(|b| b.set_on(slot, on))
    }

    /// Keys that send it do nothing from now on; the UI puts them back.
    pub fn remove(&self, slot: u8) -> Result<(), String> {
        self.change(|b| b.remove(slot))?;
        self.forget(slot);
        Ok(())
    }

    fn forget(&self, slot: u8) {
        if let Ok(mut r) = self.rules.lock() {
            r.forget(slot);
        }
    }

    /// The programs of the Start menu. Takes up to a second.
    pub fn installed(&self) -> Result<Vec<InstalledApp>, String> {
        let apps = launch::apps()?;
        let list = apps.iter().map(|a| InstalledApp { id: a.id.clone(), name: a.name.clone() }).collect();
        if let Ok(mut known) = self.apps.lock() {
            *known = apps;
        }
        Ok(list)
    }

    // -------------------------------------------------------------- backups

    /// For a backup file, always ([`Book::backup`]).
    pub fn backup(&self) -> Option<ActionsBackup> {
        Some(self.inner.lock().ok()?.book.backup())
    }

    /// Take over a backup's actions, turned off ([`Book::merge`]), or only
    /// find out which of them are here already.
    pub fn restore(&self, backup: &ActionsBackup, take: bool) -> Result<Merged, String> {
        if take {
            let on_keys = self.on_keys();
            return self.change(|b| Ok(b.merge(backup, &on_keys)));
        }
        Ok(self.inner.lock().map_err(|_| "actions unavailable")?.book.same_as(backup))
    }
}

fn state_of(book: &Book, listening: ActionsListening) -> ActionsState {
    let usage = |slot| code_of(slot).unwrap_or_default();
    let actions: Vec<ActionInfo> = book
        .actions()
        .map(|a| ActionInfo {
            slot: a.slot,
            usage: usage(a.slot),
            name: a.name.clone(),
            on: a.on,
            missing: a.on && gone(&a.job),
            job: a.job.clone(),
        })
        .collect();
    let newer: Vec<NewerAction> =
        book.others().map(|(slot, name)| NewerAction { slot, usage: usage(slot), name }).collect();
    ActionsState { full: actions.len() + newer.len() >= usize::from(SLOTS), actions, newer, listening }
}

/// The file or folder is not there. Never asks another computer, by its
/// name or through a drive letter: that could take long, and tells it who
/// asks.
fn gone(job: &ActionJob) -> bool {
    match job {
        ActionJob::Path { path, .. } => {
            let path = Path::new(path);
            !launch::on_another_computer(path) && std::fs::symlink_metadata(path).is_err()
        }
        _ => false,
    }
}

impl Hands for ActionsHandle {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn away(&self) -> bool {
        kb_winsys::nobody_there()
    }

    fn wait_for_modifiers(&self) {
        let until = Instant::now() + MODIFIERS_UP_WITHIN;
        while !kb_winsys::held::held_modifiers().is_empty() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn perform(&self, job: &ActionJob) -> Result<(), OpenError> {
        if crate::simulated() && *job != ActionJob::Focus {
            return Ok(());
        }
        match job {
            ActionJob::App { id } => {
                let known = |apps: &[launch::App]| apps.iter().any(|a| a.id == *id);
                let mut apps = self.apps.lock().map(|a| a.clone()).unwrap_or_default();
                if !known(&apps) {
                    // First use, or installed since.
                    self.installed().map_err(OpenError::Failed)?;
                    apps = self.apps.lock().map(|a| a.clone()).unwrap_or_default();
                }
                launch::open_app(id, &apps)
            }
            ActionJob::Path { path, .. } => launch::open_path(Path::new(path)),
            ActionJob::Web { url } => launch::open_web(url),
            ActionJob::Focus => {
                let timer = self.app.try_state::<Arc<PomodoroHandle>>().ok_or(OpenError::Missing)?;
                let running = timer.state().map_err(OpenError::Failed)?.status == PomodoroStatus::Running;
                let next = if running { PomodoroAction::Pause } else { PomodoroAction::Start };
                timer.control(next).map(|_| ()).map_err(OpenError::Failed)
            }
        }
    }

    fn tell(&self, action: &Action, what: Tell) {
        let texts = self.app.try_state::<Arc<crate::tray::Background>>().map(|b| b.texts()).unwrap_or_default();
        let key = self
            .app
            .try_state::<Arc<DeviceHandle>>()
            .and_then(|d| d.snapshot.lock().ok().and_then(|s| key_name(&s.keymaps, action.slot)));
        let (title, body) = words(&texts, action, key.as_deref(), what);
        let app_id = crate::notify::app_id(&self.app.config().identifier);
        if let Err(e) = crate::notify::show(&app_id, &title, &body) {
            tracing::warn!("action notification not shown: {e}");
        }
    }
}

/// A notification's title and line.
fn words(t: &TrayTexts, action: &Action, key: Option<&str>, what: Tell) -> (String, String) {
    match what {
        Tell::NotOpened { missing } => (
            t.action_missing_title.replace("{name}", &action.name),
            if missing { t.action_missing_body.clone() } else { String::new() },
        ),
        Tell::Resting => {
            (t.action_fast_title.replace("{key}", key.unwrap_or(&action.name)), t.action_fast_body.clone())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{StoredKeymap, StoredLayer};
    use kb_core::keymap::LayerMap;
    use kb_protocol::sonix::keymap::KeyAction;

    fn led(id: &str) -> u8 {
        kb_devices::reference().unwrap().geometry.as_ref().unwrap().keys.iter().find(|k| k.id == id).unwrap().led
    }

    /// Num + sends action 3, Pause on the Fn layer action 4.
    fn keymaps() -> Keymaps {
        let layer = |id: &str, code: u16| {
            StoredLayer::new(&LayerMap::from([(led(id), KeyAction::Consumer(code)), (1, KeyAction::Disabled)]), 1)
        };
        let mut k = Keymaps::default();
        let stored = StoredKeymap { base: layer("kp-plus", 0x1D3), fn_layer: layer("a", 0x1D4), ..Default::default() };
        k.models.insert("ajazz-ak980-pro".into(), stored);
        k
    }

    #[test]
    fn slots_on_keys_come_from_both_layers() {
        assert_eq!(slots_on_keys(keymap_entries(&keymaps())), BTreeSet::from([3, 4]));
    }

    /// An action key is an ordinary media key in the record: it is written,
    /// read back and shown by a version that knows nothing of actions
    /// (1.4.2 has this same `StoredLayer`).
    #[test]
    fn the_keymap_record_carries_the_codes_as_they_are() {
        let k = keymaps();
        let text = serde_json::to_string(&k).unwrap();
        assert!(text.contains("\"03d30100\""), "{text}");
        let back: Keymaps = serde_json::from_str(&text).unwrap();
        let actions = back.models["ajazz-ak980-pro"].base.actions();
        assert_eq!(actions[&led("kp-plus")], KeyAction::Consumer(0x1D3));
        assert_eq!(StoredLayer::new(&actions, 1).entries, k.models["ajazz-ak980-pro"].base.entries);
    }

    /// Every code, as either family of keyboards keeps it.
    #[test]
    fn both_families_keep_every_code() {
        for slot in 0..SLOTS {
            let action = KeyAction::Consumer(code_of(slot).unwrap());
            assert_eq!(KeyAction::decode(action.encode().unwrap()), Some(action));
            let entry = kb_protocol::aa::keymap::encode(action).unwrap();
            assert_eq!(kb_protocol::aa::keymap::decode(entry), kb_protocol::aa::keymap::Binding::Action(action));
        }
    }

    #[test]
    fn a_key_is_named_by_its_cap() {
        let mut k = keymaps();
        assert_eq!(key_name(&k, 3).as_deref(), Some("Num +"));
        assert_eq!(key_name(&k, 4).as_deref(), Some("A"));
        assert_eq!(key_name(&k, 5), None);
        // The "AA" family's record of the same model.
        let stored = k.models.remove("ajazz-ak980-pro").unwrap();
        k.models.insert("ajazz-ak980-pro.aa".into(), stored);
        assert_eq!(key_name(&k, 3).as_deref(), Some("Num +"));
    }

    #[test]
    fn notifications_name_the_thing_or_the_key() {
        let t = TrayTexts::default();
        let a = Action {
            slot: 3,
            name: "Spotify".into(),
            on: true,
            way: book::WAY,
            job: ActionJob::App { id: "x".into() },
        };
        assert_eq!(
            words(&t, &a, None, Tell::NotOpened { missing: true }),
            (
                "Couldn't open Spotify".into(),
                "It may have been moved or deleted. Choose it again on the Key mapping page.".into()
            )
        );
        assert_eq!(words(&t, &a, None, Tell::NotOpened { missing: false }).1, "");
        assert_eq!(words(&t, &a, Some("Num +"), Tell::Resting).0, "Num + is paused for 10 seconds");
        assert_eq!(words(&t, &a, None, Tell::Resting).0, "Spotify is paused for 10 seconds");
    }

    #[test]
    fn our_keyboards_are_listened_to_and_no_others() {
        for (vid, pid) in [(0x0C45, 0x8009), (0x0C45, 0xFEFE), (0x05AC, 0x024F)] {
            assert!(ours(vid, pid), "{vid:04X}:{pid:04X}");
        }
        // Logitech, Microsoft, Apple's own keyboards.
        for (vid, pid) in [(0x046D, 0xC52B), (0x045E, 0x0745), (0x05AC, 0x0267)] {
            assert!(!ours(vid, pid), "{vid:04X}:{pid:04X}");
        }
    }

    #[test]
    fn another_computers_files_are_not_looked_for() {
        let path = |p: &str| ActionJob::Path { path: p.into(), folder: false };
        assert!(!gone(&path(r"\\server\share\x.pdf")));
        assert!(!gone(&path("//server/share/x.pdf")));
        assert!(gone(&path(r"C:\no such folder here\x.pdf")));
        assert!(!gone(&ActionJob::Focus));
    }
}
