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
use crate::dto::{hex, ColorRow, OwnColors, OwnEffect};
use kb_core::keymap::LayerMap;
use kb_core::spark::snapshot::{self, MacroRecord};
use kb_core::spark::{Left, Light, NewMacro, Over};
use kb_protocol::sonix::keymap::{KeyAction, Layer, MacroPlay};
use kb_protocol::sonix::macros::MacroStep;
use kb_protocol::sonix::{EffectSettings, MAX_LEVEL};
use kb_protocol::spark::keymap::{Binding, Code};
use kb_protocol::spark::light::{Base, Effect, Palette, MAX_LEVEL as FULL, SWATCHES};
use kb_protocol::spark::macros::{MacroHead, MacroStep as OwnStep, Play, MAX_REPEAT};
use kb_protocol::spark::System;
use sha2::{Digest, Sha256};

/// The app's number of the keyboard's effect 0.
pub const EFFECTS_FROM: u8 = 64;
/// How many numbers there are for them.
const EFFECTS: u8 = 64;
/// The app's "Off", in every family.
const OFF: u8 = 0;

/// The app's numbers of these keyboards' effects.
pub const fn is_own_effect(mode: u8) -> bool {
    mode >= EFFECTS_FROM && mode < EFFECTS_FROM + EFFECTS
}

/// `s` as these keyboards take it, a colour the rainbow hides left out. How
/// many effects one has it says itself.
pub fn as_taken(s: &EffectSettings) -> Option<EffectSettings> {
    let taken = s.brightness <= MAX_LEVEL && s.speed <= MAX_LEVEL && s.direction <= 1;
    taken.then_some(EffectSettings { color: if s.rainbow { [0xFF; 3] } else { s.color }, ..*s })
}

/// The keyboard told no drawing that makes sense.
pub const ERR_NO_DRAWING: &str = "this keyboard doesn't tell where its keys are; nothing was written";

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
/// for. AJAZZ's page shows the modes 0 to 3 alike.
fn play_in(record: &MacroRecord) -> Option<MacroPlay> {
    let head = record.head()?;
    in_words(Play::from_byte(head.play)?, head.repeat)
}

fn in_words(play: Play, times: u16) -> Option<MacroPlay> {
    match (play, times) {
        (Play::Times(_), 1) => Some(MacroPlay::Once),
        (Play::Times(_), n) => u8::try_from(n).ok().filter(|&n| n > 0).map(MacroPlay::Times),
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

/// How a macro that gets other steps goes on playing: as before, whether the
/// app has a word for it or not.
fn plays_on(record: &MacroRecord) -> (Play, u16) {
    let Some(head) = record.head() else { return (Play::Times(0), 1) };
    match Play::from_byte(head.play) {
        Some(Play::Times(_)) => (Play::Times(0), head.repeat.clamp(1, MAX_REPEAT)),
        Some(held) => (held, 1),
        None => (Play::Times(0), 1),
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

/// The painted cells of the keys and what they read as.
fn painted_in(s: &SparkSnapshot) -> BTreeMap<u8, Rgb> {
    s.area(0).map(|a| a.painted.iter().map(|p| (p.lamp, p.rgb)).collect()).unwrap_or_default()
}

/// What changes on the base layer for a save.
#[derive(Debug, Default)]
struct Keys {
    codes: BTreeMap<u8, Code>,
    /// Macros that have to play another way for it.
    plays: BTreeMap<u8, (Play, u16)>,
    /// The same for slots without one.
    wishes: BTreeMap<u8, (Play, u16)>,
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
            |n| OwnEffect { mode: EFFECTS_FROM + n, name: None, speed: true, direction: true, colors: OwnColors::Row };
        Some(std::iter::once(off).chain((0..keys.effects.min(EFFECTS)).map(own)).collect())
    }

    /// The colours they are chosen from. The first of the eight is no effect's.
    pub fn own_colors(&self) -> Option<ColorRow> {
        let palette = self.snapshot()?.area(0)?.palette()?;
        let colors = palette.0[1..].iter().map(|s| hex(s.rgb)).collect();
        Some(ColorRow { colors, fades: Vec::new(), change: true })
    }

    /// Which of them the effect of the keys has; `None`: many at once.
    pub fn swatch_now(&self) -> Option<u8> {
        let held = self.snapshot()?.area(0)?.effect()?.base().colour;
        (1..SWATCHES as u8).contains(&held).then_some(held)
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
            } else if let Some(action) = self.action_of(s, now) {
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

    /// Read the keyboard again before a save of the page's: what another
    /// program did since gets a backup, and what the save was made against
    /// must be what the keyboard holds now.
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
    /// Its colour becomes the one with the number `swatch`. Without a number,
    /// one that is none of the keyboard's takes the place of the one that is
    /// chosen now, as on AJAZZ's page.
    /// The colour that the page was shown for that number is no wish for it:
    /// another program can have changed it since.
    pub fn apply_effect(&mut self, s: &EffectSettings, swatch: Option<u8>) -> Result<(), Error> {
        let shown = self.snapshot().and_then(|s| s.area(0)?.palette());
        let kept =
            swatch.map(usize::from).filter(|&n| shown.is_some_and(|p| p.0.get(n).is_some_and(|c| c.rgb == s.color)));
        self.fresh(None, |_| None, "")?;
        let (Some(keys), double_lamps) =
            (self.snapshot().and_then(|s| s.area(0)), self.snapshot().is_some_and(|s| s.double_lamps))
        else {
            return Err(refused("this keyboard has no key lights"));
        };
        let own = EFFECTS_FROM..EFFECTS_FROM + keys.effects.min(EFFECTS);
        if s.mode != OFF && !own.contains(&s.mode) {
            return Err(refused(format!("this keyboard has no effect {}", s.mode)));
        }
        if let Some(n) = swatch.filter(|n| !(1..SWATCHES as u8).contains(n)) {
            return Err(refused(format!("this keyboard has no color {n}")));
        }
        let s = *s;
        let light = move |kb: &mut Spark, backup: &SparkSnapshot| {
            let now = kb.light(0)?;
            let s = EffectSettings { color: kept.map_or(s.color, |n| now.palette.0[n].rgb), ..s };
            kb.set_light(backup, 0, &wanted(&now, &s, swatch, double_lamps)?).map(drop)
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
        self.fresh(None, |_| None, "")?;
        let Some(s) = self.snapshot() else { return Err(refused("the keyboard is not read")) };
        let lit = if s.double_lamps { 3 } else { 1 };
        let mut wanted: BTreeMap<u8, Rgb> = s.real_keys().into_iter().map(|cell| (cell, [0; 3])).collect();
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
        let mine = self.painted_here();
        self.paint_over(mine, wanted, also)
    }

    /// Take every colour off the keys, whoever gave it: for an owner who was
    /// told that they can't be brought back.
    pub fn remove_key_colors(&mut self) -> Result<(), Error> {
        self.fresh(None, |_| None, "")?;
        let all = self.snapshot().map(paint::painted).unwrap_or_default();
        self.paint_over(all, &BTreeMap::new(), |_, _| Ok(()))?;
        self.read_back.per_key = Some(now_ms());
        Ok(())
    }

    /// [`Self::repaint`] over the painted keys in `mine`.
    fn paint_over(
        &mut self,
        mine: BTreeSet<u8>,
        wanted: &BTreeMap<u8, Rgb>,
        also: impl FnOnce(&mut Spark, &SparkSnapshot) -> kb_core::spark::Result<()>,
    ) -> Result<(), Error> {
        let Some(s) = self.snapshot() else { return Err(refused("the keyboard is not read")) };
        let (profile, cells) = (s.profile, paint::cells_of(s, wanted.keys()));
        let held = self.noted_paint();
        self.note_painted(profile, mine.union(&cells).map(|&cell| (cell, None)).collect())?;
        let sent = self.packets_sent();
        let painted = self.save_parts(|kb, backup| {
            let painted = kb.paint(backup, &mine, wanted)?;
            also(kb, backup).map(|()| painted)
        });
        match painted {
            Ok(cells) => {
                // What they read as now tells later whether they still are
                // the same.
                let s = self.snapshot().filter(|s| s.profile == profile);
                let read: BTreeMap<u8, Rgb> = s.map(painted_in).unwrap_or_default();
                self.note_paint_read(wanted);
                self.note_painted(profile, cells.into_iter().map(|cell| (cell, read.get(&cell).copied())).collect())
            }
            Err(e) => {
                // Refused: what is painted there isn't Keymotion's. After a
                // packet both may be there, in part.
                if self.packets_sent() == sent {
                    self.note_painted(profile, held)?;
                }
                Err(e)
            }
        }
    }

    /// How `colors` read, which were just painted, for the report.
    pub(super) fn note_paint_read(&mut self, colors: &BTreeMap<u8, Rgb>) {
        if let Some(keys) = self.snapshot().and_then(|s| s.area(0)).filter(|_| !colors.is_empty()) {
            let read = paint::read_as(colors, &keys.painted);
            tracing::info!("key colors: {read}");
            self.paint_read = Some(read);
        }
    }

    fn noted_paint(&self) -> Vec<PaintedCell> {
        let (Some(s), Some(dir)) = (self.snapshot(), self.target.data_dir.as_deref()) else { return Vec::new() };
        kept::painted_by_us(dir, self.target.usb, self.kb.info().board, s.profile)
    }

    /// The cells on the profile that is on which Keymotion painted, and nobody
    /// else since.
    pub(super) fn painted_here(&self) -> BTreeSet<u8> {
        let Some(keys) = self.snapshot().and_then(|s| s.area(0)) else { return BTreeSet::new() };
        paint::unchanged(&self.noted_paint(), &keys.painted)
    }

    /// Some keys have colours that aren't Keymotion's, as far as this computer
    /// knows: no effect shows on those, and no design is saved over them. Not
    /// the guide's Esc, which goes back by itself.
    pub(super) fn painted_elsewhere(&self) -> bool {
        let all = self.snapshot().map(paint::painted).unwrap_or_default();
        !all.is_empty() && !all.is_subset(&self.painted_here()) && !self.left().contains(&UnlockStep::PerKey)
    }

    pub(super) fn note_painted(&self, profile: u8, cells: Vec<PaintedCell>) -> Result<(), Error> {
        let dir = self.target.data_dir.as_deref().ok_or_else(|| refused("the app has no data folder"))?;
        kept::put_painted(dir, self.target.usb, self.kb.info().board, profile, &cells)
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
        // Which key is which is only known from the drawing it tells.
        if self.told().as_ref().and_then(kb_devices::drawn::geometry).is_none() {
            return Err(refused(ERR_NO_DRAWING));
        }
        let Keys { codes, plays, wishes, kept } = self.changes(map)?;
        let profile = self.snapshot().map_or(0, |s| s.profile);
        if !codes.is_empty() || !plays.is_empty() {
            self.save_parts(move |kb, backup| {
                let held = |slot: u8| held_in(&backup.macros, slot);
                // All of it is looked at before the first packet.
                for (&slot, &(play, times)) in &plays {
                    held(slot).map_or(Ok(()), |held| kb.check_macro_play(held, play, times))?;
                }
                kb.check_keys(backup, &codes)?;
                for (&slot, &(play, times)) in &plays {
                    if let Some(held) = held(slot) {
                        kb.set_macro_play(backup, held, play, times)?;
                    }
                }
                kb.set_keys(backup, &codes)
            })?;
        }
        self.wishes = Wishes { profile, plays: wishes };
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
        // Macros that keys play which keep what they do.
        let mut played = BTreeSet::new();
        for cell in s.real_keys() {
            let (Some(now), Some(factory)) = (s.code(0, cell), s.factory_code(system, 0, cell)) else { continue };
            let asked = map.get(&cell).copied().unwrap_or(KeyAction::Default);
            if held.base.fixed.contains(&cell) || now.is_own() {
                out.kept += usize::from(asked != KeyAction::Default);
                if let Binding::Macro(slot) = now.binding() {
                    played.insert(slot);
                }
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
        for (slot, how) in std::mem::take(&mut out.plays) {
            let Some(m) = held_in(&s.macros, slot) else {
                out.wishes.insert(slot, how);
                continue;
            };
            if play_in(m).and_then(play_out) != Some(how) {
                if played.contains(&slot) {
                    return Err(refused(ERR_ONE_WAY));
                }
                out.plays.insert(slot, how);
            }
        }
        Ok(out)
    }

    /// Replace the macros with `slots` (an empty one is none), except one
    /// made in another program that the app's steps can't express: it stays,
    /// and a slot that asks to replace it is refused. A macro keeps its way
    /// to play; a new one plays as the keys want it that have it already, or
    /// once. Keys that played a macro that is gone get back what the factory
    /// gave them, as the page says. `base`: [`AaContents::macros_source`].
    pub fn write_macros_from(&mut self, slots: &[Vec<MacroStep>], base: Option<&str>) -> Result<(), Error> {
        self.fresh(base, Self::macros_source, ERR_MACROS_CHANGED)?;
        self.settle_halfway()?;
        let Some(s) = self.snapshot() else { return Err(refused("the keyboard is not read")) };
        if slots.iter().skip(usize::from(s.macro_slots)).any(|m| !m.is_empty()) {
            return Err(refused(format!("this keyboard has room for {} macros", s.macro_slots)));
        }
        let (mut clear, mut write) = (Vec::new(), Vec::new());
        for slot in 0..s.macro_slots {
            let wanted = slots.get(usize::from(slot)).filter(|m| !m.is_empty());
            let record = held_in(&s.macros, slot);
            match (wanted, macro_in(record)) {
                (None, MacroContents::Empty | MacroContents::Fixed(_)) => {}
                (None, MacroContents::Steps(_)) => clear.extend(record.cloned()),
                (Some(_), MacroContents::Fixed(_)) => return Err(refused(macro_elsewhere(slot.into()))),
                (Some(w), MacroContents::Steps(h)) if *w == h => {}
                (Some(w), _) => {
                    let steps = w.iter().map(OwnStep::from_step).collect::<Result<Vec<_>, _>>().map_err(refused)?;
                    let (play, times) = record.map(plays_on).or_else(|| self.wish(slot)).unwrap_or((Play::Times(0), 1));
                    write.push((slot, record.cloned(), NewMacro { steps, play, times }));
                }
            }
        }
        // Those that get shorter first: then there is room at each moment if
        // there is in the end.
        let grows = |(_, held, new): &(u8, Option<MacroRecord>, NewMacro)| {
            new.steps.len() as isize - held.as_ref().map_or(0, |h| h.steps.0.len() as isize / 4)
        };
        write.sort_by_key(grows);
        let keys = self.back_to_default(&clear);
        if !clear.is_empty() || !write.is_empty() {
            self.note_halfway(&clear, &write)?;
            let saved = self.save_parts(move |kb, backup| {
                // All of it is looked at before the first packet.
                kb.check_macros(backup, &clear, &write)?;
                kb.check_keys(backup, &keys)?;
                // The keys first: none plays a macro that is going.
                kb.set_keys(backup, &keys)?;
                for held in &clear {
                    kb.clear_macro(backup, held)?;
                }
                for (slot, held, new) in &write {
                    // Keys may play an empty one: a profile has its keys saved
                    // before its macros. So may a key of an Fn layer or of the
                    // other system, which no page shows.
                    let over = held.as_ref().map_or(Over::Played, Over::Macro);
                    kb.set_macro(backup, *slot, over, new)?;
                }
                Ok(())
            });
            self.settle_after(&saved);
            saved?;
        }
        self.read_back.macros = Some(now_ms());
        Ok(())
    }

    /// What a code does, as the app's records have it.
    fn action_of(&self, s: &SparkSnapshot, code: Code) -> Option<KeyAction> {
        match code.binding() {
            Binding::Action(a) if code.placeable() => Some(a),
            Binding::Macro(slot) => {
                // One that plays an empty slot can still be given another job.
                let wish = || self.wish(slot).and_then(|(play, times)| in_words(play, times));
                let play = held_in(&s.macros, slot).map_or_else(|| wish().or(Some(MacroPlay::Once)), play_in)?;
                Some(KeyAction::Macro { slot, play })
            }
            _ => None,
        }
    }

    /// How a key wants the macro to play that will be in `slot`.
    fn wish(&self, slot: u8) -> Option<(Play, u16)> {
        let on = self.snapshot()?.profile;
        self.wishes.plays.get(&slot).copied().filter(|_| self.wishes.profile == on)
    }

    /// What the keys that play one of `gone` get: the factory's code, where
    /// that is the app's to give.
    fn back_to_default(&self, gone: &[MacroRecord]) -> BTreeMap<u8, Code> {
        let Some(s) = self.snapshot() else { return BTreeMap::new() };
        let system = System::from_byte(s.system).unwrap_or(System::Windows);
        let plays = |code: Code| gone.iter().any(|m| code.binding() == Binding::Macro(m.slot));
        let special = |cell| s.own.iter().any(|k| k.cell == cell && k.has_function());
        let keys = s.real_keys().into_iter().filter(|&cell| s.code(0, cell).is_some_and(plays) && !special(cell));
        keys.filter_map(|cell| Some((cell, s.factory_code(system, 0, cell).filter(|code| !code.is_own())?))).collect()
    }

    /// Note on disk which slots a save is about to change, and to what.
    fn note_halfway(
        &mut self,
        clear: &[MacroRecord],
        write: &[(u8, Option<MacroRecord>, NewMacro)],
    ) -> Result<(), Error> {
        let mut slots: Vec<Halfway> =
            clear.iter().map(|m| Halfway { slot: m.slot, held: Some(m.clone()), gets: None }).collect();
        for (slot, held, new) in write {
            let gets = new.record(*slot).map_err(refused)?;
            slots.push(Halfway { slot: *slot, held: held.clone(), gets: Some(gets) });
        }
        self.note_slots(slots)
    }

    pub(super) fn note_slots(&mut self, slots: Vec<Halfway>) -> Result<(), Error> {
        let Some(profile) = self.snapshot().map(|s| s.profile).filter(|_| !slots.is_empty()) else { return Ok(()) };
        self.halfway.retain(|h| h.profile != profile);
        self.halfway.push(HalfwaySave { record_id: self.target.record_id.clone(), profile, slots });
        self.store_halfway()
    }

    /// [`Self::settle_halfway`] right after `saved`. Not where the channel
    /// broke: what is known is from before then, and the next connection
    /// reads it again.
    pub(super) fn settle_after<T>(&mut self, saved: &Result<T, Error>) {
        if saved.as_ref().is_err_and(Error::is_transport) {
            return;
        }
        if let Err(e) = self.settle_halfway() {
            tracing::warn!("a macro that broke off is not put right yet: {e}");
        }
    }

    /// The macro save that broke off on this profile, if one did.
    pub(super) fn broke_off(&self) -> Option<&HalfwaySave> {
        let on = self.snapshot()?.profile;
        self.halfway.iter().find(|h| h.profile == on)
    }

    /// Put right what a macro save left half written: what was in the slot
    /// before goes back. A slot that is whole, as it was or as it was to be,
    /// stays, and so does what somebody else put there.
    pub(super) fn settle_halfway(&mut self) -> Result<(), Error> {
        let (Some(save), Some(now)) = (self.broke_off().cloned(), self.snapshot().cloned()) else { return Ok(()) };
        let between: Vec<&Halfway> = save.slots.iter().filter(|h| h.left(&now.macros) == Left::Between).collect();
        if !between.is_empty() {
            tracing::warn!(slots = between.len(), "macros were left half written; putting back what was there");
            let mut before = now;
            before.macros.retain(|m| !between.iter().any(|h| h.slot == m.slot));
            before.macros.extend(between.iter().filter_map(|h| h.held.clone()));
            let slots: Vec<u8> = between.iter().map(|h| h.slot).collect();
            self.save(|kb, _| slots.iter().try_for_each(|&slot| kb.restore_macro(&before, slot).map(drop)))?;
        }
        self.halfway.retain(|h| h.profile != save.profile);
        self.store_halfway()
    }

    fn store_halfway(&self) -> Result<(), Error> {
        let dir = self.target.data_dir.as_deref().ok_or_else(|| refused("the app has no data folder"))?;
        kept::put_halfway(dir, self.target.usb, self.kb.info().board, &self.halfway)
            .map_err(|e| Error::Spark(SparkError::NotKept(e.to_string())))
    }

    /// Read everything again, for a page that wants to see what another
    /// program did.
    pub fn reread_contents(&mut self) -> Result<(), Error> {
        self.connect();
        self.reopen_needed()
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
fn wanted(now: &Light, s: &EffectSettings, swatch: Option<u8>, double_lamps: bool) -> kb_core::spark::Result<Light> {
    let held = now.effect.base();
    if s.mode == OFF {
        // The rest stays as the keyboard has it.
        return Ok(Light { effect: Effect::chosen(Base { on: 0, ..chosen(held) })?, palette: now.palette });
    }
    let (colour, palette) =
        if s.rainbow { (0, now.palette) } else { color(&now.palette, held.colour, swatch, s.color)? };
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

/// The number of the colour `rgb`, `swatch` if there is one, and the eight
/// colours with it.
fn color(palette: &Palette, chosen: u8, swatch: Option<u8>, rgb: Rgb) -> kb_core::spark::Result<(u8, Palette)> {
    let numbers = 1..SWATCHES as u8;
    let is_it = |n: u8| palette.0[usize::from(n)].rgb == rgb;
    let chosen = if numbers.contains(&chosen) { chosen } else { 1 };
    let n = swatch.or_else(|| numbers.clone().find(|&n| is_it(n))).unwrap_or(chosen);
    Ok((n, if is_it(n) { *palette } else { palette.with(n, rgb)? }))
}
