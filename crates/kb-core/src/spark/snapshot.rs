//! Everything the keyboard holds for its active profile and system, as one
//! backup ([`SparkSnapshot`]), and what it must look like before the app
//! writes anything ([`check`]).
//!
//! Some 320 questions. Half a backup is none: an answer that doesn't come,
//! a profile switched or a setting changed meanwhile, by the user or by
//! another program, and [`Spark::read_all`] gives an error instead
//! ([`SparkError::Changed`]).
//!
//! The magnetic settings are in it as proof, to compare with later
//! ([`magnetic_changes`]). They are never written back, and neither are the
//! other profiles: reading those would mean switching to them.

use super::{Read, Result, Spark, SparkError, SparkPort};
use crate::aa::Hex;
use kb_protocol::spark::global::{self, Area, MacroSpace};
use kb_protocol::spark::guard::Room;
use kb_protocol::spark::info::{DeviceInfo, Features, Version};
use kb_protocol::spark::keymap::{Code, CodeRow};
use kb_protocol::spark::layout::{self, Place, Shape};
use kb_protocol::spark::light::{self, Base, Palette, LAMPS_PER_PART};
use kb_protocol::spark::macros::{MacroHead, MacroStep};
use kb_protocol::spark::{cell, row_col, System, CELLS, COLS, LAYERS, ROWS};
use serde::{Deserialize, Serialize};

/// Bytes of a row of places or codes.
const ROW_LEN: usize = 2 * COLS as usize;
/// A key's magnetic settings in the reply to `04 01`: mode, seven depths,
/// switch type, calibration mark and three numbers of the switch. AJAZZ's
/// program reads no further.
const MAGNETIC: std::ops::Range<usize> = 4..27;

/// What the keyboard said about itself. No serial number.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SparkDevice {
    pub protocol: [u8; 4],
    pub firmware: [u8; 4],
    pub board: u32,
    pub board_version: [u8; 4],
    pub built: String,
    pub switches: u8,
    pub links: u8,
    pub basics: u8,
    pub extras: u8,
}

impl SparkDevice {
    fn new(protocol: Version, info: &DeviceInfo, features: Features) -> Self {
        Self {
            protocol: protocol.0,
            firmware: info.firmware.0,
            board: info.board,
            board_version: info.board_version.0,
            built: info.built.clone(),
            switches: features.switches,
            links: features.links,
            basics: features.basics,
            extras: features.extras,
        }
    }
}

/// A key the user painted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Painted {
    pub lamp: u8,
    /// The colour it showed when it was read: a painted key shows its own
    /// colour over any effect (K0), at what brightness isn't known.
    pub rgb: [u8; 3],
}

/// The lights of one area.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AreaRecord {
    pub index: u8,
    pub effects: u8,
    pub rows: u8,
    pub cols: u8,
    /// `05 01 area 00`, bytes 4–9.
    pub effect: Hex,
    /// `05 01 area 01`, bytes 4–35.
    pub palette: Hex,
    /// `05 01 area 02`, bytes 4–6.
    pub correction: Hex,
    pub painted: Vec<Painted>,
}

/// One macro slot that holds something.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacroRecord {
    pub slot: u8,
    /// `07 01 slot`, bytes 3–8.
    pub head: Hex,
    /// Its steps, 4 bytes each.
    pub steps: Hex,
}

/// A key's own behaviour: proof that the app left it alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyRecord {
    pub cell: u8,
    /// `04 01`, bytes 4–26; empty on a keyboard that doesn't know the
    /// question.
    pub magnetic: Hex,
    /// `06 01`, from byte 4; the same.
    pub advanced: Hex,
}

/// A full read of the active profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SparkSnapshot {
    /// [`SparkSnapshot::FORMAT`].
    pub format: u32,
    pub device: SparkDevice,
    pub profiles: u8,
    /// The profile all of this belongs to.
    pub profile: u8,
    /// As the user named it. It stays on this computer.
    pub profile_name: String,
    /// The system the codes belong to: 0 Windows, 1 Mac.
    pub system: u8,
    pub double_lamps: bool,
    pub space_lamps: u8,
    pub light_sleep: u16,
    /// `03 05`: six rows of 21 cells.
    pub places: Hex,
    /// `03 06`: the factory's codes, layer by layer, for Windows and then
    /// for Mac; none on a protocol before 1.0.6.0.
    pub factory: Vec<Hex>,
    /// `03 01`: the codes as they are, layer by layer.
    pub keys: Vec<Hex>,
    pub areas: Vec<AreaRecord>,
    pub macro_slots: u8,
    pub macro_steps: u16,
    pub macros: Vec<MacroRecord>,
    pub own: Vec<KeyRecord>,
}

fn codes(layer: &Hex, row: u8) -> Option<CodeRow> {
    let from = usize::from(row) * ROW_LEN;
    let bytes = layer.0.get(from..from + ROW_LEN)?;
    let mut out = CodeRow::default();
    for (code, b) in out.iter_mut().zip(bytes.chunks_exact(2)) {
        *code = Code(u16::from_le_bytes([b[0], b[1]]));
    }
    Some(out)
}

impl SparkSnapshot {
    pub const FORMAT: u32 = 1;

    /// Where the key in `cell` is; `None` without one.
    pub fn place(&self, cell: u8) -> Option<Place> {
        let b = self.places.0.get(2 * usize::from(cell)..)?;
        layout::place(u16::from_le_bytes([*b.first()?, *b.get(1)?]))
    }

    /// The cells that hold a key or a knob.
    pub fn keys_there(&self) -> Vec<u8> {
        (0..CELLS as u8).filter(|&c| self.place(c).is_some_and(|p| p.shape.is_key())).collect()
    }

    /// What the key in `cell` does on `layer`.
    pub fn code(&self, layer: u8, at: u8) -> Option<Code> {
        let (row, col) = row_col(at)?;
        codes(self.keys.get(usize::from(layer))?, row).map(|r| r[usize::from(col)])
    }

    /// What it did when it left the factory.
    pub fn factory_code(&self, system: System, layer: u8, at: u8) -> Option<Code> {
        let (row, col) = row_col(at)?;
        let set = usize::from(system.byte()) * usize::from(LAYERS) + usize::from(layer);
        codes(self.factory.get(set)?, row).map(|r| r[usize::from(col)])
    }

    pub fn area(&self, index: u8) -> Option<&AreaRecord> {
        self.areas.iter().find(|a| a.index == index)
    }

    /// What writes depend on.
    pub fn room(&self) -> Room {
        let area = |a: &AreaRecord| Area { index: a.index, effects: a.effects, rows: a.rows, cols: a.cols };
        Room { areas: self.areas.iter().map(area).collect(), double_lamps: self.double_lamps }
    }
}

impl AreaRecord {
    pub fn base(&self) -> Option<Base> {
        let &[on, effect, brightness, speed, direction, colour] = self.effect.0.as_slice() else { return None };
        Some(Base { on, effect, brightness, speed, direction, colour })
    }

    pub fn palette(&self) -> Option<Palette> {
        let mut reply = vec![0; 4];
        reply.extend(&self.palette.0);
        reply.resize(kb_protocol::spark::frame::REPORT_LEN, 0);
        (self.palette.0.len() == 4 * light::SWATCHES).then(|| Palette::parse(&reply).ok())?
    }
}

/// Why nothing is written to a keyboard that answered everything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// A part has another length than it should (a damaged file).
    Length(&'static str),
    Format(u32),
    /// It has lights, and none of them are the keys'.
    NoKeyLights,
    /// The effect it runs is not one it says it has, or a value of it is
    /// out of range: these answers don't mean what the app thinks.
    Effect {
        area: u8,
    },
    /// Its drawing makes no sense: few keys, or one on top of another.
    Drawing(&'static str),
}

impl std::fmt::Display for Reason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Length(what) => write!(f, "the {what} has an unexpected length"),
            Self::Format(got) => write!(f, "a backup of another format ({got})"),
            Self::NoKeyLights => f.write_str("its lights have no area for the keys"),
            Self::Effect { area } => write!(f, "the effect of light area {area} is not one it has"),
            Self::Drawing(why) => write!(f, "its drawing makes no sense: {why}"),
        }
    }
}

/// The fewest keys a drawing may have: a number pad's.
pub const MIN_KEYS: usize = 17;

/// What speaks against this being what the app knows, for the lights:
/// without a reason here they may be written.
pub fn check(s: &SparkSnapshot) -> Vec<Reason> {
    let mut out = Vec::new();
    if s.format != SparkSnapshot::FORMAT {
        out.push(Reason::Format(s.format));
    }
    if s.places.0.len() != usize::from(ROWS) * ROW_LEN {
        out.push(Reason::Length("drawing"));
    }
    let layer = usize::from(ROWS) * ROW_LEN;
    if s.keys.len() != usize::from(LAYERS) || s.keys.iter().chain(&s.factory).any(|l| l.0.len() != layer) {
        out.push(Reason::Length("key layers"));
    }
    if !s.areas.is_empty() && s.area(0).is_none() {
        out.push(Reason::NoKeyLights);
    }
    for a in &s.areas {
        let sane = a.base().is_some_and(|b| b.bytes().is_ok() && b.effect < a.effects) && a.palette().is_some();
        if !sane {
            out.push(Reason::Effect { area: a.index });
        }
    }
    out
}

/// What speaks against drawing the keyboard from its own places. Its lights
/// can still be changed.
pub fn check_drawing(s: &SparkSnapshot) -> Vec<Reason> {
    let places: Vec<Place> = s.keys_there().into_iter().filter_map(|c| s.place(c)).collect();
    let mut out = Vec::new();
    if places.len() < MIN_KEYS {
        out.push(Reason::Drawing("too few keys"));
    }
    let overlap = |a: &Place, b: &Place| {
        boxes(a).iter().any(|a| boxes(b).iter().any(|b| a.0 < b.1 && b.0 < a.1 && a.2 < b.3 && b.2 < a.3))
    };
    if places.iter().enumerate().any(|(i, a)| places[i + 1..].iter().any(|b| overlap(a, b))) {
        out.push(Reason::Drawing("two keys in one place"));
    }
    out
}

/// What a key covers, as boxes from left to right and top to bottom. The
/// lower half of the ISO Enter starts a quarter key further right, beside
/// another key.
fn boxes(p: &Place) -> Vec<(u8, u8, u8, u8)> {
    let (right, bottom) = (p.x + p.shape.width(), p.y + p.shape.height());
    match p.shape {
        Shape::IsoEnter => vec![(p.x, right, p.y, p.y + 4), (p.x + 1, right, p.y + 4, bottom)],
        _ => vec![(p.x, right, p.y, bottom)],
    }
}

/// The keys whose own behaviour is not what it was: the app must not have
/// written. Keys missing on one side count too.
pub fn magnetic_changes(before: &[KeyRecord], after: &[KeyRecord]) -> Vec<u8> {
    let differs = |a: &[KeyRecord], b: &[KeyRecord]| -> Vec<u8> {
        a.iter().filter(|k| b.iter().find(|o| o.cell == k.cell) != Some(k)).map(|k| k.cell).collect()
    };
    let mut out = differs(before, after);
    out.extend(differs(after, before));
    out.sort_unstable();
    out.dedup();
    out
}

impl<P: SparkPort> Spark<P> {
    /// How every key of `cells` behaves by itself: two questions a key. A
    /// keyboard that doesn't know one of them is not asked it again.
    pub fn read_own(&mut self, cells: &[u8]) -> Result<Vec<KeyRecord>> {
        let (mut magnetic, mut advanced) = (true, true);
        let mut out = Vec::with_capacity(cells.len());
        for &at in cells {
            let Some((row, col)) = row_col(at) else { continue };
            let mut record = KeyRecord { cell: at, magnetic: Hex::default(), advanced: Hex::default() };
            if magnetic {
                match self.ask_optional(Read::Magnetic { row, col })? {
                    Some(r) => record.magnetic = Hex(r[MAGNETIC].to_vec()),
                    None => magnetic = false,
                }
            }
            if advanced {
                match self.ask_optional(Read::Advanced { row, col })? {
                    Some(r) => record.advanced = Hex(trimmed(&r[4..])),
                    None => advanced = false,
                }
            }
            out.push(record);
        }
        Ok(out)
    }

    /// The lights of one area: what runs, its colours, what is painted.
    fn read_area(&mut self, a: Area) -> Result<AreaRecord> {
        let effect = self.ask(Read::Effect { area: a.index })?[4..10].to_vec();
        let palette = self.ask(Read::Palette { area: a.index })?[4..4 + 4 * light::SWATCHES].to_vec();
        let correction = self.ask(Read::Correction { area: a.index })?[4..7].to_vec();
        let lamps = if a.index == 0 { CELLS } else { usize::from(a.rows) * usize::from(a.cols) };
        let mut painted = Vec::new();
        for part in 0..a.parts() {
            let reply = self.ask(Read::Lamps { area: a.index, part })?;
            for (i, lamp) in light::lamps(&reply)?.into_iter().enumerate() {
                let at = usize::from(part) * LAMPS_PER_PART + i;
                if at < lamps.min(256) && lamp.painted() {
                    painted.push(Painted { lamp: at as u8, rgb: lamp.rgb });
                }
            }
        }
        Ok(AreaRecord {
            index: a.index,
            effects: a.effects,
            rows: a.rows,
            cols: a.cols,
            effect: Hex(effect),
            palette: Hex(palette),
            correction: Hex(correction),
            painted,
        })
    }

    fn read_macros(&mut self, space: MacroSpace) -> Result<Vec<MacroRecord>> {
        let mut out = Vec::new();
        for slot in 0..space.slots {
            let reply = self.ask(Read::MacroHead { slot })?;
            let head = MacroHead::parse(&reply)?;
            if head == MacroHead::default() {
                continue;
            }
            // A length no macro can have: the answer is not what we think.
            if head.steps > space.steps {
                return Err(SparkError::Reply(kb_protocol::spark::CodecError::Malformed("macro length")));
            }
            let mut steps = Vec::new();
            for part in 0..head.parts() {
                let reply = self.ask(Read::MacroSteps { slot, part: part as u8 })?;
                steps.extend_from_slice(&reply[4..4 + 4 * kb_protocol::spark::macros::STEPS_PER_PART]);
            }
            steps.truncate(4 * usize::from(head.steps));
            out.push(MacroRecord { slot, head: Hex(reply[3..9].to_vec()), steps: Hex(steps) });
        }
        Ok(out)
    }

    fn read_layer(&mut self, read: impl Fn(u8) -> Read) -> Result<Hex> {
        let mut out = Vec::with_capacity(usize::from(ROWS) * ROW_LEN);
        for row in 0..ROWS {
            out.extend_from_slice(&self.ask(read(row))?[4..4 + ROW_LEN]);
        }
        Ok(Hex(out))
    }

    /// Read everything into a backup, or nothing ([`SparkSnapshot`]).
    pub fn read_all(&mut self) -> Result<SparkSnapshot> {
        let before = self.watch();
        let profiles = global::profile_count(&self.ask(Read::ProfileCount)?)?;
        let profile = global::profile(&self.ask(Read::Profile)?)?;
        let profile_name = match self.ask_optional(Read::ProfileName(profile))? {
            Some(r) => global::profile_name(&r)?,
            None => String::new(),
        };
        let system = global::system(&self.ask(Read::System)?)?;
        let list = global::areas(&self.ask(Read::Areas)?)?;
        // What an older keyboard doesn't know is as the maker's program
        // takes it then.
        let double_lamps = match self.ask_optional(Read::DoubleLamps)? {
            Some(r) => global::double_lamps(&r)?,
            None => false,
        };
        let space_lamps = match self.ask_optional(Read::SpaceLamps)? {
            Some(r) => global::space_lamps(&r)?,
            None => 1,
        };
        let light_sleep = match self.ask_optional(Read::LightSleep)? {
            Some(r) => global::light_sleep(&r)?,
            None => 0,
        };
        let mut space = MacroSpace::UNASKED;
        if self.answers(Read::MacroSpace) {
            if let Some(r) = self.ask_optional(Read::MacroSpace)? {
                space = MacroSpace::parse(&r)?;
                space.slots = space.slots.min(MacroSpace::UNASKED.slots);
            }
        }
        let mut places = Vec::with_capacity(usize::from(ROWS) * ROW_LEN);
        for row in 0..ROWS {
            places.extend_from_slice(&self.ask(Read::Places { row })?[3..3 + ROW_LEN]);
        }
        let mut factory = Vec::new();
        if self.answers(Read::FactoryKeys { system: System::Windows, layer: 0, row: 0 }) {
            for system in [System::Windows, System::Mac] {
                for layer in 0..LAYERS {
                    factory.push(self.read_layer(|row| Read::FactoryKeys { system, layer, row })?);
                }
            }
        }
        let mut keys = Vec::new();
        for layer in 0..LAYERS {
            keys.push(self.read_layer(|row| Read::Keys { layer, row })?);
        }
        let mut areas = Vec::new();
        for &a in &list {
            areas.push(self.read_area(a)?);
        }
        let macros = self.read_macros(space)?;
        let mut snapshot = SparkSnapshot {
            format: SparkSnapshot::FORMAT,
            device: SparkDevice::new(self.protocol(), self.info(), self.features()),
            profiles,
            profile,
            profile_name,
            system: system.byte(),
            double_lamps,
            space_lamps,
            light_sleep,
            places: Hex(places),
            factory,
            keys,
            areas,
            macro_slots: space.slots,
            macro_steps: space.steps,
            macros,
            own: Vec::new(),
        };
        snapshot.own = self.read_own(&snapshot.keys_there())?;

        // Is it all of one piece? The keyboard tells when its own keys
        // change a profile or an effect; asked once more, in case a notice
        // was lost.
        let mut same = global::profile(&self.ask(Read::Profile)?)? == profile
            && global::system(&self.ask(Read::System)?)? == system;
        for a in &snapshot.areas {
            same &= self.ask(Read::Effect { area: a.index })?[4..10] == a.effect.0[..];
        }
        let after = self.watch();
        if !same || (after.profile_changes, after.changes) != (before.profile_changes, before.changes) {
            return Err(SparkError::Changed);
        }
        Ok(snapshot)
    }
}

/// Without the zeros at its end.
fn trimmed(bytes: &[u8]) -> Vec<u8> {
    let end = bytes.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
    bytes[..end].to_vec()
}

/// The steps of a stored macro.
pub fn steps(record: &MacroRecord) -> Vec<MacroStep> {
    record.steps.0.chunks_exact(4).map(|b| MacroStep::from_bytes([b[0], b[1], b[2], b[3]])).collect()
}

/// The cell of the key that has `code` on the base layer, for messages and
/// tests.
pub fn find_key(s: &SparkSnapshot, code: Code) -> Option<u8> {
    (0..ROWS).flat_map(|r| (0..COLS).filter_map(move |c| cell(r, c))).find(|&c| s.code(0, c) == Some(code))
}
