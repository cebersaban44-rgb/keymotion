//! What each action key does, as kept in `actions.json`:
//!
//! ```text
//! {
//!   "version": 1,
//!   "last": 1,                      // the slot given last
//!   "actions": [
//!     { "slot": 0, "name": "Spotify", "on": true, "way": "code",
//!       "do": { "kind": "app", "id": "Spotify…" } },
//!     { "slot": 1, "name": "youtube.com", "on": true, "way": "code",
//!       "do": { "kind": "web", "url": "https://youtube.com" } }
//!   ]
//! }
//! ```
//!
//! The keyboard only knows the slot: a key with action 0 sends media code
//! 0x1D0 (`kb_winsys::action_keys`), an ordinary media key to `keymap.json`,
//! profiles, backups and every earlier version. Slots from 32 on send a
//! shortcut instead (Ctrl+Alt+Shift+F1…F11), for a keyboard whose codes
//! don't arrive. So the file belongs to this computer, not to a keyboard:
//! one action can be on several keys and keyboards.
//!
//! `tried`: a press of its key has started it once.
//!
//! Kinds: `app` (a Start menu program), `path` (a file or folder), `web`,
//! `focus` (the focus timer), `text` (typed where the cursor is). A text is
//! on disk only sealed for this Windows user (`"sealed"`, like the calendar
//! addresses): in a backup too, so another computer can't open it and
//! nobody can put one into a file for someone else. An entry this version can't read (a kind or a
//! way a later one added) is kept as it is and never run; its slot stays
//! taken.

use crate::settings;
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use kb_winsys::action_keys::{code_of, shortcut_of, slot_of, slot_of_shortcut, CODE_SLOTS, SHORTCUT_MODS, SLOTS};
use kb_winsys::{launch, type_text};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;
use ts_rs::TS;

pub const FILE: &str = "actions.json";
const VERSION: u32 = 1;
/// Longest name, in characters.
pub const NAME_MAX: usize = 60;
/// Longest text to type, in characters.
pub const TEXT_MAX: usize = 500;
/// Binds a sealed text to this purpose.
const SEAL_ENTROPY: &[u8] = b"kb action text";
/// The name every text's action has: its own would tell the text.
const TEXT_NAME: &str = "Text";
/// Most keys one action is kept for, and the longest id of a keyboard.
const KEYS_MAX: usize = 64;
const KEYBOARD_MAX: usize = 96;
/// Longest address and path.
const URL_MAX: usize = 2_000;
const PATH_MAX: usize = 1_000;

/// Errors the UI words itself.
pub const ERR_UNKNOWN: &str = "no such action";
pub const ERR_FULL: &str = "no room for another action";
pub const ERR_NO_SHORTCUT: &str = "no shortcut left for another action";
pub const ERR_NAME: &str = "action name";
pub const ERR_WEB: &str = "action address";
pub const ERR_PATH: &str = "action path";
pub const ERR_TEXT: &str = "action text";
/// Followed by the ending (`action file type: .bat`).
pub const ERR_TYPE: &str = "action file type:";

/// How a press of the key reaches the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Way {
    /// The key sends the slot's media code.
    Code,
    /// The key sends a rarely used shortcut the app registers with Windows,
    /// for a keyboard whose codes don't arrive.
    Shortcut,
}

impl Way {
    /// The way the key of `slot` sends it.
    pub fn of(slot: u8) -> Self {
        if slot < CODE_SLOTS {
            Self::Code
        } else {
            Self::Shortcut
        }
    }
}

/// The way a new action gets. Measured with `kb measure` on the reference
/// keyboard (AK980 PRO, firmware 1.06) on 1 January 2027: 0x1D0 and 0x1EF
/// came 3 times of 3, each press with its release, over the cable, the
/// 2.4 GHz receiver and Bluetooth, no program in front minded them, and a
/// program they opened came to the front. They arrive while Windows is
/// locked as well, where a shortcut does not (`Hands::away` is for that).
pub const WAY: Way = Way::Code;

/// [`WAY`], or in the build to try out what its starter says.
pub fn way() -> Way {
    let other = cfg!(feature = "beside") && std::env::var("KEYMOTION_WAY").is_ok_and(|v| v == "kisayol");
    if other {
        Way::Shortcut
    } else {
        WAY
    }
}

/// What a key does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[ts(export)]
pub enum ActionJob {
    /// Open a program of the Start menu, by Windows' id of it.
    App { id: String },
    /// Open a file, or a folder (`folder`; the backend looks which it is).
    Path {
        path: String,
        #[serde(default)]
        folder: bool,
    },
    /// Open a web page.
    Web { url: String },
    /// Type a text where the cursor is, in one line and without Enter.
    Text { text: String },
    /// Start the focus timer, or pause it.
    Focus,
}

impl ActionJob {
    /// For the log, which never holds what is opened.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::App { .. } => "app",
            Self::Path { .. } => "path",
            Self::Web { .. } => "web",
            Self::Text { .. } => "text",
            Self::Focus => "focus",
        }
    }

    /// In the form it is kept in, or what is wrong with it. Looks at the
    /// words only, never at the disk: they may name another computer
    /// (`\\server\…`) and come from someone else's file.
    pub fn checked(self) -> Result<Self, String> {
        match self {
            Self::App { id } if id.trim().is_empty() || id.chars().count() > 512 || hides_something(&id) => {
                Err(ERR_UNKNOWN.into())
            }
            Self::Web { url } => Ok(Self::Web { url: web_address(&url).ok_or(ERR_WEB)? }),
            Self::Path { path, folder } => {
                // The joiners are part of ordinary Persian names and of
                // emoji; a backup's path may not have them (`Book::merge`).
                let hides = |p: &str| p.chars().any(|c| is_hidden(c) && !is_joiner(c));
                let plain = Some(path).filter(|p| p.chars().count() <= PATH_MAX && !hides(p));
                let plain = plain.and_then(|p| launch::plain_path(Path::new(&p))?.into_os_string().into_string().ok());
                let path = plain.ok_or(ERR_PATH)?;
                // A folder may be named anything (`next.js`). What it says
                // to be is looked at again when it is opened.
                match launch::blocked_type(Path::new(&path)).filter(|_| !folder) {
                    Some(ending) => Err(format!("{ERR_TYPE} {ending}").trim_end().into()),
                    None => Ok(Self::Path { path, folder }),
                }
            }
            Self::Text { text } => {
                let text = type_text::one_line(&text);
                let fits = !text.is_empty() && text.chars().count() <= TEXT_MAX;
                fits.then_some(Self::Text { text }).ok_or_else(|| ERR_TEXT.into())
            }
            job => Ok(job),
        }
    }

    /// What the user just chose, with a look at whether it is a folder.
    fn chosen(self) -> Result<Self, String> {
        match self {
            Self::Path { path, .. } => {
                let folder = launch::plain_path(Path::new(&path)).is_some_and(|p| p.is_dir());
                Self::Path { path, folder }.checked()
            }
            job => job.checked(),
        }
    }
}

/// The text of `job` as it may be kept: never in the open. `None` for a job
/// without one.
fn seal(job: &ActionJob) -> Result<Option<String>, String> {
    let ActionJob::Text { text } = job else { return Ok(None) };
    let blob = kb_winsys::secret::protect(text.as_bytes(), SEAL_ENTROPY)
        .map_err(|e| format!("actions not saved: the text can't be sealed: {e}"))?;
    Ok(Some(B64.encode(blob)))
}

fn unsealed(blob: &str) -> Option<String> {
    let text = kb_winsys::secret::unprotect(&B64.decode(blob).ok()?, SEAL_ENTROPY).ok()?;
    String::from_utf8(text).ok()
}

/// `text` has characters that do not show or turn the reading direction
/// round: `gpj.exe` can be made to look like `exe.jpg`. Nothing a user
/// chooses needs them, and someone else's file must not have them.
fn hides_something(text: &str) -> bool {
    text.chars().any(is_hidden)
}

fn is_hidden(c: char) -> bool {
    matches!(c,
        '\u{00AD}' | '\u{034F}' | '\u{061C}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}'
        | '\u{180B}'..='\u{180F}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}'
        | '\u{2060}'..='\u{206F}' | '\u{3164}' | '\u{FEFF}' | '\u{FFA0}' | '\u{FFF0}'..='\u{FFFB}'
        | '\u{E0000}'..='\u{E0FFF}')
}

fn is_joiner(c: char) -> bool {
    matches!(c, '\u{200C}' | '\u{200D}')
}

/// `text` as a web address: `youtube.com` gets its `https://`. Only
/// `http(s)`, with a host that has a dot, no name or password in it.
pub fn web_address(text: &str) -> Option<String> {
    let text = text.trim();
    let odd = |c: char| c.is_whitespace() || c.is_control() || c == '"' || is_hidden(c);
    if text.chars().count() > URL_MAX || text.chars().any(odd) {
        return None;
    }
    let (scheme, rest) = match text.split_once("://") {
        None => ("https", text),
        Some((s, rest)) if s.eq_ignore_ascii_case("https") => ("https", rest),
        Some((s, rest)) if s.eq_ignore_ascii_case("http") => ("http", rest),
        Some(_) => return None,
    };
    let host = rest.split(['/', '?', '#']).next()?;
    let name = host.split(':').next()?;
    let whole = name.contains('.') && name.split('.').all(|part| !part.is_empty());
    (whole && !host.contains(['@', '\\'])).then(|| format!("{scheme}://{rest}"))
}

/// A key of a keyboard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct KeyPlace {
    /// The keyboard's record id (`KeyboardInfo.recordId`).
    pub keyboard: String,
    pub fn_layer: bool,
    pub led: u8,
}

/// One action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Action {
    pub slot: u8,
    /// What the UI calls it: the program's, file's or site's name.
    pub name: String,
    pub on: bool,
    pub way: Way,
    /// A press of its key has started it: the way in and the thing itself
    /// both work.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tried: bool,
    /// The keys this computer gave it. A keyboard that reports its keys has
    /// the codes of every computer it was on: one that another gave means
    /// what it says there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<KeyPlace>,
    #[serde(rename = "do")]
    pub job: ActionJob,
    /// A text as it is on disk: sealed once, when it was given. Sealing it
    /// again with every change could fail, and the text would be gone.
    #[serde(skip)]
    pub sealed: Option<String>,
}

impl Action {
    /// As it may be kept; `None` for what no version writes.
    fn checked(self) -> Option<Self> {
        let name = clean_name(&self.name).filter(|_| !hides_something(&self.name))?;
        (self.slot < SLOTS && self.way == Way::of(self.slot)).then_some(())?;
        let keys = self.keys.into_iter().filter(|k| k.keyboard.len() <= KEYBOARD_MAX).take(KEYS_MAX).collect();
        Some(Self { name, job: self.job.checked().ok()?, keys, ..self })
    }

    /// It may come from a backup, which may be someone else's: nothing on
    /// another computer (opening it signs in there with the user's name),
    /// and no name with something in it that does not show.
    fn may_come(&self) -> bool {
        match &self.job {
            ActionJob::Path { path, .. } => !hides_something(path) && !launch::on_another_computer(Path::new(path)),
            _ => true,
        }
    }
}

pub fn clean_name(name: &str) -> Option<String> {
    let name: String = name.chars().filter(|c| !c.is_control() && !is_hidden(*c)).collect();
    let name: String = name.trim().chars().take(NAME_MAX).collect();
    (!name.is_empty()).then_some(name)
}

/// An entry of the file.
#[derive(Debug, Clone, PartialEq)]
enum Entry {
    Known(Action),
    /// From a later version (or damaged): kept, never run.
    Other(Value),
}

impl Entry {
    fn read(v: Value) -> Self {
        let mut open = v.clone();
        let mut blob = None;
        if open["do"]["kind"] == "text" {
            // Only a sealed one: a text in the open is not this app's.
            blob = open["do"]["sealed"].as_str().map(str::to_owned);
            let Some(text) = blob.as_deref().and_then(unsealed) else { return Self::Other(v) };
            open["do"] = json!({ "kind": "text", "text": text });
        }
        let known = serde_json::from_value::<Action>(open).ok().and_then(Action::checked);
        known.map_or(Self::Other(v), |a| Self::Known(Action { sealed: blob, ..a }))
    }

    fn slot(&self) -> Option<u8> {
        match self {
            Self::Known(a) => Some(a.slot),
            Self::Other(v) => v.get("slot")?.as_u64().and_then(|n| u8::try_from(n).ok()).filter(|n| *n < SLOTS),
        }
    }

    fn value(&self) -> Value {
        match self {
            Self::Known(a) => {
                let mut v = serde_json::to_value(a).unwrap_or_default();
                if matches!(a.job, ActionJob::Text { .. }) {
                    v["do"] = json!({ "kind": "text", "sealed": a.sealed });
                }
                v
            }
            Self::Other(v) => v.clone(),
        }
    }
}

/// One of the slots, by chance.
fn any_slot() -> u8 {
    use std::hash::{BuildHasher, Hasher};
    let n = std::collections::hash_map::RandomState::new().build_hasher().finish();
    (n % u64::from(CODE_SLOTS)) as u8
}

/// The actions in a backup file, as they are kept here.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ActionsBackup {
    pub actions: Vec<Value>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Stored {
    last: Option<u8>,
    actions: Vec<Value>,
}

/// Every action of this computer, by slot.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Book {
    entries: Vec<Entry>,
    last: Option<u8>,
}

/// Slots a new action should not get.
#[derive(Debug, Clone, Default)]
pub struct Busy {
    /// Keys still send them (the keymap records of every keyboard, the
    /// profiles): a new action must not land on a key that was set to a
    /// deleted one.
    pub on_keys: BTreeSet<u8>,
    /// Which keys of which keyboards send which slot, by the records.
    pub places: Vec<(u8, KeyPlace)>,
    /// Shortcuts another program has registered with Windows.
    pub elsewhere: BTreeSet<u8>,
}

/// Where the actions of a backup went: its slot → this computer's, `None`
/// for one that is not here.
pub type SlotMap = BTreeMap<u8, Option<u8>>;

/// What came of a backup's actions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Merged {
    pub slots: SlotMap,
    /// New here, and turned off.
    pub added: u32,
    /// Neither here nor taken over: a path to another computer, something
    /// hidden in a name, a kind of a later version, no room.
    pub left: u32,
}

impl ActionsBackup {
    /// How many this version can take over.
    pub fn known(&self) -> usize {
        Book::from_values(self.actions.clone(), None).actions().filter(|a| a.may_come()).count()
    }
}

impl Book {
    /// Without a file of its own yet a computer starts at a slot of its
    /// own: on a keyboard that goes between two of them, the key one has set
    /// up should not mean something else on the other.
    pub fn load(dir: &Path) -> Self {
        let stored: Stored = settings::load(dir, FILE, VERSION).unwrap_or_default();
        Self::from_values(stored.actions, stored.last.or_else(|| Some(any_slot())))
    }

    pub fn save(&self, dir: &Path) -> io::Result<()> {
        settings::save(dir, FILE, VERSION, Stored { last: self.last, actions: self.values() })
    }

    /// One entry per slot; a second one for a slot is left out.
    fn from_values(values: Vec<Value>, last: Option<u8>) -> Self {
        let mut taken = BTreeSet::new();
        let mut entries: Vec<Entry> = values.into_iter().map(Entry::read).collect();
        entries.retain(|e| e.slot().is_none_or(|s| taken.insert(s)));
        entries.sort_by_key(|e| e.slot().unwrap_or(u8::MAX));
        Self { entries, last: last.filter(|s| *s < CODE_SLOTS) }
    }

    /// The entries as the file and a backup have them.
    pub fn values(&self) -> Vec<Value> {
        self.entries.iter().map(Entry::value).collect()
    }

    pub fn actions(&self) -> impl Iterator<Item = &Action> {
        self.entries.iter().filter_map(|e| match e {
            Entry::Known(a) => Some(a),
            Entry::Other(_) => None,
        })
    }

    /// Slots of entries this version can't read, with the name in them.
    pub fn others(&self) -> impl Iterator<Item = (u8, String)> + '_ {
        self.entries.iter().filter_map(|e| match e {
            Entry::Known(_) => None,
            Entry::Other(v) => {
                Some((e.slot()?, v.get("name").and_then(Value::as_str).and_then(clean_name).unwrap_or_default()))
            }
        })
    }

    /// The entry of `slot` is a text that can't be opened here.
    pub fn is_locked_text(&self, slot: u8) -> bool {
        self.entries.iter().any(|e| match e {
            Entry::Other(v) => e.slot() == Some(slot) && v["do"]["kind"] == "text" && v["do"]["sealed"].is_string(),
            Entry::Known(_) => false,
        })
    }

    pub fn get(&self, slot: u8) -> Option<&Action> {
        self.actions().find(|a| a.slot == slot)
    }

    /// Slots of the actions that are on: only these are listened to.
    pub fn on(&self) -> impl Iterator<Item = u8> + '_ {
        self.actions().filter(|a| a.on).map(|a| a.slot)
    }

    /// No room for another action, whichever way.
    pub fn is_full(&self, way: Way) -> bool {
        self.free_slot(way, &Busy::default()).is_none()
    }

    /// A slot for a new action. Codes are given in turn, the one freed last
    /// comes back last; with every other one on some key, one of those is
    /// given all the same. A shortcut on some key is never given: it may be
    /// one the user set up for another program.
    fn free_slot(&self, way: Way, busy: &Busy) -> Option<u8> {
        let taken: BTreeSet<u8> = self.entries.iter().filter_map(Entry::slot).collect();
        let open = |s: &u8| !taken.contains(s);
        match way {
            Way::Code => {
                let from = self.last.map_or(0, |l| l + 1);
                let mut free = (0..CODE_SLOTS).map(|n| (from + n) % CODE_SLOTS).filter(open);
                free.clone().find(|s| !busy.on_keys.contains(s)).or_else(|| free.next())
            }
            Way::Shortcut => {
                (CODE_SLOTS..SLOTS).filter(open).find(|s| !busy.on_keys.contains(s) && !busy.elsewhere.contains(s))
            }
        }
    }

    /// Add an action that comes in by `way`, or change the one in `slot`
    /// (its way stays). The slot it has.
    pub fn put(&mut self, slot: Option<u8>, name: &str, job: ActionJob, way: Way, busy: &Busy) -> Result<u8, String> {
        let job = job.chosen()?;
        let name = if matches!(job, ActionJob::Text { .. }) { TEXT_NAME } else { name };
        let name = clean_name(name).ok_or(ERR_NAME)?;
        if let Some(slot) = slot {
            let known = self.entries.iter_mut().find_map(|e| match e {
                Entry::Known(a) if a.slot == slot => Some(a),
                _ => None,
            });
            let action = known.ok_or(ERR_UNKNOWN)?;
            if action.job != job {
                action.sealed = seal(&job)?;
                action.tried = false;
            }
            action.name = name;
            action.job = job;
            return Ok(slot);
        }
        let blob = seal(&job)?;
        let full = if way == Way::Code { ERR_FULL } else { ERR_NO_SHORTCUT };
        let slot = self.free_slot(way, busy).ok_or(full)?;
        self.add(Action { slot, name, on: true, way, tried: false, keys: Vec::new(), job, sealed: blob });
        self.gave(slot);
        Ok(slot)
    }

    fn gave(&mut self, slot: u8) {
        if slot < CODE_SLOTS {
            self.last = Some(slot);
        }
    }

    /// A press has started it. `true`: for the first time.
    pub fn set_tried(&mut self, slot: u8) -> bool {
        self.entries.iter_mut().any(|e| match e {
            Entry::Known(a) if a.slot == slot => !std::mem::replace(&mut a.tried, true),
            _ => false,
        })
    }

    /// This computer wrote the code of `slot` to a key.
    pub fn give(&mut self, slot: u8, at: KeyPlace) {
        for e in &mut self.entries {
            match e {
                Entry::Known(a) if a.slot == slot && !a.keys.contains(&at) => {
                    a.keys.push(at);
                    return;
                }
                _ => {}
            }
        }
    }

    fn add(&mut self, a: Action) {
        self.entries.push(Entry::Known(a));
        self.entries.sort_by_key(|e| e.slot().unwrap_or(u8::MAX));
    }

    pub fn set_on(&mut self, slot: u8, on: bool) -> Result<(), String> {
        for e in &mut self.entries {
            if let Entry::Known(a) = e {
                if a.slot == slot {
                    a.on = on;
                    return Ok(());
                }
            }
        }
        Err(ERR_UNKNOWN.into())
    }

    pub fn remove(&mut self, slot: u8) -> Result<(), String> {
        let before = self.entries.len();
        self.entries.retain(|e| e.slot() != Some(slot));
        if self.entries.len() == before {
            return Err(ERR_UNKNOWN.into());
        }
        Ok(())
    }

    /// Which of a backup's actions this computer has already, without
    /// taking any over: for a backup whose keys are restored but not its
    /// actions.
    pub fn same_as(&self, backup: &ActionsBackup) -> Merged {
        let theirs = Self::from_values(backup.actions.clone(), None);
        Merged {
            slots: theirs.entries.iter().filter_map(|e| Some((e.slot()?, self.same(e)))).collect(),
            ..Default::default()
        }
    }

    /// The slot of the entry here that does what `e` does.
    fn same(&self, e: &Entry) -> Option<u8> {
        let same = |own: &Entry| match (own, e) {
            (Entry::Known(a), Entry::Known(b)) => a.job == b.job && a.way == b.way,
            (Entry::Other(a), Entry::Other(b)) => a == b,
            _ => false,
        };
        // The same slot first: two keys may do the same thing.
        let mut all: Vec<&Entry> = self.entries.iter().filter(|own| same(own)).collect();
        all.sort_by_key(|own| own.slot() != e.slot());
        all.first().and_then(|own| own.slot())
    }

    /// For a backup file. With no action in it too: it says that a code in
    /// the file's keymaps means nothing, while a file of 1.4.2 can't tell.
    pub fn backup(&self) -> ActionsBackup {
        ActionsBackup { actions: self.values() }
    }

    /// Take over a backup's actions. One this computer has already stays as
    /// it is here. Every other comes turned off: the file may be someone
    /// else's, and each one opens something. Its slot is kept when it is
    /// free and no key but its own sends it, else it gets another that none
    /// of them needs. What does not come ([`Action::may_come`]): `None` in
    /// the map.
    pub fn merge(&mut self, backup: &ActionsBackup, busy: &Busy) -> Merged {
        let mut out = Merged::default();
        let mut moving = Vec::new();
        for e in Self::from_values(backup.actions.clone(), None).entries {
            let Some(theirs) = e.slot() else { continue };
            if let Some(own) = self.same(&e) {
                out.slots.insert(theirs, Some(own));
                continue;
            }
            // Until it has a place. A kind this version doesn't know can't
            // be shown or turned off, so it can't be taken from a file.
            out.slots.insert(theirs, None);
            let Entry::Known(a) = e else { continue };
            if !a.may_come() {
                continue;
            }
            let strange = busy.places.iter().any(|(slot, at)| *slot == theirs && !a.keys.contains(at));
            let taken = self.entries.iter().any(|own| own.slot() == Some(theirs));
            if strange || taken || busy.elsewhere.contains(&theirs) {
                moving.push(a);
            } else {
                self.add(Action { on: false, tried: false, ..a });
                out.slots.insert(theirs, Some(theirs));
                out.added += 1;
            }
        }
        // The others only now: they take no slot one of theirs has.
        for a in moving {
            let theirs = a.slot;
            if let Some(slot) = self.free_slot(a.way, busy) {
                // Its keys send the old one until they are saved again.
                self.add(Action { slot, on: false, tried: false, keys: Vec::new(), ..a });
                self.gave(slot);
                out.slots.insert(theirs, Some(slot));
                out.added += 1;
            }
        }
        out.left = out.slots.values().filter(|to| to.is_none()).count() as u32;
        out
    }
}

// ------------------------------------------------------------------ keys in a keymap

/// The slot a keymap entry (8 hex digits, `03d00100`) stands for.
pub fn slot_in(entry: &str) -> Option<u8> {
    let v = u32::from_str_radix(entry, 16).ok().filter(|_| entry.len() == 8)?;
    match v.to_be_bytes() {
        [0x03, lo, hi, 0] => slot_of(u16::from_le_bytes([lo, hi])),
        [0x02, SHORTCUT_MODS, hid, 0] => slot_of_shortcut(hid),
        _ => None,
    }
}

/// What this computer gave its keys by writing a layer (LED → entry): the
/// slots of the keys that have a code now and had something else before. One
/// that had it already was given it earlier, or by another computer.
pub fn newly_given(before: &BTreeMap<String, String>, after: &BTreeMap<String, String>) -> Vec<(u8, u8)> {
    let fresh = after.iter().filter(|(led, entry)| before.get(*led) != Some(*entry));
    fresh.filter_map(|(led, entry)| Some((slot_in(entry)?, led.parse().ok()?))).collect()
}

fn entry_of(slot: u8) -> Option<String> {
    if let Some(hid) = shortcut_of(slot) {
        return Some(format!("02{SHORTCUT_MODS:02x}{hid:02x}00"));
    }
    let [lo, hi] = code_of(slot)?.to_le_bytes();
    Some(format!("03{lo:02x}{hi:02x}00"))
}

/// Give the keys of one layer (LED → entry) the slots of this computer:
/// `slots` is where each action of the file went. A key whose action is not
/// here goes back to its default; how many did. A code means nothing
/// without its action, but a shortcut may be one the user set up for
/// another program: one the file has no action for stays.
pub fn move_slots(layer: &mut BTreeMap<String, String>, slots: &SlotMap) -> u32 {
    let mut dropped = 0;
    layer.retain(|_, entry| {
        let Some(slot) = slot_in(entry) else { return true };
        let to = slots.get(&slot);
        if to.is_none() && Way::of(slot) == Way::Shortcut {
            return true;
        }
        match to.copied().flatten().and_then(entry_of) {
            Some(new) => {
                *entry = new;
                true
            }
            None => {
                dropped += 1;
                false
            }
        }
    });
    dropped
}

#[cfg(test)]
mod tests {
    use super::*;

    fn web(url: &str) -> ActionJob {
        ActionJob::Web { url: url.into() }
    }

    fn none() -> Busy {
        Busy::default()
    }

    fn on_keys(slots: impl IntoIterator<Item = u8>) -> Busy {
        Busy { on_keys: slots.into_iter().collect(), ..Default::default() }
    }

    /// A new action the usual way.
    fn new(book: &mut Book, name: &str, job: ActionJob, busy: &Busy) -> Result<u8, String> {
        book.put(None, name, job, Way::Code, busy)
    }

    struct Temp(std::path::PathBuf);

    impl Temp {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("keymotion-actions-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn addresses_are_completed_and_checked() {
        for (typed, kept) in [
            ("youtube.com", "https://youtube.com"),
            (" https://a.b/c?d=e#f ", "https://a.b/c?d=e#f"),
            ("HTTP://Example.com:8080/x", "http://Example.com:8080/x"),
            ("çiçek.com.tr", "https://çiçek.com.tr"),
            ("a.b/x@y", "https://a.b/x@y"),
        ] {
            assert_eq!(web_address(typed).as_deref(), Some(kept), "{typed}");
        }
        for bad in [
            "",
            "youtube",
            "you tube.com",
            "file:///C:/x.exe",
            "javascript:alert(1)",
            "steam://run/1",
            "ms-settings:x",
            "https://",
            "https://.com",
            "https://a..b",
            "https://bank.com@evil.com/",
            "https://a.b\\c",
            "a.b/\"x",
            r"C:\Windows\x.exe",
            "https://a.b/x\ny",
        ] {
            assert_eq!(web_address(bad), None, "{bad:?}");
        }
        assert!(web_address(&format!("a.b/{}", "x".repeat(2_000))).is_none());
    }

    #[test]
    fn an_action_keeps_its_slot_and_slots_go_round() {
        let mut book = Book::default();
        assert_eq!(new(&mut book, "  Site  ", web("a.b"), &none()), Ok(0));
        assert_eq!(new(&mut book, "Timer", ActionJob::Focus, &none()), Ok(1));
        assert_eq!(book.get(0).unwrap().name, "Site");
        assert_eq!(book.put(Some(0), "Other", web("c.d"), Way::Code, &none()), Ok(0));
        assert_eq!(book.get(0).unwrap().job, web("https://c.d"));
        assert_eq!(book.put(Some(9), "x", ActionJob::Focus, Way::Code, &none()), Err(ERR_UNKNOWN.into()));
        assert_eq!(new(&mut book, " \n", ActionJob::Focus, &none()), Err(ERR_NAME.into()));
        assert_eq!(new(&mut book, "x", web("nope"), &none()), Err(ERR_WEB.into()));
        // The slot of a deleted action is not the next one's: a key of a
        // keyboard that isn't connected may still send it.
        book.remove(1).unwrap();
        assert_eq!(new(&mut book, "New", ActionJob::Focus, &none()), Ok(2));
        assert_eq!(new(&mut book, "New", ActionJob::Focus, &on_keys([3, 4])), Ok(5));
        for _ in 0..29 {
            let _ = new(&mut book, "More", ActionJob::Focus, &on_keys([1]));
        }
        assert_eq!(book.actions().count(), 32, "in the end every slot is given");
        assert_eq!(new(&mut book, "x", ActionJob::Focus, &none()), Err(ERR_FULL.into()));
    }

    #[test]
    fn it_reads_back_and_keeps_what_it_cannot_read() {
        let t = Temp::new("file");
        assert_eq!(Book::load(&t.0).values().len(), 0);
        let mut book = Book::default();
        new(&mut book, "Spotify", ActionJob::App { id: "Spotify.App!Spotify".into() }, &none()).unwrap();
        book.set_on(0, false).unwrap();
        book.save(&t.0).unwrap();
        assert_eq!(Book::load(&t.0), book);

        // A later version's kind and way, and something broken.
        let text = json!({ "version": 1, "last": 7, "actions": [
            { "slot": 3, "name": "Sign", "on": true, "way": "code", "do": { "kind": "text", "sealed": "AAAA" } },
            { "slot": 4, "name": "Way", "on": true, "way": "radio", "do": { "kind": "focus" } },
            { "slot": 5, "name": "Script", "on": true, "way": "code", "do": { "kind": "path", "path": "C:\\x.bat" } },
            { "slot": 5, "name": "Second", "on": true, "way": "code", "do": { "kind": "focus" } },
            { "slot": 6, "name": "Timer", "on": true, "way": "code", "do": { "kind": "focus" }, "later": 1 },
            "?"
        ] });
        std::fs::write(t.0.join(FILE), text.to_string()).unwrap();
        let mut book = Book::load(&t.0);
        assert_eq!(book.actions().map(|a| a.slot).collect::<Vec<_>>(), [6]);
        assert_eq!(
            book.others().collect::<Vec<_>>(),
            [(3, "Sign".to_string()), (4, "Way".into()), (5, "Script".into())]
        );
        assert!(book.get(3).is_none(), "never run");
        assert!(book.is_locked_text(3), "a text of another account, not of a later version");
        assert!(!book.is_locked_text(4) && !book.is_locked_text(6));
        // A new one takes no slot of theirs, and a save keeps them whole.
        assert_eq!(new(&mut book, "New", ActionJob::Focus, &none()), Ok(8));
        book.save(&t.0).unwrap();
        let kept: Value = serde_json::from_str(&std::fs::read_to_string(t.0.join(FILE)).unwrap()).unwrap();
        for i in 0..3 {
            assert_eq!(kept["actions"][i], text["actions"][i]);
        }
        assert!(kept["actions"].as_array().unwrap().contains(&json!("?")));
        // Theirs can be deleted.
        book.remove(3).unwrap();
        assert_eq!(book.others().count(), 2);
    }

    /// What a file says is checked like what the user types: it may have
    /// been edited or come from someone else.
    #[test]
    fn a_file_cannot_smuggle_anything_in() {
        for job in [
            json!({ "kind": "path", "path": "C:\\a.ps1" }),
            json!({ "kind": "path", "path": "C:\\tool" }),
            json!({ "kind": "path", "path": "a.exe" }),
            json!({ "kind": "path", "path": "\\\\?\\C:\\a.exe" }),
            json!({ "kind": "path", "path": "//?/C:/a.exe" }),
            json!({ "kind": "web", "url": "file:///C:/a.exe" }),
            json!({ "kind": "web", "url": "steam://run/1" }),
            json!({ "kind": "app", "id": "" }),
            json!({ "kind": "run", "command": "x" }),
        ] {
            let v = json!({ "slot": 0, "name": "x", "on": true, "way": "code", "do": job });
            assert_eq!(Book::from_values(vec![v.clone()], None).actions().count(), 0, "{v}");
        }
        // A shortcut's slot that says it is a code, and the other way round.
        for (slot, way) in [(33, "code"), (1, "shortcut")] {
            let v = json!({ "slot": slot, "name": "x", "on": true, "way": way, "do": { "kind": "focus" } });
            assert_eq!(Book::from_values(vec![v], None).actions().count(), 0);
        }
        let far = json!({ "slot": 43, "name": "x", "on": true, "way": "code", "do": { "kind": "focus" } });
        assert_eq!(Book::from_values(vec![far], None).actions().count(), 0);
    }

    /// On disk and in a backup a text can only be read by this Windows user
    /// on this computer, and its name does not tell it.
    #[test]
    fn a_text_is_never_in_the_open() {
        let t = Temp::new("text");
        let mut book = Book::default();
        let text = |s: &str| ActionJob::Text { text: s.into() };
        let slot = new(&mut book, "Hello there", text("Hello there,\r\nPrivet 🙂"), &none()).unwrap();
        assert_eq!(book.get(slot).unwrap().job, text("Hello there, Privet 🙂"), "one line, no Enter");
        assert_eq!(book.get(slot).unwrap().name, "Text");
        book.save(&t.0).unwrap();
        let file = std::fs::read_to_string(t.0.join(FILE)).unwrap();
        assert!(file.contains("sealed") && !file.contains("Hello") && !file.contains("\"text\":"), "{file}");
        assert_eq!(Book::load(&t.0), book);
        // Another change leaves what is sealed as it is.
        let blob = |b: &Book| b.values()[0]["do"]["sealed"].as_str().unwrap().to_owned();
        let first = blob(&book);
        book.set_on(slot, false).unwrap();
        book.put(Some(slot), "Text", text("Hello there, Privet 🙂"), Way::Code, &none()).unwrap();
        book.set_on(slot, true).unwrap();
        assert_eq!(blob(&book), first);
        // The same user's own backup brings it back, turned off.
        let backup = book.backup();
        assert!(!serde_json::to_string(&backup).unwrap().contains("Hello"));
        let mut again = Book::default();
        assert_eq!(again.merge(&backup, &none()).added, 1);
        assert_eq!((again.get(slot).unwrap().on, &again.get(slot).unwrap().job), (false, &book.get(slot).unwrap().job));
        // One in the open, or sealed by someone else, is not taken.
        for job in [
            json!({ "kind": "text", "text": "rm -rf" }),
            json!({ "kind": "text", "sealed": "AAAA" }),
            json!({ "kind": "text", "sealed": "AAAA", "text": "rm -rf" }),
            json!({ "kind": "text", "sealed": null }),
        ] {
            let v = json!({ "slot": 0, "name": "x", "on": true, "way": "code", "do": job });
            let mut own = Book::default();
            assert_eq!(own.merge(&ActionsBackup { actions: vec![v] }, &none()).added, 0);
        }
        for bad in ["", " \n\t ", &"x".repeat(TEXT_MAX + 1)] {
            assert_eq!(new(&mut book, "x", text(bad), &none()), Err(ERR_TEXT.into()));
        }
    }

    #[test]
    fn a_folder_may_have_any_name() {
        let t = Temp::new("folder");
        let folder = t.0.join("next.js");
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.to_string_lossy().into_owned();
        let mut book = Book::default();
        // The UI's word for it is not taken: it is looked at.
        new(&mut book, "next.js", ActionJob::Path { path: path.clone(), folder: false }, &none()).unwrap();
        assert_eq!(book.get(0).unwrap().job, ActionJob::Path { path, folder: true });
        let script = t.0.join("a.js");
        std::fs::write(&script, "").unwrap();
        let path = script.to_string_lossy().into_owned();
        let e = new(&mut book, "a", ActionJob::Path { path, folder: true }, &none());
        assert_eq!(e, Err("action file type: .js".into()));
    }

    #[test]
    fn a_backups_actions_come_turned_off() {
        let mut own = Book::default();
        new(&mut own, "Site", web("a.b"), &none()).unwrap();
        new(&mut own, "Timer", ActionJob::Focus, &none()).unwrap();
        // The other computer: the timer in slot 0, a page of its own in 1
        // (taken here), one in 9, and a kind of a later version.
        let mut theirs = Book::default();
        new(&mut theirs, "Focus", ActionJob::Focus, &none()).unwrap();
        new(&mut theirs, "Theirs", web("evil.example"), &none()).unwrap();
        theirs.add(Action {
            slot: 9,
            name: "Far".into(),
            on: true,
            way: Way::Code,
            tried: true,
            keys: Vec::new(),
            job: web("https://far.example"),
            sealed: None,
        });
        let mut backup = ActionsBackup { actions: theirs.values() };
        backup.actions.push(json!({ "slot": 12, "name": "T", "on": true, "way": "code", "do": { "kind": "text" } }));

        let only_known = own.same_as(&backup);
        assert_eq!(only_known.slots, SlotMap::from([(0, Some(1)), (1, None), (9, None), (12, None)]));
        assert_eq!(backup.known(), 3);
        assert_eq!(only_known.left, 0, "nothing was asked for");

        let came = own.merge(&backup, &none());
        assert_eq!(came.slots, SlotMap::from([(0, Some(1)), (1, Some(2)), (9, Some(9)), (12, None)]));
        assert_eq!((came.added, came.left), (2, 1));
        assert_eq!(
            own.actions().map(|a| (a.slot, a.on)).collect::<Vec<_>>(),
            [(0, true), (1, true), (2, false), (9, false)]
        );
        assert_eq!(own.get(2).unwrap().job, web("https://evil.example"));
        // The same file again brings nothing new, and turns nothing on.
        let again = own.clone();
        assert_eq!(own.merge(&backup, &none()).added, 0);
        assert_eq!(own, again);
    }

    /// Their 0 and 1 are taken here, their 2 is free: it keeps it, and the
    /// two go elsewhere.
    #[test]
    fn a_backups_actions_keep_the_slots_they_can() {
        let mut own = Book::default();
        new(&mut own, "A", web("a.example"), &none()).unwrap();
        new(&mut own, "B", web("b.example"), &none()).unwrap();
        let mut theirs = Book::default();
        for site in ["c.example", "d.example", "e.example"] {
            new(&mut theirs, site, web(site), &none()).unwrap();
        }
        let came = own.merge(&theirs.backup(), &none());
        assert_eq!(came.slots, SlotMap::from([(0, Some(3)), (1, Some(4)), (2, Some(2))]));
        assert_eq!(came.added, 3);
        assert_eq!(own.get(2).unwrap().name, "e.example");
    }

    #[test]
    fn a_backup_brings_nothing_of_another_computer_and_nothing_hidden() {
        let entry = |slot: u8, name: &str, job: Value| json!({ "slot": slot, "name": name, "on": true, "way": "code", "do": job });
        let backup = ActionsBackup {
            actions: vec![
                entry(0, "Share", json!({ "kind": "path", "path": "\\\\server\\share\\a.pdf" })),
                entry(1, "Share", json!({ "kind": "path", "path": "//server/share", "folder": true })),
                entry(2, "Photo\u{202E}gpj", json!({ "kind": "focus" })),
                entry(3, "Photo", json!({ "kind": "path", "path": "C:\\a\u{202E}gpj.exe" })),
                entry(4, "Spotify\u{200B}", json!({ "kind": "web", "url": "https://a.b" })),
                entry(5, "Site", json!({ "kind": "web", "url": "https://a.b/\u{2066}x" })),
                entry(6, "Fine", json!({ "kind": "web", "url": "https://a.b" })),
            ],
        };
        let mut own = Book::default();
        let came = own.merge(&backup, &none());
        assert_eq!((came.added, came.left), (1, 6));
        assert_eq!(backup.known(), 1, "what does not come is not offered");
        assert_eq!(own.actions().map(|a| a.slot).collect::<Vec<_>>(), [6]);
        assert!(came.slots.iter().all(|(slot, to)| to.is_some() == (*slot == 6)), "{:?}", came.slots);
        // The user's own choice: the name loses what does not show, and a
        // file named like that is not opened.
        new(&mut own, "Whats\u{200E}App", web("w.example"), &none()).unwrap();
        assert!(own.actions().any(|a| a.name == "WhatsApp"));
        let hidden = ActionJob::Path { path: "C:\\a\u{202E}gpj.exe".into(), folder: false };
        assert_eq!(new(&mut own, "x", hidden, &none()), Err(ERR_PATH.into()));
    }

    /// A Persian file name and an emoji of several parts: the user's own
    /// choice is kept as it is, one in a backup does not come.
    #[test]
    fn joiners_are_fine_in_what_the_user_picks() {
        let t = Temp::new("joiner");
        let path = |p: &str| ActionJob::Path { path: p.into(), folder: false };
        let mut own = Book::default();
        for name in ["C:\\\u{645}\u{6CC}\u{200C}\u{62E}\u{648}.pdf", "C:\\\u{1F468}\u{200D}\u{1F469}.pdf"] {
            let slot = new(&mut own, "x", path(name), &none()).unwrap();
            assert_eq!(own.get(slot).unwrap().job, path(name));
        }
        own.save(&t.0).unwrap();
        assert_eq!(Book::load(&t.0).actions().count(), 2, "read back");
        let backup = own.backup();
        assert_eq!(own.merge(&backup, &none()).slots, SlotMap::from([(0, Some(0)), (1, Some(1))]), "here already");
        let came = Book::default().merge(&backup, &none());
        assert_eq!((came.added, came.left), (0, 2));
    }

    fn at(keyboard: &str, led: u8) -> KeyPlace {
        KeyPlace { keyboard: keyboard.into(), fn_layer: false, led }
    }

    /// The keyboard had key 2 set by another computer; this one sets key 5
    /// and saves the layer with both.
    #[test]
    fn only_what_changed_was_given_here() {
        let layer = |keys: &[(&str, &str)]| -> BTreeMap<String, String> {
            keys.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
        };
        let before = layer(&[("2", "03d70100"), ("3", "02000400")]);
        let after = layer(&[("2", "03d70100"), ("3", "02000400"), ("5", "03d90100"), ("6", "02073a00")]);
        assert_eq!(newly_given(&before, &after), [(9, 5), (32, 6)]);
        assert!(newly_given(&after, &after).is_empty());
        let t = Temp::new("given");
        let mut book = Book::default();
        new(&mut book, "Timer", ActionJob::Focus, &none()).unwrap();
        for _ in 0..2 {
            book.give(0, at("ajazz-ak980-pro.aa", 5));
            book.give(7, at("ajazz-ak980-pro.aa", 2));
        }
        assert_eq!(book.get(0).unwrap().keys, [at("ajazz-ak980-pro.aa", 5)], "once, and none without an action");
        book.save(&t.0).unwrap();
        assert_eq!(Book::load(&t.0), book);
    }

    /// Windows was installed anew and the backup restored: a keyboard that
    /// reports its keys still has the codes. They are this computer's own
    /// unless another one put the same code on a key of its own.
    #[test]
    fn a_backup_brings_its_keys_where_they_still_hold() {
        let mut old = Book::default();
        new(&mut old, "Timer", ActionJob::Focus, &none()).unwrap();
        old.give(0, at("k.aa", 5));
        let places = |all: &[(u8, KeyPlace)]| Busy {
            on_keys: all.iter().map(|(slot, _)| *slot).collect(),
            places: all.to_vec(),
            ..Default::default()
        };
        let mut again = Book::default();
        assert_eq!(again.merge(&old.backup(), &places(&[(0, at("k.aa", 5))])).slots, SlotMap::from([(0, Some(0))]));
        assert_eq!(again.get(0).unwrap().keys, [at("k.aa", 5)]);
        let mut other = Book::default();
        let came = other.merge(&old.backup(), &places(&[(0, at("k.aa", 5)), (0, at("k.aa", 9))]));
        assert_eq!(came.slots, SlotMap::from([(0, Some(1))]), "another code, for its key to be saved again");
        assert!(other.get(1).unwrap().keys.is_empty());
    }

    /// Two computers and one keyboard: the same first slot on both only by
    /// chance.
    #[test]
    fn computers_start_at_different_slots() {
        let t = Temp::new("start");
        let first = || new(&mut Book::load(&t.0), "Timer", ActionJob::Focus, &none()).unwrap();
        let starts: BTreeSet<u8> = (0..64).map(|_| first()).collect();
        assert!(starts.len() > 8 && starts.iter().all(|s| *s < CODE_SLOTS), "{starts:?}");
    }

    #[test]
    fn ones_own_backup_leaves_everything_as_it_is() {
        let mut own = Book::default();
        new(&mut own, "Site", web("a.b"), &none()).unwrap();
        new(&mut own, "Same site", web("a.b"), &none()).unwrap();
        let before = own.clone();
        let came = own.merge(&ActionsBackup { actions: before.values() }, &none());
        assert_eq!(own, before);
        let each_to_itself = SlotMap::from([(0, Some(0)), (1, Some(1))]);
        assert_eq!(came, Merged { slots: each_to_itself, ..Default::default() });
    }

    #[test]
    fn keys_follow_their_action() {
        assert_eq!((slot_in("03d00100"), slot_in("03ef0100")), (Some(0), Some(31)));
        for other in ["03e90000", "03f00100", "02000400", "03d001", "", "zzzzzzzz"] {
            assert_eq!(slot_in(other), None, "{other}");
        }
        let layer = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
            pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
        };
        let mut l = layer(&[("1", "03d00100"), ("2", "03d10100"), ("3", "03e90000"), ("4", "02080f00")]);
        let dropped = move_slots(&mut l, &SlotMap::from([(0, Some(5))]));
        assert_eq!(dropped, 1);
        assert_eq!(l, layer(&[("1", "03d50100"), ("3", "03e90000"), ("4", "02080f00")]));
    }

    #[test]
    fn a_shortcut_someone_uses_is_not_given() {
        let mut book = Book::default();
        let busy = Busy { on_keys: BTreeSet::from([32]), elsewhere: BTreeSet::from([33]), ..Default::default() };
        // Ctrl+Alt+Shift+F1 is on a key, F2 another program's: F3.
        assert_eq!(book.put(None, "Timer", ActionJob::Focus, Way::Shortcut, &busy), Ok(34));
        assert_eq!(book.get(34).unwrap().way, Way::Shortcut);
        for _ in 0..8 {
            book.put(None, "x", ActionJob::Focus, Way::Shortcut, &busy).unwrap();
        }
        assert_eq!(book.put(None, "x", ActionJob::Focus, Way::Shortcut, &busy), Err(ERR_NO_SHORTCUT.into()));
        assert!(!book.is_full(Way::Code));
        assert_eq!(new(&mut book, "Code", ActionJob::Focus, &busy), Ok(0), "the codes go on from their own");
        // Changed, it keeps its way.
        assert_eq!(book.put(Some(34), "Site", web("a.b"), Way::Code, &none()), Ok(34));
        assert_eq!(book.get(34).unwrap().way, Way::Shortcut);
    }

    #[test]
    fn a_shortcut_moves_only_with_an_action() {
        assert_eq!((slot_in("02073a00"), slot_in("02074400")), (Some(32), Some(42)));
        // F12; without Shift; with a letter.
        for other in ["02074500", "02053a00", "02070400"] {
            assert_eq!(slot_in(other), None, "{other}");
        }
        let mut l = BTreeMap::from(
            [("1", "02073a00"), ("2", "02073b00"), ("3", "02073c00")].map(|(k, v)| (k.to_string(), v.to_string())),
        );
        let dropped = move_slots(&mut l, &SlotMap::from([(32, Some(40)), (33, None)]));
        assert_eq!(dropped, 1);
        assert_eq!(l.values().collect::<Vec<_>>(), ["02074200", "02073c00"], "the third is the user's own shortcut");
    }

    #[test]
    fn tried_lasts_until_it_does_something_else() {
        let mut book = Book::default();
        new(&mut book, "Site", web("a.b"), &none()).unwrap();
        assert!(book.set_tried(0));
        assert!(!book.set_tried(0), "only the first time is news");
        assert!(!book.set_tried(5));
        book.put(Some(0), "Named", web("a.b"), Way::Code, &none()).unwrap();
        assert!(book.get(0).unwrap().tried);
        let theirs = book.values();
        book.put(Some(0), "Other", web("c.d"), Way::Code, &none()).unwrap();
        assert!(!book.get(0).unwrap().tried);
        // On another computer nothing was tried yet.
        let mut other = Book::default();
        other.merge(&ActionsBackup { actions: theirs }, &none());
        assert!(!other.get(0).unwrap().tried);
    }
}
