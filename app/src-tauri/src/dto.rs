//! Types shared with the UI. `cargo test` exports them to
//! `app/src/bindings/*.ts` through ts-rs, so the UI never re-declares them.

use crate::settings::{StoredKeymap, StoredLayer, StoredMacro, StoredMacros, StoredStep};
use kb_core::DetectedKeyboard;
use kb_devices::{Capability, ConnectionKind, Model};
use kb_protocol::sonix::keymap::{KeyAction, Layer, MacroPlay, MouseButton, UsageGroup};
use kb_protocol::sonix::macros::{MacroStep, StepKind};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum Connection {
    Usb,
    Dongle,
    Bluetooth,
}

impl From<ConnectionKind> for Connection {
    fn from(k: ConnectionKind) -> Self {
        match k {
            ConnectionKind::Usb => Self::Usb,
            ConnectionKind::Dongle => Self::Dongle,
            ConnectionKind::Bluetooth => Self::Bluetooth,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum Feature {
    Lighting,
    PerKeyRgb,
    Keymap,
    Macros,
    Options,
    Screen,
    Clock,
    Battery,
}

impl From<Capability> for Feature {
    fn from(c: Capability) -> Self {
        match c {
            Capability::Lighting => Self::Lighting,
            Capability::PerKeyRgb => Self::PerKeyRgb,
            Capability::Keymap => Self::Keymap,
            Capability::Macros => Self::Macros,
            Capability::Options => Self::Options,
            Capability::Screen => Self::Screen,
            Capability::Clock => Self::Clock,
            Capability::Battery => Self::Battery,
        }
    }
}

/// What the app offers in one connection mode of a model, for the
/// connection map and "switch to USB to unlock" guidance in the UI.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ModeInfo {
    pub connection: Connection,
    pub features: Vec<Feature>,
    pub verified: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ScreenInfo {
    pub width: u32,
    pub height: u32,
    pub verified: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct KeyGeo {
    pub id: String,
    pub label: String,
    pub led: u8,
    /// Default HID usage; 0xAF is the Fn key (never remapped).
    pub hid: u8,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct RectGeo {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct KnobGeo {
    pub x: f32,
    pub y: f32,
    pub d: f32,
}

/// Physical layout in key units, straight from the model file.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GeometryInfo {
    pub width: f32,
    pub height: f32,
    pub source: String,
    pub screen: Option<RectGeo>,
    pub knob: Option<KnobGeo>,
    pub keys: Vec<KeyGeo>,
}

impl GeometryInfo {
    pub fn from_model(g: &kb_devices::Geometry) -> Self {
        Self {
            width: g.width,
            height: g.height,
            source: g.source.clone(),
            screen: g.screen.map(|r| RectGeo { x: r.x, y: r.y, w: r.w, h: r.h }),
            knob: g.knob.map(|k| KnobGeo { x: k.x, y: k.y, d: k.d }),
            keys: g
                .keys
                .iter()
                .map(|k| KeyGeo {
                    id: k.id.clone(),
                    label: k.label.clone(),
                    led: k.led,
                    hid: k.hid,
                    x: k.x,
                    y: k.y,
                    w: k.w,
                    h: k.h,
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Battery {
    pub percent: u8,
    /// Unix epoch milliseconds of the reading.
    #[ts(type = "number")]
    pub read_at_ms: u64,
}

/// Whether the keyboard behind the 2.4 GHz receiver answers (receiver.rs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum ReceiverLink {
    /// Not asked yet, or asking now.
    Checking,
    /// It answered: on the radio.
    Answering,
    /// No answer, twice: off, out of reach, or on another connection.
    Silent,
}

/// How long the keyboard waits without a key press before it sleeps (the
/// settings page, `04 17`): one of the four values the page takes. The
/// minutes are the AK980 PRO's and nearly every other's; what a keyboard's
/// own are is in [`SettingsOffer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum SleepTime {
    #[serde(rename = "never")]
    Never,
    #[serde(rename = "1min")]
    OneMinute,
    #[serde(rename = "5min")]
    FiveMinutes,
    #[serde(rename = "30min")]
    ThirtyMinutes,
}

/// The keyboard's own settings (the "04 xx" settings page, `04 17`): stored
/// on the keyboard, in force on every connection, with Keymotion closed too.
/// The keyboard cannot report them; the page is always written whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct KeyboardSettings {
    pub sleep: SleepTime,
    /// 1–5; 1 is the quickest (2–3 ms on the cable, AJAZZ's driver says).
    pub response_level: u8,
    pub lock_windows_key: bool,
    pub lock_alt_f4: bool,
    pub lock_alt_tab: bool,
}

impl KeyboardSettings {
    /// What AJAZZ's driver shows on a fresh install: 5 min, level 2,
    /// nothing locked. The card starts there when nothing was written yet.
    pub fn driver_default() -> Self {
        Self::from_protocol(&kb_protocol::sonix::settings::KeyboardSettings::driver_default())
    }

    /// What the keyboard's own maker's program starts with.
    pub fn default_of(spec: &kb_devices::SettingsSpec) -> Self {
        let sleep = match spec.sleep_default {
            0 => SleepTime::Never,
            1 => SleepTime::OneMinute,
            3 => SleepTime::ThirtyMinutes,
            _ => SleepTime::FiveMinutes,
        };
        Self { sleep, ..Self::driver_default() }
    }

    pub fn to_protocol(self) -> kb_protocol::sonix::settings::KeyboardSettings {
        use kb_protocol::sonix::settings::Sleep;
        kb_protocol::sonix::settings::KeyboardSettings {
            sleep: match self.sleep {
                SleepTime::Never => Sleep::Never,
                SleepTime::OneMinute => Sleep::OneMinute,
                SleepTime::FiveMinutes => Sleep::FiveMinutes,
                SleepTime::ThirtyMinutes => Sleep::ThirtyMinutes,
            },
            response_level: self.response_level,
            lock_windows_key: self.lock_windows_key,
            lock_alt_f4: self.lock_alt_f4,
            lock_alt_tab: self.lock_alt_tab,
        }
    }

    pub fn from_protocol(s: &kb_protocol::sonix::settings::KeyboardSettings) -> Self {
        use kb_protocol::sonix::settings::Sleep;
        Self {
            sleep: match s.sleep {
                Sleep::Never => SleepTime::Never,
                Sleep::OneMinute => SleepTime::OneMinute,
                Sleep::FiveMinutes => SleepTime::FiveMinutes,
                Sleep::ThirtyMinutes => SleepTime::ThirtyMinutes,
            },
            response_level: s.response_level,
            lock_windows_key: s.lock_windows_key,
            lock_alt_f4: s.lock_alt_f4,
            lock_alt_tab: s.lock_alt_tab,
        }
    }
}

/// What Keymotion last wrote to a keyboard's settings page (per record id),
/// the only record of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StoredKeyboardSettings {
    pub settings: KeyboardSettings,
    /// When this computer wrote them and the keyboard confirmed the page
    /// (Unix ms). `None`: they came from a backup file and were not written
    /// from here since, so the keyboard may hold others.
    #[ts(type = "number | null")]
    pub written_ms: Option<u64>,
}

/// Where the settings the card shows come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum KeyboardSettingsSource {
    /// Written from this computer; the keyboard confirmed the page.
    Written,
    /// From a backup file, not written from here since.
    Backup,
    /// Nothing recorded: AJAZZ's defaults, which the keyboard may not hold.
    Default,
}

/// The keyboard settings card's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct KeyboardSettingsState {
    pub settings: KeyboardSettings,
    pub source: KeyboardSettingsSource,
    #[ts(type = "number | null")]
    pub written_ms: Option<u64>,
}

impl KeyboardSettingsState {
    /// The card of the keyboard whose records are under `record_id`.
    pub fn of_record(record_id: &str, stored: Option<&StoredKeyboardSettings>) -> Self {
        let default = || {
            let model = kb_devices::catalogue().ok()?.iter().find(|m| m.id == record_id)?;
            let spec = model.modes.iter().find_map(|m| m.settings)?;
            Some(KeyboardSettings::default_of(&spec))
        };
        match stored {
            Some(_) => Self::of(stored),
            None => Self { settings: default().unwrap_or_else(KeyboardSettings::driver_default), ..Self::of(None) },
        }
    }

    pub fn of(stored: Option<&StoredKeyboardSettings>) -> Self {
        match stored {
            Some(s) => Self {
                settings: s.settings,
                source: if s.written_ms.is_some() {
                    KeyboardSettingsSource::Written
                } else {
                    KeyboardSettingsSource::Backup
                },
                written_ms: s.written_ms,
            },
            None => Self {
                settings: KeyboardSettings::driver_default(),
                source: KeyboardSettingsSource::Default,
                written_ms: None,
            },
        }
    }
}

/// What the card of the keyboard's own settings offers: what its maker's
/// program does. Every keyboard with the page has the key response time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SettingsOffer {
    /// Minutes without a key press before it sleeps, one for each value of
    /// [`SleepTime`] in its order; the first, 0, is never. Empty: no sleep
    /// time is offered. On a keyboard that says what it holds, minutes and
    /// nothing else: what it holds is among them.
    pub sleep: Vec<u8>,
    /// What its maker's program starts with: what the guide leaves on a
    /// keyboard nobody saved anything on from here.
    pub usual: OwnSettings,
    /// What the keyboard itself says it holds; absent where it can't say.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub held: Option<OwnSettings>,
    /// What the guide sets to try them, on a keyboard that says what it
    /// holds.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub guide: Option<OwnSettings>,
    /// What the guide set on this model on another firmware and never
    /// changed back: it may still be on it, and stays until the user
    /// chooses. On a keyboard that says what it holds, only if it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub stays: Option<OwnSettings>,
}

/// Sleep time and key response time, in the keyboard's own terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct OwnSettings {
    /// Minutes without a key press before it sleeps; 0: never, or no sleep
    /// time to speak of.
    pub sleep: u8,
    /// 1–5; 1 is the quickest.
    pub response_level: u8,
}

impl SettingsOffer {
    /// Of `mode`, when it has the settings page ("04 xx"); off the cable, of
    /// the model's own cable mode. What an "AA" keyboard offers is known
    /// once it was read ([`Self::read`]).
    fn of(model: &Model, mode: &kb_devices::ModeSpec) -> Option<Self> {
        let page = |m: &kb_devices::ModeSpec| m.settings.filter(|_| !model.protocol_of(m).facts().reports_settings);
        let cable = mode.kind == ConnectionKind::Usb;
        let spec = if cable { page(mode) } else { model.modes.iter().find_map(page) }?;
        let sleep = spec.sleep.map(|[a, b, c]| vec![0, a, b, c]).unwrap_or_default();
        let usual = OwnSettings {
            sleep: sleep.get(usize::from(spec.sleep_default)).copied().unwrap_or(0),
            response_level: KeyboardSettings::default_of(&spec).response_level,
        };
        Some(Self { sleep, usual, held: None, guide: None, stays: None })
    }

    /// Of a keyboard that says it holds `held`; `wireless`: it has a battery
    /// to save, so a sleep time.
    pub fn read(held: OwnSettings, wireless: bool) -> Self {
        let mut sleep = if wireless { OwnSettings::SLEEP.to_vec() } else { Vec::new() };
        if wireless && !sleep.contains(&held.sleep) {
            sleep.push(held.sleep);
            sleep.sort_unstable();
        }
        Self { sleep, usual: held, held: Some(held), guide: Some(held.guides(wireless)), stays: None }
    }
}

impl OwnSettings {
    /// The sleep times offered. The maker's driver has a slider from 1 to 30
    /// with a mark at 1, 10, 20 and 30, and a switch for never; 5 is what
    /// its keyboards come with.
    pub const SLEEP: [u8; 6] = [0, 1, 5, 10, 20, 30];

    /// What the guide sets on a keyboard that holds this, for its user to
    /// tell: the shortest sleep time or, without one, the slowest key
    /// response; the next to it where the keyboard holds that already.
    pub fn guides(self, wireless: bool) -> Self {
        let other = |now: u8, first: u8, second: u8| if now == first { second } else { first };
        match wireless {
            true => Self { sleep: other(self.sleep, 1, 2), ..self },
            false => Self { response_level: other(self.response_level, 5, 4), ..self },
        }
    }
}

impl From<kb_core::aa::Options> for OwnSettings {
    fn from(o: kb_core::aa::Options) -> Self {
        Self { sleep: o.sleep, response_level: o.response }
    }
}

/// A change of the keyboard's own settings that isn't known to have gone
/// through (the cable came out at that moment), on one without whole ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SettingsCut {
    /// When the change was made (Unix ms): which one to put back.
    #[ts(type = "number")]
    pub at_ms: u64,
    /// What is there now is what that leaves: what was there before can go
    /// back. Else nothing is written over it.
    pub fits: bool,
    /// What the keyboard held before it; the user's own setting, where the
    /// guide's was on its way back.
    pub held: OwnSettings,
    /// It has a sleep time to speak of.
    pub wireless: bool,
    /// Its keys, colours and macros are still those of the keyboard the
    /// change was made on. Else it may be another one of its model.
    pub same: bool,
}

/// What the user chose of them; the other stays as it is on the keyboard.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct OwnChoice {
    #[ts(optional)]
    pub sleep: Option<u8>,
    #[ts(optional)]
    pub response_level: Option<u8>,
}

impl OwnChoice {
    /// What makes `to` of a keyboard that holds `from`.
    pub fn between(from: OwnSettings, to: OwnSettings) -> Self {
        Self {
            sleep: (from.sleep != to.sleep).then_some(to.sleep),
            response_level: (from.response_level != to.response_level).then_some(to.response_level),
        }
    }

    /// What a keyboard that holds `held` holds then.
    pub fn onto(self, held: OwnSettings) -> OwnSettings {
        OwnSettings {
            sleep: self.sleep.unwrap_or(held.sleep),
            response_level: self.response_level.unwrap_or(held.response_level),
        }
    }
}

impl From<OwnSettings> for kb_core::aa::Options {
    fn from(s: OwnSettings) -> Self {
        Self { sleep: s.sleep, response: s.response_level }
    }
}

impl From<OwnChoice> for kb_core::aa::OptionsPick {
    fn from(c: OwnChoice) -> Self {
        Self { sleep: c.sleep, response: c.response_level }
    }
}

/// Where the guide's try of the keyboard's own settings stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum SettingsTry {
    /// The guide's value is on the keyboard.
    Set,
    /// What it held is back on it: as the keyboard said, or as last saved
    /// from this computer.
    Back,
    /// Nothing had been saved from this computer: its maker's default is on
    /// it now.
    Default,
    /// The guide's value is still on it: putting back what was there failed,
    /// and is tried again now and then.
    Waiting,
    /// It holds neither what the guide set nor what was there before:
    /// changed meanwhile, or another keyboard of the model. Left alone.
    Other,
}

/// A keyboard the one on the cable may be, for the user to pick
/// (kb_devices `choices`).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct KeyboardChoice {
    pub model_id: String,
    pub name: String,
    pub key_count: u16,
    pub screen: Option<ScreenInfo>,
    pub geometry: GeometryInfo,
    /// Its switches are magnetic, as far as its maker's driver tells.
    pub magnetic: bool,
    /// HID usages of the keys that tell it from the other choices, the most
    /// telling first; the user presses them before it is taken.
    pub ask: Vec<u8>,
    /// HID usages of keys it doesn't have and another choice, or a bigger
    /// keyboard, does: a user whose keyboard has one of them has another
    /// keyboard.
    pub lacks: Vec<u8>,
}

impl KeyboardChoice {
    /// `m` among `all`. `None` without a drawing.
    pub fn new(m: &kb_devices::Model, all: &[&kb_devices::Model]) -> Option<Self> {
        Some(Self {
            model_id: m.id.clone(),
            name: m.name.clone(),
            key_count: m.key_count,
            screen: m.screen.as_ref().map(|s| ScreenInfo { width: s.width, height: s.height, verified: s.verified }),
            geometry: GeometryInfo::from_model(m.geometry.as_deref()?),
            magnetic: m.magnetic,
            ask: kb_devices::choices::telling_keys(m, all),
            lacks: kb_devices::choices::missing_keys(m, all),
        })
    }
}

/// A keyboard that looks like a SONiX or AJAZZ one but isn't supported yet
/// (kb_core `unknown_keyboards`): the UI offers "Request support" (card A,
/// plan Konu 3.1). Everything comes from what Windows reports, apart from
/// `identity`, read only when the user asked.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UnsupportedKeyboard {
    /// Ids and bus, "0C45:8009:usb".
    pub id: String,
    /// The name the keyboard reports, when it has one.
    pub name: Option<String>,
    /// Its firmware as people read it ("1.19"; over a receiver, the
    /// receiver's own).
    pub firmware: String,
    /// It is a 2.4 GHz receiver: the keyboard it came with has to be on the
    /// cable.
    pub receiver: bool,
    /// The keyboard it came with, when the receiver's name says one
    /// Keymotion knows.
    pub receiver_of: Option<String>,
    /// AJAZZ's own name for it, when AJAZZ's list knows its ids and name
    /// (the recognition table, Konu 3.5).
    pub ajazz_name: Option<String>,
    /// AJAZZ's list knows it, or "AJAZZ" or one of its keyboards' names is
    /// in its name; otherwise it may be another brand's.
    pub ajazz: bool,
    /// Its command collection has the "AA" layout: Keymotion may read its
    /// identity if the user says so (Konu 3.4).
    pub aa_shaped: bool,
    /// The identity read on the user's request.
    pub identity: Option<IdentityInfo>,
    /// The identity was asked for and the keyboard didn't answer.
    pub identity_failed: bool,
    /// It speaks a command family Keymotion knows, so it is among the
    /// keyboards too, for its light effects; its details help add the rest.
    pub family: bool,
    /// It is of a family Keymotion recognizes and doesn't drive yet.
    pub known_kind: bool,
    /// ... and can be asked what it is, which Keymotion does when its owner
    /// sends its details (kinds.rs).
    pub tells_itself: bool,
    /// AJAZZ's own page for it, when it is one of AJAZZ's: its light and keys
    /// can be set there meanwhile (`open_makers_page`).
    pub makers_page: Option<String>,
    /// SHA-256 of what Windows reports about it (catch.rs `fingerprint`):
    /// the same model on the same firmware gives the same value.
    pub fingerprint: String,
    /// The keyboards it may be, when its name does not say which.
    pub choices: Vec<KeyboardChoice>,
    /// The name Keymotion knows it by, when it only waits: nobody has tried
    /// it, and the keyboard beside it on the cable is one Keymotion was
    /// tried on. Unplugged, that one makes room.
    pub waiting: Option<String>,
}

/// What an "AA"-shaped keyboard said about itself (its `10` reply), read
/// on the user's request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct IdentityInfo {
    pub model_code: u16,
    pub maker_code: u16,
    pub vid: u16,
    pub pid: u16,
    pub firmware: String,
    pub screen: bool,
    pub frame_limit: u16,
    pub firmware_status: u8,
    /// AJAZZ's name for the model code, when its list has it.
    pub ajazz_name: Option<String>,
    /// The maker the maker code stands for ("AJAZZ"), when known.
    pub maker: Option<String>,
}

/// What to ask once about a keyboard opened by other owners' results.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TrialAsk {
    /// As [`TrialInfo::key`]: what the answers are kept under.
    pub key: String,
    pub steps: Vec<kb_features::UnlockStep>,
    /// "No" locks the way of writing here until the guide opens it again.
    /// Else (a keyboard this project tried, on another firmware) Keymotion
    /// only asks before it saves this again.
    pub closes: bool,
}

/// A keyboard on the cable nobody tried Keymotion with yet, or on a
/// firmware nobody tried (cards B and C, plan Konu 4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TrialInfo {
    pub standing: crate::trial::Standing,
    /// Model and firmware, "ajazz-ak980-v2-pro@1.29": what the answers and
    /// unlocks are kept under.
    pub key: String,
    /// Goes with a report about it, so one keyboard's reports come together
    /// (catch.rs `known_fingerprint`).
    pub fingerprint: String,
    /// Ways of writing open: all of them unless the model is untested; its
    /// own settings only once its owner tried them.
    pub open: Vec<kb_features::UnlockStep>,
    /// Those open because owners saw them work: nothing to try. Not one the
    /// user said didn't work here: that one is the guide's again.
    pub proven: Vec<kb_features::UnlockStep>,
    /// Those open only because this computer saved with them before: nobody
    /// has answered, here or elsewhere, and the guide still asks.
    pub used: Vec<kb_features::UnlockStep>,
    /// Steps answered "Didn't work" on this keyboard.
    pub failed: Vec<kb_features::UnlockStep>,
    /// The step the guide shows now, open for the session.
    pub trying: Option<kb_features::UnlockStep>,
    /// The step the guide shows, once something was saved on it (live
    /// lights: shown) since it was opened: "Worked" can be about it.
    pub done: Option<kb_features::UnlockStep>,
    /// The step the guide shows, when every save on it since it was opened
    /// went out and ended in an error. "Worked" can be about it too; the
    /// results say what it followed.
    pub errored: Option<kb_features::UnlockStep>,
    /// The guide has tried its own settings, or is at it.
    pub settings: Option<SettingsTry>,
}

/// One feature on a keyboard: usable, or why not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FeatureState {
    pub id: kb_features::FeatureId,
    /// `None`: usable.
    pub reason: Option<kb_features::Reason>,
}

/// A crash note from an earlier run, offered once for reporting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CrashNote {
    /// File name (`crash-….txt`): marks it seen.
    pub name: String,
    /// Its text (version, time, message), already redacted.
    pub text: String,
}

/// Which GitHub issue form to open (`.github/ISSUE_TEMPLATE/<kind>.yml`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum IssueKind {
    Bug,
    Keyboard,
    Idea,
}

/// The command family a keyboard speaks in the detected mode
/// (`kb_devices::Protocol`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub enum KeyboardProtocol {
    /// SONiX "04 xx" (feature reports on FF13).
    #[serde(rename = "sonix-ff13")]
    SonixFf13,
    /// AJAZZ "AA" (AK980 PRO firmware 769 and others).
    #[serde(rename = "ajazz-aa")]
    AjazzAa,
    /// Shinetek, reports on FF02 (AK820 MAX, AK108 V2).
    #[serde(rename = "shinetek-ff02")]
    ShinetekFf02,
    /// Shinetek's older board, reports on FF01 (AK820).
    #[serde(rename = "shinetek-ff01")]
    ShinetekFf01,
    /// SparkLink (AK820 V2, AK980 MAX and other brands').
    #[serde(rename = "sparklink")]
    SparkLink,
}

impl From<kb_devices::Protocol> for KeyboardProtocol {
    fn from(p: kb_devices::Protocol) -> Self {
        match p {
            kb_devices::Protocol::SonixFf13 => Self::SonixFf13,
            kb_devices::Protocol::AjazzAa => Self::AjazzAa,
            kb_devices::Protocol::ShinetekFf02 => Self::ShinetekFf02,
            kb_devices::Protocol::ShinetekFf01 => Self::ShinetekFf01,
            kb_devices::Protocol::SparkLink => Self::SparkLink,
        }
    }
}

/// What is known about the keyboard's command family without asking it, as
/// far as the pages need it (`kb_devices::Facts`). They look here for what
/// they need to know, never at which family it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct KeyboardFacts {
    /// Keymotion can write to it at all.
    pub writable: bool,
    /// Keymotion reads it whole when it opens it, and says then whether it
    /// may be written to and which saves read back
    /// (`KeyboardInfo.aaStatus`).
    pub read_when_opened: bool,
    /// How long the app waits for a save (`kb_devices::Facts::saves_take`).
    #[serde(skip)]
    #[ts(skip)]
    pub saves_take: Option<std::time::Duration>,
    /// Keymotion keeps backups of what the keyboard holds and can put one
    /// back; else its settings are in the app's own backup file only.
    pub backups: bool,
    /// The keyboard says itself how it stands (whether it charges, its
    /// screen); else its lights tell what they can.
    pub reports_itself: bool,
    /// It shows live frames: a preview, music, gauges, reminders. Else its
    /// light is one of its effects and nothing more.
    pub live_lights: bool,
    /// The keyboard says what its own settings are (sleep time, key
    /// response); else the app's record is all there is of them.
    pub reports_settings: bool,
    /// Reminders, calendar, agents and other short lights show by themselves.
    /// Else they show only over a live light that is on, if at all.
    pub brief_lights: bool,
    /// The keyboard says which colours its keys show now: the Overview draws
    /// them. Else the drawing stays dark, and the page says so.
    pub colors_read_back: bool,
    /// Its effects have numbers of their own (`KeyboardInfo.ownEffects`).
    pub own_effects: bool,
    /// The keyboard says that a save arrived; else the page says it was sent.
    pub confirms_saves: bool,
    /// The version its USB descriptor gives (`KeyboardInfo.firmware`) isn't
    /// its firmware's, which it tells otherwise: the pages leave it out.
    pub tells_firmware: bool,
    /// The saved lighting comes back some seconds after a preview, and the
    /// page says so.
    pub says_light_lingers: bool,
    /// The colours it reads back leave red open between two values: what was
    /// last saved tells which.
    pub red_read_back_is_open: bool,
    /// Setting the clock turns its screen to the clock page.
    pub clock_turns_the_screen: bool,
    /// An upload to its screen may replace the clock page for good.
    pub upload_replaces_clock: bool,
    /// An upload to its screen can be stopped halfway.
    pub upload_stops: bool,
    /// AJAZZ's old driver knows its firmware and can put the factory
    /// animation back.
    pub known_to_old_driver: bool,
    /// The test guide does each step itself (guide.rs), one small thing at a
    /// time: nobody of the project has such a keyboard, and what one owner saw
    /// work opens nothing for others. Else it opens the pages and watches what
    /// is saved there.
    pub guide_acts: bool,
    /// AJAZZ's own page for its keyboards of this family, for whoever doesn't
    /// want to try Keymotion on one (`open_makers_page`).
    pub makers_page: Option<&'static str>,
}

impl From<&kb_devices::Facts> for KeyboardFacts {
    fn from(f: &kb_devices::Facts) -> Self {
        Self {
            writable: f.writable,
            read_when_opened: f.read_when_opened,
            saves_take: f.saves_take,
            backups: f.backups,
            reports_itself: f.reports_itself,
            live_lights: f.live_lights,
            reports_settings: f.reports_settings,
            brief_lights: f.brief_lights,
            colors_read_back: f.colors_read_back,
            own_effects: f.own_effects,
            confirms_saves: f.confirms_saves,
            tells_firmware: f.tells_firmware,
            says_light_lingers: f.says_light_lingers,
            red_read_back_is_open: f.red_read_back_is_open,
            clock_turns_the_screen: f.clock_turns_the_screen,
            upload_replaces_clock: f.upload_replaces_clock,
            upload_stops: f.upload_stops,
            known_to_old_driver: f.known_to_old_driver,
            guide_acts: !f.results_carry,
            makers_page: f.makers_page,
        }
    }
}

/// The steps a slider offers, `min` to `max`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct LevelRange {
    pub min: u8,
    pub max: u8,
}

/// How macros count against the keyboard's macro memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub enum MacroBudgetRule {
    /// "04 xx": `(steps + slots) × 8` bytes within `MacrosState.budget`.
    #[serde(rename = "ff13")]
    Ff13,
    /// "AA": `(steps + slots) × 4` bytes within `DeviceReport.macroBytes`
    /// (512 until the keyboard reported).
    #[serde(rename = "aa")]
    Aa,
    /// SparkLink: 960 steps for 16 macros together, whatever their number.
    #[serde(rename = "steps")]
    Steps,
    /// Shinetek's: 60 steps in each macro, whatever they add up to.
    #[serde(rename = "each")]
    Each,
    /// Not known: no macros are offered.
    #[serde(rename = "unknown")]
    Unknown,
}

/// What a screen upload may hold on this keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ScreenFrameLimits {
    pub max_frames: u32,
    /// Frames proven on this kind of keyboard (more may not play).
    pub proven_frames: u32,
    /// Time one page of an upload takes.
    pub page_ms: u32,
}

/// Key actions this keyboard takes besides the ones every keyboard does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct KeyActionSupport {
    /// A key that does nothing.
    pub disabled: bool,
    /// A macro that plays while its key is held.
    pub hold_macro: bool,
    /// The keyboard takes that mode but plays it until the key is pressed
    /// again (firmware 1.06): a key set to it says so.
    pub hold_macro_broken: bool,
    /// The double-click mouse action.
    pub double_click: bool,
    /// A macro that plays until its key is pressed again.
    pub toggle_macro: bool,
    /// Mouse buttons in a macro.
    pub mouse_in_macros: bool,
    /// F13 to F24. The app's own actions need them: a key with one sends a
    /// code no other key has.
    pub high_f_keys: bool,
    /// The media keys it takes, by their usage; `null`: all of the list.
    #[ts(type = "Array<number> | null")]
    pub media: Option<&'static [u16]>,
    /// A key together with Ctrl, Shift, Alt or Win; Windows' own shortcuts
    /// among them.
    pub shortcuts: bool,
    /// Mouse buttons and the wheel on a key.
    pub mouse: bool,
    /// Its Fn layer can be changed. Where the keyboard itself decides,
    /// [`AaStatus::fn_layer_closed`] tells.
    pub fn_layer: bool,
    /// Keys of the list it can't send, by their codes, F13 and up aside.
    #[ts(type = "Array<number>")]
    pub missing_keys: &'static [u8],
}

impl KeyActionSupport {
    /// A keyboard that takes them all.
    pub const EVERY: Self = Self {
        disabled: true,
        hold_macro: true,
        hold_macro_broken: false,
        double_click: true,
        toggle_macro: true,
        mouse_in_macros: true,
        high_f_keys: true,
        media: None,
        shortcuts: true,
        mouse: true,
        fn_layer: true,
        missing_keys: &[],
    };
}

/// The keyboard's limits, for the controls that edit what it stores
/// (driver.rs `family::limits`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct KeyboardLimits {
    /// Brightness levels of effects and per-key designs, on the app's
    /// scale: 5 is the keyboard's highest in every family.
    pub brightness: LevelRange,
    /// Effect speed levels.
    pub speed: LevelRange,
    pub macro_budget: MacroBudgetRule,
    pub screen: ScreenFrameLimits,
    pub key_actions: KeyActionSupport,
    /// So many keys can do something else at the same time; each save writes
    /// all of them anew. `None`: any number, one by one.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub changed_keys: Option<u8>,
}

impl KeyboardLimits {
    /// Kept to the highest level its lights take
    /// ([`kb_devices::ModeSpec::level_max`]); one above 5 is the app's 5.
    pub fn on_lights(mut self, level_max: Option<u8>) -> Self {
        for range in [&mut self.brightness, &mut self.speed] {
            range.max = level_max.map_or(range.max, |l| l.min(range.max));
        }
        self
    }

    /// Kept to the screen this keyboard has: the maker's own frame limit,
    /// and what fits an upload of its size. Nothing is proven on a screen of
    /// another size than the AK980 PRO's.
    pub fn on_screen(mut self, screen: Option<&kb_devices::ScreenSpec>) -> Self {
        use kb_protocol::sonix::screen::Panel;
        let Some(spec) = screen else { return self };
        let Some(panel) = Panel::new(spec.width, spec.height) else { return self };
        let fit = panel.max_frames() as u32;
        let own = spec.max_frames.map_or(fit, u32::from).min(fit);
        // The "AA" family's own report can only lower it.
        self.screen.max_frames =
            if panel == Panel::AK980 || self.screen.proven_frames == 0 { self.screen.max_frames.min(own) } else { own };
        if panel != Panel::AK980 {
            self.screen.proven_frames = 0;
        }
        self
    }
}

/// Whether the battery charges, as the keyboard reports it. Only what is
/// known: the "AA" device information's charge status 1. Its other values
/// (2 on the cable with a full battery, 0 over the receiver) mean nothing
/// sure yet, so they report no state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum ChargeState {
    Charging,
}

/// Why Keymotion writes nothing to the "AA" keyboard on the cable. Every
/// write refuses with the matching backend error (device.rs `WriteBlock`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[ts(export)]
pub enum ReadOnlyReason {
    /// Its answers did not look as expected, or the full read did not
    /// finish (`reasons`: English, for the diagnostics report;
    /// `readFailed`: a new read may clear it, which the background tries,
    /// rather than data that failed the check).
    NotSane {
        reasons: Vec<String>,
        #[serde(rename = "readFailed")]
        read_failed: bool,
    },
    /// The backup of its settings could not be saved (`error`: English).
    NoBackup { error: String },
    /// After a save, the magnetic settings of this many keys were not what
    /// they had been. Keymotion never writes those, so it writes nothing to
    /// this keyboard any more, in later runs either.
    MagneticChanged { keys: u32 },
    /// The cable went, or the profile was switched, before those settings
    /// could be compared after the last save. It is done as soon as the
    /// keyboard is on that profile (from 0) again.
    Unproven { profile: u8 },
    /// Keymotion notes which keyboards it must not write to any more, and
    /// that file can't be read: it may be this one.
    NotesDamaged,
}

/// Why live lights (gauges, music, games, agents, previews) do not show on
/// the "AA" keyboard. It shows them in any effect mode, and nothing is
/// switched or put back: they are held back only for the moment the
/// keyboard ignores writes (just switched on or reset).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[ts(export)]
pub enum LiveLightsOff {
    /// Frames are held back for a moment (`reason`: the backend's text).
    Blocked { reason: String },
}

/// What the app knows about an "AA" keyboard on the cable beyond the model
/// file ([`KeyboardInfo::aa_status`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AaStatus {
    /// Set: nothing is written to it, and why.
    pub read_only: Option<ReadOnlyReason>,
    /// Set: live lights do not show on it, and why.
    pub live_lights_off: Option<LiveLightsOff>,
    /// The keyboard doesn't report its Fn layer, or that layer's factory
    /// functions: the layer can't be changed, everything else can.
    pub fn_layer_closed: bool,
    /// It holds a macro that isn't where macros are: none is written, so that
    /// none that may be real gets lost.
    pub macros_closed: bool,
    /// Replies nobody asked for keep coming: another program (AJAZZ's web
    /// page?) seems to talk to the keyboard. Nothing is blocked.
    pub other_program_suspected: bool,
    /// The backup of its settings taken before the first write (file name
    /// in the data folder's `keyboard-backups`).
    pub backup: Option<String>,
    /// The colour of its effect is known (the keyboard reports white after
    /// any write, so only one Keymotion wrote is).
    pub effect_color_known: bool,
    /// Its light is at the 5 of earlier versions, and the keyboard goes one
    /// level higher: saving the same light again takes it there.
    pub below_top: bool,
    /// Some keys have colours another program gave them, or Keymotion on
    /// another computer: no effect shows on them, and no colours are saved
    /// over them before they are taken off (`remove_key_colors`).
    pub painted_elsewhere: bool,
    /// When a save of each kind last read back from the keyboard as
    /// written, since the app connected to it: the test guide's own
    /// checks show only what happened.
    pub read_back: AaReadBack,
}

/// Unix ms of the last save of each kind that the keyboard read back as
/// written ([`AaStatus::read_back`]); `null` while none has. A save that
/// failed, or did not read back, leaves its time as it was. A restore
/// counts as a restore, not as a save of the sections it put back.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AaReadBack {
    #[ts(type = "number | null")]
    pub effect: Option<u64>,
    /// Per-key colours (and the per-key effect after them).
    #[ts(type = "number | null")]
    pub per_key: Option<u64>,
    /// A keymap layer (nothing written when it already held what was
    /// asked: the fresh read showed it).
    #[ts(type = "number | null")]
    pub keymap: Option<u64>,
    #[ts(type = "number | null")]
    pub macros: Option<u64>,
    /// A backup put back whole.
    #[ts(type = "number | null")]
    pub restore: Option<u64>,
    /// Its own settings (sleep time, key response).
    #[ts(type = "number | null")]
    pub settings: Option<u64>,
}

/// Why a keyboard backup was taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum KeyboardBackupReason {
    /// Before Keymotion first wrote to the keyboard.
    FirstConnect,
    /// Before a restore.
    BeforeRestore,
    /// The keyboard held other keys, colours or macros than Keymotion last
    /// saw on its model: another keyboard, or changes made elsewhere.
    Changed,
}

/// A backup of a keyboard's settings (`keyboard_backups`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct KeyboardBackupInfo {
    /// Its file name: what `keyboard_backup_restore` takes.
    pub file: String,
    #[ts(type = "number")]
    pub saved_at_ms: u64,
    pub reason: KeyboardBackupReason,
    pub record_id: String,
    /// Firmware version as people read it ("3.01").
    pub firmware: String,
    /// Taken from the keyboard on the cable now (same USB ids and
    /// firmware): only such a backup can be restored.
    pub matches: bool,
    /// It knows its effect's colour. If not, a restore that changes the
    /// effect needs one (`color` of `keyboard_backup_restore`).
    pub color_known: bool,
    /// The Fn layer is in it (the keyboard reported it then) and goes back
    /// with it.
    pub holds_fn: bool,
    /// What its magnetic switches were set to is in it. That doesn't go back.
    pub holds_magnetic: bool,
    /// The keyboard's own profile it is of, from 1, on one that shows only
    /// the active one: it goes back only while that profile is on.
    pub profile: Option<u8>,
    /// Its file can't be read, or isn't what was saved: it can't go back, and
    /// nothing but its name is known (`reason` and the rest say nothing).
    pub damaged: bool,
}

/// A key a restore left as the keyboard has it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct KeptKey {
    pub layer: KeymapLayer,
    /// The "AA" keymap slot.
    pub slot: u8,
    /// The key's LED (its id in the app), when the slot is a key.
    pub led: Option<u8>,
    /// Why (English).
    pub reason: String,
}

/// What a restore wrote.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct KeyboardRestoreResult {
    /// The sections written, in English ("base layer", "Fn layer",
    /// "effect", "per-key table", "macros"); unchanged ones are not.
    pub written: Vec<String>,
    pub kept: Vec<KeptKey>,
    /// The effect the keyboard shows now, as the Lighting page's record
    /// holds one, when its colour is known; `null`: not known (or per-key
    /// mode), so the record is not either.
    pub effect: Option<EffectRequest>,
    /// The backup's effect, left out because this keyboard doesn't have it
    /// (an earlier version offered it, or nobody knows it).
    pub effect_left: Option<u8>,
    /// The light went back as off: the backup says it with a number that is
    /// no effect of this keyboard.
    pub effect_off: bool,
    /// The light was left as it is: nobody knows for certain what the backup
    /// says of it.
    pub effect_unsure: bool,
}

impl From<kb_core::spark::Restored> for KeyboardRestoreResult {
    fn from(r: kb_core::spark::Restored) -> Self {
        let parts = [("base layer", r.keys > 0), ("effect", !r.lights.is_empty()), ("macros", !r.macros.is_empty())];
        Self {
            written: parts.into_iter().filter(|(_, wrote)| *wrote).map(|(name, _)| name.to_string()).collect(),
            kept: r
                .kept
                .into_iter()
                .map(|cell| KeptKey {
                    layer: KeymapLayer::Base,
                    slot: cell,
                    led: Some(cell),
                    reason: "one of the keyboard's own functions, or an advanced one".into(),
                })
                .collect(),
            effect: None,
            effect_left: None,
            effect_off: false,
            effect_unsure: false,
        }
    }
}

impl From<kb_core::aa::RestoreReport> for KeyboardRestoreResult {
    fn from(r: kb_core::aa::RestoreReport) -> Self {
        Self {
            written: r.written.iter().map(|s| s.to_string()).collect(),
            kept: r
                .kept
                .into_iter()
                .map(|k| KeptKey {
                    layer: match k.layer {
                        Layer::Base => KeymapLayer::Base,
                        Layer::Fn => KeymapLayer::Fn,
                    },
                    slot: k.slot,
                    led: k.led,
                    reason: k.reason,
                })
                .collect(),
            effect: None,
            effect_left: r.effect_left,
            effect_off: r.effect_off,
            effect_unsure: r.effect_unsure,
        }
    }
}

/// How the keyboard's screen stands, as the keyboard itself says (the "AA"
/// device information; kb-protocol `aa::screen::PictureFormat`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum ReportedScreen {
    /// It stands as its maker's list says.
    #[default]
    AsListed,
    /// It stands the other way round: as wide as the list says it is high.
    Turned,
    /// The keyboard says it has no screen.
    Missing,
}

impl ReportedScreen {
    /// What the screen's two bytes say (`DeviceInfo::screen_bytes`).
    pub fn of(bytes: [u8; 2]) -> Self {
        use kb_protocol::aa::{info::NO_SCREEN, screen::PictureFormat};
        match bytes {
            [NO_SCREEN, _] => Self::Missing,
            _ if PictureFormat::of(bytes).turned => Self::Turned,
            _ => Self::AsListed,
        }
    }

    /// `spec` as the screen stands: what the app makes and shows pictures
    /// for, and the size an upload must have. `None` without a screen.
    pub fn stands(self, spec: &kb_devices::ScreenSpec) -> Option<kb_devices::ScreenSpec> {
        let mut s = spec.clone();
        match self {
            Self::AsListed => {}
            Self::Turned => std::mem::swap(&mut s.width, &mut s.height),
            Self::Missing => return None,
        }
        Some(s)
    }
}

/// What a keyboard reports about itself on the cable (driver.rs
/// `Driver::device_info`; the "AA" family's device information). The
/// "04 xx" family reports nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DeviceReport {
    /// Battery level (%).
    pub battery: Option<u8>,
    pub charge: Option<ChargeState>,
    /// Frames an upload to its screen may hold: the "AA" `tftMaxFrames`,
    /// at most 140; 1 (a still picture) when a firmware other than 769
    /// reports none.
    pub screen_max_frames: Option<u32>,
    /// Bytes of macro memory the macro editor may fill: the "AA"
    /// keyboard's, at most one flash page after the table
    /// (`kb_protocol::aa::macros::edit_capacity`).
    pub macro_bytes: Option<u32>,
    pub screen: ReportedScreen,
    /// The bytes it comes from, for the driver's side: whether a picture may
    /// go without the test guide (trial.rs `screen_waits`).
    #[serde(skip)]
    #[ts(skip)]
    pub screen_bytes: [u8; 2],
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct KeyboardInfo {
    /// Stable identity: record id + connection.
    pub key: String,
    pub model_id: String,
    /// The command family of the detected mode.
    pub protocol: KeyboardProtocol,
    /// What is known about that family.
    pub facts: KeyboardFacts,
    /// What the app keys this keyboard's records by (keymap, macros, what
    /// its screen shows): the model id in the "04 xx" family, `<model>.aa`
    /// in the "AA" family.
    pub record_id: String,
    pub limits: KeyboardLimits,
    /// The battery level is read on the cable too (else the last Bluetooth
    /// reading stands in there).
    pub battery_over_usb: bool,
    /// What the keyboard reports about itself on the cable; absent when it
    /// reports nothing ("04 xx").
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub device: Option<DeviceReport>,
    /// An "AA" keyboard on the cable, once the app read it: read-only or
    /// not, live lights, the backup, the conflict hint. Absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub aa_status: Option<AaStatus>,
    pub model_name: String,
    /// The user picked this model for it (choice.rs); it can be taken back.
    pub by_choice: bool,
    /// Its switches are magnetic: how far they travel is not changed here.
    pub magnetic: bool,
    /// Its key lights have one colour: there is none to choose.
    pub one_color: bool,
    /// The built-in effects its lights have ([`EffectInfo::id`]), as its
    /// maker's program shows them.
    pub effects: Vec<u8>,
    /// Those of them past the family's own: nobody has seen what they look
    /// like, and they wait for [`kb_features::UnlockStep::MoreEffects`].
    pub more_effects: Vec<u8>,
    /// The same with what each of them takes, on a keyboard whose effects are
    /// none of the app's list (`KeyboardFacts.ownEffects`): by its model, or
    /// once it is open and has told them.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub own_effects: Option<Vec<OwnEffect>>,
    /// The colours such effects are chosen from, where they take no others
    /// ([`OwnColors::Row`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub own_colors: Option<ColorRow>,
    /// The light it shows now, one chosen with its own keys too. Only where
    /// the keyboard says so, and its effects are its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub effect_now: Option<EffectRequest>,
    /// It says by itself when another light is chosen with its own keys.
    pub tells_light: bool,
    /// Lights that come by themselves, where each of them costs writes
    /// (alert_lights.rs). Left out where they cost nothing
    /// (`KeyboardFacts.briefLights`) or can't come.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub alert_lights: Option<AlertLightsInfo>,
    pub vendor: String,
    pub layout: String,
    pub key_count: u16,
    pub has_knob: bool,
    pub has_side_light: bool,
    pub screen: Option<ScreenInfo>,
    pub connection: Connection,
    pub product: Option<String>,
    /// Firmware version over the cable, as people read it ("1.06").
    pub firmware: Option<String>,
    /// Features usable right now in this connection mode.
    pub features: Vec<Feature>,
    /// What every connection mode of this model offers.
    pub modes: Vec<ModeInfo>,
    pub has_command_channel: bool,
    pub has_display_channel: bool,
    /// On the cable, and its command channel takes nothing: connected, but
    /// not answering (device.rs `ChannelFailed`).
    pub stalled: bool,
    pub ble_name: Option<String>,
    pub ble_address: Option<String>,
    /// Bluetooth only: the paired keyboard says it is connected right now.
    pub ble_connected: bool,
    /// 2.4 GHz receiver only: whether the keyboard behind it answers.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub link: Option<ReceiverLink>,
    /// What the guide or a live light changed on the keyboard, by its steps,
    /// and can't go back yet: Keymotion paused it, a second keyboard is on the
    /// cable, another program talks to this one. It goes back later by
    /// itself; what is chosen on the keyboard until then is replaced. Only
    /// the AK820 MAX tells of a light chosen on it: that one stays, if
    /// Keymotion is running and the cable is in at that moment.
    /// `macros`: the guide's macro is on Page Down until then, which types
    /// its nine letters.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub put_back_waits: Option<Vec<kb_features::UnlockStep>>,
    /// The guide's macro was put on Page Down, and nobody has said that the key
    /// is itself again (`macro-gone`): it may still type its letters. Also
    /// after a restart.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub macro_unseen: Option<bool>,
    /// It waits for this profile of the keyboard's own (from 0), which has to
    /// be chosen on it. Not there when it waits for anything else, the
    /// keyboard's switch between Windows and Mac too.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub put_back_profile: Option<u8>,
    /// It was sent often enough and did not read back: it goes again once the
    /// cable was out.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub put_back_replug: Option<bool>,
    /// The last key code (HID usage, as in `KeyActionInfo.key.code`) the
    /// keyboard's own report carries in this connection: 0x65 or 0xFF on the
    /// keyboards seen so far. Windows drops a code past it, so F13–F24
    /// (0x68–0x73) never arrive from a keyboard that ends at 0x65. A code up
    /// to it is one Windows would take; whether the keyboard sends it is
    /// another matter. Absent when not known: nothing is said about it then.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub top_key: Option<u16>,
    /// The same for its media keys (`KeyActionInfo.media.usage`).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub top_media: Option<u16>,
    pub battery: Option<Battery>,
    pub geometry: Option<GeometryInfo>,
    /// On the cable, a keyboard nobody tried yet or on a new firmware:
    /// where it stands and what is open (catch.rs `trial_info`).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub trial: Option<TrialInfo>,
    /// Ways of writing open because owners of keyboards like this one saw
    /// them work: asked about once, after the first save (trial.rs `to_ask`).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub ask: Option<TrialAsk>,
    /// Its own settings (sleep time, key response), when it has them.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub settings: Option<SettingsOffer>,
    /// It is without them: a change was cut off, and what it held before is
    /// kept here.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub settings_cut: Option<SettingsCut>,
    /// Every feature of the registry: usable, or why not (catch.rs
    /// `feature_states`; the "reason" code).
    pub feature_states: Vec<FeatureState>,
}

impl KeyboardInfo {
    /// [`Self::from_detected_as`] with nothing remembered.
    #[cfg(test)]
    pub fn from_detected(k: &DetectedKeyboard, battery: Option<Battery>, device: Option<DeviceReport>) -> Self {
        Self::from_detected_as(k, battery, device, ReportedScreen::default())
    }

    /// `device`: what the keyboard reported about itself, if anything;
    /// `remembered`: how it last said its screen stands, for when it says
    /// nothing now.
    pub fn from_detected_as(
        k: &DetectedKeyboard,
        battery: Option<Battery>,
        device: Option<DeviceReport>,
        remembered: ReportedScreen,
    ) -> Self {
        let m: &Model = k.model;
        let protocol = k.protocol();
        let own = crate::driver::family::own_lights(protocol, (k.mode.vid, k.mode.pid));
        // One entry per connection mode: the detected mode for this
        // connection, the model file's first of each other kind.
        let mut kinds: Vec<ConnectionKind> = Vec::new();
        for mode in &m.modes {
            if !kinds.contains(&mode.kind) {
                kinds.push(mode.kind);
            }
        }
        // The screen as this keyboard says it stands, now or when it was last
        // on the cable; the list only knows the model. Without one, no page
        // offers pictures.
        let reported = device.as_ref().map_or(remembered, |d| d.screen);
        let screen = m.screen.as_ref().and_then(|s| reported.stands(s));
        let usable = |kind: ConnectionKind, f: &Feature| {
            *f != Feature::Screen || kind != k.connection || reported != ReportedScreen::Missing
        };
        let modes = kinds
            .into_iter()
            .filter_map(|kind| if kind == k.connection { Some(k.mode) } else { m.mode(kind) })
            .map(|mode| ModeInfo {
                connection: mode.kind.into(),
                features: kb_core::mode_capabilities(m, mode)
                    .into_iter()
                    .map(Feature::from)
                    .filter(|f| usable(mode.kind, f))
                    .collect(),
                verified: mode.verified,
            })
            .collect();
        Self {
            key: k.key(),
            model_id: m.id.clone(),
            protocol: protocol.into(),
            facts: protocol.facts().into(),
            record_id: k.record_id(),
            limits: crate::driver::family::limits(protocol, k.firmware, device.as_ref())
                .on_lights(k.mode.level_max)
                .on_screen(screen.as_ref()),
            battery_over_usb: protocol.facts().battery_on_cable,
            device,
            aa_status: None,
            model_name: m.name.clone(),
            by_choice: m.by_choice,
            magnetic: m.magnetic,
            one_color: k.mode.one_color,
            effects: match &own {
                Some(own) => own.effects.iter().map(|e| e.mode).collect(),
                None if protocol.facts().own_effects => Vec::new(),
                None => EffectInfo::on(k.mode),
            },
            own_effects: own.as_ref().map(|own| own.effects.clone()),
            own_colors: own.as_ref().and_then(|own| own.colors.clone()),
            effect_now: None,
            tells_light: own.is_some_and(|own| own.tells),
            alert_lights: None,
            more_effects: k.mode.more_effects.clone(),
            vendor: m.vendor.clone(),
            layout: m.layout.clone(),
            key_count: m.key_count,
            has_knob: m.has_knob,
            has_side_light: m.has_side_light,
            screen: screen.map(|s| ScreenInfo { width: s.width, height: s.height, verified: s.verified }),
            connection: k.connection.into(),
            product: k.product.clone(),
            firmware: k.firmware.map(kb_devices::firmware_text),
            features: k.capabilities().into_iter().map(Feature::from).filter(|f| usable(k.connection, f)).collect(),
            modes,
            has_command_channel: k.command.is_some(),
            has_display_channel: k.display.is_some(),
            // Known by the device actor, once it asked.
            stalled: false,
            ble_name: k.ble.as_ref().map(|b| b.name.clone()),
            ble_address: k.ble.as_ref().map(|b| b.address_text.clone()),
            // Windows' "connected" property, by its events (kb-transport
            // `PairedWatch`). Without a paired entry to ask, its HID
            // collections tell: Windows lists them only while connected.
            ble_connected: k.connection == ConnectionKind::Bluetooth
                && k.ble.as_ref().map_or(k.standard_collections > 0, |b| b.connected),
            link: None,
            put_back_waits: None,
            macro_unseen: None,
            put_back_profile: None,
            put_back_replug: None,
            // Read by the device actor, from the report descriptors.
            top_key: None,
            top_media: None,
            battery,
            geometry: m.geometry.as_deref().map(GeometryInfo::from_model),
            trial: None,
            ask: None,
            settings: SettingsOffer::of(m, k.mode),
            settings_cut: None,
            feature_states: Vec::new(),
        }
    }

    /// In use now: on the cable, over the 2.4 GHz receiver while the
    /// keyboard answers behind it, or over Bluetooth while Windows sees it
    /// connected. A paired keyboard that is away (another channel, asleep,
    /// off), or one that doesn't answer behind the receiver, is listed too,
    /// but is not here.
    pub fn present(&self) -> bool {
        match self.connection {
            Connection::Usb => true,
            Connection::Dongle => self.link == Some(ReceiverLink::Answering),
            Connection::Bluetooth => self.ble_connected,
        }
    }

    /// Lights can be drawn on its keys for a while (music, gauges, an
    /// agent's signal): it has lights, their places are known, and its family
    /// shows live frames. Whether it keeps colours key by key is another
    /// matter.
    pub fn live_lights(&self) -> bool {
        self.features.contains(&Feature::Lighting) && self.geometry.is_some() && self.facts.live_lights
    }

    /// Live lights go to it now: it is on the cable, takes commands and shows
    /// them. One that can't counts as no keyboard for every light, so nothing
    /// says that they show.
    pub fn takes_live_lights(&self) -> bool {
        self.connection == Connection::Usb && self.has_command_channel && self.live_lights()
    }

    /// Its connection as usage data counts it (Konu 5b.5), while present.
    pub fn usage_connection(&self) -> Option<crate::usage::tally::Connection> {
        use crate::usage::tally::Connection as C;
        self.present().then_some(match self.connection {
            Connection::Usb => C::Usb,
            Connection::Dongle => C::Dongle,
            Connection::Bluetooth => C::Bluetooth,
        })
    }

    /// Which entry the app shows when it sees the keyboard more than one
    /// way, lowest first: the cable; the 2.4 GHz receiver while the
    /// keyboard answers behind it, or Bluetooth while the keyboard says it
    /// is connected; the receiver not asked yet; the receiver the keyboard
    /// does not answer behind; Bluetooth not known to be connected. The
    /// tray follows it, and the UI's `useActiveKeyboard` (lib/store.ts) does
    /// the same.
    pub fn focus_rank(&self) -> u8 {
        match (self.connection, self.ble_connected, self.link) {
            (Connection::Usb, ..) => 0,
            (Connection::Dongle, _, Some(ReceiverLink::Answering)) | (Connection::Bluetooth, true, _) => 1,
            (Connection::Dongle, _, None | Some(ReceiverLink::Checking)) => 2,
            (Connection::Dongle, _, Some(ReceiverLink::Silent)) => 3,
            (Connection::Bluetooth, false, _) => 4,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Connection, EffectInfo, Feature, GeometryInfo, KeyActionSupport, KeyboardInfo, KeyboardLimits,
        KeyboardProtocol, KeymapCatalog, LevelRange, MacroBudgetRule, ScreenFrameLimits,
    };
    use kb_core::detect::BlePeer;
    use kb_transport::hid::{Bus, HidInterface};

    fn collection(pid: u16, usage_page: u16, bus: Bus) -> HidInterface {
        HidInterface {
            vid: 0x0C45,
            pid,
            release: 0x0138,
            usage_page,
            usage: 1,
            interface_number: -1,
            bus,
            manufacturer: None,
            product: None,
            product_stored: false,
            serial: None,
            path: format!("path-{pid:x}-{usage_page:x}"),
        }
    }

    /// The entry the tray and the UI show, out of what the app sees.
    fn shown(interfaces: &[HidInterface], ble: &[BlePeer]) -> Connection {
        let infos: Vec<KeyboardInfo> =
            kb_core::detect(interfaces, ble).iter().map(|k| KeyboardInfo::from_detected(k, None, None)).collect();
        infos.iter().min_by_key(|k| k.focus_rank()).expect("a keyboard").connection
    }

    #[test]
    fn a_receiver_does_not_hide_a_connected_bluetooth_keyboard() {
        let receiver =
            HidInterface { product: Some("AJAZZ AK980 PRO 2.4G".into()), ..collection(0xFEFE, 0xFF60, Bus::Usb) };
        let bluetooth = collection(0xFEFE, 0x0001, Bus::Bluetooth);
        let peer = |connected| BlePeer {
            name: "AK980 PRO-1".into(),
            address: 1,
            address_text: "00:00:00:00:00:01".into(),
            connected,
        };
        // The keyboard is on Bluetooth and the receiver is still plugged in:
        // whether a keyboard answers behind the receiver is not known.
        assert_eq!(shown(&[receiver.clone(), bluetooth.clone()], &[peer(true)]), Connection::Bluetooth);
        // Bluetooth paired but not connected: the keyboard may well be on
        // the receiver.
        assert_eq!(shown(&[receiver.clone(), bluetooth.clone()], &[peer(false)]), Connection::Dongle);
        // No paired entry to ask (not listed yet): Windows lists the
        // Bluetooth collections only while the keyboard is connected
        // (measured 2026-12-12), so they tell.
        assert_eq!(shown(&[receiver.clone(), bluetooth], &[]), Connection::Bluetooth);
        // Paired, not connected, nothing else: still shown, as not connected,
        // but not in use: no keyboard for the usage data and the agents.
        assert_eq!(shown(&[], &[peer(false)]), Connection::Bluetooth);
        let away = KeyboardInfo::from_detected(&kb_core::detect(&[], &[peer(false)])[0], None, None);
        assert!(!away.present() && away.usage_connection().is_none());
        let on = KeyboardInfo::from_detected(&kb_core::detect(&[], &[peer(true)])[0], None, None);
        assert_eq!(on.usage_connection(), Some(crate::usage::tally::Connection::Bluetooth));
        // The cable comes first, whatever else is there.
        let cable = HidInterface { product: Some("AK980 PRO".into()), ..collection(0x8009, 0xFF13, Bus::Usb) };
        assert_eq!(shown(&[receiver, cable], &[peer(true)]), Connection::Usb);
    }

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
    }

    /// `m` on the cable by its `mode`, as the pages are told about it.
    fn on_the_cable(m: &'static kb_devices::Model, mode: &'static kb_devices::ModeSpec) -> KeyboardInfo {
        // The channels of the two families (`kb_core::shape`).
        let channels: [(u16, u16, &str); 2] = match m.protocol_of(mode).as_str() {
            "sonix-ff13" => [
                (0xFF13, 0x01, "06 13 ff 09 01 a1 01 75 08 95 40 09 02 81 02 09 03 91 02 09 04 b1 02 c0"),
                (0xFF68, 0x61, "06 68 ff 09 61 a1 01 75 08 95 40 09 62 81 02 96 00 10 09 63 91 02 c0"),
            ],
            "ajazz-aa" => [
                (0xFF68, 0x61, "06 68 ff 09 61 a1 01 75 08 95 40 09 62 81 02 09 63 91 02 c0"),
                (0xFF67, 0x61, "06 67 ff 09 61 a1 01 75 08 95 40 09 64 81 02 96 08 10 09 63 91 02 c0"),
            ],
            // One channel; the other is one they have for nothing of ours.
            "shinetek-ff02" => [
                (0xFF02, 0x02, "06 02 ff 09 02 a1 01 75 08 95 40 09 03 81 00 09 04 91 00 c0"),
                (0xFF01, 0xFF01, "06 01 ff 0a 01 ff a1 01 85 06 09 2f 15 00 26 ff 00 75 08 95 03 81 00 c0"),
            ],
            "shinetek-ff01" => [
                (0xFF01, 0x01, "06 01 ff 09 01 a1 01 85 07 75 08 95 3f 09 04 91 02 09 03 b1 02 c0"),
                (0xFF00, 0x01, "06 00 ff 09 01 a1 01 85 03 19 f1 29 f8 15 00 25 01 75 01 95 08 81 02 c0"),
            ],
            "sparklink" => [
                (0xFFB0, 0x01, "06 b0 ff 09 01 a1 01 75 08 95 40 09 02 81 02 09 03 91 02 c0"),
                (0xFFF0, 0x01, "06 f0 ff 09 01 a1 01 75 08 95 40 09 02 81 02 09 03 91 02 c0"),
            ],
            other => panic!("say here which channels a keyboard of the {other} family has"),
        };
        let product = mode.product_is.first().or(mode.product_contains.as_ref()).cloned();
        let interfaces: Vec<HidInterface> = [(1, 6)]
            .into_iter()
            .chain(channels.map(|(page, usage, _)| (page, usage)))
            .map(|(usage_page, usage)| HidInterface {
                vid: mode.vid,
                usage,
                product: product.clone().filter(|p| !p.is_empty()),
                ..collection(mode.pid, usage_page, Bus::Usb)
            })
            .collect();
        let pick = kb_devices::choices::Pick { model: m, vid: mode.vid, pid: mode.pid };
        let picked = if m.by_choice { vec![pick] } else { Vec::new() };
        let found = kb_core::classify_chosen(&interfaces, &[], &picked, false, |i| {
            channels.iter().find(|c| c.0 == i.usage_page).map(|c| hex(c.2))
        });
        assert_eq!(found.keyboards.len(), 1, "{}", m.id);
        KeyboardInfo::from_detected(&found.keyboards[0], None, None)
    }

    /// What the pages are told about a keyboard because of its command family,
    /// for every keyboard there is.
    #[test]
    fn the_pages_are_told_about_every_keyboard_what_its_family_is_known_for() {
        let keys =
            |yes| KeyActionSupport { disabled: yes, hold_macro: yes, double_click: yes, ..KeyActionSupport::EVERY };
        let shinetek = KeyActionSupport {
            toggle_macro: false,
            mouse_in_macros: false,
            high_f_keys: false,
            media: Some(&crate::shinetek::MEDIA_KEYS),
            shortcuts: false,
            mouse: false,
            fn_layer: false,
            missing_keys: &crate::shinetek::NO_TARGETS,
            ..keys(false)
        };
        for m in kb_devices::catalogue().unwrap() {
            for mode in m.modes_of(kb_devices::ConnectionKind::Usb) {
                let info = on_the_cable(m, mode);
                let json = serde_json::to_value(&info).unwrap();
                let family = json["protocol"].as_str().unwrap();
                assert_eq!(family, m.protocol_of(mode).as_str());
                let (suffix, battery, budget, proven_frames, actions) = match family {
                    "sonix-ff13" => ("", false, "ff13", 135, keys(true)),
                    "ajazz-aa" => (".aa", true, "aa", 0, keys(false)),
                    "shinetek-ff02" => (".st", true, "each", 0, shinetek),
                    "shinetek-ff01" => (".st1", false, "unknown", 0, KeyActionSupport { media: Some(&[]), ..shinetek }),
                    "sparklink" => (
                        ".spark",
                        false,
                        "steps",
                        0,
                        KeyActionSupport {
                            double_click: false,
                            toggle_macro: false,
                            mouse_in_macros: false,
                            high_f_keys: false,
                            media: info.limits.key_actions.media,
                            ..KeyActionSupport::EVERY
                        },
                    ),
                    other => panic!("say here what a keyboard of the {other} family is known for"),
                };
                let (ff13, aa, spark) = (family == "sonix-ff13", family == "ajazz-aa", family == "sparklink");
                let media = [("sparklink", 14), ("shinetek-ff02", 18), ("shinetek-ff01", 0)];
                let media = media.into_iter().find_map(|(of, keys)| (of == family).then_some(keys));
                assert_eq!(info.limits.key_actions.media.map(<[u16]>::len), media);
                assert_eq!(json["recordId"], format!("{}{suffix}", m.id));
                assert_eq!(json["batteryOverUsb"], battery, "{}", m.id);
                let facts = serde_json::json!({
                    "writable": true,
                    "readWhenOpened": aa || spark,
                    "backups": aa || spark,
                    "reportsItself": aa || spark || family == "shinetek-ff02",
                    "liveLights": !(spark || family == "shinetek-ff01"),
                    "reportsSettings": aa,
                    "briefLights": ff13 || aa,
                    "colorsReadBack": ff13 || aa || spark,
                    "ownEffects": !ff13 && !aa,
                    "confirmsSaves": ff13 || aa || spark,
                    "tellsFirmware": spark,
                    "saysLightLingers": aa,
                    "redReadBackIsOpen": ff13,
                    "clockTurnsTheScreen": ff13,
                    "uploadReplacesClock": aa,
                    "uploadStops": aa,
                    "knownToOldDriver": ff13,
                    "guideActs": !ff13 && !aa,
                    "makersPage": m.protocol_of(mode).facts().makers_page,
                });
                assert_eq!(json["facts"], facts);
                // Nothing says that a live light shows on a family without.
                let shows = info.geometry.is_some() && info.features.contains(&Feature::Lighting);
                assert_eq!(info.takes_live_lights(), shows && !spark && family != "shinetek-ff01", "{}", m.id);
                // "AA" and Shinetek's have no level 0, and one ends at 4.
                let x87 = m.id == "board-x87pro-aa" && mode.pid == 0x80A1;
                let levels = LevelRange { min: u8::from(!(ff13 || spark)), max: if x87 { 4 } else { 5 } };
                let limits = KeyboardLimits {
                    brightness: levels,
                    speed: levels,
                    macro_budget: info.limits.macro_budget,
                    screen: ScreenFrameLimits { max_frames: 140, proven_frames, page_ms: 145 },
                    key_actions: actions,
                    changed_keys: (family == "shinetek-ff01").then_some(12),
                };
                assert_eq!(info.limits, limits.on_screen(m.screen.as_ref()), "{}", m.id);
                assert_eq!(json["limits"]["macroBudget"], budget);
                assert_eq!(json["limits"].get("changedKeys").is_some(), family == "shinetek-ff01");
                assert_eq!(json.get("device").or(json.get("aaStatus")), None, "nothing it said yet");
            }
        }
    }

    #[test]
    fn an_ff13_keyboard_reports_todays_limits() {
        let cable =
            HidInterface { product: Some("AK980 PRO".into()), release: 0x0106, ..collection(0x8009, 0xFF13, Bus::Usb) };
        let found = kb_core::detect(&[cable], &[]);
        let info = KeyboardInfo::from_detected(&found[0], None, None);
        assert_eq!(info.protocol, KeyboardProtocol::SonixFf13);
        assert_eq!((info.record_id.as_str(), info.key.as_str()), ("ajazz-ak980-pro", "ajazz-ak980-pro:Usb"));
        assert!(!info.battery_over_usb);
        assert_eq!(info.device, None);
        assert!(info.takes_live_lights());
        let l = info.limits;
        assert_eq!((l.brightness, l.speed), (LevelRange { min: 0, max: 5 }, LevelRange { min: 0, max: 5 }));
        assert_eq!(l.macro_budget, MacroBudgetRule::Ff13);
        assert_eq!(l.screen, ScreenFrameLimits { max_frames: 140, proven_frames: 135, page_ms: 145 });
        assert_eq!(
            l.key_actions,
            KeyActionSupport { hold_macro: false, hold_macro_broken: true, ..KeyActionSupport::EVERY }
        );
        // One entry per connection, as before: what each mode offers.
        let modes: Vec<(Connection, usize)> = info.modes.iter().map(|m| (m.connection, m.features.len())).collect();
        // The cable's seven include the settings page (`options`). Over the
        // receiver: what the registry offers there (the battery, and the
        // clock and the effect once verified).
        let receiver = kb_core::app_capabilities(found[0].model, kb_devices::ConnectionKind::Dongle).len();
        assert!(receiver >= 1, "the battery is read over the receiver");
        assert_eq!(modes, vec![(Connection::Usb, 7), (Connection::Dongle, receiver), (Connection::Bluetooth, 1)]);

        let json = serde_json::to_value(&info).unwrap();
        assert_eq!(json["protocol"], "sonix-ff13");
        assert_eq!(json["recordId"], "ajazz-ak980-pro");
        assert_eq!(json["batteryOverUsb"], false);
        assert_eq!(json["limits"]["macroBudget"], "ff13");
        assert_eq!(json["limits"]["screen"]["maxFrames"], 140);
        assert_eq!(json["limits"]["keyActions"]["holdMacro"], false);
        assert!(json.get("device").is_none(), "left out when the keyboard reports nothing");
        assert!(json.get("topKey").is_none() && json.get("topMedia").is_none(), "left out while not known");
    }

    /// Writes each model's geometry and the effect catalog for the UI's
    /// browser-only mock backend, so the mock never drifts from Rust.
    #[test]
    fn export_mock_geometry() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/bindings");
        std::fs::create_dir_all(&dir).unwrap();
        let catalog = serde_json::to_string_pretty(&EffectInfo::catalog()).unwrap();
        std::fs::write(dir.join("lighting-catalog.json"), catalog + "\n").unwrap();
        // What the stand-in keyboards of the pages take (lib/offline.ts).
        let facts: std::collections::BTreeMap<&str, super::KeyboardFacts> =
            kb_devices::Protocol::ALL.iter().map(|p| (p.as_str(), p.facts().into())).collect();
        let facts = serde_json::to_string_pretty(&facts).unwrap();
        std::fs::write(dir.join("family-facts.json"), facts + "\n").unwrap();
        let keymap = serde_json::to_string_pretty(&KeymapCatalog::build()).unwrap();
        std::fs::write(dir.join("keymap-catalog.json"), keymap + "\n").unwrap();
        for m in kb_devices::described() {
            let Some(g) = &m.geometry else { continue };
            let json = serde_json::to_string_pretty(&GeometryInfo::from_model(g)).unwrap();
            std::fs::write(dir.join(format!("geometry-{}.json", m.id)), json + "\n").unwrap();
        }
    }
}

/// A settings file that could not be read at start-up and went back to its
/// defaults. The old file was kept beside it (`backup`); the UI names the
/// record once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SettingsReset {
    /// File name, e.g. `keymap.json`.
    pub file: String,
    /// Name of the kept copy; `None` when it could not be moved aside (it is
    /// then left in place and not overwritten).
    pub backup: Option<String>,
}

impl From<crate::settings::Reset> for SettingsReset {
    fn from(r: crate::settings::Reset) -> Self {
        Self { file: r.file, backup: r.backup }
    }
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UiEnvironment {
    pub app_version: String,
    /// Windows 11 Mica backdrop is active behind the webview.
    pub mica: bool,
    pub os_build: u32,
    /// Since when Keymotion's data is on this computer (ms), if Windows
    /// says: the Store build asks for a rating only after a while.
    pub data_since_ms: Option<f64>,
}

/// Running in the background (tray.rs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BackgroundSettings {
    /// Closing the window hides it; the app goes on in the tray.
    pub close_to_tray: bool,
    /// Windows starts the app (hidden) when the user signs in.
    pub start_with_windows: bool,
    /// The startup entry is there but Task Manager or Settings turned it
    /// off. Sent back `false` with `start_with_windows`, it is turned on
    /// again.
    #[serde(default)]
    pub start_turned_off: bool,
    /// Only Windows' startup settings can change it now (read only; the
    /// Store build, whose startup task the user turned off there, or a
    /// policy set).
    #[serde(default)]
    pub start_locked: bool,
    /// Windows starts the app when the user signs in only to look for new
    /// messages (look.rs): no window, some 10 seconds, and it ends. Off
    /// while `start_with_windows` is on, which makes it unnecessary.
    #[serde(default)]
    pub look_at_sign_in: bool,
}

/// Windows' own pages the app opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum WindowsPage {
    /// Settings › Apps › Startup.
    StartupApps,
    /// Microsoft Store › Downloads and updates.
    StoreUpdates,
    /// Settings › Apps › Installed apps.
    InstalledApps,
    /// Microsoft Store: the window to rate Keymotion.
    StoreReview,
    /// Settings › System › Notifications.
    Notifications,
}

/// Why a reminder's picture didn't come on the keyboard's screen, for the
/// Windows notification about it: one short sentence each ([`CardSkipReason`];
/// with the cards turned off on the page, nobody waits for one).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CardSkipWords {
    pub live_off: String,
    pub no_cable: String,
    pub meeting: String,
    pub budget: String,
}

impl CardSkipWords {
    pub fn why(&self, reason: CardSkipReason) -> Option<&str> {
        match reason {
            CardSkipReason::CardsOff => None,
            CardSkipReason::LiveOff => Some(&self.live_off),
            CardSkipReason::NoCable => Some(&self.no_cable),
            CardSkipReason::Meeting => Some(&self.meeting),
            CardSkipReason::Budget => Some(&self.budget),
        }
    }
}

impl Default for CardSkipWords {
    fn default() -> Self {
        let s = str::to_string;
        Self {
            live_off: s("The picture didn't come on the keyboard's screen: Live screen is off."),
            no_cable: s("The picture didn't come on the keyboard's screen: the cable isn't connected."),
            meeting: s("The picture didn't come on the keyboard's screen: a meeting is showing there."),
            budget: s("The picture didn't come on the keyboard's screen: today's picture limit is reached."),
        }
    }
}

/// How the window says what an agent's light is about ("On the keyboard
/// now"), for the notification that comes instead (alert_lights.rs). `line` has
/// the places `{agent}` and `{what}`; `some` is an agent without a name.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AgentWords {
    pub line: String,
    pub some: String,
    pub cli: String,
    pub done: String,
    pub attention: String,
    pub error: String,
    pub busy: String,
    pub info: String,
}

impl Default for AgentWords {
    fn default() -> Self {
        let s = str::to_string;
        Self {
            line: s("{agent}: {what}"),
            some: s("AI agent"),
            cli: s("Command line"),
            done: s("it finished its work"),
            attention: s("it is waiting for your approval"),
            error: s("it stopped with an error"),
            busy: s("it is working"),
            info: s("it has something to tell you"),
        }
    }
}

/// The tray menu's words and the background notice, in the UI language.
/// Templates keep their `{name}` places and plural forms
/// (`{n, plural, one {…} other {…}}`); the backend fills them in (i18n.rs).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TrayTexts {
    /// The UI language: "en", "tr", "ru" or "zh-CN". It picks the plural
    /// forms, how a date further than tomorrow is written ("Nov 14",
    /// "14.11", "11月14日") and the documentation site's folder.
    pub locale: String,
    pub open: String,
    pub no_keyboard: String,
    /// `{n}`: percent.
    pub battery: String,
    pub conn_usb: String,
    pub conn_dongle: String,
    pub conn_bluetooth: String,
    /// A paired Bluetooth keyboard Windows does not see connected.
    pub conn_bluetooth_off: String,
    /// After the cable's name: the keyboard on it takes nothing.
    #[serde(default = "default_conn_silent")]
    pub conn_silent: String,
    pub focus: String,
    pub focus_start: String,
    pub focus_pause: String,
    pub focus_resume: String,
    pub focus_skip: String,
    pub focus_stop: String,
    pub phase_focus: String,
    pub phase_break: String,
    /// Block `{n}` of `{total}`.
    pub round: String,
    /// `{min}`.
    pub left: String,
    pub paused: String,
    /// `{blocks}` blocks, `{min}` minutes in all.
    pub ready: String,
    pub reminders: String,
    pub reminders_on: String,
    pub reminders_off: String,
    /// `{time}`, `{title}`.
    pub reminders_next: String,
    pub reminders_none: String,
    pub tomorrow: String,
    pub gauges: String,
    /// Music mode's switch.
    pub music: String,
    pub profiles: String,
    pub default_profile: String,
    pub quit: String,
    pub hidden_title: String,
    pub hidden_body: String,
    /// Today's lights that come by themselves are used up, and the agents'
    /// part of them: said with the first notification that comes instead.
    #[serde(default)]
    pub alerts_full: String,
    #[serde(default)]
    pub alerts_full_agents: String,
    /// Such a notification's title, for a meeting without a name.
    #[serde(default)]
    pub alert_meeting: String,
    #[serde(default)]
    pub card_skip_words: CardSkipWords,
    #[serde(default)]
    pub agent_words: AgentWords,
    /// The line of a reminder's notification that an agent set. `{agent}`.
    #[serde(default)]
    pub reminder_by_agent: String,
    /// The notification that an agent proposes changes for the keys.
    /// `{agent}`.
    #[serde(default)]
    pub proposal_title: String,
    #[serde(default)]
    pub proposal_body: String,
    /// The menu's first line while a new version waits. `{version}`.
    pub update_available: String,
    /// The same once it is downloaded, to install it now. `{version}`.
    pub update_ready: String,
    /// Added to the icon's tooltip while a new version waits.
    pub update_tooltip: String,
    /// The line while a game session runs. `{name}`, `{time}`.
    pub game: String,
    /// The play time in it: `{h}` and `{min}`, `{min}`, under a minute.
    pub game_hours: String,
    pub game_minutes: String,
    pub game_less: String,
    /// Profiles ▸ the per-app profiles' switch.
    pub auto_profile: String,
    /// The notification that a new version is ready. `{version}`.
    pub notice_ready_title: String,
    pub notice_ready_body: String,
    pub notice_install: String,
    pub notice_later: String,
    /// The notification after an update. `{version}`.
    pub notice_installed_title: String,
    /// Its line when the app installed the update by itself.
    pub notice_installed_auto: String,
    pub notice_whats_new: String,
    /// The notification that this version is no longer supported (the
    /// window's card says the same). `{version}`: the lowest that is.
    pub notice_required_title: String,
    pub notice_required_body: String,
    /// The keyboard's battery is low (15 % or less): the notification's
    /// title and line (`{model}`, `{n}`).
    #[serde(default = "default_battery_low_title")]
    pub battery_low_title: String,
    #[serde(default = "default_battery_low_body")]
    pub battery_low_body: String,
    /// Almost empty (5 % or less).
    #[serde(default = "default_battery_empty_title")]
    pub battery_empty_title: String,
    #[serde(default = "default_battery_empty_body")]
    pub battery_empty_body: String,
    /// Added to the icon's tooltip while the battery is low. `{n}`.
    #[serde(default = "default_battery_low_tooltip")]
    pub battery_low_tooltip: String,
    /// Added to it while a message waits to be read. `{count}`: the unread
    /// messages (a plural form).
    #[serde(default = "default_unread_tooltip")]
    pub unread_tooltip: String,
    /// Keyboard models' names in the UI language, by model id, for the
    /// models sold under another name there (Chinese: 黑爵 AK980 V2（带屏版）).
    /// A model not listed keeps its model file's name.
    #[serde(default)]
    #[ts(type = "Record<string, string>")]
    pub model_names: std::collections::BTreeMap<String, String>,
    /// The inbox's line ("Inbox"; the unread count follows in brackets).
    /// Without it, the backend's own word in `locale` (messages/texts.rs).
    #[serde(default)]
    #[ts(optional)]
    pub inbox: Option<String>,
    /// A key's action could not open what it is for: the notification's
    /// title (`{name}`), and its line when it is not there any more.
    #[serde(default = "default_action_missing_title")]
    pub action_missing_title: String,
    #[serde(default = "default_action_missing_body")]
    pub action_missing_body: String,
    /// A key with an action was pressed too often and rests. `{key}`.
    #[serde(default = "default_action_fast_title")]
    pub action_fast_title: String,
    #[serde(default = "default_action_fast_body")]
    pub action_fast_body: String,
    /// A key's text was not typed: a program run as administrator, or a
    /// game or full-screen program, is in front.
    #[serde(default = "default_action_text_title")]
    pub action_text_title: String,
    #[serde(default = "default_action_admin_body")]
    pub action_admin_body: String,
    #[serde(default = "default_action_game_body")]
    pub action_game_body: String,
    /// The same, as a button or a menu had the keys.
    #[serde(default = "default_action_field_body")]
    pub action_field_body: String,
    /// The same, as Ctrl, Shift, Alt or Win was held.
    #[serde(default = "default_action_held_body")]
    pub action_held_body: String,
}

fn default_action_missing_title() -> String {
    "Couldn't open {name}".into()
}
fn default_action_missing_body() -> String {
    "It may have been moved or deleted. Choose it again on the Key mapping page.".into()
}
fn default_action_fast_title() -> String {
    "{key} is paused for 10 seconds".into()
}
fn default_action_fast_body() -> String {
    "It was pressed many times in a row; the key may be stuck. It works again after 10 seconds without a press.".into()
}

fn default_action_text_title() -> String {
    "The text couldn't be typed".into()
}
fn default_action_admin_body() -> String {
    "The program in front runs as administrator, and Windows doesn't let other programs type into it.".into()
}
fn default_action_held_body() -> String {
    "Ctrl, Shift, Alt or the Windows key was held down. Let go of it, then press the key again.".into()
}
fn default_action_field_body() -> String {
    "The cursor isn't in a text box. Click where the text should go, then press the key again.".into()
}
fn default_action_game_body() -> String {
    "Your saved text isn't typed while a game or a full-screen program is in front.".into()
}

fn default_conn_silent() -> String {
    "no answer".into()
}
fn default_battery_low_title() -> String {
    "Keyboard battery low".into()
}
fn default_battery_low_body() -> String {
    "{model}: {n}%. Plug in the cable to charge it.".into()
}
fn default_battery_empty_title() -> String {
    "Keyboard battery almost empty".into()
}
fn default_battery_empty_body() -> String {
    "{model}: {n}%. Plug in the cable.".into()
}
fn default_battery_low_tooltip() -> String {
    "keyboard battery {n}%".into()
}
fn default_unread_tooltip() -> String {
    "{count, plural, one {# unread message} other {# unread messages}}".into()
}

/// Until the UI has sent its words (a start with Windows, before the page
/// has loaded).
impl Default for TrayTexts {
    fn default() -> Self {
        let s = |t: &str| t.to_string();
        Self {
            locale: s("en"),
            open: s("Open Keymotion"),
            no_keyboard: s("No keyboard connected"),
            battery: s("battery {n}%"),
            conn_usb: s("USB cable"),
            conn_dongle: s("2.4 GHz receiver"),
            conn_bluetooth: s("Bluetooth"),
            conn_bluetooth_off: s("Bluetooth: not connected"),
            conn_silent: default_conn_silent(),
            focus: s("Focus timer"),
            focus_start: s("Start"),
            focus_pause: s("Pause"),
            focus_resume: s("Resume"),
            focus_skip: s("Skip to the next phase"),
            focus_stop: s("Stop"),
            phase_focus: s("Focus"),
            phase_break: s("Break"),
            round: s("Block {n}/{total}"),
            left: s("{min} min left"),
            paused: s("Paused"),
            ready: s("Ready: {blocks, plural, one {# block} other {# blocks}}, {min} min"),
            reminders: s("Reminders"),
            reminders_on: s("Reminders on"),
            reminders_off: s("Reminders off"),
            reminders_next: s("Next: {time} · {title}"),
            reminders_none: s("No reminders coming up"),
            tomorrow: s("tomorrow"),
            gauges: s("System gauges on the keys"),
            music: s("Music mode"),
            profiles: s("Profiles"),
            default_profile: s("Factory settings"),
            quit: s("Quit"),
            hidden_title: s("Still running"),
            hidden_body: s("To open it again, click the Keymotion icon next to the clock."),
            alerts_full: s("Today's alert lights are used up. Until midnight, alerts come as notifications."),
            alerts_full_agents: s("Today's agent lights are used up. Until midnight, agents' news comes as notifications."),
            alert_meeting: s("A meeting is about to start"),
            card_skip_words: CardSkipWords::default(),
            agent_words: AgentWords::default(),
            reminder_by_agent: s("A reminder from an AI agent: {agent}"),
            proposal_title: s("There is a proposal for your keys"),
            proposal_body: s("{agent} made it. Click to look at it: nothing changes until you save."),
            update_available: s("Update available: Keymotion {version}"),
            update_ready: s("Install now: Keymotion {version}"),
            update_tooltip: s("update available"),
            game: s("Playing {name} · {time}"),
            game_hours: s("{h} h {min} min"),
            game_minutes: s("{min} min"),
            game_less: s("under 1 min"),
            auto_profile: s("Switch by app"),
            notice_ready_title: s("A new version of Keymotion is out: {version}"),
            notice_ready_body: s("Installing it closes the app and opens it again in a few seconds."),
            notice_install: s("Update now"),
            notice_later: s("Later"),
            notice_installed_title: s("Keymotion {version} installed"),
            notice_installed_auto: s("It updated by itself while the computer wasn't in use."),
            notice_whats_new: s("What's new"),
            notice_required_title: s("Update Keymotion"),
            notice_required_body: s(
                "This version is no longer supported. Version {version} or later is needed to keep working with your keyboard safely.",
            ),
            battery_low_title: default_battery_low_title(),
            battery_low_body: default_battery_low_body(),
            battery_empty_title: default_battery_empty_title(),
            battery_empty_body: default_battery_empty_body(),
            battery_low_tooltip: default_battery_low_tooltip(),
            unread_tooltip: default_unread_tooltip(),
            model_names: Default::default(),
            inbox: None,
            action_missing_title: default_action_missing_title(),
            action_missing_body: default_action_missing_body(),
            action_fast_title: default_action_fast_title(),
            action_fast_body: default_action_fast_body(),
            action_text_title: default_action_text_title(),
            action_admin_body: default_action_admin_body(),
            action_game_body: default_action_game_body(),
            action_field_body: default_action_field_body(),
            action_held_body: default_action_held_body(),
        }
    }
}

/// One LED and its colour (live frames, mirror read-back, per-key tables).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, Serialize, TS)]
#[ts(export)]
pub struct LedColor {
    pub led: u8,
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

/// A firmware effect and which controls it responds to.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EffectInfo {
    pub id: u8,
    /// English vendor name; the UI translates it.
    pub name: String,
    pub brightness: bool,
    pub speed: bool,
    pub color: bool,
    pub rainbow: bool,
    /// 0, 2 or 4 selectable directions.
    pub directions: u8,
    /// How direction 0 moves (1 is the other way), for directional effects.
    pub motion: Option<EffectMotion>,
    pub factory_default: bool,
}

/// How a directional effect moves with direction 0; 1 runs the other way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum EffectMotion {
    /// 0 down, 1 up.
    Vertical,
    /// 0 right, 1 left.
    Horizontal,
    /// 0 counter-clockwise, 1 clockwise.
    Rotation,
    /// A train of lights along the LED order: 0 forward, 1 backward.
    Path,
    /// 0 up-right, 1 down-left.
    Diagonal,
}

impl From<kb_protocol::sonix::Motion> for EffectMotion {
    fn from(m: kb_protocol::sonix::Motion) -> Self {
        use kb_protocol::sonix::Motion as M;
        match m {
            M::Vertical => Self::Vertical,
            M::Horizontal => Self::Horizontal,
            M::Rotation => Self::Rotation,
            M::Path => Self::Path,
            M::Diagonal => Self::Diagonal,
        }
    }
}

/// How it stands with the lights that come by themselves (a reminder's, a
/// meeting's, an agent's) on a keyboard where each of them costs writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum AlertLightsState {
    /// Its owner hasn't seen a live light work in the guide yet.
    Locked,
    /// Its keys are painted one by one: each such light would save all their
    /// colours anew.
    Painted,
    /// Keymotion holds them back for this model (remote.rs).
    Paused,
    Off,
    On,
    /// Today's are used up.
    Full,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AlertLightsInfo {
    pub state: AlertLightsState,
    /// How many came today.
    pub used: u32,
    /// How many may come in a day; `null`: as many as there are.
    pub limit: Option<u32>,
    /// Of them, how many for agents.
    pub agents: Option<u32>,
    /// How many of agents may still come today.
    pub agents_left: Option<u32>,
    /// A light that stays is on: they show over it, and aren't counted.
    pub over: bool,
    /// One that comes now lights the keys.
    pub shows: bool,
}

/// What colours one of a keyboard's own effects takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum OwnColors {
    /// One of the keyboard's row ([`ColorRow::colors`]), or many at once.
    Row,
    /// A fade between two ([`ColorRow::fades`]).
    Fades,
    None,
}

/// The colours a keyboard's own effects are chosen from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ColorRow {
    /// `#rrggbb`. Many at once comes after the last one.
    pub colors: Vec<String>,
    /// From, to. A save names a fade by the colour in the same place of
    /// `colors`, the one after the last by many at once.
    pub fades: Vec<[String; 2]>,
    /// The colours themselves can be changed on the keyboard.
    pub change: bool,
}

/// An effect of a keyboard that has a list of its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct OwnEffect {
    /// Its number in the app's records ([`EffectRequest::mode`]), which no
    /// other family has.
    pub mode: u8,
    /// As its maker calls it, in English; `null`: the app's texts have a name
    /// for its number, or nobody gave it one.
    pub name: Option<String>,
    pub speed: bool,
    /// It runs one way or the other.
    pub direction: bool,
    pub colors: OwnColors,
}

impl EffectInfo {
    /// The ids of the effects a keyboard has in `mode`, in the catalogue's
    /// order; the extra ones it may still have to try are among them.
    pub fn on(mode: &kb_devices::ModeSpec) -> Vec<u8> {
        let own = kb_protocol::sonix::EFFECTS.iter().map(|e| e.id).filter(|id| !mode.no_effects.contains(id));
        own.chain(mode.more_effects.iter().copied()).collect()
    }

    pub fn catalog() -> Vec<Self> {
        use kb_protocol::{
            aa::effect::MORE_EFFECTS,
            sonix::{caps, EFFECTS, FACTORY_EFFECT},
        };
        EFFECTS
            .iter()
            .chain(&MORE_EFFECTS)
            .map(|e| Self {
                id: e.id,
                name: e.name.to_string(),
                brightness: e.has(caps::BRIGHTNESS),
                speed: e.has(caps::SPEED),
                color: e.has(caps::COLOR),
                rainbow: e.has(caps::RAINBOW),
                directions: if e.has(caps::DIRECTION4) {
                    4
                } else if e.has(caps::DIRECTION2) {
                    2
                } else {
                    0
                },
                motion: e.motion.map(EffectMotion::from),
                factory_default: e.id == FACTORY_EFFECT,
            })
            .collect()
    }
}

/// Keyboard clock sync state.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ClockStatus {
    /// Set the clock when the keyboard connects over USB, at most once a day.
    pub auto_sync: bool,
    /// Last successful sync, Unix time in milliseconds.
    pub last_sync_ms: Option<f64>,
}

impl From<crate::settings::ClockSettings> for ClockStatus {
    fn from(c: crate::settings::ClockSettings) -> Self {
        Self { auto_sync: c.auto_sync, last_sync_ms: c.last_sync_ms.map(|ms| ms as f64) }
    }
}

/// What the UI believes the keyboard shows, so the mirror can resolve the
/// read-back's ambiguous red byte (`04 F5` reports red as `2·r mod 256`).
#[derive(Debug, Clone, serde::Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MirrorHint {
    /// Brightness level (0–5) of the saved effect or design.
    pub brightness: u8,
    /// Single-colour firmware effect: its colour, `#RRGGBB`.
    pub color: Option<String>,
    /// Per-key design: the saved colours (keys not listed are off).
    pub keys: Option<Vec<LedColor>>,
}

/// Effect settings as the UI edits them.
#[derive(Debug, Clone, PartialEq, serde::Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EffectRequest {
    pub mode: u8,
    /// `#RRGGBB`
    pub color: String,
    pub rainbow: bool,
    pub brightness: u8,
    pub speed: u8,
    pub direction: u8,
    /// Which of the keyboard's colours it is ([`ColorRow::colors`], from 1).
    /// Asked for with another colour than that one's, where
    /// [`ColorRow::change`] is set: that one becomes `color`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub swatch: Option<u8>,
}

pub fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

pub fn parse_hex(s: &str) -> Result<[u8; 3], String> {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 {
        return Err(format!("invalid colour `{s}`"));
    }
    let v = u32::from_str_radix(h, 16).map_err(|_| format!("invalid colour `{s}`"))?;
    Ok([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

impl EffectRequest {
    pub fn to_settings(&self) -> Result<kb_protocol::sonix::EffectSettings, String> {
        Ok(kb_protocol::sonix::EffectSettings {
            mode: self.mode,
            color: parse_hex(&self.color)?,
            rainbow: self.rainbow,
            brightness: self.brightness,
            speed: self.speed,
            direction: self.direction,
        })
    }
}

/// The colour as it is, with no calibration in between.
impl From<kb_protocol::sonix::EffectSettings> for EffectRequest {
    fn from(s: kb_protocol::sonix::EffectSettings) -> Self {
        Self {
            mode: s.mode,
            color: hex(s.color),
            rainbow: s.rainbow,
            brightness: s.brightness,
            speed: s.speed,
            direction: s.direction,
            swatch: None,
        }
    }
}

/// sRGB → LED colour calibration, per channel (R, G, B).
#[derive(Debug, Clone, Copy, PartialEq, serde::Deserialize, Serialize, TS)]
#[ts(export)]
pub struct Calibration {
    /// Exponent per channel; 1.0 sends raw values.
    pub gamma: [f32; 3],
    /// Gain per channel, 0.0–1.0 (white balance).
    pub gain: [f32; 3],
}

impl From<kb_core::color::LedCalibration> for Calibration {
    fn from(c: kb_core::color::LedCalibration) -> Self {
        Self { gamma: c.gamma, gain: c.gain }
    }
}

impl From<Calibration> for kb_core::color::LedCalibration {
    fn from(c: Calibration) -> Self {
        Self { gamma: c.gamma, gain: c.gain }.sanitized()
    }
}

/// The active calibration plus the values the UI needs to edit it.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CalibrationInfo {
    pub current: Calibration,
    pub factory: Calibration,
    pub gamma_min: f32,
    pub gamma_max: f32,
}

#[derive(Debug, Clone, Copy, serde::Deserialize, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum ThemePreference {
    System,
    Dark,
    Light,
}

// ------------------------------------------------------------------ keymap

/// Which keymap layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum KeymapLayer {
    Base,
    Fn,
}

impl From<KeymapLayer> for Layer {
    fn from(l: KeymapLayer) -> Self {
        match l {
            KeymapLayer::Base => Layer::Base,
            KeymapLayer::Fn => Layer::Fn,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum MouseButtonName {
    Left,
    Right,
    Middle,
    /// Side button 4: browser back.
    Back,
    /// Side button 5: browser forward.
    Forward,
    DoubleClick,
}

impl From<MouseButton> for MouseButtonName {
    fn from(b: MouseButton) -> Self {
        match b {
            MouseButton::Left => Self::Left,
            MouseButton::Right => Self::Right,
            MouseButton::Middle => Self::Middle,
            MouseButton::Back => Self::Back,
            MouseButton::Forward => Self::Forward,
            MouseButton::DoubleClick => Self::DoubleClick,
        }
    }
}

impl From<MouseButtonName> for MouseButton {
    fn from(b: MouseButtonName) -> Self {
        match b {
            MouseButtonName::Left => Self::Left,
            MouseButtonName::Right => Self::Right,
            MouseButtonName::Middle => Self::Middle,
            MouseButtonName::Back => Self::Back,
            MouseButtonName::Forward => Self::Forward,
            MouseButtonName::DoubleClick => Self::DoubleClick,
        }
    }
}

/// How a key plays its macro.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum MacroPlayMode {
    /// Once per press.
    Once,
    /// `count` times per press.
    Times,
    /// Until the key is pressed again.
    Toggle,
    /// While the key is held.
    Hold,
}

/// What a key does, as the UI edits it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, Serialize, TS)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[ts(export)]
pub enum KeyActionInfo {
    /// The firmware's own function.
    Default,
    /// The key does nothing.
    Disabled,
    /// A keyboard usage with modifier bits (`code` 0: modifiers only).
    Key {
        modifiers: u8,
        code: u8,
    },
    /// A consumer-control usage (media, volume, apps).
    Media {
        usage: u16,
    },
    Mouse {
        button: MouseButtonName,
    },
    /// One wheel notch.
    Wheel {
        up: bool,
    },
    /// Play stored macro `slot`; `count` is used with `times` (1–255).
    Macro {
        slot: u8,
        mode: MacroPlayMode,
        count: u8,
    },
}

impl From<KeyAction> for KeyActionInfo {
    fn from(a: KeyAction) -> Self {
        match a {
            KeyAction::Default => Self::Default,
            KeyAction::Disabled => Self::Disabled,
            KeyAction::Key { mods, code } => Self::Key { modifiers: mods, code },
            KeyAction::Consumer(usage) => Self::Media { usage },
            KeyAction::Mouse(b) => Self::Mouse { button: b.into() },
            KeyAction::Wheel { up } => Self::Wheel { up },
            KeyAction::Macro { slot, play } => {
                let (mode, count) = match play {
                    MacroPlay::Once => (MacroPlayMode::Once, 1),
                    MacroPlay::Times(n) => (MacroPlayMode::Times, n),
                    MacroPlay::Toggle => (MacroPlayMode::Toggle, 1),
                    MacroPlay::WhileHeld => (MacroPlayMode::Hold, 1),
                };
                Self::Macro { slot, mode, count }
            }
        }
    }
}

impl From<KeyActionInfo> for KeyAction {
    fn from(a: KeyActionInfo) -> Self {
        match a {
            KeyActionInfo::Default => Self::Default,
            KeyActionInfo::Disabled => Self::Disabled,
            KeyActionInfo::Key { modifiers, code } => Self::Key { mods: modifiers, code },
            KeyActionInfo::Media { usage } => Self::Consumer(usage),
            KeyActionInfo::Mouse { button } => Self::Mouse(button.into()),
            KeyActionInfo::Wheel { up } => Self::Wheel { up },
            KeyActionInfo::Macro { slot, mode, count } => Self::Macro {
                slot,
                play: match mode {
                    MacroPlayMode::Once => MacroPlay::Once,
                    MacroPlayMode::Times => MacroPlay::Times(count),
                    MacroPlayMode::Toggle => MacroPlay::Toggle,
                    MacroPlayMode::Hold => MacroPlay::WhileHeld,
                },
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, Serialize, TS)]
#[ts(export)]
pub struct KeyAssignment {
    pub led: u8,
    pub action: KeyActionInfo,
}

/// One layer as last written by this app.
#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct KeymapLayerState {
    /// Keys that differ from the firmware default.
    pub assignments: Vec<KeyAssignment>,
    /// Unix ms of the last write; `null` when the app never wrote this
    /// layer (taken to be the factory default).
    pub written_ms: Option<f64>,
    /// LEDs of keys set to something the app can neither show nor write
    /// (a firmware function, a combo, set in AJAZZ's tool...): shown as
    /// such, never changed by a save ("AA" family; empty otherwise).
    pub fixed: Vec<u8>,
    /// LEDs of keys at one of the keyboard's own functions in this layer
    /// (a factory reset, a mode switch): shown as such, never changed
    /// ("AA" family; empty otherwise).
    pub builtin: Vec<u8>,
    /// LEDs of keys in `assignments` whose default never comes back (their
    /// factory function is one of the keyboard's own): no reset offered.
    pub pinned: Vec<u8>,
    /// A save of this layer was cut off: the keyboard may hold something else
    /// than this, until the layer is saved again.
    pub unsure: bool,
}

impl From<&StoredLayer> for KeymapLayerState {
    fn from(l: &StoredLayer) -> Self {
        Self {
            assignments: l.actions().into_iter().map(|(led, a)| KeyAssignment { led, action: a.into() }).collect(),
            written_ms: l.written_ms.map(|ms| ms as f64),
            fixed: l.fixed.clone(),
            builtin: l.builtin.clone(),
            pinned: l.pinned.clone(),
            unsure: l.unsure,
        }
    }
}

/// A keyboard's keymap: what the app last wrote ("04 xx", which cannot
/// report it), or what the keyboard itself holds ("AA", `readMs`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct KeymapState {
    pub base: KeymapLayerState,
    #[serde(rename = "fn")]
    pub fn_layer: KeymapLayerState,
    /// When the layers were read from the keyboard (Unix ms); `null`: they
    /// are the app's own record.
    #[serde(rename = "readMs")]
    pub read_ms: Option<f64>,
    /// The keyboard's tables the layers were read from: sent back with a
    /// save (`apply_keymap`'s `base`), which is refused when the keyboard
    /// changed since ("AA"; `null` otherwise).
    pub source: Option<String>,
}

impl From<&StoredKeymap> for KeymapState {
    fn from(k: &StoredKeymap) -> Self {
        Self {
            base: (&k.base).into(),
            fn_layer: (&k.fn_layer).into(),
            read_ms: k.read_ms.map(|ms| ms as f64),
            source: k.source.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum KeyUsageGroup {
    Letter,
    Digit,
    Function,
    Editing,
    Navigation,
    Symbol,
    Keypad,
    Modifier,
}

impl From<UsageGroup> for KeyUsageGroup {
    fn from(g: UsageGroup) -> Self {
        match g {
            UsageGroup::Letter => Self::Letter,
            UsageGroup::Digit => Self::Digit,
            UsageGroup::Function => Self::Function,
            UsageGroup::Editing => Self::Editing,
            UsageGroup::Navigation => Self::Navigation,
            UsageGroup::Symbol => Self::Symbol,
            UsageGroup::Keypad => Self::Keypad,
            UsageGroup::Modifier => Self::Modifier,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct KeyUsageInfo {
    pub code: u8,
    pub id: String,
    /// Keycap legend (US positions).
    pub label: String,
    pub group: KeyUsageGroup,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct MediaUsageInfo {
    pub usage: u16,
    /// Stable id; the UI translates it.
    pub id: String,
}

/// Everything a key can be assigned.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct KeymapCatalog {
    pub keys: Vec<KeyUsageInfo>,
    pub media: Vec<MediaUsageInfo>,
    pub mouse: Vec<MouseButtonName>,
}

impl KeymapCatalog {
    pub fn build() -> Self {
        use kb_protocol::sonix::keymap::{CONSUMER, USAGES};
        Self {
            keys: USAGES
                .iter()
                .map(|u| KeyUsageInfo { code: u.code, id: u.id.into(), label: u.label.into(), group: u.group.into() })
                .collect(),
            media: CONSUMER.iter().map(|c| MediaUsageInfo { usage: c.code, id: c.id.into() }).collect(),
            mouse: MouseButton::ALL.into_iter().map(MouseButtonName::from).collect(),
        }
    }
}

// ------------------------------------------------------------------ macros

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum MacroStepKind {
    KeyDown,
    KeyUp,
    MouseDown,
    MouseUp,
}

/// One macro step: press or release, then wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MacroStepInfo {
    pub kind: MacroStepKind,
    /// Keyboard usage (modifiers as 0xE0–0xE7) or mouse mask (1 left, 2 right, 4 middle).
    pub code: u8,
    /// Pause after the step, in ms.
    pub delay_ms: u16,
}

impl From<MacroStep> for MacroStepInfo {
    fn from(s: MacroStep) -> Self {
        let kind = match s.kind {
            StepKind::KeyDown => MacroStepKind::KeyDown,
            StepKind::KeyUp => MacroStepKind::KeyUp,
            StepKind::MouseDown => MacroStepKind::MouseDown,
            StepKind::MouseUp => MacroStepKind::MouseUp,
        };
        Self { kind, code: s.code, delay_ms: s.delay_ms }
    }
}

impl From<MacroStepInfo> for MacroStep {
    fn from(s: MacroStepInfo) -> Self {
        let kind = match s.kind {
            MacroStepKind::KeyDown => StepKind::KeyDown,
            MacroStepKind::KeyUp => StepKind::KeyUp,
            MacroStepKind::MouseDown => StepKind::MouseDown,
            MacroStepKind::MouseUp => StepKind::MouseUp,
        };
        MacroStep { kind, code: s.code, delay_ms: s.delay_ms }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, Serialize, TS)]
#[ts(export)]
pub struct MacroInfo {
    /// The app's own name; the keyboard stores none.
    pub name: String,
    pub steps: Vec<MacroStepInfo>,
}

impl From<&StoredMacro> for MacroInfo {
    fn from(m: &StoredMacro) -> Self {
        Self { name: m.name.clone(), steps: m.steps.iter().map(|s| s.0.into()).collect() }
    }
}

impl From<MacroInfo> for StoredMacro {
    fn from(m: MacroInfo) -> Self {
        Self {
            name: m.name.trim().chars().take(MACRO_NAME_MAX).collect(),
            steps: m.steps.into_iter().map(|s| StoredStep(s.into())).collect(),
        }
    }
}

/// Longest macro name the app keeps.
pub const MACRO_NAME_MAX: usize = 40;

// ------------------------------------------------------------------ screen

/// What a library item holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum ScreenItemKind {
    /// One still image.
    Image,
    /// Several frames (GIF, video, slideshow).
    Animation,
    /// The keyboard's factory animation (backup; cannot be removed).
    Factory,
    /// Keymotion's own start-up animation, drawn by the app for keyboards
    /// without a factory backup (built in: one per library, cannot be
    /// removed or renamed).
    Keymotion,
}

impl ScreenItemKind {
    /// Comes with the app or the keyboard: kept, and named by the UI.
    pub fn built_in(self) -> bool {
        matches!(self, Self::Factory | Self::Keymotion)
    }
}

/// One prepared animation in the app's screen library.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ScreenItem {
    /// Content hash (16 hex digits).
    pub id: String,
    pub name: String,
    pub kind: ScreenItemKind,
    pub frames: u32,
    /// One loop, in ms.
    pub loop_ms: u32,
    /// Display-channel pages an upload takes.
    pub pages: u32,
    pub created_ms: f64,
    /// Last upload the keyboard confirmed; `null` when never uploaded.
    pub uploaded_ms: Option<f64>,
    /// The size of its frames: it goes to a screen of this size only.
    #[serde(default = "ak980_width")]
    pub width: u32,
    #[serde(default = "ak980_height")]
    pub height: u32,
}

/// Libraries from before other screen sizes hold 240×135 pictures.
fn ak980_width() -> u32 {
    kb_protocol::sonix::screen::WIDTH as u32
}

fn ak980_height() -> u32 {
    kb_protocol::sonix::screen::HEIGHT as u32
}

impl ScreenItem {
    /// The panel its frames are for.
    pub fn panel(&self) -> Option<kb_protocol::sonix::screen::Panel> {
        kb_protocol::sonix::screen::Panel::new(self.width, self.height)
    }
}

/// The panel and upload limits (kb-protocol `screen`). The frame limits
/// and the time per page here are the "04 xx" family's; the connected
/// keyboard's are in `KeyboardInfo.limits.screen`.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ScreenLimits {
    pub width: u32,
    pub height: u32,
    pub max_frames: u32,
    /// Frames proven on this keyboard (its own factory animation).
    pub proven_frames: u32,
    pub min_delay_ms: u32,
    pub max_delay_ms: u32,
    pub still_delay_ms: u32,
    /// Measured time per page (E1/E4, 2026-11-10).
    pub page_ms: u32,
    pub header_len: u32,
    pub frame_bytes: u32,
    pub max_pages: u32,
    pub name_max: u32,
}

impl ScreenLimits {
    pub fn new() -> Self {
        use kb_protocol::sonix::screen as s;
        Self {
            width: s::WIDTH as u32,
            height: s::HEIGHT as u32,
            max_frames: s::MAX_FRAMES as u32,
            proven_frames: s::PROVEN_FRAMES as u32,
            min_delay_ms: s::MIN_DELAY as u32 * s::DELAY_UNIT_MS,
            max_delay_ms: s::MAX_DELAY as u32 * s::DELAY_UNIT_MS,
            still_delay_ms: s::STILL_DELAY as u32 * s::DELAY_UNIT_MS,
            page_ms: crate::driver::family::FF13_PAGE_MS,
            header_len: s::HEADER_LEN as u32,
            frame_bytes: s::FRAME_BYTES as u32,
            max_pages: s::MAX_PAGES as u32,
            name_max: crate::screen_lib::NAME_MAX as u32,
        }
    }
}

impl Default for ScreenLimits {
    fn default() -> Self {
        Self::new()
    }
}

/// The screen library and what the keyboard's GIF page shows.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ScreenState {
    /// Factory backup first, then newest first.
    pub items: Vec<ScreenItem>,
    /// Item the GIF page shows, as far as the app knows (`null`: unknown,
    /// for example the factory animation the keyboard shipped with).
    pub shown: Option<String>,
    pub uploads_today: u32,
    pub uploads_total: u32,
    pub limits: ScreenLimits,
    /// The last upload to the GIF page stopped partway (an error, a quit, a
    /// crash): the page holds part of it. `shown` is `null` meanwhile.
    pub incomplete: Option<ScreenIncomplete>,
    /// The next upload may replace this keyboard's clock page for good, and
    /// the user has not said yes yet (`screen_ack_clock_page`): the first
    /// upload to an "AA" keyboard. Always `false` in the "04 xx" family.
    pub clock_page_at_risk: bool,
}

/// An upload that was cut short (see [`ScreenState::incomplete`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ScreenIncomplete {
    /// Library item to upload again: the one cut short, or for a live card
    /// the user's own picture. `null` when there is none.
    pub id: Option<String>,
    /// When the upload started (Unix ms).
    pub at_ms: f64,
}

/// A write to the keyboard's flash in progress (`flash-write` event).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum FlashWrite {
    /// A screen upload (up to ~5 minutes).
    Screen,
    /// Lighting, keymap or macros (under a second or two).
    Settings,
}

/// `screen-upload-progress` event payload.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ScreenProgress {
    pub id: String,
    pub done: u32,
    pub total: u32,
}

/// What the app last wrote to a model's macro memory, plus its limits.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MacrosState {
    /// Slot `i` is macro `i`; `null` marks an unused slot.
    pub slots: Vec<Option<MacroInfo>>,
    /// Unix ms of the last write; `null` when the app never wrote macros.
    pub written_ms: Option<f64>,
    /// Memory limit of the "04 xx" family: `(steps + slots) × 8` bytes may
    /// not exceed this (`KeyboardInfo.limits.macroBudget` names the rule a
    /// keyboard counts by).
    pub budget: u32,
    pub max_slots: u32,
    pub min_delay_ms: u16,
    pub max_name: u32,
    /// Macros the keyboard holds that the app's steps cannot express (made
    /// in another program): shown as such, never changed by a save ("AA"
    /// family; empty otherwise).
    pub fixed: Vec<MacroFixed>,
    /// When the macros were read from the keyboard (Unix ms); `null`: they
    /// are the app's own record.
    pub read_ms: Option<f64>,
    /// The keyboard's macro memory they were read from: sent back with a
    /// save (`apply_macros`' `base`; see `KeymapState::source`).
    pub source: Option<String>,
    /// A save of them was cut off (see `KeymapLayerState::unsure`).
    pub unsure: bool,
}

/// A macro slot kept as the keyboard has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MacroFixed {
    pub slot: u8,
    /// Its steps as the keyboard counts them (macro memory).
    pub steps: u16,
}

impl From<&StoredMacros> for MacrosState {
    fn from(m: &StoredMacros) -> Self {
        use kb_protocol::sonix::macros::{BUDGET, MAX_MACROS, MIN_DELAY_MS};
        Self {
            fixed: m.fixed.iter().map(|f| MacroFixed { slot: f.slot, steps: f.entries }).collect(),
            read_ms: m.read_ms.map(|ms| ms as f64),
            source: m.source.clone(),
            unsure: m.unsure,
            slots: m.slots.iter().map(|s| s.as_ref().map(MacroInfo::from)).collect(),
            written_ms: m.written_ms.map(|ms| ms as f64),
            budget: BUDGET as u32,
            max_slots: MAX_MACROS as u32,
            min_delay_ms: MIN_DELAY_MS,
            max_name: MACRO_NAME_MAX as u32,
        }
    }
}

// ------------------------------------------------------------- live screen

/// How many automatic screen uploads a day the live mode may use (flash
/// wear budget; docs site: developers/architecture).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LivePlan {
    /// 8 a day.
    Saver,
    /// 24 a day (default).
    #[default]
    Balanced,
    /// 48 a day.
    Heavy,
}

impl LivePlan {
    pub fn per_day(self) -> u32 {
        match self {
            Self::Saver => 8,
            Self::Balanced => 24,
            Self::Heavy => 48,
        }
    }

    /// Uploads that may run back to back before the hourly refill limits them.
    pub fn burst(self) -> u32 {
        match self {
            Self::Saver => 3,
            Self::Balanced => 6,
            Self::Heavy => 8,
        }
    }
}

/// A card waiting for, or going through, an automatic upload.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LiveItem {
    /// Source id, e.g. `now-playing`.
    pub source: String,
    pub name: String,
}

/// The last card the live mode put on the GIF page.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LiveShown {
    pub source: String,
    pub name: String,
    pub at_ms: f64,
}

/// What Windows reports as playing (System Media Transport Controls).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TrackInfo {
    /// Stable id of the track (app + title + artist).
    pub key: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// Friendly name of the playing app when known (Spotify, Chrome, …).
    pub app: String,
    pub playing: bool,
    /// Played long enough (and not paused) to be worth an upload.
    pub settled: bool,
    pub has_cover: bool,
}

/// What the GIF page showed before the live mode replaced it: offered to
/// put back when the live mode is turned off.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LiveRestore {
    /// Library item id.
    pub id: String,
    pub name: String,
    pub frames: u32,
    pub pages: u32,
}

/// Live mode, its budget and sources (`live-screen` event payload).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LiveState {
    pub enabled: bool,
    pub plan: LivePlan,
    pub per_day: u32,
    pub burst: u32,
    /// Uploads available now (may be fractional while refilling, negative
    /// after manual uploads beyond the budget).
    pub tokens: f64,
    /// Time until the next upload is allowed, when none is available now.
    pub next_token_ms: Option<f64>,
    pub pending: Option<LiveItem>,
    /// Time until the waiting card may go, when it waits for the budget.
    /// The focus timer's and the song's cards leave one upload for a
    /// reminder or a meeting, so theirs can be later than `next_token_ms`.
    pub pending_wait_ms: Option<f64>,
    pub uploading: Option<LiveItem>,
    pub last: Option<LiveShown>,
    pub last_error: Option<String>,
    /// Source switch: the song playing.
    pub now_playing: bool,
    pub track: Option<TrackInfo>,
    /// A live card is on the GIF page and this library item was there
    /// before it.
    pub restore: Option<LiveRestore>,
    /// The source whose card is on the GIF page now (`calendar`,
    /// `reminder`, `pomodoro`, `now-playing`), as far as the app knows;
    /// null when the user's own picture or the factory animation is there.
    /// Not the same as `restore`: the first card can replace the factory
    /// animation, which has nothing to put back.
    pub showing: Option<String>,
    /// Someone holds the screen (the calendar around a meeting, the focus
    /// timer while it runs): "Çalan şarkı" waits.
    pub held: bool,
    /// Who holds it (`calendar`, `pomodoro`).
    pub holders: Vec<String>,
    /// What "Çalan şarkı" does when the music stops.
    pub song_stop: SongStop,
    /// The user's own picture: what the screen goes back to when no source
    /// has anything to show (the last library item uploaded by hand).
    pub own: Option<LiveRestore>,
    /// The screen goes back to the user's own picture at this time.
    pub going_back: Option<LiveBack>,
    /// Turning the live mode on asks first: there is no factory backup and
    /// the GIF page probably still shows the factory animation, which the
    /// first card erases for good. Asked once.
    pub factory_ack_needed: bool,
    /// The keyboard on the cable would lose its clock page with the next
    /// upload (an "AA" keyboard whose screen the app never wrote, and the
    /// user has not said yes: `screen_ack_clock_page`). No card goes and
    /// the screen does not go back to the own picture until then.
    pub clock_ack_needed: bool,
}

/// What the "Çalan şarkı" source does when the music stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum SongStop {
    /// After a while without music, the user's own picture comes back.
    #[default]
    Back,
    /// The song's card stays until the next card.
    Keep,
}

/// A source has nothing to show any more: the screen goes back to the
/// user's own picture unless something else comes first.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LiveBack {
    /// Source whose card is on the screen now.
    pub source: String,
    pub at_ms: f64,
}

/// What a block of the focus timer is: focus or a break. A break is a
/// break, whatever its length (K7: the owner found "short" and "long"
/// breaks that differ only in length pointless).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum PomodoroPhase {
    #[default]
    Focus,
    Break,
}

/// One block of the sequence the user builds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PomodoroBlock {
    pub phase: PomodoroPhase,
    /// 1–`BLOCK_MAX_MIN`.
    pub minutes: u16,
}

impl PomodoroBlock {
    pub const fn focus(minutes: u16) -> Self {
        Self { phase: PomodoroPhase::Focus, minutes }
    }

    pub const fn rest(minutes: u16) -> Self {
        Self { phase: PomodoroPhase::Break, minutes }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum PomodoroStatus {
    #[default]
    Idle,
    Running,
    Paused,
}

/// How the light leaves the keyboard while a phase runs. The keyboard is
/// full at the start of a phase and empties towards its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum PomodoroMotion {
    /// The right side goes dark first; the light ends on the left.
    #[default]
    RightToLeft,
    /// The left side goes dark first.
    LeftToRight,
    /// The top rows go dark first, like a level falling.
    TopToBottom,
    /// Both sides go dark first; the light ends in the middle.
    ToCenter,
    /// The whole keyboard dims evenly.
    Fade,
}

/// What the keys do when a phase starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum PomodoroTransition {
    /// The whole keyboard blinks twice in the new colour.
    #[default]
    Blink,
    /// The new colour washes over the keyboard from the side that stays
    /// lit longest.
    Wave,
}

/// Pomodoro settings (persisted in `pomodoro.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct PomodoroSettings {
    /// The sequence the user built, in order (1–`BLOCKS_MAX` blocks).
    /// Owner's design, 2026-11-12 (K7): blocks are added, removed and
    /// dragged into order; "25 / 5 klasik" is the default.
    pub blocks: Vec<PomodoroBlock>,
    /// How many times the sequence runs: 1–`REPEAT_MAX`, 0 until stopped.
    pub repeat: u8,
    /// Progress on the key lights (RAM only, no flash write).
    pub lights: bool,
    /// A card on the screen when a phase starts (through the live mode).
    pub screen: bool,
    pub motion: PomodoroMotion,
    /// Phase colours (UI colours, sRGB).
    pub focus_color: [u8; 3],
    pub break_color: [u8; 3],
    /// Light brightness in the keyboard's own steps, 1–5.
    pub brightness: u8,
    /// The light that is left breathes in the last minute of a phase.
    pub pulse: bool,
    pub transition: PomodoroTransition,
    /// The Windows notification sound when a phase ends by itself.
    pub sound: bool,
    /// What the screen shows when a series ends or is stopped.
    pub end_screen: PomodoroEndScreen,
    /// Settings files from before the sequence (focus, short and long
    /// break, rounds): read once, turned into `blocks` by `sanitized`,
    /// never written.
    #[serde(skip_serializing)]
    #[ts(skip)]
    pub focus_min: Option<u16>,
    #[serde(skip_serializing)]
    #[ts(skip)]
    pub short_min: Option<u16>,
    #[serde(skip_serializing)]
    #[ts(skip)]
    pub long_min: Option<u16>,
    #[serde(skip_serializing)]
    #[ts(skip)]
    pub rounds: Option<u8>,
    /// The old short break's colour becomes the break colour (the long
    /// break's is dropped).
    #[serde(skip_serializing)]
    #[ts(skip)]
    pub short_color: Option<[u8; 3]>,
}

/// Longest block, in minutes.
pub const BLOCK_MAX_MIN: u16 = 180;
/// Most blocks in a sequence.
pub const BLOCKS_MAX: usize = 16;
/// Most runs of the sequence (0 means until stopped).
pub const REPEAT_MAX: u8 = 9;

/// "25 / 5 klasik": three focus blocks of 25 minutes, 5-minute breaks
/// between them, a 15-minute break at the end (the owner's choice from the
/// preview, 2026-11-12).
pub fn classic_blocks() -> Vec<PomodoroBlock> {
    use PomodoroBlock as B;
    vec![B::focus(25), B::rest(5), B::focus(25), B::rest(5), B::focus(25), B::rest(15)]
}

/// What the screen shows when a series ends or is stopped (with screen
/// cards on). A song that plays always comes back first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum PomodoroEndScreen {
    /// The user's own picture comes back (owner's choice, 2026-11-10).
    #[default]
    Back,
    /// A summary card (rounds, minutes) stays until the next card.
    Summary,
}

impl Default for PomodoroSettings {
    fn default() -> Self {
        Self {
            blocks: classic_blocks(),
            repeat: 1,
            lights: true,
            screen: true,
            motion: PomodoroMotion::default(),
            focus_color: [255, 80, 20],
            break_color: [30, 220, 100],
            brightness: 4,
            pulse: true,
            transition: PomodoroTransition::default(),
            sound: false,
            end_screen: PomodoroEndScreen::default(),
            focus_min: None,
            short_min: None,
            long_min: None,
            rounds: None,
            short_color: None,
        }
    }
}

impl PomodoroSettings {
    /// In range, and an older file's focus, breaks and rounds turned into
    /// the sequence they made: each round a focus block, a short break
    /// between rounds and the long break at the end.
    pub fn sanitized(mut self) -> Self {
        if let Some(rounds) = self.rounds.take() {
            let focus = self.focus_min.take().unwrap_or(25);
            let short = self.short_min.take().unwrap_or(5);
            let long = self.long_min.take().unwrap_or(15);
            let rounds = rounds.clamp(1, 8);
            self.blocks = (1..=rounds)
                .flat_map(|r| {
                    [PomodoroBlock::focus(focus), PomodoroBlock::rest(if r == rounds { long } else { short })]
                })
                .collect();
            self.repeat = 1;
        }
        if let Some(c) = self.short_color.take() {
            self.break_color = c;
        }
        (self.focus_min, self.short_min, self.long_min) = (None, None, None);
        self.blocks.truncate(BLOCKS_MAX);
        for b in &mut self.blocks {
            b.minutes = b.minutes.clamp(1, BLOCK_MAX_MIN);
        }
        if self.blocks.is_empty() {
            self.blocks = classic_blocks();
        }
        self.repeat = self.repeat.min(REPEAT_MAX);
        self.brightness = self.brightness.clamp(1, 5);
        self
    }

    pub fn color(&self, phase: PomodoroPhase) -> [u8; 3] {
        match phase {
            PomodoroPhase::Focus => self.focus_color,
            PomodoroPhase::Break => self.break_color,
        }
    }

    /// Focus blocks in one run of the sequence (at least 1, for the cards).
    pub fn focus_blocks(&self) -> u8 {
        self.blocks.iter().filter(|b| b.phase == PomodoroPhase::Focus).count().clamp(1, 255) as u8
    }

    /// Minutes of one run of the sequence.
    pub fn total_minutes(&self) -> u32 {
        self.blocks.iter().map(|b| u32::from(b.minutes)).sum()
    }
}

/// How the last series ended.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PomodoroSummary {
    /// Focus phases finished (or skipped forward).
    pub focus_done: u8,
    /// Minutes actually spent in focus.
    pub focus_min: u32,
    /// All rounds done, the long break included.
    pub complete: bool,
    pub ended_ms: f64,
}

/// Pomodoro state (`pomodoro` event payload).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PomodoroState {
    pub settings: PomodoroSettings,
    pub status: PomodoroStatus,
    pub phase: PomodoroPhase,
    /// The current block in the sequence (1-based).
    pub block: u8,
    /// The focus block the current one is or follows (1-based, of
    /// `settings.focus_blocks()`).
    pub round: u8,
    /// The run of the sequence (1-based).
    pub cycle: u8,
    /// Length of the current phase.
    pub phase_ms: f64,
    /// Time left in the phase as of `at_ms` (counts down from there while
    /// running).
    pub remaining_ms: f64,
    pub at_ms: f64,
    pub focus_done: u8,
    /// The last series, once the timer is idle again.
    pub last: Option<PomodoroSummary>,
    /// "Klavyede dene" is showing a short run on the keys.
    pub trying: bool,
    /// An agent started this series as one focus block of this many
    /// minutes (`keymotion-cli focus start --for 50m`), without changing
    /// `settings`: the series is that block alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub once: Option<u16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum PomodoroCardKind {
    /// A phase started.
    Phase,
    /// The timer stopped: a summary that stays true afterwards.
    Done,
}

/// A card the UI should draw and hand to the live mode
/// (`pomodoro-card` event payload).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PomodoroCard {
    pub kind: PomodoroCardKind,
    pub phase: PomodoroPhase,
    /// The focus block this one is or follows, of the focus blocks in one
    /// run (the ring on the card).
    pub round: u8,
    pub rounds: u8,
    /// The run of the sequence and how many there are (0: until stopped).
    pub cycle: u8,
    pub cycles: u8,
    /// Phase length in minutes.
    pub minutes: u16,
    /// The block that comes next, `None` when this is the last.
    pub next: Option<PomodoroBlock>,
    pub focus_done: u8,
    pub focus_min: u32,
    /// Summary: every round was done, the long break included.
    pub complete: bool,
    pub ended_ms: f64,
    /// When the phase ends if it runs on (Unix ms): the card says it, so a
    /// card left on the screen stays true (Konu 7.2b). 0: not running (a
    /// paused timer asks for a new card when it resumes).
    pub ends_ms: f64,
}

// ------------------------------------------------------------ system gauges

/// How a gauge bar is coloured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum GaugeStyle {
    /// Green, then yellow, then red towards the end of the bar: the load
    /// reads at a glance (owner's choice, 2026-11-10).
    #[default]
    Heat,
    /// Each gauge in its own colour.
    Own,
}

/// What the keys outside the gauges show while the gauges are on. A live
/// frame covers the whole keyboard, so the saved effect cannot show under
/// them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum GaugeBase {
    #[default]
    Dark,
    /// A faint colour (`GaugesSettings::tint`).
    Tint,
}

/// System gauges settings (persisted in `gauges.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct GaugesSettings {
    /// The gauges are on the keys (RAM only, no flash write).
    pub enabled: bool,
    /// Processor load on the number row (1 … 0).
    pub cpu: bool,
    /// Graphics load on the Q row (Q … P).
    pub gpu: bool,
    /// Memory in use on the home row (A … ;).
    pub ram: bool,
    /// The volume on the F row for a moment when it changes (the knob).
    pub volume: bool,
    /// A key lit red while the microphone is muted in Windows.
    pub mic: bool,
    /// Id of that key in the model's geometry.
    pub mic_key: String,
    pub style: GaugeStyle,
    /// The empty part of a bar is faintly lit, so its length shows.
    pub track: bool,
    pub base: GaugeBase,
    /// The faint colour of `GaugeBase::Tint` (UI colour, sRGB).
    pub tint: [u8; 3],
    /// Light brightness in the keyboard's own steps, 1–5.
    pub brightness: u8,
}

impl Default for GaugesSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            cpu: true,
            gpu: true,
            ram: false,
            volume: true,
            mic: true,
            mic_key: "delete".into(),
            style: GaugeStyle::default(),
            track: true,
            base: GaugeBase::default(),
            tint: [124, 92, 255],
            brightness: 4,
        }
    }
}

impl GaugesSettings {
    pub fn sanitized(self) -> Self {
        let key_ok = !self.mic_key.is_empty()
            && self.mic_key.len() <= 32
            && self.mic_key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        Self {
            brightness: self.brightness.clamp(1, 5),
            mic_key: if key_ok { self.mic_key } else { Self::default().mic_key },
            ..self
        }
    }
}

/// The latest readings (`None`: not read, or not there on this PC).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GaugeReadings {
    /// Processor load, 0–100.
    pub cpu: Option<f32>,
    /// Graphics load, 0–100 (the busiest card).
    pub gpu: Option<f32>,
    /// Memory in use, 0–100.
    pub ram: Option<f32>,
    /// Speaker volume, 0–100.
    pub volume: Option<f32>,
    pub muted: Option<bool>,
    pub mic_muted: Option<bool>,
}

/// System gauges state (`gauges` event payload).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GaugesState {
    pub settings: GaugesSettings,
    pub readings: GaugeReadings,
    /// What the gauges put on the keys now, alerts included (UI colours,
    /// before brightness). Empty when nothing would show.
    pub frame: Vec<LedColor>,
    /// The volume bar shows (for a moment after a change).
    pub volume_showing: bool,
}

// -------------------------------------------------------------- music mode

/// How the music lights move (owner's choice of all four, 2026-11-22).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum MusicMode {
    /// Columns from left (bass) to right (treble), each filling from the
    /// bottom row up, with a mark at its peak for a moment.
    #[default]
    Bars,
    /// The whole keyboard in one colour, pulsing on each beat, a ring
    /// spreading from the middle on a strong beat.
    Beat,
    /// How loud it is, as a band opening from the middle to both sides.
    Level,
    /// Each bass beat sends a wave of light across the keys.
    Wave,
}

/// The music lights' colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum MusicPalette {
    /// Green, yellow, red: from the bottom row up (bars), from the middle
    /// out (level).
    #[default]
    Heat,
    Rainbow,
    /// `MusicSettings::color`.
    One,
    /// From `color` to `color2`.
    Two,
}

/// The keys the music does not light.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum MusicRest {
    #[default]
    Dark,
    /// Faintly in the palette's colour.
    Dim,
}

/// What the keys show once it has been quiet for a few seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum MusicSilence {
    /// The music lights step aside: the keyboard's own light (or the layer
    /// under them, such as the gauges) shows.
    #[default]
    Saved,
    /// Every key faintly lit.
    Dim,
    /// Every key off.
    Dark,
}

/// Music mode settings (persisted in `music.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct MusicSettings {
    /// The music lights are on the keys (RAM only, no flash write).
    pub enabled: bool,
    pub mode: MusicMode,
    pub palette: MusicPalette,
    /// The colours of `One` and `Two` (UI colours, sRGB).
    pub color: [u8; 3],
    pub color2: [u8; 3],
    /// Bars and Wave start in the middle: bass in the middle, treble at
    /// both ends.
    pub center: bool,
    /// How strongly the lights react, in percent (50–200).
    pub sensitivity: u16,
    pub rest: MusicRest,
    pub silence: MusicSilence,
    /// The music lights wait while a game is in front.
    pub pause_in_games: bool,
    /// Light brightness in the keyboard's own steps, 1–5.
    pub brightness: u8,
    /// The sound output the lights follow, by Windows' id; `None`: the one
    /// Windows uses (it follows a switch). While the chosen one is not
    /// there, the one Windows uses is heard.
    pub output: Option<String>,
}

/// A sound output music mode can follow (`music_outputs`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MusicOutput {
    /// Windows' id: what `MusicSettings.output` takes.
    pub id: String,
    /// The name Windows shows ("Speakers (Realtek Audio)").
    pub name: String,
    /// The one Windows uses now.
    pub default: bool,
}

impl Default for MusicSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: MusicMode::default(),
            palette: MusicPalette::default(),
            color: [0, 200, 255],
            color2: [255, 45, 149],
            center: false,
            sensitivity: 100,
            rest: MusicRest::default(),
            silence: MusicSilence::default(),
            pause_in_games: true,
            brightness: 4,
            output: None,
        }
    }
}

impl MusicSettings {
    pub fn sanitized(self) -> Self {
        Self { sensitivity: self.sensitivity.clamp(50, 200), brightness: self.brightness.clamp(1, 5), ..self }
    }
}

/// Where the music lights stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum MusicStatus {
    /// Music mode is off.
    Off,
    /// No keyboard on the USB cable (the only connection that takes the
    /// lights).
    NoUsb,
    /// Windows' sound system could not be started.
    Unavailable,
    /// No speakers or headphones.
    NoOutput,
    /// A game is in front (and the lights wait for games), or a game wants
    /// the keyboard left alone.
    Game,
    /// Nothing plays.
    Waiting,
    /// The lights move with the sound.
    Playing,
}

/// Music mode state (`music` event payload).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MusicState {
    pub settings: MusicSettings,
    pub status: MusicStatus,
    /// The music lights are on the keys now (while sound plays, and while
    /// it's quiet with "Dim color" or "Dark"): the layers under them wait.
    pub covers: bool,
    /// What the music lights put on the keys now (UI colours, before
    /// brightness); on the catalogue's model without a keyboard. Empty
    /// when they show nothing.
    pub frame: Vec<LedColor>,
}

// ---------------------------------------------------------------- calendar

/// Where a published calendar comes from (help text and icon only).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum CalendarProvider {
    Google,
    Outlook,
    Apple,
    Other,
}

/// How long a meeting's card stays on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum CalendarUntil {
    /// Until the meeting starts.
    Start,
    /// Until 5 minutes after it starts (owner's choice, 2026-11-11).
    #[default]
    Shortly,
    /// Until it ends.
    End,
}

/// Calendar settings (persisted in `calendar.json` with the calendars).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct CalendarSettings {
    /// A card on the screen before a meeting (through the live mode).
    pub screen: bool,
    /// Minutes before the start the card comes (1–60).
    pub lead_min: u16,
    pub until: CalendarUntil,
    /// A key blinks in the minute before a meeting starts (RAM only).
    pub reminder: bool,
    /// Id of that key in the model's geometry.
    pub reminder_key: String,
}

impl Default for CalendarSettings {
    fn default() -> Self {
        Self { screen: true, lead_min: 10, until: CalendarUntil::default(), reminder: true, reminder_key: "esc".into() }
    }
}

impl CalendarSettings {
    pub fn sanitized(self) -> Self {
        let key_ok = !self.reminder_key.is_empty()
            && self.reminder_key.len() <= 32
            && self.reminder_key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        Self {
            lead_min: self.lead_min.clamp(1, 60),
            reminder_key: if key_ok { self.reminder_key } else { Self::default().reminder_key },
            ..self
        }
    }
}

/// One calendar the user added. Its address is a secret and stays in the
/// backend; the UI only sees where it is hosted.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CalendarSourceInfo {
    pub id: String,
    pub name: String,
    pub provider: CalendarProvider,
    pub host: String,
    pub color: [u8; 3],
    pub enabled: bool,
    /// Last successful read.
    pub last_ok_ms: Option<f64>,
    /// Why the last read failed (none when it worked).
    pub error: Option<String>,
    /// Events read for the next two days.
    pub events: u32,
}

/// One meeting (or an instance of a repeating one).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CalendarEvent {
    pub title: String,
    pub location: String,
    pub start_ms: f64,
    pub end_ms: f64,
    pub all_day: bool,
    /// Its calendar's colour.
    pub color: [u8; 3],
    pub source: String,
}

/// Calendar state (`calendar` event payload).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CalendarState {
    pub settings: CalendarSettings,
    pub sources: Vec<CalendarSourceInfo>,
    /// From now (running ones included) to a day ahead, at most 12.
    pub upcoming: Vec<CalendarEvent>,
    /// The meeting whose card time it is now.
    pub showing: Option<CalendarEvent>,
    /// When the next card would come.
    pub next_card_ms: Option<f64>,
    /// A calendar is being read now.
    pub reading: bool,
}

/// A card the UI should draw and hand to the live mode
/// (`calendar-card` event payload).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CalendarCard {
    pub event: CalendarEvent,
    /// The meeting after it the same day.
    pub next: Option<CalendarEvent>,
}

// --------------------------------------------------------------- reminders

/// The picture on a reminder's card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ReminderIcon {
    #[default]
    Bell,
    Drop,
    Stand,
    Eye,
    Pill,
}

/// When a reminder goes off. Times of day are minutes after local
/// midnight; `days`: bit 0 Monday … bit 6 Sunday.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export)]
pub enum ReminderWhen {
    /// Once, at this moment (ms since the epoch).
    Once { at: f64 },
    /// At this time on the chosen days.
    Daily { minute: u16, days: u8 },
    /// Every `every` minutes from `from` to `to` on the chosen days: the
    /// first `every` after `from`, the last at `to` at the latest. Counted
    /// from the last time it went off (or from the user's return).
    Every { every: u16, from: u16, to: u16, days: u8 },
}

impl Default for ReminderWhen {
    fn default() -> Self {
        Self::Daily { minute: 9 * 60, days: 0b001_1111 }
    }
}

/// One reminder. The light always shows; the card and the sound are the
/// user's choice.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct Reminder {
    /// Empty when adding.
    pub id: String,
    pub title: String,
    /// A short line under the title ("20 sn uzağa bak").
    pub note: String,
    pub icon: ReminderIcon,
    pub color: [u8; 3],
    pub when: ReminderWhen,
    pub enabled: bool,
    /// A card on the screen too (through the live mode).
    pub card: bool,
    /// The Windows notification sound.
    pub sound: bool,
    /// The AI agent that set it (`claude-code`): it comes once, as a
    /// notification, and is gone then. Changed by the user it is theirs.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub by: Option<String>,
}

impl Default for Reminder {
    fn default() -> Self {
        Self {
            id: String::new(),
            title: String::new(),
            note: String::new(),
            icon: ReminderIcon::default(),
            color: [255, 176, 32],
            when: ReminderWhen::default(),
            enabled: true,
            card: true,
            sound: false,
            by: None,
        }
    }
}

/// Reminder settings (persisted in `reminders.json` with the reminders).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct ReminderSettings {
    /// Reminders go off at all.
    pub enabled: bool,
    /// Cards on the screen (through the live mode).
    pub screen: bool,
    /// Minutes a card stays on the screen: 1, 2 or 5.
    pub stay_min: u8,
    /// Repeating reminders wait while nobody is at the computer and count
    /// again from the return (owner's choice, 2026-11-11).
    pub away_wait: bool,
    /// A Windows notification each time, too. Without the keyboard on the
    /// USB cable reminders always come as a notification, since the keys
    /// cannot light up.
    pub notify: bool,
}

impl Default for ReminderSettings {
    fn default() -> Self {
        Self { enabled: true, screen: true, stay_min: 2, away_wait: true, notify: false }
    }
}

impl ReminderSettings {
    pub fn sanitized(self) -> Self {
        Self { stay_min: if [1, 2, 5].contains(&self.stay_min) { self.stay_min } else { 2 }, ..self }
    }
}

/// A reminder and when it goes off next.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReminderInfo {
    pub reminder: Reminder,
    /// `None`: off, or a one-time reminder that has gone by.
    pub next_ms: Option<f64>,
}

/// Reminder state (`reminders` event payload).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReminderState {
    pub settings: ReminderSettings,
    pub reminders: Vec<ReminderInfo>,
    /// The reminder whose card holds the screen now, and until when.
    pub showing: Option<String>,
    pub showing_until_ms: Option<f64>,
    /// Nobody has touched the computer for a while: repeating reminders wait.
    pub away: bool,
    /// The last reminder whose card could not go on the screen, and why;
    /// cleared when a reminder's card shows (K5).
    pub card_skip: Option<CardSkip>,
}

/// Why a reminder's card did not go on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum CardSkipReason {
    /// "Show cards on the screen" is off on the Reminders page.
    CardsOff,
    /// The live screen is off.
    LiveOff,
    /// The keyboard is not on the USB cable.
    NoCable,
    /// A meeting's card holds the screen.
    Meeting,
    /// No upload left in the budget.
    Budget,
}

/// A reminder's card that did not go on the screen.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CardSkip {
    pub id: String,
    pub reason: CardSkipReason,
    /// When the reminder went off.
    pub at_ms: f64,
}

/// A card the UI should draw and hand to the live mode
/// (`reminder-card` event payload).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReminderCard {
    pub reminder: Reminder,
    /// When it went off (the time on the card).
    pub at_ms: f64,
    /// When it goes off next, if it repeats.
    pub next_ms: Option<f64>,
}

/// Updates (updates.rs): what the app knows about a newer version.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UpdateState {
    /// The version running now ("0.1.0").
    pub current: String,
    /// What the app does about new versions by itself.
    pub mode: UpdateMode,
    /// When GitHub was last asked (ms since the epoch).
    pub last_check_ms: Option<f64>,
    pub status: UpdateStatus,
    /// Installed from the Microsoft Store, which updates it: the app's
    /// own updater stays off.
    pub store: bool,
    /// The Store build, with the GitHub copy installed beside it: it no
    /// longer opens (it starts this one instead) and can be removed.
    pub github_copy: bool,
    /// A newer version an earlier look found, not installed yet.
    pub waiting: Option<String>,
    /// A click on the update notification started the app: the page opens
    /// the update dialog. Told once, to the page's first question.
    pub asked: bool,
}

/// What the app does about new versions by itself (Settings › About).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum UpdateMode {
    /// Look once a day, download a new version and install it while the
    /// computer is not in use.
    Auto,
    /// Look once a day and say so: a Windows notification, the tray menu,
    /// the card at the bottom of the sidebar. The user installs it.
    #[default]
    Notify,
    /// Never look by itself; the "Check for updates" button still does.
    Off,
}

/// Where an update stands.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export)]
pub enum UpdateStatus {
    /// Not asked in this run.
    Idle,
    Checking,
    UpToDate,
    /// A newer version is on GitHub. `notes`: the release notes as the
    /// release pipeline wrote them (a JSON object with "en" and maybe "tr").
    #[serde(rename_all = "camelCase")]
    Available {
        version: String,
        notes: Option<String>,
        date_ms: Option<f64>,
    },
    /// Downloaded and checked in the background ("update by itself"): it
    /// installs once the computer is not in use, or now on request.
    #[serde(rename_all = "camelCase")]
    Ready {
        version: String,
        notes: Option<String>,
        date_ms: Option<f64>,
    },
    /// Bytes so far; `total` when the server said.
    Downloading {
        version: String,
        done: f64,
        total: Option<f64>,
    },
    /// The installer starts; the app closes and opens again when it is done.
    Installing {
        version: String,
    },
    Failed {
        reason: UpdateFailure,
    },
}

/// Why asking or installing did not work, in words the UI can say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum UpdateFailure {
    /// No connection to GitHub.
    Offline,
    /// GitHub has no release yet.
    NoRelease,
    /// The download did not match the signature: not installed.
    Signature,
    /// A write to the keyboard did not finish in time.
    KeyboardBusy,
    Other,
}

// ------------------------------------------------------------ game session

/// How the keys look while a game session runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum GameLights {
    /// The keyboard's own saved light: nothing is sent.
    #[default]
    Own,
    /// The chosen keys in one colour, the others dark or dim (RAM only).
    Keys,
    /// A profile's per-key design (RAM only).
    Profile,
}

/// The keys not chosen, with `GameLights::Keys`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum GameRest {
    Dark,
    #[default]
    Dim,
}

/// A program the user said is a game, or is not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GameMark {
    /// Full path of the program.
    pub path: String,
    pub name: String,
    pub game: bool,
}

/// Game session settings (persisted in `games.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct GamesSettings {
    /// Game sessions are noticed (the program in front is watched).
    pub enabled: bool,
    /// The launchers' own lists (Steam, Epic, GOG, Xbox, Riot, Game Bar)
    /// tell which programs are games.
    pub launchers: bool,
    /// A card on the keyboard's screen when a session starts (live screen).
    pub start_card: bool,
    /// A summary card when a session of 5 minutes or more ends.
    pub summary_card: bool,
    pub lights: GameLights,
    /// The profile whose per-key design shows with `GameLights::Profile`.
    pub lights_profile: Option<String>,
    /// Keys lit with `GameLights::Keys` (ids of the model's geometry).
    pub keys: Vec<String>,
    /// Their colour (UI colour, sRGB).
    pub color: [u8; 3],
    pub rest: GameRest,
    /// Light brightness in the keyboard's own steps, 1–5.
    pub brightness: u8,
    /// While a game runs, nothing is sent to the keyboard: no lights, no
    /// cards. For a game whose anti-cheat software might mind.
    pub quiet: bool,
    /// … but the meetings' and reminders' lights and cards still come.
    pub quiet_reminders: bool,
    /// Games (their keys) that always get the quiet mode.
    pub quiet_games: Vec<String>,
    /// The user's own word on programs.
    pub marks: Vec<GameMark>,
    /// League of Legends: lights from the game's own data.
    pub lol: LolSettings,
}

/// League of Legends lights (Riot's Live Client Data API, read on this
/// computer while a match runs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct LolSettings {
    /// League of Legends' match lights instead of the plain game lights.
    pub enabled: bool,
    /// Health, and mana (or energy) on the F row.
    pub bars: bool,
    /// Dead: the keys go dark red, the light comes back as respawn nears.
    pub death: bool,
    /// Short animations: level up, kills, an ace, dragons, Baron, Herald,
    /// the end.
    pub events: bool,
    /// Where health shows.
    pub layout: LolLayout,
    /// How the whole keyboard's light recedes as health drops.
    pub motion: PomodoroMotion,
    /// One colour for health; `None`: green, amber, red by how much is left.
    pub health_color: Option<[u8; 3]>,
    /// Mana (energy, fury) on the F row.
    pub mana: bool,
    /// Mana's colour (energy stays yellow, fury red).
    pub mana_color: [u8; 3],
    /// Each event's animation and colour.
    pub lights: LolEventLights,
    /// Dragons in their kind's colour, not `lights.dragon.color`.
    pub dragon_kind_color: bool,
    /// Dragons, Herald and Baron only when the player's team takes them.
    pub team_only: bool,
}

impl Default for LolSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            bars: true,
            death: true,
            events: true,
            layout: LolLayout::default(),
            motion: PomodoroMotion::default(),
            health_color: None,
            mana: true,
            mana_color: [61, 139, 255],
            lights: LolEventLights::default(),
            dragon_kind_color: true,
            team_only: true,
        }
    }
}

/// Where League of Legends shows health.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LolLayout {
    /// The whole keyboard: the light recedes as health drops.
    #[default]
    Keyboard,
    /// A bar on the number row (1 … 0).
    Row,
}

/// A short animation for a match event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LolAnim {
    /// A band crossing from left to right.
    #[default]
    Wave,
    /// The whole keyboard flashes twice.
    Flash,
    /// The whole keyboard breathes twice.
    Pulse,
    /// Keys twinkle here and there.
    Sparkle,
    /// A ring spreading from the middle.
    Ring,
    /// The keyboard lights up, then goes dark from the top row down.
    Drain,
}

/// The events that get a light.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LolEvent {
    Win,
    Lose,
    LevelUp,
    Kill,
    Ace,
    Dragon,
    Baron,
    Herald,
}

/// One event's light.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct LolEventLight {
    pub on: bool,
    pub anim: LolAnim,
    /// UI colour, sRGB.
    pub color: [u8; 3],
}

impl Default for LolEventLight {
    fn default() -> Self {
        Self { on: true, anim: LolAnim::Wave, color: LOL_GOLD }
    }
}

const LOL_GOLD: [u8; 3] = [240, 199, 94];

/// Every event's light.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct LolEventLights {
    pub win: LolEventLight,
    pub lose: LolEventLight,
    pub level_up: LolEventLight,
    pub kill: LolEventLight,
    pub ace: LolEventLight,
    pub dragon: LolEventLight,
    pub baron: LolEventLight,
    pub herald: LolEventLight,
}

impl Default for LolEventLights {
    fn default() -> Self {
        let l = |anim, color| LolEventLight { on: true, anim, color };
        Self {
            win: l(LolAnim::Sparkle, [52, 199, 89]),
            lose: l(LolAnim::Drain, [255, 59, 48]),
            level_up: l(LolAnim::Wave, LOL_GOLD),
            kill: l(LolAnim::Flash, LOL_GOLD),
            ace: l(LolAnim::Ring, LOL_GOLD),
            dragon: l(LolAnim::Flash, [255, 90, 30]),
            baron: l(LolAnim::Pulse, [155, 93, 229]),
            herald: l(LolAnim::Wave, [196, 120, 255]),
        }
    }
}

impl LolEventLights {
    pub fn get(&self, e: LolEvent) -> LolEventLight {
        match e {
            LolEvent::Win => self.win,
            LolEvent::Lose => self.lose,
            LolEvent::LevelUp => self.level_up,
            LolEvent::Kill => self.kill,
            LolEvent::Ace => self.ace,
            LolEvent::Dragon => self.dragon,
            LolEvent::Baron => self.baron,
            LolEvent::Herald => self.herald,
        }
    }
}

/// What the League of Legends preview (and "Try on the keyboard") shows.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export)]
pub enum LolScene {
    /// Health and mana, 0–1.
    Bars { health: f32, mana: f32 },
    /// Dead, until respawn.
    Death,
    /// An event's animation, over full health.
    Event { event: LolEvent },
}

/// How a League of Legends match went (summary card, history).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LolResult {
    /// `None` when the end was not seen (left early, the client closed).
    pub win: Option<bool>,
    pub kills: u32,
    pub deaths: u32,
    pub assists: u32,
    pub cs: u32,
    pub champion: String,
    /// The game's own name of the mode (CLASSIC, ARAM, …).
    pub mode: String,
}

/// Keys lit by default: movement and the keys next to it.
pub const GAME_KEYS_DEFAULT: [&str; 7] = ["w", "a", "s", "d", "lshift", "lctrl", "space"];

impl Default for GamesSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            launchers: true,
            start_card: true,
            summary_card: true,
            lights: GameLights::default(),
            lights_profile: None,
            keys: GAME_KEYS_DEFAULT.iter().map(|k| (*k).to_string()).collect(),
            color: [255, 138, 61],
            rest: GameRest::default(),
            brightness: 4,
            quiet: false,
            quiet_reminders: true,
            quiet_games: Vec::new(),
            marks: Vec::new(),
            lol: LolSettings::default(),
        }
    }
}

impl GamesSettings {
    pub const MAX_MARKS: usize = 500;
    pub const NAME_MAX: usize = 80;

    pub fn sanitized(mut self) -> Self {
        let key_ok =
            |k: &String| !k.is_empty() && k.len() <= 32 && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        self.keys.retain(key_ok);
        self.keys.dedup();
        self.keys.truncate(128);
        self.brightness = self.brightness.clamp(1, 5);
        self.marks.retain(|m| !m.path.trim().is_empty() && m.path.len() <= 1024);
        for m in &mut self.marks {
            m.name = m.name.trim().chars().take(Self::NAME_MAX).collect();
        }
        let mut seen = std::collections::HashSet::new();
        self.marks.retain(|m| seen.insert(m.path.to_lowercase()));
        if self.marks.len() > Self::MAX_MARKS {
            let drop = self.marks.len() - Self::MAX_MARKS;
            self.marks.drain(..drop);
        }
        self.quiet_games.retain(|k| !k.trim().is_empty() && k.len() <= 1024);
        let mut seen = std::collections::HashSet::new();
        self.quiet_games.retain(|k| seen.insert(k.to_lowercase()));
        self.quiet_games.truncate(Self::MAX_MARKS);
        self
    }
}

/// Where a game was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum GameSource {
    Steam,
    Epic,
    Gog,
    Xbox,
    Riot,
    /// Xbox Game Bar remembers it as a game.
    Windows,
    /// The user said so.
    Mine,
}

/// A game on the Game session page.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GameEntry {
    /// Stable id: the program's path, or the install folder.
    pub key: String,
    pub name: String,
    pub source: GameSource,
    /// Played in total (from the history), ms.
    pub total_ms: f64,
    /// Last played (end of the last session).
    pub last_ms: Option<f64>,
    /// Played at least once: a game from a launcher's list that was never
    /// played is listed only on request.
    pub played: bool,
    /// Its program file, for its icon (`program_icon`), when known.
    pub exe: Option<String>,
}

/// A program that looked like a game: "Is this a game?".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GameSuggestion {
    pub path: String,
    pub name: String,
}

/// The session that runs now.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GameSessionInfo {
    pub key: String,
    pub name: String,
    pub source: GameSource,
    pub started_ms: f64,
    pub gpu_avg: Option<f32>,
    pub gpu_peak: Option<f32>,
    pub cpu_avg: Option<f32>,
    pub cpu_peak: Option<f32>,
    pub temp_peak: Option<f32>,
    /// Quiet mode is on for this session (for every game, or this one).
    pub quiet: bool,
    /// Its start card on the keyboard's screen.
    pub card: GameCardStatus,
}

/// Where the running session's start card is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum GameCardStatus {
    /// No start card: turned off, or the live screen is off.
    Off,
    /// Quiet mode: nothing goes to the keyboard.
    Quiet,
    /// Waiting for the screen (its upload allowance, or another upload).
    Waiting,
    /// On the keyboard's screen.
    Shown,
    /// Something else is on the screen now (a meeting's card, the song).
    Other,
}

/// A finished session (history, `game-history.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GameRecord {
    pub key: String,
    pub name: String,
    pub source: GameSource,
    pub start_ms: f64,
    pub end_ms: f64,
    #[serde(default)]
    pub gpu_avg: Option<f32>,
    #[serde(default)]
    pub gpu_peak: Option<f32>,
    #[serde(default)]
    pub cpu_avg: Option<f32>,
    #[serde(default)]
    pub cpu_peak: Option<f32>,
    #[serde(default)]
    pub temp_peak: Option<f32>,
    /// A League of Legends match: how it went.
    #[serde(default)]
    pub lol: Option<LolResult>,
}

/// Game session, settings and history (`games` event payload).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GamesState {
    /// Counts up with every state made: the UI drops one older than what it
    /// has (an event and a reply can cross).
    pub rev: u32,
    pub settings: GamesSettings,
    pub session: Option<GameSessionInfo>,
    pub games: Vec<GameEntry>,
    pub suggestions: Vec<GameSuggestion>,
    /// Played today and in the last 7 days (the session that runs included).
    pub today_ms: f64,
    pub week_ms: f64,
    /// The latest sessions, newest first.
    pub recent: Vec<GameRecord>,
    /// The graphics card reports its temperature on this computer.
    pub temperature: bool,
    /// Programs lately in front that aren't games: one can be added as a
    /// game by hand. Newest first.
    pub programs: Vec<GameSuggestion>,
}

/// What a game card is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum GameCardKind {
    Start,
    Summary,
}

/// A card the UI draws for the live screen (`game-card` event payload).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GameCard {
    pub kind: GameCardKind,
    pub name: String,
    /// Steam's id: its cover can be asked for (`games_cover`).
    pub steam_app: Option<u32>,
    /// The game's program file: its icon when there's no cover
    /// (`program_icon`).
    pub exe: Option<String>,
    pub started_ms: f64,
    pub ended_ms: Option<f64>,
    pub gpu_avg: Option<f32>,
    pub gpu_peak: Option<f32>,
    pub cpu_avg: Option<f32>,
    pub cpu_peak: Option<f32>,
    pub temp_peak: Option<f32>,
    /// Played today, this session included.
    pub today_ms: f64,
    /// A League of Legends match: how it went (summary card).
    pub lol: Option<LolResult>,
}

// ------------------------------------------------------- per-app profiles

/// The rule that stands for every game (game session's list).
pub const AUTO_RULE_GAMES: &str = "games";

/// A program (or every game) and the profile it gets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AutoRule {
    /// Full path of the program, or `games` for every game.
    pub path: String,
    pub name: String,
    /// Profile id.
    pub profile: String,
    /// Also the key mapping and macros, and an effect's lighting: written
    /// to the keyboard (flash), after the program has been in front 10 s,
    /// a limited number of times a day. Off: only a per-key design's
    /// lighting changes, in RAM.
    pub writes: bool,
}

/// Per-app profiles settings (persisted in `auto-profiles.json`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct AutoProfileSettings {
    pub enabled: bool,
    /// Turned off for now from the tray menu; the rules stay.
    pub paused: bool,
    pub rules: Vec<AutoRule>,
    /// What goes back on the keyboard after a written switch, once its game
    /// ends or a program without a written rule comes in front.
    pub back: AutoBack,
    /// The profile for `AutoBack::Profile`.
    pub base: Option<String>,
}

/// After a written switch (per-app profiles).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum AutoBack {
    /// What the keyboard had before the first written switch.
    #[default]
    Previous,
    /// The profile in `base`.
    Profile,
    /// The written parts stay.
    Stay,
}

impl AutoProfileSettings {
    pub const MAX_RULES: usize = 100;

    pub fn sanitized(mut self) -> Self {
        self.rules.retain(|r| !r.path.trim().is_empty() && r.path.len() <= 1024 && !r.profile.is_empty());
        for r in &mut self.rules {
            r.name = r.name.trim().chars().take(GamesSettings::NAME_MAX).collect();
        }
        let mut seen = std::collections::HashSet::new();
        self.rules.retain(|r| seen.insert(r.path.to_lowercase()));
        self.rules.truncate(Self::MAX_RULES);
        self
    }
}

/// The program in front, offered on the page to add a rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AutoProgram {
    pub path: String,
    pub name: String,
}

/// What the per-app profiles do now (`auto-profile` event payload).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AutoProfileState {
    /// Counts up with every state made: the UI drops one older than what it
    /// has (an event and a reply can cross).
    pub rev: u32,
    pub settings: AutoProfileSettings,
    /// The rule in force: its path (or `games`) and profile.
    pub active: Option<AutoRule>,
    /// The program that brought it in front (its name).
    pub because: Option<String>,
    /// Profile switches written to the keyboard today, and the limit.
    pub writes_today: u32,
    pub writes_max: u32,
    /// The last error of a written switch, in the backend's words.
    pub last_error: Option<String>,
    /// Programs used lately (newest first), to add a rule for.
    pub recent: Vec<AutoProgram>,
}

// ------------------------------------------------------------------ agents

/// How an agent's signal moves: the look the user picks for each signal
/// (agents may override it per call with one of the five simple ones).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum AgentEffect {
    #[default]
    Solid,
    Pulse,
    Blink,
    Wave,
    /// Quick flashes, like a car's headlights (never more than three a
    /// second).
    Flash,
    /// One wave, then steady.
    WaveThenSolid,
    /// Three quick flashes, then a slow pulse.
    FlashThenPulse,
    /// Two blinks, then steady.
    BlinkTwiceThenSolid,
    /// No light.
    Off,
}

/// How one signal looks on the keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct AgentLook {
    /// UI colour (sRGB).
    pub color: [u8; 3],
    pub effect: AgentEffect,
    /// 1 (slow) to 5 (fast).
    pub speed: u8,
    /// How long it stays, in seconds (1 s to 2 h).
    pub duration_s: u32,
    /// It stays until the user answers (the agent takes it away), at most
    /// `duration_s`.
    pub until_answered: bool,
}

impl Default for AgentLook {
    fn default() -> Self {
        Self::new([255, 255, 255], AgentEffect::Solid, 3, 60)
    }
}

impl AgentLook {
    pub const fn new(color: [u8; 3], effect: AgentEffect, speed: u8, duration_s: u32) -> Self {
        Self { color, effect, speed, duration_s, until_answered: false }
    }

    pub fn sanitized(self) -> Self {
        Self { speed: self.speed.clamp(1, 5), duration_s: self.duration_s.clamp(1, 2 * 60 * 60), ..self }
    }
}

/// The ready-made signals' looks (owner's defaults, 2026-11-22).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct AgentSignalLooks {
    /// Green, a wave then steady, 2 minutes.
    pub done: AgentLook,
    /// Orange, three quick flashes then a slow pulse, until the user
    /// answers (at most 30 minutes).
    pub attention: AgentLook,
    /// Red, two blinks then steady, 10 minutes.
    pub error: AgentLook,
    /// No light: only takes the agent's earlier signals away.
    pub busy: AgentLook,
    /// A blue wave, 10 seconds.
    pub info: AgentLook,
}

impl Default for AgentSignalLooks {
    fn default() -> Self {
        Self {
            done: AgentLook::new([0, 255, 0], AgentEffect::WaveThenSolid, 3, 2 * 60),
            attention: AgentLook {
                until_answered: true,
                ..AgentLook::new([255, 128, 0], AgentEffect::FlashThenPulse, 2, 30 * 60)
            },
            error: AgentLook::new([255, 0, 0], AgentEffect::BlinkTwiceThenSolid, 3, 10 * 60),
            busy: AgentLook::new([0, 160, 255], AgentEffect::Off, 3, 60),
            info: AgentLook::new([0, 0, 255], AgentEffect::Wave, 3, 10),
        }
    }
}

impl AgentSignalLooks {
    pub fn sanitized(self) -> Self {
        Self {
            done: self.done.sanitized(),
            attention: self.attention.sanitized(),
            error: self.error.sanitized(),
            busy: self.busy.sanitized(),
            info: self.info.sanitized(),
        }
    }
}

/// A: the agent ran into its usage limit (told apart from an error). The
/// hook events that say so come with the command line tool's hooks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct AgentUsageLimit {
    pub on: bool,
    pub look: AgentLook,
}

impl Default for AgentUsageLimit {
    fn default() -> Self {
        Self { on: true, look: AgentLook::new([128, 0, 255], AgentEffect::Pulse, 1, 30 * 60) }
    }
}

/// B: with two or more agent sessions, the waiting one's number lights on
/// the number row (1–9). Comes with the hooks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct AgentSessions {
    pub on: bool,
    pub color: [u8; 3],
}

impl Default for AgentSessions {
    fn default() -> Self {
        Self { on: true, color: [255, 255, 255] }
    }
}

/// C: what finished or started waiting while nobody was at the computer
/// flashes once when the user is back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct AgentAway {
    pub on: bool,
    /// No input this long is "away", in seconds (1–60 minutes).
    pub after_s: u32,
}

impl Default for AgentAway {
    fn default() -> Self {
        Self { on: true, after_s: 5 * 60 }
    }
}

/// D: an agent's question nobody answered flashes again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct AgentUnanswered {
    pub on: bool,
    /// Every this many seconds (1–30 minutes)…
    pub every_s: u32,
    /// …for at most this long after it came (1 minute to 2 hours).
    pub up_to_s: u32,
}

impl Default for AgentUnanswered {
    fn default() -> Self {
        Self { on: true, every_s: 5 * 60, up_to_s: 30 * 60 }
    }
}

/// The row a progress bar uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum AgentProgressKeys {
    #[default]
    FRow,
    Numbers,
}

/// E: a progress bar an agent asks for (`progress`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct AgentProgress {
    pub keys: AgentProgressKeys,
    pub color: [u8; 3],
}

impl Default for AgentProgress {
    fn default() -> Self {
        Self { keys: AgentProgressKeys::FRow, color: [0, 200, 255] }
    }
}

/// F: a card on the screen when a long task finishes ("Done · 14 min").
/// Needs the screen permission; the card itself comes in a later step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct AgentLongTask {
    pub on: bool,
    /// A task this long or longer counts, in seconds (1 minute to 4 hours).
    pub after_s: u32,
    /// The card stays this long, in seconds (10 s to 30 minutes).
    pub show_s: u32,
}

impl Default for AgentLongTask {
    fn default() -> Self {
        Self { on: true, after_s: 10 * 60, show_s: 5 * 60 }
    }
}

/// What the agents' lights do at night.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum AgentNightMode {
    /// Faint.
    #[default]
    Dim,
    /// None at all.
    Off,
}

/// G: night quiet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct AgentNight {
    pub on: bool,
    /// From and to, in minutes after midnight (local time); `from` after
    /// `to` runs over midnight.
    pub from_min: u16,
    pub to_min: u16,
    pub mode: AgentNightMode,
}

impl Default for AgentNight {
    fn default() -> Self {
        Self { on: false, from_min: 23 * 60, to_min: 8 * 60, mode: AgentNightMode::Dim }
    }
}

/// H: a helper agent (Claude Code's subagent) finished: a short wave on
/// the F row. Comes with the hooks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct AgentHelper {
    pub on: bool,
    pub color: [u8; 3],
}

impl Default for AgentHelper {
    fn default() -> Self {
        Self { on: false, color: [0, 0, 255] }
    }
}

/// The agents' settings (persisted in `agents.json`). Access, the
/// permissions, "agents may change these settings", "hide while playing"
/// and the screen's hourly limit are the user's alone; agents may change
/// the looks and the behaviour (`settings_set`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct AgentSettings {
    /// Agent access: off until the user turns it on.
    pub enabled: bool,
    /// Agents may put cards on the screen (a later step).
    pub screen: bool,
    /// Agents may use the focus timer (a later step).
    pub focus: bool,
    /// Agents may save a profile's lighting (a later step).
    pub profiles: bool,
    /// Agents may set one-time reminders, and see and cancel those agents
    /// set.
    pub reminders: bool,
    /// Agents may see when the meetings of the next 24 hours are: times only.
    pub calendar: bool,
    /// Agents may see what the keys do, and propose changes the user saves.
    pub keys: bool,
    /// Agents may change the looks and the behaviour below.
    pub agents_may_edit: bool,
    /// The agents' lights wait while a game wants the keyboard left alone.
    pub hide_in_game: bool,
    /// Screen cards all agents together may show in an hour (1–20).
    pub screen_per_hour: u8,
    pub signals: AgentSignalLooks,
    pub usage_limit: AgentUsageLimit,
    pub sessions: AgentSessions,
    pub away: AgentAway,
    pub unanswered: AgentUnanswered,
    pub progress: AgentProgress,
    pub long_task: AgentLongTask,
    pub night: AgentNight,
    pub helper: AgentHelper,
}

impl Default for AgentSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            screen: false,
            focus: false,
            profiles: false,
            reminders: false,
            calendar: false,
            keys: false,
            agents_may_edit: true,
            hide_in_game: true,
            screen_per_hour: 4,
            signals: AgentSignalLooks::default(),
            usage_limit: AgentUsageLimit::default(),
            sessions: AgentSessions::default(),
            away: AgentAway::default(),
            unanswered: AgentUnanswered::default(),
            progress: AgentProgress::default(),
            long_task: AgentLongTask::default(),
            night: AgentNight::default(),
            helper: AgentHelper::default(),
        }
    }
}

impl AgentSettings {
    pub fn sanitized(self) -> Self {
        const MIN: u32 = 60;
        let n = self.night;
        Self {
            screen_per_hour: self.screen_per_hour.clamp(1, 20),
            signals: self.signals.sanitized(),
            usage_limit: AgentUsageLimit { look: self.usage_limit.look.sanitized(), ..self.usage_limit },
            away: AgentAway { after_s: self.away.after_s.clamp(MIN, 60 * MIN), ..self.away },
            unanswered: AgentUnanswered {
                every_s: self.unanswered.every_s.clamp(MIN, 30 * MIN),
                up_to_s: self.unanswered.up_to_s.clamp(MIN, 120 * MIN),
                ..self.unanswered
            },
            long_task: AgentLongTask {
                after_s: self.long_task.after_s.clamp(MIN, 240 * MIN),
                show_s: self.long_task.show_s.clamp(10, 30 * MIN),
                ..self.long_task
            },
            night: AgentNight { from_min: n.from_min.min(24 * 60 - 1), to_min: n.to_min.min(24 * 60 - 1), ..n },
            ..self
        }
    }
}

/// An agent's light, as the page lists it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AgentSignalInfo {
    /// Who sent it (`claude-code:3f9a`, `cli`).
    pub source: String,
    pub id: String,
    /// `done`, `attention`, `error`, `busy`, `info`, `light`, `progress`
    /// or `try` (the page's "Try on the keyboard").
    pub kind: String,
    pub color: [u8; 3],
    /// The keys, as the agent named them (`all`, `f1-f12`).
    pub keys: String,
    /// It shows on at least one key now (a light of higher rank may cover
    /// it).
    pub shown: bool,
    pub expires_in_ms: f64,
    /// A progress bar's percent and label.
    pub percent: Option<f64>,
    pub label: Option<String>,
}

// --------------------------------------------- what agents propose for keys

/// A key pressed and let go, with what is held meanwhile (HID modifier bits;
/// `code` 0: only those).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, Serialize, TS)]
#[ts(export)]
pub struct AgentPress {
    pub modifiers: u8,
    pub code: u8,
}

/// What an agent proposes for a key.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, Serialize, TS)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[ts(export)]
pub enum AgentKeyJob {
    /// Never a macro that is there already, nor one of the app's own codes.
    Action { action: KeyActionInfo },
    /// A new macro. Its name is the agent's: everything else the page says of
    /// a proposal are the app's words.
    Macro { name: String, presses: Vec<AgentPress> },
}

/// One key of a proposal, by its id in the keyboard's drawing.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, Serialize, TS)]
#[ts(export)]
pub struct AgentKeyChange {
    pub key: String,
    pub layer: KeymapLayer,
    pub job: AgentKeyJob,
}

/// What an agent proposes for the keys, until the user opened it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AgentProposal {
    pub id: String,
    /// Who made it, by its own word (`codex`).
    pub agent: String,
    pub at_ms: f64,
    /// The keyboards it was made for, and how to call them.
    pub record_id: String,
    pub model: String,
    pub changes: Vec<AgentKeyChange>,
}

/// Why a proposal is gone that the user neither opened nor turned down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum AgentProposalEnd {
    /// Nobody opened it in an hour.
    Expired,
    Withdrawn,
    /// The user turned the permission off.
    Off,
}

/// The proposal that waits for the user, or why the last one doesn't any more
/// (`agent-proposal` event).
#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct AgentProposalNow {
    pub waiting: Option<AgentProposal>,
    pub ended: Option<AgentProposalEnd>,
}

/// What became of a proposal, as the page says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum AgentProposalOutcome {
    /// It is among the user's unsaved changes now.
    Opened,
    Saved,
    PartlySaved,
    /// Not wanted, or opened and taken back.
    Declined,
    /// The keys changed meanwhile, and it went without an answer to it.
    Outdated,
}

/// A question to the page about the keys (`agent-keys` event), answered with
/// `agents_keys_answer`: whether these changes can be made, or (without any)
/// what the keys do now.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct AgentKeysAsk {
    pub id: u32,
    pub changes: Option<Vec<AgentKeyChange>>,
}

/// Why nothing can be proposed for the keyboard the page shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum AgentKeysProblem {
    NoKeyboard,
    /// Its keys can't be changed here: nobody tried them yet, or Keymotion
    /// only reads it.
    Closed,
    /// It tells what its keys do, and has not been read yet.
    Unread,
    /// An agent's proposal is among the user's unsaved changes: also one from
    /// before the app's last start, which only the page knows of.
    Unsaved,
}

/// Why one key can't be changed so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum AgentKeyWhy {
    /// There is no such key on it.
    NoKey,
    /// Fn itself.
    FnKey,
    /// Set in another program, or one of the keyboard's own functions.
    Fixed,
    /// Its default never comes back.
    NoDefault,
    /// What its keys do together with Fn can't be changed.
    NoFnLayer,
    /// The keyboard doesn't take such an action.
    Kind,
    /// Only so many keys can do something else at a time.
    Full,
    /// Macros can't be made on it.
    NoMacros,
    /// No room for the macro.
    MacroRoom,
}

/// The change at `index` can't be made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, TS)]
#[ts(export)]
pub struct AgentKeyRefusal {
    pub index: u32,
    pub why: AgentKeyWhy,
}

/// What one of the user's quick actions is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum AgentKeyOpens {
    Program,
    File,
    Folder,
    Site,
    Text,
    Focus,
    /// Set up on another computer, or in a later version.
    Other,
}

/// What a key does that isn't what is printed on it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, TS)]
#[ts(export)]
pub struct AgentKeyNow {
    pub key: String,
    pub layer: KeymapLayer,
    pub action: KeyActionInfo,
    /// What the key `action` stands for types on the user's layout.
    pub types: Option<char>,
    /// It is one of the user's quick actions: what sort. Not its name, which
    /// for a website is the whole address.
    pub opens: Option<AgentKeyOpens>,
    /// A macro's name. Never what is in it.
    pub name: Option<String>,
    /// How many keys a macro presses, those held with others among them.
    pub presses: Option<u32>,
}

/// The page's answer to [`AgentKeysAsk`].
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct AgentKeysAnswer {
    pub problem: Option<AgentKeysProblem>,
    pub record_id: String,
    pub model: String,
    pub refused: Vec<AgentKeyRefusal>,
    /// Changes that change nothing, by their index.
    pub same: Vec<u32>,
    /// Saving waits for the cable.
    pub needs_cable: bool,
    pub keys: Vec<AgentKeyNow>,
}

/// A setting an agent changed, as text (`#00ff00`, `2m`, `true`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AgentSettingChange {
    pub key: String,
    pub before: String,
    pub after: String,
}

/// One agent request that changed (or tried to change) something. Never
/// what the agent's user typed.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AgentLogEntry {
    /// Counts up; `agents_undo` names an entry by it.
    pub seq: u32,
    pub at_ms: f64,
    pub source: String,
    pub command: String,
    /// `None` when it went through, else the error code (`rate_limited`).
    pub error: Option<String>,
    /// The light it named, if any.
    pub id: Option<String>,
    /// Settings it changed (`settings_set`): "Undo" puts `before` back.
    pub changes: Vec<AgentSettingChange>,
    pub undone: bool,
    /// Keys "Undo" left as they were: they had changed again since.
    pub kept: Vec<String>,
}

/// Whether the agents' lights show as they are now, and why not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum AgentLights {
    /// They show.
    Shown,
    /// No keyboard is connected.
    NoKeyboard,
    /// The keyboard is not on the USB cable (lights need it).
    NeedsUsb,
    /// It is on the cable, and its keys can't show them.
    Unsupported,
    /// A game wants the keyboard left alone and "hide while playing" is on.
    Game,
    /// Night quiet, faint.
    NightDim,
    /// Night quiet, none.
    NightOff,
}

/// The pipe the command line tool talks to the app over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AgentServer {
    pub running: bool,
    /// Why it is not running (another program holds its name), in the
    /// backend's words.
    pub error: Option<String>,
    pub connections: u32,
}

/// A coding agent's session, known from its hooks (B: its number lights
/// on the number row while it waits, with two or more sessions).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AgentSessionInfo {
    /// 1 to 9, in the order the sessions first reached Keymotion; `None`
    /// when all nine were taken.
    pub number: Option<u8>,
    /// Its source, e.g. `claude-code:3f9a0c1d`.
    pub source: String,
    /// `claude-code` or `codex`.
    pub agent: Option<String>,
    /// The project folder's name.
    pub label: Option<String>,
    /// It waits for the user now.
    pub waiting: bool,
}

/// The agents page's state (`agents` event payload).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AgentsState {
    pub settings: AgentSettings,
    /// Every agent's lights now, highest rank first.
    pub signals: Vec<AgentSignalInfo>,
    /// The coding agents' sessions, by number.
    pub sessions: Vec<AgentSessionInfo>,
    /// The last agent requests, newest first.
    pub log: Vec<AgentLogEntry>,
    pub server: AgentServer,
    pub lights: AgentLights,
}

// ------------------------------------------------- agents: coding apps

/// A coding app Keymotion connects to: its hooks tell the keyboard when
/// the agent finished, waits or failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum AgentApp {
    ClaudeCode,
    Codex,
}

/// How a coding app stands with Keymotion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum AgentAppState {
    /// Not on this computer (for this Windows user).
    NotFound,
    /// There, without Keymotion's hooks.
    NotConnected,
    Connected,
    /// Codex: connected, but the user has not trusted Keymotion's hooks in
    /// Codex yet (`/hooks`, or Settings > Hooks in the app).
    NeedsApproval,
    /// Some of Keymotion's hooks are missing or name another keymotion-cli:
    /// connecting again brings them up to date.
    Outdated,
    /// Its settings file does not read (`error` says why): left alone.
    Unreadable,
}

/// A coding app, as the AI agents page shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AgentAppStatus {
    pub app: AgentApp,
    /// "Claude Code", "Codex".
    pub name: String,
    /// Its settings folder is there.
    pub found: bool,
    pub state: AgentAppState,
    /// Keymotion's hooks in its settings, of how many.
    pub hooks: u32,
    pub hooks_wanted: u32,
    /// Codex: of Keymotion's hooks, how many the user trusted.
    pub trusted: Option<u32>,
    /// Claude Code: the oldest copy found here (`2.1.140`).
    pub version: Option<String>,
    /// Claude Code is older than `min_version`: Keymotion cannot connect it
    /// until it is updated (`claude update`).
    pub too_old: bool,
    /// Claude Code: the oldest version the hooks work with (`2.1.139`).
    pub min_version: Option<String>,
    /// Its settings folder (`C:\Users\…\.claude`).
    pub home: String,
    pub hooks_file: String,
    pub skill_file: String,
    /// The keymotion-cli its hooks run.
    pub runs: Option<String>,
    /// Why its settings could not be read, in the backend's words.
    pub error: Option<String>,
}

/// Which keymotion-cli this copy of Keymotion comes with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum AgentCliKind {
    /// The Microsoft Store copy's alias, on PATH by itself.
    Store,
    /// The GitHub copy's, in its installation's `bin` folder.
    Installed,
    /// A development build's, beside it.
    Dev,
}

/// The keymotion-cli the hooks run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AgentCli {
    pub path: String,
    pub kind: AgentCliKind,
    /// The file is there (a development build may not have built it).
    pub present: bool,
}

/// The GitHub copy's `bin` folder and the user's PATH.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AgentPathInfo {
    pub dir: String,
    /// It is on the user's PATH: terminals started from now on find
    /// keymotion-cli by its name.
    pub on_path: bool,
    /// The PATH could not be read (it is not text, access was refused):
    /// nothing will be written to it. In the backend's words.
    pub error: Option<String>,
}

/// The coding apps and the command line tool (`agents_connections`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AgentConnections {
    /// Claude Code, then Codex.
    pub apps: Vec<AgentAppStatus>,
    pub cli: Option<AgentCli>,
    /// The GitHub copy only (the Store copy's alias is on PATH already).
    pub path: Option<AgentPathInfo>,
}

/// What a file is, for a short line on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum AgentFileKind {
    /// The app's settings file, with Keymotion's hooks (`hooks` of them).
    Hooks,
    /// The keymotion skill: "keymotion-cli is here; run its guide first".
    Skill,
    /// Codex: a rule that lets the agent's own keymotion-cli calls out of
    /// its sandbox.
    Rule,
    /// Keymotion's own notes beside the skill (what it made, for taking it
    /// away); "Details" only.
    Note,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum AgentFileAction {
    Create,
    Update,
    Remove,
}

/// One file connecting or disconnecting changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AgentFileChange {
    pub kind: AgentFileKind,
    pub action: AgentFileAction,
    pub path: String,
    /// For people, in English ("add 16 hooks that run keymotion-cli").
    pub summary: String,
    /// `hooks`: how many of Keymotion's hooks the file holds afterwards
    /// (connecting) or loses (disconnecting).
    pub hooks: Option<u32>,
    /// Where a copy of the file as it was is kept first (another program's
    /// file).
    pub backup: Option<String>,
}

/// Why a coding app could not be connected or disconnected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum AgentProblemKind {
    /// Its settings file is not valid JSON (or not what it should be):
    /// left alone; the user fixes it.
    Invalid,
    /// Reading or writing failed.
    Io,
    /// Claude Code is too old for the hooks: update it first.
    Unsupported,
    /// It kept writing its settings while Keymotion tried: try again.
    Changed,
    /// keymotion-cli is not where it should be (a development build that
    /// did not build it).
    NoCli,
    /// Writing failed part way and not all of it could be put back: some
    /// of Keymotion's entries stayed; disconnecting removes them.
    Partial,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AgentProblem {
    pub kind: AgentProblemKind,
    /// In the backend's words (English).
    pub message: String,
}

/// What connecting (or disconnecting) changes for one coding app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AgentAppPlan {
    pub app: AgentApp,
    pub name: String,
    /// Its settings folder.
    pub home: String,
    /// Empty: nothing to change (connected already, or nothing of
    /// Keymotion's to take away).
    pub changes: Vec<AgentFileChange>,
    /// The line every hook runs, as people read it.
    pub command_line: Option<String>,
    /// Codex: the user trusts the new hooks once in Codex afterwards.
    pub needs_approval: bool,
    /// Notes in English (a development build's path).
    pub warnings: Vec<String>,
    /// It cannot be done: why. Nothing is written for this app.
    pub problem: Option<AgentProblem>,
}

/// What turning agent access on would add (`agents_connect_plan`), shown
/// before the user approves it once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AgentConnectPlan {
    /// Hand it back to `agents_connect`: what is written is what was shown.
    pub token: String,
    /// The coding apps found (and asked for), Claude Code first.
    pub apps: Vec<AgentAppPlan>,
    /// The coding apps not on this computer.
    pub not_found: Vec<AgentApp>,
    /// The GitHub copy: this folder goes on the user's PATH (absent when it
    /// is there already, and for the Store copy).
    pub path: Option<AgentPathInfo>,
    pub cli: Option<AgentCli>,
    /// Nothing to write: approving only turns access on.
    pub empty: bool,
}

/// What came of `agents_connect`.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AgentConnectOutcome {
    /// Written as shown, and agent access is on. `false`: a file changed
    /// since the plan was shown (a coding app wrote its settings); nothing
    /// was written, access is as it was, and `plan` is what would change
    /// now, to show again.
    pub applied: bool,
    pub plan: Option<AgentConnectPlan>,
    /// The coding apps connected now.
    pub connected: Vec<AgentApp>,
    /// The coding apps that could not be, and why (the others went ahead).
    pub failed: Vec<AgentAppPlan>,
    /// The `bin` folder went on the user's PATH.
    pub path_added: bool,
    /// Why it did not, in the backend's words.
    pub path_error: Option<String>,
    /// Agent access could not be saved as on (the files above were
    /// written all the same), in the backend's words.
    pub save_error: Option<String>,
    pub connections: AgentConnections,
    /// `settings.enabled`: on when at least one coding app connected, or
    /// none had anything to connect; off when every one failed.
    pub state: AgentsState,
}

/// What came of `agents_disconnect`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AgentDisconnectOutcome {
    /// What was taken away (its `problem` set when it could not be).
    pub plan: AgentAppPlan,
    pub connections: AgentConnections,
}

// ------------------------------------------------------ agents: the screen

/// What an agent's screen card says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum AgentCardKind {
    /// The agent's own: `title`, `text` and/or `image`, `color`.
    Text,
    /// F: a long task finished ("Done · 14 min"): `minutes` and the
    /// project folder's name (`label`); the words are the page's, in the
    /// user's language.
    LongTask,
}

/// A picture for a card: a PNG, JPEG, GIF or WebP of at most 40 KiB, sides
/// 8 to 2048 pixels (checked). Drawn as a still: an animated one shows its
/// first frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AgentCardImage {
    /// `image/png`, `image/jpeg`, `image/gif`, `image/webp`.
    pub mime: String,
    /// The file, base64.
    pub data: String,
    pub width: u32,
    pub height: u32,
    pub animated: bool,
}

/// An agent's card for the keyboard's screen (`agent-card` event): the page
/// draws it like the other live cards and hands it back with
/// `agents_card_drawn` (header `x-card: <id>`, the picture as the body,
/// like `live_submit`), or says why it could not with `agents_card_failed`.
/// It must be drawn within 15 seconds. The page first says it listens:
/// `agents_card_drawer_ready` (no argument, or `{ ready: false }` when it
/// stops); until then agents get no card (a reload or a closed window
/// resets it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AgentCard {
    pub id: String,
    pub kind: AgentCardKind,
    /// Who asked (`claude-code`, `cli`): for the page's log, not the card.
    pub agent: String,
    /// At most 24 characters, one line.
    pub title: Option<String>,
    /// At most 60 characters on at most 2 lines (`\n` between them).
    pub text: Option<String>,
    pub image: Option<AgentCardImage>,
    /// An accent colour (sRGB) the agent chose.
    pub color: Option<[u8; 3]>,
    /// `longTask`: how long the task took, in whole minutes.
    pub minutes: Option<u32>,
    /// `longTask`: the project folder's name.
    pub label: Option<String>,
    /// How long the card stays before the user's own picture comes back.
    pub show_s: u32,
}
