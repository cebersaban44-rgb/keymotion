//! Export and import of the app's own data in one file.
//!
//! # File format (version 1)
//!
//! One UTF-8 JSON object, written with indentation:
//!
//! ```text
//! {
//!   "kind": "kb-backup",            // always this
//!   "version": 1,                   // a newer number is refused
//!   "createdMs": 1794000000000,     // Unix ms
//!   "appVersion": "0.1.0",
//!   "calibration": { "gamma": [..], "gain": [..] },       // calibration.json
//!   "clock": { "autoSync": true },
//!   "keymaps": { "models": { … } },                         // keymap.json
//!   "macros": { "models": { … } },                          // macros.json
//!   "keyboardSettings": { "models": { … } },                // keyboard-settings.json
//!   "pomodoro": { … },                                      // pomodoro.json
//!   "gauges": { … },                                        // gauges.json
//!   "music": { … },                                         // music.json
//!   "reminders": { "settings": { … }, "reminders": [ … ] },
//!   "calendar": { "settings": { … }, "sources": [ { "name", "url", "color", "enabled" } ] },
//!   "lighting": { … },                                      // lighting.json's state
//!   "lightOrder": ["nudges", …],                            // which feature's light covers which, top first
//!   "screen": { "items": [ { "name", "kind", "createdMs", "data": "<base64>" } ] },
//!   "profiles": { "profiles": [ { "id", "name", "modelId", … } ] }  // profiles.json
//!   "actions": { "actions": [ { "slot", "name", "do": { … } } ] }  // actions.json
//!   "trials": { "keyboards": { "<model>@<firmware>": { "unlocked": [..], … } } }  // trials.json
//! }
//! ```
//!
//! Every section is optional; fields not known to this version are ignored.
//! `screen.items[].data` is the library item exactly as stored (the
//! 256-byte header and RGB565 frames, `kb-protocol` `screen::blob`), base64
//! (standard alphabet, padded); it is validated again on import. The
//! factory animation backup is never exported. `calendar.sources` exists
//! only when the user ticked "include calendar addresses": the addresses
//! are secrets and stand in the open in the file.
//!
//! # Import
//!
//! The file is read and checked first ([`inspect`]); the UI shows what it
//! holds and the user picks the parts to restore. Nothing is written to the
//! keyboard: keymaps and macros come back as unsaved edits in their
//! editors, the lighting design as an unsaved edit on the Lighting page
//! (this computer's record of what the keyboard has stays). Settings,
//! reminders and calendars replace this computer's; library items are added
//! to the library (the same picture is stored once). Profiles are added to
//! this computer's, and one with the same id replaces it. A profile's
//! screen picture is a library item, by id: it comes with the screen part.
//!
//! What action keys do (`actions/`) comes turned off, whoever made the file;
//! one this computer has already stays as it is here. A key only holds a
//! number, so the keymaps and profiles of the file get this computer's
//! numbers, and a key whose action is not here goes back to its default. A
//! file without the section (made by 1.4.2 or earlier) keeps its codes as
//! they are.

use crate::actions::book::{move_slots, ActionsBackup, SlotMap};
use crate::actions::ActionsHandle;
use crate::calendar::{CalendarBackup, CalendarHandle};
use crate::device::{DeviceHandle, Request};
use crate::dto::{
    GaugesSettings, KeymapState, MacroInfo, MusicSettings, PomodoroSettings, Reminder, ReminderSettings, ScreenItemKind,
};
use crate::gauges::GaugesHandle;
use crate::music::MusicHandle;
use crate::on_keys::LightOrder;
use crate::pomodoro::PomodoroHandle;
use crate::profiles::{Profile, ProfileStore};
use crate::reminders::RemindersHandle;
use crate::screen_lib::ScreenLibrary;
use crate::settings::{self, ClockSettings, KeyboardSettingsRecord, Keymaps, MacroRecord};
use base64::Engine;
use kb_core::color::LedCalibration;
use kb_protocol::sonix::screen::{self, Panel, ScreenAnimation};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager};
use ts_rs::TS;

pub const KIND: &str = "kb-backup";
pub const VERSION: u32 = 1;
/// Larger files are refused before they are read.
pub const MAX_BYTES: usize = 256 * 1024 * 1024;
/// Library items a file may hold.
const MAX_ITEMS: usize = 500;

/// Errors the UI words itself (`Settings.tsx`).
pub const ERR_NOT_BACKUP: &str = "not a backup";
pub const ERR_NEWER: &str = "backup from a newer version";
pub const ERR_DAMAGED: &str = "backup damaged";
pub const ERR_TOO_LARGE: &str = "backup too large";
pub const ERR_NOTHING_PENDING: &str = "no backup to import";

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

// ------------------------------------------------------------------ format

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Backup {
    pub kind: String,
    pub version: u32,
    #[serde(default)]
    pub created_ms: f64,
    #[serde(default)]
    pub app_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calibration: Option<LedCalibration>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock: Option<ClockBackup>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keymaps: Option<Keymaps>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub macros: Option<MacroRecord>,
    /// What was written to each keyboard's settings page. Restored as this
    /// computer's record, marked as not written from here (the card says
    /// the keyboard may hold others); nothing is sent to the keyboard.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyboard_settings: Option<KeyboardSettingsRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pomodoro: Option<PomodoroSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gauges: Option<GaugesSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub music: Option<MusicSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reminders: Option<RemindersBackup>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calendar: Option<CalendarBackup>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lighting: Option<Map<String, Value>>,
    /// The order the features' lights cover each other in (on_keys.rs);
    /// restored with the lighting part.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light_order: Option<Vec<Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<ScreenBackup>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profiles: Option<ProfilesBackup>,
    /// The guided test's answers on keyboards nobody had tried (trial.rs):
    /// restoring brings the unlocks back, never takes one away.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trials: Option<crate::trial::Trials>,
    /// What the keys with an action do (actions.json).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actions: Option<ActionsBackup>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClockBackup {
    pub auto_sync: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RemindersBackup {
    pub settings: ReminderSettings,
    pub reminders: Vec<Reminder>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ScreenBackup {
    pub items: Vec<ScreenItemBackup>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProfilesBackup {
    #[serde(flatten, with = "crate::profiles::profile_list")]
    pub profiles: Vec<Profile>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenItemBackup {
    pub name: String,
    pub kind: ScreenItemKind,
    #[serde(default)]
    pub created_ms: f64,
    /// Base64 of the stored blob (header + frames).
    pub data: String,
    /// Width and height of its frames; left out for 240×135.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<(u32, u32)>,
}

impl Backup {
    pub fn new(app_version: &str, created_ms: f64) -> Self {
        Self { kind: KIND.into(), version: VERSION, created_ms, app_version: app_version.into(), ..Self::default() }
    }

    pub fn encode(&self) -> Result<Vec<u8>, String> {
        serde_json::to_vec_pretty(self).map_err(|e| e.to_string())
    }
}

impl ScreenItemBackup {
    pub fn new(name: &str, kind: ScreenItemKind, created_ms: f64, blob: &[u8]) -> Self {
        Self { name: name.into(), kind, created_ms, data: B64.encode(blob), size: None }
    }

    /// The same picture, for a screen of `panel`'s size.
    pub fn sized(self, panel: Panel) -> Self {
        let size = (panel != Panel::AK980).then_some((panel.width as u32, panel.height as u32));
        Self { size, ..self }
    }

    /// Decode and check the picture; `None` when it is damaged.
    pub fn animation(&self) -> Option<ScreenAnimation> {
        let panel = self.size.map_or(Some(Panel::AK980), |(w, h)| Panel::new(w, h))?;
        screen::from_blob_on(panel, &B64.decode(self.data.as_bytes()).ok()?).ok()
    }
}

/// Read a backup file: its kind and version first (so a newer file says
/// so even when its sections changed), then the whole of it.
pub fn parse(bytes: &[u8]) -> Result<Backup, String> {
    if bytes.len() > MAX_BYTES {
        return Err(ERR_TOO_LARGE.into());
    }
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let value: Value = serde_json::from_slice(bytes).map_err(|_| ERR_NOT_BACKUP.to_string())?;
    if value.get("kind").and_then(Value::as_str) != Some(KIND) {
        return Err(ERR_NOT_BACKUP.into());
    }
    match value.get("version").and_then(Value::as_u64) {
        Some(v) if v == u64::from(VERSION) => {}
        Some(v) if v > u64::from(VERSION) => return Err(ERR_NEWER.into()),
        _ => return Err(ERR_DAMAGED.into()),
    }
    serde_json::from_value(value).map_err(|e| {
        tracing::info!("backup not read: {e}");
        ERR_DAMAGED.to_string()
    })
}

// ------------------------------------------------------------------ for the UI

/// A part of a backup the user can choose to restore.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum BackupSection {
    Lighting,
    Keymap,
    Macros,
    Screen,
    Calibration,
    Clock,
    Focus,
    Gauges,
    Music,
    Reminders,
    Calendar,
    Profiles,
    Trials,
    KeyboardSettings,
    Actions,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BackupSectionInfo {
    pub section: BackupSection,
    /// Macros, library items, reminders, calendars or profiles in it (0 for
    /// the others; for the calendar, 0 means its settings only).
    pub count: u32,
}

/// What a backup file holds (`backup_inspect`).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BackupSummary {
    pub created_ms: f64,
    pub app_version: String,
    pub sections: Vec<BackupSectionInfo>,
    /// Library items not in this computer's library yet.
    pub screen_new: u32,
    /// Profiles that are added; the others replace the ones here with the
    /// same id.
    pub profiles_new: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ImportedKeymap {
    /// The keyboards' record id (`KeyboardInfo.recordId`).
    pub record_id: String,
    pub state: KeymapState,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ImportedMacros {
    /// The keyboards' record id (`KeyboardInfo.recordId`).
    pub record_id: String,
    pub slots: Vec<Option<MacroInfo>>,
}

/// The outcome of `backup_import`. Keymaps and macros are for the UI to
/// open as unsaved edits; nothing went to the keyboard.
#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BackupImported {
    pub keymaps: Vec<ImportedKeymap>,
    pub macros: Vec<ImportedMacros>,
    /// Parts that could not be restored.
    pub failed: Vec<BackupSection>,
    /// Reminders, calendars, pictures or profiles left out (invalid, over a
    /// limit, or a one-time reminder whose time has passed).
    pub skipped: u32,
    /// Actions of keys that came, turned off.
    pub actions_off: u32,
    /// Keys (in the keymaps and profiles brought in) whose action is not on
    /// this computer: they are back to their default.
    pub action_keys: u32,
}

/// Where an exported file went (`backup_export`).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BackupExported {
    /// File name only.
    pub file: String,
    /// It is in the user's Downloads folder (else Documents or home).
    pub in_downloads: bool,
}

// ------------------------------------------------------------------ checking

struct ReadyItem {
    name: String,
    kind: ScreenItemKind,
    anim: ScreenAnimation,
}

/// A checked backup waiting for the user's choice.
pub struct Pending {
    backup: Backup,
    items: Vec<ReadyItem>,
}

impl Pending {
    /// How many of its profiles aren't among those `here` and come in
    /// beside them ([`ProfileStore::merge`]).
    pub fn new_profiles(&self, here: &[Profile]) -> u32 {
        let all = self.backup.profiles.as_ref().map(|p| p.profiles.as_slice()).unwrap_or_default();
        all.iter().filter(|p| !crate::profiles::replaces_one(here, p)).count() as u32
    }
}

/// The backup waiting for `backup_import` (managed state).
#[derive(Default)]
pub struct PendingImport(pub Mutex<Option<Pending>>);

/// The user's own: what an agent set is for a moment on this computer, and
/// would be theirs in another list.
fn own_reminders(all: impl IntoIterator<Item = Reminder>) -> Vec<Reminder> {
    all.into_iter().filter(|r| r.by.is_none()).collect()
}

/// Check everything an import would use, so it rarely fails half-way:
/// pictures decode and pass the keyboard's limits, keymaps and macros
/// belong to known models, the lighting state has the right shape.
/// `in_library` says whether a picture id is stored here already.
pub fn check(mut backup: Backup, in_library: &dyn Fn(&str) -> bool) -> Result<(Pending, BackupSummary), String> {
    // A file without the section (1.4.2's, or one somebody made up) has no
    // action either: a code on one of its keys must not start one of this
    // computer's.
    backup.actions.get_or_insert_default();
    // Records are kept per record id: the model id, or `<model>.aa` for the
    // "AA" family (`kb_devices::Protocol::record_id`).
    // A keyboard without a model file has no keys, macros or settings here:
    // an id of one was made up.
    let known = |id: &str| !id.starts_with(kb_devices::family::ID_PREFIX) && crate::driver::family::known_record(id);
    if let Some(k) = backup.keymaps.as_mut() {
        k.models.retain(|id, _| known(id));
    }
    if let Some(m) = backup.macros.as_mut() {
        m.models.retain(|id, _| known(id));
    }
    // Only pages a keyboard could take: a known record and a response level
    // in range (the driver refuses others).
    if let Some(k) = backup.keyboard_settings.as_mut() {
        k.models.retain(|id, s| {
            known(id) && kb_protocol::sonix::settings::settings_data(&s.settings.to_protocol()).is_ok()
        });
    }
    if let Some(l) = backup.lighting.take() {
        backup.lighting = Some(crate::lighting::check(Value::Object(l)).map_err(|_| ERR_DAMAGED.to_string())?);
    }
    if let Some(p) = backup.profiles.take() {
        backup.profiles = Some(ProfilesBackup { profiles: crate::profiles::check_backup(p.profiles)? });
    }
    let mut items = Vec::new();
    let mut screen_new = 0;
    if let Some(s) = backup.screen.take() {
        if s.items.len() > MAX_ITEMS {
            return Err(ERR_TOO_LARGE.into());
        }
        for item in s.items {
            if item.kind.built_in() {
                continue;
            }
            let anim = item.animation().ok_or(ERR_DAMAGED)?;
            if !in_library(&crate::screen_lib::content_id(&anim)) {
                screen_new += 1;
            }
            items.push(ReadyItem { name: item.name, kind: item.kind, anim });
        }
    }

    if let Some(r) = backup.reminders.as_mut() {
        r.reminders = own_reminders(std::mem::take(&mut r.reminders));
    }

    let mut sections = Vec::new();
    let mut add = |section, count: usize| sections.push(BackupSectionInfo { section, count: count as u32 });
    if backup.lighting.is_some() || backup.light_order.is_some() {
        add(BackupSection::Lighting, 0);
    }
    if let Some(k) = &backup.keymaps {
        let layers = k.models.values().flat_map(|m| [&m.base, &m.fn_layer]).filter(|l| l.written_ms.is_some()).count();
        if layers > 0 {
            add(BackupSection::Keymap, layers);
        }
    }
    if let Some(m) = &backup.macros {
        let count = m.models.values().map(|m| m.slots.iter().flatten().count()).sum::<usize>();
        if m.models.values().any(|m| m.written_ms.is_some()) {
            add(BackupSection::Macros, count);
        }
    }
    if !items.is_empty() {
        add(BackupSection::Screen, items.len());
    }
    if backup.calibration.is_some() {
        add(BackupSection::Calibration, 0);
    }
    if backup.clock.is_some() {
        add(BackupSection::Clock, 0);
    }
    if backup.pomodoro.is_some() {
        add(BackupSection::Focus, 0);
    }
    if backup.gauges.is_some() {
        add(BackupSection::Gauges, 0);
    }
    if backup.music.is_some() {
        add(BackupSection::Music, 0);
    }
    if let Some(r) = &backup.reminders {
        add(BackupSection::Reminders, r.reminders.len());
    }
    if let Some(c) = &backup.calendar {
        add(BackupSection::Calendar, c.sources.as_ref().map_or(0, Vec::len));
    }
    if let Some(p) = backup.profiles.as_ref().filter(|p| !p.profiles.is_empty()) {
        add(BackupSection::Profiles, p.profiles.len());
    }
    if let Some(t) = backup.trials.as_mut() {
        t.keep_known();
    }
    if let Some(t) = backup.trials.as_ref().filter(|t| t.keyboards.values().any(|k| !k.unlocked.is_empty())) {
        add(BackupSection::Trials, t.keyboards.values().filter(|k| !k.unlocked.is_empty()).count());
    }
    if let Some(k) = backup.keyboard_settings.as_ref().filter(|k| !k.models.is_empty()) {
        add(BackupSection::KeyboardSettings, k.models.len());
    }
    if let Some(known) = backup.actions.as_ref().map(ActionsBackup::known).filter(|n| *n > 0) {
        add(BackupSection::Actions, known);
    }
    let pending = Pending { backup, items };
    let summary = BackupSummary {
        created_ms: pending.backup.created_ms,
        app_version: pending.backup.app_version.chars().take(32).collect(),
        sections,
        screen_new,
        // Who knows this computer's says it ([`Pending::new_profiles`]).
        profiles_new: pending.new_profiles(&[]),
    };
    Ok((pending, summary))
}

// ------------------------------------------------------------------ export

fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_millis() as f64)
}

/// Everything this computer keeps, as one backup.
pub fn collect(app: &AppHandle, with_addresses: bool) -> Result<Backup, String> {
    let mut b = Backup::new(&app.package_info().version.to_string(), now_ms());
    {
        let device = app.state::<Arc<DeviceHandle>>();
        let snap = device.snapshot.lock().map_err(|_| "device state unavailable")?;
        b.calibration = Some(snap.calibration);
        b.clock = Some(ClockBackup { auto_sync: snap.clock.auto_sync });
        b.keymaps = Some(snap.keymaps.clone());
        b.macros = Some(snap.macros.clone());
        b.keyboard_settings = Some(snap.keyboard_settings.clone()).filter(|k| !k.models.is_empty());
    }
    b.pomodoro = Some(app.state::<Arc<PomodoroHandle>>().state()?.settings);
    b.gauges = Some(app.state::<Arc<GaugesHandle>>().state()?.settings);
    b.music = Some(app.state::<Arc<MusicHandle>>().state()?.settings);
    let reminders = app.state::<Arc<RemindersHandle>>().state()?;
    b.reminders = Some(RemindersBackup {
        settings: reminders.settings,
        reminders: own_reminders(reminders.reminders.into_iter().map(|r| r.reminder)),
    });
    b.calendar = Some(app.state::<Arc<CalendarHandle>>().export(with_addresses)?);
    if let Ok(dir) = app.path().app_config_dir() {
        b.lighting = crate::lighting::load(&dir);
        b.light_order = Some(LightOrder::load(&dir).values());
    }
    let library = app.state::<Arc<Mutex<ScreenLibrary>>>();
    let lib = library.lock().map_err(|_| "screen library unavailable")?;
    let mut items = Vec::new();
    // Built-in items stay out: the app has them already.
    for item in lib.state("").items.iter().filter(|i| !i.kind.built_in()) {
        match lib.data(&item.id) {
            Ok(blob) => items.push(
                ScreenItemBackup::new(&item.name, item.kind, item.created_ms, &blob)
                    .sized(item.panel().unwrap_or(Panel::AK980)),
            ),
            Err(e) => tracing::warn!(id = %item.id, "library item left out of the backup: {e}"),
        }
    }
    b.screen = Some(ScreenBackup { items });
    drop(lib);
    let profiles = app.state::<Arc<Mutex<ProfileStore>>>();
    let profiles = profiles.lock().map_err(|_| "profiles unavailable")?.profiles().to_vec();
    b.profiles = Some(ProfilesBackup { profiles });
    b.actions = app.state::<Arc<ActionsHandle>>().backup();
    b.trials =
        app.path().app_config_dir().ok().map(|d| crate::trial::Trials::load(&d)).filter(|t| !t.keyboards.is_empty());
    Ok(b)
}

/// A file name the user's system accepts: no path or reserved characters,
/// not empty, `.json` at the end.
pub fn file_name(stem: &str) -> String {
    let stem = stem.trim();
    let stem = stem.strip_suffix(".json").unwrap_or(stem);
    let cleaned: String =
        stem.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '-' } else { c }).take(100).collect();
    let cleaned = cleaned.trim().trim_end_matches(['.', ' ']).to_string();
    const RESERVED: [&str; 4] = ["CON", "PRN", "AUX", "NUL"];
    let reserved = RESERVED.contains(&cleaned.to_ascii_uppercase().as_str())
        || (cleaned.len() == 4
            && ["COM", "LPT"].iter().any(|p| cleaned.to_ascii_uppercase().starts_with(p))
            && cleaned.as_bytes()[3].is_ascii_digit());
    match (cleaned.is_empty(), reserved) {
        (true, _) => "backup.json".into(),
        (false, true) => format!("{cleaned}-backup.json"),
        (false, false) => format!("{cleaned}.json"),
    }
}

/// `dir/name`, or `dir/name (2)` … when taken.
pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let stem = name.strip_suffix(".json").unwrap_or(name);
    (2..1000).map(|n| dir.join(format!("{stem} ({n}).json"))).find(|p| !p.exists()).unwrap_or(first)
}

/// Write `bytes` to a new file in `dir` (whole or not at all).
pub fn write_new(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let path = unique_path(dir, &file_name(name));
    let tmp = path.with_extension("json.tmp");
    if let Err(e) = fs::write(&tmp, bytes).and_then(|()| fs::rename(&tmp, &path)) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(path)
}

// ------------------------------------------------------------------ import

/// Give the keys of the file's keymaps (`keys`) and profiles (`profiles`)
/// this computer's action numbers. How many keys lost their action.
fn follow_actions(b: &mut Backup, slots: &SlotMap, keys: bool, profiles: bool) -> u32 {
    let mut dropped = 0;
    if let Some(k) = b.keymaps.as_mut().filter(|_| keys) {
        for m in k.models.values_mut() {
            dropped += move_slots(&mut m.base.entries, slots) + move_slots(&mut m.fn_layer.entries, slots);
        }
    }
    if let Some(p) = b.profiles.as_mut().filter(|_| profiles) {
        for k in p.profiles.iter_mut().filter_map(|p| p.keymap.as_mut()) {
            dropped += move_slots(&mut k.base, slots) + move_slots(&mut k.fn_layer, slots);
        }
    }
    dropped
}

/// Restore the chosen parts of a checked backup. A part that fails is
/// reported and the others still go ahead.
pub fn apply(app: &AppHandle, pending: Pending, sections: &[BackupSection]) -> BackupImported {
    let Pending { backup: mut b, items } = pending;
    let mut out = BackupImported::default();
    let want = |s: BackupSection| sections.contains(&s);
    // First: the keys in the other parts follow where the actions went.
    if let Some(theirs) = b.actions.take() {
        let handle = app.state::<Arc<ActionsHandle>>();
        let merged = handle.restore(&theirs, want(BackupSection::Actions)).or_else(|e| {
            tracing::warn!("key actions not restored: {e}");
            out.failed.push(BackupSection::Actions);
            handle.restore(&theirs, false)
        });
        let merged = merged.unwrap_or_default();
        out.actions_off = merged.added;
        out.skipped += merged.left;
        out.action_keys =
            follow_actions(&mut b, &merged.slots, want(BackupSection::Keymap), want(BackupSection::Profiles));
    }
    let run = |section: BackupSection, out: &mut BackupImported, f: &mut dyn FnMut() -> Result<u32, String>| {
        if !want(section) {
            return;
        }
        match f() {
            Ok(skipped) => out.skipped += skipped,
            Err(e) => {
                tracing::warn!(?section, "backup part not restored: {e}");
                out.failed.push(section);
            }
        }
    };
    let config_dir = app.path().app_config_dir().ok();
    let device = app.state::<Arc<DeviceHandle>>();

    if b.lighting.is_some() || b.light_order.is_some() {
        run(BackupSection::Lighting, &mut out, &mut || {
            if let Some(state) = &b.lighting {
                let dir = config_dir.as_deref().ok_or("no config directory")?;
                let merged = crate::lighting::merge_import(crate::lighting::load(dir), state.clone());
                crate::lighting::save(dir, merged).map_err(|e| format!("lighting not saved: {e}"))?;
            }
            if let Some(order) = &b.light_order {
                let order = LightOrder::from_values(order.clone()).top_down().to_vec();
                device.call(|reply| Request::SetLightOrder(Some(order), reply))?;
            }
            Ok(0)
        });
    }
    if let Some(cal) = b.calibration {
        run(BackupSection::Calibration, &mut out, &mut || {
            let cal = cal.sanitized();
            if let Ok(mut s) = device.snapshot.lock() {
                s.calibration = cal;
            }
            device.send(Request::SetCalibration(cal))?;
            if let Some(dir) = &config_dir {
                settings::save_calibration(dir, cal).map_err(|e| format!("calibration not saved: {e}"))?;
            }
            Ok(0)
        });
    }
    if let Some(clock) = b.clock {
        run(BackupSection::Clock, &mut out, &mut || {
            device.call(|reply| Request::SetClockAuto(clock.auto_sync, reply)).map(|_: ClockSettings| 0)
        });
    }
    if let Some(p) = b.pomodoro {
        run(BackupSection::Focus, &mut out, &mut || app.state::<Arc<PomodoroHandle>>().configure(p.clone()).map(|_| 0));
    }
    if let Some(g) = b.gauges.clone() {
        run(BackupSection::Gauges, &mut out, &mut || app.state::<Arc<GaugesHandle>>().configure(g.clone()).map(|_| 0));
    }
    if let Some(m) = b.music.clone() {
        run(BackupSection::Music, &mut out, &mut || app.state::<Arc<MusicHandle>>().configure(m.clone()).map(|_| 0));
    }
    if let Some(r) = b.reminders.clone() {
        run(BackupSection::Reminders, &mut out, &mut || {
            let handle = app.state::<Arc<RemindersHandle>>();
            handle.configure(r.settings.clone())?;
            handle.remove_own()?;
            let mut skipped = 0;
            for mut reminder in r.reminders.clone() {
                reminder.id.clear();
                if handle.save_reminder(reminder).is_err() {
                    skipped += 1;
                }
            }
            Ok(skipped)
        });
    }
    if let Some(c) = b.calendar.clone() {
        run(BackupSection::Calendar, &mut out, &mut || app.state::<Arc<CalendarHandle>>().import(c.clone()));
    }
    if !items.is_empty() {
        run(BackupSection::Screen, &mut out, &mut || {
            let library = app.state::<Arc<Mutex<ScreenLibrary>>>();
            let mut lib = library.lock().map_err(|_| "screen library unavailable")?;
            let mut skipped = 0;
            for item in &items {
                if let Err(e) = lib.add(&item.name, item.kind, &item.anim) {
                    tracing::warn!("library item not restored: {e}");
                    skipped += 1;
                }
            }
            Ok(skipped)
        });
    }
    if let Some(k) = b.keyboard_settings.clone() {
        run(BackupSection::KeyboardSettings, &mut out, &mut || {
            device.call(|reply| Request::ImportKeyboardSettings(k.clone(), reply)).map(|()| 0)
        });
    }
    if let Some(p) = b.profiles {
        run(BackupSection::Profiles, &mut out, &mut || {
            let store = app.state::<Arc<Mutex<ProfileStore>>>();
            let mut store = store.lock().map_err(|_| "profiles unavailable")?;
            store.merge(p.profiles.clone(), now_ms())
        });
    }
    if let Some(t) = &b.trials {
        run(BackupSection::Trials, &mut out, &mut || {
            for (key, k) in &t.keyboards {
                let steps: Vec<_> = k.unlocked.iter().copied().collect();
                let key = key.clone();
                device.call(|reply| crate::device::Request::TrialBringIn { key, steps, reply })?;
            }
            Ok(0)
        });
    }
    if want(BackupSection::Keymap) {
        out.keymaps = b
            .keymaps
            .iter()
            .flat_map(|k| &k.models)
            .map(|(id, k)| ImportedKeymap { record_id: id.clone(), state: KeymapState::from(k) })
            .collect();
    }
    if want(BackupSection::Macros) {
        out.macros = b
            .macros
            .iter()
            .flat_map(|m| &m.models)
            .map(|(id, m)| ImportedMacros {
                record_id: id.clone(),
                slots: m.slots.iter().map(|s| s.as_ref().map(MacroInfo::from)).collect(),
            })
            .collect();
    }
    tracing::info!(?sections, failed = ?out.failed, skipped = out.skipped, "backup imported");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::CalendarSourceBackup;
    use crate::dto::CalendarSettings;
    use crate::settings::{StoredKeymap, StoredLayer, StoredMacro, StoredMacros, StoredStep};
    use kb_core::keymap::LayerMap;
    use kb_protocol::sonix::keymap::KeyAction;
    use kb_protocol::sonix::macros::{MacroStep, StepKind};
    use kb_protocol::sonix::screen::{rgb565, test_pattern, Frame};

    const MODEL: &str = "ajazz-ak980-pro";

    fn sample() -> Backup {
        let mut b = Backup::new("0.1.0", 1_794_000_000_000.0);
        b.calibration = Some(LedCalibration { gamma: [2.0, 2.4, 1.8], gain: [0.85, 1.0, 0.9] });
        b.clock = Some(ClockBackup { auto_sync: false });
        let mut keymaps = Keymaps::default();
        keymaps.models.insert(
            MODEL.into(),
            StoredKeymap {
                fn_layer: StoredLayer::new(&LayerMap::from([(33, KeyAction::key(0x04))]), 1),
                ..StoredKeymap::default()
            },
        );
        keymaps.models.insert("unknown-model".into(), StoredKeymap::default());
        b.keymaps = Some(keymaps);
        let mut macros = MacroRecord::default();
        macros.models.insert(
            MODEL.into(),
            StoredMacros {
                slots: vec![
                    Some(StoredMacro {
                        name: "imza".into(),
                        steps: vec![StoredStep(MacroStep::new(StepKind::KeyDown, 0x04, 20))],
                    }),
                    None,
                ],
                written_ms: Some(1),
                ..Default::default()
            },
        );
        b.macros = Some(macros);
        let mut kbs = KeyboardSettingsRecord::default();
        let written = |level| crate::dto::StoredKeyboardSettings {
            settings: crate::dto::KeyboardSettings {
                response_level: level,
                lock_windows_key: true,
                ..crate::dto::KeyboardSettings::driver_default()
            },
            written_ms: Some(1),
        };
        kbs.models.insert(MODEL.into(), written(1));
        kbs.models.insert("unknown-model".into(), written(1));
        kbs.models.insert("ajazz-ak980-v2-pro".into(), written(9));
        b.keyboard_settings = Some(kbs);
        b.pomodoro = Some(PomodoroSettings::default());
        b.gauges = Some(GaugesSettings::default());
        b.music = Some(MusicSettings {
            enabled: true,
            mode: crate::dto::MusicMode::Wave,
            center: true,
            sensitivity: 150,
            ..MusicSettings::default()
        });
        b.reminders = Some(RemindersBackup {
            settings: ReminderSettings::default(),
            reminders: vec![
                Reminder { title: "Su iç".into(), ..Reminder::default() },
                // From a file somebody changed: no agent's is counted or comes.
                Reminder { title: "Tests".into(), by: Some("codex".into()), ..Reminder::default() },
            ],
        });
        b.calendar = Some(CalendarBackup { settings: CalendarSettings::default(), sources: None });
        b.lighting = serde_json::json!({ "tab": "effects", "perKey": { "33": "#ff8a3d" } }).as_object().cloned();
        let still = ScreenAnimation::still(test_pattern());
        let anim = ScreenAnimation::new(vec![(Frame::filled(rgb565(255, 0, 0)), 50), (Frame::filled(0), 50)]).unwrap();
        b.screen = Some(ScreenBackup {
            items: vec![
                ScreenItemBackup::new("Desen", ScreenItemKind::Image, 1.0, &screen::blob_unpadded(&still)),
                ScreenItemBackup::new("Kırmızı", ScreenItemKind::Animation, 2.0, &screen::blob_unpadded(&anim)),
                ScreenItemBackup::new("AJAZZ", ScreenItemKind::Factory, 0.0, &screen::blob_unpadded(&still)),
            ],
        });
        let profile = Profile {
            id: "p1".into(),
            name: "Oyun".into(),
            created_ms: 1.0,
            updated_ms: 1.0,
            model_id: MODEL.into(),
            lighting: None,
            keymap: None,
            macros: Some(Vec::new()),
            screen: None,
        };
        let alien = Profile { id: "p2".into(), model_id: "unknown-model".into(), ..profile.clone() };
        b.profiles = Some(ProfilesBackup { profiles: vec![profile, alien] });
        b
    }

    #[test]
    fn a_backup_reads_back_as_written() {
        let b = sample();
        let bytes = b.encode().unwrap();
        let text = std::str::from_utf8(&bytes).unwrap();
        assert!(text.contains(r#""kind": "kb-backup""#) && text.contains(r#""version": 1"#), "{text}");
        assert_eq!(parse(&bytes).unwrap(), b);
        let mut bom = b"\xEF\xBB\xBF".to_vec();
        bom.extend_from_slice(&bytes);
        assert_eq!(parse(&bom).unwrap(), b, "a byte order mark from an editor is fine");
        // Sections are optional; unknown fields are ignored.
        let small = parse(br#"{"kind":"kb-backup","version":1,"later":{"x":1}}"#).unwrap();
        assert_eq!(small.keymaps, None);
    }

    #[test]
    fn music_settings_come_back_and_an_older_backup_has_none() {
        let b = sample();
        let text = String::from_utf8(b.encode().unwrap()).unwrap();
        assert!(text.contains(r#""music""#) && text.contains(r#""mode": "wave""#), "{text}");
        assert_eq!(parse(&b.encode().unwrap()).unwrap().music, b.music);
        // A backup from before music mode: no section, nothing restored.
        let old = parse(br#"{"kind":"kb-backup","version":1,"gauges":{"enabled":true}}"#).unwrap();
        assert_eq!(old.music, None);
        let (_, summary) = check(old, &|_| false).unwrap();
        assert!(!summary.sections.iter().any(|i| i.section == BackupSection::Music));
        // A damaged value is put back in range when it is applied.
        let odd = parse(br#"{"kind":"kb-backup","version":1,"music":{"sensitivity":900}}"#).unwrap();
        assert_eq!(odd.music.map(|m| m.sanitized().sensitivity), Some(200));
    }

    #[test]
    fn other_files_and_versions_are_refused() {
        assert_eq!(parse(b"not json"), Err(ERR_NOT_BACKUP.into()));
        assert_eq!(parse(br#"{"version":1}"#), Err(ERR_NOT_BACKUP.into()));
        assert_eq!(parse(br#"{"kind":"kb-backup","version":2,"keymaps":"changed"}"#), Err(ERR_NEWER.into()));
        assert_eq!(parse(br#"{"kind":"kb-backup"}"#), Err(ERR_DAMAGED.into()));
        assert_eq!(parse(br#"{"kind":"kb-backup","version":1,"clock":"x"}"#), Err(ERR_DAMAGED.into()));
    }

    #[test]
    fn checking_counts_what_can_be_restored() {
        let b = sample();
        let still_id = crate::screen_lib::content_id(&ScreenAnimation::still(test_pattern()));
        let (pending, summary) = check(b, &|id| id == still_id).unwrap();
        let count = |s| summary.sections.iter().find(|i| i.section == s).map(|i| i.count);
        assert_eq!(count(BackupSection::Keymap), Some(1));
        assert_eq!(count(BackupSection::Macros), Some(1));
        assert_eq!(count(BackupSection::Screen), Some(2), "the factory animation never comes in");
        assert_eq!(count(BackupSection::Reminders), Some(1));
        assert_eq!(count(BackupSection::Calendar), Some(0), "settings only: no addresses in the file");
        assert_eq!(count(BackupSection::Lighting), Some(0));
        assert_eq!(count(BackupSection::Profiles), Some(1), "a profile for an unknown model is left out");
        assert_eq!(summary.profiles_new, 1);
        let p1 = pending.backup.profiles.as_ref().unwrap().profiles[0].clone();
        let other = Profile { id: "p3".into(), ..p1.clone() };
        assert_eq!(pending.new_profiles(std::slice::from_ref(&other)), 1, "added beside the one here");
        assert_eq!(pending.new_profiles(&[other, p1]), 0, "it replaces the one with its id");
        assert_eq!(count(BackupSection::Music), Some(0));
        assert_eq!(
            count(BackupSection::KeyboardSettings),
            Some(1),
            "an unknown model and a level out of range are left out"
        );
        let kbs = pending.backup.keyboard_settings.as_ref().unwrap();
        assert!(kbs.models[MODEL].settings.lock_windows_key);
        assert_eq!(summary.screen_new, 1, "one picture is in the library already");
        assert_eq!(pending.items.len(), 2);
        assert!(!pending.backup.keymaps.as_ref().unwrap().models.contains_key("unknown-model"));
        assert!(pending.backup.screen.is_none(), "the encoded copy is not kept");
    }

    #[test]
    fn damaged_pictures_and_lighting_are_refused() {
        let mut b = sample();
        b.screen.as_mut().unwrap().items[0].data = B64.encode([1u8, 2, 3]);
        assert_eq!(check(b, &|_| false).err(), Some(ERR_DAMAGED.into()));
        let mut b = sample();
        b.screen.as_mut().unwrap().items[0].data = "***".into();
        assert_eq!(check(b, &|_| false).err(), Some(ERR_DAMAGED.into()));
        let mut b = sample();
        b.lighting = serde_json::json!({ "perKey": "x".repeat(crate::lighting::MAX_BYTES) }).as_object().cloned();
        assert_eq!(check(b, &|_| false).err(), Some(ERR_DAMAGED.into()));
        let mut b = sample();
        b.profiles.as_mut().unwrap().profiles[0].macros = None;
        assert_eq!(check(b, &|_| false).err(), Some(ERR_DAMAGED.into()), "a profile with nothing in it");
        // A backup without the section is fine.
        let mut b = sample();
        b.profiles = None;
        let (_, summary) = check(b, &|_| false).unwrap();
        assert!(!summary.sections.iter().any(|i| i.section == BackupSection::Profiles));
    }

    #[test]
    fn calendar_addresses_are_in_the_file_only_when_asked() {
        let mut b = sample();
        let text = String::from_utf8(b.encode().unwrap()).unwrap();
        assert!(!text.contains("sources") && !text.contains("https://"), "{text}");
        b.calendar = Some(CalendarBackup {
            settings: CalendarSettings::default(),
            sources: Some(vec![CalendarSourceBackup {
                name: "İş".into(),
                url: "https://calendar.google.com/calendar/ical/x/private-abc/basic.ics".into(),
                color: [1, 2, 3],
                enabled: true,
            }]),
        });
        let parsed = parse(&b.encode().unwrap()).unwrap();
        let (_, summary) = check(parsed, &|_| false).unwrap();
        assert_eq!(summary.sections.iter().find(|i| i.section == BackupSection::Calendar).map(|i| i.count), Some(1));
    }

    /// Num + with action 0 and Num - with action 1 on the keyboard and in a
    /// profile; the file has both actions.
    fn with_actions() -> Backup {
        let mut b = sample();
        let layer = StoredLayer::new(
            &LayerMap::from([
                (123, KeyAction::Consumer(0x1D0)),
                (122, KeyAction::Consumer(0x1D1)),
                (33, KeyAction::Consumer(0xE9)),
            ]),
            1,
        );
        let k = b.keymaps.as_mut().unwrap().models.get_mut(MODEL).unwrap();
        k.base = layer.clone();
        let keymap = crate::profiles::ProfileKeymap { base: layer.entries, ..Default::default() };
        b.profiles.as_mut().unwrap().profiles[0].keymap = Some(keymap);
        let action = |slot: u8, url: &str| serde_json::json!({ "slot": slot, "name": url, "on": true, "way": "code", "do": { "kind": "web", "url": url } });
        b.actions = Some(ActionsBackup { actions: vec![action(0, "https://a.b"), action(1, "https://c.d")] });
        b
    }

    #[test]
    fn keys_follow_their_action_to_this_computer() {
        let b = with_actions();
        assert_eq!(parse(&b.encode().unwrap()).unwrap(), b);
        let (pending, summary) = check(b, &|_| false).unwrap();
        let count = summary.sections.iter().find(|i| i.section == BackupSection::Actions).map(|i| i.count);
        assert_eq!(count, Some(2));
        // Action 0 is number 5 here; the other did not come.
        let mut b = pending.backup;
        let dropped = follow_actions(&mut b, &SlotMap::from([(0, Some(5)), (1, None)]), true, true);
        assert_eq!(dropped, 2, "one key on the keyboard, one in the profile");
        for keys in [
            &b.keymaps.as_ref().unwrap().models[MODEL].base.entries,
            &b.profiles.as_ref().unwrap().profiles[0].keymap.as_ref().unwrap().base,
        ] {
            assert_eq!(keys.get("123").map(String::as_str), Some("03d50100"));
            assert_eq!(keys.get("122"), None, "back to its default");
            assert_eq!(keys.get("33").map(String::as_str), Some("03e90000"), "volume is volume");
        }
        // A part that is not brought in is neither changed nor counted.
        let mut b = with_actions();
        assert_eq!(follow_actions(&mut b, &SlotMap::new(), false, false), 0);
        assert_eq!(b, with_actions());
    }

    /// Made by this version on a computer with no action, for a keyboard
    /// another one had set up: the section is there and empty, so the codes
    /// mean nothing and go. The same without the section: 1.4.2's file, or a
    /// made-up one, whose codes would start this computer's own actions.
    #[test]
    fn codes_without_an_action_go() {
        for section in [Some(crate::actions::book::Book::default().backup()), None] {
            let mut b = with_actions();
            b.actions = section.clone();
            let bytes = b.encode().unwrap();
            assert_eq!(std::str::from_utf8(&bytes).unwrap().contains(r#""actions":"#), section.is_some());
            let (pending, summary) = check(parse(&bytes).unwrap(), &|_| false).unwrap();
            assert!(!summary.sections.iter().any(|i| i.section == BackupSection::Actions), "nothing to choose");
            let mut b = pending.backup;
            let theirs = b.actions.take().expect("there for the keys");
            let slots = crate::actions::book::Book::default().same_as(&theirs).slots;
            assert_eq!(follow_actions(&mut b, &slots, true, true), 4, "two keys in the keymap, two in the profile");
            let keys = &b.keymaps.unwrap().models[MODEL].base.entries;
            assert_eq!(keys.len(), 1);
            assert_eq!(keys["33"], "03e90000");
        }
    }

    /// The backup of 1.4.3 in 1.4.2. For the other way round see
    /// `codes_without_an_action_go`.
    #[test]
    fn earlier_versions_open_it() {
        // What 1.4.2 knows of the file: its types had these fields and no
        // word against others.
        #[derive(Deserialize)]
        struct Earlier {
            kind: String,
            version: u32,
            keymaps: Option<Keymaps>,
            profiles: Option<ProfilesBackup>,
        }
        let b = with_actions();
        let old: Earlier = serde_json::from_slice(&b.encode().unwrap()).unwrap();
        assert_eq!((old.kind.as_str(), old.version), (KIND, 1));
        let keys = old.keymaps.unwrap().models[MODEL].base.actions();
        assert_eq!(keys[&123], KeyAction::Consumer(0x1D0), "the key is kept as a media key");
        assert_eq!(old.profiles.unwrap().profiles.len(), 2);
    }

    #[test]
    fn export_files_get_safe_unique_names() {
        assert_eq!(file_name("Keymotion yedeği 2026-11-11"), "Keymotion yedeği 2026-11-11.json");
        assert_eq!(file_name(r"..\a/b:c*?.json"), "..-a-b-c--.json");
        assert_eq!(file_name("  "), "backup.json");
        assert_eq!(file_name("con"), "con-backup.json");
        assert_eq!(file_name("COM1"), "COM1-backup.json");
        assert_eq!(file_name("name. "), "name.json");
        let dir = std::env::temp_dir().join(format!("klavye-backup-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let a = write_new(&dir, "Yedek", b"{}").unwrap();
        let b = write_new(&dir, "Yedek", b"{}").unwrap();
        assert_eq!(a.file_name().unwrap(), "Yedek.json");
        assert_eq!(b.file_name().unwrap(), "Yedek (2).json");
        assert_eq!(fs::read(&b).unwrap(), b"{}");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2, "no temporary file left");
        let _ = fs::remove_dir_all(&dir);
    }
}
