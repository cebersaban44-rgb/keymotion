//! One day's usage, counted on this PC and sent once the day is over
//! (plan: Konu 1.1 and its additions). Only what is listed here is ever
//! counted; the Worker refuses anything else (services/keymotion-api,
//! `validate.ts`). Never: keys pressed, text, file names, window titles,
//! program names (apart from the fixed list of conflicting programs),
//! calendar contents, addresses.

use crate::dto::{UpdateFailure, UpdateMode};
use kb_features::{FeatureId, Reason};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The most events in one request (the Worker's limit).
pub const MAX_EVENTS: usize = 50;

/// What the keyboard was during the day: the best state seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Keyboard {
    /// No keyboard of the family seen.
    #[default]
    None,
    /// One seen that Keymotion does not know.
    Unknown,
    /// A known one.
    Known,
}

/// How a known keyboard was connected during the day (Konu 5b.5: Bluetooth
/// is its own connection, not "no keyboard"). Bluetooth counts only while
/// Windows sees the keyboard connected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Connection {
    Usb,
    Dongle,
    Bluetooth,
}

/// Conflicting programs (the only program names that are ever sent, and
/// only these three kinds).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Conflict {
    AjazzDriver,
    Signalrgb,
    Openrgb,
}

/// What is counted about updates. The Worker takes no other value
/// (`validate.ts` `UPDATES`; a test compares them).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateNote {
    /// A newer version is known.
    Found,
    /// A newer version runs.
    Done,
    /// One could not be downloaded or installed.
    Failed(UpdateFailure),
    /// Settings › Updates, that day.
    Mode(UpdateMode),
}

impl UpdateNote {
    fn value(self) -> &'static str {
        match self {
            UpdateNote::Found => "found",
            UpdateNote::Done => "done",
            UpdateNote::Failed(UpdateFailure::Offline) => "failed-offline",
            UpdateNote::Failed(UpdateFailure::NoRelease) => "failed-no-release",
            UpdateNote::Failed(UpdateFailure::Signature) => "failed-signature",
            UpdateNote::Failed(UpdateFailure::KeyboardBusy) => "failed-keyboard-busy",
            UpdateNote::Failed(UpdateFailure::Other) => "failed-other",
            UpdateNote::Mode(UpdateMode::Auto) => "mode-auto",
            UpdateNote::Mode(UpdateMode::Notify) => "mode-notify",
            UpdateNote::Mode(UpdateMode::Off) => "mode-off",
        }
    }
}

/// What is counted about Windows notifications (notices.rs): what happened,
/// and what it was about by its kind, never by its text or its message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeNote {
    Shown(&'static str),
    /// Straight to the notification centre.
    Quiet(&'static str),
    Clicked(&'static str),
    /// "Windows notification" is off in Settings › Inbox.
    OffApp,
    /// Windows doesn't show Keymotion's notifications.
    OffWindows,
}

impl NoticeNote {
    fn value(self) -> String {
        match self {
            NoticeNote::Shown(about) => format!("shown-{about}"),
            NoticeNote::Quiet(about) => format!("quiet-{about}"),
            NoticeNote::Clicked(about) => format!("clicked-{about}"),
            NoticeNote::OffApp => "off-app".into(),
            NoticeNote::OffWindows => "off-windows".into(),
        }
    }
}

/// How the app ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RunNote {
    /// Its window was open.
    Window,
    /// With the window closed, next to the clock.
    Tray,
    /// Windows started it at sign-in.
    SignIn,
}

/// A day's counts.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Tally {
    /// Local date, `YYYY-MM-DD`.
    pub day: String,
    #[serde(deserialize_with = "known_or_default")]
    pub keyboard: Keyboard,
    #[serde(flatten)]
    pub by_feature: ByFeature,
    pub pages: BTreeSet<String>,
    /// `errorRules` keys and how often.
    pub errors: BTreeMap<String, u32>,
    /// Write outcomes (`screen:done`, `screen:cut`, `screen:recovered`, `refused`, `budget`,
    /// `rx:done` and `rx:cut` through the 2.4 GHz receiver).
    pub writes: BTreeMap<String, u32>,
    /// VID:PID of keyboards Keymotion does not know.
    pub unsupported: BTreeSet<String>,
    /// The connections a known keyboard was on.
    #[serde(deserialize_with = "known")]
    pub connections: BTreeSet<Connection>,
    #[serde(deserialize_with = "known")]
    pub conflicts: BTreeSet<Conflict>,
    /// The "untested firmware" question and its answer (`asked`, `yes`, `no`).
    pub firmware_question: BTreeSet<String>,
    /// [`UpdateNote`]s.
    pub updates: BTreeSet<String>,
    /// [`NoticeNote`]s.
    pub notices: BTreeSet<String>,
    #[serde(deserialize_with = "known")]
    pub runs: BTreeSet<RunNote>,
    /// Which parts of a keyboard's answers looked unexpected, so that it is
    /// only read: each of `kb_core::aa::PARTS`, never what it held.
    pub read_only: BTreeSet<String>,
    /// Where it crashed (code place, no paths).
    pub crashes: BTreeSet<String>,
    /// The app's own CPU and memory bucket, the highest of the day.
    pub resources: Option<String>,
    /// Keyboards seen (plan Konu 3.2), one value each: what kind of catch
    /// it is, its ids, firmware, connection, fingerprint, whether AJAZZ's
    /// own list knows it, and its name (catch.rs `seen_value`).
    pub seen: BTreeSet<String>,
    /// The inbox (gelen-kutusu §3): a message opened, a button pressed on
    /// one, a survey answered; each with the message's id (`reply` for a
    /// reply to a report, whose id names the report).
    pub inbox: BTreeSet<(String, String)>,
    /// Parts of the finished day already sent (a later try starts after them).
    pub sent_chunks: u32,
}

/// The values this version knows: one of a version to come is left out, not
/// the file.
fn known<'de, D: Deserializer<'de>, T: DeserializeOwned + Ord>(d: D) -> Result<BTreeSet<T>, D::Error> {
    let all = Vec::<serde_json::Value>::deserialize(d)?;
    Ok(all.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect())
}

/// The same for one value: the default stands in for it.
fn known_or_default<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(d: D) -> Result<T, D::Error> {
    Ok(serde_json::from_value(serde_json::Value::deserialize(d)?).unwrap_or_default())
}

/// What is counted feature by feature.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "KeptByFeature", into = "KeptByFeature")]
pub struct ByFeature {
    /// Seconds each feature was in use (a write counts as a moment).
    pub used: BTreeMap<FeatureId, u64>,
    /// For the connected keyboard, each feature's state: `<keyboard>:on` or
    /// `<keyboard>:<reason>` (Konu 11, "erişilebilirlik haritası").
    pub map: BTreeSet<(FeatureId, String)>,
    /// Features someone reached but couldn't use, and why.
    pub off: BTreeSet<(FeatureId, Reason)>,
    /// Test guide steps answered (Konu 4.5): the feature and
    /// `<keyboard>:<step>:<result>`.
    pub guide_steps: BTreeSet<(FeatureId, String)>,
}

/// [`ByFeature`] in the file. Keymotion 1.4.2 and older read the whole file
/// as empty over one feature they don't know, and with it the list of reports
/// whose replies are asked for. So what came after them is kept apart, where
/// they don't look ([`after_1_4_2`]); and a feature this version doesn't know
/// is left out, not the file.
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct KeptByFeature {
    features: BTreeMap<String, u64>,
    feature_map: Vec<(String, String)>,
    feature_off: Vec<(String, String)>,
    guide_steps: Vec<(String, String)>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    more_features: BTreeMap<String, u64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    more_feature_map: Vec<(String, String)>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    more_feature_off: Vec<(String, String)>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    more_guide_steps: Vec<(String, String)>,
}

/// Keymotion 1.4.2 doesn't know `f`.
fn after_1_4_2(f: FeatureId) -> bool {
    kb_features::spec_of(f).since.split('.').map(|n| n.parse::<u32>().unwrap_or(0)).gt([1, 4, 2])
}

/// `all` by the features' names: what 1.4.2 knows, and the rest.
fn apart<V, C: FromIterator<(String, V)>>(all: impl IntoIterator<Item = (FeatureId, V)>) -> (C, C) {
    let (more, known): (Vec<_>, Vec<_>) = all.into_iter().partition(|(f, _)| after_1_4_2(*f));
    let named = |v: Vec<(FeatureId, V)>| v.into_iter().map(|(f, v)| (f.as_str().to_string(), v)).collect();
    (named(known), named(more))
}

/// ... and back, without the features this version doesn't know.
fn together<V, C: FromIterator<(FeatureId, V)>>(
    known: impl IntoIterator<Item = (String, V)>,
    more: impl IntoIterator<Item = (String, V)>,
) -> C {
    known.into_iter().chain(more).filter_map(|(f, v)| Some((FeatureId::parse(&f)?, v))).collect()
}

impl From<KeptByFeature> for ByFeature {
    fn from(k: KeptByFeature) -> Self {
        let off: Vec<(FeatureId, String)> = together(k.feature_off, k.more_feature_off);
        let reason = |v: &str| Reason::ALL.iter().copied().find(|r| r.as_str() == v);
        Self {
            used: together(k.features, k.more_features),
            map: together(k.feature_map, k.more_feature_map),
            off: off.into_iter().filter_map(|(f, v)| Some((f, reason(&v)?))).collect(),
            guide_steps: together(k.guide_steps, k.more_guide_steps),
        }
    }
}

impl From<ByFeature> for KeptByFeature {
    fn from(t: ByFeature) -> Self {
        let (features, more_features) = apart(t.used);
        let (feature_map, more_feature_map) = apart(t.map);
        let (feature_off, more_feature_off) = apart(t.off.into_iter().map(|(f, r)| (f, r.as_str().to_string())));
        let (guide_steps, more_guide_steps) = apart(t.guide_steps);
        Self {
            features,
            feature_map,
            feature_off,
            guide_steps,
            more_features,
            more_feature_map,
            more_feature_off,
            more_guide_steps,
        }
    }
}

/// The inbox's events.
pub const INBOX_EVENTS: [&str; 4] = ["inbox.open", "inbox.action", "survey.answer", "inbox.answer"];

/// Values the Worker takes: letters, digits and `. _ : - /`, 1–80 long.
pub fn short_value(s: &str) -> Option<String> {
    let ok = !s.is_empty() && s.len() <= 80 && s.chars().all(|c| c.is_ascii_alphanumeric() || "._:-/".contains(c));
    ok.then(|| s.to_string())
}

/// The duration bucket of a feature's seconds.
pub fn bucket(seconds: u64) -> &'static str {
    match seconds {
        s if s < 5 * 60 => "lt5m",
        s if s < 30 * 60 => "5m-30m",
        s if s < 2 * 3600 => "30m-2h",
        _ => "gt2h",
    }
}

/// One event, as the Worker takes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "UsageEvent")]
pub struct Event {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub feature: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub bucket: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub value: Option<String>,
}

impl Event {
    fn new(name: &str) -> Self {
        Event { name: name.into(), feature: None, bucket: None, value: None }
    }
    fn value(name: &str, value: &str) -> Option<Self> {
        Some(Event { value: Some(short_value(value)?), ..Event::new(name) })
    }
}

impl Tally {
    pub fn new(day: &str) -> Self {
        Tally { day: day.into(), ..Tally::default() }
    }

    pub fn note_keyboard(&mut self, k: Keyboard) {
        self.keyboard = self.keyboard.max(k);
    }

    pub fn note_connection(&mut self, c: Connection) {
        self.connections.insert(c);
    }

    pub fn note_feature(&mut self, f: FeatureId, seconds: u64) {
        *self.by_feature.used.entry(f).or_default() += seconds;
    }

    pub fn note_page(&mut self, page: &str) {
        if let Some(p) = short_value(page) {
            if self.pages.len() < 40 {
                self.pages.insert(p);
            }
        }
    }

    pub fn note_error(&mut self, key: &str) {
        if let Some(k) = short_value(key) {
            if self.errors.len() < 20 || self.errors.contains_key(&k) {
                *self.errors.entry(k).or_default() += 1;
            }
        }
    }

    pub fn note_write(&mut self, outcome: &str) {
        if let Some(o) = short_value(outcome) {
            *self.writes.entry(o).or_default() += 1;
        }
    }

    /// A keyboard seen today (`catch.rs` builds the value).
    pub fn note_seen(&mut self, value: &str) {
        if let Some(v) = short_value(value) {
            if self.seen.len() < 10 {
                self.seen.insert(v);
            }
        }
    }

    /// A feature's state on the connected keyboard.
    pub fn note_feature_state(&mut self, f: FeatureId, value: &str) {
        if let Some(v) = short_value(value) {
            if self.by_feature.map.len() < 100 {
                self.by_feature.map.insert((f, v));
            }
        }
    }

    pub fn note_feature_off(&mut self, f: FeatureId, why: Reason) {
        self.by_feature.off.insert((f, why));
    }

    pub fn note_guide_step(&mut self, f: FeatureId, value: &str) {
        if let Some(v) = short_value(value) {
            if self.by_feature.guide_steps.len() < 40 {
                self.by_feature.guide_steps.insert((f, v));
            }
        }
    }

    /// An inbox event ([`INBOX_EVENTS`]) about the message `value`.
    pub fn note_inbox(&mut self, name: &str, value: &str) {
        let Some(name) = INBOX_EVENTS.iter().find(|n| **n == name) else { return };
        if let Some(v) = short_value(value) {
            if self.inbox.len() < 40 {
                self.inbox.insert((name.to_string(), v));
            }
        }
    }

    /// Drop what the first wording of the question and the card didn't name
    /// (consent.rs [`WORDING`](super::consent::WORDING)): until the user has
    /// agreed to the new one, it isn't counted.
    pub fn keep_to_the_first_wording(&mut self) {
        self.updates.clear();
        self.notices.clear();
        self.runs.clear();
        self.read_only.clear();
    }

    pub fn note_update(&mut self, note: UpdateNote) {
        self.updates.insert(note.value().into());
    }

    pub fn note_notice(&mut self, note: NoticeNote) {
        self.notices.insert(note.value());
    }

    pub fn note_run(&mut self, note: RunNote) {
        self.runs.insert(note);
    }

    /// A keyboard is only read because of `part`, one of `kb_core::aa::PARTS`.
    pub fn note_read_only(&mut self, part: &str) {
        if kb_core::aa::PARTS.contains(&part) {
            self.read_only.insert(part.into());
        }
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        *self == Tally::new(&self.day)
    }

    /// The day as events: `active` first, then the rest. A day without any
    /// use still says the app ran (`active`).
    pub fn events(&self) -> Vec<Event> {
        let mut out = vec![Event::value(
            "active",
            match self.keyboard {
                Keyboard::None => "none",
                Keyboard::Unknown => "unknown",
                Keyboard::Known => "known",
            },
        )
        .expect("fixed value")];
        out.extend(self.connections.iter().filter_map(|c| {
            let v = serde_json::to_value(c).ok()?;
            Event::value("connection", v.as_str()?)
        }));
        for (f, secs) in &self.by_feature.used {
            out.push(Event {
                feature: Some(f.as_str().into()),
                bucket: Some(bucket(*secs).into()),
                ..Event::new("feature")
            });
        }
        out.extend(self.pages.iter().filter_map(|p| Event::value("pages", p)));
        out.extend(self.errors.keys().filter_map(|k| Event::value("error", k)));
        out.extend(self.writes.keys().filter_map(|w| Event::value("write", w)));
        out.extend(self.unsupported.iter().filter_map(|u| Event::value("unsupported", u)));
        out.extend(self.conflicts.iter().filter_map(|c| {
            let v = serde_json::to_value(c).ok()?;
            Event::value("conflict", v.as_str()?)
        }));
        out.extend(self.firmware_question.iter().filter_map(|a| Event::value("firmware-question", a)));
        out.extend(self.updates.iter().filter_map(|u| Event::value("update", u)));
        out.extend(self.notices.iter().filter_map(|n| Event::value("notice", n)));
        out.extend(self.runs.iter().filter_map(|r| {
            let v = serde_json::to_value(r).ok()?;
            Event::value("run", v.as_str()?)
        }));
        out.extend(self.read_only.iter().filter_map(|p| Event::value("read-only", p)));
        out.extend(self.crashes.iter().filter_map(|c| Event::value("crash", c)));
        out.extend(self.resources.iter().filter_map(|r| Event::value("resources", r)));
        out.extend(self.seen.iter().filter_map(|v| Event::value("seen", v)));
        let with_feature = |name: &str, f: &FeatureId, v: &str| {
            Event::value(name, v).map(|e| Event { feature: Some(f.as_str().into()), ..e })
        };
        out.extend(self.by_feature.map.iter().filter_map(|(f, v)| with_feature("feature-map", f, v)));
        out.extend(self.by_feature.off.iter().filter_map(|(f, r)| with_feature("feature-off", f, r.as_str())));
        out.extend(self.by_feature.guide_steps.iter().filter_map(|(f, v)| with_feature("guide-step", f, v)));
        out.extend(self.inbox.iter().filter_map(|(name, v)| Event::value(name, v)));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_becomes_the_events_the_worker_takes() {
        let mut t = Tally::new("2026-12-13");
        assert!(t.is_empty());
        t.note_keyboard(Keyboard::Unknown);
        t.note_keyboard(Keyboard::Known);
        t.note_keyboard(Keyboard::None);
        t.note_feature(FeatureId::LightingEffect, 0);
        t.note_feature(FeatureId::Focus, 20 * 60);
        t.note_feature(FeatureId::Focus, 15 * 60);
        t.note_page("lighting");
        t.note_page("C:\\Users\\someone");
        t.note_error("err.save");
        t.note_error("err.save");
        t.note_write("screen:done");
        t.conflicts.insert(Conflict::AjazzDriver);
        t.note_connection(Connection::Bluetooth);
        t.note_connection(Connection::Usb);
        t.note_connection(Connection::Bluetooth);
        let e = t.events();
        assert_eq!(e[0], Event::value("active", "known").unwrap(), "the best state of the day");
        let names: Vec<_> = e.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            ["active", "connection", "connection", "feature", "feature", "pages", "error", "write", "conflict"]
        );
        assert_eq!(e[1].value.as_deref(), Some("usb"));
        assert_eq!(e[2].value.as_deref(), Some("bluetooth"), "each connection once a day");
        assert_eq!(e[3].feature.as_deref(), Some("lighting.effect"));
        assert_eq!(e[3].bucket.as_deref(), Some("lt5m"));
        assert_eq!(e[4].bucket.as_deref(), Some("30m-2h"), "35 minutes of focus");
        assert_eq!(e[8].value.as_deref(), Some("ajazz-driver"));
        assert!(!serde_json::to_string(&e).unwrap().contains("Users"), "a path never passes");
        assert_eq!(serde_json::to_string(&e[5]).unwrap(), r#"{"name":"pages","value":"lighting"}"#);
    }

    #[test]
    fn keyboards_seen_feature_states_and_guide_steps_become_events() {
        let mut t = Tally::new("2026-12-13");
        t.note_seen("untested/0C45:8802/1.29/usb/3fa9c1d2e4/y/AJAZZ_AK980_V2_PRO");
        t.note_seen("has a space");
        t.note_feature_state(FeatureId::Macros, "ajazz-ak980-v2-pro/1.29/usb:untested");
        t.note_feature_state(FeatureId::LightingEffect, "ajazz-ak980-v2-pro/1.29/usb:on");
        t.note_feature_off(FeatureId::Macros, Reason::Untested);
        t.note_feature_off(FeatureId::Macros, Reason::Untested);
        t.note_guide_step(FeatureId::Macros, "ajazz-ak980-v2-pro/1.29:macros:failed-stuck");
        let e = t.events();
        let names: Vec<_> = e.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["active", "seen", "feature-map", "feature-map", "feature-off", "guide-step"]);
        assert_eq!(e[1].value.as_deref(), Some("untested/0C45:8802/1.29/usb/3fa9c1d2e4/y/AJAZZ_AK980_V2_PRO"));
        assert_eq!(e[2].feature.as_deref(), Some("lighting.effect"), "registry order");
        assert_eq!(e[4].feature.as_deref(), Some("macros"));
        assert_eq!(e[4].value.as_deref(), Some("untested"));
        assert_eq!(
            serde_json::to_string(&e[5]).unwrap(),
            r#"{"name":"guide-step","feature":"macros","value":"ajazz-ak980-v2-pro/1.29:macros:failed-stuck"}"#
        );
        let back: Tally = serde_json::from_str(&serde_json::to_string(&t).unwrap()).unwrap();
        assert_eq!(back, t, "a saved day with them reads back");
    }

    #[test]
    fn inbox_events_carry_the_message_id() {
        let mut t = Tally::new("2026-12-15");
        t.note_inbox("inbox.open", "2026-12-15-tip-profiles");
        t.note_inbox("inbox.open", "2026-12-15-tip-profiles");
        t.note_inbox("inbox.action", "reply");
        t.note_inbox("survey.answer", "2026-12-16-survey");
        t.note_inbox("inbox.deleted", "x");
        t.note_inbox("inbox.open", "has a space");
        t.note_inbox("inbox.open", &"a".repeat(81));
        let e = t.events();
        let got: Vec<_> = e.iter().skip(1).map(|e| (e.name.as_str(), e.value.as_deref().unwrap())).collect();
        assert_eq!(
            got,
            [
                ("inbox.action", "reply"),
                ("inbox.open", "2026-12-15-tip-profiles"),
                ("survey.answer", "2026-12-16-survey")
            ],
            "once a day each, known names only, values the Worker takes"
        );
        for i in 0..50 {
            t.note_inbox("inbox.open", &format!("m{i}"));
        }
        assert_eq!(t.inbox.len(), 40);
        let back: Tally = serde_json::from_str(&serde_json::to_string(&t).unwrap()).unwrap();
        assert_eq!(back, t);
    }

    #[test]
    fn updates_notifications_and_runs_are_counted_once_a_day_each() {
        let mut t = Tally::new("2026-12-31");
        for _ in 0..3 {
            t.note_update(UpdateNote::Found);
            t.note_update(UpdateNote::Failed(UpdateFailure::Offline));
            t.note_update(UpdateNote::Mode(UpdateMode::Notify));
            t.note_notice(NoticeNote::Shown("reply"));
            t.note_notice(NoticeNote::Clicked("reply"));
            t.note_notice(NoticeNote::OffWindows);
            t.note_run(RunNote::Tray);
            t.note_run(RunNote::Window);
            t.note_run(RunNote::SignIn);
            t.note_read_only("light");
            t.note_read_only("unknown effect mode 99");
        }
        let e = t.events();
        let got: Vec<String> =
            e.iter().skip(1).map(|e| format!("{} {}", e.name, e.value.as_deref().unwrap())).collect();
        assert_eq!(
            got,
            [
                "update failed-offline",
                "update found",
                "update mode-notify",
                "notice clicked-reply",
                "notice off-windows",
                "notice shown-reply",
                "run window",
                "run tray",
                "run sign-in",
                "read-only light",
            ]
        );
        let back: Tally = serde_json::from_str(&serde_json::to_string(&t).unwrap()).unwrap();
        assert_eq!(back, t);
        // A day begun by 1.4.2 reads as one without them.
        let old: Tally = serde_json::from_str(r#"{"day":"2026-12-31","pages":["inbox"],"updates":[]}"#).unwrap();
        assert!(old.notices.is_empty() && old.runs.is_empty() && old.read_only.is_empty());
    }

    /// The Worker leaves out a value that isn't on its list, without a word
    /// to the app: the two must be the same.
    #[test]
    fn the_worker_knows_every_value() {
        let worker = include_str!("../../../../services/keymotion-api/src/validate.ts");
        let list = |name: &str| -> Vec<String> {
            let (_, rest) = worker.split_once(&format!("export const {name} = [")).expect(name);
            let (items, _) = rest.split_once("] as const").expect(name);
            items.split('"').skip(1).step_by(2).map(str::to_string).collect()
        };
        use crate::dto::UpdateFailure as F;
        let updates = [UpdateNote::Found, UpdateNote::Done]
            .into_iter()
            .chain([F::Offline, F::NoRelease, F::Signature, F::KeyboardBusy, F::Other].map(UpdateNote::Failed))
            .chain([UpdateMode::Notify, UpdateMode::Auto, UpdateMode::Off].map(UpdateNote::Mode));
        assert_eq!(updates.map(|u| u.value().to_string()).collect::<Vec<_>>(), list("UPDATES"));
        let runs = [RunNote::Window, RunNote::Tray, RunNote::SignIn];
        let run = |r: RunNote| serde_json::to_value(r).unwrap().as_str().unwrap().to_string();
        assert_eq!(runs.map(run).to_vec(), list("RUNS"));
        assert_eq!(kb_core::aa::PARTS.to_vec(), list("PARTS"));
        let kinds = list("NOTICE_KINDS");
        for kind in crate::notices::Kind::ALL.map(|k| k.name()).into_iter().chain([crate::notices::SEVERAL]) {
            assert!(kinds.iter().any(|k| k == kind), "{kind}");
        }
        for what in ["\"shown\"", "\"quiet\"", "\"clicked\"", "\"off-app\"", "\"off-windows\""] {
            assert!(worker.contains(what), "{what}");
        }
    }

    #[test]
    fn buckets_and_values() {
        assert_eq!(bucket(299), "lt5m");
        assert_eq!(bucket(300), "5m-30m");
        assert_eq!(bucket(7199), "30m-2h");
        assert_eq!(bucket(7200), "gt2h");
        assert_eq!(short_value("0C45:FEFE").as_deref(), Some("0C45:FEFE"));
        assert_eq!(short_value("has space"), None);
        assert_eq!(short_value(""), None);
        assert_eq!(short_value(&"a".repeat(81)), None);
    }

    /// A later version's day: what this one doesn't know costs nothing else.
    #[test]
    fn what_a_later_version_counted_is_left_out() {
        let later = r#"{"day":"2027-02-01","keyboard":"several","connections":["usb","satellite"],
            "conflicts":["another"],"runs":["tray","asleep"],"pages":["keymap"],
            "features":{"focus":60,"somethingNew":5},"moreFeatures":{"actions":7,"another":1},
            "featureMap":[["focus","x:on"],["somethingNew","x:on"]],"moreFeatureMap":[["actions","x:on"]],
            "featureOff":[["macros","untested"],["macros","tooNew"],["somethingNew","untested"]],
            "guideSteps":[["somethingNew","x:y:worked"]]}"#;
        let t: Tally = serde_json::from_str(later).unwrap();
        let on = |f| (f, "x:on".to_string());
        let want = Tally {
            pages: ["keymap".to_string()].into(),
            connections: [Connection::Usb].into(),
            runs: [RunNote::Tray].into(),
            by_feature: ByFeature {
                used: [(FeatureId::Focus, 60), (FeatureId::Actions, 7)].into(),
                map: [on(FeatureId::Focus), on(FeatureId::Actions)].into(),
                off: [(FeatureId::Macros, Reason::Untested)].into(),
                guide_steps: BTreeSet::new(),
            },
            ..Tally::new("2027-02-01")
        };
        assert_eq!(t, want);
    }

    #[test]
    fn a_saved_day_reads_back() {
        let mut t = Tally::new("2026-12-13");
        t.note_feature(FeatureId::Agents, 90);
        t.unsupported.insert("3151:4002".into());
        let back: Tally = serde_json::from_str(&serde_json::to_string(&t).unwrap()).unwrap();
        assert_eq!(back, t);
    }
}
