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
    i.set_settings(InboxSettings { announcements: InboxAnnouncements::Off, windows_notice: false });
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
    i.set_settings(InboxSettings { announcements: InboxAnnouncements::Important, windows_notice: true });
    assert_eq!(
        sorted(&i),
        ["alert", "invite-important", "later-important", "news-important", "reply", "support"],
        "a type this version doesn't know is an announcement: only the important one"
    );
    assert!(i.item("news-important").important);
    assert_eq!(i.item("later-important").kind, InboxKind::Other);
    i.set_settings(InboxSettings { announcements: InboxAnnouncements::Off, windows_notice: true });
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
    assert_eq!(r.after(false), FETCH_EVERY, "reached: the usual 6 hours");
    assert_eq!([r.after(true), r.after(true), r.after(true)], [min(2), min(10), min(30)]);
    assert_eq!(r.after(true), FETCH_EVERY, "then every 6 hours again");
    assert_eq!(r.after(true), min(2), "and if that one fails too, the tries start over");
    assert_eq!(r.after(false), FETCH_EVERY, "reached again");
    assert_eq!(r.after(true), min(2), "from the first try");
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
    i.set_settings(InboxSettings { announcements: InboxAnnouncements::Off, windows_notice: true });
    assert_eq!(i.state(NOW).0.unread, 3, "hidden by the settings");
    // Newest first, whatever the source: the alert of 15 December, then
    // the replies of 14 and 13 December.
    let reply = |at: &str| format!("reply:3:{}", doc::time_ms(at).unwrap() as i64);
    assert_eq!(i.ids(), ["c".to_string(), reply("2026-12-14T02:00:00Z"), reply("2026-12-13T01:00:00Z")]);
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
    assert_eq!(c.notice, None);
    assert!(!i.arrived(NOW).tell, "arrived once");
    // An alert and a news item: the newest is the card's, the alert the notification's.
    i.take_unsigned(json!([
        message("news", "news", "2026-12-16T10:00:00Z"),
        message("alert", "alert", "2026-12-17T10:00:00Z"),
        message("later-news", "news", "2026-12-18T10:00:00Z"),
    ]));
    let c = i.arrived(NOW);
    assert_eq!(c.payload.newest.as_ref().map(|n| n.id.as_str()), Some("later-news"));
    assert_eq!(c.notice, Some(("Keymotion'dan yeni mesaj".into(), "alert başlık".into())));
    // A reply: the notification says so and shows its start.
    i.take_replies(&reports()[..1], None);
    let c = i.arrived(NOW);
    assert_eq!(c.payload.newest.as_ref().map(|n| n.kind), Some(InboxKind::Reply));
    assert_eq!(c.notice, Some(("Keymotion'dan cevap var".into(), "Fixed.".into())));
    // Off: no notification, the card still.
    i.set_settings(InboxSettings { announcements: InboxAnnouncements::On, windows_notice: false });
    i.take_unsigned(json!([message("alert-2", "alert", "2026-12-19T10:00:00Z")]));
    let c = i.arrived(NOW);
    assert!(c.payload.newest.is_some() && c.notice.is_none());
    // Shown because of a setting or the page: no arrival.
    i.set_settings(InboxSettings { announcements: InboxAnnouncements::Off, windows_notice: true });
    i.take_unsigned(json!([
        message("alert-2", "alert", "2026-12-19T10:00:00Z"),
        message("hidden", "news", "2026-12-19T11:00:00Z")
    ]));
    assert_eq!(i.arrived(NOW).payload.newest, None);
    i.set_settings(InboxSettings { announcements: InboxAnnouncements::On, windows_notice: true });
    let (state, change) = i.state(NOW);
    assert!(state.items.iter().any(|x| x.id == "hidden"));
    assert_eq!(change.payload.newest, None, "a setting, not an arrival");
    assert!(change.tell, "the count changed");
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
            "reportId": null, "asks": true, "written": [ { "text": "W", "sentMs": 3.0 } ]
        })
    );
    let settings: InboxSettings =
        serde_json::from_str(r#"{"announcements":"important","windowsNotice":false}"#).unwrap();
    assert_eq!(settings, InboxSettings { announcements: InboxAnnouncements::Important, windows_notice: false });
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
