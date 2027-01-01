//! Keys that do something on this computer: open a program, a file, a
//! folder or a web page, type a text the user saved, or start the focus
//! timer ("Quick actions").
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
//! Which way a new action's presses come in is one constant
//! ([`book::WAY`]); a key whose presses don't arrive can get the other way
//! from the page.

pub mod book;
pub mod rules;

use crate::device::DeviceHandle;
use crate::dto::{KeyActionInfo, PomodoroStatus, TrayTexts};
use crate::games::GamesHandle;
use crate::pomodoro::{PomodoroAction, PomodoroHandle};
use crate::profiles::ProfileStore;
use crate::settings::Keymaps;
use book::{Action, ActionJob, ActionsBackup, Book, Busy, KeyPlace, Merged, Way, WAY};
use kb_devices::ConnectionKind;
use kb_features::FeatureId;
use kb_winsys::action_keys::{
    code_of, shortcut_free, shortcut_of, Ids, Listener, Press, Wanted, CODE_SLOTS, SHORTCUT_MODS, SLOTS,
};
use kb_winsys::foreground::{front_window, Front};
use kb_winsys::launch::{self, OpenError};
use kb_winsys::type_text::{type_text, TypeError};
use rules::{ActionOutcome, Hands, Rules, Tell, Trouble, WhyNot};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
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
    /// What a key with it sends: the key's action in the keymap.
    pub key: KeyActionInfo,
    /// It sends a shortcut, not a code of its own: with the app closed the
    /// program in front gets it.
    pub shortcut: bool,
    pub name: String,
    pub on: bool,
    /// A press of its key has started it once.
    pub tried: bool,
    /// The keys this computer gave it. A key with its code that is not
    /// among them was set up on another computer.
    pub keys: Vec<KeyPlace>,
    pub job: ActionJob,
    /// Its file or folder is not there. Looked at only for one that is on
    /// and on this computer's own drives.
    pub missing: bool,
    /// Another program has its shortcut: Windows does not tell the app about
    /// the key ([`ActionsHandle::listen_again`]).
    pub refused: bool,
}

/// An action of a later version of the app: kept, never run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NewerAction {
    pub slot: u8,
    pub key: KeyActionInfo,
    /// Empty when it has none this version can read.
    pub name: String,
    /// A text saved with another Windows account or on another computer:
    /// not of a later version, but it can't be opened here.
    pub locked: bool,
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
    pub outcome: ActionOutcome,
}

/// A program of the Start menu, to choose from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct InstalledApp {
    /// Windows' id of it.
    pub id: String,
    pub name: String,
    /// It has a window on the desktop now.
    pub open: bool,
}

/// A file or folder the user chose, or one of Windows' own folders.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct ChosenPath {
    pub path: String,
    /// As Explorer shows it.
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

/// A receiver sold with some of these keyboards; others have the same ids on
/// their cable.
const RECEIVER: Ids = (0x05AC, 0x024F);

/// A keyboard whose key may stand for an action: SONiX's own ids, and every
/// id of a keyboard on the app's list (receivers of other makers' ids among
/// them). The codes mean nothing on any keyboard, so this only keeps the
/// others' reports from being read at all.
fn ours(vid: u16, pid: u16) -> bool {
    vid == kb_core::detect::SONIX_VID
        || (vid, pid) == RECEIVER
        || kb_devices::catalogue()
            .is_ok_and(|all| all.iter().any(|m| m.modes.iter().any(|mode| (mode.vid, mode.pid) == (vid, pid))))
}

/// What a key of `slot` sends, as the keymap has it.
fn key_of(slot: u8) -> KeyActionInfo {
    match (code_of(slot), shortcut_of(slot)) {
        (Some(usage), _) => KeyActionInfo::Media { usage },
        (_, Some(code)) => KeyActionInfo::Key { modifiers: SHORTCUT_MODS, code },
        _ => KeyActionInfo::Default,
    }
}

/// The slots among a layer's entries.
fn slots_on_keys<'a>(entries: impl Iterator<Item = &'a String>) -> BTreeSet<u8> {
    entries.filter_map(|e| book::slot_in(e)).collect()
}

/// Every key with an action's code, by the keymap records.
fn places(k: &Keymaps) -> Vec<(u8, KeyPlace)> {
    let layers = k.models.iter().flat_map(|(id, m)| [(id, false, &m.base), (id, true, &m.fn_layer)]);
    layers
        .flat_map(|(id, fn_layer, l)| {
            l.entries.iter().filter_map(move |(led, entry)| {
                let at = KeyPlace { keyboard: id.clone(), fn_layer, led: led.parse().ok()? };
                Some((book::slot_in(entry)?, at))
            })
        })
        .collect()
}

/// A keyboard with the ids `from` may be the one whose record is `keyboard`.
/// Not when they are the cable's of another one, and of no receiver: a
/// receiver has ids many share, and some are not on the app's list. Over
/// Bluetooth the ids say nothing, and are not given (`Press::from`).
fn may_be(keyboard: &str, from: Ids) -> bool {
    let Ok(all) = kb_devices::catalogue() else { return true };
    let id = kb_devices::model_of_record(keyboard);
    let has = |m: &kb_devices::Model| m.modes.iter().any(|mode| (mode.vid, mode.pid) == from);
    let any = |kind: ConnectionKind| {
        all.iter().flat_map(|m| &m.modes).any(|mode| mode.kind == kind && (mode.vid, mode.pid) == from)
    };
    let another_cable = any(ConnectionKind::Usb) && !any(ConnectionKind::Dongle) && from != RECEIVER;
    // A keyboard known by its family alone has its ids in its name.
    let named = || keyboard.contains(&format!("{:04x}-{:04x}", from.0, from.1));
    all.iter().find(|m| m.id == id).map_or_else(named, has) || !another_cable
}

/// A key this computer gave `action` has it still, by the keymap records,
/// and the keyboard the press came from (when Windows says) may be its.
fn on_its_key(k: &Keymaps, action: &Action, from: Option<Ids>) -> bool {
    action.keys.iter().filter(|at| from.is_none_or(|ids| may_be(&at.keyboard, ids))).any(|at| {
        let layer = k.models.get(&at.keyboard).map(|m| if at.fn_layer { &m.fn_layer } else { &m.base });
        layer.and_then(|l| l.entries.get(&at.led.to_string())).and_then(|e| book::slot_in(e)) == Some(action.slot)
    })
}

/// Windows' own folders people open most, by their names on this computer.
pub fn usual_folders(app: &AppHandle) -> Vec<ChosenPath> {
    let paths = app.path();
    [paths.download_dir(), paths.document_dir(), paths.picture_dir(), paths.desktop_dir()]
        .into_iter()
        .flatten()
        .filter(|p| p.is_dir())
        .map(|p| {
            let path = p.to_string_lossy().into_owned();
            let own = p.file_name().map(|n| n.to_string_lossy().into_owned());
            let name = kb_winsys::chooser::shown_name(&path).or(own).unwrap_or_else(|| path.clone());
            ChosenPath { path, name }
        })
        .collect()
}

/// The cap of the first key that sends `slot`, as Windows names it
/// ("Num +", "Pause"), from the keymap records.
fn key_name(k: &Keymaps, slot: u8) -> Option<String> {
    k.models.iter().find_map(|(record, m)| {
        let led = [&m.base, &m.fn_layer].into_iter().find_map(|l| {
            l.entries.iter().find(|(_, e)| book::slot_in(e) == Some(slot)).and_then(|(led, _)| led.parse::<u8>().ok())
        })?;
        let id = kb_devices::model_of_record(record);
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
                    runner.pressed(press.slot, press.at, press.from);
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

    /// Listen exactly while some action is on, and only to what the ones
    /// that are on need.
    fn listen(&self, inner: &mut Inner) {
        let wanted = Wanted::of(inner.book.on());
        if inner.listener.as_ref().is_some_and(|l| l.wanted == wanted) {
            return;
        }
        // The old one first: giving the media keys back is the program's,
        // not one listener's.
        let was = inner.listener.take().is_some();
        if wanted.is_empty() {
            if was {
                tracing::info!("no key action is on: not listening any more");
            }
            inner.listening = ActionsListening::Off;
            return;
        }
        if crate::simulated() {
            inner.listening = ActionsListening::On;
            return;
        }
        match Listener::start(wanted, ours, self.presses.clone()) {
            Ok(l) => {
                tracing::info!(
                    codes = l.wanted.codes,
                    shortcuts = l.wanted.shortcuts.len(),
                    "listening for action keys"
                );
                if !l.refused.is_empty() {
                    tracing::warn!(slots = ?l.refused, "another program has these shortcuts: their keys are not heard");
                }
                inner.listener = Some(l);
                inner.listening = ActionsListening::On;
            }
            Err(e) => {
                tracing::warn!("keys with an action are not heard: {e}");
                inner.listening = ActionsListening::Failed;
            }
        }
    }

    /// A key with an action code went down at `at`. A code this computer
    /// did not put on a key that has it still was put there by another one:
    /// it stands for something there, not here.
    pub fn pressed(&self, slot: u8, at: Instant, from: Option<Ids>) -> Option<ActionOutcome> {
        (slot < SLOTS).then_some(())?;
        let waited = at.elapsed();
        let action = self.inner.lock().ok()?.book.get(slot).cloned();
        let action = action.filter(|a| self.with_keymaps(|k| on_its_key(k, a, from)).unwrap_or_default());
        let outcome = rules::press(&self.rules, slot, at, action.as_ref(), self);
        // How long the press waited for others, and what it then took: a
        // slow program holds up every key after it.
        let (waited_ms, took_ms) = (waited.as_millis() as u64, at.elapsed().saturating_sub(waited).as_millis() as u64);
        let kind = action.as_ref().map_or("none", |a| a.job.kind());
        tracing::info!(kind, ?outcome, waited_ms, took_ms, "action key");
        let _ = self.app.emit(EVENT_PRESSED, ActionPressed { slot, outcome });
        if outcome == ActionOutcome::Ran {
            // That it was used, never what it opened.
            crate::usage::record(|t| t.note_feature(FeatureId::Actions, 0));
        }
        if outcome == ActionOutcome::Ran && action.is_some_and(|a| !a.tried) {
            if let Err(e) = self.change(|b| {
                b.set_tried(slot);
                Ok(())
            }) {
                tracing::warn!("{e}");
            }
        }
        Some(outcome)
    }

    /// Everything the UI shows. Looks at the disk for files that are gone:
    /// not on the UI thread.
    pub fn state(&self) -> Result<ActionsState, String> {
        let (book, listening, refused) = {
            let inner = self.inner.lock().map_err(|_| "actions unavailable")?;
            let refused = inner.listener.as_ref().map(|l| l.refused.clone()).unwrap_or_default();
            (inner.book.clone(), inner.listening, refused)
        };
        Ok(state_of(&book, listening, &refused))
    }

    /// Ask Windows once more for what it did not give: the presses, or a
    /// shortcut another program had.
    pub fn listen_again(&self) -> Result<(), String> {
        {
            let mut inner = self.inner.lock().map_err(|_| "actions unavailable")?;
            inner.listener = None;
            self.listen(&mut inner);
        }
        let _ = self.app.emit(EVENT_ACTIONS, self.state()?);
        Ok(())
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

    /// A game may be in front: one Keymotion knows (its session runs, the
    /// user marked it, a launcher lists it), or anything that fills the
    /// screen. With the game session off no launcher's list is read, so a
    /// full screen is all there is to tell a game by; one in a window that
    /// nobody named can't be told from another program.
    fn is_game(&self, front: &Front) -> bool {
        kb_winsys::full_screen_game()
            || fills_the_screen(front)
            || self
                .app
                .try_state::<Arc<GamesHandle>>()
                .is_some_and(|g| g.playing_in_front() || g.game_of(front).is_some())
    }

    fn with_keymaps<T>(&self, f: impl FnOnce(&Keymaps) -> T) -> Option<T> {
        let device = self.app.try_state::<Arc<DeviceHandle>>()?;
        let snap = device.snapshot.lock().ok()?;
        Some(f(&snap.keymaps))
    }

    /// The layer of a keyboard was written (LED → entry, before and now): a
    /// save on the page, or a profile.
    pub fn keys_written(
        &self,
        keyboard: &str,
        fn_layer: bool,
        before: &BTreeMap<String, String>,
        after: &BTreeMap<String, String>,
    ) {
        let given = book::newly_given(before, after);
        if given.is_empty() {
            return;
        }
        let kept = self.change(|b| {
            for (slot, led) in given {
                b.give(slot, KeyPlace { keyboard: keyboard.to_owned(), fn_layer, led });
            }
            Ok(())
        });
        if let Err(e) = kept {
            tracing::warn!("the new action keys do nothing yet: {e}");
        }
    }

    /// Slots of a profile's keys.
    fn in_profiles(&self) -> BTreeSet<u8> {
        let mut slots = BTreeSet::new();
        if let Some(p) = self.app.try_state::<Arc<Mutex<ProfileStore>>>() {
            if let Ok(p) = p.lock() {
                let entries = p.profiles().iter().filter_map(|p| p.keymap.as_ref());
                slots.extend(slots_on_keys(entries.flat_map(|k| k.base.values().chain(k.fn_layer.values()))));
            };
        }
        slots
    }

    /// Slots a new action should not get. Asking Windows about the
    /// shortcuts takes each for a moment, so only when one is wanted.
    fn busy(&self, shortcuts: bool) -> Busy {
        let places = self.with_keymaps(places).unwrap_or_default();
        let mut on_keys = self.in_profiles();
        on_keys.extend(places.iter().map(|(slot, _)| *slot));
        let mut busy = Busy { on_keys, places, ..Default::default() };
        if shortcuts && !crate::simulated() {
            let own = |slot: &u8| {
                self.inner.lock().is_ok_and(|i| i.listener.as_ref().is_some_and(|l| l.wanted.shortcuts.contains(slot)))
            };
            busy.elsewhere = (CODE_SLOTS..SLOTS).filter(|slot| !own(slot) && !shortcut_free(*slot)).collect();
        }
        busy
    }

    /// Add an action, or change the one in `slot`. Its slot. `shortcut`: a
    /// new one's key sends a shortcut, as its code did not arrive.
    pub fn save(&self, slot: Option<u8>, name: &str, job: ActionJob, shortcut: bool) -> Result<u8, String> {
        let way = if shortcut { Way::Shortcut } else { WAY };
        let busy = self.busy(slot.is_none() && way == Way::Shortcut);
        let kind = job.kind();
        let slot = self.change(|b| b.put(slot, name, job, way, &busy))?;
        self.forget(slot);
        tracing::info!(slot, kind, "action saved");
        Ok(slot)
    }

    pub fn set_on(&self, slot: u8, on: bool) -> Result<(), String> {
        self.change(|b| b.set_on(slot, on))
    }

    /// Take out those of `slots` that no key sends any more, on any
    /// keyboard or in a profile: their keys were given something else.
    pub fn tidy(&self, slots: &[u8]) -> Result<(), String> {
        let profiles = self.in_profiles();
        let here = |slot: &u8| {
            let action = self.inner.lock().ok().and_then(|i| i.book.get(*slot).cloned());
            action.is_some_and(|a| self.with_keymaps(|k| on_its_key(k, &a, None)).unwrap_or(true))
        };
        let gone: Vec<u8> = slots.iter().copied().filter(|s| !profiles.contains(s) && !here(s)).collect();
        self.change(|b| {
            for &slot in &gone {
                // Not there any more: nothing to do.
                let _ = b.remove(slot);
            }
            Ok(())
        })?;
        for slot in gone {
            self.forget(slot);
        }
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
        let open = launch::open_programs();
        let list = apps
            .iter()
            .map(|a| InstalledApp { id: a.id.clone(), name: a.name.clone(), open: launch::is_open(a, &open) })
            .collect();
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
            let busy = self.busy(true);
            return self.change(|b| Ok(b.merge(backup, &busy)));
        }
        Ok(self.inner.lock().map_err(|_| "actions unavailable")?.book.same_as(backup))
    }
}

fn state_of(book: &Book, listening: ActionsListening, refused: &[u8]) -> ActionsState {
    let actions: Vec<ActionInfo> = book
        .actions()
        .map(|a| ActionInfo {
            slot: a.slot,
            key: key_of(a.slot),
            shortcut: a.way == Way::Shortcut,
            name: a.name.clone(),
            on: a.on,
            tried: a.tried,
            keys: a.keys.clone(),
            missing: a.on && gone(&a.job),
            refused: a.on && refused.contains(&a.slot),
            job: a.job.clone(),
        })
        .collect();
    let newer: Vec<NewerAction> = book
        .others()
        .map(|(slot, name)| NewerAction { slot, key: key_of(slot), name, locked: book.is_locked_text(slot) })
        .collect();
    ActionsState { full: book.is_full(WAY), actions, newer, listening }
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
        !kb_winsys::session::somebody_there()
    }

    fn wait_for_modifiers(&self) {
        let until = Instant::now() + MODIFIERS_UP_WITHIN;
        while !kb_winsys::held::held_modifiers().is_empty() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn perform(&self, job: &ActionJob) -> Result<(), Trouble> {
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
                Ok(launch::open_app(id, &apps)?)
            }
            ActionJob::Path { path, .. } => Ok(launch::open_path(Path::new(path))?),
            ActionJob::Web { url } => Ok(launch::open_web(url)?),
            ActionJob::Text { text } => {
                if !kb_winsys::held::held_modifiers().is_empty() {
                    return Err(Trouble::NotTyped(WhyNot::Held));
                }
                let Some((window, front)) = front_window() else {
                    return Err(Trouble::NotTyped(WhyNot::NoField));
                };
                // First: the program in front is looked at before typing,
                // and a game must not be, for its anti-cheat's sake.
                if self.is_game(&front) {
                    return Err(Trouble::NotTyped(WhyNot::Game));
                }
                // Into the window just looked at, and no other.
                match type_text(text, window) {
                    // The user went on in the middle of it: that is no fault.
                    Ok(()) | Err(TypeError::Left) => Ok(()),
                    Err(TypeError::Held) => Err(Trouble::NotTyped(WhyNot::Held)),
                    Err(TypeError::Elevated) => Err(Trouble::NotTyped(WhyNot::Admin)),
                    Err(TypeError::NoField) => Err(Trouble::NotTyped(WhyNot::NoField)),
                    Err(TypeError::Failed(e)) => Err(Trouble::Failed(e)),
                }
            }
            ActionJob::Focus => {
                let timer = self.app.try_state::<Arc<PomodoroHandle>>().ok_or(OpenError::Missing)?;
                let running = timer.state().map_err(Trouble::Failed)?.status == PomodoroStatus::Running;
                let next = if running { PomodoroAction::Pause } else { PomodoroAction::Start };
                timer.control(next).map(|_| ()).map_err(Trouble::Failed)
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
        match crate::notify::show(&app_id, &title, &body) {
            Ok(()) => tracing::info!(?what, "action notification given to Windows"),
            Err(e) => tracing::warn!(?what, "action notification not shown: {e}"),
        }
    }
}

/// A notification's title and line.
fn words(t: &TrayTexts, action: &Action, key: Option<&str>, what: Tell) -> (String, String) {
    match what {
        Tell::NotOpened { .. } if matches!(action.job, ActionJob::Text { .. }) => {
            (t.action_text_title.clone(), String::new())
        }
        Tell::NotTyped(why) => {
            let body = match why {
                WhyNot::Admin => &t.action_admin_body,
                WhyNot::Game => &t.action_game_body,
                WhyNot::NoField => &t.action_field_body,
                WhyNot::Held => &t.action_held_body,
            };
            (t.action_text_title.clone(), body.clone())
        }
        Tell::NotOpened { missing } => (
            t.action_missing_title.replace("{name}", &action.name),
            if missing { t.action_missing_body.clone() } else { String::new() },
        ),
        Tell::Resting => {
            (t.action_fast_title.replace("{key}", key.unwrap_or(&action.name)), t.action_fast_body.clone())
        }
    }
}

/// A full-screen or borderless program: a game, or as good as one. The
/// desktop fills the screen too and is none; a program Windows gives no name
/// for counts as one.
fn fills_the_screen(front: &Front) -> bool {
    front.covers_monitor && (front.name.is_empty() || !front.is_shell())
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

    /// A text goes to no full-screen program, known as a game or not.
    #[test]
    fn a_borderless_game_nobody_named_is_one() {
        let front = |name: &str, class: &str, covers_monitor| Front {
            pid: 1,
            name: name.into(),
            path: None,
            class: class.into(),
            covers_monitor,
            minimized: false,
        };
        assert!(fills_the_screen(&front("new-game.exe", "UnityWndClass", true)));
        assert!(fills_the_screen(&front("", "UnityWndClass", true)), "no name: rather not");
        assert!(!fills_the_screen(&front("notepad.exe", "Notepad", false)));
        assert!(!fills_the_screen(&front("explorer.exe", "Progman", true)), "the desktop");
    }

    #[test]
    fn a_key_is_told_what_to_send() {
        assert_eq!(key_of(0), KeyActionInfo::Media { usage: 0x1D0 });
        // Ctrl+Alt+Shift+F8: what `kb measure` puts on Num *.
        assert_eq!(key_of(39), KeyActionInfo::Key { modifiers: 7, code: 0x41 });
        // Every slot's key is found again in a keymap record.
        for slot in 0..SLOTS {
            let action = KeyAction::from(key_of(slot));
            let entry: String = action.encode().unwrap().iter().map(|b| format!("{b:02x}")).collect();
            assert_eq!(book::slot_in(&entry), Some(slot));
        }
    }

    #[test]
    fn the_keys_with_a_code_are_found_on_both_layers() {
        let at = |fn_layer, id| KeyPlace { keyboard: "ajazz-ak980-pro".into(), fn_layer, led: led(id) };
        assert_eq!(places(&keymaps()), [(3, at(false, "kp-plus")), (4, at(true, "a"))]);
    }

    /// A keyboard that went to another computer and came back reports that
    /// one's codes as well: only the keys this one gave do something here.
    #[test]
    fn a_code_another_computer_gave_does_nothing_here() {
        let at = |keyboard: &str, fn_layer, id| KeyPlace { keyboard: keyboard.into(), fn_layer, led: led(id) };
        let action = |keys: Vec<KeyPlace>| Action {
            slot: 3,
            name: "Timer".into(),
            on: true,
            way: Way::Code,
            tried: false,
            keys,
            job: ActionJob::Focus,
            sealed: None,
        };
        let here = |keys: Vec<KeyPlace>| on_its_key(&keymaps(), &action(keys), None);
        assert!(here(vec![at("ajazz-ak980-pro", false, "kp-plus")]));
        assert!(!here(vec![]), "the record alone says nothing");
        assert!(!here(vec![at("ajazz-ak980-pro", false, "a")]), "its key has something else now");
        assert!(!here(vec![at("ajazz-ak980-pro", true, "kp-plus")]));
        assert!(!here(vec![at("ajazz-ak980-pro.aa", false, "kp-plus")]), "another keyboard");
        let plus = action(vec![at("ajazz-ak980-pro", false, "kp-plus")]);
        assert!(on_its_key(&keymaps(), &plus, Some((0x0C45, 0x8009))));
        assert!(!on_its_key(&keymaps(), &plus, Some(another_cable())), "the code came from another keyboard");
    }

    /// The ids of a listed keyboard on its cable that the AK980 PRO has not.
    fn another_cable() -> Ids {
        let all = kb_devices::catalogue().unwrap();
        let own = &all.iter().find(|m| m.id == "ajazz-ak980-pro").unwrap().modes;
        let cables = all.iter().flat_map(|m| &m.modes).filter(|m| m.kind == ConnectionKind::Usb);
        cables
            .map(|m| (m.vid, m.pid))
            .find(|ids| *ids != RECEIVER && !own.iter().any(|m| (m.vid, m.pid) == *ids))
            .unwrap()
    }

    #[test]
    fn a_press_is_matched_to_its_keyboard() {
        // The cable, and the ids the receiver and Bluetooth came with.
        for ids in [(0x0C45, 0x8009), (0x0C45, 0xFEFE), (0x05AC, 0x024F)] {
            assert!(may_be("ajazz-ak980-pro", ids), "{ids:04x?}");
        }
        assert!(!may_be("ajazz-ak980-pro", another_cable()));
        assert!(may_be("ajazz-ak980-pro", (0x0C45, 0x0001)), "ids nobody knows prove nothing");
        // One the app knows by its family alone.
        assert!(may_be("family-0c45-8009-some-keyboard", (0x0C45, 0x8009)));
        assert!(!may_be("family-0c45-9999-some-keyboard", (0x0C45, 0x8009)));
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
            let action = KeyAction::from(key_of(slot));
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
            way: WAY,
            tried: false,
            keys: Vec::new(),
            job: ActionJob::App { id: "x".into() },
            sealed: None,
        };
        assert_eq!(
            words(&t, &a, None, Tell::NotOpened { missing: true }),
            (
                "Couldn't open Spotify".into(),
                "It may have been moved or deleted. Choose it again on the Key mapping page.".into()
            )
        );
        assert_eq!(words(&t, &a, None, Tell::NotOpened { missing: false }).1, "");
        // A text's name is never shown, not even that there is one.
        let text = Action { job: ActionJob::Text { text: "Dear".into() }, ..a.clone() };
        assert_eq!(words(&t, &text, None, Tell::NotOpened { missing: false }).0, "The text couldn't be typed");
        assert!(words(&t, &text, None, Tell::NotTyped(WhyNot::Admin)).1.contains("administrator"));
        assert!(words(&t, &text, None, Tell::NotTyped(WhyNot::Game)).1.contains("game"));
        assert!(words(&t, &text, None, Tell::NotTyped(WhyNot::NoField)).1.contains("text box"));
        assert!(words(&t, &text, None, Tell::NotTyped(WhyNot::Held)).1.contains("Ctrl"));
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
