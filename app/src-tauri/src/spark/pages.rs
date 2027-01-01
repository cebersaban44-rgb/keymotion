//! What the app's pages save on a SparkLink keyboard, and what it holds, in
//! the app's words.
//!
//! * **Effects** have numbers and no names: the keyboard's own number `n` is
//!   `64 + n` in the app's records ([`EFFECTS_FROM`]), so that a profile made
//!   on it starts nothing on another family's keyboard. Brightness and speed
//!   are 0–100 on the keyboard and 0–5 in the app.
//! * **Keys.** A key is at its default while it has the code the factory gave
//!   it. The Fn layers are not shown and never written; the knob is no key.
//! * **Macros.** How a macro plays is kept with the macro, not with the key:
//!   two keys can't play the same one in two ways.
//!
//! Every save reads the keyboard first and is refused when it no longer holds
//! what the page shows; all of it belongs to the active profile.

use super::*;
use crate::aa::{macro_elsewhere, AaContents, LayerContents, MacroContents, ERR_KEYS_CHANGED, ERR_MACROS_CHANGED};
use crate::dto::{OwnColors, OwnEffect};
use kb_core::keymap::LayerMap;
use kb_core::spark::snapshot::{self, MacroRecord};
use kb_core::spark::{paint, Light, NewMacro, Over};
use kb_protocol::sonix::keymap::{KeyAction, Layer, MacroPlay};
use kb_protocol::sonix::macros::MacroStep;
use kb_protocol::sonix::{EffectSettings, MAX_LEVEL};
use kb_protocol::spark::keymap::{Binding, Code};
use kb_protocol::spark::light::{Base, Effect, Palette, MAX_LEVEL as FULL, SWATCHES};
use kb_protocol::spark::macros::{MacroHead, MacroStep as OwnStep, Play};
use kb_protocol::spark::System;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// The app's number of the keyboard's effect 0.
pub const EFFECTS_FROM: u8 = 64;
/// How many numbers there are for them.
const EFFECTS: u8 = 64;
/// The app's "Off", in every family.
const OFF: u8 = 0;

/// Two keys would play one macro in two ways, or in one the keyboard doesn't
/// have.
pub const ERR_ONE_WAY: &str = "a macro plays in one way on this keyboard, whichever key starts it; nothing was written";

/// A level of the app's 0–5 as the keyboard's 0–100.
pub(super) fn level_out(level: u8) -> u8 {
    level.min(MAX_LEVEL) * (FULL / MAX_LEVEL)
}

/// The nearest level of the app's for one the keyboard tells.
pub(super) fn level_in(level: u8) -> u8 {
    let step = FULL / MAX_LEVEL;
    (level.min(FULL) + step / 2) / step
}

/// The app's way to play for a macro's own; `None` for one it has no word
/// for.
fn play_in(record: &MacroRecord) -> Option<MacroPlay> {
    let head = record.head()?;
    match (Play::from_byte(head.play)?, head.repeat) {
        (Play::Times(0), 1) => Some(MacroPlay::Once),
        (Play::Times(0), n) => u8::try_from(n).ok().filter(|&n| n > 0).map(MacroPlay::Times),
        (Play::Times(_), _) => None,
        (Play::WhileHeldStop | Play::WhileHeldFinish, _) => Some(MacroPlay::WhileHeld),
    }
}

/// The macro's own way to play, and how often.
fn play_out(play: MacroPlay) -> Option<(Play, u16)> {
    match play {
        MacroPlay::Once => Some((Play::Times(0), 1)),
        MacroPlay::Times(n) => Some((Play::Times(0), n.into())),
        MacroPlay::WhileHeld => Some((Play::WhileHeldStop, 1)),
        MacroPlay::Toggle => None,
    }
}

/// A slot in the app's words. A mouse button and a step the app doesn't build
/// make it one that is kept as it is.
fn macro_in(record: Option<&MacroRecord>) -> MacroContents {
    let Some(m) = record else { return MacroContents::Empty };
    if m.head().is_some_and(MacroHead::is_empty) {
        return MacroContents::Empty;
    }
    let steps = snapshot::steps(m);
    match steps.iter().map(|s| s.to_step()).collect::<Option<Vec<_>>>() {
        Some(own) if !own.is_empty() => MacroContents::Steps(own),
        _ => MacroContents::Fixed(steps.len()),
    }
}

/// A short text that changes with `parts`.
fn tag(parts: &[&[u8]]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update((p.len() as u32).to_le_bytes());
        h.update(p);
    }
    h.finalize().iter().take(8).map(|b| format!("{b:02x}")).collect()
}

fn refused(why: impl ToString) -> Error {
    Error::Refused(why.to_string())
}

/// What changes on the base layer for a save.
#[derive(Debug, Default)]
struct Keys {
    codes: BTreeMap<u8, Code>,
    /// Macros that have to play another way for it.
    plays: BTreeMap<u8, (Play, u16)>,
    /// Keys the save asked to change and that keep what they do.
    kept: usize,
}

impl SparkDriver {
    // ------------------------------------------------------------ what it has

    /// The effects it said its keys have, for the Lighting page: "Off" first.
    pub fn own_effects(&self) -> Option<Vec<OwnEffect>> {
        let keys = self.snapshot()?.area(0)?;
        let off = OwnEffect { mode: OFF, name: None, speed: false, direction: false, colors: OwnColors::None };
        let own =
            |n| OwnEffect { mode: EFFECTS_FROM + n, name: None, speed: true, direction: true, colors: OwnColors::Any };
        Some(std::iter::once(off).chain((0..keys.effects.min(EFFECTS)).map(own)).collect())
    }

    /// The effect of the keys as the app's pages have one.
    pub fn effect_now(&self) -> Option<EffectSettings> {
        let keys = self.snapshot()?.area(0)?;
        settings(&Light { effect: keys.effect()?, palette: keys.palette()? })
    }

    /// What its base layer and its macros are, for the app's records. `None`
    /// while it wasn't read, or when it can't tell what the factory gave its
    /// keys.
    pub fn contents(&self) -> Option<AaContents> {
        let s = self.snapshot().filter(|_| matches!(&self.read, LastRead::Done(_, why) if why.is_empty()))?;
        let system = System::from_byte(s.system)?;
        let mut base = LayerContents::default();
        for cell in s.real_keys() {
            let (now, factory) = (s.code(0, cell)?, s.factory_code(system, 0, cell)?);
            if s.own.iter().any(|k| k.cell == cell && k.has_function()) {
                base.fixed.push(cell);
            } else if now == factory {
                if now.is_own() {
                    base.builtin.push(cell);
                }
            } else if let Some(action) = action_of(s, now) {
                base.actions.insert(cell, action);
                if factory.is_own() {
                    base.pinned.push(cell);
                }
            } else {
                base.fixed.push(cell);
            }
        }
        let macros = (0..s.macro_slots).map(|slot| macro_in(s.macros.iter().find(|m| m.slot == slot))).collect();
        let (keys_source, macros_source) = (self.keys_source()?, self.macros_source()?);
        Some(AaContents {
            base,
            fn_layer: LayerContents::default(),
            macros,
            fingerprint: format!("{keys_source}:{macros_source}"),
            keys_source,
            macros_source,
        })
    }

    /// Tells the keys apart: with the profile and the system they are of, and
    /// how each macro plays, which the records keep with the key.
    fn keys_source(&self) -> Option<String> {
        let s = self.snapshot()?;
        let heads: Vec<u8> = s.macros.iter().flat_map(|m| [&[m.slot][..], &m.head.0].concat()).collect();
        Some(tag(&[backups::Held::part(s).as_bytes(), &s.keys.first()?.0, &heads]))
    }

    fn macros_source(&self) -> Option<String> {
        let s = self.snapshot()?;
        let held: Vec<u8> = s.macros.iter().flat_map(|m| [&[m.slot][..], &m.head.0, &m.steps.0].concat()).collect();
        Some(tag(&[backups::Held::part(s).as_bytes(), &held]))
    }

    // ------------------------------------------------------------ saves

    /// Read the keyboard again before a save of the page's: what the save was
    /// made against must be what the keyboard holds now.
    fn fresh(&mut self, base: Option<&str>, source: fn(&Self) -> Option<String>, changed: &str) -> Result<(), Error> {
        self.writable()?;
        self.connect();
        self.reopen_needed()?;
        if let Some(r) = self.read_only() {
            return Err(refused(r));
        }
        if base.is_some_and(|b| source(self).as_deref() != Some(b)) {
            tracing::info!("changed on the keyboard since the page read it; nothing written");
            return Err(refused(changed));
        }
        Ok(())
    }

    /// Store an effect for the keys. "Off" turns them off and keeps the rest.
    /// A colour that is none of the keyboard's eight takes the place of the
    /// one that is chosen now, as on AJAZZ's page.
    pub fn apply_effect(&mut self, s: &EffectSettings) -> Result<(), Error> {
        self.writable()?;
        let (Some(keys), double_lamps) =
            (self.snapshot().and_then(|s| s.area(0)), self.snapshot().is_some_and(|s| s.double_lamps))
        else {
            return Err(refused("this keyboard has no key lights"));
        };
        let own = EFFECTS_FROM..EFFECTS_FROM + keys.effects.min(EFFECTS);
        if s.mode != OFF && !own.contains(&s.mode) {
            return Err(refused(format!("this keyboard has no effect {}", s.mode)));
        }
        let s = *s;
        let light = move |kb: &mut Spark, backup: &SparkSnapshot| {
            let now = kb.light(0)?;
            kb.set_light(backup, 0, &wanted(&now, &s, double_lamps)?).map(drop)
        };
        // A design of Keymotion's would hide the effect. Keys painted in
        // another program keep their colours.
        let painted = self.snapshot().map(paint::painted).unwrap_or_default();
        if !painted.is_empty() && painted.is_subset(&self.painted_here()) {
            self.repaint(&BTreeMap::new(), light)?;
        } else {
            self.save(light)?;
        }
        self.read_back.effect = Some(now_ms());
        Ok(())
    }

    /// Give every key a colour of its own, over the effect; a key `colors`
    /// doesn't name stays dark. `brightness` is the effect's, which the
    /// colours follow. Keys painted in another program are not written over.
    pub fn apply_per_key(&mut self, colors: Vec<(u8, Rgb)>, brightness: u8) -> Result<(), Error> {
        self.writable()?;
        let Some(s) = self.snapshot() else { return Err(refused("the keyboard is not read")) };
        let lit = if s.double_lamps { 3 } else { 1 };
        let mut wanted: BTreeMap<u8, Rgb> = s.keys_there().into_iter().map(|cell| (cell, [0; 3])).collect();
        for (cell, rgb) in colors {
            if let Some(c) = wanted.get_mut(&cell) {
                *c = rgb;
            }
        }
        self.repaint(&wanted, move |kb, backup| {
            let now = kb.light(0)?;
            let held = now.effect.base();
            let on = if (1..=lit).contains(&held.on) { held.on } else { lit };
            let effect = Effect::chosen(Base { on, brightness: level_out(brightness), ..chosen(held) })?;
            kb.set_light(backup, 0, &Light { effect, ..now }).map(drop)
        })?;
        self.read_back.per_key = Some(now_ms());
        Ok(())
    }

    /// Paint the keys in `wanted` and no other one, and do `also` with the
    /// same save. What Keymotion painted is noted before anything goes out.
    fn repaint(
        &mut self,
        wanted: &BTreeMap<u8, Rgb>,
        also: impl FnOnce(&mut Spark, &SparkSnapshot) -> kb_core::spark::Result<()>,
    ) -> Result<(), Error> {
        let Some(s) = self.snapshot() else { return Err(refused("the keyboard is not read")) };
        let (mine, profile, cells) = (self.painted_here(), s.profile, paint::cells_of(s, wanted.keys()));
        self.note_painted(profile, &mine.union(&cells).copied().collect())?;
        let sent = self.packets_sent();
        let painted = self.save(|kb, backup| {
            let painted = kb.paint(backup, &mine, wanted)?;
            also(kb, backup).map(|()| painted)
        });
        match painted {
            Ok(cells) => self.note_painted(profile, &cells),
            Err(e) => {
                // Refused: what is painted there isn't Keymotion's. After a
                // packet both may be there, in part.
                if self.packets_sent() == sent {
                    self.note_painted(profile, &mine)?;
                }
                Err(e)
            }
        }
    }

    /// The cells Keymotion painted on the profile that is on.
    pub(super) fn painted_here(&self) -> BTreeSet<u8> {
        let (Some(s), Some(dir)) = (self.snapshot(), self.target.data_dir.as_deref()) else { return BTreeSet::new() };
        kept::painted_by_us(dir, self.target.usb, self.kb.info().board, s.profile)
    }

    pub(super) fn note_painted(&self, profile: u8, cells: &BTreeSet<u8>) -> Result<(), Error> {
        let dir = self.target.data_dir.as_deref().ok_or_else(|| refused("the app has no data folder"))?;
        kept::put_painted(dir, self.target.usb, self.kb.info().board, profile, cells)
            .map_err(|e| Error::Spark(SparkError::NotKept(e.to_string())))
    }

    /// Make the base layer what `map` says (keys not in it: as the factory
    /// made them), by changing only the keys that differ. Keys the app can't
    /// show or that belong to the keyboard keep what they do; how many of
    /// those `map` asked to change is the answer. `base`: the
    /// [`AaContents::keys_source`] the change was made against.
    pub fn apply_keymap_from(&mut self, layer: Layer, map: &LayerMap, base: Option<&str>) -> Result<usize, Error> {
        if layer == Layer::Fn {
            // Never written: a key there can be the factory reset.
            return if map.is_empty() { Ok(0) } else { Err(refused("the Fn layer of this keyboard is not changed")) };
        }
        self.fresh(base, Self::keys_source, ERR_KEYS_CHANGED)?;
        let Keys { codes, plays, kept } = self.changes(map)?;
        if !codes.is_empty() || !plays.is_empty() {
            self.save(move |kb, backup| {
                for (slot, (play, times)) in plays {
                    if let Some(held) = backup.macros.iter().find(|m| m.slot == slot) {
                        kb.set_macro_play(backup, held, play, times)?;
                    }
                }
                kb.set_keys(backup, &codes)
            })?;
        }
        self.read_back.keymap = Some(now_ms());
        Ok(kept)
    }

    /// What has to change for the base layer to be `map`.
    fn changes(&self, map: &LayerMap) -> Result<Keys, Error> {
        let (Some(s), Some(held)) = (self.snapshot(), self.contents()) else {
            return Err(refused("this keyboard can't tell what its keys were made for"));
        };
        let system = System::from_byte(s.system).unwrap_or(System::Windows);
        let mut out = Keys::default();
        for cell in s.real_keys() {
            let (Some(now), Some(factory)) = (s.code(0, cell), s.factory_code(system, 0, cell)) else { continue };
            let asked = map.get(&cell).copied().unwrap_or(KeyAction::Default);
            if held.base.fixed.contains(&cell) || now.is_own() {
                out.kept += usize::from(asked != KeyAction::Default);
                continue;
            }
            let code = match asked {
                // Its own function never comes back.
                KeyAction::Default if factory.is_own() => {
                    out.kept += 1;
                    continue;
                }
                KeyAction::Default => factory,
                KeyAction::Macro { slot, play } => {
                    let how = play_out(play).ok_or_else(|| refused(ERR_ONE_WAY))?;
                    if out.plays.insert(slot, how).is_some_and(|before| before != how) {
                        return Err(refused(ERR_ONE_WAY));
                    }
                    Code::play_macro(slot).map_err(refused)?
                }
                action => Code::from_action(action).map_err(refused)?,
            };
            if code != now {
                out.codes.insert(cell, code);
            }
        }
        // Only macros that are there and play another way now.
        out.plays.retain(|slot, how| {
            let now = s.macros.iter().find(|m| m.slot == *slot && macro_in(Some(m)) != MacroContents::Empty);
            now.is_some_and(|m| play_in(m).and_then(play_out).as_ref() != Some(how))
        });
        Ok(out)
    }

    /// Replace the macros with `slots` (an empty one is none), except one
    /// made in another program that the app's steps can't express: it stays,
    /// and a slot that asks to replace it is refused. A macro keeps its way
    /// to play; a new one plays once. `base`: [`AaContents::macros_source`].
    pub fn write_macros_from(&mut self, slots: &[Vec<MacroStep>], base: Option<&str>) -> Result<(), Error> {
        self.fresh(base, Self::macros_source, ERR_MACROS_CHANGED)?;
        let Some(s) = self.snapshot() else { return Err(refused("the keyboard is not read")) };
        if slots.iter().skip(usize::from(s.macro_slots)).any(|m| !m.is_empty()) {
            return Err(refused(format!("this keyboard has room for {} macros", s.macro_slots)));
        }
        let (mut clear, mut write) = (Vec::new(), Vec::new());
        for slot in 0..s.macro_slots {
            let wanted = slots.get(usize::from(slot)).filter(|m| !m.is_empty());
            let record = s.macros.iter().find(|m| m.slot == slot);
            match (wanted, macro_in(record)) {
                (None, MacroContents::Empty | MacroContents::Fixed(_)) => {}
                (None, MacroContents::Steps(_)) => clear.extend(record.cloned()),
                (Some(_), MacroContents::Fixed(_)) => return Err(refused(macro_elsewhere(slot.into()))),
                (Some(w), MacroContents::Steps(h)) if *w == h => {}
                (Some(w), _) => {
                    let steps = w.iter().map(OwnStep::from_step).collect::<Result<Vec<_>, _>>().map_err(refused)?;
                    let (play, times) = record.and_then(play_in).and_then(play_out).unwrap_or((Play::Times(0), 1));
                    let held = record.filter(|_| macro_in(record) != MacroContents::Empty).cloned();
                    write.push((slot, held, NewMacro { steps, play, times }));
                }
            }
        }
        if !clear.is_empty() || !write.is_empty() {
            self.save(move |kb, backup| {
                // First what makes room.
                for held in &clear {
                    kb.clear_macro(backup, held)?;
                }
                for (slot, held, new) in &write {
                    // The page shows which keys play it.
                    let over = held.as_ref().map_or(Over::Played, Over::Macro);
                    kb.set_macro(backup, *slot, over, new)?;
                }
                Ok(())
            })?;
        }
        self.read_back.macros = Some(now_ms());
        Ok(())
    }

    /// Read everything again, for a page that wants to see what another
    /// program did.
    pub fn reread_contents(&mut self) -> Result<(), Error> {
        self.connect();
        self.reopen_needed()
    }
}

/// What a code does, as the app's records have it.
fn action_of(s: &SparkSnapshot, code: Code) -> Option<KeyAction> {
    match code.binding() {
        Binding::Action(a) if code.placeable() => Some(a),
        Binding::Macro(slot) => {
            let record = s.macros.iter().find(|m| m.slot == slot)?;
            Some(KeyAction::Macro { slot, play: play_in(record)? })
        }
        _ => None,
    }
}

/// A light as the app's pages have one; `None` for an effect without a number
/// there.
pub(super) fn settings(light: &Light) -> Option<EffectSettings> {
    let b = light.effect.base();
    let own = EFFECTS_FROM + Some(b.effect).filter(|&n| n < EFFECTS)?;
    let number = usize::from(b.colour).clamp(1, SWATCHES - 1);
    Some(EffectSettings {
        mode: if b.on == 0 { OFF } else { own },
        color: light.palette.0[number].rgb,
        rainbow: b.colour == 0,
        brightness: level_in(b.brightness),
        speed: level_in(b.speed),
        direction: b.direction.min(1),
    })
}

/// What the keyboard holds, as far as it can be chosen.
fn chosen(held: Base) -> Base {
    Base {
        brightness: held.brightness.min(FULL),
        speed: held.speed.min(FULL),
        direction: held.direction.min(1),
        colour: if usize::from(held.colour) < SWATCHES { held.colour } else { 0 },
        ..held
    }
}

/// The light `s` asks for, from the one that is there.
fn wanted(now: &Light, s: &EffectSettings, double_lamps: bool) -> kb_core::spark::Result<Light> {
    let held = now.effect.base();
    if s.mode == OFF {
        // The rest stays as the keyboard has it.
        return Ok(Light { effect: Effect::chosen(Base { on: 0, ..chosen(held) })?, palette: now.palette });
    }
    let (colour, palette) = if s.rainbow { (0, now.palette) } else { color(&now.palette, held.colour, s.color)? };
    let both = if double_lamps { 3 } else { 1 };
    let on = if (1..=both).contains(&held.on) { held.on } else { both };
    let effect = Effect::chosen(Base {
        on,
        effect: s.mode - EFFECTS_FROM,
        brightness: level_out(s.brightness),
        speed: level_out(s.speed),
        direction: s.direction.min(1),
        colour,
    })?;
    Ok(Light { effect, palette })
}

/// The number of the colour `rgb`, and the eight colours with it.
fn color(palette: &Palette, chosen: u8, rgb: Rgb) -> kb_core::spark::Result<(u8, Palette)> {
    let numbers = 1..SWATCHES as u8;
    if let Some(n) = numbers.clone().find(|&n| palette.0[usize::from(n)].rgb == rgb) {
        return Ok((n, *palette));
    }
    let n = if numbers.contains(&chosen) { chosen } else { 1 };
    Ok((n, palette.with(n, rgb)?))
}
