//! A model's keys in the "AA" family's index space.
//!
//! The app names keys by their LED number (`KeySpec::led`, the "04 xx"
//! index); the "AA" keymap slots and per-key entries use another numbering
//! (`KeySpec::aa`), which is not the LED number shifted. The driver
//! translates every request through an [`AaLayout`].

use super::snapshot::Section;
use kb_devices::{Capability, ModeSpec, Model, PerKeyReads};
use kb_protocol::aa::effect::{is_known_mode, is_valid_mode, MAX_LEVEL, MIN_LEVEL, PER_KEY_MODES, TOP_LEVEL};
use kb_protocol::aa::keymap;
use kb_protocol::sonix::keymap::FN_USAGE;
use kb_protocol::sonix::screen::Panel;

/// Keymap slots of the knob (volume up, volume down, mute in the web hub's
/// key table). Kept as read on every model: AJAZZ's WebHID driver offers no
/// knob remapping for the AK980 PRO, nor for the AK980 V2 PRO on 0x8802
/// (its settings for 0x8803 do, and these slots stay as read there too).
pub const KNOB_SLOTS: [u8; 3] = [13, 14, 15];

/// Highest "AA" index (128 slots).
const SLOTS: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LayoutError {
    #[error("{model} has no key layout")]
    NoGeometry { model: String },
    #[error("{model}: key {key} has no \"AA\" index")]
    MissingIndex { model: String, key: String },
    #[error("{model}: \"AA\" index {aa} is used twice or out of range")]
    BadIndex { model: String, aa: u8 },
    #[error("{model}: LED {led} is used twice")]
    DuplicateLed { model: String, led: u8 },
}

/// One key: its LED number and its "AA" index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayoutKey {
    pub led: u8,
    pub aa: u8,
}

/// LED ↔ "AA" index for one model, in the model file's key order.
#[derive(Debug, Clone)]
pub struct AaLayout {
    model: String,
    keys: Vec<LayoutKey>,
    led_to_aa: [Option<u8>; 256],
    aa_to_led: [Option<u8>; SLOTS],
    fn_slot: Option<u8>,
    indicators: Vec<LayoutKey>,
    factory_base: Vec<u8>,
    /// Sections the keyboard may leave unanswered ([`Self::may_lack`]).
    may_lack: Vec<Section>,
    /// By USB id ([`Self::lights`]).
    lights: Vec<(u16, u16, Lights)>,
    /// USB ids whose own options may be changed ([`Self::options`]).
    options: Vec<(u16, u16)>,
    /// [`Self::magnetic`].
    magnetic: bool,
    screen: Option<Panel>,
}

/// What a keyboard's lights have, as its maker's driver tells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lights {
    /// The highest brightness and speed to write.
    pub top: u8,
    /// One colour: none of the app's is ever sent.
    pub one_color: bool,
    /// It keeps colours key by key.
    pub per_key: bool,
    /// Effects of the family it doesn't have.
    pub no_effects: Vec<u8>,
    /// Effects past the family's own that it has.
    pub more_effects: Vec<u8>,
    /// These are its maker's own words (`ModeSpec::effects_known`): an effect
    /// that isn't in them is none of this keyboard's.
    pub effects_known: bool,
    /// What it reports while it shows colours key by key, where that isn't 0
    /// (`ModeSpec::per_key_reads`).
    pub per_key_reads: Option<PerKeyReads>,
}

impl Default for Lights {
    fn default() -> Self {
        Self {
            top: MAX_LEVEL,
            one_color: false,
            per_key: true,
            no_effects: Vec::new(),
            more_effects: Vec::new(),
            effects_known: false,
            per_key_reads: None,
        }
    }
}

impl Lights {
    fn of(m: &ModeSpec) -> Self {
        Self {
            top: m.level_max.unwrap_or(MAX_LEVEL).clamp(MIN_LEVEL, TOP_LEVEL),
            one_color: m.one_color,
            per_key: m.capabilities.contains(&Capability::PerKeyRgb),
            no_effects: m.no_effects.clone(),
            more_effects: m.more_effects.clone(),
            effects_known: m.effects_known,
            per_key_reads: m.per_key_reads,
        }
    }

    /// Whether the app may offer effect mode `mode`: what [`Self::has`] says
    /// of the family's own, and of the extra ones only those its maker lists.
    pub fn offers(&self, mode: u8) -> bool {
        self.has(mode) && (is_valid_mode(mode) || self.more_effects.contains(&mode))
    }

    /// Whether effect mode `mode` may be sent, from a backup too: a number
    /// that is no effect of this keyboard, as far as its maker says, is not.
    pub fn has(&self, mode: u8) -> bool {
        let known = match self.effects_known {
            true => is_valid_mode(mode) || self.more_effects.contains(&mode),
            false => is_known_mode(mode),
        };
        known && !self.no_effects.contains(&mode) && (self.per_key || !PER_KEY_MODES.contains(&mode))
    }

    /// Whether `mode`, read from the keyboard or a backup of it, says that
    /// the light is off although it isn't 0: a number its maker doesn't list
    /// for it. Two are left out: 254, which four keyboards have and the list
    /// doesn't say which, and 255, a picture of the makers' web driver.
    pub fn is_off(&self, mode: u8) -> bool {
        self.effects_known && !is_valid_mode(mode) && mode < 254 && !self.more_effects.contains(&mode)
    }
}

impl AaLayout {
    /// Build the layout; fails unless every key has a unique `aa` below 128.
    pub fn from_model(model: &Model) -> Result<Self, LayoutError> {
        let g = model.geometry.as_ref().ok_or_else(|| LayoutError::NoGeometry { model: model.id.clone() })?;
        let mut led_to_aa = [None; 256];
        let mut aa_to_led = [None; SLOTS];
        let mut keys = Vec::with_capacity(g.keys.len());
        let mut fn_slot = None;
        let mut factory_base = vec![0u8; keymap::LEN];
        for k in &g.keys {
            let aa = k.aa.ok_or_else(|| LayoutError::MissingIndex { model: model.id.clone(), key: k.id.clone() })?;
            if usize::from(aa) >= SLOTS || aa_to_led[usize::from(aa)].is_some() {
                return Err(LayoutError::BadIndex { model: model.id.clone(), aa });
            }
            if led_to_aa[usize::from(k.led)].is_some() {
                return Err(LayoutError::DuplicateLed { model: model.id.clone(), led: k.led });
            }
            led_to_aa[usize::from(k.led)] = Some(aa);
            aa_to_led[usize::from(aa)] = Some(k.led);
            if k.hid == FN_USAGE {
                fn_slot = Some(aa);
            }
            keymap::set_entry(&mut factory_base, aa, [keymap::page::KEYBOARD, 0, k.hid, 0]);
            keys.push(LayoutKey { led: k.led, aa });
        }
        let indicators = model
            .indicators
            .iter()
            .filter_map(|i| Some(LayoutKey { led: i.led, aa: i.aa.or(led_to_aa[usize::from(i.led)])? }))
            .collect();
        // A model with its own file was read on a real keyboard, section by
        // section: one it leaves unanswered is a failed read. The makers'
        // list says nothing about the Fn layer's commands (an Epomaker HE80
        // is described with one and never answers `1C`), and it does say
        // which keyboards have no lights or macros.
        let offers = |c: Capability| model.modes.iter().all(|m| m.capabilities.contains(&c));
        let may_lack = match model.listed() || model.by_choice {
            false => Vec::new(),
            true => Section::ALL
                .into_iter()
                .filter(|s| match s {
                    Section::FnLayer => true,
                    Section::Lights => !offers(Capability::Lighting),
                    Section::Macros => !offers(Capability::Macros),
                })
                .collect(),
        };
        // Of its "AA" modes: the AK980 PRO has an "04 xx" one on the same id.
        let aa = model.modes.iter().filter(|m| model.protocol_of(m).facts().keys_read_back);
        let lights = aa.map(|m| (m.vid, m.pid, Lights::of(m))).collect();
        let options = match model.magnetic {
            true => Vec::new(),
            // Of its "AA" modes: the AK980 PRO has an "04 xx" one on an id
            // this family is known on too.
            false => {
                let own = |m: &&kb_devices::ModeSpec| model.protocol_of(m).facts().reports_settings;
                model.modes.iter().filter(own).filter(|m| m.settings.is_some()).map(|m| (m.vid, m.pid)).collect()
            }
        };
        let screen = model.screen.as_ref().and_then(|s| Panel::new(s.width, s.height));
        Ok(Self {
            model: model.id.clone(),
            keys,
            led_to_aa,
            aa_to_led,
            fn_slot,
            indicators,
            factory_base,
            may_lack,
            lights,
            options,
            magnetic: model.magnetic,
            screen,
        })
    }

    /// Whether the model has magnetic switches by its maker's list, and so may
    /// say what they are set to (`17`).
    pub fn magnetic(&self) -> bool {
        self.magnetic
    }

    /// Whether the sleep time and key response time of the model's keyboard
    /// with these USB ids may be changed: its maker's driver offers them,
    /// and its switches are not magnetic (the same block says there how its
    /// keys feel).
    pub fn options(&self, vid: u16, pid: u16) -> bool {
        self.options.contains(&(vid, pid))
    }

    /// The size of the model's screen, as its maker describes it. The
    /// keyboard may say that it stands the other way round
    /// ([`kb_protocol::aa::screen::PictureFormat`]).
    pub fn screen(&self) -> Option<Panel> {
        self.screen
    }

    /// What the lights of the model's keyboard with these USB ids have; the
    /// family's for ids the model doesn't name.
    pub fn lights(&self, vid: u16, pid: u16) -> Lights {
        self.lights.iter().find(|l| (l.0, l.1) == (vid, pid)).map(|l| l.2.clone()).unwrap_or_default()
    }

    /// Whether a keyboard of this model may leave `section` unanswered and
    /// still be the keyboard the driver knows.
    pub fn may_lack(&self, section: Section) -> bool {
        self.may_lack.contains(&section)
    }

    /// The model file's id.
    pub fn model(&self) -> &str {
        &self.model
    }

    /// The keys in the model file's order.
    pub fn keys(&self) -> &[LayoutKey] {
        &self.keys
    }

    /// The "AA" index of the key with LED `led`.
    pub fn aa(&self, led: u8) -> Option<u8> {
        self.led_to_aa[usize::from(led)]
    }

    /// The LED of the key with "AA" index `aa`.
    pub fn led(&self, aa: u8) -> Option<u8> {
        self.aa_to_led.get(usize::from(aa)).copied().flatten()
    }

    /// The Fn key's slot (never reassigned).
    pub fn fn_slot(&self) -> Option<u8> {
        self.fn_slot
    }

    /// Firmware status lights (Num Lock, Fn) with both indices.
    pub fn indicators(&self) -> &[LayoutKey] {
        &self.indicators
    }

    /// Slots a write never changes: the Fn key and the knob.
    pub fn is_protected(&self, aa: u8) -> bool {
        Some(aa) == self.fn_slot || KNOB_SLOTS.contains(&aa)
    }

    /// The base layer as the factory sets it, as far as the model file
    /// tells: each key sends its own usage (`02 00 hid 00`); other slots 0.
    /// A slot written `00 00 00 00` reads back like this (MK87, measured).
    pub fn factory_base(&self) -> &[u8] {
        &self.factory_base
    }

    /// The "AA" indices in layout order (the real-time frame's order).
    pub fn order(&self) -> Vec<u8> {
        self.keys.iter().map(|k| k.aa).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn ak980() -> &'static Model {
        kb_devices::catalogue().unwrap().iter().find(|m| m.id == "ajazz-ak980-pro").unwrap()
    }

    #[test]
    fn the_ak980_pro_translates() {
        let l = AaLayout::from_model(ak980()).unwrap();
        assert_eq!(l.keys().len(), 97);
        // Esc 1→0, W 39→34, Enter 85→76, Fn 96→85 (protocol notes Ek A).
        assert_eq!((l.aa(1), l.aa(39), l.aa(85), l.aa(96)), (Some(0), Some(34), Some(76), Some(85)));
        assert_eq!((l.led(0), l.led(76), l.led(85)), (Some(1), Some(85), Some(96)));
        assert_eq!(l.led(13), None, "a knob slot is no key");
        assert_eq!(l.aa(0), None);
        assert_eq!(l.fn_slot(), Some(85));
        assert!(l.is_protected(85) && l.is_protected(13) && l.is_protected(15));
        assert!(!l.is_protected(76));
        assert_eq!(l.indicators(), [LayoutKey { led: 32, aa: 29 }, LayoutKey { led: 96, aa: 85 }]);
        assert_eq!(l.order()[0], 0, "Esc first, as in the model file");
        assert_eq!(keymap::entry(l.factory_base(), 76), [2, 0, 0x28, 0], "Enter");
        assert_eq!(keymap::entry(l.factory_base(), 13), [0; 4], "the knob is not in the model file");
    }

    #[test]
    fn every_key_needs_a_unique_index() {
        let mut m = ak980().clone();
        Arc::make_mut(m.geometry.as_mut().unwrap()).keys[3].aa = None;
        assert!(matches!(AaLayout::from_model(&m), Err(LayoutError::MissingIndex { .. })));
        let mut m = ak980().clone();
        let g = Arc::make_mut(m.geometry.as_mut().unwrap());
        g.keys[3].aa = g.keys[4].aa;
        assert!(matches!(AaLayout::from_model(&m), Err(LayoutError::BadIndex { .. })));
        let mut m = ak980().clone();
        Arc::make_mut(m.geometry.as_mut().unwrap()).keys[3].aa = Some(128);
        assert!(matches!(AaLayout::from_model(&m), Err(LayoutError::BadIndex { aa: 128, .. })));
        let mut m = ak980().clone();
        m.geometry = None;
        assert!(matches!(AaLayout::from_model(&m), Err(LayoutError::NoGeometry { .. })));
    }

    #[test]
    fn the_v2_pro_translates_like_the_ak980_pro_and_keeps_the_knob_slots() {
        let v2 = kb_devices::catalogue().unwrap().iter().find(|m| m.id == "ajazz-ak980-v2-pro").unwrap();
        assert!(!v2.has_knob);
        let (l, ak980) = (AaLayout::from_model(v2).unwrap(), AaLayout::from_model(ak980()).unwrap());
        assert_eq!(l.model(), "ajazz-ak980-v2-pro");
        assert_eq!((l.keys(), l.fn_slot(), l.indicators()), (ak980.keys(), ak980.fn_slot(), ak980.indicators()));
        assert_eq!(l.factory_base(), ak980.factory_base());
        // No knob drawn, but slots 13–15 stay as read all the same (0x8803
        // has knob keys there).
        assert!(KNOB_SLOTS.iter().all(|&s| l.is_protected(s) && l.led(s).is_none()));
    }
}
