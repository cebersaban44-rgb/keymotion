//! The feature registry: one list of every Keymotion feature.
//!
//! Each feature has a stable id (never renamed: usage counts, error reports
//! and model files refer to it), what it writes to the keyboard, which model
//! capability it needs, which connections the app offers it on, the guided
//! test step that unlocks it on a keyboard nobody has tested, its pages, its
//! user guide page and the version it arrived in.
//!
//! Everything else derives from this list instead of keeping its own copy:
//! `cargo test` writes it to `app/src/bindings/features.json` (with the
//! `FeatureId` type next to it), `tools/check-features.mjs` checks the
//! interface texts, guide pages, page ids and guide steps against it in CI,
//! and the reference keyboard's model file has to list every writing feature
//! in `verified_features` before a release (the test below).
//!
//! Adding a feature: one entry in [`REGISTRY`] (the compiler then asks for the
//! id everywhere it is matched), the texts `feature.<id>` in every language,
//! the user guide page, and the developer page "Adding a feature".

use kb_devices::{Capability, ConnectionKind};
use serde::Serialize;
use ts_rs::TS;

macro_rules! feature_ids {
    ($($(#[$doc:meta])* $variant:ident = $id:literal),* $(,)?) => {
        /// A feature's stable id. The string form is what leaves the app
        /// (usage data, reports, model files); it never changes.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, serde::Deserialize, TS)]
        #[ts(export)]
        pub enum FeatureId {
            $($(#[$doc])* #[serde(rename = $id)] $variant,)*
        }

        impl FeatureId {
            /// Every id, in registry order.
            pub const ALL: &'static [FeatureId] = &[$(FeatureId::$variant),*];

            pub const fn as_str(self) -> &'static str {
                match self {
                    $(FeatureId::$variant => $id,)*
                }
            }

            pub fn parse(s: &str) -> Option<Self> {
                match s {
                    $($id => Some(FeatureId::$variant),)*
                    _ => None,
                }
            }
        }
    };
}

feature_ids! {
    /// A built-in lighting effect stored on the keyboard.
    LightingEffect = "lighting.effect",
    /// Per-key colours stored on the keyboard.
    LightingPerKey = "lighting.per-key",
    /// The live preview while editing lighting (nothing stored).
    LightingPreview = "lighting.preview",
    /// The Overview keyboard showing the real key colours (reads only).
    Mirror = "mirror",
    /// Colour calibration test patterns on the keys.
    Calibration = "calibration",
    /// Key assignment, base and Fn layers.
    Keymap = "keymap",
    /// Macros stored on the keyboard.
    Macros = "macros",
    /// A picture or animation uploaded to the screen.
    ScreenPicture = "screen.picture",
    /// Cards that update on their own on the screen (song, meeting, timer…).
    ScreenLive = "screen.live",
    /// Setting the keyboard's clock from the PC.
    Clock = "clock",
    /// Reading the battery level.
    Battery = "battery",
    /// Saved profiles loaded onto the keyboard.
    Profiles = "profiles",
    /// A profile per program, switched on its own.
    ProfilesByApp = "profiles.by-app",
    /// The focus timer on the keys and the screen.
    Focus = "focus",
    /// System gauges on the keys.
    Gauges = "gauges",
    /// Music mode: key lights follow the sound.
    Music = "music",
    /// Reminders: a light wave and a card at the set time.
    Reminders = "reminders",
    /// Calendar meetings on the screen and the keys.
    Calendar = "calendar",
    /// Game session and League of Legends lights.
    Games = "games",
    /// AI coding agents' signals on the keys and the screen.
    Agents = "agents",
    /// Restoring a keyboard backup.
    BackupRestore = "backup.restore",
}

/// Where a feature writes on the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export, rename = "FeatureWrite")]
pub enum Write {
    /// The keyboard's settings memory (survives unplugging).
    Flash,
    /// Live frames in RAM; the keyboard goes back to its own lighting after.
    Live,
    /// The screen's external memory (a picture or animation).
    Screen,
    /// The keyboard's clock.
    Clock,
}

/// A step of the guided test that unlocks one way of writing to the
/// keyboard on a model nobody has tested yet (Konu 4.2). The guide's other
/// screens (what will happen, the backup) unlock nothing. The string
/// form is the guide's step id (`GUIDE_STEPS` in `aaGuideRules.ts`); it never
/// changes, the unlocks kept on this computer refer to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, serde::Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum UnlockStep {
    /// Built-in lighting effects, and the lighting part of profiles.
    Effect,
    /// Live frames: music mode, gauges, the focus timer's and reminders'
    /// lights, games, agents' signals, previews, calibration.
    Live,
    /// Per-key colours stored on the keyboard.
    PerKey,
    /// Key assignment, and the keys part of profiles.
    Keymap,
    Macros,
    /// Pictures and live cards on the screen.
    Screen,
    /// Setting the keyboard's clock.
    Clock,
    /// Restoring a keyboard backup.
    Restore,
}

impl UnlockStep {
    /// Every step, in the guide's order.
    pub const ALL: &'static [UnlockStep] = &[
        UnlockStep::Effect,
        UnlockStep::Live,
        UnlockStep::PerKey,
        UnlockStep::Keymap,
        UnlockStep::Macros,
        UnlockStep::Screen,
        UnlockStep::Clock,
        UnlockStep::Restore,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            UnlockStep::Effect => "effect",
            UnlockStep::Live => "live",
            UnlockStep::PerKey => "perKey",
            UnlockStep::Keymap => "keymap",
            UnlockStep::Macros => "macros",
            UnlockStep::Screen => "screen",
            UnlockStep::Clock => "clock",
            UnlockStep::Restore => "restore",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|u| u.as_str() == s)
    }
}

/// Why a feature can't be used on the connected keyboard right now (Konu
/// 11, "neden" kodu). One fixed list: the interface says it, and usage data
/// counts it once a day (`feature-off`, `feature-map`). The string form
/// never changes; new reasons go at the end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, serde::Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export, rename = "FeatureReason")]
pub enum Reason {
    /// Locked: nobody has tried it on this model yet (the guided test opens it).
    Untested,
    /// The keyboard can't do it (its model has no such capability).
    Unsupported,
    /// Not over this connection (Bluetooth, the receiver).
    Connection,
    /// The keyboard doesn't answer.
    NoResponse,
    /// Another program is using the keyboard.
    Conflict,
    /// Paused by Keymotion's signed notice list.
    Paused,
    /// An error in the app.
    Error,
}

impl Reason {
    pub const ALL: &'static [Reason] = &[
        Reason::Untested,
        Reason::Unsupported,
        Reason::Connection,
        Reason::NoResponse,
        Reason::Conflict,
        Reason::Paused,
        Reason::Error,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Reason::Untested => "untested",
            Reason::Unsupported => "unsupported",
            Reason::Connection => "connection",
            Reason::NoResponse => "no-response",
            Reason::Conflict => "conflict",
            Reason::Paused => "paused",
            Reason::Error => "error",
        }
    }
}

/// How far along a feature is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export, rename = "FeatureStatus")]
pub enum Status {
    /// Behind a switch in Settings, labelled as such.
    Experimental,
    Stable,
    /// Going away; still works.
    Deprecated,
}

/// One feature's facts. `&'static` so the registry is a plain constant.
#[derive(Debug, Clone, Copy)]
pub struct FeatureSpec {
    pub id: FeatureId,
    /// Empty: writes nothing to the keyboard.
    pub writes: &'static [Write],
    /// The model capability the feature needs; `None` for features that only
    /// combine others (profiles, backups).
    pub needs: Option<Capability>,
    /// Where the app offers it, before the model's own capabilities narrow it.
    pub connections: &'static [ConnectionKind],
    /// The guided test step that unlocks it on a model nobody has tested.
    /// A feature that writes in more than one way (a focus timer's lights
    /// and its screen card) needs the step of each way it writes: the lock
    /// follows what is written ([`UnlockStep`]), this is the step its page
    /// offers.
    pub guide_step: Option<UnlockStep>,
    /// Features it writes through: their locks and guide steps apply too.
    pub via: &'static [FeatureId],
    /// Pages (`PageId` in `store.ts`) the feature lives on.
    pub pages: &'static [&'static str],
    /// The user guide page: `site/src/content/docs/guide/<slug>.mdx`.
    pub docs: Option<&'static str>,
    /// The first version with the feature.
    pub since: &'static str,
    pub status: Status,
    /// Whether usage time is counted (the usage data of Konu 1).
    pub usage: bool,
}

impl FeatureSpec {
    /// The interface text key of the feature's name, in every language.
    pub fn name_key(&self) -> String {
        format!("feature.{}", self.id.as_str())
    }

    pub fn writes_anything(&self) -> bool {
        !self.writes.is_empty()
    }
}

use ConnectionKind::{Bluetooth, Dongle, Usb};
use Write::{Clock as WClock, Flash, Live, Screen as WScreen};

const fn spec(id: FeatureId) -> FeatureSpec {
    FeatureSpec {
        id,
        writes: &[],
        needs: None,
        connections: &[Usb],
        guide_step: None,
        via: &[],
        pages: &[],
        docs: None,
        since: "0.1.0",
        status: Status::Stable,
        usage: true,
    }
}

/// Every feature. Order is the order of the interface and the guide.
pub const REGISTRY: &[FeatureSpec] = &[
    // Over the 2.4 GHz receiver (`05 10`) once it is verified on the
    // reference keyboard (K4); until then the cable only.
    FeatureSpec {
        writes: &[Flash],
        needs: Some(Capability::Lighting),
        guide_step: Some(UnlockStep::Effect),
        pages: &["lighting"],
        docs: Some("lighting"),
        ..spec(FeatureId::LightingEffect)
    },
    FeatureSpec {
        writes: &[Flash],
        needs: Some(Capability::PerKeyRgb),
        guide_step: Some(UnlockStep::PerKey),
        pages: &["lighting"],
        docs: Some("lighting"),
        ..spec(FeatureId::LightingPerKey)
    },
    FeatureSpec {
        writes: &[Live],
        needs: Some(Capability::Lighting),
        guide_step: Some(UnlockStep::Live),
        pages: &["lighting"],
        docs: Some("lighting"),
        ..spec(FeatureId::LightingPreview)
    },
    FeatureSpec {
        needs: Some(Capability::Lighting),
        pages: &["overview"],
        docs: Some("overview"),
        usage: false,
        ..spec(FeatureId::Mirror)
    },
    FeatureSpec {
        writes: &[Live],
        needs: Some(Capability::Lighting),
        guide_step: Some(UnlockStep::Live),
        pages: &["settings"],
        docs: Some("settings"),
        ..spec(FeatureId::Calibration)
    },
    FeatureSpec {
        writes: &[Flash],
        needs: Some(Capability::Keymap),
        guide_step: Some(UnlockStep::Keymap),
        pages: &["keymap"],
        docs: Some("key-mapping"),
        ..spec(FeatureId::Keymap)
    },
    FeatureSpec {
        writes: &[Flash],
        needs: Some(Capability::Macros),
        guide_step: Some(UnlockStep::Macros),
        pages: &["macros"],
        docs: Some("macros"),
        ..spec(FeatureId::Macros)
    },
    FeatureSpec {
        writes: &[WScreen],
        needs: Some(Capability::Screen),
        guide_step: Some(UnlockStep::Screen),
        pages: &["screen"],
        docs: Some("screen"),
        ..spec(FeatureId::ScreenPicture)
    },
    FeatureSpec {
        writes: &[WScreen],
        needs: Some(Capability::Screen),
        guide_step: Some(UnlockStep::Screen),
        pages: &["screen"],
        docs: Some("screen"),
        ..spec(FeatureId::ScreenLive)
    },
    // Over the 2.4 GHz receiver (`0C 10`) once it is verified on the
    // reference keyboard (K4); until then the cable only.
    FeatureSpec {
        writes: &[WClock],
        needs: Some(Capability::Clock),
        guide_step: Some(UnlockStep::Clock),
        pages: &["overview", "connection"],
        docs: Some("overview"),
        usage: false,
        ..spec(FeatureId::Clock)
    },
    // The receiver's battery reading (`20 01`) is K3: a read, measured.
    FeatureSpec {
        needs: Some(Capability::Battery),
        connections: &[Usb, Dongle, Bluetooth],
        pages: &["overview", "connection"],
        docs: Some("connection"),
        usage: false,
        ..spec(FeatureId::Battery)
    },
    FeatureSpec {
        writes: &[Flash, WScreen],
        via: &[
            FeatureId::LightingEffect,
            FeatureId::LightingPerKey,
            FeatureId::Keymap,
            FeatureId::Macros,
            FeatureId::ScreenPicture,
        ],
        pages: &["profiles"],
        docs: Some("profiles"),
        ..spec(FeatureId::Profiles)
    },
    FeatureSpec {
        writes: &[Flash, Live],
        via: &[FeatureId::Profiles, FeatureId::LightingPreview],
        pages: &["profiles"],
        docs: Some("profiles"),
        since: "1.2.0",
        ..spec(FeatureId::ProfilesByApp)
    },
    FeatureSpec {
        writes: &[Live, WScreen],
        needs: Some(Capability::Lighting),
        guide_step: Some(UnlockStep::Live),
        via: &[FeatureId::ScreenLive],
        pages: &["focus"],
        docs: Some("focus-timer"),
        ..spec(FeatureId::Focus)
    },
    FeatureSpec {
        writes: &[Live],
        needs: Some(Capability::Lighting),
        guide_step: Some(UnlockStep::Live),
        pages: &["gauges"],
        docs: Some("system-gauges"),
        ..spec(FeatureId::Gauges)
    },
    FeatureSpec {
        writes: &[Live],
        needs: Some(Capability::Lighting),
        guide_step: Some(UnlockStep::Live),
        pages: &["music"],
        docs: Some("music-mode"),
        since: "1.2.0",
        ..spec(FeatureId::Music)
    },
    FeatureSpec {
        writes: &[Live, WScreen],
        needs: Some(Capability::Lighting),
        guide_step: Some(UnlockStep::Live),
        via: &[FeatureId::ScreenLive],
        pages: &["reminders"],
        docs: Some("reminders"),
        ..spec(FeatureId::Reminders)
    },
    FeatureSpec {
        writes: &[Live, WScreen],
        needs: Some(Capability::Lighting),
        guide_step: Some(UnlockStep::Live),
        via: &[FeatureId::ScreenLive],
        pages: &["calendar"],
        docs: Some("calendar"),
        ..spec(FeatureId::Calendar)
    },
    FeatureSpec {
        writes: &[Live, WScreen],
        needs: Some(Capability::Lighting),
        guide_step: Some(UnlockStep::Live),
        via: &[FeatureId::ScreenLive],
        pages: &["games"],
        docs: Some("game-session"),
        since: "1.2.0",
        ..spec(FeatureId::Games)
    },
    FeatureSpec {
        writes: &[Live, WScreen, Flash],
        needs: Some(Capability::Lighting),
        guide_step: Some(UnlockStep::Live),
        via: &[FeatureId::ScreenLive, FeatureId::Profiles],
        pages: &["agents"],
        docs: Some("ai-agents"),
        since: "1.2.0",
        ..spec(FeatureId::Agents)
    },
    FeatureSpec {
        writes: &[Flash, WScreen],
        guide_step: Some(UnlockStep::Restore),
        pages: &["connection"],
        docs: Some("connection"),
        since: "1.3.0",
        usage: false,
        ..spec(FeatureId::BackupRestore)
    },
];

/// The registry entry of `id`.
pub fn spec_of(id: FeatureId) -> &'static FeatureSpec {
    REGISTRY.iter().find(|s| s.id == id).expect("every FeatureId has a registry entry (tested)")
}

/// Whether some feature that needs `capability` is offered over
/// `connection`: what the app drives there, out of what a model file says
/// the keyboard offers (kb-core `mode_capabilities`). Over the 2.4 GHz
/// receiver a capability stays off until one of its features lists the
/// receiver, which happens only once that feature is verified there (K4).
pub fn offered(capability: Capability, connection: ConnectionKind) -> bool {
    REGISTRY.iter().any(|s| s.needs == Some(capability) && s.connections.contains(&connection))
}

/// Whether the app offers feature `id` over `connection`.
pub fn offered_on(id: FeatureId, connection: ConnectionKind) -> bool {
    spec_of(id).connections.contains(&connection)
}

/// One feature as the interface, the checks and the server read it
/// (`features.json`).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FeatureInfo {
    pub id: FeatureId,
    pub writes: Vec<Write>,
    /// The model capability (`Feature` in the bindings), if any.
    #[ts(type = "string | null")]
    pub needs: Option<Capability>,
    #[ts(type = "Array<\"usb\" | \"dongle\" | \"bluetooth\">")]
    pub connections: Vec<ConnectionKind>,
    pub guide_step: Option<UnlockStep>,
    pub via: Vec<FeatureId>,
    pub pages: Vec<String>,
    pub docs: Option<String>,
    pub since: String,
    pub status: Status,
    pub usage: bool,
    pub name_key: String,
}

impl From<&FeatureSpec> for FeatureInfo {
    fn from(s: &FeatureSpec) -> Self {
        Self {
            id: s.id,
            writes: s.writes.to_vec(),
            needs: s.needs,
            connections: s.connections.to_vec(),
            guide_step: s.guide_step,
            via: s.via.to_vec(),
            pages: s.pages.iter().map(|p| (*p).to_owned()).collect(),
            docs: s.docs.map(str::to_owned),
            since: s.since.to_owned(),
            status: s.status,
            usage: s.usage,
            name_key: s.name_key(),
        }
    }
}

/// The whole registry in `features.json` form.
pub fn catalog() -> Vec<FeatureInfo> {
    REGISTRY.iter().map(FeatureInfo::from).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_id_has_exactly_one_entry_in_order() {
        let ids: Vec<FeatureId> = REGISTRY.iter().map(|s| s.id).collect();
        assert_eq!(ids, FeatureId::ALL, "registry order follows the id list, one entry each");
    }

    #[test]
    fn ids_round_trip_and_look_alike() {
        for &id in FeatureId::ALL {
            assert_eq!(FeatureId::parse(id.as_str()), Some(id));
            let json = serde_json::to_string(&id).unwrap();
            assert_eq!(json, format!("\"{}\"", id.as_str()), "serde uses the same string");
            assert!(
                id.as_str().chars().all(|c| c.is_ascii_lowercase() || c == '.' || c == '-'),
                "{id:?}: lower case, dots and dashes only"
            );
        }
        let unique: HashSet<&str> = FeatureId::ALL.iter().map(|i| i.as_str()).collect();
        assert_eq!(unique.len(), FeatureId::ALL.len());
    }

    #[test]
    fn steps_and_reasons_round_trip() {
        for &u in UnlockStep::ALL {
            assert_eq!(UnlockStep::parse(u.as_str()), Some(u));
            assert_eq!(serde_json::to_string(&u).unwrap(), format!("\"{}\"", u.as_str()));
        }
        for &r in Reason::ALL {
            assert_eq!(serde_json::to_string(&r).unwrap(), format!("\"{}\"", r.as_str()));
        }
        // Every step unlocks something.
        for &u in UnlockStep::ALL {
            assert!(REGISTRY.iter().any(|s| s.guide_step == Some(u)), "{u:?} unlocks no feature");
        }
    }

    #[test]
    fn writing_features_are_unlocked_by_a_guide_step_or_through_others() {
        for s in REGISTRY {
            if s.writes_anything() {
                assert!(
                    s.guide_step.is_some() || !s.via.is_empty(),
                    "{:?} writes to the keyboard: it needs a guide step or the features it writes through",
                    s.id
                );
            }
            for v in s.via {
                assert_ne!(*v, s.id, "{:?} cannot write through itself", s.id);
            }
        }
    }

    #[test]
    fn every_feature_has_a_page_a_guide_page_and_a_version() {
        for s in REGISTRY {
            assert!(!s.pages.is_empty(), "{:?} has no page", s.id);
            assert!(s.docs.is_some(), "{:?} has no user guide page", s.id);
            let parts: Vec<&str> = s.since.split('.').collect();
            assert!(
                parts.len() == 3 && parts.iter().all(|p| p.parse::<u32>().is_ok()),
                "{:?}: since {}",
                s.id,
                s.since
            );
            assert!(!s.connections.is_empty(), "{:?} works nowhere", s.id);
        }
    }

    /// Release gate (Konu 4b): every stable feature that writes to the
    /// keyboard through a model capability has been verified on the
    /// reference keyboard (AK980 PRO, "04 xx" family over USB) and is listed
    /// in that mode's `verified_features`. Every listed id must exist.
    #[test]
    fn the_reference_keyboard_verifies_every_writing_feature() {
        let models = kb_devices::catalogue().unwrap();
        let reference = models.iter().find(|m| m.id == "ajazz-ak980-pro").expect("reference model");
        let mode = reference
            .modes
            .iter()
            .find(|m| m.kind == ConnectionKind::Usb && reference.protocol_of(m) == kb_devices::Protocol::SonixFf13)
            .expect("reference USB mode");
        let listed: Vec<FeatureId> = mode
            .verified_features
            .iter()
            .map(|s| FeatureId::parse(s).unwrap_or_else(|| panic!("verified_features: unknown id {s}")))
            .collect();
        for s in REGISTRY {
            if s.status == Status::Stable && s.writes_anything() && s.needs.is_some() {
                assert!(
                    listed.contains(&s.id),
                    "{} writes but is not in the reference keyboard's verified_features",
                    s.id.as_str()
                );
            }
        }
        for m in models.iter().flat_map(|m| m.modes.iter()) {
            for s in &m.verified_features {
                assert!(FeatureId::parse(s).is_some(), "verified_features: unknown id {s}");
            }
        }
    }

    /// Release gate for the 2.4 GHz receiver: a feature that writes over it
    /// has been verified on the reference keyboard behind its receiver (K4)
    /// and is listed in that mode's `verified_features`, with the firmware
    /// it was verified on. Reads (the battery) need no write proof.
    #[test]
    fn the_reference_receiver_verifies_every_writing_feature_it_offers() {
        let models = kb_devices::catalogue().unwrap();
        let reference = models.iter().find(|m| m.id == "ajazz-ak980-pro").expect("reference model");
        let mode = reference.mode(Dongle).expect("reference receiver mode");
        for s in REGISTRY.iter().filter(|s| s.connections.contains(&Dongle) && s.writes_anything()) {
            assert!(
                mode.verified_features.iter().any(|v| v == s.id.as_str()),
                "{} is offered over the receiver but not verified there (verified_features)",
                s.id.as_str()
            );
            assert!(!mode.verified_firmware.is_empty(), "{}: no verified firmware for the receiver", s.id.as_str());
        }
        // Nothing live goes over the receiver: no real-time frames exist there.
        for s in REGISTRY.iter().filter(|s| s.connections.contains(&Dongle)) {
            assert!(!s.writes.contains(&Write::Live) && !s.writes.contains(&Write::Screen), "{:?}", s.id);
            assert!(s.via.is_empty(), "{:?}: nothing combined goes over the receiver", s.id);
        }
    }

    #[test]
    fn offered_follows_the_registry() {
        assert!(offered(Capability::Battery, Dongle));
        assert!(offered(Capability::Battery, Bluetooth));
        assert!(!offered(Capability::Screen, Dongle));
        assert!(!offered(Capability::Keymap, Dongle));
        assert!(!offered(Capability::PerKeyRgb, Dongle));
        assert_eq!(offered(Capability::Clock, Dongle), offered_on(FeatureId::Clock, Dongle));
        assert_eq!(offered(Capability::Lighting, Dongle), offered_on(FeatureId::LightingEffect, Dongle));
        assert!(offered(Capability::Lighting, Usb));
    }

    /// `cargo test` writes the registry for the interface, the checks and
    /// the server. CI fails when the committed copy is stale.
    #[test]
    fn export_features_json() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app/src/bindings");
        std::fs::create_dir_all(&dir).unwrap();
        let json = serde_json::to_string_pretty(&catalog()).unwrap();
        std::fs::write(dir.join("features.json"), json + "\n").unwrap();
    }
}
