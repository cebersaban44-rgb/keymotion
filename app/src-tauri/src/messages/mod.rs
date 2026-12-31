//! The inbox (plan gelen-kutusu, 1.4.0 stage 5b): everything Keymotion
//! tells the user, kept in one place like an e-mail inbox. Replies to the
//! user's reports, "your keyboard is supported now", announcements,
//! surveys, important alerts and invitations to try something.
//!
//! Two sources:
//!
//! * **The message list**, signed offline with the same key as the notice
//!   list (tools/inbox/sign.mjs, `kind: "messages"`), the same for
//!   everyone: `GET /v1/messages` a little after start and every 6 hours
//!   (sooner again after a network error or the Worker's 5xx: [`Retry`]).
//!   Taken only with a valid signature, of its own kind and newer than the
//!   one kept; otherwise the one kept stays ([`doc`]). Who sees a message
//!   is decided here ([`target`]): the request carries nothing about the
//!   user, and the Worker never learns who has which keyboard.
//! * **Replies** to this PC's reports, from the replies channel
//!   (usage/mod.rs `my_reports`): each one becomes an item of its own
//!   (`reply:<report>:<reply>`), kept here after the Worker forgets it.
//!
//! What the user did with each item (read, removed from the inbox, the
//! survey answer sent) is kept in `messages.json` (not `inbox.json`, the
//! notice list's), with the list itself, the settings and what targeting
//! needs: the keyboards seen on this PC and the keyboards it asked to hear
//! about.
//!
//! A survey answer goes only when the user presses Send (`POST
//! /v1/survey`, with the device number and the inbox key); "Delete my
//! data" deletes it on the Worker, and here the answers and replies kept.

pub mod doc;
pub mod target;
#[cfg(test)]
mod tests;
pub mod texts;

use crate::notices::Kind;
use crate::remote::SignedText;
use crate::usage::client::Reply as HttpReply;
use doc::{Doc, Message, SurveyKind};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use target::{Here, Requested, SeenKeyboard};
use tauri::{AppHandle, Emitter, Listener, Manager};
use texts::Text;
use ts_rs::TS;

/// Sent to the UI when the inbox changed: the unread count, and the item
/// that just arrived (for the card), if any ([`InboxChanged`]).
pub const EVENT_CHANGED: &str = "inbox://changed";
/// The UI opens a page (its id): the tray menu's or a notification's
/// "Inbox".
pub const EVENT_OPEN_PAGE: &str = "open-page";
/// The inbox page's id.
pub const PAGE: &str = "inbox";
/// The app's own address that opens the inbox (a notification's click);
/// `keymotion://inbox/<id>` opens that message ([`address`]).
const ADDRESS: &str = "keymotion://inbox";
/// In the address of an announcement's "Turn off these notifications",
/// between its id and the notification's tag (neither holds a slash).
const QUIET: &str = "/quiet";
/// An id in an address, at most.
const MAX_ADDRESS_ID: usize = 120;

const FILE: &str = "messages.json";
const VERSION: u32 = 1;
/// The list is fetched a little after start, then this often.
const FIRST_FETCH_AFTER: std::time::Duration = std::time::Duration::from_secs(15);
const FETCH_EVERY: std::time::Duration = std::time::Duration::from_secs(6 * 3600);
/// After a fetch that failed (offline, the Worker's 5xx): tried again after
/// these, then as usual again ([`Retry`]).
const RETRY_AFTER: [std::time::Duration; 3] = [
    std::time::Duration::from_secs(2 * 60),
    std::time::Duration::from_secs(10 * 60),
    std::time::Duration::from_secs(30 * 60),
];
/// The most a message-list reply may be: the Worker sends the signed text
/// as a JSON string, its quotes and line breaks escaped (about a fifth
/// larger than the text, which is at most 256 KiB; sign.mjs refuses a list
/// whose reply would pass 400 KiB).
const MAX_LIST_REPLY: usize = 512 * 1024;
/// Kept at most: keyboards seen, keyboards asked about, replies.
const MAX_SEEN: usize = 20;
const MAX_REQUESTED: usize = 20;
const MAX_REPLIES: usize = 200;
/// A survey comment, at most (the Worker takes no more).
pub const MAX_COMMENT: usize = 500;
/// What is written back to a reply, at most (the Worker takes no more).
pub const MAX_WRITTEN: usize = 1000;
const REPLY_PREFIX: &str = "reply:";
/// An unread announcement keeps the icon's dot this long.
const NEWS_DOT_MS: f64 = 7.0 * 24.0 * 3_600_000.0;
/// A notification's line: the start of the message.
const NOTICE_BODY: usize = 150;

// ------------------------------------------------------------------- types

/// What kind of message an item is. A type this version doesn't know is
/// `other`: shown with its title and text, without buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum InboxKind {
    /// A reply to one of this PC's reports.
    Reply,
    /// Support: "your keyboard is supported now", and the like.
    Support,
    /// An announcement.
    News,
    Survey,
    /// Important: shown whatever the settings say.
    Alert,
    /// An invitation to try something.
    Invite,
    Other,
}

impl InboxKind {
    /// The kind of a message's `type`.
    pub fn of_type(t: &str) -> Self {
        match t {
            "reply" => InboxKind::Reply,
            "support" => InboxKind::Support,
            "news" => InboxKind::News,
            "survey" => InboxKind::Survey,
            "alert" => InboxKind::Alert,
            "invite" => InboxKind::Invite,
            _ => InboxKind::Other,
        }
    }

    /// Shown whatever "Announcements and surveys" is set to. A type this
    /// version doesn't know follows the setting like an announcement: a
    /// later kind of message must not get past "Off".
    fn always_shown(self) -> bool {
        matches!(self, InboxKind::Reply | InboxKind::Support | InboxKind::Alert)
    }
}

/// A button: its label in the UI language, and what it does: `page:<id>`,
/// `guide`, `update`, `report:<id>` or `url:<address>` (the project's own
/// pages only).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct InboxAction {
    pub label: String,
    #[serde(rename = "do")]
    pub action: String,
}

/// One of a survey's options.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct InboxOption {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct InboxSurvey {
    pub question: String,
    pub kind: SurveyKind,
    pub options: Vec<InboxOption>,
    /// A comment (up to 500 characters) may go with the answer.
    pub comment: bool,
    /// Until when it can be answered or the answer changed.
    pub closes_ms: Option<f64>,
    /// It can't be answered any more: read-only.
    pub closed: bool,
}

/// The answer sent from this PC (it can be changed until the survey closes).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct InboxAnswer {
    pub options: Vec<String>,
    pub comment: Option<String>,
    pub sent_ms: f64,
}

/// Something written back to a reply from this PC.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct InboxWritten {
    pub text: String,
    pub sent_ms: f64,
}

/// One item of the inbox, its texts in the UI language.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct InboxItem {
    /// The message's id; `reply:<report>:<reply>` for a reply.
    pub id: String,
    pub kind: InboxKind,
    pub important: bool,
    pub title: String,
    /// Plain text; an empty line between paragraphs.
    pub body: String,
    pub published_ms: f64,
    pub expires_ms: Option<f64>,
    pub read: bool,
    pub actions: Vec<InboxAction>,
    pub survey: Option<InboxSurvey>,
    pub answer: Option<InboxAnswer>,
    /// A reply's report.
    pub report_id: Option<String>,
    /// A reply that asks something: an answer is awaited.
    pub asks: bool,
    /// What was written back to a reply, oldest first.
    pub written: Vec<InboxWritten>,
    /// An announcement, while it isn't answered yet whether such messages
    /// come as Windows notifications too: the question goes with it, on its
    /// card and under it.
    pub asks_notice: bool,
}

/// "Announcements and surveys".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum InboxAnnouncements {
    #[default]
    On,
    /// Only those marked important.
    Important,
    Off,
}

/// Settings › Inbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct InboxSettings {
    /// Announcements, surveys and invitations (replies, support and
    /// important alerts come whatever it says).
    pub announcements: InboxAnnouncements,
    /// A Windows notification for what is meant for this person: a reply, a
    /// question, support for a keyboard they asked about, an important alert.
    pub windows_notice: bool,
    /// Announcements, surveys and invitations as Windows notifications too,
    /// at most one a week. `None`: not answered yet, so none come.
    pub news_notice: Option<bool>,
}

impl Default for InboxSettings {
    fn default() -> Self {
        InboxSettings { announcements: InboxAnnouncements::On, windows_notice: true, news_notice: None }
    }
}

impl InboxSettings {
    /// Whether a message of `kind` comes as a Windows notification.
    fn notifies(&self, kind: Kind) -> bool {
        if kind.announcement() {
            self.news_notice == Some(true)
        } else {
            self.windows_notice
        }
    }
}

/// The inbox page: the items shown, newest first, and the settings.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct InboxState {
    pub items: Vec<InboxItem>,
    /// Items shown and not read.
    pub unread: u32,
    pub settings: InboxSettings,
    /// The unread item whose corner card is next: one the user hasn't had
    /// on screen yet, as it came while the window was closed (perhaps in an
    /// earlier run) or together with others. An important notice first,
    /// else the newest.
    pub card: Option<InboxNewest>,
    /// The page opens the inbox (a notification or the tray menu asked):
    /// told once, to the page's own question (`inbox_state`).
    pub open: Option<InboxOpen>,
}

/// The inbox opens, on one message or on the list.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct InboxOpen {
    pub id: Option<String>,
}

/// The [`EVENT_CHANGED`] payload.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct InboxChanged {
    pub unread: u32,
    /// An item that just arrived, for the card (an important notice first,
    /// else the newest); `null` when only the count changed.
    pub newest: Option<InboxNewest>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct InboxNewest {
    pub id: String,
    pub kind: InboxKind,
}

impl InboxNewest {
    fn of(item: &InboxItem) -> Self {
        InboxNewest { id: item.id.clone(), kind: item.kind }
    }
}

// ------------------------------------------------------------------- store

/// What the user did with one item.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Local {
    read: bool,
    /// "Remove from inbox" (on this PC only).
    removed: bool,
    answer: Option<InboxAnswer>,
    /// When it was first shown (ms): a newer item "arrived".
    first_seen_ms: Option<f64>,
    /// The Worker said the survey is closed (410).
    closed: bool,
    /// What was written back to a reply.
    written: Vec<InboxWritten>,
    /// It came while nobody saw the corner card: the card is still to show.
    card_owed: bool,
    /// Since when it waits to be told as a Windows notification (ms), until
    /// one was shown or the user knows of it (notices.rs).
    notice_waits_ms: Option<f64>,
    /// The tag of the notification that told it: taken back from the
    /// notification centre once all it told is read.
    notice_tag: Option<String>,
}

impl Local {
    fn set_read(&mut self) {
        self.read = true;
        self.card_owed = false;
        self.notice_waits_ms = None;
    }
}

/// A reply to one of this PC's reports, kept here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReplyRecord {
    report: u64,
    /// When it was written, as ms (the Worker's replies have no id of
    /// their own; a report's replies have different times).
    reply: String,
    text: String,
    /// ISO 8601, as the Worker sends it.
    at: String,
    #[serde(default)]
    solved_in: Option<String>,
    #[serde(default)]
    asks: bool,
}

impl ReplyRecord {
    fn id(&self) -> String {
        format!("{REPLY_PREFIX}{}:{}", self.report, self.reply)
    }
}

/// A reply's own id: its time as ms, else the time's letters and digits.
fn reply_key(at: &str) -> String {
    match doc::time_ms(at) {
        Some(ms) => format!("{}", ms as i64),
        None => at.chars().filter(char::is_ascii_alphanumeric).take(40).collect(),
    }
}

/// `messages.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Stored {
    /// The message list last taken: its text exactly as signed, and the
    /// signature (checked again at start).
    doc: Option<SignedText>,
    /// By item id.
    local: BTreeMap<String, Local>,
    settings: InboxSettings,
    replies: Vec<ReplyRecord>,
    /// Keyboards seen on this PC, for targeting.
    keyboards: Vec<SeenKeyboard>,
    /// Keyboards this PC asked to hear about, for targeting.
    requested: Vec<Requested>,
    /// The UI's language, as it last said.
    lang: Option<String>,
}

struct Inner {
    stored: Stored,
    doc: Option<Doc>,
    /// The unread count last told to the UI.
    told_unread: Option<u32>,
    /// Something new came (a list, replies, a keyboard seen, a new version
    /// of the app): what shows for the first time from it is an arrival,
    /// whoever looks first ([`Inbox::refresh`]).
    arriving: bool,
    /// What the page opens on its next question.
    open: Option<InboxOpen>,
    /// Tags of notifications about messages gone meanwhile.
    gone_tags: Vec<String>,
    /// The app looks for new versions by itself, and tells them itself
    /// (updates.rs). Not the Store's copy, nor with Updates on Off.
    looks_for_updates: bool,
}

impl Inner {
    fn lang(&self) -> &str {
        self.stored.lang.as_deref().unwrap_or("en")
    }

    /// What a Windows notification about `item` is, or `None` when it never
    /// gets one. Meant for this person: a reply, an important notice, and
    /// what is aimed at a keyboard they asked to hear about (its support, a
    /// question on it). For everyone ([`Kind::announcement`]):
    /// announcements, surveys and invitations. Which of the two come is the
    /// user's choice ([`InboxSettings::notifies`]).
    fn notice_kind(&self, item: &InboxItem) -> Option<Kind> {
        let asked_for = || {
            let m = self.doc.iter().flat_map(|d| &d.messages).find(|m| m.id == item.id);
            m.and_then(|m| m.target.as_ref()).is_some_and(|t| !t.requested.is_empty())
        };
        match item.kind {
            InboxKind::Reply => Some(Kind::Reply),
            InboxKind::Alert => Some(Kind::Alert),
            InboxKind::Support if asked_for() => Some(Kind::Support),
            InboxKind::Survey if asked_for() => Some(Kind::Question),
            InboxKind::Survey => Some(Kind::Survey),
            // "A new version is out": the app looks for it at once and tells
            // it itself, with its button; not twice.
            InboxKind::News if self.looks_for_updates && offers_update(item) => None,
            InboxKind::News => Some(Kind::News),
            InboxKind::Invite => Some(Kind::Invite),
            InboxKind::Support | InboxKind::Other => None,
        }
    }

    /// Whether `item` is told as a Windows notification, with the settings
    /// as they are.
    fn notifies(&self, item: &InboxItem) -> bool {
        self.notice_kind(item).is_some_and(|k| self.stored.settings.notifies(k))
    }

    /// Whether `id` is a message of the list kept or a reply kept.
    fn holds(&self, id: &str) -> bool {
        self.doc.iter().flat_map(|d| &d.messages).any(|m| m.id == id)
            || self.stored.replies.iter().any(|r| r.id() == id)
    }
}

/// What changed, for the UI and the tray ([`announce`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub payload: InboxChanged,
    /// The count or the newest item changed: the UI and the tray hear it.
    pub tell: bool,
    /// A message that just arrived says there is a new version: this copy
    /// looks for it now rather than at the day's look.
    pub update: bool,
}

/// A message to tell as a Windows notification (notices.rs decides when).
#[derive(Debug, Clone, PartialEq)]
pub struct Telling {
    pub id: String,
    pub kind: Kind,
    /// Since when it waits (ms).
    pub since_ms: f64,
    /// The notification's title when it tells this alone.
    pub title: &'static str,
    /// Its line: the start of a reply, another message's title.
    pub line: String,
}

/// The inbox (managed by Tauri).
pub struct Inbox {
    dir: Option<PathBuf>,
    /// The key the message list is signed with (a test key in tests).
    key: &'static str,
    /// The app's version and channel, for targeting.
    version: String,
    channel: &'static str,
    inner: Mutex<Inner>,
}

/// A plain language tag ("tr", "zh-CN"); anything else reads "en".
fn plain_lang(lang: &str) -> &str {
    let ok = matches!(lang.len(), 2 | 5)
        && lang.chars().enumerate().all(|(i, c)| match i {
            0 | 1 => c.is_ascii_lowercase(),
            2 => c == '-',
            _ => c.is_ascii_uppercase(),
        });
    if ok {
        lang
    } else {
        "en"
    }
}

/// Whether the settings let a message of `kind` show.
fn settings_allow(settings: InboxSettings, kind: InboxKind, important: bool) -> bool {
    kind.always_shown()
        || match settings.announcements {
            InboxAnnouncements::On => true,
            InboxAnnouncements::Important => important,
            InboxAnnouncements::Off => false,
        }
}

/// The text to show in `lang`.
fn shown(texts: &doc::Texts, lang: &str) -> String {
    doc::pick(texts, lang).unwrap_or_default()
}

fn item_of(m: &Message, local: &Local, lang: &str, now_ms: f64) -> InboxItem {
    InboxItem {
        id: m.id.clone(),
        kind: m.kind,
        important: m.important,
        title: shown(&m.title, lang),
        body: shown(&m.body, lang),
        published_ms: m.published_ms,
        expires_ms: m.expires_ms,
        read: local.read,
        actions: m
            .actions
            .iter()
            .map(|a| InboxAction { label: shown(&a.label, lang), action: a.action.clone() })
            .collect(),
        survey: m.survey.as_ref().map(|s| InboxSurvey {
            question: shown(&s.question, lang),
            kind: s.kind,
            options: s
                .options
                .iter()
                .map(|(id, label)| InboxOption { id: id.clone(), label: shown(label, lang) })
                .collect(),
            comment: s.comment,
            closes_ms: s.closes_ms,
            closed: local.closed || s.closes_ms.is_some_and(|c| now_ms >= c),
        }),
        answer: local.answer.clone(),
        report_id: None,
        asks: false,
        written: Vec::new(),
        asks_notice: false,
    }
}

fn reply_item(r: &ReplyRecord, local: &Local, lang: &str) -> InboxItem {
    let mut body = r.text.clone();
    if let Some(v) = r.solved_in.as_deref().filter(|v| !v.trim().is_empty()) {
        body.push_str("\n\n");
        body.push_str(&texts::text(lang, Text::FixedIn).replace("{version}", v.trim()));
    }
    InboxItem {
        id: r.id(),
        kind: InboxKind::Reply,
        important: false,
        title: texts::text(lang, if r.asks { Text::AskTitle } else { Text::ReplyTitle }).to_string(),
        body,
        published_ms: doc::time_ms(&r.at).unwrap_or(0.0),
        expires_ms: None,
        read: local.read,
        actions: vec![InboxAction {
            label: texts::text(lang, Text::OpenReport).to_string(),
            action: format!("report:{}", r.report),
        }],
        survey: None,
        answer: None,
        report_id: Some(r.report.to_string()),
        asks: r.asks,
        written: local.written.clone(),
        asks_notice: false,
    }
}

/// Sent to everyone (an announcement, a survey, an invitation), not to who
/// asked about a keyboard: what [`InboxSettings::news_notice`] is about.
fn for_everyone(m: &Message) -> bool {
    match m.kind {
        InboxKind::News | InboxKind::Invite => true,
        InboxKind::Survey => m.target.as_ref().is_none_or(|t| t.requested.is_empty()),
        _ => false,
    }
}

/// A message with an "Update" button.
fn offers_update(item: &InboxItem) -> bool {
    item.actions.iter().any(|a| a.action == "update")
}

/// The one of `items` the corner card shows first: an important notice, else
/// the newest.
fn card_of<'a>(items: impl Iterator<Item = &'a InboxItem>) -> Option<&'a InboxItem> {
    let alert = |i: &InboxItem| i.kind == InboxKind::Alert;
    items.max_by(|a, b| alert(a).cmp(&alert(b)).then(a.published_ms.total_cmp(&b.published_ms)))
}

/// The start of `text`: its first paragraph, cut to `max` characters.
fn snippet(text: &str, max: usize) -> String {
    let first = text.split("\n\n").map(str::trim).find(|p| !p.is_empty()).unwrap_or_default();
    let flat = first.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        flat
    } else {
        format!("{}…", flat.chars().take(max - 1).collect::<String>())
    }
}

/// The address that opens message `id`, or the inbox.
pub fn address(id: Option<&str>) -> String {
    match id {
        Some(id) => format!("{ADDRESS}/{id}"),
        None => ADDRESS.to_string(),
    }
}

/// The address of "Turn off these notifications" on the notification with
/// `tag` that told announcement `id`.
pub fn quiet_address(id: &str, tag: &str) -> String {
    format!("{ADDRESS}/{id}{QUIET}/{tag}")
}

/// The announcement whose notification asked for no more of them, and that
/// notification's tag, from the part of an address after `inbox/`.
pub fn quiet_of(text: &str) -> Option<(String, String)> {
    let (id, tag) = text.split_once(QUIET)?;
    Some((address_id(id)?, address_id(tag.strip_prefix('/')?)?))
}

/// A message's id from an address (anyone can open one): the characters
/// ids are made of, and no more. Whether there is such a message is asked
/// later ([`Inbox::ask_open`]).
pub fn address_id(text: &str) -> Option<String> {
    let id = text.replace("%3A", ":").replace("%3a", ":");
    let ok = (1..=MAX_ADDRESS_ID).contains(&id.len())
        && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | ':'));
    ok.then_some(id)
}

/// The app's channel as targeting names it (a development build is a
/// GitHub one).
fn channel() -> &'static str {
    if crate::channel::store() {
        "store"
    } else {
        "github"
    }
}

impl Inbox {
    pub fn open(dir: Option<PathBuf>) -> Self {
        Self::open_with(dir, crate::remote::PUBLIC_KEY, env!("CARGO_PKG_VERSION"), channel())
    }

    fn open_with(dir: Option<PathBuf>, key: &'static str, version: &str, channel: &'static str) -> Self {
        let mut stored: Stored =
            dir.as_deref().and_then(|d| crate::settings::load(d, FILE, VERSION)).unwrap_or_default();
        let doc = match &stored.doc {
            None => None,
            Some(s) => match verify(key, &s.body, &s.sig) {
                Ok(d) => Some(d),
                Err(e) => {
                    tracing::warn!("inbox: the message list kept on disk refused: {e}");
                    stored.doc = None;
                    None
                }
            },
        };
        Inbox {
            dir,
            key,
            version: version.to_string(),
            channel,
            inner: Mutex::new(Inner {
                stored,
                doc,
                told_unread: None,
                // An update of the app may bring messages meant for it, in
                // the list kept from before.
                arriving: true,
                open: None,
                gone_tags: Vec::new(),
                looks_for_updates: channel != "store",
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, inner: &Inner) {
        if let Some(d) = &self.dir {
            if let Err(e) = crate::settings::save(d, FILE, VERSION, &inner.stored) {
                tracing::warn!("{FILE} not saved: {e}");
            }
        }
    }

    /// Take a message list fetched from the Worker: kept if the signature
    /// holds, it is a message list and it is newer than the one kept.
    /// Refused, the one kept stays. `Ok(false)`: not newer.
    pub fn accept(&self, body: &str, sig: &str) -> Result<bool, String> {
        let doc = verify(self.key, body, sig)?;
        Ok(self.take(doc, SignedText { body: body.into(), sig: sig.into() }, now_ms()))
    }

    /// Keep `doc` (its signature checked) if it is newer than the one kept.
    /// A survey the Worker said was closed (410) and that the new list keeps
    /// open past `now_ms` (its closing date moved) can be answered again.
    fn take(&self, doc: Doc, signed: SignedText, now_ms: f64) -> bool {
        let mut inner = self.lock();
        if inner.doc.as_ref().is_some_and(|c| doc.issued_ms <= c.issued_ms) {
            return false;
        }
        tracing::info!(issued = %doc.issued, messages = doc.messages.len(), "inbox: message list taken");
        for m in &doc.messages {
            let open = m.survey.as_ref().is_some_and(|s| s.closes_ms.is_none_or(|c| now_ms < c));
            if let Some(l) = inner.stored.local.get_mut(&m.id).filter(|l| open && l.closed) {
                l.closed = false;
                tracing::info!(message = %m.id, "inbox: survey open again in the new list");
            }
        }
        inner.stored.doc = Some(signed);
        inner.doc = Some(doc);
        inner.arriving = true;
        self.save(&inner);
        true
    }

    /// The UI's language (each command says it).
    pub fn set_lang(&self, lang: &str) {
        let lang = plain_lang(lang);
        let mut inner = self.lock();
        if inner.stored.lang.as_deref() != Some(lang) {
            inner.stored.lang = Some(lang.to_string());
            self.save(&inner);
        }
    }

    /// Every item shown now, newest first.
    fn items(&self, inner: &Inner, now_ms: f64) -> Vec<InboxItem> {
        let lang = inner.lang();
        let here = Here {
            version: &self.version,
            lang,
            channel: self.channel,
            keyboards: &inner.stored.keyboards,
            requested: &inner.stored.requested,
        };
        let settings = inner.stored.settings;
        let none = Local::default();
        let local = |id: &str| inner.stored.local.get(id).unwrap_or(&none);
        let mut out = Vec::new();
        for m in inner.doc.iter().flat_map(|d| &d.messages) {
            let shown = m.expires_ms.is_none_or(|e| now_ms < e)
                && m.target.as_ref().is_some_and(|t| target::matches(t, &here))
                && settings_allow(settings, m.kind, m.important)
                && !local(&m.id).removed;
            if shown {
                let mut item = item_of(m, local(&m.id), lang, now_ms);
                item.asks_notice =
                    settings.news_notice.is_none() && inner.notice_kind(&item).is_some_and(Kind::announcement);
                out.push(item);
            }
        }
        for r in &inner.stored.replies {
            let l = local(&r.id());
            if !l.removed {
                out.push(reply_item(r, l, lang));
            }
        }
        out.sort_by(|a, b| b.published_ms.total_cmp(&a.published_ms).then_with(|| a.id.cmp(&b.id)));
        out
    }

    /// Bring the kept state up to date with what is shown now: items shown
    /// for the first time are noted, and the state of messages gone from the
    /// list or expired is dropped. With `arrivals`, or after something came
    /// ([`Inner::arriving`]), the new ones arrived: each is owed its card,
    /// and those a notification tells wait for it.
    fn refresh(&self, inner: &mut Inner, now_ms: f64, arrivals: bool) -> (Vec<InboxItem>, Change) {
        let items = self.items(inner, now_ms);
        let arrivals = std::mem::take(&mut inner.arriving) || arrivals;
        let seen = |inner: &Inner, id: &str| inner.stored.local.get(id).is_some_and(|l| l.first_seen_ms.is_some());
        let first: Vec<(&InboxItem, bool)> =
            items.iter().filter(|i| !seen(inner, &i.id)).map(|i| (i, inner.notifies(i))).collect();
        for (item, notifies) in &first {
            let l = inner.stored.local.entry(item.id.clone()).or_default();
            l.first_seen_ms = Some(now_ms);
            if arrivals && !item.read {
                l.card_owed = true;
                l.notice_waits_ms = notifies.then_some(now_ms);
            }
        }
        let changed = prune(inner, now_ms) || !first.is_empty();
        if changed {
            self.save(inner);
        }
        let unread = items.iter().filter(|i| !i.read).count() as u32;
        let fresh = first.iter().map(|(i, _)| *i).filter(|i| arrivals && !i.read);
        let update = inner.looks_for_updates && fresh.clone().any(offers_update);
        let newest = card_of(fresh);
        let tell = inner.told_unread != Some(unread) || newest.is_some();
        inner.told_unread = Some(unread);
        let payload = InboxChanged { unread, newest: newest.map(InboxNewest::of) };
        (items, Change { payload, tell, update })
    }

    /// Check what arrived (the list, replies, a keyboard seen): the change
    /// to tell.
    pub fn arrived(&self, now_ms: f64) -> Change {
        let mut inner = self.lock();
        self.refresh(&mut inner, now_ms, true).1
    }

    /// The inbox page's state, and the change to tell (an item that shows
    /// because of a setting or the language is no new arrival).
    pub fn state(&self, now_ms: f64) -> (InboxState, Change) {
        let mut inner = self.lock();
        let (items, change) = self.refresh(&mut inner, now_ms, false);
        let settings = inner.stored.settings;
        let owed = |i: &&InboxItem| !i.read && inner.stored.local.get(&i.id).is_some_and(|l| l.card_owed);
        let card = card_of(items.iter().filter(owed)).map(InboxNewest::of);
        (InboxState { unread: change.payload.unread, items, settings, card, open: None }, change)
    }

    /// [`Self::state`] for the page's own question: what to open is told
    /// once.
    pub fn state_for_page(&self, now_ms: f64) -> (InboxState, Change) {
        let (state, change) = self.state(now_ms);
        let open = self.lock().open.take();
        (InboxState { open, ..state }, change)
    }

    /// The page opens the inbox on its next question, on message `id` if
    /// the inbox holds it. The id may come from anywhere (an address):
    /// opening a message kept here is all it can do.
    pub fn ask_open(&self, id: Option<&str>, now_ms: f64) {
        let mut inner = self.lock();
        let items = self.items(&inner, now_ms);
        let id = id.filter(|id| items.iter().any(|i| i.id == *id)).map(str::to_string);
        inner.open = Some(InboxOpen { id });
    }

    /// The corner card of `id` was on screen: it isn't owed any more.
    /// `known`: the user closed it, so no notification needs to tell that
    /// message either. Without an id, the inbox itself is in front, whose
    /// list shows them all. The other messages' cards still come.
    pub fn card_seen(&self, id: Option<&str>, known: bool) {
        let mut inner = self.lock();
        let mut changed = false;
        for (_, l) in inner.stored.local.iter_mut().filter(|(k, _)| id.is_none_or(|id| *k == id)) {
            changed |= std::mem::take(&mut l.card_owed);
            changed |= known && l.notice_waits_ms.take().is_some();
        }
        if changed {
            self.save(&inner);
        }
    }

    // ------------------------------------------- notifications (notices.rs)

    /// The messages waiting to be told as a Windows notification, newest
    /// first.
    pub fn to_tell(&self, now_ms: f64) -> Vec<Telling> {
        let inner = self.lock();
        if inner.stored.local.values().all(|l| l.notice_waits_ms.is_none()) {
            return Vec::new();
        }
        let lang = inner.lang();
        let telling = |i: InboxItem| {
            let since_ms = inner.stored.local.get(&i.id)?.notice_waits_ms?;
            let kind = inner.notice_kind(&i).filter(|k| inner.stored.settings.notifies(*k))?;
            let title = match kind {
                Kind::Reply if !i.asks => Text::NoticeReply,
                Kind::Reply | Kind::Question => Text::NoticeAsk,
                Kind::Support => Text::NoticeSupport,
                _ => Text::NoticeNew,
            };
            let line = snippet(if kind == Kind::Reply { &i.body } else { &i.title }, NOTICE_BODY);
            Some(Telling { id: i.id, kind, since_ms, title: texts::text(lang, title), line })
        };
        self.items(&inner, now_ms).into_iter().filter(|i| !i.read).filter_map(telling).collect()
    }

    /// A notification with `tag` told the messages `ids`.
    pub fn told(&self, ids: &[String], tag: &str) {
        let mut inner = self.lock();
        for id in ids {
            if let Some(l) = inner.stored.local.get_mut(id) {
                l.notice_waits_ms = None;
                l.notice_tag = Some(tag.to_string());
            }
        }
        self.save(&inner);
    }

    /// What the notification was about that opens message `id` (`None`: the
    /// inbox), for usage data; `None` when no notification told it.
    pub fn told_as(&self, id: Option<&str>, now_ms: f64) -> Option<&'static str> {
        let inner = self.lock();
        let told = |id: &str| inner.stored.local.get(id).is_some_and(|l| l.notice_tag.is_some());
        match id {
            None => inner.stored.local.keys().any(|id| told(id)).then_some(crate::notices::SEVERAL),
            Some(id) => {
                let item = self.items(&inner, now_ms).into_iter().find(|i| i.id == id && told(id))?;
                inner.notice_kind(&item).map(Kind::name)
            }
        }
    }

    /// The app looks for new versions by itself, or not (updates.rs).
    pub fn set_looks_for_updates(&self, looks: bool) {
        self.lock().looks_for_updates = looks;
    }

    /// The tags of notifications whose messages are all read, gone or not
    /// shown any more (expired, or for another version of the app), each
    /// told once.
    pub fn notices_done(&self, now_ms: f64) -> Vec<String> {
        let mut inner = self.lock();
        let mut done = std::mem::take(&mut inner.gone_tags);
        if inner.stored.local.values().all(|l| l.notice_tag.is_none()) {
            return done;
        }
        let unread: Vec<String> = self.items(&inner, now_ms).into_iter().filter(|i| !i.read).map(|i| i.id).collect();
        let open: Vec<String> = unread.iter().filter_map(|id| inner.stored.local.get(id)?.notice_tag.clone()).collect();
        let mut changed = false;
        for l in inner.stored.local.values_mut() {
            if let Some(tag) = l.notice_tag.take_if(|t| !open.contains(t)) {
                changed = true;
                if !done.contains(&tag) {
                    done.push(tag);
                }
            }
        }
        if changed {
            self.save(&inner);
        }
        done
    }

    /// The user wants Windows notifications for what is meant for them (not
    /// announcements), and the language they read.
    pub fn notices(&self) -> (bool, String) {
        let inner = self.lock();
        (inner.stored.settings.windows_notice, inner.lang().to_string())
    }

    /// Whether something unread is worth the icon's dot: a message meant for
    /// this person, whatever the notifications are set to; an announcement
    /// only for who wants those told, in its first days.
    pub fn calls(&self, now_ms: f64) -> bool {
        let inner = self.lock();
        let calls = |i: &InboxItem| match inner.notice_kind(i) {
            Some(k) if k.announcement() => {
                let first = inner.stored.local.get(&i.id).and_then(|l| l.first_seen_ms);
                inner.stored.settings.notifies(k) && first.is_none_or(|f| now_ms - f < NEWS_DOT_MS)
            }
            kind => kind.is_some(),
        };
        self.items(&inner, now_ms).iter().any(|i| !i.read && calls(i))
    }

    /// Items shown and not read (the tray's count).
    pub fn unread(&self, now_ms: f64) -> u32 {
        let inner = self.lock();
        self.items(&inner, now_ms).iter().filter(|i| !i.read).count() as u32
    }

    /// Mark an item read or unread (an id it doesn't hold is left alone).
    pub fn mark(&self, id: &str, read: bool) {
        let mut inner = self.lock();
        if !inner.holds(id) {
            return;
        }
        let l = inner.stored.local.entry(id.to_string()).or_default();
        if l.read != read {
            if read {
                l.set_read();
            } else {
                l.read = false;
            }
            self.save(&inner);
        }
    }

    /// "Remove from inbox": gone from this PC's inbox (read, so it counts
    /// no more).
    pub fn remove(&self, id: &str) {
        let mut inner = self.lock();
        if !inner.holds(id) {
            return;
        }
        let l = inner.stored.local.entry(id.to_string()).or_default();
        l.removed = true;
        l.set_read();
        self.save(&inner);
    }

    pub fn set_settings(&self, settings: InboxSettings, now_ms: f64) -> InboxSettings {
        let mut inner = self.lock();
        self.change_settings(&mut inner, settings, now_ms);
        settings
    }

    fn change_settings(&self, inner: &mut Inner, settings: InboxSettings, now_ms: f64) {
        inner.stored.settings = settings;
        // What isn't told any more doesn't wait either: turned on again
        // later, only what comes then is told.
        let told: Vec<String> =
            self.items(inner, now_ms).into_iter().filter(|i| inner.notifies(i)).map(|i| i.id).collect();
        for (id, l) in &mut inner.stored.local {
            if !told.contains(id) {
                l.notice_waits_ms = None;
            }
        }
        self.save(inner);
        tracing::info!(?settings, "inbox settings");
    }

    /// "Turn off these notifications" on an announcement's notification: no
    /// more of them. Anyone can open an address, so only for an announcement
    /// `id` with the `tag` of the notification that told it, which nobody
    /// else knows. Whether it changed the setting.
    pub fn quiet_news(&self, id: &str, tag: &str, now_ms: f64) -> bool {
        let mut inner = self.lock();
        let told = inner.stored.local.get(id).is_some_and(|l| l.notice_tag.as_deref() == Some(tag));
        // In the list, not among what is shown: "a new version is out" isn't
        // any more once the Store has updated this copy, but its
        // notification may still be there.
        let news = told && inner.doc.iter().flat_map(|d| &d.messages).any(|m| m.id == id && for_everyone(m));
        let settings = inner.stored.settings;
        if !news || settings.news_notice != Some(true) {
            return false;
        }
        self.change_settings(&mut inner, InboxSettings { news_notice: Some(false), ..settings }, now_ms);
        true
    }

    /// Send the answer to survey `id` and keep it. Errors the UI words
    /// (stable codes, as for reports): `survey offline: …` and `survey
    /// busy` (try again later), `survey closed`, `survey other account`
    /// (answered from this PC with another inbox key: another Windows user,
    /// or a key made again; 409), `survey too many`, `survey unknown` (also
    /// the Worker's 404: no such survey in the list it holds), `survey
    /// options`, `survey refused: …`. Only a 200 keeps the answer.
    #[allow(clippy::too_many_arguments)]
    pub fn answer(
        &self,
        id: &str,
        options: Vec<String>,
        comment: Option<String>,
        now_ms: f64,
        device: &str,
        key: &str,
        post: impl Fn(&str) -> Result<HttpReply, String>,
    ) -> Result<(), String> {
        let (options, comment, lang) = {
            let inner = self.lock();
            let item = self.items(&inner, now_ms).into_iter().find(|i| i.id == id);
            let Some(survey) = item.and_then(|i| i.survey) else { return Err("survey unknown".into()) };
            if survey.closed {
                return Err("survey closed".into());
            }
            let mut chosen: Vec<String> = Vec::new();
            for o in options {
                if !survey.options.iter().any(|s| s.id == o) {
                    return Err("survey options".into());
                }
                if !chosen.contains(&o) {
                    chosen.push(o);
                }
            }
            let one = matches!(survey.kind, SurveyKind::Single | SurveyKind::Scale);
            if chosen.is_empty() || (one && chosen.len() > 1) || chosen.len() > doc::MAX_OPTIONS {
                return Err("survey options".into());
            }
            let comment =
                comment.filter(|_| survey.comment).map(|c| doc::cut(c.trim(), MAX_COMMENT)).filter(|c| !c.is_empty());
            (chosen, comment, inner.lang().to_string())
        };
        let mut body = serde_json::json!({
            "device": device,
            "key": key,
            "message": id,
            "options": options,
            "lang": lang,
            "app": self.version,
        });
        // The Worker refuses nulls for optional fields: left out.
        if let Some(c) = &comment {
            body["comment"] = serde_json::Value::String(c.clone());
        }
        let reply = post(&body.to_string()).map_err(|e| format!("survey offline: {e}"))?;
        match reply.status {
            200 => {
                let mut inner = self.lock();
                let l = inner.stored.local.entry(id.to_string()).or_default();
                l.answer = Some(InboxAnswer { options, comment, sent_ms: now_ms });
                l.set_read();
                self.save(&inner);
                tracing::info!(message = %id, "survey answer sent");
                Ok(())
            }
            410 => {
                let mut inner = self.lock();
                inner.stored.local.entry(id.to_string()).or_default().closed = true;
                self.save(&inner);
                Err("survey closed".into())
            }
            // Sent first with another inbox key (another Windows user on
            // this PC, or a key made again): never taken from this one, so
            // not tried again.
            409 => Err("survey other account".into()),
            // The Worker's list has no such survey (the app's list is newer
            // or older than the Worker's): the answer can't go.
            404 => Err("survey unknown".into()),
            429 => Err("survey too many".into()),
            500..=599 => Err("survey busy".into()),
            s => Err(format!("survey refused: {s} {}", reply.body.chars().take(200).collect::<String>())),
        }
    }

    /// Write `text` back to reply `id` and keep it. Errors the UI words, as
    /// for a survey's answer: `answer offline: …` and `answer busy` (try
    /// again later), `answer too many`, `answer gone` (404: the Worker no
    /// longer has the report), `answer empty`, `answer refused: …`. Sent
    /// again after a lost reply, the Worker keeps it once.
    pub fn write_back(
        &self,
        id: &str,
        text: &str,
        now_ms: f64,
        device: &str,
        key: &str,
        post: impl Fn(&str) -> Result<HttpReply, String>,
    ) -> Result<(), String> {
        let report = {
            let inner = self.lock();
            inner.stored.replies.iter().find(|r| r.id() == id).map(|r| r.report)
        };
        let Some(report) = report else { return Err("answer gone".into()) };
        let text = doc::cut(text.trim(), MAX_WRITTEN).trim_end().to_string();
        if text.is_empty() {
            return Err("answer empty".into());
        }
        let body = serde_json::json!({ "device": device, "key": key, "report": report, "text": text });
        let reply = post(&body.to_string()).map_err(|e| format!("answer offline: {e}"))?;
        match reply.status {
            200 => {
                let mut inner = self.lock();
                let l = inner.stored.local.entry(id.to_string()).or_default();
                l.written.push(InboxWritten { text, sent_ms: now_ms });
                l.set_read();
                self.save(&inner);
                tracing::info!(report, "inbox: written back to a reply");
                Ok(())
            }
            404 => Err("answer gone".into()),
            429 => Err("answer too many".into()),
            500..=599 => Err("answer busy".into()),
            s => Err(format!("answer refused: {s} {}", reply.body.chars().take(200).collect::<String>())),
        }
    }

    /// Replies to this PC's reports, read from the Worker: each new one
    /// becomes an item. One already seen in "Your reports" (up to
    /// `seen_at`) comes in read. Whether any was new.
    pub fn take_replies(&self, reports: &[crate::usage::MyReport], seen_at: Option<&str>) -> bool {
        let mut inner = self.lock();
        let mut added = false;
        for r in reports {
            for p in &r.replies {
                let record = ReplyRecord {
                    report: r.id,
                    reply: reply_key(&p.at),
                    text: p.text.clone(),
                    at: p.at.clone(),
                    solved_in: p.solved_in.clone(),
                    asks: p.asks,
                };
                let id = record.id();
                if inner.stored.replies.iter().any(|k| k.id() == id) {
                    continue;
                }
                if seen_at.is_some_and(|s| p.at.as_str() <= s) {
                    inner.stored.local.entry(id).or_default().read = true;
                }
                inner.stored.replies.push(record);
                added = true;
            }
        }
        if added {
            let extra = inner.stored.replies.len().saturating_sub(MAX_REPLIES);
            inner.stored.replies.drain(..extra);
            inner.arriving = true;
            self.save(&inner);
        }
        added
    }

    /// The replies up to `at` were seen in "Your reports": read here too.
    pub fn replies_seen(&self, at: &str) {
        let mut inner = self.lock();
        let ids: Vec<String> =
            inner.stored.replies.iter().filter(|r| r.at.as_str() <= at).map(ReplyRecord::id).collect();
        let mut changed = false;
        for id in ids {
            let l = inner.stored.local.entry(id).or_default();
            changed |= !l.read;
            l.set_read();
        }
        if changed {
            self.save(&inner);
        }
    }

    /// The newest reply such that it and every older one are read: "Your
    /// reports" counts no reply up to it as unseen.
    pub fn replies_read_up_to(&self) -> Option<String> {
        let inner = self.lock();
        let mut replies: Vec<&ReplyRecord> = inner.stored.replies.iter().collect();
        replies.sort_by(|a, b| a.at.cmp(&b.at));
        let read = |r: &ReplyRecord| inner.stored.local.get(&r.id()).is_some_and(|l| l.read);
        replies.iter().take_while(|r| read(r)).last().map(|r| r.at.clone())
    }

    /// The keyboards connected now: those not seen before are noted.
    /// Whether any was new.
    pub fn note_keyboards(&self, keyboards: impl IntoIterator<Item = SeenKeyboard>) -> bool {
        let mut inner = self.lock();
        let mut added = false;
        for k in keyboards {
            if k.model.is_empty() || inner.stored.keyboards.contains(&k) {
                continue;
            }
            tracing::info!(model = %k.model, firmware = ?k.firmware, "inbox: keyboard noted for targeting");
            inner.stored.keyboards.push(k);
            added = true;
        }
        if added {
            let extra = inner.stored.keyboards.len().saturating_sub(MAX_SEEN);
            inner.stored.keyboards.drain(..extra);
            inner.arriving = true;
            self.save(&inner);
        }
        added
    }

    /// A report went with "Tell me when my keyboard is supported" ticked.
    pub fn note_requested(&self, name: Option<&str>, fingerprint: Option<&str>, now_ms: f64) {
        let clean = |s: Option<&str>| s.map(str::trim).filter(|s| !s.is_empty()).map(|s| doc::cut(s, 120));
        let (name, fingerprint) = (clean(name), clean(fingerprint));
        if name.is_none() && fingerprint.is_none() {
            return;
        }
        let mut inner = self.lock();
        let list = &mut inner.stored.requested;
        list.retain(|r| !(r.name == name && r.fingerprint == fingerprint));
        list.push(Requested { name, fingerprint, at_ms: now_ms });
        let extra = list.len().saturating_sub(MAX_REQUESTED);
        list.drain(..extra);
        self.save(&inner);
    }

    /// "Delete my data": the Worker deleted the survey answers, the reports
    /// and their replies; here the answers, the replies and the keyboards
    /// asked about go. The list, what was read and the settings stay.
    pub fn forget(&self) {
        let mut inner = self.lock();
        inner.stored.replies.clear();
        inner.stored.requested.clear();
        drop_local(&mut inner, |id| !id.starts_with(REPLY_PREFIX));
        for l in inner.stored.local.values_mut() {
            l.answer = None;
            l.closed = false;
        }
        self.save(&inner);
        tracing::info!("inbox: answers and replies deleted on request");
    }
}

/// Drop the kept state of messages gone from the list or expired, and of
/// replies no longer kept. Whether anything went.
fn prune(inner: &mut Inner, now_ms: f64) -> bool {
    let mut keep: std::collections::BTreeSet<String> = inner.stored.replies.iter().map(ReplyRecord::id).collect();
    // Without a list (none taken yet), nothing to compare with.
    let list = inner.doc.is_some();
    let live = |m: &&Message| m.expires_ms.is_none_or(|e| now_ms < e);
    keep.extend(inner.doc.iter().flat_map(|d| &d.messages).filter(live).map(|m| m.id.clone()));
    drop_local(inner, |id| keep.contains(id) || (!list && !id.starts_with(REPLY_PREFIX)))
}

/// Drop the kept state of the items `keep` says no to; a notification that
/// told only those goes too ([`Inbox::notices_done`]). Whether anything
/// went.
fn drop_local(inner: &mut Inner, keep: impl Fn(&str) -> bool) -> bool {
    let before = inner.stored.local.len();
    let mut tags = Vec::new();
    inner.stored.local.retain(|id, l| {
        let stays = keep(id);
        if !stays {
            tags.extend(l.notice_tag.take());
        }
        stays
    });
    tags.retain(|t| inner.stored.local.values().all(|l| l.notice_tag.as_ref() != Some(t)));
    inner.gone_tags.extend(tags);
    inner.stored.local.len() != before
}

/// Check `body` against `sig` with `key` and read it.
fn verify(key: &str, body: &str, sig: &str) -> Result<Doc, String> {
    crate::remote::check_signature(key, body, sig)?;
    doc::read(body)
}

// -------------------------------------------------------------- the app

fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as f64).unwrap_or(0.0)
}

/// Count an inbox event for usage data (nothing while it is off). A
/// message's id goes with it; a reply's doesn't (it names a report).
pub fn count(name: &str, id: &str) {
    let value = if id.starts_with(REPLY_PREFIX) { "reply" } else { id };
    crate::usage::record(|t| t.note_inbox(name, value));
}

/// Open the window on the inbox (the tray menu, a notification's click), on
/// message `id` if there is one.
pub fn open_inbox(app: &AppHandle, id: Option<&str>) {
    if let Some(inbox) = app.try_state::<Arc<Inbox>>() {
        inbox.ask_open(id, now_ms());
    }
    crate::tray::show_main(app);
    let _ = app.emit(EVENT_OPEN_PAGE, PAGE);
}

/// Tell the UI and the tray what changed, the updates that there is a new
/// version, and the notifications that something may have come or been read.
pub fn announce(app: &AppHandle, change: Change) {
    if change.tell {
        if let Err(e) = app.emit(EVENT_CHANGED, &change.payload) {
            tracing::warn!("inbox change not delivered: {e}");
        }
        crate::tray::refresh(app);
    }
    if change.update {
        if let Some(updates) = app.try_state::<Arc<crate::updates::Updates>>() {
            updates.look_soon();
        }
    }
    crate::notices::nudge(app);
}

/// "Turn off these notifications" on an announcement's notification: the
/// setting goes off, and Settings shows it. No window opens.
pub fn quiet_news(app: &AppHandle, id: &str, tag: &str) {
    let Some(inbox) = app.try_state::<Arc<Inbox>>() else { return };
    if inbox.quiet_news(id, tag, now_ms()) {
        let change = inbox.state(now_ms()).1;
        announce(app, Change { tell: true, ..change });
    }
}

/// The keyboards connected now, noted for targeting.
fn note_keyboards(app: &AppHandle, inbox: &Inbox) {
    let Some(device) = app.try_state::<Arc<crate::device::DeviceHandle>>() else { return };
    let keyboards: Vec<SeenKeyboard> = match device.snapshot.lock() {
        Ok(snap) => snap
            .keyboards
            .iter()
            .map(|k| SeenKeyboard { model: k.model_id.clone(), brand: k.vendor.clone(), firmware: k.firmware.clone() })
            .collect(),
        Err(_) => return,
    };
    if inbox.note_keyboards(keyboards) {
        announce(app, inbox.arrived(now_ms()));
    }
}

/// When something is fetched next: every `usual`; after a fetch that
/// failed, again after each of [`RETRY_AFTER`] in turn, then every `usual`
/// again (and the tries start over if that one fails too). The message
/// list, the replies (usage/mod.rs) and the notice list (remote.rs).
#[derive(Debug, Default)]
pub struct Retry {
    /// Failed fetches since the last one that reached the Worker, up to
    /// the tries of [`RETRY_AFTER`].
    failed: usize,
}

impl Retry {
    /// How long to wait after a fetch: `failed` when it didn't reach the
    /// Worker or the Worker failed (5xx).
    pub fn after(&mut self, failed: bool, usual: std::time::Duration) -> std::time::Duration {
        match RETRY_AFTER.get(self.failed).filter(|_| failed) {
            Some(wait) => {
                self.failed += 1;
                *wait
            }
            None => {
                self.failed = 0;
                usual
            }
        }
    }
}

/// The message list from the Worker, its signature not checked yet. `None`:
/// none at all, or a reply that can't be one; the usual time is soon enough
/// for the next. An error is worth trying again soon: offline, or the Worker
/// failed (5xx).
pub(crate) fn download() -> Result<Option<SignedText>, String> {
    match crate::usage::client::get_up_to("/v1/messages", MAX_LIST_REPLY) {
        Ok(r) if r.status == 200 => {
            Ok(serde_json::from_str(&r.body).map_err(|e| tracing::warn!("inbox: message list unreadable: {e}")).ok())
        }
        Ok(r) if r.status >= 500 => Err(format!("the Worker failed: {}", r.status)),
        Ok(r) => {
            tracing::debug!(status = r.status, "inbox: no message list");
            Ok(None)
        }
        // Logged as a warning where it was refused.
        Err(e) if e == crate::usage::client::TOO_LARGE => Ok(None),
        Err(e) => Err(e),
    }
}

/// Fetch the message list once. Whether it is worth trying again soon.
fn fetch(inbox: &Inbox) -> bool {
    match download() {
        Ok(list) => {
            if let Some(Err(e)) = list.map(|s| inbox.accept(&s.body, &s.sig)) {
                tracing::warn!("inbox: message list refused: {e}");
            }
            false
        }
        Err(e) => {
            tracing::debug!("inbox: message list not fetched ({e})");
            true
        }
    }
}

/// Note the keyboards seen, and fetch the message list a little after start
/// and every 6 hours, sooner again after a failure ([`Retry`]; offline, the
/// kept one stays).
pub fn start(app: &AppHandle, inbox: Arc<Inbox>) {
    {
        let (app2, inbox) = (app.clone(), inbox.clone());
        app.listen_any(crate::device::EVENT_KEYBOARDS_CHANGED, move |_| note_keyboards(&app2, &inbox));
    }
    let app = app.clone();
    let spawned = std::thread::Builder::new().name("messages".into()).spawn(move || {
        std::thread::sleep(FIRST_FETCH_AFTER);
        let mut retry = Retry::default();
        loop {
            note_keyboards(&app, &inbox);
            let failed = fetch(&inbox);
            announce(&app, inbox.arrived(now_ms()));
            std::thread::sleep(retry.after(failed, FETCH_EVERY));
        }
    });
    if let Err(e) = spawned {
        tracing::warn!("messages thread not started: {e}");
    }
}
