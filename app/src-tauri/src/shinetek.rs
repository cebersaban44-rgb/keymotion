//! The app's side of Shinetek's keyboards (AJAZZ AK820 MAX, AK108 V2 and
//! AK820): what the pages and the test guide ask for, in the words of
//! `kb_core::shinetek`, and what has to be remembered because these
//! keyboards can't be asked.
//!
//! * **The light to go back to.** Live light ends with an effect, and the
//!   keyboard doesn't say which one it had, so the driver keeps it
//!   ([`Notes::light`]): the one saved here, the one its owner chose with
//!   the keyboard's own keys (the AK820 MAX says so), or the one they picked
//!   in the guide. Without one no live light starts.
//! * **Painted keys** are gone from view once an effect shows, so after a
//!   live stream they are painted again, and so are those of a save that was
//!   cut off.
//! * **What the guide changed** is noted down before it goes out and put
//!   back by the next connection ([`StDriver::tidy`]), if nothing did before.
//!   Nothing of that goes out by itself: [`StDriver::next_due`] says that
//!   there is something, and the actor decides when (device.rs
//!   `may_put_back`).
//! * **A macro** belongs to the key it is on: the keyboard has no list of
//!   them. The app's macros go onto every key that plays them, and onto those
//!   again when one changes ([`StDriver::write_macros`]). The guide's is put on
//!   Page Down, and what that key did before takes it off.
//! * **Keys** are written one by one, only those that change. None can be
//!   read: one whose write may not have arrived is written again next time.
//! * **The AK820's keys** go all at once, at most twelve that are changed
//!   ([`Notes::table`]), and whatever another program had set is gone with
//!   the first time. The table of the last save is what comes back after the
//!   guide, and after a save that was cut off.
//!
//! These notes are about one model with one firmware version
//! ([`notes_id`]): nothing else tells two of these keyboards apart. Two that
//! are alike in both share them, as they share the app's record of their
//! keys.
//!
//! The effects have numbers of their own in the app ([`effects_from`]), so
//! that a profile made on another keyboard never starts one of them, nor
//! the other way round.

use crate::alert_lights::Cost;
use crate::driver::{Error, Held, OwnLights, Result};
use crate::dto::{hex, parse_hex, ColorRow, DeviceReport, EffectRequest, OwnColors, OwnEffect, ReportedScreen};
use crate::guide::{GuideAnswer, GuideLight, LightChange, LightTrial, Steps, Unread};
use crate::settings;
use kb_core::keymap::LayerMap;
use kb_core::shinetek::{
    Board, CodecError, Dialect, Journal, Keyboard, LeftOpen, Light, Link, MacroKey, Shown, StError,
};
use kb_devices::Protocol;
use kb_features::UnlockStep;
use kb_protocol::shinetek::light::{Colors, EffectSpec, GRADIENTS, MAX_STEP, PALETTE, RAINBOW};
use kb_protocol::shinetek::{keys, macros, paint, table, FN_KEY};
use kb_protocol::sonix::keymap::{KeyAction, Layer, MacroPlay};
use kb_protocol::sonix::macros::{MacroStep, StepKind};
use kb_protocol::sonix::{scale_to_level, EffectSettings, Rgb, MAX_LEVEL};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The app's number of an effect is the maker's (from 1) and this: 201 to
/// 220 on the two boards with colours, which share their numbers and names;
/// 221 to 240 on the AK820, whose maker counts other effects. Other families
/// know no such numbers and refuse them.
const fn effects_from(board: Board) -> u8 {
    match board.dialect() {
        Dialect::Ff02 => 200,
        Dialect::Ff01 => 220,
    }
}

/// Live light needs a light to go back to.
pub const NO_LIGHT_YET: &str = "no live lights yet: the light to go back to is not known, save an effect first";
/// A stream that ended by itself is not opened again at once.
const LIVE_RESTS: &str = "live lights rest on this keyboard for now";
const NO_LIVE: &str = "this keyboard has no live lights";
const OTHER_COLOR: &str = "this keyboard's effects have eight fixed colors, and this is none of them";
const OTHER_KEY: &str = "on this keyboard a key can become another key or a media key, nothing else";
const MACRO_PLAYS: &str = "on this keyboard a macro plays once or so many times, nothing else";
const MACRO_KEYS: &str = "on this keyboard a macro presses keys only, no mouse buttons";
const ONLY_A_KEY: &str = "on this keyboard a key can become another key, nothing else";
const CUT_TABLE: &str = "the list of changed keys was cut off, and the cable has to be out once before more is sent";
const BASE_ONLY: &str = "on this keyboard only the keys without Fn can be changed";

/// After a stream that failed, no new one is opened before this.
const LIVE_REST: Duration = Duration::from_secs(30);
/// What was left behind and couldn't be put back is tried again after this.
const TIDY_AGAIN: Duration = Duration::from_secs(30);

/// Folder of the notes in the data folder, and their version.
const FOLDER: &str = "shinetek";
const VERSION: u32 = 1;

/// The guide's colour for single keys: seen at once next to any effect.
const ORANGE: Rgb = [254, 90, 0];
/// Keys by their codes: the guide's Q, W, E, Esc and Page Down, and Pause.
const QWE: [u8; 3] = [0x14, 0x1A, 0x08];
const ESC: u8 = 0x29;
const PAGE_DOWN: u8 = 0x4E;
const PAUSE: u8 = 0x48;
/// What the guide's macro types (`KindGuide.tsx` waits for it).
const WORD: &str = "keymotion";

/// The guide's steady light after the effect `old`: 7 on the boards with
/// colours, which then tell the two apart, and 1 on the AK820. It has none,
/// so after a 1 another effect takes its place.
const fn steady_effect(board: Board, old: u8) -> u8 {
    match (board.dialect(), old) {
        (Dialect::Ff02, _) => 7,
        (Dialect::Ff01, 1) => 3,
        (Dialect::Ff01, _) => 1,
    }
}
/// Colour numbers of the guide's steady light.
const BLUE: u8 = 2;
const YELLOW: u8 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NotedLight {
    effect: u8,
    brightness: u8,
    speed: u8,
    reversed: bool,
    color: u8,
    /// The keyboard said so, or it was set here; else picked from a list.
    exact: bool,
}

impl NotedLight {
    fn new(l: Light, exact: bool) -> Self {
        Self { effect: l.effect, brightness: l.brightness, speed: l.speed, reversed: l.reversed, color: l.color, exact }
    }

    fn light(self) -> Light {
        Light {
            effect: self.effect,
            brightness: self.brightness,
            speed: self.speed,
            reversed: self.reversed,
            color: self.color,
        }
    }
}

/// The media keys a key can become, as the pages know them.
pub const MEDIA_KEYS: [u16; MEDIA.len()] = {
    let mut usages = [0; MEDIA.len()];
    let mut i = 0;
    while i < usages.len() {
        usages[i] = MEDIA[i].0;
        i += 1;
    }
    usages
};

/// The keys of the app's list that a key can't become, F13 and up aside: the
/// one next to Enter on European keyboards, which these boards don't have.
pub const NO_TARGETS: [u8; 1] = [0x32];

/// What a key does, as it is written onto it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Does {
    /// It is the key with this code: another one, or itself.
    Acts(u8),
    /// It plays a macro: each step's key, whether that goes down, and the
    /// wait after it in milliseconds.
    Plays { times: u8, steps: Vec<(u8, bool, u32)> },
}

impl Does {
    /// The way of writing it takes.
    fn way(&self) -> UnlockStep {
        match self {
            Self::Acts(_) => UnlockStep::Keymap,
            Self::Plays { .. } => UnlockStep::Macros,
        }
    }
}

/// A key that acts as another, or plays a macro, for the guide's sake.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct TriedKey {
    key: u8,
    /// What it goes back to: itself, or what the app had it do.
    back: Does,
    /// It plays the guide's macro until then.
    #[serde(default)]
    plays: bool,
}

/// What the guide has put back, for an owner who doesn't see it: the same can
/// be sent once more until the guide ends, something is saved or a light is
/// chosen on the keyboard.
#[derive(Debug, Clone, Default)]
struct Again {
    light: bool,
    key: Option<TriedKey>,
    /// A macro was put on the key on this connection, and no command to take
    /// it off has gone out since: the first one alone is what a save of keys
    /// sends.
    put: bool,
    /// The AK820's whole table.
    table: bool,
}

/// What is known about one keyboard because it happened here.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Notes {
    /// The light it has when nothing of ours shows.
    light: Option<NotedLight>,
    /// Colours painted over it, as sent.
    painted: Option<Vec<(u8, Rgb)>>,
    /// Colours on their way to the keyboard, until all of them are there.
    painting: Option<Vec<(u8, Rgb)>>,
    /// Something else shows now, of the guide's or of a live stream's:
    /// [`Self::light`] has to come back, with [`Self::painted`] over it.
    trying_light: bool,
    /// The guide's lights since then. The keyboard may say them back at any
    /// time, to a later connection too: none of them is its owner's choice.
    tried: Vec<NotedLight>,
    tried_key: Option<TriedKey>,
    /// Keys (by their codes) whose last write may not have arrived.
    unsure_keys: BTreeSet<u8>,
    /// The guide's macro was put on Page Down, and nobody has seen that it is
    /// gone again ([`StDriver::macro_gone`]), whatever was sent for that.
    macro_unseen: bool,
    /// Keys a save with macros is at, and what the app's record says they do.
    /// A macro goes out in three parts: cut off in between, half of one could
    /// leave a key pressed. So the record's goes back onto all of them, as if
    /// the save had never begun.
    keys_back: Vec<(u8, Does)>,
    /// The AK820's changed keys, by their codes, as last saved from here.
    /// `None`: never, so what the keyboard holds is another program's or
    /// nothing. Pairs, not a map: the file these notes are kept in
    /// (settings.rs, flattened) reads no numbers back as names.
    table: Option<Vec<(u8, u8)>>,
    /// It has another table than that, or may have: the guide's, or one that
    /// didn't go out whole.
    table_tried: bool,
    /// A table was begun and not seen to go out whole. The next one closes it
    /// first (`kb_core::shinetek::Keyboard::write_table`).
    table_cut: bool,
    /// What its owner saw in the guide of the two light packets of a live
    /// stream ([`StDriver::light_answer`]); `None`: not tried.
    trials: LightTrials,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct LightTrials {
    /// Its own light comes back by itself once the frames stop: nothing has
    /// to be sent for that.
    returns: Option<bool>,
    /// It has its own light after it was without power in the middle of a
    /// stream: what opens one is not kept.
    kept: Option<bool>,
}

impl Notes {
    fn has_to_be_put_back(&self) -> bool {
        self.trying_light || self.tried_key.is_some() || !self.keys_back.is_empty() || self.table_tried
    }

    /// The light from before shows again, or another that its owner chose.
    fn nothing_tried(&mut self) {
        self.trying_light = false;
        self.tried.clear();
    }
}

/// The name the notes about a keyboard go by: its record id and its
/// firmware version, so that one never gets the light of another that says
/// it is a different one.
pub fn notes_id(record_id: &str, firmware: Option<u16>) -> String {
    match firmware {
        Some(version) => format!("{record_id}@{version:04x}"),
        None => record_id.to_string(),
    }
}

/// The notes' file and the journal of `kb_core::shinetek` for one keyboard.
fn files(notes_id: &str) -> (String, String) {
    (format!("{notes_id}.json"), format!("{notes_id}.open.json"))
}

/// Whether an earlier connection left something behind on this keyboard: it
/// is opened for that, and for nothing else.
pub fn left_behind(data_dir: &Path, notes_id: &str) -> bool {
    let dir = data_dir.join(FOLDER);
    let (notes, journal) = files(notes_id);
    dir.join(journal).exists() || settings::load::<Notes>(&dir, &notes, VERSION).is_some_and(|n| n.has_to_be_put_back())
}

/// [`StDriver::macro_unseen`], while the keyboard isn't open.
pub fn macro_unseen(data_dir: &Path, notes_id: &str) -> bool {
    let (notes, _) = files(notes_id);
    settings::load::<Notes>(&data_dir.join(FOLDER), &notes, VERSION).is_some_and(|n| n.macro_unseen)
}

/// Where [`StDriver::new`]'s keyboard notes down what is open.
pub fn journal(data_dir: Option<&Path>, notes_id: &str) -> Journal {
    data_dir.map_or_else(Journal::none, |d| Journal::at(d.join(FOLDER).join(files(notes_id).1)))
}

/// The light `s` asks for, on `board`. The app's 0 is the lowest level, as
/// everywhere else.
fn light_of(board: Board, s: &EffectSettings) -> Result<Light> {
    let effect = s.mode.saturating_sub(effects_from(board));
    if s.direction > 1 {
        return Err(
            StError::Invalid(CodecError::Range { field: "direction", value: s.direction, min: 0, max: 1 }).into()
        );
    }
    let wanted = Light {
        effect,
        brightness: s.brightness.max(1),
        speed: s.speed.max(1),
        reversed: s.direction == 1,
        color: RAINBOW,
    };
    // Whether it has colours at all is the board's to say.
    let light = wanted.fitted(board).map_err(StError::from)?;
    let colors = board.effects().iter().find(|e| e.effect == effect).map(|e| e.colors);
    if s.rainbow || colors == Some(Colors::None) {
        return Ok(light);
    }
    let color = PALETTE.iter().position(|c| *c == s.color).ok_or_else(|| Error::Refused(OTHER_COLOR.into()))?;
    Ok(Light { color: color as u8, ..light })
}

/// The app's numbers of these boards' effects.
pub const fn is_own_effect(mode: u8) -> bool {
    matches!(mode, 201..=240)
}

/// `s` as one of the boards takes it, a knob the effect lacks left out.
pub fn as_taken(s: &EffectSettings) -> Option<EffectSettings> {
    Board::ALL.into_iter().find_map(|board| Some(settings_of(board, light_of(board, s).ok()?)))
}

/// What the pages offer for the lights of the board with these USB ids: its
/// maker's effects and the knobs each of them has. The eighth colour and the
/// eighth fade are [`RAINBOW`]; the board with lights of one colour has none.
pub fn own_lights((vid, pid): (u16, u16)) -> Option<OwnLights> {
    let board = Board::from_usb(vid, pid)?;
    let effect = |e: &EffectSpec| OwnEffect {
        mode: effects_from(board) + e.effect,
        name: None,
        speed: e.speed,
        direction: e.direction,
        colors: match e.colors {
            Colors::None => OwnColors::None,
            Colors::Palette => OwnColors::Row,
            Colors::Gradients => OwnColors::Fades,
        },
    };
    let (colors, fades) = (PALETTE.map(hex).to_vec(), GRADIENTS.map(|ends| ends.map(hex)).to_vec());
    Some(OwnLights {
        effects: board.effects().iter().map(effect).collect(),
        colors: (board.dialect() == Dialect::Ff02).then_some(ColorRow { colors, fades, change: false }),
        tells: kb_core::shinetek::tells_its_light(board),
    })
}

/// [`StDriver::alert_cost`] of the board with these USB ids, before its owner
/// tried anything.
pub fn alert_cost((vid, pid): (u16, u16)) -> Option<Cost> {
    let board = Board::from_usb(vid, pid).filter(|b| b.dialect() == Dialect::Ff02)?;
    Some(Cost(2 * u32::from(board.repeats())))
}

/// `light` as the pages know it. A light without a colour of its own (the
/// rainbow, an effect that has none) says white.
fn request_of(board: Board, light: Light) -> EffectRequest {
    settings_of(board, light).into()
}

fn settings_of(board: Board, light: Light) -> EffectSettings {
    EffectSettings {
        mode: effects_from(board) + light.effect,
        color: PALETTE.get(usize::from(light.color)).copied().unwrap_or([255; 3]),
        rainbow: light.color == RAINBOW,
        brightness: light.brightness,
        speed: light.speed,
        direction: u8::from(light.reversed),
    }
}

/// What the maker calls a media key, for the consumer usage the app has.
const MEDIA: [(u16, u8); 18] = [
    (0x0183, 0xE8),
    (0x00EA, 0xE9),
    (0x00E9, 0xEA),
    (0x00E2, 0xEB),
    (0x00B7, 0xEC),
    (0x00B6, 0xED),
    (0x00CD, 0xEE),
    (0x00B5, 0xEF),
    (0x018A, 0xF0),
    (0x0223, 0xF1),
    (0x0192, 0xF2),
    (0x0224, 0xF3),
    (0x0225, 0xF4),
    (0x0226, 0xF5),
    (0x0227, 0xF6),
    (0x0221, 0xF7),
    (0x022A, 0xF8),
    (0x0194, 0xF9),
];

/// `word` (small letters) as the keys of an English keyboard type it.
fn typed(word: &str) -> Vec<MacroKey> {
    let press = |c: u8| [true, false].map(|down| MacroKey { key: 0x04 + (c - b'a'), down, wait_ms: 20 });
    word.bytes().flat_map(press).collect()
}

/// What `action` is on the key `own` of `board`, with the app's `macros` by
/// their slots: the keyboard has none, a macro goes onto each key that plays
/// it. Until a slot has steps, its keys are themselves.
fn does_of(board: Board, own: u8, action: KeyAction, macros: &[Vec<MacroStep>]) -> Result<Does> {
    let KeyAction::Macro { slot, play } = action else {
        return code_of(own, action).map(Does::Acts);
    };
    let times = match play {
        MacroPlay::Once => 1,
        MacroPlay::Times(n) => n,
        MacroPlay::Toggle | MacroPlay::WhileHeld => return Err(Error::Refused(MACRO_PLAYS.into())),
    };
    let steps = macros.get(usize::from(slot)).map(Vec::as_slice).unwrap_or_default();
    if steps.is_empty() {
        return Ok(Does::Acts(own));
    }
    plays(board, own, times, steps)
}

/// The macro of `steps` on the key `own`, if `board` can play it.
fn plays(board: Board, own: u8, times: u8, steps: &[MacroStep]) -> Result<Does> {
    let step = |s: &MacroStep| match s.kind {
        StepKind::KeyDown => Ok((s.code, true, s.delay_ms.into())),
        StepKind::KeyUp => Ok((s.code, false, s.delay_ms.into())),
        StepKind::MouseDown | StepKind::MouseUp => Err(Error::Refused(MACRO_KEYS.into())),
    };
    let steps = steps.iter().map(step).collect::<Result<Vec<_>>>()?;
    macros::assign(board, own, times, &macro_keys(&steps)).map_err(StError::from)?;
    Ok(Does::Plays { times, steps })
}

fn macro_keys(steps: &[(u8, bool, u32)]) -> Vec<MacroKey> {
    steps.iter().map(|&(key, down, wait_ms)| MacroKey { key, down, wait_ms }).collect()
}

/// The code that makes the key `own` do `action`.
fn code_of(own: u8, action: KeyAction) -> Result<u8> {
    let code = match action {
        KeyAction::Default => return Ok(own),
        KeyAction::Key { mods: 0, code } => Some(code),
        // A modifier on its own.
        KeyAction::Key { mods, code: 0 } if mods.is_power_of_two() => Some(0xE0 + mods.trailing_zeros() as u8),
        KeyAction::Consumer(usage) => MEDIA.iter().find(|(u, _)| *u == usage).map(|(_, code)| *code),
        KeyAction::Key { .. }
        | KeyAction::Disabled
        | KeyAction::Mouse(_)
        | KeyAction::Wheel { .. }
        | KeyAction::Macro { .. } => None,
    };
    match code {
        Some(c) if c == own || keys::is_target(c) => Ok(c),
        // A key, but none the boards can send.
        Some(c) => Err(StError::Invalid(CodecError::Target(c)).into()),
        None => Err(Error::Refused(OTHER_KEY.into())),
    }
}

/// One Shinetek keyboard on an open channel.
pub struct StDriver {
    kb: Keyboard,
    protocol: Protocol,
    /// The notes' folder and file.
    file: Option<(PathBuf, String)>,
    notes: Notes,
    /// The light its owner chose on the keyboard, until this side has it show
    /// another.
    picked: Option<Light>,
    /// One was chosen there and the guide hasn't been told: it may be what
    /// [`Steps::listen`] waits for.
    untold: bool,
    /// The light was changed on the keyboard during this stream: nothing
    /// goes over it until the next one.
    yields: bool,
    no_live_before: Option<Instant>,
    no_tidy_before: Option<Instant>,
    again: Again,
    /// What is to be put back was left by an earlier connection: that comes
    /// before anything else.
    from_before: bool,
    /// The AK820's table got stuck again when it was to be put back: nothing
    /// more goes out until its cable was out. Its keeper (device.rs) tells a
    /// new connection, which can't know.
    gave_up: bool,
    was_reset: bool,
}

impl StDriver {
    /// Nothing is sent here; what an earlier connection left behind is put
    /// back when the actor comes to it ([`Self::next_due`]), or before the
    /// first step of the guide's.
    pub fn new(mut kb: Keyboard, protocol: Protocol, notes_id: &str, data_dir: Option<&Path>) -> Self {
        let file = data_dir.map(|d| (d.join(FOLDER), files(notes_id).0));
        let mut notes: Notes =
            file.as_ref().and_then(|(dir, file)| settings::load(dir, file, VERSION)).unwrap_or_default();
        if kb.left_open() != Some(LeftOpen::Painting) {
            // Not one packet of them went out.
            notes.painting = None;
        }
        for light in &notes.tried {
            kb.expect(light.light());
        }
        Self {
            from_before: kb.left_open().is_some() || notes.has_to_be_put_back(),
            kb,
            protocol,
            file,
            notes,
            picked: None,
            untold: false,
            yields: false,
            no_live_before: None,
            no_tidy_before: None,
            again: Again::default(),
            gave_up: false,
            was_reset: false,
        }
    }

    /// See [`Self::gave_up`]: whether this connection did.
    pub fn gave_up(&self) -> bool {
        self.gave_up
    }

    /// An earlier connection did, and the cable was not out since.
    pub fn give_up(&mut self) {
        self.gave_up = self.notes.table_cut;
    }

    pub fn protocol(&self) -> Protocol {
        self.protocol
    }

    /// Packets that change something on the keyboard, sent so far.
    pub fn pages_sent(&self) -> u64 {
        self.kb.writes_sent()
    }

    /// Change the notes, on disk first: an error means don't send what they
    /// are about.
    fn note(&mut self, change: impl FnOnce(&mut Notes)) -> Result<()> {
        let mut notes = self.notes.clone();
        change(&mut notes);
        if notes != self.notes {
            self.save(&notes)?;
            self.notes = notes;
        }
        Ok(())
    }

    /// [`Self::note`] about what has happened already, and is so whether or
    /// not it can be written down.
    fn note_done(&mut self, change: impl FnOnce(&mut Notes)) {
        let mut notes = self.notes.clone();
        change(&mut notes);
        if notes != self.notes {
            if let Err(e) = self.save(&notes) {
                tracing::warn!("{e}");
            }
            self.notes = notes;
        }
    }

    fn save(&self, notes: &Notes) -> Result<()> {
        if let Some((dir, file)) = &self.file {
            settings::save(dir, file, VERSION, notes)
                .map_err(|e| StError::NoJournal(format!("notes not saved: {e}")))?;
        }
        Ok(())
    }

    /// Take in what came back from `kb`, and what its owner chose on the
    /// keyboard meanwhile.
    fn check<T>(&mut self, r: std::result::Result<T, StError>) -> Result<T> {
        if matches!(r, Err(StError::Reset)) {
            tracing::info!("the keyboard was reset to its factory state; what was known about it is forgotten");
            // What kind of keyboard it is hasn't changed.
            self.note_done(|n| *n = Notes { trials: n.trials, ..Notes::default() });
            self.picked = None;
            self.again = Again::default();
            self.was_reset = true;
            return Ok(r?);
        }
        for light in self.kb.take_heard() {
            self.hears(light);
        }
        if matches!(r, Err(StError::LiveEnded)) {
            // Whatever heard it: a frame, or a question in between.
            self.yields = true;
        }
        Ok(r?)
    }

    /// The keyboard says that its light was changed, to `light`. That one
    /// then stays. Painted keys or something unknown never get here: a light
    /// that could be set again is not given up for one that couldn't.
    fn hears(&mut self, light: Light) {
        if self.notes.trying_light || self.kb.left_open().is_some() {
            let old = self.notes.light.map(NotedLight::light);
            let alike = |a: Light| (a.effect, a.color) == (light.effect, light.color);
            // The guide's light, made brighter or faster on the keyboard, or
            // said back in other words. Where only that tells it from the old
            // one, somebody did choose it.
            let tried = self.notes.tried.iter().any(|t| alike(t.light())) && !old.is_some_and(alike);
            if tried || old == Some(light) {
                return;
            }
        }
        self.picked = Some(light);
        self.untold = true;
        self.chosen(light);
    }

    /// `light` is the one the keyboard has from now on. Colours on their way
    /// into it ([`Notes::painting`]) have an end of their own
    /// ([`Self::close_left`]).
    fn chosen(&mut self, light: Light) {
        self.again.light = false;
        self.note_done(|n| {
            n.light = Some(NotedLight::new(light, true));
            n.painted = None;
            n.nothing_tried();
        });
    }

    /// Have `send` change the light, but not over one its owner chose on the
    /// keyboard meanwhile: `false`, nothing went out, and that one is noted.
    fn unless_chosen(&mut self, send: impl Fn(&mut Keyboard) -> std::result::Result<(), StError>) -> Result<bool> {
        let before = self.picked.take();
        // What it says can also be news of no choice ([`Self::hears`]).
        for _ in 0..3 {
            let r = send(&mut self.kb);
            let news = matches!(r, Err(StError::Chosen));
            let r = self.check(r);
            if self.picked.is_some() {
                return Ok(false);
            }
            if !news {
                if r.is_err() {
                    self.picked = before;
                }
                return r.map(|()| true);
            }
        }
        Err(Error::NotNow)
    }

    /// Whether the keyboard was reset to its factory state since the last
    /// time this was asked: the app's records of it say nothing any more.
    pub fn take_reset(&mut self) -> bool {
        std::mem::take(&mut self.was_reset)
    }

    /// [`Self::unless_chosen`]: an effect.
    fn set(&mut self, light: Light) -> Result<bool> {
        self.mend_table()?;
        self.unless_chosen(|kb| kb.set_light_unless_chosen(light))
    }

    /// [`Self::unless_chosen`]: painted keys.
    fn paint(&mut self, colors: &[(u8, Rgb)]) -> Result<bool> {
        self.unless_chosen(|kb| kb.paint_unless_chosen(colors))
    }

    /// The light from before, with the painted keys over it where there were
    /// any. `false`: its owner has chosen another, and that one stays.
    fn bring_back(&mut self) -> Result<bool> {
        let light = self.notes.light.map(NotedLight::light);
        // It may show already: the live mode ends with it.
        if let Some(light) = light.filter(|l| self.kb.last_set() != Some(Shown::Effect(*l))) {
            if !self.set(light)? {
                return Ok(false);
            }
        }
        if let Some(painted) = self.notes.painted.clone() {
            if !self.paint(&painted)? {
                return Ok(false);
            }
        }
        self.note_done(Notes::nothing_tried);
        Ok(true)
    }

    /// What has to be put back, by the steps that changed it, while no stream
    /// runs that will.
    pub fn left(&self) -> Vec<UnlockStep> {
        let mut left = Vec::new();
        if self.kb.is_live() {
            return left;
        }
        if self.kb.left_open().is_some() || self.notes.trying_light {
            left.push(UnlockStep::Effect);
            if self.notes.painted.is_some() || self.notes.painting.is_some() {
                left.push(UnlockStep::PerKey);
            }
        }
        let tried = self.notes.tried_key.iter().map(|t| &t.back);
        for does in tried.chain(self.notes.keys_back.iter().map(|(_, does)| does)) {
            if !left.contains(&does.way()) {
                left.push(does.way());
            }
        }
        if self.notes.table_tried {
            left.push(UnlockStep::Keymap);
        }
        left
    }

    /// [`Self::left`] of the guide's and of live lights, by what was changed
    /// and not by what the way back is written with: the guide's macro goes
    /// again as a key does. A save that broke off was said when it did.
    pub fn changed(&self) -> Vec<UnlockStep> {
        let lights = self.left().into_iter().filter(|s| matches!(s, UnlockStep::Effect | UnlockStep::PerKey));
        let key = |t: &TriedKey| if t.plays { UnlockStep::Macros } else { UnlockStep::Keymap };
        let table = self.notes.table_tried.then_some(UnlockStep::Keymap);
        lights.chain(self.notes.tried_key.iter().filter(|_| !self.kb.is_live()).map(key)).chain(table).collect()
    }

    /// The way of writing that gives Page Down back after the guide's key or
    /// macro step.
    pub fn page_down_goes_by(&self, held: &Held) -> UnlockStep {
        self.does_now(PAGE_DOWN, held).map_or(UnlockStep::Keymap, |does| does.way())
    }

    /// Painted keys come back with the light.
    pub fn paints_again(&self) -> bool {
        self.notes.painted.is_some()
    }

    /// The live mode is open on the keyboard now.
    pub fn live_open(&self) -> bool {
        self.kb.is_live()
    }

    /// Worth hearing now and then ([`Self::hear`]). Every frame of a live
    /// light does that anyway.
    pub fn speaks(&self) -> bool {
        self.tells_its_light() && !self.kb.is_live()
    }

    /// Hear what its owner chose on the keyboard meanwhile. Nothing is sent.
    /// Often enough, so that a light is known for a choice that was sent from
    /// here long ago: what was sent is forgotten only when all that waited has
    /// been read (`kb_core::shinetek::ECHO`).
    pub fn hear(&mut self) -> Result<()> {
        let r = self.kb.hear();
        self.check(r)
    }

    /// Close what an earlier connection left open: any effect does.
    fn close_left(&mut self) -> Result<()> {
        while let Some(open) = self.kb.left_open() {
            let picked = self.picked;
            let light = match (picked, open) {
                // Its owner chose that one meanwhile, and it stays.
                (Some(light), _) => light,
                // The light the live mode was opened with is the surer one.
                (None, LeftOpen::Live(light)) => light,
                (None, LeftOpen::Painting) => {
                    // Half a table of colours: a save's are painted again,
                    // the guide's are over.
                    self.note(|n| {
                        n.painted = n.painting.take().or(n.painted.take());
                        n.trying_light = true;
                    })?;
                    self.notes.light.map_or(Light::FACTORY, NotedLight::light)
                }
            };
            // Else another was chosen right now: that one then.
            if self.set(light)? {
                if picked.is_some() {
                    self.note_done(|n| n.painting = None);
                }
                tracing::info!(?open, "a light left open by an earlier connection is closed");
            }
        }
        Ok(())
    }

    /// Put back what an earlier connection, the guide or a live stream left
    /// behind.
    fn tidy(&mut self) -> Result<()> {
        if self.tells_its_light() && (self.kb.left_open().is_some() || self.notes.trying_light) {
            // A light chosen on the keyboard since then is the one that stays.
            let r = self.kb.status();
            self.check(r)?;
        }
        self.mend_table()?;
        self.close_left()?;
        if self.notes.trying_light {
            self.bring_back()?;
        }
        if let Some(t) = self.notes.tried_key.clone() {
            self.write_key(t.key, &t.back)?;
            self.note_done(|n| n.tried_key = None);
        }
        while let Some((key, does)) = self.notes.keys_back.first().cloned() {
            self.write_key(key, &does)?;
            self.note_done(|n| {
                n.keys_back.remove(0);
            });
        }
        if self.notes.table_tried {
            self.table_back()?;
        }
        self.from_before = false;
        Ok(())
    }

    pub fn next_due(&self) -> Option<Instant> {
        // While the guide shows something the actor asks for none of this
        // (device.rs `driver_due`).
        (!self.gave_up && !self.left().is_empty()).then(|| self.no_tidy_before.unwrap_or_else(Instant::now))
    }

    pub fn run_due(&mut self) -> Result<()> {
        let r = self.tidy();
        self.no_tidy_before = r.is_err().then(|| Instant::now() + TIDY_AGAIN);
        r
    }

    /// The light it shows, on the board that tells it: one chosen with its
    /// own keys too. `None` while single keys are painted, or the guide shows
    /// one of its own.
    pub fn effect_now(&self) -> Option<EffectSettings> {
        let light = self.notes.light.filter(|l| l.exact && self.tells_its_light())?;
        let other = self.notes.painted.is_some() || self.notes.painting.is_some() || self.notes.trying_light;
        (!other).then(|| settings_of(self.kb.board(), light.light()))
    }

    pub fn apply_effect(&mut self, s: &EffectSettings) -> Result<()> {
        let light = light_of(self.kb.board(), s)?;
        self.mend_table()?;
        // What is saved here goes over everything.
        let r = self.kb.set_light(light);
        self.check(r)?;
        self.picked = None;
        self.no_live_before = None;
        // A key that is still to be put back has its own turn.
        self.chosen(light);
        self.note_done(|n| n.painting = None);
        Ok(())
    }

    /// The colours are dimmed here: the keyboard has no level for them.
    pub fn apply_per_key(&mut self, colors: Vec<(u8, Rgb)>, brightness: u8) -> Result<()> {
        self.has("colours of its own for each key")?;
        let level = brightness.clamp(1, MAX_LEVEL);
        let colors: Vec<(u8, Rgb)> =
            colors.into_iter().map(|(led, c)| (led, c.map(|v| scale_to_level(v, level)))).collect();
        self.again = Again::default();
        // All of it is looked at before anything goes out or is forgotten.
        paint::store(self.kb.board(), &colors).map_err(StError::from)?;
        self.close_live()?;
        self.close_left()?;
        // The old ones are lost with the first packet: cut off, these are
        // painted again by the next connection.
        self.note(|n| n.painting = Some(colors.clone()))?;
        let r = self.kb.paint(&colors);
        let painted = self.check(r);
        if matches!(&painted, Err(e) if !e.is_transport()) {
            // Not one packet of them went out.
            self.note_done(|n| n.painting = None);
        }
        painted?;
        self.picked = None;
        self.note_done(|n| {
            n.painted = n.painting.take();
            n.nothing_tried();
        });
        Ok(())
    }

    /// The AK820's save: every key that is changed, and with it the end of
    /// whatever else had been set on the keyboard.
    fn write_all_keys(&mut self, map: &LayerMap, held: &mut Held) -> Result<()> {
        let mut keys = BTreeMap::new();
        for (led, key) in self.kb.board().leds().filter(|&(_, key)| key != FN_KEY) {
            let code = code_of(key, map.get(&led).copied().unwrap_or(KeyAction::Default))
                .ok()
                .filter(|&c| table::is_target(c))
                .ok_or_else(|| Error::Refused(ONLY_A_KEY.into()))?;
            if code != key {
                keys.insert(key, code);
            }
        }
        if self.saved_table().as_ref() != Some(&keys) || self.notes.table_tried {
            self.again = Again::default();
            self.write_table(&keys, Some(held))?;
            self.keeps_table(&keys);
        }
        held.keys = map.clone();
        Ok(())
    }

    /// The AK820's keys as last saved from here ([`Notes::table`]).
    fn saved_table(&self) -> Option<BTreeMap<u8, u8>> {
        self.notes.table.as_ref().map(|keys| keys.iter().copied().collect())
    }

    /// The same by the app's record, for when these notes were lost; `None`:
    /// that has none either.
    fn recorded_table(&self, held: &Held) -> Option<BTreeMap<u8, u8>> {
        let code = |led: u8, key: u8| {
            let code = code_of(key, *held.keys.get(&led)?).ok()?;
            (code != key && table::is_target(code)).then_some((key, code))
        };
        let keys = self.kb.board().leds().filter(|&(_, key)| key != FN_KEY);
        let keys: BTreeMap<u8, u8> = keys.filter_map(|(led, key)| code(led, key)).take(table::MOST).collect();
        (!keys.is_empty()).then_some(keys)
    }

    /// Nothing else goes to the AK820 into a table that was cut off: its
    /// packets would be taken for the rest of it. So that is closed first, and
    /// the saved one sent whole.
    fn mend_table(&mut self) -> Result<()> {
        if self.notes.table_cut {
            self.table_back()?;
        }
        Ok(())
    }

    /// `keys` went out whole, and are the ones it has from now on.
    fn keeps_table(&mut self, keys: &BTreeMap<u8, u8>) {
        self.note_done(|n| {
            n.table = Some(keys.iter().map(|(&key, &code)| (key, code)).collect());
            n.table_tried = false;
        });
    }

    /// Send the AK820 `keys` as its whole table. Until somebody says
    /// otherwise, they are not the ones it keeps ([`Notes::table_tried`]).
    fn write_table(&mut self, keys: &BTreeMap<u8, u8>, held: Option<&Held>) -> Result<()> {
        if self.gave_up {
            return Err(Error::Refused(CUT_TABLE.into()));
        }
        let before = (self.notes.table.clone(), self.notes.table_tried, self.notes.table_cut);
        let (cut, known) = (before.2, before.0.is_some());
        let recorded = held.filter(|_| !known).and_then(|held| self.recorded_table(held));
        // On disk first: the next connection has to know, should this one end
        // in the middle.
        self.note(|n| {
            if let Some(keys) = recorded {
                n.table = Some(keys.into_iter().collect());
            }
            n.table_tried = true;
            n.table_cut = true;
        })?;
        let sent = self.kb.write_table(keys, cut);
        match &sent {
            Ok(()) => self.note_done(|n| n.table_cut = false),
            // Not one packet went out: all is as it was.
            Err(e) if !e.touched => self.note_done(|n| (n.table, n.table_tried, n.table_cut) = before),
            Err(_) => {}
        }
        self.check(sent.map_err(|e| e.why))
    }

    /// The table of the last save again, or an empty one: every key its own.
    /// If that gets stuck as well, no more is sent ([`Self::gave_up`]).
    fn table_back(&mut self) -> Result<()> {
        let keys = self.saved_table().unwrap_or_default();
        let sent = self.write_table(&keys, None);
        self.gave_up |= self.notes.table_cut && matches!(&sent, Err(e) if e.is_stalled());
        sent?;
        self.keeps_table(&keys);
        Ok(())
    }

    fn write_key(&mut self, key: u8, does: &Does) -> Result<()> {
        let r = match does {
            Does::Acts(code) => self.kb.assign_key(key, *code),
            Does::Plays { times, steps } => self.kb.assign_macro(key, *times, &macro_keys(steps)),
        };
        self.check(r)
    }

    /// What the app's record says `key` does.
    fn does_now(&self, key: u8, held: &Held) -> Result<Does> {
        let action = held.keys.get(&self.led_of(key)?).copied().unwrap_or(KeyAction::Default);
        does_of(self.kb.board(), key, action, &held.macros)
    }

    /// Make the base layer what `map` says. `held` is what the app's record
    /// says it holds; only keys that differ are written, and its keys follow
    /// one by one, also when it ends in an error. A reset to the factory
    /// state in between empties it.
    pub fn apply_keymap(&mut self, layer: Layer, map: &LayerMap, held: &mut Held) -> Result<()> {
        let written = self.write_keys(layer, map, held);
        if self.was_reset {
            *held = Held::default();
        }
        written
    }

    /// The app's macros are `slots` from now on: the keys that play one that
    /// changed get the new one, and are themselves again where it is gone.
    /// All of it or nothing: a save that breaks off is taken back
    /// ([`Notes::keys_back`]).
    pub fn write_macros(&mut self, slots: &[Vec<MacroStep>], held: &Held) -> Result<()> {
        self.has("macros")?;
        let board = self.kb.board();
        // Also those no key plays yet: they would fail later, on a key.
        for steps in slots.iter().filter(|s| !s.is_empty()) {
            plays(board, PAGE_DOWN, 1, steps)?;
        }
        let in_slot = |all: &[Vec<MacroStep>], slot: u8| all.get(usize::from(slot)).cloned().unwrap_or_default();
        let mut changes = Vec::new();
        for (led, key) in board.leds().filter(|&(_, key)| key != FN_KEY) {
            let action = held.keys.get(&led).copied().unwrap_or(KeyAction::Default);
            let KeyAction::Macro { slot, .. } = action else { continue };
            if in_slot(slots, slot) != in_slot(&held.macros, slot) || self.is_unsure(key) {
                let before = self.does_now(key, held).unwrap_or(Does::Acts(key));
                changes.push((key, does_of(board, key, action, slots)?, before));
            }
        }
        if changes.is_empty() {
            return Ok(());
        }
        self.close_live()?;
        self.tidy()?;
        self.again = Again::default();
        self.note(|n| {
            n.unsure_keys.extend(changes.iter().map(|c| c.0));
            n.keys_back = changes.iter().map(|(key, _, before)| (*key, before.clone())).collect();
        })?;
        for (sent, (key, does, _)) in changes.iter().enumerate() {
            if let Err(e) = self.write_key(*key, does) {
                // Refused before it went out: that key and the rest are as
                // they were.
                let gone = if e.is_transport() { changes.len() } else { sent };
                self.note_done(|n| n.keys_back.truncate(gone));
                return Err(e);
            }
        }
        self.note_done(|n| {
            n.keys_back.clear();
            n.unsure_keys.retain(|k| !changes.iter().any(|c| c.0 == *k));
        });
        Ok(())
    }

    fn write_keys(&mut self, layer: Layer, map: &LayerMap, held: &mut Held) -> Result<()> {
        if layer != Layer::Base {
            return if map.is_empty() { Ok(()) } else { Err(Error::Refused(BASE_ONLY.into())) };
        }
        let board = self.kb.board();
        if let Some(led) = map.keys().find(|led| board.hid(**led).is_none_or(|key| key == FN_KEY)) {
            return Err(StError::Invalid(CodecError::Led(*led)).into());
        }
        if board.dialect() == Dialect::Ff01 {
            return self.write_all_keys(map, held);
        }
        // All of it is looked at before the first key goes out.
        let mut changes = Vec::new();
        for (led, key) in board.leds().filter(|&(_, key)| key != FN_KEY) {
            let action = |m: &LayerMap| m.get(&led).copied().unwrap_or(KeyAction::Default);
            let (new, old) = (action(map), action(&held.keys));
            if new != old || self.is_unsure(key) {
                let before = self.does_now(key, held).unwrap_or(Does::Acts(key));
                changes.push((led, key, does_of(board, key, new, &held.macros)?, before, new));
            }
        }
        if changes.is_empty() {
            return Ok(());
        }
        self.close_live()?;
        self.tidy()?;
        self.again = Again::default();
        self.note(|n| n.unsure_keys.extend(changes.iter().map(|c| c.1)))?;
        let mut arrived = Vec::new();
        let mut result = Ok(());
        for (led, key, does, before, new) in changes {
            // One packet arrives or doesn't; a macro is three.
            let parts = does.way() == UnlockStep::Macros;
            if parts {
                result = self.note(|n| n.keys_back = vec![(key, before)]);
            }
            result = result.and_then(|()| self.write_key(key, &does));
            if parts && !matches!(&result, Err(e) if e.is_transport()) {
                self.note_done(|n| n.keys_back.clear());
            }
            if result.is_err() {
                break;
            }
            arrived.push(key);
            match new {
                KeyAction::Default => held.keys.remove(&led),
                _ => held.keys.insert(led, new),
            };
        }
        self.note_done(|n| n.unsure_keys.retain(|k| !arrived.contains(k)));
        result
    }

    pub fn live_starting(&mut self) {
        self.yields = false;
    }

    /// The rest after a stream that failed is over ([`LIVE_REST`]).
    #[cfg(test)]
    pub fn rested(&mut self) {
        self.no_live_before = None;
    }

    /// A frame on the keys; the first one opens the live mode. LEDs this
    /// keyboard doesn't have are left out.
    pub fn live_frame(&mut self, mut frame: Vec<(u8, Rgb)>) -> Result<()> {
        let board = self.kb.board();
        if board.dialect() != Dialect::Ff02 {
            return Err(Error::Waits(NO_LIVE));
        }
        // What an earlier connection left behind comes first, when the actor
        // lets it ([`Self::next_due`]).
        let left = self.from_before && !self.left().is_empty();
        if left || self.yields || self.no_live_before.is_some_and(|t| Instant::now() < t) {
            return Err(Error::Waits(LIVE_RESTS));
        }
        let shown = self.show_frame(&mut frame);
        match &shown {
            Ok(()) => self.no_live_before = None,
            Err(Error::St(StError::LiveEnded | StError::Reset)) => self.yields = true,
            // The next one goes back to the light that was just chosen.
            Err(Error::Waits(_)) => {}
            Err(_) => self.no_live_before = Some(Instant::now() + LIVE_REST),
        }
        shown
    }

    /// A frame, of a stream's or the guide's. A light chosen on the keyboard
    /// meanwhile ends it and stays: neither the light from before nor the keys
    /// painted over that come back.
    fn show_frame(&mut self, frame: &mut Vec<(u8, Rgb)>) -> Result<()> {
        let board = self.kb.board();
        if !self.kb.is_live() {
            let back = self.notes.light.ok_or_else(|| Error::Refused(NO_LIGHT_YET.into()))?;
            // The way out of the live mode is the effect alone, however it
            // ends: the painted keys over it have to be noted down first.
            if self.notes.painted.is_some() {
                self.note(|n| n.trying_light = true)?;
            }
            if !self.unless_chosen(|kb| kb.open_live(back.light()))? {
                return Err(Error::Waits(LIVE_RESTS));
            }
        }
        frame.retain(|(led, _)| board.hid(*led).is_some());
        let r = self.kb.frame(frame);
        self.check(r)
    }

    /// The live mode ends, with the light from before. Keys painted over
    /// that are still to be put back then ([`Self::next_due`]).
    pub fn close_live(&mut self) -> Result<()> {
        if !self.kb.is_live() {
            return Ok(());
        }
        let r = self.kb.close_live();
        let ended = matches!(r, Err(StError::LiveEnded));
        let r = self.check(r);
        if ended {
            // Its owner chose a light just now.
            return Ok(());
        }
        r?;
        if self.notes.painted.is_none() {
            self.note_done(Notes::nothing_tried);
        }
        Ok(())
    }

    /// [`Self::close_live`], after a stream that was there for alerts alone.
    /// Where its owner saw the light come back by itself, nothing is sent.
    pub fn close_alerts(&mut self) -> Result<()> {
        let alone = self.notes.trials.returns == Some(true) && self.notes.painted.is_none();
        if !alone || !self.kb.is_live() {
            return self.close_live();
        }
        self.kb.let_live_go();
        self.note_done(Notes::nothing_tried);
        Ok(())
    }

    /// The light packets an alert by itself costs; `None` on the board
    /// without live lights.
    pub fn alert_cost(&self) -> Option<Cost> {
        let board = self.kb.board();
        let each = u32::from(board.repeats());
        let LightTrials { returns, kept } = self.notes.trials;
        let counted = [returns, kept].into_iter().filter(|seen| *seen != Some(true)).count() as u32 * each;
        (board.dialect() == Dialect::Ff02).then_some(Cost(counted))
    }

    /// Its keys are painted one by one: each stream ends with a save of all
    /// their colours.
    pub fn is_painted(&self) -> bool {
        self.notes.painted.is_some() || self.notes.painting.is_some()
    }

    /// The next frame can open the live mode: it waits for nothing. `anew`:
    /// it begins a stream ([`Self::live_starting`]).
    pub fn may_open_live(&self, anew: bool) -> bool {
        let left = self.from_before && !self.left().is_empty();
        !left
            && (anew || !self.yields)
            && self.notes.light.is_some()
            && self.no_live_before.is_none_or(|t| Instant::now() >= t)
    }

    /// A still picture as near to the light it has as can be, between two
    /// lights of one stream: the painted keys as they are, or its effect.
    pub fn own_light_frame(&self) -> Vec<(u8, Rgb)> {
        let board = self.kb.board();
        if let Some(painted) = &self.notes.painted {
            return painted.clone();
        }
        let Some(light) = self.notes.light.map(NotedLight::light) else { return Vec::new() };
        let plain = PALETTE.get(usize::from(light.color)).copied();
        let leds: Vec<u8> = board.leds().map(|(led, _)| led).collect();
        let level = light.brightness.clamp(1, MAX_LEVEL);
        let color = |i: usize| plain.unwrap_or_else(|| PALETTE[i * 6 / leds.len().max(1)]);
        leds.iter().enumerate().map(|(i, &led)| (led, color(i).map(|v| scale_to_level(v, level)))).collect()
    }

    /// What an `FF02` keyboard says about itself.
    pub fn device_info(&mut self) -> Result<Option<DeviceReport>> {
        if self.kb.board().dialect() != Dialect::Ff02 {
            return Ok(None);
        }
        let r = self.kb.status();
        let status = self.check(r)?;
        Ok(Some(DeviceReport {
            battery: status.battery,
            // Byte 7 is not understood yet.
            charge: None,
            screen_max_frames: None,
            macro_bytes: None,
            screen: ReportedScreen::default(),
            screen_bytes: [0, 0],
        }))
    }

    /// Refused before anything is noted down, where only the boards with
    /// colours can do `what`.
    fn has(&self, what: &'static str) -> Result<()> {
        match self.kb.board().dialect() {
            Dialect::Ff02 => Ok(()),
            Dialect::Ff01 => Err(StError::Invalid(CodecError::Unsupported(what)).into()),
        }
    }

    /// The light the guide's steps go back to.
    fn noted(&self) -> Result<Light> {
        self.notes.light.map(NotedLight::light).ok_or(Error::NotNow)
    }

    /// Have the guide's `light` shown instead of the one from before.
    fn try_light(&mut self, light: Light, change: LightChange) -> Result<GuideLight> {
        let tried = NotedLight::new(light, true);
        self.note(|n| {
            n.trying_light = true;
            if !n.tried.contains(&tried) {
                n.tried.push(tried);
            }
        })?;
        if !self.set(light)? {
            return Err(Error::NotNow);
        }
        Ok(GuideLight { effect: request_of(self.kb.board(), light), exact: true, change })
    }

    /// Before a step of the guide's notes anything down: the keyboard
    /// answers, on its cable, and a light changed on it since the last step
    /// is heard of. That is then the one from before.
    fn look(&mut self) -> Result<()> {
        if self.from_before || self.notes.table_cut {
            self.tidy()?;
        }
        if self.kb.board().dialect() == Dialect::Ff02 {
            let r = self.kb.status();
            let link = self.check(r)?.link;
            if link != Link::Cable {
                return Err(StError::NotOnCable(link).into());
            }
        }
        Ok(())
    }

    /// What can be changed on it and not read from it. Painted colours and
    /// keys are only sent to the boards that take them.
    fn unread(&self) -> Vec<Unread> {
        let mut unread = Vec::new();
        if !self.tells_its_light() {
            unread.push(Unread::Light);
        }
        match self.kb.board().dialect() {
            Dialect::Ff02 => unread.extend([Unread::Colors, Unread::Keys]),
            Dialect::Ff01 => unread.push(Unread::AllKeys),
        }
        unread
    }

    /// Note down that Page Down is about to do something else, and what it
    /// goes back to.
    fn tries_page_down(&mut self, held: &Held, plays: bool) -> Result<()> {
        let back = self.does_now(PAGE_DOWN, held)?;
        self.note(|n| {
            n.tried_key = Some(TriedKey { key: PAGE_DOWN, back, plays });
            n.macro_unseen |= plays;
        })
    }

    /// The guide's macro may still be on Page Down: its owner hasn't seen it
    /// gone, on this connection or an earlier one.
    pub fn macro_unseen(&self) -> bool {
        self.notes.macro_unseen
    }

    /// What `key` does may not be what the record says: a save writes it
    /// again.
    fn is_unsure(&self, key: u8) -> bool {
        self.notes.unsure_keys.contains(&key) || (self.notes.macro_unseen && key == PAGE_DOWN)
    }

    /// The guide's macro that is on Page Down, or was and may still be.
    fn tried_macro(&self, held: &Held) -> Result<TriedKey> {
        let known = self.notes.tried_key.clone().or_else(|| self.again.key.clone()).filter(|t| t.plays);
        match known {
            Some(tried) => Ok(tried),
            // An earlier connection's.
            None if self.notes.macro_unseen && self.notes.tried_key.is_none() => {
                Ok(TriedKey { key: PAGE_DOWN, back: self.does_now(PAGE_DOWN, held)?, plays: true })
            }
            // A key of the step before is no macro.
            None => Err(Error::NotNow),
        }
    }

    /// What the guide tried goes off its key.
    fn take_off(&mut self, tried: TriedKey) -> Result<()> {
        self.write_key(tried.key, &tried.back)?;
        self.note_done(|n| n.tried_key = None);
        self.again.key = Some(tried);
        Ok(())
    }

    fn led_of(&self, key: u8) -> Result<u8> {
        let led = self.kb.board().leds().find(|&(_, k)| k == key).map(|(led, _)| led);
        led.ok_or_else(|| StError::Invalid(CodecError::Key(key)).into())
    }
}

impl Steps for StDriver {
    fn ask(&mut self) -> Result<GuideAnswer> {
        self.again = Again::default();
        let (firmware, battery) = match self.kb.board().dialect() {
            Dialect::Ff02 => {
                let r = self.kb.status();
                let status = self.check(r)?;
                if status.link != Link::Cable {
                    return Err(StError::NotOnCable(status.link).into());
                }
                (status.firmware, status.battery)
            }
            Dialect::Ff01 => {
                let r = self.kb.version();
                (Some(self.check(r)?), None)
            }
        };
        // The answer has the light.
        self.untold = false;
        let firmware = firmware.map(kb_devices::firmware_text);
        let tells_light = self.tells_its_light().then_some(true);
        Ok(GuideAnswer {
            firmware,
            battery,
            tells_light,
            light: self.light(),
            unread: Some(self.unread()),
            ..GuideAnswer::done()
        })
    }

    fn light(&self) -> Option<GuideLight> {
        let l = self.notes.light?;
        // Where the keyboard doesn't say, another one may have been chosen on
        // it since this was set from here.
        let exact = l.exact && self.tells_its_light();
        Some(GuideLight { effect: request_of(self.kb.board(), l.light()), exact, change: LightChange::Same })
    }

    fn tells_its_light(&self) -> bool {
        kb_core::shinetek::tells_its_light(self.kb.board())
    }

    fn listen(&mut self, time: Duration) -> Result<Option<GuideLight>> {
        if self.notes.trying_light {
            // It would say the guide's light, or one made of it.
            return Err(Error::NotNow);
        }
        if !self.untold {
            let r = self.kb.listen(time);
            self.check(r)?;
        }
        Ok(if std::mem::take(&mut self.untold) { self.light() } else { None })
    }

    fn lights(&self) -> Vec<EffectRequest> {
        // At the middle speed and the highest level, as the makers' tools
        // start; the rainbow where it has colours.
        let board = self.kb.board();
        let light = |effect| Light { effect, ..Light::FACTORY }.fitted(board).ok();
        board.effects().iter().filter_map(|e| light(e.effect)).map(|l| request_of(board, l)).collect()
    }

    fn pick(&mut self, light: &EffectRequest) -> Result<GuideLight> {
        let color = parse_hex(&light.color).map_err(Error::Refused)?;
        let settings = EffectSettings {
            mode: light.mode,
            color,
            rainbow: light.rainbow,
            brightness: light.brightness,
            speed: light.speed,
            direction: light.direction,
        };
        let picked = NotedLight::new(light_of(self.kb.board(), &settings)?, false);
        // That one shows, so no painted keys do.
        self.note(|n| {
            n.light = Some(picked);
            n.painted = None;
        })?;
        Ok(GuideLight { effect: request_of(self.kb.board(), picked.light()), exact: false, change: LightChange::Same })
    }

    fn dimmer(&mut self) -> Result<GuideLight> {
        self.look()?;
        // After another light of the guide's, that one.
        let now = match self.kb.last_set() {
            Some(Shown::Effect(light)) if self.notes.trying_light => light,
            _ => self.noted()?,
        };
        let (brightness, change) = match now.brightness {
            0 | 1 => (2, LightChange::Brighter),
            level => (level.min(MAX_STEP) - 1, LightChange::Dimmer),
        };
        self.try_light(Light { brightness, ..now }, change)
    }

    fn steady(&mut self) -> Result<GuideLight> {
        self.look()?;
        let old = self.noted()?;
        let effect = steady_effect(self.kb.board(), old.effect);
        // On a steady blue one blue would change nothing.
        let color = if old.effect == effect && old.color == BLUE { YELLOW } else { BLUE };
        let light = Light { effect, color, reversed: false, ..old }.fitted(self.kb.board()).map_err(StError::from)?;
        self.try_light(light, LightChange::Same)
    }

    fn back(&mut self) -> Result<GuideLight> {
        let r = self.kb.hear();
        self.check(r)?;
        // Only what the guide changed, or has put back already: a light that
        // was chosen since is not its own to replace.
        if !self.notes.trying_light && !self.again.light {
            return Err(Error::NotNow);
        }
        let light = self.noted()?;
        if !self.set(light)? || !self.bring_back()? {
            return Err(Error::NotNow);
        }
        self.again.light = true;
        self.light().ok_or(Error::NotNow)
    }

    fn show(&mut self) -> Result<bool> {
        let mut frame = Vec::with_capacity(QWE.len());
        for key in QWE {
            frame.push((self.led_of(key)?, ORANGE));
        }
        if !self.kb.is_live() {
            self.look()?;
        }
        match self.show_frame(&mut frame) {
            Ok(()) => Ok(true),
            Err(Error::St(StError::LiveEnded | StError::Unclear) | Error::Waits(_)) => Ok(false),
            Err(e) => Err(e),
        }
    }

    fn end_show(&mut self) -> Result<()> {
        self.close_live()
    }

    fn light_answer(&mut self, trial: LightTrial, seen: bool) -> Result<()> {
        self.has("live lights")?;
        self.note(|n| match trial {
            LightTrial::Returns => n.trials.returns = Some(seen),
            LightTrial::Kept => n.trials.kept = Some(seen),
        })
    }

    fn shown_to_the_end(&mut self) {
        self.again.light = self.notes.light.is_some();
    }

    fn paint_esc(&mut self) -> Result<()> {
        self.has("colours of its own for each key")?;
        self.look()?;
        self.noted()?;
        let esc = self.led_of(ESC)?;
        self.note(|n| n.trying_light = true)?;
        if !self.paint(&[(esc, ORANGE)])? {
            return Err(Error::NotNow);
        }
        Ok(())
    }

    fn change_key(&mut self, held: &Held) -> Result<()> {
        self.look()?;
        if self.kb.board().dialect() == Dialect::Ff01 {
            // With the keys of the last save, unless there is no room left.
            let mut keys = self.saved_table().or_else(|| self.recorded_table(held)).unwrap_or_default();
            keys.insert(PAGE_DOWN, PAUSE);
            if keys.len() > table::MOST {
                keys = BTreeMap::from([(PAGE_DOWN, PAUSE)]);
            }
            return self.write_table(&keys, Some(held));
        }
        self.tries_page_down(held, false)?;
        let r = self.kb.assign_key(PAGE_DOWN, PAUSE);
        self.check(r)
    }

    fn key_back(&mut self) -> Result<()> {
        if self.kb.board().dialect() == Dialect::Ff01 {
            if !self.notes.table_tried && !self.again.table {
                return Err(Error::NotNow);
            }
            self.table_back()?;
            self.again.table = true;
            return Ok(());
        }
        // Without a change of the guide's its own code would go over what
        // its owner had set.
        let tried = self.notes.tried_key.clone().or_else(|| self.again.key.clone()).ok_or(Error::NotNow)?;
        self.take_off(tried)
    }

    fn put_macro(&mut self, held: &Held) -> Result<()> {
        self.has("macros")?;
        self.look()?;
        self.tries_page_down(held, true)?;
        self.again.put = true;
        let r = self.kb.assign_macro(PAGE_DOWN, 1, &typed(WORD));
        self.check(r)
    }

    /// The key's own code takes the macro off it, as on AJAZZ's pages.
    fn macro_back(&mut self, held: &Held) -> Result<bool> {
        let tried = self.tried_macro(held)?;
        let first = std::mem::take(&mut self.again.put);
        self.take_off(tried)?;
        Ok(first)
    }

    fn key_anew(&mut self, held: &Held) -> Result<()> {
        // Only after the plain way back.
        if self.notes.tried_key.is_some() {
            return Err(Error::NotNow);
        }
        let tried = self.tried_macro(held)?;
        let key = tried.key;
        // Nobody can say what is on it now: the next save of keys writes it
        // again, whatever the app's record says.
        self.note(|n| {
            n.unsure_keys.insert(key);
            n.tried_key = Some(tried.clone());
        })?;
        let r = self.kb.assign_key(key, PAUSE);
        self.check(r)?;
        self.take_off(tried)
    }

    fn macro_gone(&mut self) -> Result<()> {
        let still_on = self.notes.tried_key.as_ref().is_some_and(|t| t.plays);
        if !self.notes.macro_unseen || still_on {
            return Err(Error::NotNow);
        }
        self.note_done(|n| n.macro_unseen = false);
        self.again.key = None;
        Ok(())
    }

    fn undo(&mut self) -> Result<()> {
        self.again = Again::default();
        self.close_live()?;
        self.tidy()
    }

    fn reports(&self) -> Vec<Vec<u8>> {
        self.kb.replies().to_vec()
    }
}

#[cfg(test)]
mod tests;
