use super::*;
use crate::usage::{MyReply, MyReport};
use serde_json::{json, Value};
use std::cell::RefCell;

// A throwaway key made only for these tests (not the real one), and
// message lists signed with it.
const TEST_KEY: &str = "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEl2G6l9tEMlGoyIm5dyox7tb9+pShTiiU2ewM4pQUGCe2Lb7EsFceFgw7t6bIQzunJWUcb82wdoZ0nDVkHi0nxw==";
const OLD_BODY: &str = r#"{"v":1,"kind":"messages","issued":"2026-12-14T10:00:00Z","messages":[{"id":"old","type":"news","published":"2026-12-14T10:00:00Z","title":{"en":"Old","tr":"Eski"}}]}"#;
const OLD_SIG: &str = "6LYzvAAPzOnIOtg6nkbHNV8b+i2rPrIcvXkj89UeOMYhNMdgZiIGQBNHhszcMo79ng0MmhSWjhaDbfZ1+H0Erw==";
const FIRST_BODY: &str = r#"{"v":1,"kind":"messages","issued":"2026-12-15T10:00:00Z","messages":[{"id":"2026-12-15-news","type":"news","priority":"normal","published":"2026-12-15T10:00:00Z","expires":null,"title":{"en":"Profiles","tr":"Profiller"},"body":{"en":"Text","tr":"Metin"},"actions":[{"label":{"en":"Open Profiles","tr":"Profillere git"},"do":"page:profiles"}],"target":{"models":[],"app":">=1.4.0"}}]}"#;
const FIRST_SIG: &str = "f9BGNquetBd0bdaUI+j97YIBLWG73banU5g1e6Cr+xiHJBq06f2JX+DuJxxtxJYOtlBkkw4UI62dZKlvfbf6uA==";
const SECOND_BODY: &str = r#"{"v":1,"kind":"messages","issued":"2026-12-16T10:00:00Z","messages":[{"id":"2026-12-16-alert","type":"alert","priority":"important","published":"2026-12-16T10:00:00Z","title":{"en":"Update now","tr":"Hemen güncelleyin"},"body":{"en":"A fix.","tr":"Bir düzeltme."},"actions":[{"label":{"en":"Update","tr":"Güncelle"},"do":"update"}]}]}"#;
const SECOND_SIG: &str = "G4nLbWqKvYtrrnSeruGKlWxa/mlRwRCvNy2pvJIUufDsYASRI8h64RPeVg86IyJiYkP1tYI8V8dE1QnWR4I0bA==";
/// Signed with the same key, newer, but the notice list.
const INBOX_KIND_BODY: &str = r#"{"v":1,"kind":"inbox","issued":"2026-12-17T10:00:00Z","pause":[]}"#;
const INBOX_KIND_SIG: &str = "iE4cp3bcEi8foxGlA5zotmHV8QRPYO0F7NCgBIlAFbJQ4V7cd/mhYNUps1FmTB45q15zncjnGRbZ2pgcGWx/lw==";
/// Signed with the same key, newer, but naming no kind.
const NO_KIND_BODY: &str = r#"{"v":1,"issued":"2026-12-17T10:00:00Z","messages":[]}"#;
const NO_KIND_SIG: &str = "CHvxFHl8ZYHHvQ/YiyFO0+jwXNQuUhbcY9GCe76Iw8aVNEzoLrkHFFAmthnR60kiBGbO5Ax937w4wz8sN4kTDw==";

/// 2026-12-20, after every message here was published.
const NOW: f64 = 1_797_724_800_000.0;

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("km-inbox-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// An inbox of version 1.4.0 from GitHub, in Turkish, in its own folder.
fn inbox(name: &str) -> Inbox {
    let i = Inbox::open_with(Some(folder(name)), TEST_KEY, "1.4.0", "github");
    i.set_lang("tr");
    i
}

impl Inbox {
    /// Take a list without a signature (what it holds is the test).
    fn take_unsigned(&self, messages: Value) {
        let body = json!({ "v": 1, "kind": "messages", "issued": "2026-12-15T10:00:00Z", "messages": messages });
        self.lock().doc = Some(doc::read(&body.to_string()).expect("a message list"));
    }

    fn ids(&self) -> Vec<String> {
        self.state(NOW).0.items.into_iter().map(|i| i.id).collect()
    }

    fn item(&self, id: &str) -> InboxItem {
        self.state(NOW).0.items.into_iter().find(|i| i.id == id).expect(id)
    }
}

fn message(id: &str, kind: &str, published: &str) -> Value {
    json!({
        "id": id, "type": kind, "published": published,
        "title": { "en": format!("{id} title"), "tr": format!("{id} başlık") },
        "body": { "en": "Text", "tr": "Metin" }
    })
}

fn with(mut m: Value, field: &str, value: Value) -> Value {
    m[field] = value;
    m
}

fn survey(id: &str, kind: &str, closes: Option<&str>) -> Value {
    with(
        message(id, "survey", "2026-12-16T10:00:00Z"),
        "survey",
        json!({
            "question": { "en": "Which?", "tr": "Hangisi?" }, "kind": kind, "comment": true, "closes": closes,
            "options": [ { "id": "weather", "label": { "en": "Weather", "tr": "Hava" } },
                         { "id": "music", "label": { "en": "Music", "tr": "Müzik" } } ]
        }),
    )
}

/// The settings before announcements could be told as notifications too.
fn settings(announcements: InboxAnnouncements, windows_notice: bool) -> InboxSettings {
    InboxSettings { announcements, windows_notice, news_notice: None }
}

/// Announcements told as notifications too, or not (answered).
fn news_notice(on: bool) -> InboxSettings {
    InboxSettings { news_notice: Some(on), ..InboxSettings::default() }
}

fn ok() -> Result<HttpReply, String> {
    Ok(HttpReply { status: 200, body: r#"{"ok":true}"#.into() })
}

#[test]
fn a_signed_list_is_taken_and_its_texts_are_in_the_language_asked() {
    let i = inbox("signed");
    assert_eq!(i.accept(FIRST_BODY, FIRST_SIG), Ok(true));
    let item = i.item("2026-12-15-news");
    assert_eq!(item.title, "Profiller");
    assert_eq!(item.body, "Metin");
    assert_eq!(item.kind, InboxKind::News);
    assert_eq!(item.actions, [InboxAction { label: "Profillere git".into(), action: "page:profiles".into() }]);
    assert_eq!(item.published_ms, doc::time_ms("2026-12-15T10:00:00Z").unwrap());
    assert!(!item.read && item.survey.is_none() && item.report_id.is_none());
    i.set_lang("ru");
    assert_eq!(i.item("2026-12-15-news").title, "Profiles", "no Russian: English");
    i.set_lang("<script>");
    assert_eq!(i.lock().lang(), "en", "not a language tag");
}

#[test]
fn a_bad_signature_another_kind_or_an_older_list_keeps_the_one_kept() {
    let i = inbox("refused");
    assert_eq!(i.accept(FIRST_BODY, FIRST_SIG), Ok(true));
    // A changed word, another signature, no signature.
    let changed = FIRST_BODY.replace("Profiles", "Profilez");
    assert!(i.accept(&changed, FIRST_SIG).is_err());
    assert!(i.accept(SECOND_BODY, FIRST_SIG).is_err());
    assert!(i.accept(SECOND_BODY, "not base64!").is_err());
    // Signed with the real key's place taken by another: refused.
    let real = Inbox::open_with(None, crate::remote::PUBLIC_KEY, "1.4.0", "github");
    assert!(real.accept(FIRST_BODY, FIRST_SIG).is_err(), "another key's signature");
    // Signed and newer, but not a message list.
    let e = i.accept(INBOX_KIND_BODY, INBOX_KIND_SIG).unwrap_err();
    assert!(e.contains("\"inbox\""), "{e}");
    let e = i.accept(NO_KIND_BODY, NO_KIND_SIG).unwrap_err();
    assert!(e.contains("names no kind"), "{e}");
    // Signed, but older; the same one again.
    assert_eq!(i.accept(OLD_BODY, OLD_SIG), Ok(false));
    assert_eq!(i.accept(FIRST_BODY, FIRST_SIG), Ok(false));
    assert_eq!(i.ids(), ["2026-12-15-news"], "the list kept stays");
    // A newer one replaces it.
    assert_eq!(i.accept(SECOND_BODY, SECOND_SIG), Ok(true));
    assert_eq!(i.ids(), ["2026-12-16-alert"]);
    assert_eq!(i.accept(FIRST_BODY, FIRST_SIG), Ok(false), "never back to an older one");
}

#[test]
fn the_list_and_what_was_done_survive_a_restart_and_are_checked_again() {
    let i = inbox("restart");
    i.accept(SECOND_BODY, SECOND_SIG).unwrap();
    i.mark("2026-12-16-alert", true);
    i.set_settings(settings(InboxAnnouncements::Off, false), NOW);
    let dir = i.dir.clone();
    drop(i);
    let again = Inbox::open_with(dir.clone(), TEST_KEY, "1.4.0", "github");
    let state = again.state(NOW).0;
    assert_eq!(state.items.len(), 1);
    assert!(state.items[0].read);
    assert_eq!(state.items[0].title, "Hemen güncelleyin", "the language too");
    assert_eq!(state.settings.announcements, InboxAnnouncements::Off);
    assert!(!state.settings.windows_notice);
    // A list on disk whose signature no longer holds is not used.
    let file = dir.as_ref().unwrap().join(FILE);
    let text = std::fs::read_to_string(&file).unwrap().replace("A fix.", "A trap.");
    std::fs::write(&file, text).unwrap();
    let tampered = Inbox::open_with(dir, TEST_KEY, "1.4.0", "github");
    assert!(tampered.state(NOW).0.items.is_empty());
    assert_eq!(tampered.accept(OLD_BODY, OLD_SIG), Ok(true), "any valid list is taken after that");
}

#[test]
fn targeting_hides_messages_for_other_pcs() {
    let i = inbox("target");
    i.note_keyboards([SeenKeyboard {
        model: "ajazz-ak980-pro".into(),
        brand: "AJAZZ".into(),
        firmware: Some("1.06".into()),
    }]);
    i.note_requested(Some("SONiX AK820 PRO"), Some("3fa9c1d2e4b5a69788"), 1.0);
    let at = |id: &str, target: Value| with(message(id, "support", "2026-12-16T10:00:00Z"), "target", target);
    i.take_unsigned(json!([
        at("everyone", json!({})),
        at("no-target", Value::Null),
        at("my-model", json!({ "models": ["ajazz-ak980-pro"], "firmware": ["1.06"] })),
        at("other-model", json!({ "models": ["ajazz-ak980-v2-pro"] })),
        at("my-brand", json!({ "brands": ["ajazz"] })),
        at("new-app", json!({ "app": ">=1.5.0" })),
        at("my-app", json!({ "app": ">=1.4.0, <2.0.0" })),
        at("russian", json!({ "languages": ["ru"] })),
        at("turkish", json!({ "languages": ["tr", "en"] })),
        at("store", json!({ "channel": "store" })),
        at("github", json!({ "channel": ["github"] })),
        at("asked", json!({ "requested": ["3FA9C1D2E4"] })),
        at("not-asked", json!({ "requested": ["SONiX AK680"] })),
        at("unknown-field", json!({ "countries": ["PL"] })),
        at("bad-field", json!({ "models": "ajazz-ak980-pro", "app": 140 })),
        at(
            "all",
            json!({ "models": ["ajazz-ak980-pro"], "brands": ["AJAZZ"], "firmware": ["1.06"], "app": ">=1.4.0",
                           "languages": ["tr"], "channel": "github", "requested": ["SONiX AK820 PRO"] })
        ),
        at(
            "all-but-one",
            json!({ "models": ["ajazz-ak980-pro"], "app": ">=1.4.0", "languages": ["tr"], "channel": "store" })
        ),
    ]));
    let mut ids = i.ids();
    ids.sort();
    assert_eq!(
        ids,
        ["all", "asked", "everyone", "github", "my-app", "my-brand", "my-model", "no-target", "turkish"],
        "an unknown or unreadable target field hides the message"
    );
    // A keyboard seen later: its messages show.
    i.note_keyboards([SeenKeyboard { model: "ajazz-ak980-v2-pro".into(), brand: "AJAZZ".into(), firmware: None }]);
    assert!(i.ids().contains(&"other-model".to_string()));
    // The UI's language changes what is for this PC.
    i.set_lang("ru");
    assert!(i.ids().contains(&"russian".to_string()) && !i.ids().contains(&"turkish".to_string()));
}

#[test]
fn the_settings_filter_announcements_but_never_replies_support_or_alerts() {
    let i = inbox("settings");
    let important = |m: Value| with(m, "priority", json!("important"));
    i.take_unsigned(json!([
        message("news", "news", "2026-12-16T10:00:00Z"),
        important(message("news-important", "news", "2026-12-16T10:00:00Z")),
        message("survey", "survey", "2026-12-16T10:00:00Z"),
        important(message("invite-important", "invite", "2026-12-16T10:00:00Z")),
        message("invite", "invite", "2026-12-16T10:00:00Z"),
        message("support", "support", "2026-12-16T10:00:00Z"),
        message("alert", "alert", "2026-12-16T10:00:00Z"),
        message("reply", "reply", "2026-12-16T10:00:00Z"),
        message("later", "a-type-of-tomorrow", "2026-12-16T10:00:00Z"),
        important(message("later-important", "a-type-of-tomorrow", "2026-12-16T10:00:00Z")),
    ]));
    let sorted = |i: &Inbox| {
        let mut ids = i.ids();
        ids.sort();
        ids
    };
    assert_eq!(sorted(&i).len(), 10, "on: everything");
    i.set_settings(settings(InboxAnnouncements::Important, true), NOW);
    assert_eq!(
        sorted(&i),
        ["alert", "invite-important", "later-important", "news-important", "reply", "support"],
        "a type this version doesn't know is an announcement: only the important one"
    );
    assert!(i.item("news-important").important);
    assert_eq!(i.item("later-important").kind, InboxKind::Other);
    i.set_settings(settings(InboxAnnouncements::Off, true), NOW);
    assert_eq!(sorted(&i), ["alert", "reply", "support"], "off hides a type of tomorrow too");
    assert!(i.item("alert").kind == InboxKind::Alert && !i.item("alert").important);
    assert_eq!(i.state(NOW).0.unread, 3, "only items shown count");
}

#[test]
fn an_unknown_type_shows_as_a_plain_message() {
    let i = inbox("other");
    i.take_unsigned(json!([with(
        with(
            message("tomorrow", "poll-v2", "2026-12-16T10:00:00Z"),
            "actions",
            json!([{ "label": { "en": "Go" }, "do": "update" }])
        ),
        "survey",
        json!({ "question": { "en": "Q" }, "kind": "single", "options": [ { "id": "x", "label": { "en": "X" } } ] })
    )]));
    let item = i.item("tomorrow");
    assert_eq!(item.kind, InboxKind::Other);
    assert_eq!((item.title.as_str(), item.body.as_str()), ("tomorrow başlık", "Metin"));
    assert!(item.actions.is_empty() && item.survey.is_none());
}

#[test]
fn buttons_outside_the_allow_list_are_not_shown() {
    let i = inbox("actions");
    let button = |d: &str| json!({ "label": { "en": d, "tr": d }, "do": d });
    i.take_unsigned(json!([with(
        message("buttons", "news", "2026-12-16T10:00:00Z"),
        "actions",
        json!([
            button("page:lighting"),
            button("url:https://evil.example.com/"),
            button("report:3"),
            button("guide"),
            button("shell:calc"),
        ])
    )]));
    let actions: Vec<String> = i.item("buttons").actions.into_iter().map(|a| a.action).collect();
    assert_eq!(actions, ["page:lighting", "guide"]);
}

#[test]
fn expired_messages_drop_out_and_their_state_with_them() {
    let i = inbox("expiry");
    i.take_unsigned(json!([
        with(message("gone", "news", "2026-12-10T10:00:00Z"), "expires", json!("2026-12-19T00:00:00Z")),
        with(message("soon", "news", "2026-12-10T10:00:00Z"), "expires", json!("2026-12-21T00:00:00Z")),
        message("stays", "news", "2026-12-10T10:00:00Z"),
    ]));
    assert_eq!(i.ids(), ["soon", "stays"]);
    // Its state goes when it expires.
    i.mark("soon", true);
    assert!(i.lock().stored.local.contains_key("soon"));
    let later = doc::time_ms("2026-12-22T00:00:00Z").unwrap();
    let ids: Vec<String> = i.state(later).0.items.into_iter().map(|x| x.id).collect();
    assert_eq!(ids, ["stays"]);
    assert!(!i.lock().stored.local.contains_key("soon"));
    assert!(!i.lock().stored.local.contains_key("gone"));
}

fn reports() -> Vec<MyReport> {
    let reply = |text: &str, at: &str, solved: Option<&str>| MyReply {
        text: text.into(),
        at: at.into(),
        solved_in: solved.map(Into::into),
        asks: false,
    };
    vec![
        MyReport {
            id: 3,
            kind: "problem".into(),
            sent: "2026-12-13T00:00:00Z".into(),
            status: "solved".into(),
            replies: vec![
                reply("Looking into it.", "2026-12-13T01:00:00Z", None),
                reply("Fixed.\n\nThanks for the report.", "2026-12-14T02:00:00Z", Some("1.4.1")),
            ],
        },
        MyReport {
            id: 4,
            kind: "unsupported".into(),
            sent: "2026-12-15T00:00:00Z".into(),
            status: "received".into(),
            replies: vec![],
        },
    ]
}

#[test]
fn replies_become_items_of_their_own() {
    let i = inbox("replies");
    assert!(i.take_replies(&reports(), None));
    assert!(!i.take_replies(&reports(), None), "each once");
    let state = i.state(NOW).0;
    let ids: Vec<&str> = state.items.iter().map(|x| x.id.as_str()).collect();
    let (first, second) = (
        format!("reply:3:{}", doc::time_ms("2026-12-13T01:00:00Z").unwrap() as i64),
        format!("reply:3:{}", doc::time_ms("2026-12-14T02:00:00Z").unwrap() as i64),
    );
    assert_eq!(ids, [second.as_str(), first.as_str()], "newest first");
    let item = &state.items[0];
    assert_eq!(item.kind, InboxKind::Reply);
    assert_eq!(item.title, "Raporunuza cevap");
    assert_eq!(item.body, "Fixed.\n\nThanks for the report.\n\n1.4.1 sürümünde düzeltildi");
    assert_eq!(item.report_id.as_deref(), Some("3"));
    assert_eq!(item.actions, [InboxAction { label: "Raporu aç".into(), action: "report:3".into() }]);
    assert_eq!(state.unread, 2);
    i.set_lang("zh-CN");
    assert_eq!(i.item(&second).actions[0].label, "打开报告");
    // Seen in "Your reports": read here too; and the other way round.
    i.replies_seen("2026-12-13T01:00:00Z");
    assert!(i.item(&first).read && !i.item(&second).read);
    assert_eq!(i.replies_read_up_to().as_deref(), Some("2026-12-13T01:00:00Z"));
    i.mark(&second, true);
    assert_eq!(i.replies_read_up_to().as_deref(), Some("2026-12-14T02:00:00Z"));
    // Already seen before the inbox came: in read.
    let j = inbox("replies-seen");
    j.take_replies(&reports(), Some("2026-12-13T01:00:00Z"));
    assert_eq!(j.state(NOW).0.unread, 1);
    // A reply removed from the inbox stays removed after the next read.
    j.remove(&second);
    j.take_replies(&reports(), None);
    assert_eq!(j.ids(), vec![first]);
}

#[test]
fn what_is_written_back_goes_with_its_report_and_is_kept() {
    let i = inbox("write");
    let mut list = reports();
    list[0].replies[0].asks = true;
    i.take_replies(&list, None);
    let id = format!("reply:3:{}", doc::time_ms("2026-12-13T01:00:00Z").unwrap() as i64);
    let item = i.item(&id);
    assert!(item.asks && item.written.is_empty());
    assert_eq!(item.title, "Raporunuzla ilgili bir soru");
    let sent = RefCell::new(Vec::<Value>::new());
    let status = std::cell::Cell::new(200);
    let write = |id: &str, text: &str| {
        i.write_back(id, text, NOW, "KM-TEST-0001", "k".repeat(43).as_str(), |b: &str| {
            sent.borrow_mut().push(serde_json::from_str(b).unwrap());
            Ok(HttpReply { status: status.get(), body: "{}".into() })
        })
    };
    assert_eq!(write(&id, "  \n "), Err("answer empty".into()));
    assert_eq!(write("reply:9:1", "x"), Err("answer gone".into()));
    assert!(sent.borrow().is_empty(), "nothing went");
    for (s, code) in [(404, "answer gone"), (429, "answer too many"), (503, "answer busy")] {
        status.set(s);
        assert_eq!(write(&id, "x"), Err(code.into()));
    }
    let offline = i.write_back(&id, "x", NOW, "KM", "k", |_: &str| Err("no route".into()));
    assert_eq!(offline, Err("answer offline: no route".into()));
    assert!(i.item(&id).written.is_empty(), "only a 200 keeps it");
    status.set(200);
    assert_eq!(write(&id, &format!(" {} ", "ş".repeat(MAX_WRITTEN + 5))), Ok(()));
    assert_eq!(write(&id, "And Esc"), Ok(()));
    let body = sent.borrow()[3].clone();
    assert_eq!((body["report"].as_u64(), body["device"].as_str()), (Some(3), Some("KM-TEST-0001")));
    assert_eq!(body["text"].as_str().unwrap().chars().count(), MAX_WRITTEN);
    let item = i.item(&id);
    assert_eq!(item.written.len(), 2);
    assert_eq!(item.written[1], InboxWritten { text: "And Esc".into(), sent_ms: NOW });
    assert!(item.read);
    i.forget();
    assert!(i.lock().stored.local.is_empty(), "gone with Delete my data");
}

#[test]
fn a_survey_answer_is_sent_once_pressed_and_kept() {
    let i = inbox("answer");
    i.take_unsigned(json!([
        survey("pick", "single", Some("2026-12-21T23:59:59Z")),
        survey("many", "multi", None),
        with(message("plain", "news", "2026-12-16T10:00:00Z"), "survey", Value::Null),
    ]));
    let sent = RefCell::new(Vec::<Value>::new());
    let post = |b: &str| {
        sent.borrow_mut().push(serde_json::from_str(b).unwrap());
        ok()
    };
    let answer = |id: &str, options: &[&str], comment: Option<&str>| {
        i.answer(
            id,
            options.iter().map(|o| o.to_string()).collect(),
            comment.map(Into::into),
            NOW,
            "KM-TEST-0001",
            "k".repeat(43).as_str(),
            post,
        )
    };
    assert_eq!(answer("pick", &["weather"], Some("  Rain, please  ")), Ok(()));
    let body = sent.borrow()[0].clone();
    assert_eq!(body["device"], "KM-TEST-0001");
    assert_eq!(body["key"], "k".repeat(43));
    assert_eq!(body["message"], "pick");
    assert_eq!(body["options"], json!(["weather"]));
    assert_eq!(body["comment"], "Rain, please");
    assert_eq!(body["lang"], "tr");
    assert_eq!(body["app"], "1.4.0");
    let item = i.item("pick");
    assert_eq!(
        item.answer,
        Some(InboxAnswer { options: vec!["weather".into()], comment: Some("Rain, please".into()), sent_ms: NOW })
    );
    assert!(item.read);
    let survey = item.survey.unwrap();
    assert_eq!((survey.question.as_str(), survey.options[1].label.as_str()), ("Hangisi?", "Müzik"));
    assert!(!survey.closed);
    // Changed until it closes; a comment left empty is none, and left out.
    assert_eq!(answer("pick", &["music"], Some("   ")), Ok(()));
    assert!(sent.borrow()[1].get("comment").is_none());
    assert_eq!(i.item("pick").answer.unwrap().options, ["music"]);
    // Several options, each once; a long comment is cut.
    assert_eq!(answer("many", &["music", "weather", "music"], Some(&"ç".repeat(600))), Ok(()));
    assert_eq!(sent.borrow()[2]["options"], json!(["music", "weather"]));
    assert_eq!(sent.borrow()[2]["comment"].as_str().unwrap().chars().count(), MAX_COMMENT);
    // What the UI may not send: nothing goes.
    let before = sent.borrow().len();
    assert_eq!(answer("pick", &["weather", "music"], None), Err("survey options".into()), "one only");
    assert_eq!(answer("pick", &[], None), Err("survey options".into()));
    assert_eq!(answer("pick", &["snow"], None), Err("survey options".into()));
    assert_eq!(answer("plain", &["x"], None), Err("survey unknown".into()));
    assert_eq!(answer("nothing", &["x"], None), Err("survey unknown".into()));
    assert_eq!(sent.borrow().len(), before);
    // Closed: by its date, read-only and nothing sent.
    let later = doc::time_ms("2026-12-22T00:00:00Z").unwrap();
    let after = i.answer("pick", vec!["weather".into()], None, later, "KM-TEST-0001", "k", post);
    assert_eq!(after, Err("survey closed".into()));
    assert!(i.state(later).0.items.iter().find(|x| x.id == "pick").unwrap().survey.as_ref().unwrap().closed);
    assert_eq!(sent.borrow().len(), before);
}

#[test]
fn survey_errors_are_worded_like_report_errors() {
    let i = inbox("answer-errors");
    i.take_unsigned(json!([survey("s", "scale", None)]));
    let options = |o: &str| vec![o.to_string()];
    let with_reply = |status: u16| move |_: &str| Ok(HttpReply { status, body: "{}".into() });
    let offline = |_: &str| Err::<HttpReply, String>("no route".into());
    // A scale's own options.
    assert_eq!(
        i.item("s").survey.unwrap().options.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(),
        ["weather", "music"]
    );
    let e = i.answer("s", options("weather"), None, NOW, "KM", "k", offline).unwrap_err();
    assert!(e.starts_with("survey offline"), "{e}");
    assert_eq!(i.answer("s", options("weather"), None, NOW, "KM", "k", with_reply(503)), Err("survey busy".into()));
    assert_eq!(i.answer("s", options("weather"), None, NOW, "KM", "k", with_reply(429)), Err("survey too many".into()));
    assert_eq!(
        i.answer("s", options("weather"), None, NOW, "KM", "k", with_reply(409)),
        Err("survey other account".into()),
        "answered from another Windows user on this PC"
    );
    assert_eq!(
        i.answer("s", options("weather"), None, NOW, "KM", "k", with_reply(404)),
        Err("survey unknown".into()),
        "the Worker's list has no such survey: the general failure"
    );
    let e = i.answer("s", options("weather"), None, NOW, "KM", "k", with_reply(400)).unwrap_err();
    assert!(e.starts_with("survey refused: 400"), "{e}");
    let e = i.answer("s", options("weather"), None, NOW, "KM", "k", with_reply(413)).unwrap_err();
    assert!(e.starts_with("survey refused: 413"), "{e}");
    assert!(i.item("s").answer.is_none(), "nothing kept that didn't go");
    // 410: the Worker closed it; read-only here too.
    assert_eq!(i.answer("s", options("weather"), None, NOW, "KM", "k", with_reply(410)), Err("survey closed".into()));
    assert!(i.item("s").survey.unwrap().closed);
    assert_eq!(i.answer("s", options("weather"), None, NOW, "KM", "k", |_: &str| ok()), Err("survey closed".into()));
}

#[test]
fn a_newer_list_that_keeps_a_survey_open_clears_closed() {
    let i = inbox("reopen");
    let list = |issued: &str, closes: Option<&str>| {
        let body = json!({ "v": 1, "kind": "messages", "issued": issued,
                           "messages": [survey("s", "single", closes), message("n", "news", "2026-12-16T10:00:00Z")] });
        doc::read(&body.to_string()).expect("a message list")
    };
    let signed = || SignedText { body: "{}".into(), sig: "c2ln".into() };
    assert!(i.take(list("2026-12-16T10:00:00Z", Some("2026-12-21T23:59:59Z")), signed(), NOW));
    // The Worker's list had it closed already (410): read-only here.
    let closed = |_: &str| Ok(HttpReply { status: 410, body: "{}".into() });
    assert_eq!(i.answer("s", vec!["weather".into()], None, NOW, "KM", "k", closed), Err("survey closed".into()));
    assert!(i.item("s").survey.unwrap().closed);
    // The same list again, or an older one: still closed.
    assert!(!i.take(list("2026-12-16T10:00:00Z", Some("2026-12-28T23:59:59Z")), signed(), NOW));
    assert!(i.item("s").survey.unwrap().closed);
    // A newer list whose closing date is past: still closed.
    assert!(i.take(list("2026-12-17T10:00:00Z", Some("2026-12-19T00:00:00Z")), signed(), NOW));
    assert!(i.lock().stored.local["s"].closed);
    // A newer list that keeps it open past now: it can be answered again.
    assert!(i.take(list("2026-12-18T10:00:00Z", Some("2026-12-28T23:59:59Z")), signed(), NOW));
    assert!(!i.lock().stored.local["s"].closed);
    let survey = i.item("s").survey.unwrap();
    assert!(!survey.closed);
    assert_eq!(i.answer("s", vec!["weather".into()], None, NOW, "KM", "k", |_: &str| ok()), Ok(()));
    // No closing date at all is open too; a message that is no survey keeps its state.
    let j = inbox("reopen-open");
    assert!(j.take(list("2026-12-16T10:00:00Z", Some("2026-12-21T23:59:59Z")), signed(), NOW));
    j.answer("s", vec!["weather".into()], None, NOW, "KM", "k", closed).unwrap_err();
    j.lock().stored.local.entry("n".into()).or_default().closed = true;
    assert!(j.take(list("2026-12-17T10:00:00Z", None), signed(), NOW));
    assert!(!j.lock().stored.local["s"].closed);
    assert!(j.lock().stored.local["n"].closed, "not a survey: left alone");
}

#[test]
fn a_failed_fetch_is_tried_again_after_2_10_and_30_minutes_then_6_hours() {
    let min = |m: u64| std::time::Duration::from_secs(m * 60);
    let mut r = Retry::default();
    let mut after = |failed| r.after(failed, FETCH_EVERY);
    assert_eq!(after(false), FETCH_EVERY, "reached: the usual 6 hours");
    assert_eq!([after(true), after(true), after(true)], [min(2), min(10), min(30)]);
    assert_eq!(after(true), FETCH_EVERY, "then every 6 hours again");
    assert_eq!(after(true), min(2), "and if that one fails too, the tries start over");
    assert_eq!(after(false), FETCH_EVERY, "reached again");
    assert_eq!(after(true), min(2), "from the first try");
    assert_eq!(FETCH_EVERY, min(6 * 60));
}

#[test]
fn unread_counts_items_shown_and_not_read() {
    let i = inbox("unread");
    i.take_unsigned(json!([
        message("a", "news", "2026-12-16T10:00:00Z"),
        message("b", "support", "2026-12-17T10:00:00Z"),
        message("c", "alert", "2026-12-15T10:00:00Z"),
    ]));
    i.take_replies(&reports(), None);
    assert_eq!(i.state(NOW).0.unread, 5);
    assert_eq!(i.unread(NOW), 5);
    i.mark("a", true);
    assert_eq!(i.state(NOW).0.unread, 4);
    i.mark("a", false);
    assert_eq!(i.state(NOW).0.unread, 5, "marked unread again");
    i.remove("b");
    assert_eq!(i.state(NOW).0.unread, 4, "removed");
    assert!(!i.ids().contains(&"b".to_string()));
    i.mark("not-an-item", true);
    i.remove("reply:9:9");
    assert!(!i.lock().stored.local.contains_key("not-an-item") && !i.lock().stored.local.contains_key("reply:9:9"));
    i.set_settings(settings(InboxAnnouncements::Off, true), NOW);
    assert_eq!(i.state(NOW).0.unread, 3, "hidden by the settings");
    // Newest first, whatever the source: the alert of 15 December, then
    // the replies of 14 and 13 December.
    let reply = |at: &str| format!("reply:3:{}", doc::time_ms(at).unwrap() as i64);
    assert_eq!(i.ids(), ["c".to_string(), reply("2026-12-14T02:00:00Z"), reply("2026-12-13T01:00:00Z")]);
}

impl Inbox {
    /// The messages waiting for a notification: id, title and line.
    fn telling(&self) -> Vec<String> {
        self.to_tell(NOW).into_iter().map(|t| format!("{} | {} | {}", t.id, t.title, t.line)).collect()
    }

    fn waiting(&self) -> Vec<String> {
        self.to_tell(NOW).into_iter().map(|t| t.id).collect()
    }

    fn card(&self) -> Option<String> {
        self.state(NOW).0.card.map(|c| c.id)
    }

    /// The same folder, opened again by version `version`.
    fn again(&self, version: &str) -> Inbox {
        Inbox::open_with(self.dir.clone(), TEST_KEY, version, "github")
    }
}

/// A reply's id in the inbox.
fn reply_id(report: u64, at: &str) -> String {
    format!("reply:{report}:{}", doc::time_ms(at).unwrap() as i64)
}

#[test]
fn new_arrivals_make_the_card_and_replies_or_alerts_the_notification() {
    let i = inbox("arrivals");
    let first = i.arrived(NOW);
    assert_eq!(first.payload, InboxChanged { unread: 0, newest: None });
    assert!(first.tell, "the first count is told");
    assert!(!i.arrived(NOW).tell, "nothing changed: nothing told");
    // A news item arrives: the card, no notification.
    i.take_unsigned(json!([message("news", "news", "2026-12-16T10:00:00Z")]));
    let c = i.arrived(NOW);
    assert_eq!(
        c.payload,
        InboxChanged { unread: 1, newest: Some(InboxNewest { id: "news".into(), kind: InboxKind::News }) }
    );
    assert!(i.telling().is_empty());
    assert!(!i.arrived(NOW).tell, "arrived once");
    // An alert and a news item: the alert is the card's before a newer
    // announcement, and the notification's.
    i.take_unsigned(json!([
        message("news", "news", "2026-12-16T10:00:00Z"),
        message("alert", "alert", "2026-12-17T10:00:00Z"),
        message("later-news", "news", "2026-12-18T10:00:00Z"),
    ]));
    let c = i.arrived(NOW);
    assert_eq!(c.payload.newest.as_ref().map(|n| n.id.as_str()), Some("alert"));
    assert_eq!(i.telling(), ["alert | Keymotion'dan yeni mesaj | alert başlık"]);
    i.told(&i.waiting(), "tag-1");
    assert!(i.telling().is_empty(), "told once");
    // A reply: the notification says so and shows its start.
    let mut reports = reports();
    reports[0].replies.truncate(1);
    i.take_replies(&reports, None);
    let c = i.arrived(NOW);
    assert_eq!(c.payload.newest.as_ref().map(|n| n.kind), Some(InboxKind::Reply));
    let id = reply_id(3, "2026-12-13T01:00:00Z");
    assert_eq!(i.telling(), [format!("{id} | Keymotion'dan cevap var | Looking into it.")]);
    // Read before it was told: nothing left to tell, not even marked unread.
    i.mark(&id, true);
    i.mark(&id, false);
    assert!(i.telling().is_empty());
    // Off: no notification, the card still; on again, only what comes then.
    i.set_settings(settings(InboxAnnouncements::On, false), NOW);
    i.take_unsigned(json!([message("alert-2", "alert", "2026-12-19T10:00:00Z")]));
    let c = i.arrived(NOW);
    assert!(c.payload.newest.is_some() && i.telling().is_empty());
    // Shown because of a setting or the page: no arrival.
    i.set_settings(settings(InboxAnnouncements::Off, true), NOW);
    assert!(i.telling().is_empty());
    i.take_unsigned(json!([
        message("alert-2", "alert", "2026-12-19T10:00:00Z"),
        message("hidden", "news", "2026-12-19T11:00:00Z")
    ]));
    assert_eq!(i.arrived(NOW).payload.newest, None);
    i.set_settings(settings(InboxAnnouncements::On, true), NOW);
    let (state, change) = i.state(NOW);
    assert!(state.items.iter().any(|x| x.id == "hidden"));
    assert_eq!(change.payload.newest, None, "a setting, not an arrival");
    assert!(change.tell, "the count changed");
    assert_ne!(state.card.map(|c| c.id).as_deref(), Some("hidden"));
    // Turned off while one waits: it isn't told when turned on again.
    i.take_unsigned(json!([message("alert-3", "alert", "2026-12-19T12:00:00Z")]));
    i.arrived(NOW);
    assert_eq!(i.waiting(), ["alert-3"]);
    i.set_settings(settings(InboxAnnouncements::On, false), NOW);
    i.set_settings(settings(InboxAnnouncements::On, true), NOW);
    assert!(i.waiting().is_empty());
}

#[test]
fn what_someone_asked_for_is_a_notification_and_what_everyone_gets_is_not() {
    let i = inbox("asked-for");
    i.note_requested(Some("SONiX AK820 PRO"), None, 1.0);
    i.note_keyboards([SeenKeyboard { model: "ajazz-ak980-pro".into(), brand: "AJAZZ".into(), firmware: None }]);
    let requested = || json!({ "requested": ["SONiX AK820 PRO"] });
    let model = || json!({ "models": ["ajazz-ak980-pro"] });
    let at = |m: Value, target: Value| with(m, "target", target);
    i.take_unsigned(json!([
        at(message("supported", "support", "2026-12-16T10:00:00Z"), requested()),
        at(message("supported-model", "support", "2026-12-16T10:00:00Z"), model()),
        message("support-all", "support", "2026-12-16T10:00:00Z"),
        at(survey("question", "single", None), requested()),
        at(survey("survey-model", "single", None), model()),
        survey("survey-all", "single", None),
        at(message("news-asked", "news", "2026-12-16T10:00:00Z"), requested()),
        with(message("invite", "invite", "2026-12-16T10:00:00Z"), "priority", json!("important")),
        message("tomorrow", "a-type-of-tomorrow", "2026-12-16T10:00:00Z"),
    ]));
    i.arrived(NOW);
    let mut telling = i.to_tell(NOW);
    telling.sort_by(|a, b| a.id.cmp(&b.id));
    let got: Vec<_> = telling.iter().map(|t| (t.id.as_str(), t.kind, t.title, t.line.as_str())).collect();
    assert_eq!(
        got,
        [
            ("question", Kind::Question, "Keymotion size bir şey soruyor", "question başlık"),
            ("supported", Kind::Support, "Klavyenizle ilgili haber var", "supported başlık"),
        ]
    );
    assert_eq!(telling[0].since_ms, NOW);
}

#[test]
fn announcements_are_notifications_only_for_who_said_yes() {
    let i = inbox("news-notice");
    let news = |id: &str| message(id, "news", "2026-12-16T10:00:00Z");
    let asked = |i: &Inbox| -> Vec<String> {
        i.state(NOW).0.items.into_iter().filter(|x| x.asks_notice).map(|x| x.id).collect()
    };
    i.take_unsigned(json!([
        news("news"),
        survey("survey", "single", None),
        message("invite", "invite", "2026-12-16T10:00:00Z"),
        message("alert", "alert", "2026-12-16T10:00:00Z"),
        message("support", "support", "2026-12-16T10:00:00Z"),
        message("tomorrow", "a-type-of-tomorrow", "2026-12-16T10:00:00Z"),
    ]));
    i.arrived(NOW);
    assert_eq!(asked(&i), ["invite", "news", "survey"], "the question goes with announcements only");
    assert_eq!(i.waiting(), ["alert"], "not answered: none of them is told");
    i.told(&i.waiting(), "alert-tag");
    // Yes: the ones already here aren't told, the ones that come are.
    i.set_settings(news_notice(true), NOW);
    assert!(asked(&i).is_empty() && i.waiting().is_empty());
    i.take_unsigned(json!([news("news"), news("next"), survey("next-survey", "single", None)]));
    i.arrived(NOW);
    let mut telling = i.to_tell(NOW);
    telling.sort_by(|a, b| a.id.cmp(&b.id));
    let got: Vec<_> = telling.iter().map(|t| (t.id.as_str(), t.kind, t.title, t.line.as_str())).collect();
    assert_eq!(
        got,
        [
            ("next", Kind::News, "Keymotion'dan yeni mesaj", "next başlık"),
            ("next-survey", Kind::Survey, "Keymotion'dan yeni mesaj", "next-survey başlık"),
        ]
    );
    // The other notifications don't depend on it, nor it on them.
    i.set_settings(InboxSettings { windows_notice: false, ..news_notice(true) }, NOW);
    assert_eq!(i.waiting().len(), 2);
    i.set_settings(news_notice(false), NOW);
    // No, or no announcements at all: what waited is let go for good.
    for off in [news_notice(false), InboxSettings { announcements: InboxAnnouncements::Off, ..news_notice(true) }] {
        i.set_settings(news_notice(true), NOW);
        i.lock().stored.local.get_mut("next").unwrap().notice_waits_ms = Some(NOW);
        assert_eq!(i.waiting(), ["next"]);
        i.set_settings(off, NOW);
        i.set_settings(news_notice(true), NOW);
        assert!(i.waiting().is_empty(), "{off:?}");
    }
}

#[test]
fn a_message_about_a_new_version_makes_the_app_look_and_is_not_told_twice() {
    let update = |id: &str, kind: &str| {
        with(
            message(id, kind, "2026-12-16T10:00:00Z"),
            "actions",
            json!([{ "label": { "en": "Update", "tr": "Güncelle" }, "do": "update" }]),
        )
    };
    let list = json!([update("update-1-4-4", "news"), message("news", "news", "2026-12-16T10:00:00Z")]);
    // GitHub's copy looks at once, and its own notification tells it.
    let i = inbox("update-github");
    i.set_settings(news_notice(true), NOW);
    i.take_unsigned(list.clone());
    let change = i.arrived(NOW);
    assert!(change.update && change.tell);
    assert_eq!(i.waiting(), ["news"]);
    assert_eq!(i.unread(NOW), 2, "in the inbox, with its card");
    assert!(!i.arrived(NOW).update && !i.state(NOW).1.update, "once");
    i.set_settings(InboxSettings::default(), NOW);
    let asks: Vec<bool> = i.state(NOW).0.items.iter().map(|x| x.asks_notice).collect();
    assert_eq!(asks, [true, false], "the question isn't about it");
    // The Store's copy can't look: the message is what tells it.
    let store = Inbox::open_with(Some(folder("update-store")), TEST_KEY, "1.4.0", "store");
    store.set_settings(news_notice(true), NOW);
    store.take_unsigned(list);
    assert!(!store.arrived(NOW).update);
    assert_eq!(store.waiting().len(), 2);
    // With Updates on Off the app never looks: the message tells it there
    // too, to who wants announcements, and the question goes with it.
    let off = inbox("update-off");
    off.set_looks_for_updates(false);
    off.take_unsigned(json!([update("update-1-4-4", "news")]));
    assert!(!off.arrived(NOW).update && off.state(NOW).0.items[0].asks_notice);
    let off = inbox("update-off-yes");
    off.set_looks_for_updates(false);
    off.set_settings(news_notice(true), NOW);
    off.take_unsigned(json!([update("update-1-4-4", "news")]));
    off.arrived(NOW);
    assert_eq!(off.waiting(), ["update-1-4-4"]);
    off.set_looks_for_updates(true);
    assert!(off.waiting().is_empty(), "chosen again: the app tells it itself");
    // An important notice stays one, and is looked at too.
    let i = inbox("update-alert");
    i.take_unsigned(json!([update("fix", "alert")]));
    assert!(i.arrived(NOW).update);
    assert_eq!(i.waiting(), ["fix"]);
}

#[test]
fn a_notification_about_a_version_goes_once_the_store_has_installed_it() {
    let update = with(
        with(
            message("update-1-4-4-store", "news", "2026-12-16T10:00:00Z"),
            "actions",
            json!([{ "label": { "en": "Update", "tr": "Güncelle" }, "do": "update" }]),
        ),
        "target",
        json!({ "channel": "store", "app": "<1.4.4" }),
    );
    let store = |dir: Option<PathBuf>, version: &str| {
        let i = Inbox::open_with(dir, TEST_KEY, version, "store");
        i.take_unsigned(json!([update, message("tip", "news", "2026-12-16T10:00:00Z")]));
        i
    };
    let old = store(Some(folder("store-updated")), "1.4.3");
    old.set_settings(news_notice(true), NOW);
    old.arrived(NOW);
    old.told(&["update-1-4-4-store".to_string()], "news-1");
    old.told(&["tip".to_string()], "news-2");
    assert!(old.notices_done(NOW).is_empty(), "both are there and unread");
    // The new version runs: the message is not for it. The button on its
    // notification still does what it says, and then the notification goes.
    let new = store(old.dir.clone(), "1.4.4");
    assert!(!new.ids().contains(&"update-1-4-4-store".to_string()));
    assert!(new.quiet_news("update-1-4-4-store", "news-1", NOW));
    assert_eq!(new.state(NOW).0.settings, news_notice(false));
    assert_eq!(new.notices_done(NOW), ["news-1"]);
    assert!(new.notices_done(NOW).is_empty(), "the other one is still news");
    // One that expired goes too.
    let i = inbox("expired-notice");
    i.set_settings(news_notice(true), NOW);
    i.take_unsigned(json!([with(
        message("soon", "news", "2026-12-16T10:00:00Z"),
        "expires",
        json!("2026-12-21T00:00:00Z")
    )]));
    i.arrived(NOW);
    i.told(&["soon".to_string()], "news-3");
    assert!(i.notices_done(NOW).is_empty());
    assert_eq!(i.notices_done(NOW + 2.0 * 86_400_000.0), ["news-3"]);
}

#[test]
fn the_icons_dot_is_for_personal_messages_and_for_news_only_if_wanted() {
    let i = inbox("dot");
    let day = 86_400_000.0;
    assert!(!i.calls(NOW));
    let list = json!([
        message("news", "news", "2026-12-16T10:00:00Z"),
        message("support", "support", "2026-12-16T10:00:00Z"),
        message("tomorrow", "a-type-of-tomorrow", "2026-12-16T10:00:00Z"),
    ]);
    i.take_unsigned(list.clone());
    i.arrived(NOW);
    assert_eq!((i.unread(NOW), i.calls(NOW)), (3, false), "announcements count in the menu only");
    i.set_settings(news_notice(true), NOW);
    assert!(i.calls(NOW + 6.9 * day));
    assert!(!i.calls(NOW + 7.0 * day), "not for ever");
    i.set_settings(news_notice(false), NOW);
    assert!(!i.calls(NOW));
    // A reply does, until it is read, with Windows notifications off too.
    i.take_replies(&reports(), None);
    i.arrived(NOW);
    i.set_settings(settings(InboxAnnouncements::Off, false), NOW);
    assert!(i.calls(NOW + 90.0 * day));
    i.replies_seen("2027-01-01T00:00:00Z");
    assert!(!i.calls(NOW));
}

#[test]
fn dont_show_these_works_only_from_a_notification_that_was_shown() {
    let i = inbox("quiet");
    i.set_settings(news_notice(true), NOW);
    i.take_unsigned(json!([
        message("news", "news", "2026-12-16T10:00:00Z"),
        message("other", "news", "2026-12-16T10:00:00Z"),
        message("alert", "alert", "2026-12-16T10:00:00Z"),
    ]));
    i.take_replies(&reports(), None);
    i.arrived(NOW);
    // Anyone can open the address.
    assert!(!i.quiet_news("news", "tag", NOW) && !i.quiet_news("no-such", "tag", NOW));
    i.told(&["news".to_string()], "tag");
    assert!(!i.quiet_news("other", "tag", NOW) && !i.quiet_news("news", "inbox-1", NOW), "another's tag");
    // Nor from the notification of an important notice or a reply.
    let reply = reply_id(3, "2026-12-13T01:00:00Z");
    i.told(&["alert".to_string(), reply.clone()], "personal");
    assert!(!i.quiet_news("alert", "personal", NOW) && !i.quiet_news(&reply, "personal", NOW));
    assert_eq!(i.state(NOW).0.settings, news_notice(true));
    assert!(i.quiet_news("news", "tag", NOW));
    let state = i.state(NOW).0;
    assert_eq!(state.settings, news_notice(false), "only this one, and it isn't asked again");
    assert!(state.items.iter().all(|x| !x.asks_notice && !x.read));
    assert!(!i.quiet_news("news", "tag", NOW), "off already");
    // Its address, and nothing else that looks like it.
    assert_eq!(quiet_address("2026-12-15-tip", "news-7"), "keymotion://inbox/2026-12-15-tip/quiet/news-7");
    assert_eq!(quiet_of("2026-12-15-tip/quiet/news-7"), Some(("2026-12-15-tip".into(), "news-7".into())));
    for odd in ["quiet", "/quiet/t", "a/b/quiet/t", "a/quiet", "a/quiet/", "a/quiett", "a b/quiet/t", "a/quiet/t/u"] {
        assert_eq!(quiet_of(odd), None, "{odd}");
    }
}

#[test]
fn a_message_seen_first_by_the_page_still_arrived() {
    // The page may ask between the list taken and the thread's own look.
    let i = inbox("race");
    i.state(NOW);
    i.accept(SECOND_BODY, SECOND_SIG).unwrap();
    let (state, change) = i.state(NOW);
    assert_eq!(change.payload.newest.map(|n| n.id).as_deref(), Some("2026-12-16-alert"));
    assert_eq!(state.card.map(|c| c.id).as_deref(), Some("2026-12-16-alert"));
    assert_eq!(i.waiting(), ["2026-12-16-alert"]);
    assert_eq!(i.arrived(NOW).payload.newest, None, "once");
}

#[test]
fn a_message_for_a_new_version_arrives_once_that_version_runs() {
    // "Your keyboard is supported now" names the version that supports it;
    // the list came to the old version, which didn't show it.
    let i = inbox("after-update");
    i.note_requested(Some("SONiX AK820 PRO"), None, 1.0);
    let target = json!({ "requested": ["SONiX AK820 PRO"], "app": ">=1.4.3" });
    let list = json!([with(message("supported", "support", "2026-12-16T10:00:00Z"), "target", target)]);
    i.take_unsigned(list.clone());
    i.arrived(NOW);
    assert!(i.ids().is_empty() && i.waiting().is_empty());
    let updated = i.again("1.4.3");
    updated.take_unsigned(list);
    assert_eq!(updated.card().as_deref(), Some("supported"));
    assert_eq!(updated.waiting(), ["supported"]);
}

#[test]
fn the_card_comes_back_until_it_was_on_screen() {
    let i = inbox("card");
    i.accept(SECOND_BODY, SECOND_SIG).unwrap();
    i.arrived(NOW);
    // Never seen: an app started again still owes it, and the notification.
    let again = i.again("1.4.3");
    assert_eq!(again.card().as_deref(), Some("2026-12-16-alert"));
    assert_eq!(again.waiting(), ["2026-12-16-alert"]);
    // On screen once: not again; the notification waits on, as the window
    // may have been behind others.
    again.card_seen(Some("2026-12-16-alert"), false);
    assert_eq!(again.card(), None);
    assert_eq!(again.waiting(), ["2026-12-16-alert"]);
    let again = again.again("1.4.3");
    assert_eq!((again.card(), again.waiting().len()), (None, 1));
    // Closed by the user: they know.
    again.card_seen(Some("2026-12-16-alert"), true);
    assert!(again.waiting().is_empty() && again.again("1.4.3").waiting().is_empty());
    assert_eq!(again.state(NOW).0.unread, 1, "still unread");
    // Read elsewhere: no card for it either.
    let j = inbox("card-read");
    j.accept(SECOND_BODY, SECOND_SIG).unwrap();
    j.arrived(NOW);
    j.mark("2026-12-16-alert", true);
    j.mark("2026-12-16-alert", false);
    assert_eq!(j.card(), None);
}

#[test]
fn closing_one_card_leaves_the_others_their_turn() {
    let i = inbox("cards");
    i.take_unsigned(json!([
        message("alert", "alert", "2026-12-15T10:00:00Z"),
        message("news", "news", "2026-12-17T10:00:00Z"),
        message("older-news", "news", "2026-12-16T10:00:00Z"),
    ]));
    let mut reports = reports();
    reports[0].replies.truncate(1);
    i.take_replies(&reports, None);
    i.arrived(NOW);
    let reply = reply_id(3, "2026-12-13T01:00:00Z");
    assert_eq!(i.waiting(), ["alert", reply.as_str()]);
    // The important notice first, though it is not the newest.
    assert_eq!(i.card().as_deref(), Some("alert"));
    i.card_seen(Some("alert"), false);
    i.card_seen(Some("alert"), true);
    assert_eq!(i.waiting(), [reply.as_str()], "the reply is still told");
    // Then the others, newest first, also over a restart.
    assert_eq!(i.card().as_deref(), Some("news"));
    i.card_seen(Some("news"), true);
    let i = i.again("1.4.3");
    assert_eq!(i.card().as_deref(), Some(reply.as_str()), "a restart doesn't keep the unsigned list");
    i.card_seen(Some("not-an-item"), true);
    assert_eq!(i.waiting(), [reply.as_str()]);
    // The inbox itself in front shows them all.
    i.card_seen(None, true);
    assert!(i.card().is_none() && i.waiting().is_empty());
}

#[test]
fn a_notification_leaves_the_notification_centre_once_all_it_told_is_read() {
    let i = inbox("read-away");
    i.take_replies(&reports(), None);
    i.arrived(NOW);
    let ids = i.waiting();
    assert_eq!(ids.len(), 2);
    assert_eq!((i.told_as(None, NOW), i.told_as(Some(&ids[0]), NOW)), (None, None));
    i.told(&ids, "inbox-1");
    assert_eq!((i.told_as(None, NOW), i.told_as(Some(&ids[0]), NOW)), (Some("several"), Some("reply")));
    assert_eq!(i.told_as(Some("reply:9:9"), NOW), None, "no such message");
    assert!(i.notices_done(NOW).is_empty());
    i.mark(&ids[0], true);
    assert!(i.notices_done(NOW).is_empty(), "the other is unread");
    // Across a restart too.
    let i = i.again("1.4.3");
    i.mark(&ids[1], true);
    assert_eq!(i.notices_done(NOW), ["inbox-1"]);
    assert!(i.notices_done(NOW).is_empty(), "once");
    // A message gone from the list, and "Delete my data".
    let j = inbox("gone-away");
    j.accept(SECOND_BODY, SECOND_SIG).unwrap();
    j.take_replies(&reports(), None);
    j.arrived(NOW);
    j.told(&["2026-12-16-alert".to_string()], "alert-tag");
    j.told(&[reply_id(3, "2026-12-13T01:00:00Z")], "reply-tag");
    j.take_unsigned(json!([]));
    j.arrived(NOW);
    assert_eq!(j.notices_done(NOW), ["alert-tag"]);
    j.forget();
    assert_eq!(j.notices_done(NOW), ["reply-tag"]);
}

#[test]
fn an_address_opens_only_a_message_kept_here_and_only_once() {
    let i = inbox("open");
    i.accept(SECOND_BODY, SECOND_SIG).unwrap();
    let opened = |i: &Inbox| i.state_for_page(NOW).0.open;
    assert_eq!(opened(&i), None);
    assert_eq!(address(Some("2026-12-16-alert")), "keymotion://inbox/2026-12-16-alert");
    i.ask_open(Some("2026-12-16-alert"), NOW);
    assert_eq!(i.state(NOW).0.open, None, "told to the page's question only");
    assert_eq!(opened(&i), Some(InboxOpen { id: Some("2026-12-16-alert".into()) }));
    assert_eq!(opened(&i), None, "once");
    assert!(!i.item("2026-12-16-alert").read, "asking reads nothing");
    // Not a message here, or one removed: the inbox itself.
    i.ask_open(Some("reply:1:1"), NOW);
    assert_eq!(opened(&i), Some(InboxOpen { id: None }));
    i.remove("2026-12-16-alert");
    i.ask_open(Some("2026-12-16-alert"), NOW);
    assert_eq!(opened(&i), Some(InboxOpen { id: None }));
    i.ask_open(None, NOW);
    assert_eq!(opened(&i), Some(InboxOpen { id: None }));
}

// ------------------------------------------------------- from and to 1.4.2

/// `messages.json` as 1.4.2 writes it: a signed list with an alert, three
/// replies (one read), all shown before, none with the newer fields.
fn file_of_1_4_2() -> Value {
    let reply = |report: u64, at: &str, text: &str| {
        json!({ "report": report, "reply": format!("{}", doc::time_ms(at).unwrap() as i64), "text": text, "at": at,
                "solvedIn": null, "asks": false })
    };
    let local = |read: bool| json!({ "read": read, "removed": false, "answer": null, "firstSeenMs": 1.0, "closed": false, "written": [] });
    json!({
        "version": 1,
        "doc": { "body": SECOND_BODY, "sig": SECOND_SIG },
        "local": {
            "2026-12-16-alert": local(false),
            (reply_id(1, "2026-12-01T10:00:00Z")): local(true),
            (reply_id(1, "2026-12-02T10:00:00Z")): local(false),
            (reply_id(2, "2026-12-03T10:00:00Z")): local(false),
        },
        "settings": { "announcements": "on", "windowsNotice": true },
        "replies": [
            reply(1, "2026-12-01T10:00:00Z", "One."),
            reply(1, "2026-12-02T10:00:00Z", "Two."),
            reply(2, "2026-12-03T10:00:00Z", "Three."),
        ],
        "keyboards": [ { "model": "ajazz-ak980-pro", "brand": "AJAZZ", "firmware": "1.06" } ],
        "requested": [ { "name": "SONiX AK820 PRO", "fingerprint": null, "atMs": 1.0 } ],
        "lang": "tr"
    })
}

/// What 1.4.2 reads of the file (its `Stored`, `Local` and the rest).
mod v1_4_2 {
    use super::super::{InboxAnnouncements, InboxAnswer, InboxWritten, Requested, SeenKeyboard, SignedText};
    use serde::{Deserialize, Serialize};
    use std::collections::BTreeMap;

    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", default)]
    pub(super) struct Local {
        pub(super) read: bool,
        pub(super) removed: bool,
        pub(super) answer: Option<InboxAnswer>,
        pub(super) first_seen_ms: Option<f64>,
        pub(super) closed: bool,
        pub(super) written: Vec<InboxWritten>,
    }

    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", default)]
    pub(super) struct InboxSettings {
        pub(super) announcements: InboxAnnouncements,
        pub(super) windows_notice: bool,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub(super) struct ReplyRecord {
        pub(super) report: u64,
        pub(super) reply: String,
        pub(super) text: String,
        pub(super) at: String,
        #[serde(default)]
        pub(super) solved_in: Option<String>,
        #[serde(default)]
        pub(super) asks: bool,
    }

    #[derive(Debug, Clone, Default, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", default)]
    pub(super) struct Stored {
        pub(super) doc: Option<SignedText>,
        pub(super) local: BTreeMap<String, Local>,
        pub(super) settings: InboxSettings,
        pub(super) replies: Vec<ReplyRecord>,
        pub(super) keyboards: Vec<SeenKeyboard>,
        pub(super) requested: Vec<Requested>,
        pub(super) lang: Option<String>,
    }
}

#[test]
fn old_unread_messages_from_1_4_2_bring_no_notification_and_no_card() {
    let dir = folder("from-1-4-2");
    std::fs::write(dir.join(FILE), file_of_1_4_2().to_string()).unwrap();
    let i = Inbox::open_with(Some(dir), TEST_KEY, "1.4.3", "github");
    // Whoever looks first, the page or the thread.
    let (state, change) = i.state(NOW);
    assert_eq!((state.items.len(), state.unread), (4, 3), "all of it is still there");
    assert_eq!((state.card, change.payload.newest), (None, None));
    i.arrived(NOW);
    i.arrived(NOW + 90.0 * 86_400_000.0);
    assert!(i.waiting().is_empty(), "nothing old is told");
    // A reply that comes now is told, alone.
    let id = reply_id(2, "2026-12-19T10:00:00Z");
    let mut new = reports();
    new[0].id = 2;
    new[0].replies.truncate(1);
    new[0].replies[0].at = "2026-12-19T10:00:00Z".into();
    i.take_replies(&new, None);
    i.arrived(NOW);
    assert_eq!(i.waiting(), [id.as_str()]);
    assert_eq!(i.card(), Some(id));
}

#[test]
fn the_file_reads_in_1_4_2_and_back() {
    let dir = folder("to-1-4-2");
    std::fs::write(dir.join(FILE), file_of_1_4_2().to_string()).unwrap();
    let i = Inbox::open_with(Some(dir.clone()), TEST_KEY, "1.4.3", "github");
    i.take_replies(&reports(), None);
    i.arrived(NOW);
    let ids = i.waiting();
    assert_eq!(ids.len(), 2);
    i.told(&ids[..1], "inbox-1");
    i.set_settings(news_notice(true), NOW);
    // 1.4.2 opens it: everything it knows is there.
    let old: v1_4_2::Stored = crate::settings::load(&dir, FILE, VERSION).expect("the same version of the file");
    assert_eq!((old.replies.len(), old.local.len(), old.lang.as_deref()), (5, 6, Some("tr")));
    assert!(old.local[&reply_id(1, "2026-12-01T10:00:00Z")].read);
    assert_eq!(old.keyboards.len() + old.requested.len(), 2);
    assert_eq!((old.settings.announcements, old.settings.windows_notice), (InboxAnnouncements::On, true));
    // It writes it back without the newer fields: no notification or card
    // for what waited, the question is asked again, and nothing is lost.
    crate::settings::save(&dir, FILE, VERSION, &old).unwrap();
    let back = Inbox::open_with(Some(dir), TEST_KEY, "1.4.3", "github");
    let (state, _) = back.state(NOW);
    assert_eq!((state.items.len(), state.unread, state.card), (6, 5, None));
    assert_eq!(state.settings.news_notice, None);
    assert!(back.waiting().is_empty() && back.notices_done(NOW).is_empty());
}

#[test]
fn a_new_install_and_weeks_away_bring_one_notification() {
    // A new install, its first list with several alerts: one telling, and
    // announcements none.
    let i = Inbox::open_with(Some(folder("new-install")), TEST_KEY, "1.4.3", "github");
    i.state(NOW);
    i.take_unsigned(json!([
        message("a", "alert", "2026-11-01T10:00:00Z"),
        message("b", "alert", "2026-11-02T10:00:00Z"),
        message("c", "news", "2026-11-03T10:00:00Z"),
        message("d", "support", "2026-11-03T10:00:00Z"),
        survey("e", "single", None),
    ]));
    i.lock().arriving = true;
    i.arrived(NOW);
    assert_eq!(i.waiting(), ["b", "a"], "told together (notices.rs)");
    // Weeks away: everything that came meanwhile waits since the same time.
    let j = inbox("weeks-away");
    j.accept(FIRST_BODY, FIRST_SIG).unwrap();
    j.arrived(NOW - 30.0 * 86_400_000.0);
    let j = j.again("1.4.3");
    j.accept(SECOND_BODY, SECOND_SIG).unwrap();
    j.take_replies(&reports(), None);
    j.arrived(NOW);
    let telling = j.to_tell(NOW);
    assert_eq!(telling.len(), 3);
    assert!(telling.iter().all(|t| t.since_ms == NOW));
}

#[test]
fn delete_my_data_clears_answers_replies_and_requests() {
    let i = inbox("forget");
    i.take_unsigned(json!([survey("s", "single", None)]));
    i.answer("s", vec!["weather".into()], None, NOW, "KM", "k", |_: &str| ok()).unwrap();
    i.take_replies(&reports(), None);
    i.note_requested(Some("SONiX AK820 PRO"), None, 1.0);
    i.mark("s", true);
    i.forget();
    let state = i.state(NOW).0;
    assert_eq!(state.items.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), ["s"]);
    assert!(state.items[0].answer.is_none());
    assert!(state.items[0].read, "what was read stays");
    assert!(i.lock().stored.requested.is_empty());
    assert!(i.lock().stored.local.keys().all(|k| !k.starts_with(REPLY_PREFIX)));
}

#[test]
fn keyboards_and_requests_are_kept_once_and_bounded() {
    let i = inbox("records");
    let k = |n: usize| SeenKeyboard { model: format!("model-{n}"), brand: "AJAZZ".into(), firmware: None };
    assert!(i.note_keyboards([k(1), k(1)]));
    assert!(!i.note_keyboards([k(1)]), "seen already");
    assert!(!i.note_keyboards([SeenKeyboard { model: String::new(), brand: "x".into(), firmware: None }]));
    i.note_keyboards((2..40).map(k));
    assert_eq!(i.lock().stored.keyboards.len(), MAX_SEEN);
    assert_eq!(i.lock().stored.keyboards.last(), Some(&k(39)), "the oldest go");
    i.note_requested(None, Some("  "), 1.0);
    assert!(i.lock().stored.requested.is_empty(), "nothing to remember");
    i.note_requested(Some("A"), Some("f"), 1.0);
    i.note_requested(Some("A"), Some("f"), 2.0);
    assert_eq!(i.lock().stored.requested.len(), 1);
    assert_eq!(i.lock().stored.requested[0].at_ms, 2.0);
    for n in 0..30 {
        i.note_requested(Some(&format!("k{n}")), None, n as f64);
    }
    assert_eq!(i.lock().stored.requested.len(), MAX_REQUESTED);
}

#[test]
fn the_ts_types_are_the_contracts() {
    let item = InboxItem {
        id: "a".into(),
        kind: InboxKind::Other,
        important: false,
        title: "T".into(),
        body: "B".into(),
        published_ms: 1.0,
        expires_ms: None,
        read: false,
        actions: vec![InboxAction { label: "L".into(), action: "guide".into() }],
        survey: Some(InboxSurvey {
            question: "Q".into(),
            kind: SurveyKind::Scale,
            options: vec![InboxOption { id: "1".into(), label: "1".into() }],
            comment: false,
            closes_ms: None,
            closed: false,
        }),
        answer: Some(InboxAnswer { options: vec!["1".into()], comment: None, sent_ms: 2.0 }),
        report_id: None,
        asks: true,
        written: vec![InboxWritten { text: "W".into(), sent_ms: 3.0 }],
        asks_notice: true,
    };
    let v = serde_json::to_value(&item).unwrap();
    assert_eq!(
        v,
        json!({
            "id": "a", "kind": "other", "important": false, "title": "T", "body": "B",
            "publishedMs": 1.0, "expiresMs": null, "read": false,
            "actions": [ { "label": "L", "do": "guide" } ],
            "survey": { "question": "Q", "kind": "scale", "options": [ { "id": "1", "label": "1" } ],
                        "comment": false, "closesMs": null, "closed": false },
            "answer": { "options": ["1"], "comment": null, "sentMs": 2.0 },
            "reportId": null, "asks": true, "written": [ { "text": "W", "sentMs": 3.0 } ],
            "asksNotice": true
        })
    );
    // As 1.4.2 wrote them: not asked yet.
    let kept: InboxSettings = serde_json::from_str(r#"{"announcements":"important","windowsNotice":false}"#).unwrap();
    assert_eq!(kept, settings(InboxAnnouncements::Important, false));
    assert_eq!(
        serde_json::to_value(news_notice(true)).unwrap(),
        json!({ "announcements": "on", "windowsNotice": true, "newsNotice": true })
    );
    assert_eq!(
        serde_json::to_value(InboxChanged {
            unread: 2,
            newest: Some(InboxNewest { id: "x".into(), kind: InboxKind::Survey })
        })
        .unwrap(),
        json!({ "unread": 2, "newest": { "id": "x", "kind": "survey" } })
    );
    assert_eq!(
        serde_json::to_value(InboxChanged { unread: 0, newest: None }).unwrap(),
        json!({ "unread": 0, "newest": null })
    );
}
