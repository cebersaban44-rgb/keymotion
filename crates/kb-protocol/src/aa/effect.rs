//! The lighting effect (§4.3): `13` read, `23` write, 16 bytes.
//!
//! `MODE R G B FF 00 00 00 COLORMODE BRIGHTNESS SPEED DIRECTION 00 00 AA 55`.
//! Mode numbers are the "04 xx" family's (0 off, 1 static … 19 shuttle,
//! 128 per-key), plus 20 and 21 (which also show the per-key table).
//! Brightness and speed are 1–5 here (0–5 in the "04 xx" family): the app's
//! levels go through one table, [`LEVELS`]. The makers' drivers write up to
//! 6 on about a third of the keyboards and up to 4 on one; there the app's
//! 5, its highest, is the keyboard's highest ([`AaEffect::with_top`]).
//! Nothing below 1 or above the keyboard's own highest is ever written.
//!
//! A read does not give back what was written (protocol notes §F.6): it
//! reports the effect the keyboard runs, through a map that turns modes 0,
//! 20, 21 and 128 all into 0 ([`READS_AS_OFF`]), and a custom colour (any
//! colour an effect write sets) as `FF FF FF` with colour mode 1
//! ([`READBACK_QUIRK`]). So a read-back confirms levels and direction, and
//! the mode only up to that ambiguity ([`AaEffect::matches_readback`]); the
//! colour never.
//!
//! On some keyboards the number reported for a light that is off is one past
//! the family's own ([`EXTRA_MODES`]): an Epomaker HE80 (firmware 1.16) says
//! 25, which is an effect on the keyboards its maker lists it for. The
//! makers' web driver goes by that list alone (read on 2027-01-01): a light
//! is on in modes 20, 21 and 128 and in those it lists for the keyboard, and
//! off in any other. Which of them a keyboard has is the model's to say
//! (kb-core `Lights::is_off`).

use super::{range, CodecError};
use crate::sonix::{self, caps, Effect, EffectSettings, Rgb};

/// Bytes in the effect block.
pub const LEN: usize = 16;
/// Per-key mode: the per-key table is shown.
pub const MODE_PER_KEY: u8 = 128;
/// Modes that show the per-key table (20 and 21 fall through to the same
/// renderer as 128 on firmware 769).
pub const PER_KEY_MODES: [u8; 3] = [20, 21, MODE_PER_KEY];
/// Modes a read reports as 0: off and the three per-key modes. A read of 0
/// is one of them; which one, the keyboard does not tell.
pub const READS_AS_OFF: [u8; 4] = [0, 20, 21, MODE_PER_KEY];
/// Mode numbers past the family's own. The makers list 23 to 33 for some
/// keyboards ([`MORE_EFFECTS`]) and 22 for none.
pub const EXTRA_MODES: std::ops::RangeInclusive<u8> = 22..=33;
/// Byte 4, as both AJAZZ tools write it.
pub const DRIVER_SETTING: u8 = 0xFF;
/// Bytes 14–15, as AJAZZ's WebHID driver writes them for this keyboard.
pub const TAIL: [u8; 2] = [0xAA, 0x55];
/// Lowest and highest brightness and speed level a keyboard takes, unless
/// its maker's driver says otherwise.
pub const MIN_LEVEL: u8 = 1;
pub const MAX_LEVEL: u8 = 5;
/// The highest level of any keyboard of the family.
pub const TOP_LEVEL: u8 = 6;
/// Highest direction code.
pub const MAX_DIRECTION: u8 = 3;
/// The app's level (0–5, the "04 xx" range) → the keyboard's (1–5). Level
/// 0 has no counterpart and becomes 1. What 1 looks like is the keyboard's
/// own: on an Epomaker HE80 it is no light at all (its owner, firmware 1.16).
pub const LEVELS: [u8; 6] = [1, 1, 2, 3, 4, 5];

/// Effects the makers' web drivers add on some keyboards of the family
/// (`lightingConfig.customEffect`; about one listed keyboard in five has 23
/// to 25, the AJAZZ SK98 has 26 to 33), with the controls those drivers show.
/// Nobody has seen one with Keymotion: how a direction moves them is not
/// known, so none has a [`sonix::Motion`]. A keyboard without one
/// ignores its mode (firmware 769's code). 254 asks for a second
/// colour and is not here.
pub const MORE_EFFECTS: [Effect; 11] = [
    Effect { id: 23, name: "Rainbow windmill", caps: 0x07, motion: None },
    Effect { id: 24, name: "Colourful gathering", caps: 0x33, motion: None },
    Effect { id: 25, name: "Neon shadows", caps: 0x37, motion: None },
    Effect { id: 26, name: "Tide", caps: 0x33, motion: None },
    Effect { id: 27, name: "Silicon breath", caps: 0x33, motion: None },
    Effect { id: 28, name: "Gradient", caps: 0x31, motion: None },
    // Its driver offers no rainbow for it.
    Effect { id: 29, name: "One-colour breath", caps: 0x13, motion: None },
    Effect { id: 30, name: "Moving static", caps: 0x31, motion: None },
    Effect { id: 31, name: "Colours across 1", caps: 0x33, motion: None },
    Effect { id: 32, name: "RGB breath", caps: 0x33, motion: None },
    Effect { id: 33, name: "Colours across 2", caps: 0x33, motion: None },
];

/// The effect `id` of the family, the makers' extra ones among them.
pub fn info(id: u8) -> Option<Effect> {
    sonix::effect(id).or_else(|| MORE_EFFECTS.iter().copied().find(|e| e.id == id))
}

/// Whether `m` is one of the effects the app offers on every keyboard of the
/// family that doesn't lack it.
pub fn is_valid_mode(m: u8) -> bool {
    m <= 21 || m == MODE_PER_KEY
}

/// Whether a keyboard of the family can report effect mode `m`: the app's,
/// and those the maker's web driver adds on some of its keyboards (22-25,
/// 26-33 and 254, `lightingConfig.customEffect`; about one listed keyboard
/// in five has some). The app offers [`MORE_EFFECTS`] where the maker does; a
/// keyboard reporting one is the keyboard this driver knows, and a backup
/// taken then puts the same mode back, or off where its maker doesn't list it.
pub fn is_known_mode(m: u8) -> bool {
    is_valid_mode(m) || EXTRA_MODES.contains(&m) || m == 254
}

/// Whether a read that reports mode `read` can follow a write of mode
/// `written`: the same mode, or 0 for any mode in [`READS_AS_OFF`]. The
/// AK980 V2 PRO's firmware 1.33 reports the per-key modes as 20, one of them
/// (an owner's report, December 2026: every per-key save took, and read back
/// as 20).
pub fn mode_reads_as(written: u8, read: u8) -> bool {
    written == read
        || (read == 0 && READS_AS_OFF.contains(&written))
        || (read == PER_KEY_MODES[0] && PER_KEY_MODES.contains(&written))
}

/// Whether the effect colour shows in mode `m` (not off, not a per-key
/// mode): only then does a write need it.
pub fn shows_color(m: u8) -> bool {
    !READS_AS_OFF.contains(&m)
}

/// The keyboard's level for an app level (0–5).
pub fn level(app: u8) -> Result<u8, CodecError> {
    LEVELS.get(usize::from(app)).copied().ok_or(CodecError::Range {
        field: "level",
        value: u32::from(app),
        min: 0,
        max: 5,
    })
}

/// What a read shows while the effect colour is a custom one, which every
/// effect write (by any program, in any session) makes it: white and
/// colour mode 1, whatever the keyboard shows. Only a colour picked with
/// the keyboard's own Fn keys (one of its palette) reads back as itself.
pub const READBACK_QUIRK: EffectColor = EffectColor { color: [0xFF, 0xFF, 0xFF], color_mode: 1 };

/// The colour part of an effect: the colour and the colour mode (1 =
/// rainbow, 0 = one colour). A read-back cannot always tell it
/// ([`READBACK_QUIRK`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectColor {
    pub color: Rgb,
    pub color_mode: u8,
}

impl EffectColor {
    /// The app's colour and rainbow flag.
    pub fn from_settings(s: &EffectSettings) -> Self {
        Self { color: s.color, color_mode: u8::from(s.rainbow) }
    }
}

/// The effect block's fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AaEffect {
    pub mode: u8,
    pub color: Rgb,
    /// 1 = rainbow, 0 = one colour (always 0 in per-key mode).
    pub color_mode: u8,
    /// 1–5, on some keyboards up to 4 or 6.
    pub brightness: u8,
    /// As `brightness`.
    pub speed: u8,
    /// 0–3, written as given.
    pub direction: u8,
}

/// A part of an effect a read tells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Mode,
    Brightness,
    Speed,
    Direction,
}

/// What an effect was written with, and what was read after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Difference {
    pub part: Part,
    pub wrote: u8,
    pub read: u8,
}

impl std::fmt::Display for Difference {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?} {} reads as {}", self.part, self.wrote, self.read)
    }
}

impl AaEffect {
    /// The app's effect, with its levels mapped through [`LEVELS`].
    pub fn from_settings(s: &EffectSettings) -> Result<Self, CodecError> {
        if !is_valid_mode(s.mode) && info(s.mode).is_none() {
            return Err(CodecError::Mode(s.mode));
        }
        range("direction", u32::from(s.direction), 0, u32::from(MAX_DIRECTION))?;
        let e = Self {
            mode: s.mode,
            color: s.color,
            color_mode: u8::from(s.rainbow && s.mode != MODE_PER_KEY),
            brightness: level(s.brightness)?,
            speed: level(s.speed)?,
            direction: s.direction,
        };
        e.validate()?;
        Ok(e)
    }

    /// The effect as the app describes it. Levels above 5 read as 5.
    pub fn to_settings(&self) -> EffectSettings {
        EffectSettings {
            mode: self.mode,
            color: self.color,
            rainbow: self.color_mode == 1,
            brightness: self.brightness.min(MAX_LEVEL),
            speed: self.speed.min(MAX_LEVEL),
            direction: self.direction,
        }
    }

    /// This effect, on the app's scale ([`Self::from_settings`]), for a
    /// keyboard whose highest level is `top`: the app's highest is the
    /// keyboard's, every other level stays as it is.
    pub fn with_top(self, top: u8) -> Self {
        let on = |level: u8| if level >= MAX_LEVEL { top } else { level.min(top) };
        Self { brightness: on(self.brightness), speed: on(self.speed), ..self }
    }

    /// Check every field is in the range of most keyboards. The mode may be
    /// one only the keyboard offers ([`is_known_mode`]): the app's own
    /// effects are held to [`is_valid_mode`] in [`Self::from_settings`].
    pub fn validate(&self) -> Result<(), CodecError> {
        self.validate_to(MAX_LEVEL)
    }

    /// [`Self::validate`] for a keyboard whose highest level is `top`.
    fn validate_to(&self, top: u8) -> Result<(), CodecError> {
        if !is_known_mode(self.mode) {
            return Err(CodecError::Mode(self.mode));
        }
        range("colour mode", u32::from(self.color_mode), 0, 1)?;
        range("brightness", u32::from(self.brightness), u32::from(MIN_LEVEL), u32::from(top))?;
        range("speed", u32::from(self.speed), u32::from(MIN_LEVEL), u32::from(top))?;
        range("direction", u32::from(self.direction), 0, u32::from(MAX_DIRECTION))
    }

    /// The block to write. Per-key mode always goes with colour mode 0.
    pub fn encode(&self) -> Result<[u8; LEN], CodecError> {
        self.encode_to(MAX_LEVEL)
    }

    /// [`Self::encode`] for a keyboard whose highest level is `top`.
    pub fn encode_to(&self, top: u8) -> Result<[u8; LEN], CodecError> {
        self.validate_to(top.min(TOP_LEVEL))?;
        let [r, g, b] = self.color;
        let color_mode = if self.mode == MODE_PER_KEY { 0 } else { self.color_mode };
        Ok([
            self.mode,
            r,
            g,
            b,
            DRIVER_SETTING,
            0,
            0,
            0,
            color_mode,
            self.brightness,
            self.speed,
            self.direction,
            0,
            0,
            TAIL[0],
            TAIL[1],
        ])
    }

    /// Read a block as it is (no range check: see [`Self::validate`]).
    pub fn decode(b: &[u8]) -> Result<Self, CodecError> {
        if b.len() < LEN {
            return Err(CodecError::Malformed("effect block"));
        }
        Ok(Self {
            mode: b[0],
            color: [b[1], b[2], b[3]],
            color_mode: b[8],
            brightness: b[9],
            speed: b[10],
            direction: b[11],
        })
    }

    /// The same mode, levels and direction (the colour aside): two effects
    /// both known, such as one written and one remembered.
    pub fn same_settings(&self, other: &Self) -> bool {
        (self.mode, self.brightness, self.speed, self.direction)
            == (other.mode, other.brightness, other.speed, other.direction)
    }

    /// Brightness, speed and direction.
    pub fn levels(&self) -> (u8, u8, u8) {
        (self.brightness, self.speed, self.direction)
    }

    /// Whether `read` can be this very effect: the mode equal up to
    /// [`READS_AS_OFF`] and every level as here, also those the effect
    /// doesn't have. Whose light a keyboard shows goes by this: off and keys
    /// painted in another program differ in nothing else.
    pub fn reads_exactly(&self, read: &Self) -> bool {
        mode_reads_as(self.mode, read.mode) && self.levels() == read.levels()
    }

    /// Whether `read`, read right after this effect was written, says that it
    /// was taken: the mode equal up to [`READS_AS_OFF`], and those of its
    /// levels and its direction that the effect has. What one without a speed
    /// says of its speed is nobody's business, and a light that is off has
    /// none of them. The colour is not compared (it does not read back).
    pub fn matches_readback(&self, read: &Self) -> bool {
        self.differences(read).is_empty()
    }

    /// What of `read` isn't as [`Self::matches_readback`] wants it.
    pub fn differences(&self, read: &Self) -> Vec<Difference> {
        // Key by key: its brightness alone.
        let caps = if self.shows_per_key() { caps::BRIGHTNESS } else { info(self.mode).map_or(u8::MAX, |fx| fx.caps) };
        let level = |cap: u8, part: Part, wrote: u8, read: u8| {
            (caps & cap != 0 && wrote != read).then_some(Difference { part, wrote, read })
        };
        let mode = Difference { part: Part::Mode, wrote: self.mode, read: read.mode };
        [
            (!mode_reads_as(self.mode, read.mode)).then_some(mode),
            level(caps::BRIGHTNESS, Part::Brightness, self.brightness, read.brightness),
            level(caps::SPEED, Part::Speed, self.speed, read.speed),
            level(caps::DIRECTION2 | caps::DIRECTION4, Part::Direction, self.direction, read.direction),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// Whether it has a level most keyboards of the family don't: the sixth.
    pub fn above_family(&self) -> bool {
        self.brightness.max(self.speed) > MAX_LEVEL
    }

    /// Whether this mode shows the per-key table (20, 21, 128).
    pub fn shows_per_key(&self) -> bool {
        PER_KEY_MODES.contains(&self.mode)
    }

    /// The colour and colour mode.
    pub fn color_part(&self) -> EffectColor {
        EffectColor { color: self.color, color_mode: self.color_mode }
    }

    /// This effect with another colour and colour mode.
    pub fn with_color(self, c: EffectColor) -> Self {
        Self { color: c.color, color_mode: c.color_mode, ..self }
    }

    /// This effect switched to per-key mode, everything else kept.
    pub fn per_key(&self) -> Self {
        Self { mode: MODE_PER_KEY, color_mode: 0, ..*self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_ak980_max_capture() {
        // S12 §9.7 (AK980 MAX, written and read back on hardware):
        // `09 FF B0 B0 FF 00 00 00 00 06 03 00 00 00 AA 55`. Brightness 6 is
        // outside this keyboard's range, so the encoder refuses it ...
        let golden = [0x09, 0xFF, 0xB0, 0xB0, 0xFF, 0, 0, 0, 0, 0x06, 0x03, 0, 0, 0, 0xAA, 0x55];
        let e = AaEffect::decode(&golden).unwrap();
        assert_eq!((e.mode, e.color, e.color_mode, e.brightness, e.speed), (9, [0xFF, 0xB0, 0xB0], 0, 6, 3));
        assert!(e.encode().is_err());
        // ... the encoder of a keyboard with six levels gives the capture
        // back ...
        assert_eq!(e.encode_to(6), Ok(golden));
        assert!(AaEffect { speed: 7, ..e }.encode_to(7).is_err(), "no keyboard has a seventh");
        // ... and at 5 the bytes are the capture's but for that one.
        let mut want = golden;
        want[9] = 5;
        assert_eq!(AaEffect { brightness: 5, ..e }.encode(), Ok(want));
    }

    #[test]
    fn the_apps_highest_level_is_the_keyboards() {
        let on = |app: u8, top: u8| {
            let s = EffectSettings { brightness: app, speed: app, ..EffectSettings::factory() };
            let e = AaEffect::from_settings(&s).unwrap().with_top(top);
            assert_eq!(e.brightness, e.speed);
            assert!(e.encode_to(top).is_ok());
            e
        };
        let levels = |top| (0..=5).map(|app| on(app, top).brightness).collect::<Vec<_>>();
        assert_eq!(levels(4), [1, 1, 2, 3, 4, 4]);
        assert_eq!(levels(5), LEVELS);
        assert_eq!(levels(6), [1, 1, 2, 3, 4, 6], "only the app's 5 changes");
        // Read back, each is the app's level again; a 5 on a keyboard with
        // six levels, saved by 1.4.2 or by the maker's program, is a 5 too.
        for app in 1..=5 {
            assert_eq!(on(app, 5).to_settings().brightness, app);
            assert_eq!(on(app, 6).to_settings().brightness, app);
        }
        assert_eq!(AaEffect { brightness: 5, ..on(5, 6) }.to_settings().brightness, 5);
    }

    #[test]
    fn hub_default_and_app_levels() {
        // The web hub's reset effect: static, white, rainbow, brightness 5,
        // speed 3 (`01 FF FF FF FF 00 00 00 01 05 03 00`).
        let s = EffectSettings { mode: 1, color: [0xFF; 3], rainbow: true, brightness: 5, speed: 3, direction: 0 };
        let b = AaEffect::from_settings(&s).unwrap().encode().unwrap();
        assert_eq!(b, [1, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 1, 5, 3, 0, 0, 0, 0xAA, 0x55]);
        assert_eq!(AaEffect::decode(&b).unwrap().to_settings(), s);
        // Every app level lands in 1–5; level 0 becomes 1.
        let levels: Vec<u8> = (0..=5).map(|l| level(l).unwrap()).collect();
        assert_eq!(levels, [1, 1, 2, 3, 4, 5]);
        assert!(level(6).is_err());
        let dim = AaEffect::from_settings(&EffectSettings { brightness: 0, speed: 0, ..s }).unwrap();
        assert_eq!((dim.brightness, dim.speed), (1, 1));
        // Direction goes as given (0–3).
        let d = AaEffect::from_settings(&EffectSettings { direction: 3, ..s }).unwrap();
        assert_eq!(d.encode().unwrap()[11], 3);
        assert!(AaEffect::from_settings(&EffectSettings { direction: 4, ..s }).is_err());
    }

    #[test]
    fn modes() {
        for m in (0..=21).chain([128]) {
            assert!(is_valid_mode(m), "{m}");
        }
        // The maker's extra effects: known, offered where the maker does.
        for m in (22u8..=33).chain([254]) {
            assert!(is_known_mode(m) && !is_valid_mode(m), "{m}");
        }
        for m in [34u8, 99, 127, 129, 253, 255] {
            assert!(!is_known_mode(m), "{m}");
        }
        for m in [22u8, 100, 127, 129, 255] {
            assert!(!is_valid_mode(m), "{m}");
            let s = EffectSettings { mode: m, ..EffectSettings::factory() };
            assert_eq!(AaEffect::from_settings(&s), Err(CodecError::Mode(m)));
        }
        // Per-key mode drops the rainbow flag.
        let s = EffectSettings { mode: 128, rainbow: true, ..EffectSettings::factory() };
        let e = AaEffect::from_settings(&s).unwrap();
        assert_eq!(e.encode().unwrap()[8], 0);
        assert!(e.shows_per_key());
        let rolling = AaEffect::from_settings(&EffectSettings::factory()).unwrap();
        assert!(!rolling.shows_per_key());
        let pk = rolling.per_key();
        assert_eq!((pk.mode, pk.color_mode, pk.brightness, pk.speed), (128, 0, 5, 3));
    }

    #[test]
    fn readback_compares_mode_and_levels_only() {
        let written = AaEffect::from_settings(&EffectSettings::factory()).unwrap();
        // The colour comes back FF FF FF with colour mode 1 after a write.
        let read = AaEffect { color: [0xFF; 3], color_mode: 1, ..written };
        assert!(written.same_settings(&read));
        assert_eq!(read.color_part(), READBACK_QUIRK);
        assert_eq!(read.with_color(written.color_part()), written);
        let pink = EffectSettings { color: [0xFF, 0x69, 0xB4], rainbow: false, ..EffectSettings::factory() };
        assert_eq!(EffectColor::from_settings(&pink), EffectColor { color: [0xFF, 0x69, 0xB4], color_mode: 0 });
        assert!(!written.same_settings(&AaEffect { brightness: 4, ..written }));
        assert!(AaEffect::decode(&[0; 15]).is_err());
    }

    #[test]
    fn off_and_the_per_key_modes_all_read_back_as_0() {
        // Firmware 769 reports the running effect through a reverse map that
        // sends 0, 20, 21 and 128 to 0 (§F.6).
        let base = AaEffect::from_settings(&EffectSettings::factory()).unwrap();
        for m in READS_AS_OFF {
            let written = AaEffect { mode: m, ..base };
            let read = AaEffect { mode: 0, color: [0xFF; 3], color_mode: 1, ..base };
            assert!(written.matches_readback(&read), "{m}");
            assert!(mode_reads_as(m, 0) && mode_reads_as(m, m));
            assert!(!shows_color(m));
            assert_eq!(written.same_settings(&read), m == 0, "{m}: not the same as known");
        }
        // Any other mode reads back as itself.
        for m in (1..=19).chain([22]) {
            assert!(!mode_reads_as(m, 0), "{m}");
            assert!(shows_color(m));
        }
        // The per-key modes may read back as the first of them.
        let read = AaEffect { mode: 20, color: [0xFF; 3], color_mode: 1, ..base };
        for m in 0..=MODE_PER_KEY {
            let same = matches!(m, 20 | 21 | MODE_PER_KEY);
            assert_eq!(AaEffect { mode: m, ..base }.matches_readback(&read), same, "{m}");
        }
        let static_one = AaEffect { mode: 1, ..base };
        assert!(static_one.matches_readback(&AaEffect { mode: 1, color: [0xFF; 3], ..base }));
        assert!(!static_one.matches_readback(&AaEffect { mode: 0, ..base }));
    }

    /// Of its levels and its direction only those an effect has count.
    #[test]
    fn what_an_effect_does_not_have_is_not_compared() {
        let base = AaEffect::from_settings(&EffectSettings::factory()).unwrap();
        for m in (0..=33).chain([MODE_PER_KEY]) {
            let has = |cap: u8| match m {
                20 | 21 | MODE_PER_KEY => cap == caps::BRIGHTNESS,
                m => info(m).is_none_or(|fx| fx.caps & cap != 0),
            };
            let written = AaEffect { mode: m, brightness: 5, speed: 4, direction: 0, ..base };
            assert!(written.matches_readback(&written), "{m}");
            let fast = AaEffect { speed: 1, ..written };
            let dim = AaEffect { brightness: 1, ..written };
            let back = AaEffect { direction: 1, ..written };
            assert_eq!(written.matches_readback(&dim), !has(caps::BRIGHTNESS), "{m}");
            assert_eq!(written.matches_readback(&fast), !has(caps::SPEED), "{m}");
            assert_eq!(written.matches_readback(&back), !has(caps::DIRECTION2 | caps::DIRECTION4), "{m}");
        }
        let off = AaEffect { mode: 0, ..base };
        assert!(off.matches_readback(&AaEffect { mode: 0, brightness: 1, speed: 1, direction: 3, ..base }));
    }
}
