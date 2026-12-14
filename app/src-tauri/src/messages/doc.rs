//! The signed message list as it is read (plan gelen-kutusu §2).
//!
//! Read leniently forward, strictly where it matters:
//!
//! * a field this version doesn't know is left out, at every level, so a
//!   later document still reads here;
//! * a message this version can't read (no id, no title, a date it can't
//!   parse) is left out, and the others still show;
//! * a message type it doesn't know shows as a plain message
//!   ([`InboxKind::Other`]: title and text, no buttons, no survey);
//! * a button whose `do` it doesn't know, or that leads anywhere but the
//!   project's own pages, is left out;
//! * a target field it doesn't know, or one it can't read, hides the
//!   message: a narrowly aimed message must not reach everyone by mistake.

use super::InboxKind;
use serde::Deserialize;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// The most a document may be, its messages and their texts (§2 "Sınırlar";
/// sign.mjs refuses more, the app cuts what is over).
pub const MAX_DOC_BYTES: usize = 256 * 1024;
pub const MAX_MESSAGES: usize = 50;
pub const MAX_TITLE: usize = 120;
pub const MAX_BODY: usize = 4000;
const MAX_LABEL: usize = MAX_TITLE;
const MAX_QUESTION: usize = 300;
const MAX_ACTIONS: usize = 4;
/// A survey's options, at most (the Worker takes no more).
pub const MAX_OPTIONS: usize = 10;

/// The two addresses a `url:` button may lead to.
pub const URL_PREFIXES: [&str; 2] =
    ["https://cebersaban44-rgb.github.io/keymotion/", "https://github.com/cebersaban44-rgb/keymotion"];

/// A text in each language it was written in (`en` and `tr` always, as
/// sign.mjs checks).
pub type Texts = BTreeMap<String, String>;

/// The text in `lang`, else English, else any language written; `None`
/// when there is none.
pub fn pick(texts: &Texts, lang: &str) -> Option<String> {
    let usable = |s: &&String| !s.trim().is_empty();
    texts
        .get(lang)
        .filter(usable)
        .or_else(|| texts.get("en").filter(usable))
        .or_else(|| texts.values().find(usable))
        .cloned()
}

/// `s` cut to `max` characters.
pub fn cut(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

/// A time in the document (RFC 3339), as ms since 1970.
pub fn time_ms(s: &str) -> Option<f64> {
    s.parse::<jiff::Timestamp>().ok().map(|t| t.as_millisecond() as f64)
}

/// The list, once its signature and kind were checked.
#[derive(Debug, Clone, PartialEq)]
pub struct Doc {
    /// RFC 3339: a document older than the one kept is refused.
    pub issued: String,
    pub issued_ms: f64,
    pub messages: Vec<Message>,
}

/// One message, as far as this version reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub id: String,
    pub kind: InboxKind,
    pub important: bool,
    pub published_ms: f64,
    pub expires_ms: Option<f64>,
    pub title: Texts,
    pub body: Texts,
    /// Only the buttons this version may show ([`action`]).
    pub actions: Vec<Action>,
    /// `None`: a target this version can't read; the message is not shown.
    pub target: Option<Target>,
    pub survey: Option<Survey>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Action {
    pub label: Texts,
    pub action: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, serde::Serialize, ts_rs::TS)]
#[serde(rename_all = "lowercase")]
#[ts(export, rename = "InboxSurveyKind")]
pub enum SurveyKind {
    /// One option.
    Single,
    /// One or more options.
    Multi,
    /// A score from 1 to 5 (the options are "1"…"5").
    Scale,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Survey {
    pub question: Texts,
    pub kind: SurveyKind,
    /// Id and label.
    pub options: Vec<(String, Texts)>,
    /// A comment may go with the answer.
    pub comment: bool,
    pub closes_ms: Option<f64>,
}

/// Who a message is for (§2 "Hedefleme"): every field must match, any one
/// value of a field is enough, an empty field is everyone.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Target {
    /// Model ids of keyboards seen on this PC.
    pub models: Vec<String>,
    /// Their brands (`KeyboardInfo::vendor`).
    pub brands: Vec<String>,
    /// Their firmware as people read it ("1.06").
    pub firmware: Vec<String>,
    /// A semver range the app's version is in (`>=1.4.0`).
    pub app: Option<String>,
    /// The UI's language.
    pub languages: Vec<String>,
    /// `store` or `github`.
    pub channel: Vec<String>,
    /// Keyboards this PC asked to hear about ("Tell me when my keyboard is
    /// supported"): their fingerprint (or its first 10 characters) or the
    /// name sent with the report.
    pub requested: Vec<String>,
}

/// Read a signed message list (its signature already checked).
pub fn read(body: &str) -> Result<Doc, String> {
    if body.len() > MAX_DOC_BYTES {
        return Err("message list too large".into());
    }
    crate::remote::check_kind(body, crate::remote::KIND_MESSAGES)?;
    #[derive(Deserialize)]
    struct Raw {
        v: u8,
        issued: String,
        #[serde(default)]
        messages: Option<Vec<Value>>,
    }
    let raw: Raw = serde_json::from_str(body).map_err(|e| e.to_string())?;
    let issued_ms = time_ms(&raw.issued).filter(|_| raw.v == 1).ok_or("unknown document")?;
    let mut messages: Vec<Message> = Vec::new();
    for v in raw.messages.unwrap_or_default().iter().take(MAX_MESSAGES) {
        match message(v) {
            Some(m) if messages.iter().any(|o| o.id == m.id) => tracing::warn!(id = %m.id, "inbox: message twice"),
            Some(m) => messages.push(m),
            None => tracing::warn!("inbox: a message this version can't read"),
        }
    }
    Ok(Doc { issued: raw.issued, issued_ms, messages })
}

/// A message's id: lower-case letters, digits and `-`, a letter or digit
/// first, at most 80 (the date first, by custom: `2026-12-15-tip-profiles`;
/// sign.mjs and the Worker's `MESSAGE_ID`, which takes survey answers for
/// no other). The ids the app makes itself have a `:` (`reply:3:…`), so
/// none in the document can be taken for one.
pub fn valid_id(id: &str) -> bool {
    let lower = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    (1..=80).contains(&id.len()) && id.starts_with(lower) && id.chars().all(|c| lower(c) || c == '-')
}

fn message(v: &Value) -> Option<Message> {
    #[derive(Deserialize)]
    struct Raw {
        id: String,
        #[serde(rename = "type")]
        kind: String,
        #[serde(default)]
        priority: Option<String>,
        published: String,
        #[serde(default)]
        expires: Option<String>,
        title: Texts,
        #[serde(default)]
        body: Option<Texts>,
        #[serde(default)]
        actions: Option<Vec<Value>>,
        #[serde(default)]
        target: Option<Value>,
        #[serde(default)]
        survey: Option<Value>,
    }
    let raw = Raw::deserialize(v).ok()?;
    if !valid_id(&raw.id) {
        return None;
    }
    let published_ms = time_ms(&raw.published)?;
    let expires_ms = match raw.expires.as_deref() {
        None => None,
        Some(e) => Some(time_ms(e)?),
    };
    let kind = InboxKind::of_type(&raw.kind);
    let title: Texts = raw.title.into_iter().map(|(k, v)| (k, cut(&v, MAX_TITLE))).collect();
    pick(&title, "en")?;
    let body = raw.body.unwrap_or_default().into_iter().map(|(k, v)| (k, cut(&v, MAX_BODY))).collect();
    // A message of a type this version doesn't know: title and text only.
    let plain = kind == InboxKind::Other;
    let actions = if plain {
        Vec::new()
    } else {
        raw.actions.unwrap_or_default().iter().filter_map(|a| action(a, false)).take(MAX_ACTIONS).collect()
    };
    let survey = if plain { None } else { raw.survey.as_ref().and_then(survey) };
    Some(Message {
        id: raw.id,
        kind,
        important: raw.priority.as_deref() == Some("important"),
        published_ms,
        expires_ms,
        title,
        body,
        actions,
        target: target(raw.target.as_ref()),
        survey,
    })
}

/// A button, if this version may show it: its label and a `do` from the
/// allow-list (§2 "Eylemler"). `report:` only on the reply items the app
/// makes itself (`local`): the document is the same for everyone.
pub fn action(v: &Value, local: bool) -> Option<Action> {
    #[derive(Deserialize)]
    struct Raw {
        label: Texts,
        #[serde(rename = "do")]
        action: String,
    }
    let raw = Raw::deserialize(v).ok()?;
    let label: Texts = raw.label.into_iter().map(|(k, v)| (k, cut(&v, MAX_LABEL))).collect();
    pick(&label, "en")?;
    allowed(&raw.action, local).then_some(Action { label, action: raw.action })
}

/// Whether a button's `do` is one this version may show.
pub fn allowed(action: &str, local: bool) -> bool {
    // sign.mjs `PAGE`: `settings`, `settings/about`.
    let page_id = |s: &str| {
        let lower = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
        (1..=64).contains(&s.len()) && s.starts_with(lower) && s.chars().all(|c| lower(c) || "-/".contains(c))
    };
    match action.split_once(':') {
        None => matches!(action, "guide" | "update"),
        Some(("page", page)) => page_id(page),
        Some(("report", id)) => local && (1..=20).contains(&id.len()) && id.chars().all(|c| c.is_ascii_digit()),
        Some(("url", url)) => url_allowed(url),
        Some(_) => false,
    }
}

/// A `url:` button's address: under one of [`URL_PREFIXES`], and one the
/// app opens (notify.rs `project_page`: no `..`, plain characters).
pub fn url_allowed(url: &str) -> bool {
    let under = URL_PREFIXES.iter().any(|p| {
        url.strip_prefix(p).is_some_and(|rest| p.ends_with('/') || rest.is_empty() || rest.starts_with(['/', '#']))
    });
    under && crate::notify::project_page(url)
}

fn survey(v: &Value) -> Option<Survey> {
    #[derive(Deserialize)]
    struct RawOption {
        id: String,
        label: Texts,
    }
    #[derive(Deserialize)]
    struct Raw {
        question: Texts,
        kind: SurveyKind,
        #[serde(default)]
        options: Option<Vec<Value>>,
        #[serde(default)]
        comment: Option<bool>,
        #[serde(default)]
        closes: Option<String>,
    }
    let raw = Raw::deserialize(v).ok()?;
    let question: Texts = raw.question.into_iter().map(|(k, v)| (k, cut(&v, MAX_QUESTION))).collect();
    pick(&question, "en")?;
    let closes_ms = match raw.closes.as_deref() {
        None => None,
        Some(c) => Some(time_ms(c)?),
    };
    let option_id = |s: &str| {
        (1..=40).contains(&s.len()) && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    };
    let mut options: Vec<(String, Texts)> = Vec::new();
    for o in raw.options.unwrap_or_default() {
        let Ok(o) = RawOption::deserialize(&o) else { continue };
        let label: Texts = o.label.into_iter().map(|(k, v)| (k, cut(&v, MAX_LABEL))).collect();
        if option_id(&o.id) && pick(&label, "en").is_some() && !options.iter().any(|(id, _)| *id == o.id) {
            options.push((o.id, label));
        }
    }
    options.truncate(MAX_OPTIONS);
    if raw.kind == SurveyKind::Scale && options.is_empty() {
        options = (1..=5).map(|n| (n.to_string(), Texts::from([("en".to_string(), n.to_string())]))).collect();
    }
    if options.is_empty() {
        return None;
    }
    Some(Survey { question, kind: raw.kind, options, comment: raw.comment.unwrap_or(false), closes_ms })
}

/// The target fields this version knows.
const TARGET_FIELDS: [&str; 7] = ["models", "brands", "firmware", "app", "languages", "channel", "requested"];

/// Read a message's target; `None` (the message is not shown) when it
/// holds a field this version doesn't know or one it can't read. No target
/// at all is everyone.
pub fn target(v: Option<&Value>) -> Option<Target> {
    let map: &Map<String, Value> = match v {
        None | Some(Value::Null) => return Some(Target::default()),
        Some(Value::Object(m)) => m,
        Some(_) => return None,
    };
    if let Some(unknown) = map.keys().find(|k| !TARGET_FIELDS.contains(&k.as_str())) {
        tracing::debug!(field = %unknown, "inbox: a target field this version doesn't know; message hidden");
        return None;
    }
    // A list of words: null and [] are everyone; one word stands for a list of one.
    let list = |name: &str| -> Option<Vec<String>> {
        match map.get(name) {
            None | Some(Value::Null) => Some(Vec::new()),
            Some(Value::String(s)) if s.trim().is_empty() => Some(Vec::new()),
            Some(Value::String(s)) => Some(vec![s.trim().to_string()]),
            Some(Value::Array(a)) => a.iter().map(|v| v.as_str().map(|s| s.trim().to_string())).collect(),
            Some(_) => None,
        }
    };
    let app = match map.get("app") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if s.trim().is_empty() => None,
        Some(Value::String(s)) => Some(s.trim().to_string()),
        Some(_) => return None,
    };
    Some(Target {
        models: list("models")?,
        brands: list("brands")?,
        firmware: list("firmware")?,
        app,
        languages: list("languages")?,
        channel: list("channel")?,
        requested: list("requested")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn doc(messages: Value) -> String {
        json!({ "v": 1, "kind": "messages", "issued": "2026-12-15T10:00:00Z", "messages": messages }).to_string()
    }

    fn news(id: &str) -> Value {
        json!({
            "id": id, "type": "news", "priority": "normal",
            "published": "2026-12-15T10:00:00Z", "expires": null,
            "title": { "en": "Profiles", "tr": "Profiller" },
            "body": { "en": "Text", "tr": "Metin" }
        })
    }

    #[test]
    fn the_plans_example_reads() {
        let body = json!({
          "v": 1, "kind": "messages", "issued": "2026-12-15T10:00:00Z",
          "messages": [{
              "id": "2026-12-15-tip-profiles", "type": "news", "priority": "normal",
              "published": "2026-12-15T10:00:00Z", "expires": null,
              "title": { "en": "Profiles", "tr": "Profiller", "ru": "Профили", "zh-CN": "配置" },
              "body":  { "en": "Line one.\n\nLine two.", "tr": "Bir.\n\nİki." },
              "actions": [ { "label": { "en": "Open Profiles", "tr": "Profillere git" }, "do": "page:profiles" } ],
              "target": { "models": [], "brands": [], "firmware": [], "app": ">=1.4.0", "languages": [], "channel": null, "requested": [] },
              "survey": {
                "question": { "en": "Which?", "tr": "Hangisi?" }, "kind": "single",
                "options": [ { "id": "weather", "label": { "en": "Weather", "tr": "Hava" } } ],
                "comment": true, "closes": "2026-12-21T23:59:59Z"
              }
          }]
        })
        .to_string();
        let d = read(&body).expect("reads");
        assert_eq!(d.issued, "2026-12-15T10:00:00Z");
        let m = &d.messages[0];
        assert_eq!(m.kind, InboxKind::News);
        assert!(!m.important);
        assert_eq!(pick(&m.title, "zh-CN").as_deref(), Some("配置"));
        assert_eq!(pick(&m.body, "ru").as_deref(), Some("Line one.\n\nLine two."), "no Russian: English");
        assert_eq!(m.actions[0].action, "page:profiles");
        let t = m.target.as_ref().unwrap();
        assert_eq!(t.app.as_deref(), Some(">=1.4.0"));
        assert!(t.models.is_empty() && t.channel.is_empty());
        let s = m.survey.as_ref().unwrap();
        assert_eq!((s.kind, s.comment, s.options.len()), (SurveyKind::Single, true, 1));
        assert_eq!(s.closes_ms, time_ms("2026-12-21T23:59:59Z"));
    }

    /// The signing tool's own example (tools/inbox/messages.example.json),
    /// signed as it is: what sign.mjs takes, the app reads whole.
    #[test]
    fn the_signing_tools_example_reads_whole() {
        let example: Value =
            serde_json::from_str(include_str!("../../../../tools/inbox/messages.example.json")).expect("JSON");
        let d = read(&example.to_string()).expect("reads");
        let given = example["messages"].as_array().unwrap();
        assert_eq!(d.messages.len(), given.len(), "no message left out");
        for (m, raw) in d.messages.iter().zip(given) {
            assert_eq!(m.id, raw["id"].as_str().unwrap());
            assert_ne!(m.kind, InboxKind::Other, "{}", m.id);
            assert!(m.target.is_some(), "{}: its target reads", m.id);
            let actions = raw["actions"].as_array().map_or(0, Vec::len);
            assert_eq!(m.actions.len(), actions, "{}: every button kept", m.id);
            assert_eq!(m.survey.is_some(), !raw["survey"].is_null(), "{}", m.id);
        }
    }

    #[test]
    fn unknown_fields_are_left_out_at_every_level() {
        let body = json!({
            "v": 1, "kind": "messages", "issued": "2026-12-15T10:00:00Z", "later": { "x": 1 },
            "messages": [{
                "id": "a", "type": "news", "published": "2026-12-15T10:00:00Z", "colour": "red",
                "title": { "en": "A", "tr": "A", "de": "A" },
                "actions": [ { "label": { "en": "Go" }, "do": "update", "icon": "x" } ],
                "survey": { "question": { "en": "Q" }, "kind": "multi", "max": 2,
                            "options": [ { "id": "x", "label": { "en": "X" }, "hint": "h" } ] }
            }]
        })
        .to_string();
        let d = read(&body).expect("reads");
        assert_eq!(d.messages.len(), 1);
        assert_eq!(d.messages[0].actions.len(), 1);
        assert_eq!(d.messages[0].survey.as_ref().unwrap().options[0].0, "x");
        assert!(d.messages[0].body.is_empty(), "no text is allowed");
    }

    #[test]
    fn a_message_it_cant_read_is_left_out_and_the_others_show() {
        let bad = [
            json!({ "type": "news", "published": "2026-12-15T10:00:00Z", "title": { "en": "No id" } }),
            json!({ "id": "x y", "type": "news", "published": "2026-12-15T10:00:00Z", "title": { "en": "Space" } }),
            json!({ "id": "reply:1:2", "type": "news", "published": "2026-12-15T10:00:00Z", "title": { "en": "Ours" } }),
            json!({ "id": "Tip_1", "type": "news", "published": "2026-12-15T10:00:00Z", "title": { "en": "Case" } }),
            json!({ "id": "-tip", "type": "news", "published": "2026-12-15T10:00:00Z", "title": { "en": "Dash" } }),
            json!({ "id": "b", "type": "news", "published": "yesterday", "title": { "en": "Date" } }),
            json!({ "id": "c", "type": "news", "published": "2026-12-15T10:00:00Z", "title": { "en": " " } }),
            json!({ "id": "d", "type": "news", "published": "2026-12-15T10:00:00Z", "title": { "en": 1 } }),
            json!({ "id": "e", "type": "news", "published": "2026-12-15T10:00:00Z", "expires": "soon", "title": { "en": "E" } }),
            json!("not a message"),
        ];
        let mut all: Vec<Value> = bad.to_vec();
        all.push(news("good"));
        all.push(news("good"));
        let d = read(&doc(Value::Array(all))).unwrap();
        assert_eq!(d.messages.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["good"], "and only once");
    }

    #[test]
    fn a_document_of_another_kind_or_none_is_refused() {
        for body in [
            r#"{"v":1,"issued":"2026-12-15T10:00:00Z","messages":[]}"#,
            r#"{"v":1,"kind":"inbox","issued":"2026-12-15T10:00:00Z","messages":[]}"#,
            r#"{"v":1,"kind":"recognition","issued":"2026-12-15T10:00:00Z"}"#,
            r#"{"v":1,"kind":"Messages","issued":"2026-12-15T10:00:00Z"}"#,
            r#"{"v":1,"kind":null,"issued":"2026-12-15T10:00:00Z"}"#,
            // Its own kind, holding another kind's fields.
            r#"{"v":1,"kind":"messages","issued":"2026-12-15T10:00:00Z","pause":[]}"#,
            r#"{"v":1,"kind":"messages","issued":"2026-12-15T10:00:00Z","usb":[]}"#,
            // Not a version or a time this app reads.
            r#"{"v":2,"kind":"messages","issued":"2026-12-15T10:00:00Z"}"#,
            r#"{"v":1,"kind":"messages","issued":"today"}"#,
            r#"{"v":1,"kind":"messages","issued":"2026-12-15T10:00:00Z","messages":{}}"#,
        ] {
            assert!(read(body).is_err(), "{body}");
        }
        let empty = read(r#"{"v":1,"kind":"messages","issued":"2026-12-15T10:00:00Z"}"#).expect("no messages");
        assert!(empty.messages.is_empty());
        let huge = doc(json!([{ "id": "a", "type": "news", "published": "2026-12-15T10:00:00Z",
                                 "title": { "en": "x".repeat(MAX_DOC_BYTES) } }]));
        assert!(read(&huge).is_err(), "over 256 KiB");
    }

    #[test]
    fn limits_cut_what_is_over() {
        let many: Vec<Value> = (0..60).map(|i| news(&format!("m{i}"))).collect();
        assert_eq!(read(&doc(Value::Array(many))).unwrap().messages.len(), MAX_MESSAGES);
        let long = json!([{ "id": "a", "type": "news", "published": "2026-12-15T10:00:00Z",
                            "title": { "en": "ş".repeat(200) }, "body": { "en": "b".repeat(5000) } }]);
        let m = &read(&doc(long)).unwrap().messages[0];
        assert_eq!(m.title["en"].chars().count(), MAX_TITLE);
        assert_eq!(m.body["en"].chars().count(), MAX_BODY);
    }

    #[test]
    fn an_unknown_type_becomes_a_plain_message() {
        let m = message(&json!({
            "id": "a", "type": "poll-v2", "priority": "important", "published": "2026-12-15T10:00:00Z",
            "title": { "en": "T", "tr": "T" }, "body": { "en": "B", "tr": "B" },
            "actions": [ { "label": { "en": "Go" }, "do": "update" } ],
            "survey": { "question": { "en": "Q" }, "kind": "single", "options": [ { "id": "x", "label": { "en": "X" } } ] }
        }))
        .unwrap();
        assert_eq!(m.kind, InboxKind::Other);
        assert!(m.actions.is_empty() && m.survey.is_none(), "title and text only");
        assert_eq!(pick(&m.body, "tr").as_deref(), Some("B"));
        for (t, k) in [
            ("reply", InboxKind::Reply),
            ("support", InboxKind::Support),
            ("news", InboxKind::News),
            ("survey", InboxKind::Survey),
            ("alert", InboxKind::Alert),
            ("invite", InboxKind::Invite),
            ("other", InboxKind::Other),
            ("News", InboxKind::Other),
        ] {
            assert_eq!(InboxKind::of_type(t), k, "{t}");
        }
    }

    #[test]
    fn only_allowed_buttons_stay() {
        for ok in [
            "page:profiles",
            "page:inbox",
            "page:settings/about",
            "guide",
            "update",
            "url:https://cebersaban44-rgb.github.io/keymotion/tr/guide/inbox/",
            "url:https://cebersaban44-rgb.github.io/keymotion/",
            "url:https://github.com/cebersaban44-rgb/keymotion",
            "url:https://github.com/cebersaban44-rgb/keymotion/releases/tag/v1.4.0",
            "url:https://github.com/cebersaban44-rgb/keymotion#readme",
        ] {
            assert!(allowed(ok, false), "{ok}");
        }
        for no in [
            "",
            "page:",
            "page:Profiles",
            "page:../settings",
            "page:/settings",
            "page:-x",
            "guides",
            "update:now",
            "report:3",
            "url:https://example.com/",
            "url:http://cebersaban44-rgb.github.io/keymotion/",
            "url:https://cebersaban44-rgb.github.io/keymotion.example.com/",
            "url:https://cebersaban44-rgb.github.io/other/",
            "url:https://github.com/cebersaban44-rgb/keymotion-evil",
            "url:https://github.com/cebersaban44-rgb/keymotionx/",
            "url:https://github.com/cebersaban44-rgb/keymotion/../../x",
            "url:https://github.com/cebersaban44-rgb/keymotion/\" onclick=",
            "url:https://github.com/cebersaban44-rgb/keymotion/issues?q=1",
            "url:file:///C:/Windows/System32/calc.exe",
            "run:calc.exe",
            "javascript:alert(1)",
        ] {
            assert!(!allowed(no, false), "{no}");
        }
        assert!(allowed("report:3", true), "on the app's own reply items");
        assert!(!allowed("report:x", true) && !allowed("report:", true));
        // In a message: the rest of the buttons stay.
        let m = message(&json!({
            "id": "a", "type": "news", "published": "2026-12-15T10:00:00Z", "title": { "en": "T" },
            "actions": [
                { "label": { "en": "Bad" }, "do": "url:https://example.com/" },
                { "label": { "en": "Good" }, "do": "guide" },
                { "label": { "en": " " }, "do": "update" },
                { "do": "update" }
            ]
        }))
        .unwrap();
        assert_eq!(m.actions.iter().map(|a| a.action.as_str()).collect::<Vec<_>>(), ["guide"]);
    }

    #[test]
    fn surveys_read_their_options_and_a_scale_gets_its_own() {
        let s = survey(&json!({ "question": { "en": "How?" }, "kind": "scale" })).unwrap();
        assert_eq!(s.options.iter().map(|o| o.0.as_str()).collect::<Vec<_>>(), ["1", "2", "3", "4", "5"]);
        assert!(!s.comment && s.closes_ms.is_none());
        let s = survey(&json!({ "question": { "en": "Q" }, "kind": "multi", "options": [
            { "id": "ok", "label": { "en": "OK" } },
            { "id": "Bad Id", "label": { "en": "X" } },
            { "id": "ok", "label": { "en": "Again" } },
            { "id": "nolabel", "label": {} }
        ] }))
        .unwrap();
        assert_eq!(s.options.len(), 1);
        assert!(survey(&json!({ "question": { "en": "Q" }, "kind": "single", "options": [] })).is_none());
        assert!(survey(&json!({ "question": { "en": "Q" }, "kind": "ranking", "options": [] })).is_none());
        assert!(survey(&json!({ "question": { "en": "Q" }, "kind": "scale", "closes": "never" })).is_none());
        let many: Vec<Value> = (0..12).map(|i| json!({ "id": format!("o{i}"), "label": { "en": "x" } })).collect();
        let s = survey(&json!({ "question": { "en": "Q" }, "kind": "multi", "options": many })).unwrap();
        assert_eq!(s.options.len(), MAX_OPTIONS);
    }

    #[test]
    fn targets_read_and_an_unknown_field_hides_the_message() {
        assert_eq!(target(None), Some(Target::default()), "no target: everyone");
        assert_eq!(target(Some(&Value::Null)), Some(Target::default()));
        let t =
            target(Some(&json!({ "models": ["ajazz-ak980-pro"], "channel": "store", "app": "", "languages": "tr" })))
                .unwrap();
        assert_eq!(t.models, ["ajazz-ak980-pro"]);
        assert_eq!(t.channel, ["store"]);
        assert_eq!(t.languages, ["tr"]);
        assert_eq!(t.app, None);
        assert_eq!(target(Some(&json!({ "countries": ["PL"] }))), None, "a field this version doesn't know");
        assert_eq!(target(Some(&json!({ "models": [], "os": null }))), None, "even empty");
        assert_eq!(target(Some(&json!({ "models": [1] }))), None, "a field it can't read");
        assert_eq!(target(Some(&json!({ "app": [">=1.4.0"] }))), None);
        assert_eq!(target(Some(&json!(["models"]))), None);
        let m = message(&json!({ "id": "a", "type": "news", "published": "2026-12-15T10:00:00Z",
                                  "title": { "en": "T" }, "target": { "region": "EU" } }))
        .unwrap();
        assert_eq!(m.target, None, "the message reads, and is not shown");
    }

    #[test]
    fn texts_fall_back_to_english() {
        let t: Texts = [("en", "Hi"), ("tr", "Selam"), ("ru", "")].map(|(k, v)| (k.to_string(), v.to_string())).into();
        assert_eq!(pick(&t, "tr").as_deref(), Some("Selam"));
        assert_eq!(pick(&t, "ru").as_deref(), Some("Hi"), "an empty text is none");
        assert_eq!(pick(&t, "zh-CN").as_deref(), Some("Hi"));
        let only_tr: Texts = [("tr".to_string(), "Selam".to_string())].into();
        assert_eq!(pick(&only_tr, "en").as_deref(), Some("Selam"));
        assert_eq!(pick(&Texts::new(), "en"), None);
    }
}
