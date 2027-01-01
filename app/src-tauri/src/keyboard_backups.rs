//! Backups of keyboards that tell what they hold, in the app's data folder
//! (`keyboard-backups/`): one before Keymotion first writes to a keyboard
//! (per USB product id and firmware version), one before every restore,
//! and one whenever a keyboard holds what Keymotion had not seen on it
//! ([`seen`]: a second keyboard of the model, or changes made elsewhere).
//! At most [`KEPT`] per keyboard: the first is always kept, then the
//! newest.
//!
//! What a backup holds is its family's ([`Held`]); files of two families
//! have names of their own and are never mixed up.

use kb_core::aa::{AaSnapshot, UsbIdentity};
use kb_core::detect::SONIX_VID;
use kb_core::spark::SparkSnapshot;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const DIR: &str = "keyboard-backups";
const VERSION: u32 = 1;
/// Backups kept per keyboard.
pub const KEPT: usize = 5;

/// Where the app keeps an opened keyboard's files, and which one it is.
#[derive(Debug, Clone)]
pub struct Target {
    pub record_id: String,
    pub usb: UsbIdentity,
    /// The app's data folder (backups); `None`: nothing can
    /// be kept, so nothing is written.
    pub data_dir: Option<PathBuf>,
}

/// What a family's backup holds.
pub trait Held: Serialize + DeserializeOwned {
    /// What its files' names start with.
    const PREFIX: &'static str;
    /// The file with what Keymotion last saw on each keyboard, next to the
    /// backups.
    const SEEN: &'static str;

    /// What a write can change, in one short text. The effect is left out:
    /// the keyboard's own Fn keys change it.
    fn fingerprint(&self) -> String;

    /// Its files have always said what they should read as
    /// ([`KeyboardBackup::check`]): one that doesn't is damaged.
    const CHECKED: bool;

    /// Which part of the keyboard it is of, for one that shows only a part
    /// at a time: each has its own first backup.
    fn part(&self) -> String {
        String::new()
    }
}

/// A hash over byte strings, each with its length in front.
#[derive(Default)]
struct Print(Sha256);

impl Print {
    fn add(&mut self, part: &[u8]) {
        self.0.update((part.len() as u32).to_le_bytes());
        self.0.update(part);
    }

    fn text(self) -> String {
        self.0.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect()
    }
}

impl Held for AaSnapshot {
    const PREFIX: &'static str = "aa-";
    const SEEN: &'static str = "aa-seen.json";
    const CHECKED: bool = false;

    /// The keymaps, the per-key colours and the macros (table and blocks).
    /// The effect's read-back is not reliable besides.
    /// Not the magnetic settings: Keymotion never writes them, so it can't
    /// lose them.
    fn fingerprint(&self) -> String {
        let mut h = Print::default();
        for part in [&self.keymap.0, &self.fn_keymap.0, &self.per_key.0, &self.macro_table.0] {
            h.add(part);
        }
        for b in &self.macro_blocks {
            h.0.update([b.slot]);
            h.0.update(b.addr.to_le_bytes());
            h.add(&b.bytes.0);
        }
        h.text()
    }
}

impl Held for SparkSnapshot {
    const PREFIX: &'static str = "spark-";
    const SEEN: &'static str = "spark-seen.json";
    const CHECKED: bool = true;

    /// The key layers, the lights' colours, the painted keys and the macros.
    /// Not the magnetic settings: Keymotion never writes them, so it can't
    /// lose them.
    fn fingerprint(&self) -> String {
        let mut h = Print::default();
        for layer in &self.keys {
            h.add(&layer.0);
        }
        for area in &self.areas {
            let painted: Vec<u8> = area.painted.iter().flat_map(|p| [p.lamp, p.rgb[0], p.rgb[1], p.rgb[2]]).collect();
            h.add(&painted);
            h.add(&area.palette.0);
        }
        for m in &self.macros {
            h.0.update([m.slot]);
            h.add(&m.head.0);
            h.add(&m.steps.0);
        }
        h.text()
    }

    /// Only the active profile and system can be read and written.
    fn part(&self) -> String {
        format!("p{}-s{}", self.profile, self.system)
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

pub fn dir(data_dir: &Path) -> PathBuf {
    data_dir.join(DIR)
}

/// Why a backup was taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    /// Before Keymotion first wrote to the keyboard.
    FirstConnect,
    /// Before a restore overwrote what the keyboard held.
    BeforeRestore,
    /// The keyboard held other keys, colours or macros than Keymotion
    /// last saw on its model ([`seen`]): another keyboard of the same
    /// model, or changes made in another program. Taken before
    /// anything was written over it.
    Changed,
}

/// One backup file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyboardBackup<S> {
    pub saved_at_ms: u64,
    pub reason: Reason,
    pub record_id: String,
    /// USB vendor id; not noted before 1.4.3.
    #[serde(default)]
    pub vid: Option<u16>,
    pub pid: u16,
    /// Firmware version (USB `bcdDevice`).
    pub release: u16,
    pub snapshot: S,
    /// A hash over `snapshot` as it was saved ([`check_of`]): what goes back
    /// to a keyboard is what came from it. Not noted before 1.4.3.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<String>,
}

/// The hash of a snapshot as its file has it, whatever this version of the
/// app makes of it.
pub(crate) fn check_of(snapshot: &serde_json::Value) -> String {
    let mut h = Print::default();
    h.add(snapshot.to_string().as_bytes());
    h.text()
}

impl<S: Held> KeyboardBackup<S> {
    pub fn new(target: &Target, reason: Reason, snapshot: S) -> Self {
        Self {
            saved_at_ms: now_ms(),
            reason,
            record_id: target.record_id.clone(),
            vid: Some(target.usb.vid),
            pid: target.usb.pid,
            release: target.usb.release,
            check: serde_json::to_value(&snapshot).ok().map(|s| check_of(&s)),
            snapshot,
        }
    }

    /// Taken from a keyboard with these ids. One that names no vendor
    /// goes by the rest; a restore compares the device information too.
    pub fn is_of(&self, usb: UsbIdentity) -> bool {
        self.vid.is_none_or(|v| v == usb.vid) && (self.pid, self.release) == (usb.pid, usb.release)
    }

    fn is_of_part(&self, usb: UsbIdentity, part: &str) -> bool {
        self.is_of(usb) && self.snapshot.part() == part
    }
}

#[derive(Deserialize)]
struct Stored<S> {
    version: u32,
    #[serde(flatten)]
    value: KeyboardBackup<S>,
}

/// A backup file's name: `<family>-<pid>-<release>-<ms>.json`. Anything
/// else is not opened (path safety).
pub fn is_name_of<S: Held>(name: &str) -> bool {
    let Some(stem) = name.strip_prefix(S::PREFIX).and_then(|n| n.strip_suffix(".json")) else { return false };
    let parts: Vec<&str> = stem.split('-').collect();
    matches!(parts.as_slice(), [pid, release, at]
        if pid.len() == 4 && release.len() == 4
            && pid.bytes().chain(release.bytes()).all(|b| b.is_ascii_hexdigit())
            && !at.is_empty() && at.bytes().all(|b| b.is_ascii_digit()))
}

/// Read one backup by file name.
pub fn load<S: Held>(dir: &Path, name: &str) -> Result<KeyboardBackup<S>, String> {
    if !is_name_of::<S>(name) {
        return Err("not a keyboard backup".into());
    }
    let text = std::fs::read_to_string(dir.join(name)).map_err(|e| format!("backup not read: {e}"))?;
    let damaged = |e: serde_json::Error| format!("backup damaged: {e}");
    let stored: Stored<S> = serde_json::from_str(&text).map_err(damaged)?;
    if stored.version != VERSION {
        return Err(format!("backup format {} is not known", stored.version));
    }
    let as_saved = match &stored.value.check {
        Some(check) => {
            let file: serde_json::Value = serde_json::from_str(&text).map_err(damaged)?;
            file.get("snapshot").is_some_and(|s| check_of(s) == *check)
        }
        None => !S::CHECKED,
    };
    if as_saved {
        Ok(stored.value)
    } else {
        Err("backup damaged: it is not what was saved".into())
    }
}

/// What the name of a backup file says: USB product id, firmware version and
/// when it was saved (Unix ms).
fn named<S: Held>(name: &str) -> Option<(u16, u16, u64)> {
    let stem = name.strip_prefix(S::PREFIX).filter(|_| is_name_of::<S>(name))?.strip_suffix(".json")?;
    let mut parts = stem.split('-');
    let mut hex = || u16::from_str_radix(parts.next()?, 16).ok();
    let (pid, release) = (hex()?, hex()?);
    Some((pid, release, parts.next()?.parse().ok()?))
}

/// The family's backups that can't be read, by what their names say, with the
/// file.
pub fn damaged<S: Held>(dir: &Path) -> Vec<(String, u16, u16, u64)> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let names = entries.filter_map(|e| Some(e.ok()?.file_name().to_string_lossy().into_owned()));
    let damaged = names.filter(|name| is_name_of::<S>(name) && load::<S>(dir, name).is_err());
    damaged.filter_map(|name| named::<S>(&name).map(|(pid, release, at)| (name, pid, release, at))).collect()
}

/// Every readable backup of the family, oldest first.
pub fn list<S: Held>(dir: &Path) -> Vec<(String, KeyboardBackup<S>)> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<(String, KeyboardBackup<S>)> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if !is_name_of::<S>(&name) {
                return None;
            }
            match load(dir, &name) {
                Ok(b) => Some((name, b)),
                Err(e) => {
                    tracing::warn!(file = %name, "{e}");
                    None
                }
            }
        })
        .collect();
    out.sort_by_key(|(name, b)| (b.saved_at_ms, name.clone()));
    out
}

/// The first backup of this part of the keyboard with these ids (the oldest
/// taken before Keymotion first wrote to it, whatever the clock said), if
/// any.
pub fn first_of<S: Held>(dir: &Path, usb: UsbIdentity, part: &str) -> Option<String> {
    list::<S>(dir)
        .into_iter()
        .find(|(_, b)| b.is_of_part(usb, part) && b.reason == Reason::FirstConnect)
        .map(|(name, _)| name)
}

/// [`first_of`], on whatever firmware the keyboard had then, when it was made
/// by `written_ms`: from before Keymotion first wrote to it. One made since
/// (the backups were deleted) holds what the user set.
pub fn first_before<S: Held>(dir: &Path, usb: UsbIdentity, part: &str, written_ms: u64) -> Option<String> {
    let mine = |b: &KeyboardBackup<S>| b.is_of_part(UsbIdentity { release: b.release, ..usb }, part);
    let first = list::<S>(dir).into_iter().find(|(_, b)| mine(b) && b.reason == Reason::FirstConnect);
    first.filter(|(_, b)| b.saved_at_ms <= written_ms).map(|(name, _)| name)
}

/// The newest readable backup of this part of the keyboard with these ids,
/// whatever it was taken for.
pub fn newest_of<S: Held>(dir: &Path, usb: UsbIdentity, part: &str) -> Option<KeyboardBackup<S>> {
    list::<S>(dir).into_iter().rev().find(|(_, b)| b.is_of_part(usb, part)).map(|(_, b)| b)
}

/// What Keymotion last saw on each model's keyboard, by USB ids: a
/// [`Held::fingerprint`]. Kept next to the backups (not a backup itself:
/// [`is_name_of`] skips it).
const SEEN_VERSION: u32 = 1;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Seen {
    #[serde(default)]
    keyboards: std::collections::BTreeMap<String, SeenEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SeenEntry {
    fingerprint: String,
    at_ms: u64,
}

pub fn seen_key(usb: UsbIdentity, part: &str) -> String {
    let ids = match usb.vid {
        SONIX_VID => old_key(usb),
        vid => format!("{vid:04x}-{}", old_key(usb)),
    };
    if part.is_empty() {
        ids
    } else {
        format!("{ids}-{part}")
    }
}

/// Before 1.4.3 no vendor was noted; SONiX's still goes without.
fn old_key(usb: UsbIdentity) -> String {
    format!("{:04x}-{:04x}", usb.pid, usb.release)
}

/// The fingerprint Keymotion last noted for this part of the keyboard with
/// these ids.
pub fn seen<S: Held>(dir: &Path, usb: UsbIdentity, part: &str) -> Option<String> {
    let all: Seen = crate::settings::load(dir, S::SEEN, SEEN_VERSION)?;
    let old = || all.keyboards.get(&old_key(usb)).filter(|_| part.is_empty());
    all.keyboards.get(&seen_key(usb, part)).or_else(old).map(|e| e.fingerprint.clone())
}

/// Note what this part of the keyboard with these ids holds now.
pub fn note_seen<S: Held>(dir: &Path, usb: UsbIdentity, part: &str, fingerprint: &str) -> io::Result<()> {
    let mut all: Seen = crate::settings::load(dir, S::SEEN, SEEN_VERSION).unwrap_or_default();
    let entry = SeenEntry { fingerprint: fingerprint.to_string(), at_ms: now_ms() };
    all.keyboards.insert(seen_key(usb, part), entry);
    crate::settings::save(dir, S::SEEN, SEEN_VERSION, all)
}

/// Save a backup; returns its file name. Nothing is pruned here
/// ([`prune`]).
pub fn save<S: Held>(dir: &Path, backup: &KeyboardBackup<S>) -> io::Result<String> {
    let mut at = backup.saved_at_ms;
    let name = loop {
        let name = format!("{}{:04x}-{:04x}-{at}.json", S::PREFIX, backup.pid, backup.release);
        if !dir.join(&name).exists() {
            break name;
        }
        at += 1;
    };
    crate::settings::save(dir, &name, VERSION, backup)?;
    Ok(name)
}

/// Remove the oldest backups of this part of the keyboard with these ids
/// beyond [`KEPT`]; the first ([`first_of`]) and `protect` always stay.
pub fn prune<S: Held>(dir: &Path, usb: UsbIdentity, part: &str, protect: &[&str]) {
    let first = first_of::<S>(dir, usb, part);
    let mine: Vec<String> =
        list::<S>(dir).into_iter().filter(|(_, b)| b.is_of_part(usb, part)).map(|(n, _)| n).collect();
    let mut left = mine.len();
    // Oldest first.
    for name in &mine {
        if left <= KEPT {
            break;
        }
        if first.as_deref() == Some(name.as_str()) || protect.contains(&name.as_str()) {
            continue;
        }
        match std::fs::remove_file(dir.join(name)) {
            Ok(()) => {
                tracing::info!(file = %name, "old keyboard backup removed");
                left -= 1;
            }
            Err(e) => tracing::warn!(file = %name, "old keyboard backup not removed: {e}"),
        }
    }
}

/// Make sure that what the keyboard holds now is in a backup before anything
/// is written over it, and return the first backup's file: the one a restore
/// offers first. A new one is saved for a keyboard (or a part of it) never
/// seen, and when it holds something else than Keymotion last saw on it.
pub fn ensure<S: Held + Clone>(target: &Target, now: &S) -> Result<String, String> {
    let dir = target.data_dir.as_deref().map(dir).ok_or("the app has no data folder")?;
    let (usb, part, print) = (target.usb, now.part(), now.fingerprint());
    let first = first_of::<S>(&dir, usb, &part);
    // Nothing noted (the note was not saved): the newest backup is the last
    // the keyboard is known to have held.
    let last = seen::<S>(&dir, usb, &part).or_else(|| Some(newest_of::<S>(&dir, usb, &part)?.snapshot.fingerprint()));
    let reason = match (&first, last) {
        (None, _) => Reason::FirstConnect,
        (Some(file), Some(last)) if last == print => {
            note::<S>(&dir, usb, &part, &print);
            return Ok(file.clone());
        }
        _ => Reason::Changed,
    };
    let file = save(&dir, &KeyboardBackup::new(target, reason, now.clone())).map_err(|e| e.to_string())?;
    tracing::info!(%file, ?reason, "keyboard backed up before anything is written over it");
    prune::<S>(&dir, usb, &part, &[&file]);
    note::<S>(&dir, usb, &part, &print);
    Ok(first.unwrap_or(file))
}

/// [`note_seen`]; a note that can't be saved only costs a backup too many.
pub fn note<S: Held>(dir: &Path, usb: UsbIdentity, part: &str, print: &str) {
    if let Err(e) = note_seen::<S>(dir, usb, part, print) {
        tracing::warn!("what the keyboard holds was not noted: {e}");
    }
}
