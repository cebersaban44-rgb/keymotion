//! Profiles: named sets of the keyboard's settings (lighting, key mapping,
//! macros and, when the user asks, a screen picture) the user puts on the
//! keyboard in one go. They live in `profiles.json` in the config folder,
//! versioned and written like the other settings: a damaged file is kept
//! aside as `profiles.json.bak-…` and reported once (`settings.rs`).
//!
//! # What "current" means
//!
//! A profile made "from the current settings" takes what this computer
//! recorded as saved on the keyboard, never an editor's unsaved draft:
//!
//! * lighting: the Lighting page's record (`lighting.json`), its
//!   `savedPerKey` design or else its `appliedEffect`; unknown when the app
//!   never stored either;
//! * key mapping and macros: the records the device actor keeps
//!   (`keymap.json`, `macros.json`); a layer never written is the factory
//!   layout, macros never written are none;
//! * screen: the library item the GIF page shows, as far as the app knows.
//!
//! # Loading
//!
//! A profile goes to the keyboard one part at a time, in the order of
//! [`ProfilePart`], through the device actor's own requests (effect,
//! per-key, keymap, macros), so every check before a write applies. A part
//! that already equals the record is skipped and nothing is written for it;
//! a keymap layer that already matches is skipped too. The UI runs the parts
//! one by one, stops at the first failure and names it. The screen part is
//! an ordinary library upload the UI starts (`screen_upload`).
//!
//! # The built-in profile
//!
//! "Varsayılan" cannot be renamed, changed or deleted. It holds the factory
//! key layout (both layers back to the default, the Key mapping page's
//! "back to factory" write), no macros, and the factory effect the protocol
//! crate documents (`EffectSettings::factory`: Rolling, rainbow, brightness
//! 5, speed 3; docs site: developers/protocol). No firmware reset command
//! is ever sent.
//!
//! # Profile files
//!
//! One profile exported on its own, beside the backup format (`backup.rs`):
//!
//! ```text
//! {
//!   "kind": "keymotion-profile",   // always this
//!   "version": 1,                  // a newer number is refused
//!   "createdMs": 1794000000000,
//!   "appVersion": "0.1.0",
//!   "profile": {
//!     "name": "Oyun", "modelId": "ajazz-ak980-pro",
//!     "lighting": { "kind": "per-key", "colors": { "33": "#ff8a3d" }, "brightness": 5 },
//!     "keymap": { "base": { "33": "02000400" }, "fn": {} },
//!     "macros": [ { "name": "imza", "steps": [["down", 4, 20]] }, null ],
//!     "screen": { "name", "kind", "createdMs", "data": "<base64>" }   // as in a backup
//!   }
//! }
//! ```
//!
//! Every part is optional. The screen picture travels with the file (the
//! factory animation never does, as in a backup). What an action key does
//! never does either (`actions/`): the key goes back to its default on
//! import, and how many did is said. An import is checked
//! whole before anything is stored.

use crate::backup::ScreenItemBackup;
use crate::driver::family;
use crate::dto::{Feature, ScreenItem, ScreenItemKind, MACRO_NAME_MAX};
use crate::settings::{self, StoredKeymap, StoredLayer, StoredMacro, StoredMacros};
use kb_devices::Model;
use kb_protocol::aa::{self, effect::MORE_EFFECTS};
use kb_protocol::sonix::keymap::{KeyAction, Layer};
use kb_protocol::sonix::screen::{Panel, ScreenAnimation};
use kb_protocol::sonix::{caps, EffectSettings, EFFECTS, MAX_LEVEL, PER_KEY_MAX_IDX};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use ts_rs::TS;

pub const FILE: &str = "profiles.json";
const VERSION: u32 = 1;
/// Id of the built-in profile ("Varsayılan").
pub const DEFAULT_ID: &str = "default";
/// Longest profile name.
pub const NAME_MAX: usize = 40;
/// Profiles a user can keep.
pub const MAX_PROFILES: usize = 100;

/// `kind` of a profile file.
pub const FILE_KIND: &str = "keymotion-profile";
pub const FILE_VERSION: u32 = 1;
/// Larger profile files are refused before they are read (a picture of 140
/// frames is about 12 MB in base64).
pub const MAX_FILE_BYTES: usize = 32 * 1024 * 1024;

// Errors the UI words itself (lib/errors.ts).
pub const ERR_NOT_PROFILE: &str = "not a profile file";
pub const ERR_BACKUP_FILE: &str = "a backup file, not a profile";
pub const ERR_NEWER: &str = "profile from a newer version";
pub const ERR_DAMAGED: &str = "profile file damaged";
pub const ERR_TOO_LARGE: &str = "profile file too large";
pub const ERR_OTHER_MODEL: &str = "profile for another keyboard model";
pub const ERR_NAME_TAKEN: &str = "profile name taken";
pub const ERR_NAME_EMPTY: &str = "profile name empty";
pub const ERR_FULL: &str = "profile limit reached";
pub const ERR_NOTHING: &str = "nothing to put in the profile";
pub const ERR_BUILT_IN: &str = "the default profile cannot be changed";
pub const ERR_UNKNOWN: &str = "unknown profile";
pub const ERR_SCREEN_PART: &str = "the screen part is uploaded from the library";

// ------------------------------------------------------------------ parts

/// A part of a profile, in loading order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum ProfilePart {
    Lighting,
    Keymap,
    Macros,
    Screen,
}

impl ProfilePart {
    pub const ALL: [Self; 4] = [Self::Lighting, Self::Keymap, Self::Macros, Self::Screen];

    fn name(self) -> &'static str {
        match self {
            Self::Lighting => "lighting",
            Self::Keymap => "keymap",
            Self::Macros => "macros",
            Self::Screen => "screen",
        }
    }
}

impl std::fmt::Display for ProfilePart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// The lighting of a profile, in the shape the Lighting page keeps what it
/// stored on the keyboard (`lighting.ts` `appliedEffect` / `savedPerKey`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ProfileLighting {
    /// A built-in effect.
    Effect { mode: u8, color: String, rainbow: bool, brightness: u8, speed: u8, direction: u8 },
    /// A per-key design: LED (decimal) → `#rrggbb`; keys not listed are off.
    PerKey { colors: BTreeMap<String, String>, brightness: u8 },
}

/// One LED of a per-key design and its colour.
pub type LitKey = (u8, [u8; 3]);

/// `#rrggbb` in lower case, or `None`.
fn hex(v: &str) -> Option<String> {
    let h = v.trim().strip_prefix('#')?;
    (h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit())).then(|| format!("#{}", h.to_ascii_lowercase()))
}

impl ProfileLighting {
    /// The factory effect (`EffectSettings::factory`).
    pub fn factory() -> Self {
        let f = EffectSettings::factory();
        let [r, g, b] = f.color;
        Self::Effect {
            mode: f.mode,
            color: format!("#{r:02x}{g:02x}{b:02x}"),
            rainbow: f.rainbow,
            brightness: f.brightness,
            speed: f.speed,
            direction: f.direction,
        }
    }

    /// One of the makers' extra effects ([`MORE_EFFECTS`]) or a keyboard's
    /// own, which 1.4.2 doesn't know.
    fn is_extra(&self) -> bool {
        let Self::Effect { mode, .. } = self else { return false };
        family::is_own_effect(*mode) || MORE_EFFECTS.iter().any(|e| e.id == *mode)
    }

    /// Checked and in one spelling (lower-case colours, plain LED numbers);
    /// `None` when no keyboard would take it. Which effects this one has is
    /// for [`Lacks`].
    pub fn checked(self) -> Option<Self> {
        match self {
            Self::Effect { mode, color, rainbow, brightness, speed, direction } => {
                let e = Self::Effect { mode, color: hex(&color)?, rainbow, brightness, speed, direction };
                let s = e.settings()?;
                if family::is_own_effect(s.mode) {
                    family::own_effect(&s)?;
                } else {
                    aa::effect::info(s.mode)?;
                    aa::effect::AaEffect::from_settings(&s).ok()?;
                }
                Some(e)
            }
            Self::PerKey { colors, brightness } => {
                if brightness > MAX_LEVEL {
                    return None;
                }
                let mut out = BTreeMap::new();
                for (led, c) in colors {
                    let led = led.trim().parse::<u8>().ok().filter(|&l| l <= PER_KEY_MAX_IDX)?;
                    if out.insert(led.to_string(), hex(&c)?).is_some() {
                        return None;
                    }
                }
                Some(Self::PerKey { colors: out, brightness })
            }
        }
    }

    /// The effect as the keyboard takes it (`None` for a per-key design).
    pub fn settings(&self) -> Option<EffectSettings> {
        let Self::Effect { mode, color, rainbow, brightness, speed, direction } = self else { return None };
        Some(EffectSettings {
            mode: *mode,
            color: crate::dto::parse_hex(color).ok()?,
            rainbow: *rainbow,
            brightness: *brightness,
            speed: *speed,
            direction: *direction,
        })
    }

    /// Per-key colours as the keyboard takes them (`None` for an effect).
    pub fn per_key(&self) -> Option<(Vec<LitKey>, u8)> {
        let Self::PerKey { colors, brightness } = self else { return None };
        let keys = colors
            .iter()
            .filter_map(|(led, c)| Some((led.parse::<u8>().ok()?, crate::dto::parse_hex(c).ok()?)))
            .collect();
        Some((keys, *brightness))
    }

    /// What the keyboard has according to the Lighting page's record
    /// (`lighting.json`): its per-key design, else its effect; `None` when
    /// the app has not stored either.
    pub fn from_record(state: &Map<String, Value>) -> Option<Self> {
        if let Some(saved) = state.get("savedPerKey").filter(|v| v.is_object()) {
            let colors = saved.get("colors").and_then(Value::as_object)?;
            let colors =
                colors.iter().map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect::<Option<_>>()?;
            let brightness = saved.get("brightness").and_then(Value::as_u64).and_then(|b| u8::try_from(b).ok())?;
            return Self::PerKey { colors, brightness }.checked();
        }
        let applied = state.get("appliedEffect").filter(|v| v.is_object())?;
        let e: crate::dto::EffectRequest = serde_json::from_value(applied.clone()).ok()?;
        Self::Effect {
            mode: e.mode,
            color: e.color,
            rainbow: e.rainbow,
            brightness: e.brightness,
            speed: e.speed,
            direction: e.direction,
        }
        .checked()
    }

    /// The same light on the keyboard. Effects compare only what the effect
    /// uses: the colour does not count while its rainbow is on, nor the
    /// speed for an effect without one.
    pub fn same(&self, other: &Self) -> bool {
        match (self.settings(), other.settings()) {
            (Some(a), Some(b)) => same_effect(&a, &b),
            (None, None) => self == other,
            _ => false,
        }
    }

    /// The record the Lighting page keeps after this went to the keyboard.
    pub fn stored(&self) -> crate::lighting::StoredLight {
        match self {
            Self::Effect { mode, color, rainbow, brightness, speed, direction } => {
                crate::lighting::StoredLight::Effect(serde_json::json!({
                    "mode": mode, "color": color, "rainbow": rainbow,
                    "brightness": brightness, "speed": speed, "direction": direction,
                }))
            }
            Self::PerKey { colors, brightness } => {
                crate::lighting::StoredLight::PerKey { colors: serde_json::json!(colors), brightness: *brightness }
            }
        }
    }
}

fn same_effect(a: &EffectSettings, b: &EffectSettings) -> bool {
    if a.mode != b.mode {
        return false;
    }
    if family::is_own_effect(a.mode) {
        // Without what the effect doesn't use.
        let [a, b] = [a, b].map(|s| family::own_effect(s).unwrap_or(*s));
        return a == b;
    }
    let Some(fx) = aa::effect::info(a.mode) else { return a == b };
    let rainbow = fx.has(caps::RAINBOW);
    let color = fx.has(caps::COLOR) && !(rainbow && a.rainbow);
    (!rainbow || a.rainbow == b.rainbow)
        && (!color || a.color == b.color)
        && (!fx.has(caps::BRIGHTNESS) || a.brightness == b.brightness)
        && (!fx.has(caps::SPEED) || a.speed == b.speed)
        && (!fx.has(caps::DIRECTION2 | caps::DIRECTION4) || a.direction == b.direction)
}

/// Both key mapping layers of a profile, as `keymap.json` keeps a layer:
/// LED (decimal) → table entry as 8 hex digits. Empty is the factory layout.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileKeymap {
    #[serde(default)]
    pub base: BTreeMap<String, String>,
    #[serde(default, rename = "fn")]
    pub fn_layer: BTreeMap<String, String>,
}

impl ProfileKeymap {
    /// The record of a model (`None`: never written, the factory layout).
    pub fn from_record(k: Option<&StoredKeymap>) -> Self {
        k.map(|k| Self { base: k.base.entries.clone(), fn_layer: k.fn_layer.entries.clone() }).unwrap_or_default()
    }

    pub fn layer(&self, layer: Layer) -> &BTreeMap<String, String> {
        match layer {
            Layer::Base => &self.base,
            Layer::Fn => &self.fn_layer,
        }
    }

    fn layer_mut(&mut self, layer: Layer) -> &mut BTreeMap<String, String> {
        match layer {
            Layer::Base => &mut self.base,
            Layer::Fn => &mut self.fn_layer,
        }
    }

    /// Keys that differ from the factory layout, both layers.
    pub fn changes(&self) -> usize {
        self.base.len() + self.fn_layer.len()
    }

    /// A key runs a macro. Without the macros such a key only has a number,
    /// and would run whatever macro has that number later.
    pub fn runs_macros(&self) -> bool {
        [Layer::Base, Layer::Fn].into_iter().any(|l| {
            let layer = StoredLayer { entries: self.layer(l).clone(), ..Default::default() };
            layer.actions().values().any(|a| matches!(a, KeyAction::Macro { .. }))
        })
    }

    /// Checked against `model` and in the canonical form the record keeps
    /// after a write (so a loaded profile matches its record).
    pub fn checked(self, model: &Model) -> Option<Self> {
        let mut out = Self::default();
        for layer in [Layer::Base, Layer::Fn] {
            let src = self.layer(layer);
            let actions = StoredLayer { entries: src.clone(), ..Default::default() }.actions();
            if actions.len() != src.len() {
                return None;
            }
            let map = kb_core::keymap::canonical(model, layer, actions).ok()?;
            *out.layer_mut(layer) = StoredLayer::new(&map, 0).entries;
        }
        Some(out)
    }
}

/// Macros without the unused slots at the end (the record keeps them so).
pub fn trimmed(mut slots: Vec<Option<StoredMacro>>) -> Vec<Option<StoredMacro>> {
    while matches!(slots.last(), Some(None)) {
        slots.pop();
    }
    slots
}

/// Macros the keyboard would take, names cleaned like the editor's.
fn macros_checked(slots: Vec<Option<StoredMacro>>) -> Option<Vec<Option<StoredMacro>>> {
    let slots: Vec<Option<StoredMacro>> = trimmed(slots)
        .into_iter()
        .map(|m| m.map(|m| StoredMacro { name: m.name.trim().chars().take(MACRO_NAME_MAX).collect(), steps: m.steps }))
        .collect();
    let image = StoredMacros { slots: slots.clone(), ..Default::default() }.image_slots();
    kb_protocol::sonix::macros::macro_image(&image).ok()?;
    Some(slots)
}

/// A library item a profile shows on the screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileScreen {
    /// Library id (content hash).
    pub id: String,
    /// Its name when the profile was made (shown if the item is gone).
    pub name: String,
}

fn is_item_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

// ------------------------------------------------------------ 1.4.2 and files

/// A profile's light in a file: `lighting`, or `moreLighting` for an effect
/// 1.4.2 doesn't know. That version refuses a whole backup over such an
/// effect; a field it doesn't know it skips, and the profile comes without
/// its light.
mod light_fields {
    use super::ProfileLighting;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Fields {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lighting: Option<ProfileLighting>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        more_lighting: Option<ProfileLighting>,
    }

    pub fn serialize<S: Serializer>(light: &Option<ProfileLighting>, s: S) -> Result<S::Ok, S::Error> {
        let (more_lighting, lighting) = light.clone().map_or((None, None), |l| match l.is_extra() {
            true => (Some(l), None),
            false => (None, Some(l)),
        });
        Fields { lighting, more_lighting }.serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<ProfileLighting>, D::Error> {
        Fields::deserialize(d).map(|f| f.more_lighting.or(f.lighting))
    }
}

/// The profiles in a file (`profiles.json`, a backup): `profiles`, and in
/// `moreProfiles`, each with its place, those 1.4.2 would find empty
/// ([`light_fields`]): it refuses a whole backup over an empty one too.
pub mod profile_list {
    use super::Profile;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Default, Serialize, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    struct Lists {
        profiles: Vec<Profile>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        more_profiles: Vec<(usize, Profile)>,
    }

    pub fn serialize<S: Serializer>(all: &[Profile], s: S) -> Result<S::Ok, S::Error> {
        let empty_before = |p: &Profile| {
            p.parts() == [super::ProfilePart::Lighting] && p.lighting.as_ref().is_some_and(|l| l.is_extra())
        };
        let (more, known): (Vec<_>, Vec<_>) = all.iter().cloned().enumerate().partition(|(_, p)| empty_before(p));
        Lists { profiles: known.into_iter().map(|(_, p)| p).collect(), more_profiles: more }.serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Profile>, D::Error> {
        let Lists { profiles: mut all, more_profiles } = Lists::deserialize(d)?;
        for (at, p) in more_profiles {
            all.insert(at.min(all.len()), p);
        }
        Ok(all)
    }
}

// ------------------------------------------------------------------ profile

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub created_ms: f64,
    #[serde(default)]
    pub updated_ms: f64,
    /// Model the key mapping and macros belong to; empty for the built-in
    /// profile, which fits every model.
    pub model_id: String,
    #[serde(flatten, with = "light_fields")]
    pub lighting: Option<ProfileLighting>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keymap: Option<ProfileKeymap>,
    /// Slot `i` is macro `i`; `null` an unused slot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub macros: Option<Vec<Option<StoredMacro>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<ProfileScreen>,
}

/// What the keyboard has, as this computer recorded it (see the module docs).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Current {
    pub model_id: String,
    /// `None`: the app has not stored any lighting on the keyboard.
    pub lighting: Option<ProfileLighting>,
    pub keymap: ProfileKeymap,
    /// Trimmed (no unused slots at the end).
    pub macros: Vec<Option<StoredMacro>>,
    /// The library item the GIF page shows.
    pub screen: Option<ProfileScreen>,
    /// What the keyboard keeps whatever a profile says ("AA" family).
    pub kept: KeptOnKeyboard,
    /// What the keyboard on the cable has no place for.
    pub lacks: Lacks,
    pub unsure: Unsure,
}

/// What of the keyboard nobody knows since a save of it was cut off
/// (settings.rs `StoredLayer::unsure`): nothing is there already, whatever the
/// record says.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Unsure {
    pub base: bool,
    pub fn_layer: bool,
    pub macros: bool,
}

impl Unsure {
    /// By the app's records of a keyboard.
    pub fn of(keys: Option<&StoredKeymap>, macros: Option<&StoredMacros>) -> Self {
        Self {
            base: keys.is_some_and(|k| k.base.unsure),
            fn_layer: keys.is_some_and(|k| k.fn_layer.unsure),
            macros: macros.is_some_and(|m| m.unsure),
        }
    }

    fn layer(self, layer: Layer) -> bool {
        match layer {
            Layer::Base => self.base,
            Layer::Fn => self.fn_layer,
        }
    }
}

/// What of a profile the keyboard on the cable doesn't have. An earlier
/// version offered some keyboards more than they have, so a profile may hold
/// a design key by key for lights of one colour, or macros for a keyboard
/// without any.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lacks {
    /// Lights at all.
    pub effects: bool,
    /// Built-in effects of others it doesn't have.
    pub no_effects: Vec<u8>,
    /// Of the effects that are one family's own, the ones it has.
    pub own_effects: Vec<u8>,
    pub per_key: bool,
    pub keymap: bool,
    pub macros: bool,
}

impl Lacks {
    /// By what the keyboard has ([`crate::dto::KeyboardInfo::features`],
    /// [`crate::dto::KeyboardInfo::effects`]).
    pub fn of(features: &[Feature], effects: &[u8]) -> Self {
        let no = |f: Feature| !features.contains(&f);
        Self {
            effects: no(Feature::Lighting),
            no_effects: EFFECTS.iter().chain(&MORE_EFFECTS).map(|e| e.id).filter(|id| !effects.contains(id)).collect(),
            own_effects: effects.iter().copied().filter(|&id| family::is_own_effect(id)).collect(),
            per_key: no(Feature::PerKeyRgb),
            keymap: no(Feature::Keymap),
            macros: no(Feature::Macros),
        }
    }

    fn light(&self, l: &ProfileLighting) -> bool {
        match l {
            ProfileLighting::Effect { mode, .. } => {
                let others = family::is_own_effect(*mode) && !self.own_effects.contains(mode);
                self.effects || self.no_effects.contains(mode) || others
            }
            ProfileLighting::PerKey { .. } => self.per_key,
        }
    }
}

impl Current {
    /// Without what an earlier version recorded of a keyboard that doesn't
    /// have it: a new profile doesn't take it, and nothing goes back to it.
    pub fn without_lacking(mut self) -> Self {
        self.lighting = self.lighting.filter(|l| !self.lacks.light(l));
        if self.lacks.macros {
            self.macros.clear();
        }
        self
    }
}

/// Keys and macros of an "AA" keyboard that no write changes: set in
/// another program, or (keys) one of the keyboard's own functions. A
/// profile that names one leaves it as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeptOnKeyboard {
    pub base: Vec<u8>,
    pub fn_layer: Vec<u8>,
    /// Macro slots.
    pub macros: Vec<u8>,
    /// Keys with an action whose default never comes back (their factory
    /// function is one of the keyboard's own), per layer: a profile that
    /// doesn't name them leaves them as they are.
    pub base_pinned: Vec<u8>,
    pub fn_pinned: Vec<u8>,
    /// What the Fn layer's keys do from the factory, where 1.4.2 took that
    /// for set by the user ([`StoredLayer::factory`]): a profile from then
    /// that says so of a key says nothing about it.
    pub fn_factory: BTreeMap<String, String>,
    /// The keyboard doesn't report its Fn layer: all of it stays as it is.
    pub fn_closed: bool,
}

impl KeptOnKeyboard {
    fn layer(&self, layer: Layer) -> &[u8] {
        match layer {
            Layer::Base => &self.base,
            Layer::Fn => &self.fn_layer,
        }
    }

    fn pinned(&self, layer: Layer) -> &[u8] {
        match layer {
            Layer::Base => &self.base_pinned,
            Layer::Fn => &self.fn_pinned,
        }
    }

    /// What `current` would be compared with for a profile layer `keys`:
    /// pinned keys the profile doesn't name stay as they are, whatever the
    /// profile says, so they don't count; and how many there are.
    fn comparable(
        &self,
        current: &BTreeMap<String, String>,
        keys: &BTreeMap<String, String>,
        layer: Layer,
    ) -> (BTreeMap<String, String>, usize) {
        let pinned = self.pinned(layer);
        let mut out = current.clone();
        out.retain(|led, _| keys.contains_key(led) || !led.parse::<u8>().is_ok_and(|l| pinned.contains(&l)));
        let left = current.len() - out.len();
        (out, left)
    }

    /// `profile` without the keys that do what they do from the factory
    /// ([`Self::fn_factory`]).
    pub fn without_factory(&self, mut profile: Profile) -> Profile {
        if let Some(k) = &mut profile.keymap {
            self.drop_factory(&mut k.fn_layer);
        }
        profile
    }

    fn drop_factory(&self, fn_layer: &mut BTreeMap<String, String>) {
        fn_layer.retain(|led, action| self.fn_factory.get(led) != Some(action));
    }

    /// `layer` of `k` without the keys at their factory function
    /// ([`Self::fn_factory`]) and those the keyboard keeps, and how many of
    /// these there were.
    fn keys(&self, k: &ProfileKeymap, layer: Layer) -> (BTreeMap<String, String>, usize) {
        let mut all = k.layer(layer).clone();
        if layer == Layer::Fn {
            self.drop_factory(&mut all);
        }
        if layer == Layer::Fn && self.fn_closed {
            return (BTreeMap::new(), all.len());
        }
        let kept = self.layer(layer);
        let out: BTreeMap<String, String> = all
            .iter()
            .filter(|(led, _)| !led.parse::<u8>().is_ok_and(|l| kept.contains(&l)))
            .map(|(a, b)| (a.clone(), b.clone()))
            .collect();
        let left = all.len() - out.len();
        (out, left)
    }

    /// The first macro slot `macros` fills that holds a macro made in
    /// another program.
    fn macro_clash(&self, macros: &[Option<StoredMacro>]) -> Option<usize> {
        macros.iter().enumerate().find(|(i, m)| m.is_some() && self.macros.contains(&(*i as u8))).map(|(i, _)| i)
    }
}

/// Keys of a layer as loading a profile leaves them ([`Profile::keys_after`]).
struct KeysAfter {
    keys: BTreeMap<String, String>,
    /// Those the keyboard keeps.
    kept: usize,
    /// Those with no macro left to run.
    no_macro: usize,
}

/// The built-in profile (see the module docs).
pub fn default_profile() -> Profile {
    Profile {
        id: DEFAULT_ID.into(),
        name: String::new(),
        created_ms: 0.0,
        updated_ms: 0.0,
        model_id: String::new(),
        lighting: Some(ProfileLighting::factory()),
        keymap: Some(ProfileKeymap::default()),
        macros: Some(Vec::new()),
        screen: None,
    }
}

impl Profile {
    /// The parts it holds, in loading order.
    pub fn parts(&self) -> Vec<ProfilePart> {
        ProfilePart::ALL.into_iter().filter(|&p| self.has(p)).collect()
    }

    pub fn has(&self, part: ProfilePart) -> bool {
        match part {
            ProfilePart::Lighting => self.lighting.is_some(),
            ProfilePart::Keymap => self.keymap.is_some(),
            ProfilePart::Macros => self.macros.is_some(),
            ProfilePart::Screen => self.screen.is_some(),
        }
    }

    /// It can go to a keyboard of this model. One made while only the
    /// keyboard's command family was known goes to what the keyboard became
    /// with its light alone ([`family_light`]).
    pub fn fits(&self, model_id: &str) -> bool {
        self.model_id.is_empty()
            || self.model_id == model_id
            || (family_light(self) && same_model(&self.model_id, model_id))
    }

    /// Without the key mapping and macros of a keyboard known by its command
    /// family alone: it had none here, so an empty one says nothing about
    /// it, and must not clear what its owner sets once its keys are known.
    pub fn without_unknown_parts(mut self) -> Self {
        if kb_devices::family::protocol_of(&self.model_id).is_some() {
            self.keymap = self.keymap.filter(|k| k.changes() > 0);
            self.macros = self.macros.filter(|m| m.iter().any(Option::is_some));
        }
        self
    }

    /// The keyboard has no place for `part` as the profile holds it
    /// ([`Lacks`]).
    fn absent(&self, part: ProfilePart, current: &Current) -> bool {
        let lacks = &current.lacks;
        match part {
            ProfilePart::Lighting => self.lighting.as_ref().is_some_and(|l| lacks.light(l)),
            ProfilePart::Keymap => self.keymap.is_some() && lacks.keymap,
            ProfilePart::Macros => self.macros.is_some() && lacks.macros,
            ProfilePart::Screen => false,
        }
    }

    /// Place `slot` holds a macro once the profile is loaded. Nothing is known
    /// against one on a keyboard whose macros were cut off.
    fn leaves_macro(&self, slot: u8, current: &Current) -> bool {
        let brings = self.macros.as_ref().filter(|m| !current.lacks.macros && current.kept.macro_clash(m).is_none());
        let slots = brings.unwrap_or(&current.macros);
        slots.get(usize::from(slot)).is_some_and(Option::is_some)
            || current.kept.macros.contains(&slot)
            || (brings.is_none() && current.unsure.macros)
    }

    /// `layer` of `k` (the profile's keys, or those the keyboard has) as it is
    /// once the profile is loaded: no key is put, or left, on a place without
    /// a macro. A profile an earlier version made without its macros has such
    /// keys; one with macros and no keys takes them from the keyboard's.
    fn keys_after(&self, k: &ProfileKeymap, layer: Layer, current: &Current) -> KeysAfter {
        let (mut keys, kept) = current.kept.keys(k, layer);
        let actions = StoredLayer { entries: keys.clone(), ..Default::default() }.actions();
        let before = keys.len();
        keys.retain(|led, _| match led.parse::<u8>().ok().and_then(|l| actions.get(&l)) {
            Some(KeyAction::Macro { slot, .. }) => self.leaves_macro(*slot, current),
            _ => true,
        });
        KeysAfter { no_macro: before - keys.len(), keys, kept }
    }

    /// The layers of the keyboard's own keys that lose a macro to this
    /// profile, as they are then. None when it brings keys: those go by
    /// themselves.
    fn keys_freed(&self, current: &Current) -> Vec<(Layer, KeysAfter)> {
        if self.macros.is_none() || (self.keymap.is_some() && !current.lacks.keymap) {
            return Vec::new();
        }
        [Layer::Base, Layer::Fn]
            .into_iter()
            .map(|l| (l, self.keys_after(&current.keymap, l, current)))
            .filter(|(_, k)| k.no_macro > 0)
            .collect()
    }

    /// `part` equals what the keyboard has (a part not in the profile does).
    pub fn part_matches(&self, part: ProfilePart, current: &Current) -> bool {
        match part {
            ProfilePart::Lighting => {
                self.lighting.as_ref().is_none_or(|l| current.lighting.as_ref().is_some_and(|c| l.same(c)))
            }
            ProfilePart::Keymap => self.keymap.as_ref().is_none_or(|k| {
                [Layer::Base, Layer::Fn].into_iter().all(|l| {
                    let KeysAfter { keys, .. } = self.keys_after(k, l, current);
                    !current.unsure.layer(l) && current.kept.comparable(current.keymap.layer(l), &keys, l).0 == keys
                })
            }),
            ProfilePart::Macros => self.macros.as_ref().is_none_or(|m| !current.unsure.macros && *m == current.macros),
            ProfilePart::Screen => {
                self.screen.as_ref().is_none_or(|s| current.screen.as_ref().is_some_and(|c| c.id == s.id))
            }
        }
    }

    /// Every part it holds is on the keyboard ("Klavyede"). Not one of which
    /// the keyboard has no place for a part: that part isn't there, and the
    /// page says which.
    pub fn on_keyboard(&self, current: &Current) -> bool {
        let parts = self.parts();
        self.fits(&current.model_id) && !parts.is_empty() && parts.iter().all(|&p| self.part_matches(p, current))
    }

    /// Checked whole (a profile from a file or a backup): a known model,
    /// parts the keyboard takes, at least one part, a name.
    pub fn checked(mut self) -> Result<Self, String> {
        self = self.without_unknown_parts();
        // One of a keyboard known by its command family alone holds its
        // light: there are no keys to check anything else against.
        let model = match model(&self.model_id) {
            Some(m) => Some(m),
            None if family_light(&self) => None,
            None => return Err(ERR_OTHER_MODEL.into()),
        };
        self.name = clean_name(&self.name).ok_or(ERR_DAMAGED)?;
        if let Some(l) = self.lighting.take() {
            self.lighting = Some(l.checked().ok_or(ERR_DAMAGED)?);
        }
        if let Some(k) = self.keymap.take() {
            self.keymap = Some(model.and_then(|m| k.checked(m)).ok_or(ERR_DAMAGED)?);
        }
        if let Some(m) = self.macros.take() {
            self.macros = Some(macros_checked(m).ok_or(ERR_DAMAGED)?);
        }
        if let Some(s) = self.screen.take() {
            if !is_item_id(&s.id) {
                return Err(ERR_DAMAGED.into());
            }
            self.screen =
                Some(ProfileScreen { id: s.id.to_ascii_lowercase(), name: crate::screen_lib::clean_name(&s.name) });
        }
        if self.parts().is_empty() {
            return Err(ERR_DAMAGED.into());
        }
        Ok(self)
    }
}

/// A profile of a keyboard known by its command family alone, with what such
/// a keyboard has: its light (and a library picture).
fn family_light(p: &Profile) -> bool {
    kb_devices::family::protocol_of(&p.model_id).is_some()
        && p.lighting.is_some()
        && p.keymap.is_none()
        && p.macros.is_none()
}

/// Whether `id` names the model `now` too: the same one, or the id it had
/// while only its command family was known.
pub fn same_model(id: &str, now: &str) -> bool {
    id == now || kb_devices::family::became(id, now)
}

fn model(id: &str) -> Option<&'static Model> {
    kb_devices::catalogue().ok()?.iter().find(|m| m.id == id)
}

/// A usable name: no control characters, trimmed, at most [`NAME_MAX`].
pub fn clean_name(name: &str) -> Option<String> {
    let n: String = name.chars().filter(|c| !c.is_control()).collect();
    let n: String = n.trim().chars().take(NAME_MAX).collect();
    let n = n.trim_end();
    (!n.is_empty()).then(|| n.to_string())
}

// ------------------------------------------------------------------ for the UI

/// Which parts "create from the current settings" takes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ProfileParts {
    pub lighting: bool,
    pub keymap: bool,
    pub macros: bool,
    pub screen: bool,
}

/// A profile's lighting, in short.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[ts(export)]
pub enum ProfileLightingInfo {
    Effect { mode: u8, color: String, rainbow: bool, brightness: u8 },
    PerKey { keys: u32, brightness: u8 },
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ProfileScreenInfo {
    pub id: String,
    /// The library item's name now, else the one kept in the profile.
    pub name: String,
    /// The item is still in the library (else this part cannot be loaded).
    pub in_library: bool,
    /// Pages an upload takes (0 when the item is gone).
    pub pages: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ProfileInfo {
    pub id: String,
    /// Empty for the built-in profile (the UI names it).
    pub name: String,
    pub built_in: bool,
    pub created_ms: f64,
    pub updated_ms: f64,
    pub lighting: Option<ProfileLightingInfo>,
    /// Keys changed from the factory layout; `null`: not in the profile.
    pub keymap: Option<u32>,
    /// Macros; `null`: not in the profile.
    pub macros: Option<u32>,
    /// Macros on the keyboard that loading deletes: they aren't in it.
    pub macros_gone: u32,
    /// Keys that would have no macro to run once it is loaded: they go back
    /// to what they do by themselves.
    pub keys_without_macro: u32,
    pub screen: Option<ProfileScreenInfo>,
    /// Every part it holds is on the keyboard.
    pub on_keyboard: bool,
    /// Parts loading would write (they differ from the keyboard's record),
    /// in order. A screen picture no longer in the library is not among them.
    pub to_write: Vec<ProfilePart>,
    /// Parts the keyboard has no place for, left out by loading (an earlier
    /// version offered them).
    pub absent: Vec<ProfilePart>,
    /// Made for another keyboard model: it cannot be loaded here.
    pub other_model: bool,
}

/// What "create from the current settings" can take now.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ProfileCurrent {
    /// The app knows the lighting it last stored on the keyboard.
    pub lighting: bool,
    /// The library item on the screen, by name; `null` when it is not one.
    pub screen: Option<String>,
    /// A key runs a macro: a profile with the keys takes the macros too.
    pub keys_run_macros: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ProfilesState {
    /// The user's profiles, oldest first.
    pub profiles: Vec<ProfileInfo>,
    /// The built-in "Varsayılan".
    pub factory: ProfileInfo,
    pub current: ProfileCurrent,
    /// No room for another profile.
    pub full: bool,
}

/// A profile just made (created, duplicated or imported).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ProfileSaved {
    pub id: String,
    pub name: String,
}

/// A profile brought in from a file.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ProfileImported {
    pub id: String,
    pub name: String,
    /// Keys that started something on the computer the file is from: back
    /// to their default, as that does not come with the file.
    pub action_keys: u32,
}

/// How a part of a load went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum PartLoaded {
    /// Written to the keyboard.
    Written,
    /// The keyboard had it already; nothing was written.
    Same,
    /// Written, except keys the keyboard keeps (set in another program, or
    /// one of its own functions: "AA" family).
    Kept,
    /// Not written: it would replace a macro made in another program
    /// ("AA" family).
    Skipped,
    /// Not written: the keyboard doesn't have it. The other parts go on.
    Absent,
}

/// A library item, as far as a profile needs it: its name and upload pages.
pub struct LibraryItem {
    pub name: String,
    pub pages: u32,
}

/// The profile for the UI. `library` finds an item by id.
pub fn info(
    p: &Profile,
    built_in: bool,
    current: &Current,
    library: &dyn Fn(&str) -> Option<LibraryItem>,
) -> ProfileInfo {
    let other_model = !p.fits(&current.model_id);
    let screen = p.screen.as_ref().map(|s| {
        let item = library(&s.id);
        ProfileScreenInfo {
            id: s.id.clone(),
            name: item.as_ref().map_or_else(|| s.name.clone(), |i| i.name.clone()),
            in_library: item.is_some(),
            pages: item.map_or(0, |i| i.pages),
        }
    });
    let gone = screen.as_ref().is_some_and(|s| !s.in_library);
    let differ: Vec<ProfilePart> = if other_model {
        Vec::new()
    } else {
        p.parts()
            .into_iter()
            .filter(|&part| !p.part_matches(part, current) && !(part == ProfilePart::Screen && gone))
            .collect()
    };
    let (absent, to_write): (Vec<_>, Vec<_>) = differ.into_iter().partition(|&part| p.absent(part, current));
    // By what they type, wherever they are and whatever they are called.
    let kept = |m: &StoredMacro| p.macros.iter().flatten().flatten().any(|own| own.steps == m.steps);
    let macros_gone = if to_write.contains(&ProfilePart::Macros) {
        current.macros.iter().flatten().filter(|m| !kept(m)).count() as u32
    } else {
        0
    };
    let keys_without_macro: usize = match &p.keymap {
        Some(k) if to_write.contains(&ProfilePart::Keymap) => {
            [Layer::Base, Layer::Fn].into_iter().map(|l| p.keys_after(k, l, current).no_macro).sum()
        }
        _ if to_write.contains(&ProfilePart::Macros) => p.keys_freed(current).iter().map(|(_, k)| k.no_macro).sum(),
        _ => 0,
    };
    ProfileInfo {
        id: p.id.clone(),
        name: if built_in { String::new() } else { p.name.clone() },
        built_in,
        created_ms: p.created_ms,
        updated_ms: p.updated_ms,
        lighting: p.lighting.as_ref().map(|l| match l {
            ProfileLighting::Effect { mode, color, rainbow, brightness, .. } => ProfileLightingInfo::Effect {
                mode: *mode,
                color: color.clone(),
                rainbow: *rainbow,
                brightness: *brightness,
            },
            ProfileLighting::PerKey { colors, brightness } => {
                ProfileLightingInfo::PerKey { keys: colors.len() as u32, brightness: *brightness }
            }
        }),
        keymap: p.keymap.as_ref().map(|k| k.changes() as u32),
        macros: p.macros.as_ref().map(|m| m.iter().flatten().count() as u32),
        macros_gone,
        keys_without_macro: keys_without_macro as u32,
        screen,
        on_keyboard: p.on_keyboard(current),
        to_write,
        absent,
        other_model,
    }
}

// ------------------------------------------------------------------ store

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Stored {
    #[serde(flatten, with = "profile_list")]
    profiles: Vec<Profile>,
}

/// The user's profiles (managed state; the built-in one is not stored).
pub struct ProfileStore {
    dir: Option<PathBuf>,
    profiles: Vec<Profile>,
}

impl ProfileStore {
    /// Open `profiles.json` in `dir` (in memory only without a folder).
    pub fn open(dir: Option<&Path>) -> Self {
        let profiles =
            dir.and_then(|d| settings::load::<Stored>(d, FILE, VERSION)).map(|s| s.profiles).unwrap_or_default();
        let profiles = profiles.into_iter().map(Profile::without_unknown_parts).collect();
        Self { dir: dir.map(Path::to_path_buf), profiles }
    }

    pub fn profiles(&self) -> &[Profile] {
        &self.profiles
    }

    /// A profile by id, the built-in one included.
    pub fn get(&self, id: &str) -> Option<Profile> {
        if id == DEFAULT_ID {
            return Some(default_profile());
        }
        self.profiles.iter().find(|p| p.id == id).cloned()
    }

    pub fn state(&self, current: &Current, library: &dyn Fn(&str) -> Option<LibraryItem>) -> ProfilesState {
        ProfilesState {
            profiles: self.profiles.iter().map(|p| info(p, false, current, library)).collect(),
            factory: info(&default_profile(), true, current, library),
            current: ProfileCurrent {
                lighting: current.lighting.is_some(),
                screen: current.screen.as_ref().map(|s| s.name.clone()),
                keys_run_macros: current.keymap.runs_macros(),
            },
            full: self.profiles.len() >= MAX_PROFILES,
        }
    }

    /// Change the list and save it; nothing changes when saving fails.
    fn change<T>(&mut self, f: impl FnOnce(&mut Vec<Profile>) -> Result<T, String>) -> Result<T, String> {
        let mut next = self.profiles.clone();
        let out = f(&mut next)?;
        if let Some(dir) = &self.dir {
            settings::save(dir, FILE, VERSION, Stored { profiles: next.clone() })
                .map_err(|e| format!("profiles not saved: {e}"))?;
        }
        self.profiles = next;
        Ok(out)
    }

    /// A new profile from the current settings. Keys that run macros take
    /// them along, chosen or not.
    pub fn create(&mut self, name: &str, parts: ProfileParts, current: &Current, now: f64) -> Result<Profile, String> {
        let name = clean_name(name).ok_or(ERR_NAME_EMPTY)?;
        let profile = Profile {
            id: String::new(),
            name,
            created_ms: now,
            updated_ms: now,
            model_id: current.model_id.clone(),
            lighting: if parts.lighting { current.lighting.clone() } else { None },
            keymap: parts.keymap.then(|| current.keymap.clone()),
            macros: (parts.macros || (parts.keymap && current.keymap.runs_macros())).then(|| current.macros.clone()),
            screen: if parts.screen { current.screen.clone() } else { None },
        }
        .without_unknown_parts();
        if profile.parts().is_empty() {
            return Err(ERR_NOTHING.into());
        }
        self.change(|list| {
            if list.len() >= MAX_PROFILES {
                return Err(ERR_FULL.into());
            }
            if name_taken(list, &profile.name, None) {
                return Err(ERR_NAME_TAKEN.into());
            }
            let profile = Profile { id: new_id(list, now), ..profile };
            list.push(profile.clone());
            Ok(profile)
        })
    }

    /// The profile's parts from the current settings (the same parts; one
    /// the computer has no record of, such as unknown lighting, is kept), and
    /// the macros its keys run now.
    pub fn update(&mut self, id: &str, current: &Current, now: f64) -> Result<(), String> {
        self.change(|list| {
            let p = find(list, id)?;
            p.model_id = current.model_id.clone();
            if p.lighting.is_some() && current.lighting.is_some() {
                p.lighting = current.lighting.clone();
            }
            if p.keymap.is_some() {
                p.keymap = Some(current.keymap.clone());
            }
            if p.macros.is_some() || (p.keymap.is_some() && current.keymap.runs_macros()) {
                p.macros = Some(current.macros.clone());
            }
            if p.screen.is_some() && current.screen.is_some() {
                p.screen = current.screen.clone();
            }
            p.updated_ms = now;
            Ok(())
        })
    }

    pub fn rename(&mut self, id: &str, name: &str, now: f64) -> Result<(), String> {
        let name = clean_name(name).ok_or(ERR_NAME_EMPTY)?;
        self.change(|list| {
            if name_taken(list, &name, Some(id)) {
                return Err(ERR_NAME_TAKEN.into());
            }
            let p = find(list, id)?;
            if p.name != name {
                p.name = name;
                p.updated_ms = now;
            }
            Ok(())
        })
    }

    /// A copy named `name` (made unique: "Oyun kopyası (2)").
    pub fn duplicate(&mut self, id: &str, name: &str, now: f64) -> Result<Profile, String> {
        let name = clean_name(name).ok_or(ERR_NAME_EMPTY)?;
        let source = self.get(id).ok_or(ERR_UNKNOWN)?;
        self.add(Profile { name, ..source }, now)
    }

    pub fn delete(&mut self, id: &str) -> Result<(), String> {
        self.change(|list| {
            find(list, id)?;
            list.retain(|p| p.id != id);
            Ok(())
        })
    }

    /// Store a checked profile as a new one (an import or a copy): a new
    /// id, its name made unique.
    pub fn add(&mut self, profile: Profile, now: f64) -> Result<Profile, String> {
        self.change(|list| {
            if list.len() >= MAX_PROFILES {
                return Err(ERR_FULL.into());
            }
            let profile = Profile {
                id: new_id(list, now),
                name: unique_name(list, &profile.name),
                created_ms: now,
                updated_ms: now,
                ..profile
            };
            list.push(profile.clone());
            Ok(profile)
        })
    }

    /// Profiles from a backup: one with the same id replaces this
    /// computer's, the others are added (names made unique). Returns the
    /// ones left out because the list is full.
    pub fn merge(&mut self, profiles: Vec<Profile>, now: f64) -> Result<u32, String> {
        self.change(|list| {
            let mut skipped = 0;
            for p in profiles {
                if let Some(pos) = replaced_by(list, &p) {
                    let others: Vec<Profile> = list.iter().filter(|q| q.id != p.id).cloned().collect();
                    list[pos] = Profile { name: unique_name(&others, &p.name), ..p };
                } else if list.len() >= MAX_PROFILES {
                    skipped += 1;
                } else {
                    let id = if p.id.is_empty() || p.id == DEFAULT_ID { new_id(list, now) } else { p.id.clone() };
                    let name = unique_name(list, &p.name);
                    list.push(Profile { id, name, ..p });
                }
            }
            Ok(skipped)
        })
    }
}

/// The profile in `list` that one from a backup takes the place of.
fn replaced_by(list: &[Profile], p: &Profile) -> Option<usize> {
    list.iter().position(|q| q.id == p.id && p.id != DEFAULT_ID)
}

/// Whether one from a backup replaces one of this computer's
/// ([`ProfileStore::merge`]); else it is added.
pub fn replaces_one(list: &[Profile], p: &Profile) -> bool {
    replaced_by(list, p).is_some()
}

fn find<'a>(list: &'a mut [Profile], id: &str) -> Result<&'a mut Profile, String> {
    if id == DEFAULT_ID {
        return Err(ERR_BUILT_IN.into());
    }
    list.iter_mut().find(|p| p.id == id).ok_or_else(|| ERR_UNKNOWN.to_string())
}

fn name_taken(list: &[Profile], name: &str, except: Option<&str>) -> bool {
    let name = name.to_lowercase();
    list.iter().any(|p| Some(p.id.as_str()) != except && p.name.to_lowercase() == name)
}

/// `name`, or `name (2)`, `name (3)` … when taken.
fn unique_name(list: &[Profile], name: &str) -> String {
    if !name_taken(list, name, None) {
        return name.to_string();
    }
    for n in 2..1000 {
        let suffix = format!(" ({n})");
        let base: String = name.chars().take(NAME_MAX.saturating_sub(suffix.chars().count())).collect();
        let candidate = format!("{}{suffix}", base.trim_end());
        if !name_taken(list, &candidate, None) {
            return candidate;
        }
    }
    name.to_string()
}

fn new_id(list: &[Profile], now: f64) -> String {
    let mut n = now.max(0.0) as u64;
    loop {
        let id = format!("p{n:x}");
        if !list.iter().any(|p| p.id == id) {
            return id;
        }
        n += 1;
    }
}

// ------------------------------------------------------------------ loading

/// The writes a load makes. The app's goes through the device actor
/// (`lib.rs`); the tests use a stand-in.
pub trait Writer {
    fn effect(&mut self, effect: EffectSettings) -> Result<(), String>;
    fn per_key(&mut self, colors: Vec<(u8, [u8; 3])>, brightness: u8) -> Result<(), String>;
    fn keymap(&mut self, layer: Layer, entries: Vec<(u8, KeyAction)>) -> Result<(), String>;
    fn macros(&mut self, slots: Vec<Option<StoredMacro>>) -> Result<(), String>;
    /// The lighting is on the keyboard: update the Lighting page's record.
    fn lighting_stored(&mut self, lighting: &ProfileLighting) -> Result<(), String>;
}

/// A per-app profile whose macros were left out ([`PartLoaded::Skipped`]).
pub const ERR_MACROS_KEPT: &str =
    "the profile's macros were not loaded: they would replace a macro made in another program";

/// The error of a part that failed: `profile part failed (keymap): …`. The
/// UI names the part and words the cause (the backend's own error).
fn part_failed(part: ProfilePart, e: String) -> String {
    format!("profile part failed ({part}): {e}")
}

/// Put one part of `profile` on the keyboard, unless it is there already.
pub fn load_part(
    profile: &Profile,
    part: ProfilePart,
    current: &Current,
    w: &mut dyn Writer,
) -> Result<PartLoaded, String> {
    if !profile.fits(&current.model_id) {
        return Err(ERR_OTHER_MODEL.into());
    }
    if profile.part_matches(part, current) {
        return Ok(PartLoaded::Same);
    }
    if profile.absent(part, current) {
        tracing::info!(%part, "profile part left out: the keyboard doesn't have it");
        return Ok(PartLoaded::Absent);
    }
    match part {
        ProfilePart::Lighting => {
            let Some(l) = &profile.lighting else { return Ok(PartLoaded::Same) };
            let written = match (l.settings(), l.per_key()) {
                (Some(effect), _) => w.effect(effect),
                (None, Some((colors, brightness))) => w.per_key(colors, brightness),
                (None, None) => Err("invalid lighting".into()),
            };
            written.map_err(|e| part_failed(part, e))?;
            if let Err(e) = w.lighting_stored(l) {
                // The keyboard has it; only the Lighting page's record is behind.
                tracing::warn!("lighting record not updated: {e}");
            }
        }
        ProfilePart::Keymap => {
            let Some(k) = &profile.keymap else { return Ok(PartLoaded::Same) };
            // Keys the keyboard keeps ("AA") are left out: never written over.
            let mut left = 0;
            for layer in [Layer::Base, Layer::Fn] {
                let KeysAfter { keys, kept: out, no_macro } = profile.keys_after(k, layer, current);
                if no_macro > 0 {
                    tracing::info!(no_macro, "profile keys left out: the macro they run isn't there");
                }
                let (now, pinned) = current.kept.comparable(current.keymap.layer(layer), &keys, layer);
                left += out + pinned;
                if keys != now || current.unsure.layer(layer) {
                    let actions = StoredLayer { entries: keys, ..Default::default() }.actions().into_iter().collect();
                    w.keymap(layer, actions).map_err(|e| part_failed(part, e))?;
                }
            }
            if left > 0 {
                tracing::info!(left, "profile keys the keyboard keeps were left out");
                return Ok(PartLoaded::Kept);
            }
        }
        ProfilePart::Macros => {
            let Some(m) = &profile.macros else { return Ok(PartLoaded::Same) };
            // A macro made in another program is never replaced ("AA"): the
            // part waits rather than moving the profile's macros around.
            if let Some(slot) = current.kept.macro_clash(m) {
                tracing::info!(slot, "profile macros not loaded: a macro made in another program is in their slot");
                return Ok(PartLoaded::Skipped);
            }
            // Keys before macros, as everywhere: none is left on an empty place.
            for (layer, KeysAfter { keys, no_macro, .. }) in profile.keys_freed(current) {
                tracing::info!(no_macro, "keys freed: the macro they run goes with this profile");
                let actions = StoredLayer { entries: keys, ..Default::default() }.actions().into_iter().collect();
                w.keymap(layer, actions).map_err(|e| part_failed(part, e))?;
            }
            w.macros(m.clone()).map_err(|e| part_failed(part, e))?;
        }
        ProfilePart::Screen => return Err(ERR_SCREEN_PART.into()),
    }
    Ok(PartLoaded::Written)
}

/// A write the keyboard took and reports otherwise (`AaError::Readback`).
pub fn read_otherwise(error: &str) -> bool {
    error.contains("read back differs from what was written")
}

/// [`read_otherwise`], of a profile's light.
pub fn light_read_otherwise(error: &str) -> bool {
    read_otherwise(error) && error.starts_with(&part_failed(ProfilePart::Lighting, String::new()))
}

/// Put what a per-app switch writes on the keyboard: lighting, key mapping
/// and macros, never the screen (that is a library upload, on the live
/// budget). Returns how many parts were written. What the keyboard doesn't
/// have is no failure: the rest goes, and a later switch would find the same.
/// A light that read back otherwise doesn't keep the rest from going either;
/// it is the failure all the same, and isn't counted. `current` is read again
/// for each part.
pub fn load_for_program(
    profile: &Profile,
    mut current: impl FnMut() -> Result<Current, String>,
    w: &mut dyn Writer,
) -> Result<u32, String> {
    let mut written = 0;
    let mut skipped = false;
    let mut otherwise = None;
    for part in [ProfilePart::Lighting, ProfilePart::Keymap, ProfilePart::Macros] {
        if !profile.has(part) {
            continue;
        }
        let loaded = match load_part(profile, part, &current()?, w) {
            // Only after the light: macros without the keys that play them, or
            // the other way round, are half a profile.
            Err(e) if light_read_otherwise(&e) => {
                otherwise = Some(e);
                continue;
            }
            loaded => loaded?,
        };
        match loaded {
            PartLoaded::Written | PartLoaded::Kept => written += 1,
            PartLoaded::Same | PartLoaded::Absent => {}
            PartLoaded::Skipped => skipped = true,
        }
    }
    // Said once (then held for this keyboard: autoprofile.rs).
    if let Some(e) = otherwise {
        return Err(e);
    }
    if skipped {
        return Err(ERR_MACROS_KEPT.into());
    }
    Ok(written)
}

// ------------------------------------------------------------------ files

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileFile {
    pub kind: String,
    pub version: u32,
    #[serde(default)]
    pub created_ms: f64,
    #[serde(default)]
    pub app_version: String,
    pub profile: ExportedProfile,
}

/// A profile as it travels in a file: the screen picture with its data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportedProfile {
    pub name: String,
    pub model_id: String,
    #[serde(flatten, with = "light_fields")]
    pub lighting: Option<ProfileLighting>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keymap: Option<ProfileKeymap>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub macros: Option<Vec<Option<StoredMacro>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<ScreenItemBackup>,
}

/// The file for `profile`. `screen` is its library item and the item's
/// stored data when it has one; the factory animation stays out.
pub fn export(
    profile: &Profile,
    screen: Option<(&ScreenItem, &[u8])>,
    app_version: &str,
    now: f64,
) -> Result<Vec<u8>, String> {
    let screen = screen.filter(|(item, _)| item.kind != ScreenItemKind::Factory).map(|(item, blob)| {
        ScreenItemBackup::new(&item.name, item.kind, item.created_ms, blob).sized(item.panel().unwrap_or(Panel::AK980))
    });
    let file = ProfileFile {
        kind: FILE_KIND.into(),
        version: FILE_VERSION,
        created_ms: now,
        app_version: app_version.into(),
        profile: ExportedProfile {
            name: profile.name.clone(),
            model_id: profile.model_id.clone(),
            lighting: profile.lighting.clone(),
            keymap: profile.keymap.clone(),
            macros: profile.macros.clone(),
            screen,
        },
    };
    serde_json::to_vec_pretty(&file).map_err(|e| e.to_string())
}

/// Read a profile file: kind and version first (so a newer file says so
/// even when its fields changed), then the whole of it.
pub fn parse(bytes: &[u8]) -> Result<ProfileFile, String> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(ERR_TOO_LARGE.into());
    }
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let value: Value = serde_json::from_slice(bytes).map_err(|_| ERR_NOT_PROFILE.to_string())?;
    match value.get("kind").and_then(Value::as_str) {
        Some(FILE_KIND) => {}
        Some(crate::backup::KIND) => return Err(ERR_BACKUP_FILE.into()),
        _ => return Err(ERR_NOT_PROFILE.into()),
    }
    match value.get("version").and_then(Value::as_u64) {
        Some(v) if v == u64::from(FILE_VERSION) => {}
        Some(v) if v > u64::from(FILE_VERSION) => return Err(ERR_NEWER.into()),
        _ => return Err(ERR_DAMAGED.into()),
    }
    serde_json::from_value(value).map_err(|e| {
        tracing::info!("profile file not read: {e}");
        ERR_DAMAGED.to_string()
    })
}

/// A profile file checked for import: the profile (its screen part still
/// without a library id) and the picture to add to the library first.
pub struct Imported {
    pub profile: Profile,
    pub picture: Option<(String, ScreenItemKind, ScreenAnimation)>,
    /// See [`ProfileImported::action_keys`].
    pub action_keys: u32,
}

pub fn check_import(file: ProfileFile) -> Result<Imported, String> {
    let mut p = file.profile;
    // The numbers on its keys mean something on the other computer only.
    let action_keys = p.keymap.as_mut().map_or(0, |k| {
        let none = crate::actions::book::SlotMap::new();
        crate::actions::book::move_slots(&mut k.base, &none) + crate::actions::book::move_slots(&mut k.fn_layer, &none)
    });
    let picture = match p.screen {
        Some(item) if item.kind != ScreenItemKind::Factory => {
            let anim = item.animation().ok_or(ERR_DAMAGED)?;
            Some((item.name, item.kind, anim))
        }
        _ => None,
    };
    // A placeholder id passes the check; the library gives the real one.
    let screen = picture.as_ref().map(|(name, _, _)| ProfileScreen { id: "0".repeat(16), name: name.clone() });
    let profile = Profile {
        id: String::new(),
        name: p.name,
        created_ms: 0.0,
        updated_ms: 0.0,
        model_id: p.model_id,
        lighting: p.lighting,
        keymap: p.keymap,
        macros: p.macros,
        screen,
    }
    .checked()?;
    Ok(Imported { profile, picture, action_keys })
}

/// Profiles from a backup, checked: unknown models are left out (as the
/// backup's keymaps are), anything else damaged refuses the file.
pub fn check_backup(profiles: Vec<Profile>) -> Result<Vec<Profile>, String> {
    profiles
        .into_iter()
        .map(Profile::without_unknown_parts)
        .filter(|p| model(&p.model_id).is_some() || family_light(p))
        .map(|p| p.checked().map_err(|_| crate::backup::ERR_DAMAGED.to_string()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kb_core::keymap::LayerMap;
    use kb_protocol::sonix::keymap::MacroPlay;
    use kb_protocol::sonix::macros::{MacroStep, StepKind};
    use kb_protocol::sonix::screen::{self, rgb565, Frame};
    use std::fs;

    const MODEL: &str = "ajazz-ak980-pro";

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("klavye-profiles-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn effect(mode: u8, color: &str, rainbow: bool, brightness: u8) -> ProfileLighting {
        ProfileLighting::Effect { mode, color: color.into(), rainbow, brightness, speed: 3, direction: 0 }
    }

    fn per_key(keys: &[(&str, &str)], brightness: u8) -> ProfileLighting {
        ProfileLighting::PerKey {
            colors: keys.iter().map(|(l, c)| (l.to_string(), c.to_string())).collect(),
            brightness,
        }
    }

    fn keymap_with_a_on_fn() -> ProfileKeymap {
        let map = LayerMap::from([(33, KeyAction::key(0x04))]);
        ProfileKeymap { base: BTreeMap::new(), fn_layer: StoredLayer::new(&map, 1).entries }
    }

    fn a_macro(name: &str) -> StoredMacro {
        StoredMacro {
            name: name.into(),
            steps: vec![settings::StoredStep(MacroStep::new(StepKind::KeyDown, 0x04, 20))],
        }
    }

    fn current() -> Current {
        Current {
            model_id: MODEL.into(),
            lighting: Some(per_key(&[("33", "#ff8a3d")], 5)),
            keymap: keymap_with_a_on_fn(),
            macros: vec![Some(a_macro("imza")), None, Some(a_macro("ok"))],
            screen: Some(ProfileScreen { id: "00112233aabbccdd".into(), name: "Kedi".into() }),
            kept: KeptOnKeyboard::default(),
            lacks: Lacks::default(),
            unsure: Unsure::default(),
        }
    }

    fn all_parts() -> ProfileParts {
        ProfileParts { lighting: true, keymap: true, macros: true, screen: true }
    }

    fn item(name: &str, kind: ScreenItemKind) -> ScreenItem {
        ScreenItem {
            id: "0".repeat(16),
            name: name.into(),
            kind,
            frames: 2,
            loop_ms: 0,
            pages: 1,
            created_ms: 5.0,
            uploaded_ms: None,
            width: 240,
            height: 135,
        }
    }

    #[test]
    fn create_update_rename_delete_and_reload() {
        let dir = temp_dir("crud");
        let mut store = ProfileStore::open(Some(&dir));
        assert!(store.profiles().is_empty());
        let now = 1_794_000_000_000.0;
        let cur = current();

        let oyun = store.create("  Oyun ", all_parts(), &cur, now).unwrap();
        assert_eq!(oyun.name, "Oyun");
        assert_eq!(oyun.model_id, MODEL);
        assert_eq!(oyun.parts(), ProfilePart::ALL.to_vec());
        assert!(oyun.on_keyboard(&cur), "made from the current settings");
        let parts = ProfileParts { lighting: true, ..ProfileParts::default() };
        let ofis = store.create("Ofis", parts, &cur, now).unwrap();
        assert_eq!(ofis.parts(), vec![ProfilePart::Lighting]);
        assert_ne!(oyun.id, ofis.id);
        assert_eq!(store.create("oyun", parts, &cur, now).err(), Some(ERR_NAME_TAKEN.into()), "names ignore case");
        assert_eq!(store.create(" ", parts, &cur, now).err(), Some(ERR_NAME_EMPTY.into()));
        assert_eq!(store.create("Boş", ProfileParts::default(), &cur, now).err(), Some(ERR_NOTHING.into()));
        let no_light = Current { lighting: None, ..cur.clone() };
        assert_eq!(store.create("Işıksız", parts, &no_light, now).err(), Some(ERR_NOTHING.into()), "lighting unknown");

        // Update takes the current settings for the profile's own parts.
        let changed = Current { lighting: Some(effect(1, "#ffffff", false, 2)), ..cur.clone() };
        assert!(!store.get(&ofis.id).unwrap().on_keyboard(&changed));
        store.update(&ofis.id, &changed, now + 1.0).unwrap();
        let ofis2 = store.get(&ofis.id).unwrap();
        assert_eq!(ofis2.lighting, Some(effect(1, "#ffffff", false, 2)));
        assert_eq!(ofis2.keymap, None, "parts not in it stay out");
        assert_eq!(ofis2.updated_ms, now + 1.0);
        assert!(ofis2.on_keyboard(&changed));

        store.rename(&ofis.id, "İş", now + 2.0).unwrap();
        store.rename(&ofis.id, "iş", now + 2.0).unwrap();
        assert_eq!(store.rename(&ofis.id, "OYUN", now).err(), Some(ERR_NAME_TAKEN.into()));
        let copy = store.duplicate(&oyun.id, "Oyun", now + 3.0).unwrap();
        assert_eq!(copy.name, "Oyun (2)");
        assert_eq!(copy.keymap, oyun.keymap);

        // Everything is on disk.
        let reopened = ProfileStore::open(Some(&dir));
        assert_eq!(reopened.profiles(), store.profiles());
        assert_eq!(reopened.profiles().iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Oyun", "iş", "Oyun (2)"]);

        store.delete(&copy.id).unwrap();
        assert_eq!(store.delete(&copy.id).err(), Some(ERR_UNKNOWN.into()));
        assert_eq!(ProfileStore::open(Some(&dir)).profiles().len(), 2);
        let text = fs::read_to_string(dir.join(FILE)).unwrap();
        assert!(text.contains(r#""version": 1"#) && text.contains(r#""kind": "per-key""#), "{text}");
        let _ = fs::remove_dir_all(&dir);
    }

    /// `profiles.json` as 1.4.2 writes it for a keyboard driven by its
    /// command family alone: the light, and "nothing" for keys and macros.
    #[test]
    fn a_profile_from_before_the_keyboard_was_on_the_list_still_fits() {
        const OLD: &str = "family-0c45-800a-aula-s75pro";
        const NOW: &str = "board-aula-s75pro";
        let dir = temp_dir("family");
        fs::create_dir_all(&dir).unwrap();
        let light = serde_json::json!({
            "kind": "effect", "mode": 11, "color": "#ff8a3d", "rainbow": true, "brightness": 4, "speed": 3, "direction": 0
        });
        let made = |id: &str, name: &str, model: &str| {
            serde_json::json!({
                "id": id, "name": name, "createdMs": 1.0, "updatedMs": 1.0, "modelId": model,
                "lighting": light, "keymap": { "base": {}, "fn": {} }, "macros": []
            })
        };
        let file =
            serde_json::json!({ "version": 1, "profiles": [made("p1", "Work", OLD), made("p2", "Play", MODEL)] });
        fs::write(dir.join(FILE), file.to_string()).unwrap();
        let mut store = ProfileStore::open(Some(&dir));
        let (work, play) = (store.get("p1").unwrap(), store.get("p2").unwrap());
        assert_eq!(play.parts().len(), 3, "another keyboard's is as it was");

        // On the list now, with a key its owner has set since.
        let now = Current { model_id: NOW.into(), lighting: None, macros: Vec::new(), ..current() };
        assert!(work.fits(OLD) && work.fits(NOW) && !work.fits("board-aula-s75pro-aa") && !work.fits(MODEL));
        let state = store.state(&now, &|_| None);
        assert_eq!((state.profiles[0].other_model, state.profiles[1].other_model), (false, true));
        assert_eq!(state.profiles[0].to_write, [ProfilePart::Lighting], "it never clears the keys");
        // Taking the settings of now makes it the keyboard's own.
        let lit = Current { lighting: Some(effect(1, "#ffffff", false, 2)), ..now.clone() };
        store.update("p1", &lit, 2.0).unwrap();
        assert_eq!(ProfileStore::open(Some(&dir)).get("p1").unwrap().model_id, NOW);

        // A new one on a keyboard still known by its family alone holds its
        // light; a file and a backup bring it back.
        let family = Current { model_id: OLD.into(), keymap: ProfileKeymap::default(), ..lit };
        let new = store.create("New", all_parts(), &Current { screen: None, ..family }, 3.0).unwrap();
        assert_eq!(new.parts(), [ProfilePart::Lighting]);
        let bytes = export(&new, None, "1.4.3", 3.0).unwrap();
        assert_eq!(check_import(parse(&bytes).unwrap()).unwrap().profile.model_id, OLD);
        let keys = Profile { keymap: Some(keymap_with_a_on_fn()), ..work.clone() };
        assert!(keys.fits(OLD) && !keys.fits(NOW), "nobody knew its keys");
        let nothing = Profile { lighting: None, keymap: Some(ProfileKeymap::default()), ..work.clone() };
        let old: Vec<Profile> = serde_json::from_value(file["profiles"].clone()).unwrap();
        let back = check_backup([old, vec![keys, nothing]].concat()).unwrap();
        assert_eq!(back, [work, play], "keys of a keyboard nobody described are made up");
        let _ = fs::remove_dir_all(&dir);
    }

    /// The same, made with Lighting left out or before any light was saved:
    /// all it holds is "no keys, no macros", and loading that on the
    /// keyboard, by hand or by a per-app rule, would clear both.
    #[test]
    fn a_profile_without_a_light_from_before_the_list_never_clears_the_keys() {
        const OLD: &str = "family-0c45-800a-aula-s75pro";
        const NOW: &str = "board-aula-s75pro";
        let dir = temp_dir("family-dark");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(FILE),
            r#"{"version":1,"profiles":[{"id":"p1","name":"Work","createdMs":1.0,"updatedMs":1.0,
                "modelId":"family-0c45-800a-aula-s75pro","keymap":{"base":{},"fn":{}},"macros":[]}]}"#,
        )
        .unwrap();
        let mut store = ProfileStore::open(Some(&dir));
        let work = store.get("p1").unwrap();
        assert!(work.parts().is_empty() && work.fits(OLD) && !work.fits(NOW));
        let now = Current { model_id: NOW.into(), ..current() };
        let state = store.state(&now, &|_| None);
        assert!(state.profiles[0].other_model && state.profiles[0].to_write.is_empty(), "listed, and never loaded");

        struct Nothing;
        impl Writer for Nothing {
            fn effect(&mut self, _: EffectSettings) -> Result<(), String> {
                panic!("written")
            }
            fn per_key(&mut self, _: Vec<(u8, [u8; 3])>, _: u8) -> Result<(), String> {
                panic!("written")
            }
            fn keymap(&mut self, _: Layer, _: Vec<(u8, KeyAction)>) -> Result<(), String> {
                panic!("written")
            }
            fn macros(&mut self, _: Vec<Option<StoredMacro>>) -> Result<(), String> {
                panic!("written")
            }
            fn lighting_stored(&mut self, _: &ProfileLighting) -> Result<(), String> {
                panic!("written")
            }
        }
        // As the page and a per-app rule load it, on the keyboard and on one
        // still known by its family alone.
        for at in [now.clone(), Current { model_id: OLD.into(), ..now }] {
            for part in ProfilePart::ALL {
                let r = load_part(&work, part, &at, &mut Nothing);
                assert!(matches!(r, Err(_) | Ok(PartLoaded::Same)), "{part}: {r:?}");
            }
        }
        // Nor is a new one made of nothing.
        let dark = Current { model_id: OLD.into(), lighting: None, ..Current::default() };
        assert_eq!(store.create("Dark", all_parts(), &dark, 1.0).err(), Some(ERR_NOTHING.into()));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_default_profile_is_protected() {
        let mut store = ProfileStore::open(None);
        let cur = current();
        for r in [store.rename(DEFAULT_ID, "Benim", 1.0), store.update(DEFAULT_ID, &cur, 1.0), store.delete(DEFAULT_ID)]
        {
            assert_eq!(r.err(), Some(ERR_BUILT_IN.into()));
        }
        let d = store.get(DEFAULT_ID).unwrap();
        assert_eq!(d.lighting, Some(ProfileLighting::factory()));
        assert_eq!(d.keymap, Some(ProfileKeymap::default()), "factory layout");
        assert_eq!(d.macros, Some(Vec::new()), "no macros");
        assert!(d.fits("any-model"));
        // A copy of it is an ordinary profile.
        let copy = store.duplicate(DEFAULT_ID, "Fabrika", 1.0).unwrap();
        assert_ne!(copy.id, DEFAULT_ID);
        store.rename(&copy.id, "Fabrika 2", 2.0).unwrap();
        let state = store.state(&cur, &|_| None);
        assert!(state.factory.built_in && state.factory.name.is_empty());
        assert_eq!(state.profiles.len(), 1);
    }

    #[test]
    fn the_limit_holds() {
        let mut store = ProfileStore::open(None);
        let cur = current();
        let parts = ProfileParts { macros: true, ..ProfileParts::default() };
        for i in 0..MAX_PROFILES {
            store.create(&format!("P{i}"), parts, &cur, i as f64).unwrap();
        }
        assert!(store.state(&cur, &|_| None).full);
        assert_eq!(store.create("Bir tane daha", parts, &cur, 0.0).err(), Some(ERR_FULL.into()));
        let first = store.profiles()[0].id.clone();
        assert_eq!(store.duplicate(&first, "Kopya", 0.0).err(), Some(ERR_FULL.into()));
    }

    #[test]
    fn a_closed_fn_layer_keeps_every_key_and_says_so() {
        let kept = KeptOnKeyboard { fn_closed: true, ..Default::default() };
        let mut k = ProfileKeymap::default();
        k.layer_mut(Layer::Base).insert("33".into(), "02000400".into());
        k.layer_mut(Layer::Fn).insert("34".into(), "02000500".into());
        assert_eq!(kept.keys(&k, Layer::Fn), (BTreeMap::new(), 1));
        assert_eq!(kept.keys(&k, Layer::Base), (k.layer(Layer::Base).clone(), 0));
    }

    #[test]
    fn a_damaged_file_is_kept_aside_and_reported() {
        let dir = temp_dir("damaged");
        fs::create_dir_all(&dir).unwrap();
        let damaged = r#"{"version":1,"profiles":[{"id":"p1","name":"Oyun","#;
        fs::write(dir.join(FILE), damaged).unwrap();
        let mut store = ProfileStore::open(Some(&dir));
        assert!(store.profiles().is_empty(), "defaults");
        let reset = settings::unshown_resets().into_iter().find(|r| r.dir == dir && r.file == FILE).expect("reported");
        let backup = reset.backup.expect("kept aside");
        assert!(backup.starts_with("profiles.json.bak-"));
        assert_eq!(fs::read_to_string(dir.join(&backup)).unwrap(), damaged);
        // The next save writes a new file; the copy stays.
        store.create("Yeni", ProfileParts { keymap: true, ..ProfileParts::default() }, &current(), 1.0).unwrap();
        assert_eq!(ProfileStore::open(Some(&dir)).profiles().len(), 1);
        assert_eq!(fs::read_to_string(dir.join(&backup)).unwrap(), damaged);

        fs::write(dir.join(FILE), r#"{"version":9,"profiles":[]}"#).unwrap();
        assert!(ProfileStore::open(Some(&dir)).profiles().is_empty(), "newer version");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn matching_compares_what_the_keyboard_shows() {
        let cur = current();
        let profile = |lighting| Profile { lighting: Some(lighting), ..default_profile() };
        let on = |p: &Profile, c: &Current| p.part_matches(ProfilePart::Lighting, c);
        // Per-key: same keys, colours (any case) and brightness.
        let pk = profile(per_key(&[("033", "#FF8A3D")], 5).checked().unwrap());
        assert!(on(&pk, &cur));
        assert!(!on(&profile(per_key(&[("33", "#ff8a3d")], 4)), &cur));
        assert!(!on(&profile(per_key(&[("33", "#ff8a3d"), ("34", "#ff8a3d")], 5)), &cur));
        // Effects: the colour does not count while rainbow is on.
        let rolling = Current { lighting: Some(effect(11, "#ff8a3d", true, 5)), ..cur.clone() };
        assert!(on(&default_profile(), &rolling), "the editor's default effect is the factory one");
        assert!(!on(&profile(effect(11, "#ff8a3d", false, 5)), &rolling));
        let static_red = Current { lighting: Some(effect(1, "#ff0000", false, 3)), ..cur.clone() };
        assert!(on(&profile(effect(1, "#FF0000", false, 3)), &static_red));
        assert!(!on(&profile(effect(1, "#00ff00", false, 3)), &static_red));
        // Static has no speed: a different one is the same light.
        let mut fast = effect(1, "#ff0000", false, 3);
        if let ProfileLighting::Effect { speed, .. } = &mut fast {
            *speed = 5;
        }
        assert!(on(&profile(fast), &static_red));
        assert!(!on(&profile(effect(1, "#ff0000", false, 3)), &Current { lighting: None, ..cur.clone() }));

        // Keymap, macros and screen.
        let full = Profile {
            id: "p1".into(),
            name: "Oyun".into(),
            model_id: MODEL.into(),
            lighting: cur.lighting.clone(),
            keymap: Some(cur.keymap.clone()),
            macros: Some(cur.macros.clone()),
            screen: cur.screen.clone(),
            created_ms: 0.0,
            updated_ms: 0.0,
        };
        assert!(full.on_keyboard(&cur));
        assert!(!full.on_keyboard(&Current { keymap: ProfileKeymap::default(), ..cur.clone() }));
        assert!(!full.on_keyboard(&Current { macros: Vec::new(), ..cur.clone() }));
        assert!(!full.on_keyboard(&Current { screen: None, ..cur.clone() }));
        assert!(!full.on_keyboard(&Current { model_id: "other".into(), ..cur.clone() }), "another model");

        // A fresh computer: factory keymap, no macros, lighting unknown.
        let fresh = Current { model_id: MODEL.into(), ..Current::default() };
        let d = default_profile();
        assert!(!d.on_keyboard(&fresh), "the lighting is not known");
        let st = ProfileStore::open(None).state(&fresh, &|_| None);
        assert_eq!(st.factory.to_write, vec![ProfilePart::Lighting], "only the lighting would be written");
        assert!(d.on_keyboard(&Current { lighting: Some(ProfileLighting::factory()), ..fresh }));
    }

    #[test]
    fn current_lighting_comes_from_the_lighting_record() {
        use serde_json::json;
        let rec = |v: Value| ProfileLighting::from_record(v.as_object().unwrap());
        let rolling =
            json!({ "mode": 11, "color": "#FF8A3D", "rainbow": true, "brightness": 5, "speed": 3, "direction": 0 });
        assert_eq!(
            rec(json!({ "savedPerKey": { "colors": { "33": "#FF8A3D" }, "brightness": 4 }, "appliedEffect": null })),
            Some(per_key(&[("33", "#ff8a3d")], 4))
        );
        assert_eq!(rec(json!({ "savedPerKey": null, "appliedEffect": rolling })), Some(effect(11, "#ff8a3d", true, 5)));
        assert_eq!(
            rec(json!({ "savedPerKey": null, "appliedEffect": null, "effect": rolling, "draft": "effect" })),
            None,
            "an edit is not what the keyboard has"
        );
        assert_eq!(rec(json!({ "appliedEffect": { "mode": 1 } })), None);
        assert_eq!(rec(json!({})), None);
    }

    #[test]
    fn keys_that_run_macros_take_them_along() {
        let run = LayerMap::from([(33, KeyAction::Macro { slot: 0, play: MacroPlay::Once })]);
        let keymap = ProfileKeymap { base: StoredLayer::new(&run, 1).entries, fn_layer: BTreeMap::new() };
        let cur = Current { keymap, ..current() };
        let mut store = ProfileStore::open(None);
        let keys_only = ProfileParts { keymap: true, ..ProfileParts::default() };
        let p = store.create("Oyun", keys_only, &cur, 1.0).unwrap();
        assert_eq!(p.macros, Some(cur.macros.clone()));
        assert!(store.state(&cur, &|_| None).current.keys_run_macros);
        // Plain keys take nothing along, until one runs a macro.
        let plain = store.create("Ofis", keys_only, &current(), 1.0).unwrap();
        assert_eq!(plain.macros, None);
        store.update(&plain.id, &cur, 2.0).unwrap();
        assert_eq!(store.get(&plain.id).unwrap().macros, Some(cur.macros.clone()));
    }

    #[test]
    fn info_counts_the_macros_that_loading_deletes() {
        let other = |code| {
            let steps = [StepKind::KeyDown, StepKind::KeyUp].map(|k| settings::StoredStep(MacroStep::new(k, code, 20)));
            StoredMacro { name: format!("{code}"), steps: steps.to_vec() }
        };
        let mut store = ProfileStore::open(None);
        let cur = Current { macros: vec![Some(other(4)), Some(other(5))], ..current() };
        store.create("Oyun", all_parts(), &cur, 1.0).unwrap();
        let gone = |macros| store.state(&Current { macros, ..cur.clone() }, &|_| None).profiles[0].macros_gone;
        assert_eq!(gone(cur.macros.clone()), 0, "the same");
        assert_eq!(gone(vec![Some(other(6)), Some(other(7)), Some(other(4))]), 2, "one is in it, in another place");
        assert_eq!(gone(Vec::new()), 0);
    }

    /// Versions before this one made profiles of keys without the macros they
    /// run.
    #[test]
    fn no_key_is_loaded_onto_a_place_without_a_macro() {
        let run = |slot| KeyAction::Macro { slot, play: MacroPlay::Once };
        let three = LayerMap::from([(33, run(0)), (34, run(5)), (35, KeyAction::key(0x04))]);
        let old = Profile {
            id: "p1".into(),
            name: "Eski".into(),
            model_id: MODEL.into(),
            lighting: None,
            keymap: Some(ProfileKeymap { base: StoredLayer::new(&three, 1).entries, fn_layer: BTreeMap::new() }),
            macros: None,
            ..default_profile()
        };
        let cur = Current { keymap: ProfileKeymap::default(), ..current() };
        // The keyboard has a macro in the first place, and none in the sixth.
        let about = |p: &Profile, c: &Current| {
            let i = info(p, false, c, &|_| None);
            (i.keys_without_macro, i.to_write, i.on_keyboard)
        };
        assert_eq!(about(&old, &cur), (1, vec![ProfilePart::Keymap], false));
        let mut kb = FakeKeyboard::default();
        assert_eq!(load_part(&old, ProfilePart::Keymap, &cur, &mut kb), Ok(PartLoaded::Written));
        assert_eq!(kb.writes, ["keymap Base 2"]);
        // Then it is there, as far as it can be.
        let two = LayerMap::from([(33, run(0)), (35, KeyAction::key(0x04))]);
        let base = StoredLayer::new(&two, 1).entries;
        let after = Current { keymap: ProfileKeymap { base, fn_layer: BTreeMap::new() }, ..cur.clone() };
        assert_eq!(about(&old, &after), (0, vec![], true));
        // A macro of another program is in that place, or the record isn't sure.
        let theirs = KeptOnKeyboard { macros: vec![5], ..Default::default() };
        assert_eq!(about(&old, &Current { kept: theirs, ..cur.clone() }).0, 0);
        let cut = Unsure { macros: true, ..Unsure::default() };
        assert_eq!(about(&old, &Current { unsure: cut, ..cur.clone() }).0, 0);

        // Macros without keys: the keyboard's key that runs one that goes is
        // freed before it goes.
        let macros = Profile { keymap: None, macros: Some(vec![None, Some(a_macro("x"))]), ..old.clone() };
        assert_eq!(about(&macros, &after), (1, vec![ProfilePart::Macros], false));
        let mut kb = FakeKeyboard::default();
        assert_eq!(load_part(&macros, ProfilePart::Macros, &after, &mut kb), Ok(PartLoaded::Written));
        assert_eq!(kb.writes, ["keymap Base 1", "macros 2"]);
        // With both parts, the keys go by the macros it brings.
        let whole = Profile { macros: Some(vec![Some(a_macro("y"))]), ..old.clone() };
        assert_eq!(about(&whole, &cur), (1, vec![ProfilePart::Keymap, ProfilePart::Macros], false));
    }

    #[test]
    fn info_lists_the_parts_to_write() {
        let cur = current();
        let mut store = ProfileStore::open(None);
        let p = store.create("Oyun", all_parts(), &cur, 1.0).unwrap();
        let moved = Current { macros: Vec::new(), screen: None, ..cur.clone() };
        let lib = |id: &str| (id == "00112233aabbccdd").then(|| LibraryItem { name: "Kedi 2".into(), pages: 16 });
        let st = store.state(&moved, &lib);
        let info = &st.profiles[0];
        assert_eq!(info.id, p.id);
        assert!(!info.on_keyboard);
        assert_eq!(info.to_write, vec![ProfilePart::Macros, ProfilePart::Screen]);
        assert_eq!(info.keymap, Some(1));
        assert_eq!(info.macros, Some(2));
        assert_eq!(info.lighting, Some(ProfileLightingInfo::PerKey { keys: 1, brightness: 5 }));
        let screen = info.screen.as_ref().unwrap();
        assert_eq!((screen.name.as_str(), screen.in_library, screen.pages), ("Kedi 2", true, 16));
        assert_eq!(st.current, ProfileCurrent { lighting: true, screen: None, keys_run_macros: false });
        // A picture gone from the library cannot be loaded.
        let st = store.state(&moved, &|_| None);
        assert_eq!(st.profiles[0].to_write, vec![ProfilePart::Macros]);
        assert!(!st.profiles[0].screen.as_ref().unwrap().in_library);
        assert_eq!(st.profiles[0].screen.as_ref().unwrap().name, "Kedi");
    }

    #[derive(Default)]
    struct FakeKeyboard {
        writes: Vec<String>,
        fail: Option<&'static str>,
        /// What `fail` names is taken, and reported otherwise.
        otherwise: bool,
        lighting: Option<ProfileLighting>,
    }

    impl FakeKeyboard {
        fn write(&mut self, what: String) -> Result<(), String> {
            if self.fail.is_some_and(|f| what.starts_with(f)) {
                if self.otherwise {
                    self.writes.push(what);
                    return Err("the effect read back differs from what was written".into());
                }
                return Err("untested keyboard firmware 1.07".into());
            }
            self.writes.push(what);
            Ok(())
        }
    }

    impl Writer for FakeKeyboard {
        fn effect(&mut self, e: EffectSettings) -> Result<(), String> {
            self.write(format!("effect {}", e.mode))
        }
        fn per_key(&mut self, colors: Vec<(u8, [u8; 3])>, brightness: u8) -> Result<(), String> {
            self.write(format!("per-key {} {brightness}", colors.len()))
        }
        fn keymap(&mut self, layer: Layer, entries: Vec<(u8, KeyAction)>) -> Result<(), String> {
            self.write(format!("keymap {layer:?} {}", entries.len()))
        }
        fn macros(&mut self, slots: Vec<Option<StoredMacro>>) -> Result<(), String> {
            self.write(format!("macros {}", slots.len()))
        }
        fn lighting_stored(&mut self, l: &ProfileLighting) -> Result<(), String> {
            self.lighting = Some(l.clone());
            Ok(())
        }
    }

    /// A light the keyboard reports otherwise doesn't keep the keys and macros
    /// of a program's profile away; a busy keyboard does, as before.
    #[test]
    fn a_light_that_reads_back_otherwise_leaves_the_rest_to_load() {
        let mut store = ProfileStore::open(None);
        let parts = ProfileParts { screen: false, ..all_parts() };
        let profile = store.create("Work", parts, &current(), 1.0).unwrap();
        let bare = Current { model_id: current().model_id, ..Current::default() };
        let mut kb = FakeKeyboard { fail: Some("per-key"), otherwise: true, ..FakeKeyboard::default() };
        let e = load_for_program(&profile, || Ok(bare.clone()), &mut kb).unwrap_err();
        assert!(read_otherwise(&e) && e.starts_with("profile part failed (lighting)"), "{e}");
        assert_eq!(kb.writes, ["per-key 1 5", "keymap Fn 1", "macros 3"]);
        let mut kb = FakeKeyboard { fail: Some("per-key"), ..FakeKeyboard::default() };
        let e = load_for_program(&profile, || Ok(bare.clone()), &mut kb).unwrap_err();
        assert!(!read_otherwise(&e) && kb.writes.is_empty(), "{e}");
        // Keys that read back otherwise were dropped, it may be: the macros
        // don't go without them.
        let mut kb = FakeKeyboard { fail: Some("keymap"), otherwise: true, ..FakeKeyboard::default() };
        let e = load_for_program(&profile, || Ok(bare.clone()), &mut kb).unwrap_err();
        assert!(read_otherwise(&e) && !light_read_otherwise(&e), "{e}");
        assert_eq!(kb.writes, ["per-key 1 5", "keymap Fn 1"]);
    }

    /// Profiles made on 1.4.2, which offered colours key by key on lights of
    /// one colour and macros on keyboards without any: the rest of them
    /// still loads, by hand and by a per-app rule, and a rule doesn't fail
    /// (and try again) on every switch.
    #[test]
    fn what_the_keyboard_does_not_have_is_left_out_and_the_rest_loads() {
        let lacks = |id: &str, pid: u16| {
            let m = kb_devices::catalogue().unwrap().iter().find(|m| m.id == id).unwrap();
            let mode = m.modes.iter().find(|q| q.pid == pid).unwrap();
            let has: Vec<Feature> = kb_core::mode_capabilities(m, mode).into_iter().map(Feature::from).collect();
            Lacks::of(&has, &crate::dto::EffectInfo::on(mode))
        };
        // Of the effects every keyboard of the family has; of the makers'
        // extra ones none of these has more than its own.
        let own = |id, pid| {
            let mut l = lacks(id, pid);
            l.no_effects.retain(|e| *e < 20);
            l
        };
        let nothing = Lacks::default();
        let one_color = Lacks { per_key: true, no_effects: vec![6, 8], ..nothing.clone() };
        assert_eq!(own("board-nk87-bl-aa", 0x8016), one_color);
        let sk98 = own("board-ajazz-sk98-aa", 0x800D);
        assert_eq!((sk98.per_key, sk98.no_effects.len(), sk98.effects, sk98.macros), (true, 14, false, false));
        assert_eq!(own("board-ak980-aa-8800", 0x8800), Lacks { macros: true, ..nothing.clone() });
        assert_eq!(own("board-x87pro-aa", 0x80A1), nothing);
        assert!(!lacks("board-ajazz-sk98-aa", 0x800D).no_effects.contains(&26));
        // An effect with another family's number, and on a keyboard that has it.
        let light = |mode| ProfileLighting::Effect {
            mode,
            color: "#ff0000".into(),
            rainbow: false,
            brightness: 3,
            speed: 3,
            direction: 0,
        };
        assert!(sk98.light(&light(64)));
        let spark = Lacks::of(&[Feature::Lighting], &[0, 64, 65]);
        assert!(
            !spark.light(&light(65)) && spark.light(&light(66)) && spark.light(&light(11)) && !spark.light(&light(0))
        );

        // Shinetek's two boards with colours share their numbers; the one
        // with lights of one colour has others.
        let st = Lacks::of(&[Feature::Lighting], &[201, 207]);
        assert!(!st.light(&light(207)) && st.light(&light(210)) && st.light(&light(221)) && st.light(&light(11)));
        assert!(sk98.light(&light(207)) && spark.light(&light(207)) && st.light(&light(65)));

        use PartLoaded::{Absent, Same, Written};
        for (id, pid, how, writes) in [
            ("board-nk87-bl-aa", 0x8016, [Absent, Written, Written], &["keymap Fn 1", "macros 3"][..]),
            ("board-ajazz-sk98-aa", 0x800D, [Absent, Written, Written], &["keymap Fn 1", "macros 3"][..]),
            ("board-ak980-aa-8800", 0x8800, [Written, Written, Absent], &["per-key 1 5", "keymap Fn 1"][..]),
        ] {
            let made = Current { model_id: id.into(), screen: None, ..current() };
            let mut store = ProfileStore::open(None);
            let parts = ProfileParts { screen: false, ..all_parts() };
            let profile = store.create("Work", parts, &made, 1.0).unwrap();
            let effect_now = Some(effect(2, "#ffffff", true, 3));
            let bare = Current {
                model_id: id.into(),
                lighting: effect_now.clone(),
                lacks: lacks(id, pid),
                ..Current::default()
            };
            let left: Vec<ProfilePart> =
                profile.parts().into_iter().zip(how).filter(|(_, h)| *h == Absent).map(|(p, _)| p).collect();
            let info = store.state(&bare, &|_| None).profiles.remove(0);
            assert_eq!((info.absent.as_slice(), info.to_write.len(), info.on_keyboard), (&left[..], 2, false), "{id}");

            // By hand, part by part.
            let mut kb = FakeKeyboard::default();
            let done = profile.parts().into_iter().map(|p| load_part(&profile, p, &bare, &mut kb).unwrap());
            assert_eq!(done.collect::<Vec<_>>(), how, "{id}");
            assert_eq!(kb.writes, writes, "{id}");

            // By a rule: the same writes, no failure, and nothing left for
            // the next switch.
            let mut kb = FakeKeyboard::default();
            assert_eq!(load_for_program(&profile, || Ok(bare.clone()), &mut kb), Ok(2), "{id}");
            assert_eq!(kb.writes, writes, "{id}");
            let after = Current {
                lighting: if bare.lacks.per_key { effect_now } else { made.lighting.clone() },
                keymap: made.keymap.clone(),
                macros: if bare.lacks.macros { Vec::new() } else { made.macros.clone() },
                ..bare.clone()
            };
            let mut kb = FakeKeyboard::default();
            assert_eq!(load_for_program(&profile, || Ok(after.clone()), &mut kb), Ok(0), "{id}");
            assert!(kb.writes.is_empty(), "{id}: {:?}", kb.writes);
            let info = store.state(&after, &|_| None).profiles.remove(0);
            assert!(!info.on_keyboard && info.to_write.is_empty() && info.absent == left, "{id}");
            // An effect the keyboard doesn't have (Colourful, 6) is left out
            // like a design; one it has is loaded.
            let spectrum = Profile { lighting: Some(effect(6, "#ffffff", true, 3)), ..profile.clone() };
            let one_it_has = Profile { lighting: Some(effect(13, "#ffffff", true, 3)), ..profile.clone() };
            let has_6 = !bare.lacks.no_effects.contains(&6);
            // One of the makers' extra effects, of a keyboard with others.
            let windmill = Profile { lighting: Some(effect(23, "#ffffff", true, 3)), ..profile.clone() };
            let not_6 = if has_6 { Written } else { Absent };
            for (p, loaded) in [(&spectrum, not_6), (&one_it_has, Written), (&windmill, Absent)] {
                let mut kb = FakeKeyboard::default();
                assert_eq!(load_part(p, ProfilePart::Lighting, &after, &mut kb), Ok(loaded), "{id}");
                assert_eq!(kb.writes.len(), usize::from(loaded == Written), "{id}");
            }
            // A design alone has nothing to load.
            if bare.lacks.per_key {
                let design = Profile { keymap: None, macros: None, ..profile.clone() };
                assert!(!design.on_keyboard(&after), "{id}");
                assert_eq!(load_part(&design, ProfilePart::Keymap, &after, &mut kb), Ok(Same));
            }
        }
        // The records may hold as much: a new profile doesn't take it, and
        // the built-in one has nothing to clear.
        let old = Current { lacks: lacks("board-nk87-bl-aa", 0x8016), ..current() }.without_lacking();
        assert_eq!((old.lighting.is_none(), old.macros.len()), (true, 3));
        let old = Current { lacks: lacks("board-ak980-aa-8800", 0x8800), ..current() }.without_lacking();
        assert_eq!((old.lighting.is_some(), old.macros.len()), (true, 0));
        assert_eq!(load_part(&default_profile(), ProfilePart::Macros, &old, &mut FakeKeyboard::default()), Ok(Same));

        // A keyboard without the built-in profile's light is never said to have
        // the profile; its keys and macros still go back.
        let its_own = Current { model_id: MODEL.into(), lacks: st, ..Current::default() };
        let d = info(&default_profile(), true, &its_own, &|_| None);
        assert_eq!((d.on_keyboard, d.absent, d.to_write), (false, vec![ProfilePart::Lighting], vec![]));
        let changed =
            Current { keymap: current().keymap, lacks: Lacks { keymap: false, ..its_own.lacks.clone() }, ..its_own };
        let d = info(&default_profile(), true, &changed, &|_| None);
        assert_eq!((d.on_keyboard, d.to_write), (false, vec![ProfilePart::Keymap]));
    }

    #[test]
    fn loading_skips_what_the_keyboard_has() {
        let cur = current();
        let mut kb = FakeKeyboard::default();
        let d = default_profile();
        let run = |kb: &mut FakeKeyboard, c: &Current| {
            d.parts().into_iter().map(|part| load_part(&d, part, c, kb)).collect::<Result<Vec<_>, _>>()
        };
        // Lighting, the Fn layer (the base layer is already factory) and macros.
        assert_eq!(run(&mut kb, &cur).unwrap(), vec![PartLoaded::Written; 3]);
        assert_eq!(kb.writes, ["effect 11", "keymap Fn 0", "macros 0"]);
        assert_eq!(kb.lighting, Some(ProfileLighting::factory()), "the Lighting page's record follows");
        // Once the records say so, nothing is written.
        let after = Current {
            lighting: Some(ProfileLighting::factory()),
            keymap: ProfileKeymap::default(),
            macros: Vec::new(),
            ..cur.clone()
        };
        let mut again = FakeKeyboard::default();
        assert_eq!(run(&mut again, &after).unwrap(), vec![PartLoaded::Same; 3]);
        assert!(again.writes.is_empty());
        assert_eq!(load_part(&d, ProfilePart::Screen, &after, &mut again), Ok(PartLoaded::Same), "not in it");
    }

    #[test]
    fn keys_and_macros_the_keyboard_keeps_are_left_alone() {
        // "AA": key 33 on the Fn layer and macro slot 1 were set in another
        // program (or 33 is one of the keyboard's own functions).
        let kept = KeptOnKeyboard { base: vec![], fn_layer: vec![33], macros: vec![1], ..Default::default() };
        let cur = Current { model_id: MODEL.into(), kept: kept.clone(), ..Current::default() };
        let both = LayerMap::from([(33, KeyAction::key(0x04)), (34, KeyAction::key(0x05))]);
        let profile = Profile {
            keymap: Some(ProfileKeymap { base: BTreeMap::new(), fn_layer: StoredLayer::new(&both, 1).entries }),
            macros: Some(vec![None, Some(a_macro("imza"))]),
            ..default_profile()
        };
        let mut kb = FakeKeyboard::default();
        // Only key 34 is written; the part says some were kept.
        assert_eq!(load_part(&profile, ProfilePart::Keymap, &cur, &mut kb), Ok(PartLoaded::Kept));
        assert_eq!(kb.writes, ["keymap Fn 1"]);
        // Then the records hold 34 and the part counts as on the keyboard.
        let only = LayerMap::from([(34, KeyAction::key(0x05))]);
        let after = Current {
            keymap: ProfileKeymap { base: BTreeMap::new(), fn_layer: StoredLayer::new(&only, 1).entries },
            ..cur.clone()
        };
        assert!(profile.part_matches(ProfilePart::Keymap, &after));
        // The macro would replace the one made elsewhere: nothing written.
        assert_eq!(load_part(&profile, ProfilePart::Macros, &cur, &mut kb), Ok(PartLoaded::Skipped));
        assert_eq!(kb.writes.len(), 1);
        // In a free slot it goes.
        let elsewhere = Profile { macros: Some(vec![Some(a_macro("imza"))]), ..profile.clone() };
        assert_eq!(load_part(&elsewhere, ProfilePart::Macros, &cur, &mut kb), Ok(PartLoaded::Written));
        // The Default profile never names them.
        let d = default_profile();
        assert_eq!(load_part(&d, ProfilePart::Keymap, &cur, &mut kb), Ok(PartLoaded::Same));
    }

    #[test]
    fn keys_142_took_for_set_by_the_user_dont_keep_a_profile_off_the_keyboard() {
        // An AK980 V2 PRO on firmware 1.33: 1.4.2 saved its own Fn shortcuts
        // in the profile (here 60), with one key the user had set.
        let layer = |keys: &LayerMap| StoredLayer::new(keys, 1).entries;
        let own: LayerMap = (4..=63).map(|led| (led, KeyAction::key(led))).collect();
        let mine = LayerMap::from([(70, KeyAction::key(0x04))]);
        let all: LayerMap = own.iter().chain(&mine).map(|(led, a)| (*led, *a)).collect();
        let profile = |fn_layer: &LayerMap| Profile {
            keymap: Some(ProfileKeymap { base: BTreeMap::new(), fn_layer: layer(fn_layer) }),
            ..default_profile()
        };
        let current = |fn_layer: &LayerMap, fn_factory| Current {
            model_id: MODEL.into(),
            keymap: ProfileKeymap { base: BTreeMap::new(), fn_layer: layer(fn_layer) },
            kept: KeptOnKeyboard { fn_factory, ..Default::default() },
            ..Current::default()
        };
        let old = profile(&all);
        assert!(!old.part_matches(ProfilePart::Keymap, &current(&mine, BTreeMap::new())), "what was wrong");
        let cur = current(&mine, layer(&own));
        assert!(old.part_matches(ProfilePart::Keymap, &cur));
        let mut kb = FakeKeyboard::default();
        assert_eq!(load_part(&old, ProfilePart::Keymap, &cur, &mut kb), Ok(PartLoaded::Same));
        assert!(kb.writes.is_empty());
        // Without the user's key, that one alone is written, and nothing is
        // said to have been kept.
        let cur = current(&LayerMap::new(), layer(&own));
        assert_eq!(load_part(&old, ProfilePart::Keymap, &cur, &mut kb), Ok(PartLoaded::Written));
        assert_eq!(kb.writes, ["keymap Fn 1"]);
        // One of its own keys set to something else since goes back.
        let moved = LayerMap::from([(5, KeyAction::key(0x1E)), (70, KeyAction::key(0x04))]);
        let cur = current(&moved, layer(&own));
        assert!(!old.part_matches(ProfilePart::Keymap, &cur));
        // A profile that sets one to something else does so.
        assert!(profile(&moved).part_matches(ProfilePart::Keymap, &cur));
        // On the base layer a key that says the same is the user's.
        let base = Profile {
            keymap: Some(ProfileKeymap { base: layer(&own), fn_layer: BTreeMap::new() }),
            ..default_profile()
        };
        assert!(!base.part_matches(ProfilePart::Keymap, &current(&LayerMap::new(), layer(&own))));
    }

    #[test]
    fn a_key_whose_default_never_comes_back_does_not_keep_a_profile_off_the_keyboard() {
        // "AA": key 40 on the Fn layer has a firmware function as its
        // factory function and holds "a" now (set in AJAZZ's tool).
        let a_on_40 = LayerMap::from([(40, KeyAction::key(0x04))]);
        let cur = Current {
            model_id: MODEL.into(),
            keymap: ProfileKeymap { base: BTreeMap::new(), fn_layer: StoredLayer::new(&a_on_40, 1).entries },
            kept: KeptOnKeyboard { fn_pinned: vec![40], ..Default::default() },
            ..Current::default()
        };
        // The Default profile (factory layout) can't give it back: it is on
        // the keyboard as far as it goes, nothing is written or counted.
        let d = default_profile();
        assert!(d.part_matches(ProfilePart::Keymap, &cur));
        let mut kb = FakeKeyboard::default();
        assert_eq!(load_part(&d, ProfilePart::Keymap, &cur, &mut kb), Ok(PartLoaded::Same));
        assert!(kb.writes.is_empty());
        // A profile with another key writes that one and says 40 was kept.
        let b_on_41 = LayerMap::from([(41, KeyAction::key(0x05))]);
        let other = Profile {
            keymap: Some(ProfileKeymap { base: BTreeMap::new(), fn_layer: StoredLayer::new(&b_on_41, 1).entries }),
            ..default_profile()
        };
        assert!(!other.part_matches(ProfilePart::Keymap, &cur));
        assert_eq!(load_part(&other, ProfilePart::Keymap, &cur, &mut kb), Ok(PartLoaded::Kept));
        assert_eq!(kb.writes, ["keymap Fn 1"]);
        // A profile that names it gives it another action.
        let b_on_40 = LayerMap::from([(40, KeyAction::key(0x05))]);
        let named = Profile {
            keymap: Some(ProfileKeymap { base: BTreeMap::new(), fn_layer: StoredLayer::new(&b_on_40, 1).entries }),
            ..default_profile()
        };
        assert!(!named.part_matches(ProfilePart::Keymap, &cur));
        assert_eq!(load_part(&named, ProfilePart::Keymap, &cur, &mut kb), Ok(PartLoaded::Written));
    }

    #[test]
    fn a_failing_part_is_named() {
        let cur = Current { model_id: MODEL.into(), ..Current::default() };
        let profile = Profile {
            keymap: Some(keymap_with_a_on_fn()),
            lighting: Some(per_key(&[("33", "#00ff00")], 4)),
            screen: Some(ProfileScreen { id: "00112233aabbccdd".into(), name: "Kedi".into() }),
            ..default_profile()
        };
        let mut kb = FakeKeyboard { fail: Some("keymap"), ..FakeKeyboard::default() };
        assert_eq!(load_part(&profile, ProfilePart::Lighting, &cur, &mut kb), Ok(PartLoaded::Written));
        assert_eq!(kb.writes, ["per-key 1 4"]);
        let err = load_part(&profile, ProfilePart::Keymap, &cur, &mut kb).unwrap_err();
        assert_eq!(err, "profile part failed (keymap): untested keyboard firmware 1.07");
        assert_eq!(load_part(&profile, ProfilePart::Screen, &cur, &mut kb).err(), Some(ERR_SCREEN_PART.into()));
        let mine = Profile { model_id: "other-model".into(), ..profile };
        assert_eq!(load_part(&mine, ProfilePart::Lighting, &cur, &mut kb).err(), Some(ERR_OTHER_MODEL.into()));
    }

    #[test]
    fn a_profile_file_reads_back_and_imports() {
        let cur = current();
        let mut store = ProfileStore::open(None);
        let p = store.create("Oyun", all_parts(), &cur, 1.0).unwrap();
        let anim = ScreenAnimation::new(vec![(Frame::filled(rgb565(255, 0, 0)), 50), (Frame::filled(0), 50)]).unwrap();
        let blob = screen::blob_unpadded(&anim);
        let bytes = export(&p, Some((&item("Kedi", ScreenItemKind::Animation), &blob)), "0.1.0", 9.0).unwrap();
        let text = std::str::from_utf8(&bytes).unwrap();
        assert!(text.contains(r#""kind": "keymotion-profile""#) && text.contains(r#""version": 1"#), "{text}");
        let mut bom = b"\xEF\xBB\xBF".to_vec();
        bom.extend_from_slice(&bytes);
        let imported = check_import(parse(&bom).unwrap()).unwrap();
        let (name, kind, back) = imported.picture.expect("the picture travels with it");
        assert_eq!((name.as_str(), kind), ("Kedi", ScreenItemKind::Animation));
        assert_eq!(screen::blob_unpadded(&back), blob);
        assert_eq!(imported.profile.keymap, p.keymap);
        assert_eq!(imported.profile.macros, p.macros);
        assert_eq!(imported.profile.lighting, p.lighting);
        // Added with a free name.
        let added = store.add(imported.profile, 2.0).unwrap();
        assert_eq!(added.name, "Oyun (2)");

        // The factory animation never leaves.
        let bytes = export(&p, Some((&item("AJAZZ", ScreenItemKind::Factory), &blob)), "0.1.0", 9.0).unwrap();
        let imported = check_import(parse(&bytes).unwrap()).unwrap();
        assert!(imported.picture.is_none() && imported.profile.screen.is_none());
    }

    #[test]
    fn a_profile_file_brings_no_actions() {
        let keys = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let profile = Profile {
            id: "p1".into(),
            name: "Oyun".into(),
            created_ms: 1.0,
            updated_ms: 1.0,
            model_id: MODEL.into(),
            lighting: None,
            keymap: Some(ProfileKeymap {
                base: keys(&[("123", "03d00100"), ("33", "03e90000")]),
                fn_layer: keys(&[("122", "03ef0100")]),
            }),
            macros: None,
            screen: None,
        };
        let bytes = export(&profile, None, "1.4.3", 1.0).unwrap();
        let imported = check_import(parse(&bytes).unwrap()).unwrap();
        assert_eq!(imported.action_keys, 2);
        let k = imported.profile.keymap.unwrap();
        assert_eq!(k.base, keys(&[("33", "03e90000")]), "the volume key stays");
        assert!(k.fn_layer.is_empty());
        // One without any says nothing.
        let plain = Profile { keymap: Some(ProfileKeymap::default()), ..profile };
        let bytes = export(&plain, None, "1.4.3", 1.0).unwrap();
        assert_eq!(check_import(parse(&bytes).unwrap()).unwrap().action_keys, 0);
    }

    #[test]
    fn wrong_files_are_refused_each_with_its_reason() {
        assert_eq!(parse(b"not json").err(), Some(ERR_NOT_PROFILE.into()));
        assert_eq!(parse(br#"{"version":1}"#).err(), Some(ERR_NOT_PROFILE.into()));
        assert_eq!(parse(br#"{"kind":"kb-backup","version":1}"#).err(), Some(ERR_BACKUP_FILE.into()));
        assert_eq!(parse(br#"{"kind":"keymotion-profile","version":2,"profile":7}"#).err(), Some(ERR_NEWER.into()));
        assert_eq!(parse(br#"{"kind":"keymotion-profile","profile":{}}"#).err(), Some(ERR_DAMAGED.into()));
        assert_eq!(parse(br#"{"kind":"keymotion-profile","version":1,"profile":"x"}"#).err(), Some(ERR_DAMAGED.into()));
        assert_eq!(parse(&vec![b' '; MAX_FILE_BYTES + 1]).err(), Some(ERR_TOO_LARGE.into()));

        let file = |profile: &str| {
            let text = format!(r#"{{"kind":"keymotion-profile","version":1,"profile":{profile}}}"#);
            parse(text.as_bytes()).and_then(check_import).map(|i| i.profile)
        };
        let ok = file(
            r##"{"name":"Ofis","modelId":"ajazz-ak980-pro","lighting":{"kind":"effect","mode":1,"color":"#FFFFFF","rainbow":false,"brightness":2,"speed":3,"direction":0}}"##,
        );
        assert_eq!(ok.unwrap().lighting, Some(effect(1, "#ffffff", false, 2)));
        let err = |p: &str| file(p).err();
        assert_eq!(err(r#"{"name":"X","modelId":"another-keyboard","macros":[]}"#), Some(ERR_OTHER_MODEL.into()));
        assert_eq!(err(r#"{"name":"X","modelId":"ajazz-ak980-pro"}"#), Some(ERR_DAMAGED.into()), "nothing in it");
        assert_eq!(err(r#"{"name":"  ","modelId":"ajazz-ak980-pro","macros":[]}"#), Some(ERR_DAMAGED.into()));
        assert_eq!(
            err(
                r##"{"name":"X","modelId":"ajazz-ak980-pro","lighting":{"kind":"effect","mode":150,"color":"#ffffff","rainbow":false,"brightness":2,"speed":3,"direction":0}}"##
            ),
            Some(ERR_DAMAGED.into()),
            "unknown effect"
        );
        assert_eq!(
            err(
                r##"{"name":"X","modelId":"ajazz-ak980-pro","lighting":{"kind":"per-key","colors":{"200":"#ffffff"},"brightness":2}}"##
            ),
            Some(ERR_DAMAGED.into()),
            "no such LED"
        );
        assert_eq!(
            err(r#"{"name":"X","modelId":"ajazz-ak980-pro","keymap":{"base":{"33":"zz"}}}"#),
            Some(ERR_DAMAGED.into())
        );
        assert_eq!(
            err(r#"{"name":"X","modelId":"ajazz-ak980-pro","screen":{"name":"K","kind":"image","data":"AAAA"}}"#),
            Some(ERR_DAMAGED.into()),
            "a broken picture"
        );
        // A on the A key (LED 56) is the default on the base layer; A on
        // Num / (LED 33) is a change.
        let km = file(
            r#"{"name":"X","modelId":"ajazz-ak980-pro","keymap":{"base":{"56":"02000400","33":"02000400"},"fn":{"033":"02000400"}}}"#,
        )
        .unwrap()
        .keymap
        .unwrap();
        assert_eq!(km.base.keys().collect::<Vec<_>>(), ["33"], "canonical, as the record keeps it");
        assert_eq!(km.fn_layer.keys().collect::<Vec<_>>(), ["33"], "plain LED numbers");
        assert_eq!(
            err(r#"{"name":"X","modelId":"ajazz-ak980-pro","keymap":{"base":{"250":"02000400"}}}"#),
            Some(ERR_DAMAGED.into())
        );
    }

    /// A keyboard's own effect goes from the Lighting page's record into a
    /// profile, comes back from the disk, and is loaded again; what its
    /// keyboard wouldn't take is no light at all.
    #[test]
    fn a_keyboards_own_effect_is_a_light_like_any_other() {
        // (effect, a colour it takes)
        for (mode, color) in [(201, "#ff00ff"), (207, "#ffffff"), (210, "#00ff00"), (223, "#ffffff"), (64, "#12ab34")] {
            let rainbow = mode == 223;
            let record = serde_json::json!({ "appliedEffect": {
                "mode": mode, "color": color, "rainbow": rainbow, "brightness": 4, "speed": 3, "direction": 0,
            } });
            let own = ProfileLighting::from_record(record.as_object().unwrap());
            assert_eq!(own, Some(effect(mode, color, rainbow, 4)), "{mode}");
            let now = Current { lighting: own.clone(), ..current() };

            let dir = temp_dir(&format!("own-effect-{mode}"));
            let light = ProfileParts { lighting: true, ..ProfileParts::default() };
            let mut store = ProfileStore::open(Some(&dir));
            let made = store.create("Own", light, &now, 1.0).unwrap();
            assert_eq!(made.lighting, own, "{mode}");
            store.update(&made.id, &now, 2.0).unwrap();
            let again = ProfileStore::open(Some(&dir));
            let read = again.get(&made.id).unwrap();
            assert!(read.lighting == own && read.on_keyboard(&now), "{mode}");
            // Its keyboard has it, another doesn't.
            let has = [Feature::Lighting];
            assert!(!Lacks::of(&has, &[0, mode]).light(own.as_ref().unwrap()), "{mode}");
            assert!(Lacks::of(&has, &[0, 1, 11]).light(own.as_ref().unwrap()), "{mode}");
        }
        for (mode, color, brightness) in
            [(201, "#ff8a3d", 4), (201, "#ff0000", 6), (222, "#ffffff", 4), (221, "#ff8a3d", 9), (64, "#12ab34", 6)]
        {
            assert_eq!(effect(mode, color, false, brightness).checked(), None, "{mode} {color} {brightness}");
        }
        // The steady one has no speed to differ in, and its rainbow no colour.
        let slow = |speed, color: &str| ProfileLighting::Effect {
            mode: 207,
            color: color.into(),
            rainbow: true,
            brightness: 3,
            speed,
            direction: 0,
        };
        assert!(slow(1, "#ffffff").same(&slow(5, "#ff0000")));
        assert!(!effect(201, "#ff0000", false, 3).same(&effect(201, "#0000ff", false, 3)));
    }

    /// The makers' extra effects are a light like any other, and written so
    /// that 1.4.2, which doesn't know them, passes over that light and not
    /// over the whole backup.
    #[test]
    fn an_extra_effect_is_kept_like_any_other_light() {
        let tide = effect(26, "#ff8a3d", false, 4);
        assert_eq!(tide.clone().checked(), Some(tide.clone()));
        for no in [20, 21, 22, 34, 128, 200, 222, 241, 254] {
            assert_eq!(effect(no, "#ff8a3d", false, 4).checked(), None, "{no}");
        }
        let record = serde_json::json!({ "appliedEffect": {
            "mode": 26, "color": "#FF8A3D", "rainbow": false, "brightness": 4, "speed": 3, "direction": 0,
        } });
        assert_eq!(ProfileLighting::from_record(record.as_object().unwrap()), Some(tide.clone()));

        let dir = temp_dir("extra-effect");
        let light = ProfileParts { lighting: true, ..ProfileParts::default() };
        let now = Current { lighting: Some(tide.clone()), ..current() };
        let mut store = ProfileStore::open(Some(&dir));
        let all = store.create("All", all_parts(), &current(), 1.0).unwrap();
        let only = store.create("Only", light, &now, 2.0).unwrap();
        store.create("Last", light, &current(), 3.0).unwrap();
        store.update(&all.id, &now, 4.0).unwrap();
        assert_eq!(store.get(&all.id).unwrap().lighting, Some(tide.clone()), "updated to it");
        assert_eq!(ProfileStore::open(Some(&dir)).profiles(), store.profiles(), "in their order");

        // What 1.4.2 finds: no light in the one, and not the one that would
        // be empty for it.
        let file: Value = serde_json::from_str(&fs::read_to_string(dir.join(FILE)).unwrap()).unwrap();
        let listed = file["profiles"].as_array().unwrap();
        assert_eq!(listed.iter().map(|p| p["name"].as_str().unwrap()).collect::<Vec<_>>(), ["All", "Last"]);
        assert!(listed[0].get("lighting").is_none() && listed[0]["keymap"].is_object());
        assert_eq!(listed[0]["moreLighting"]["mode"], 26);
        assert_eq!(listed[1]["lighting"]["kind"], "per-key");
        let apart = &file["moreProfiles"][0];
        assert_eq!(apart[0], 1);
        assert_eq!(apart[1]["name"], "Only");

        // A backup and a file of one profile bring it back.
        let b = crate::backup::ProfilesBackup { profiles: store.profiles().to_vec() };
        let back: crate::backup::ProfilesBackup = serde_json::from_value(serde_json::to_value(&b).unwrap()).unwrap();
        assert_eq!(back, b);
        let lights: Vec<_> = check_backup(back.profiles).unwrap().into_iter().map(|p| (p.name, p.lighting)).collect();
        assert_eq!(lights[..2], [("All".into(), Some(tide.clone())), ("Only".into(), Some(tide.clone()))]);
        let bytes = export(&only, None, "1.4.3", 5.0).unwrap();
        assert_eq!(check_import(parse(&bytes).unwrap()).unwrap().profile.lighting, Some(tide));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn backup_profiles_merge_by_id() {
        let cur = current();
        let mut store = ProfileStore::open(None);
        let a = store.create("Oyun", all_parts(), &cur, 1.0).unwrap();
        let b = store.create("Ofis", ProfileParts { lighting: true, ..ProfileParts::default() }, &cur, 2.0).unwrap();
        let mut from_backup = store.profiles().to_vec();
        from_backup[1].lighting = Some(effect(7, "#ffffff", false, 1));
        let other = Profile { id: "p999".into(), name: "Oyun".into(), ..a.clone() };
        from_backup.push(other);
        let mut local = ProfileStore::open(None);
        local.create("Gece", ProfileParts { keymap: true, ..ProfileParts::default() }, &cur, 3.0).unwrap();
        local.merge(store.profiles().to_vec(), 4.0).unwrap();
        assert_eq!(local.profiles().len(), 3);
        assert_eq!(local.merge(check_backup(from_backup).unwrap(), 5.0).unwrap(), 0);
        let names: Vec<&str> = local.profiles().iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Gece", "Oyun", "Ofis", "Oyun (2)"]);
        assert_eq!(local.get(&b.id).unwrap().lighting, Some(effect(7, "#ffffff", false, 1)), "same id replaced");
        // Unknown models are left out; a damaged one refuses the backup.
        let alien = Profile { model_id: "another-keyboard".into(), ..a.clone() };
        assert!(check_backup(vec![alien]).unwrap().is_empty());
        let broken = Profile { lighting: Some(per_key(&[("33", "red")], 5)), ..a };
        assert_eq!(check_backup(vec![broken]).err(), Some(crate::backup::ERR_DAMAGED.into()));
    }
}
