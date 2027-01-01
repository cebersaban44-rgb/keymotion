//! Shinetek (SEMICO) boards: USB vendor `1A2C`, sold as the AJAZZ AK820 MAX
//! (`A036`), AK108 V2 (`A143`) and AK820 (`6E81`).
//!
//! They speak two unrelated dialects:
//!
//! * **`FF02`** (`A036`, `A143`): 64-byte output reports on interface 0, no
//!   report ID (written as 65 bytes with a leading `00`), framed
//!   `AA 55 CC 33 CMD DATA…` and padded with zeros. No checksum, no session,
//!   and no answer to a write: only [`cmd::STATUS`] and
//!   [`cmd::READ_COLORS`] are answered.
//! * **`FF01`** (`6E81`): 63-byte output reports under report ID `07`: the
//!   effect packet `07 FF FF …`, and the keys that were changed, always all
//!   of them at once ([`table`]).
//!
//! Nobody on this project has one of these keyboards, and their firmware
//! cannot be read (it is encrypted, and that is left alone). So the rule is
//! narrower than in the other families: **a packet leaves only if the
//! maker's own tool sends the same bytes for the same click**. Every packet
//! is built from the maker's own menus ([`Board::effects`], [`Board::hid`],
//! [`keys::is_target`]), read from AJAZZ's web pages for each product
//! (`ajazz.shinetek-ic.net`, 2026-12-31) and its Windows program 1.0.4.6,
//! and [`guard`] refuses everything else, however harmless it looks:
//!
//! * The command table belongs to the **exact product**, not to the dialect:
//!   `14` sets the clock on one board and the dot-matrix picture on another.
//! * A packet whose command byte was forgotten is not empty: command `00`
//!   writes a macro. It passes only as the start of a whole one
//!   ([`macros`]).
//! * `0E` (status) and `0F` (forget every key assignment), `07` (effect) and
//!   `08` (factory reset) are one apart: every command is a constant of its
//!   own, never "the one after".
//! * Live frames are `F0`–`F5`, the stored colours `F6`–`FB`: a part counter
//!   one too high would write memory ([`cmd::LIVE_PARTS`]).
//!
//! What is written cannot be read back. The way back from everything here
//! that touches the light is an effect packet ([`light`]), from a key's
//! assignment or macro the key's own code ([`keys::reset`]), on the AK820
//! the empty table ([`table`]).

pub mod guard;
pub mod keys;
pub mod light;
pub mod live;
pub mod macros;
pub mod paint;
pub mod status;
pub mod table;
#[cfg(test)]
mod tests;

use crate::sonix::Rgb;

/// Shinetek's USB vendor id.
pub const VID: u16 = 0x1A2C;

/// Commands of the `FF02` dialect that this project sends. The rest of what
/// the makers' tools know, and why it stays out: [`guard::NEVER`].
pub mod cmd {
    /// The first part of a macro. A packet whose command was forgotten looks
    /// like one: [`super::guard::check`] reads all of it.
    pub const MACRO: u8 = 0x00;
    pub const MACRO_2: u8 = 0x01;
    pub const MACRO_3: u8 = 0x02;
    /// The three parts of a macro. All of them always go.
    pub const MACRO_PARTS: [u8; 3] = [MACRO, MACRO_2, MACRO_3];
    /// One key's assignment: layer, key, new key.
    pub const KEY: u8 = 0x04;
    /// The lighting effect, the live mode included.
    pub const EFFECT: u8 = 0x07;
    /// Keep the colours just written ([`PAINT_PARTS`]).
    pub const SAVE_PAINT: u8 = 0x0A;
    /// Colours for every key follow ([`PAINT_PARTS`]).
    pub const PAINT: u8 = 0x0B;
    /// Battery, connection, identity and the running effect. Reads only.
    pub const STATUS: u8 = 0x0E;
    /// The colours the LEDs show now, one part per request. Reads only.
    pub const READ_COLORS: u8 = 0x12;
    /// The six parts of a live frame. Written out one by one: the next
    /// number, `F6`, is the first part of the stored colours.
    pub const LIVE_PARTS: [u8; 6] = [0xF0, 0xF1, 0xF2, 0xF3, 0xF4, 0xF5];
    /// The six parts of the stored colours.
    pub const PAINT_PARTS: [u8; 6] = [0xF6, 0xF7, 0xF8, 0xF9, 0xFA, 0xFB];
}

/// How every `FF02` packet starts, in both directions.
pub const MAGIC: [u8; 4] = [0xAA, 0x55, 0xCC, 0x33];
/// An `FF02` report, without a report ID.
pub const REPORT_LEN: usize = 64;
/// An `FF02` packet as written: the report behind a `00` report ID.
pub const WIRE_LEN: usize = REPORT_LEN + 1;
/// The report ID of the `FF01` dialect's reports.
pub const FF01_REPORT_ID: u8 = 0x07;
/// An `FF01` packet as written: report ID `07` and 63 bytes.
pub const FF01_WIRE_LEN: usize = 64;

/// LEDs in the family's colour tables: six parts of 18.
pub const LEDS: usize = 108;
/// Colours in one part.
pub const PART_LEDS: usize = 18;
/// Bytes of a macro in one part.
pub const MACRO_PART_LEN: usize = 54;
/// The highest value a colour byte is sent with. The makers' tools send 255
/// too; one project reports firmware that garbles it, and nobody sees the
/// difference.
pub const MAX_LEVEL: u8 = 254;

/// What the `FF02` boards call their Fn key. It has a LED and no
/// assignment: the makers' tool refuses to change it.
pub const FN_KEY: u8 = 0xDF;

/// The key (HID usage) behind each LED, the same on all three boards; which
/// of them a board has: [`Board::hid`]. The last four are the AK108 V2's
/// extra keys, under numbers of the maker's own.
const LED_KEYS: [u8; LEDS] = [
    0x48, 0x47, 0x46, 0x45, 0x44, 0x43, 0x42, 0x41, 0x40, 0x3F, 0x3E, 0x3D, 0x3C, 0x3B, 0x3A, 0x29, 0x35, 0x1E, 0x1F,
    0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x2D, 0x2E, 0x2A, 0x49, 0x4A, 0x4B, 0x53, 0x54, 0x55, 0x56, 0x57,
    0x61, 0x60, 0x5F, 0x4E, 0x4D, 0x4C, 0x31, 0x30, 0x2F, 0x13, 0x12, 0x0C, 0x18, 0x1C, 0x17, 0x15, 0x08, 0x1A, 0x14,
    0x2B, 0x39, 0x04, 0x16, 0x07, 0x09, 0x0A, 0x0B, 0x0D, 0x0E, 0x0F, 0x33, 0x34, 0x28, 0x5C, 0x5D, 0x5E, 0x58, 0x5B,
    0x5A, 0x59, 0x52, 0xE5, 0x38, 0x37, 0x36, 0x10, 0x11, 0x05, 0x19, 0x06, 0x1B, 0x1D, 0xE1, 0xE0, 0xE3, 0xE2, 0x2C,
    0xE6, 0x65, FN_KEY, 0xE4, 0x50, 0x51, 0x4F, 0x62, 0x63, 0x91, 0x90, 0x8A, 0x8B,
];

/// The boards whose maker's tool was read. The product id decides, never
/// the shape of the collection or the name: sister boards share both, with
/// other command tables behind them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Board {
    /// `1A2C:A036`, AJAZZ AK820 MAX: 82 keys, battery.
    Ak820Max,
    /// `1A2C:A143`, AJAZZ AK108 V2: 108 keys, battery.
    Ak108V2,
    /// `1A2C:6E81`, AJAZZ AK820: 81 keys, one light colour, cable only.
    Ak820,
}

/// The two command languages; a board speaks one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    /// Usage page `FF02`, usage `0002`.
    Ff02,
    /// Usage page `FF01`, usage `0001`, report ID `07`.
    Ff01,
}

impl Dialect {
    /// Usage page and usage of the command collection. Both matter: the
    /// `FF02` boards have an `FF01` page too, with usage `FF01`.
    pub const fn usage(self) -> (u16, u16) {
        match self {
            Self::Ff02 => (0xFF02, 0x0002),
            Self::Ff01 => (0xFF01, 0x0001),
        }
    }

    /// The only packet length the dialect has, report ID included.
    pub const fn wire_len(self) -> usize {
        match self {
            Self::Ff02 => WIRE_LEN,
            Self::Ff01 => FF01_WIRE_LEN,
        }
    }
}

impl Board {
    pub const ALL: [Self; 3] = [Self::Ak820Max, Self::Ak108V2, Self::Ak820];

    /// The board with these USB ids, if it is one of the three.
    pub fn from_usb(vid: u16, pid: u16) -> Option<Self> {
        Self::ALL.into_iter().find(|b| vid == VID && b.pid() == pid)
    }

    pub const fn pid(self) -> u16 {
        match self {
            Self::Ak820Max => 0xA036,
            Self::Ak108V2 => 0xA143,
            Self::Ak820 => 0x6E81,
        }
    }

    pub const fn dialect(self) -> Dialect {
        match self {
            Self::Ak820Max | Self::Ak108V2 => Dialect::Ff02,
            Self::Ak820 => Dialect::Ff01,
        }
    }

    /// How often the maker's tool sends a light packet: AJAZZ's page for the
    /// AK108 V2 says everything about light twice.
    pub const fn repeats(self) -> u8 {
        match self {
            Self::Ak108V2 => 2,
            Self::Ak820Max | Self::Ak820 => 1,
        }
    }

    /// The effects the maker's tool offers for this board.
    pub fn effects(self) -> &'static [light::EffectSpec] {
        light::menu(self)
    }

    /// The key behind LED `led`, `None` where this board has none.
    pub fn hid(self, led: u8) -> Option<u8> {
        let there = match self {
            Self::Ak820Max => matches!(led, 3..=29 | 31..=32 | 41..=70 | 78..=95 | 97..=101),
            Self::Ak108V2 => usize::from(led) < LEDS,
            // The AK820 MAX without its Delete key.
            Self::Ak820 => matches!(led, 3..=29 | 31..=32 | 41..=42 | 44..=70 | 78..=95 | 97..=101),
        };
        if there {
            LED_KEYS.get(usize::from(led)).copied()
        } else {
            None
        }
    }

    /// Every LED of the board with its key.
    pub fn leds(self) -> impl Iterator<Item = (u8, u8)> {
        (0..LEDS as u8).filter_map(move |led| Some((led, self.hid(led)?)))
    }
}

/// A value the board's own menu does not have, found before anything is
/// built.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CodecError {
    #[error("effect {0} does not exist on this keyboard")]
    Effect(u8),
    #[error("{field} {value} is outside {min}–{max}")]
    Range { field: &'static str, value: u8, min: u8, max: u8 },
    #[error("LED {0} is not on this keyboard")]
    Led(u8),
    #[error("key 0x{0:02X} is not one this keyboard lets be changed")]
    Key(u8),
    #[error("0x{0:02X} is not a key the maker's tool assigns")]
    Target(u8),
    #[error("a macro has 1 to 60 steps on this keyboard, not {0}")]
    MacroSteps(usize),
    #[error("a macro waits 31 seconds at most on this keyboard, not {0} ms")]
    MacroWait(u32),
    #[error("the macro never lets go of key 0x{0:02X}")]
    MacroHolds(u8),
    #[error("the macro lets go of key 0x{0:02X} before pressing it")]
    MacroLetsGo(u8),
    #[error("this keyboard keeps 12 changed keys at most, not {0}")]
    TableFull(usize),
    #[error("not on this keyboard: {0}")]
    Unsupported(&'static str),
}

fn range(field: &'static str, value: u8, min: u8, max: u8) -> Result<(), CodecError> {
    if (min..=max).contains(&value) {
        Ok(())
    } else {
        Err(CodecError::Range { field, value, min, max })
    }
}

/// One packet of a sequence, and how long the maker's tool stays silent
/// after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// The report as written, report ID first.
    pub wire: Vec<u8>,
    pub pause_ms: u32,
}

/// An `FF02` packet: `00`, [`MAGIC`], the command, its data, zeros.
fn wire(command: u8, data: &[u8]) -> Vec<u8> {
    let mut w = vec![0u8; WIRE_LEN];
    w[1..5].copy_from_slice(&MAGIC);
    w[5] = command;
    w[6..6 + data.len()].copy_from_slice(data);
    w
}

/// The colour table both the live frames and the stored colours carry:
/// three bytes per LED, black wherever the board has no key or none was
/// given.
fn color_table(board: Board, colors: &[(u8, Rgb)]) -> Result<[u8; LEDS * 3], CodecError> {
    let mut table = [0u8; LEDS * 3];
    for &(led, rgb) in colors {
        if board.hid(led).is_none() {
            return Err(CodecError::Led(led));
        }
        let at = usize::from(led) * 3;
        table[at..at + 3].copy_from_slice(&rgb.map(|c| c.min(MAX_LEVEL)));
    }
    Ok(table)
}

/// `table` cut into one packet for each command of `parts`.
fn color_parts(parts: [u8; 6], table: &[u8; LEDS * 3]) -> impl Iterator<Item = Vec<u8>> + '_ {
    parts.into_iter().zip(table.chunks(PART_LEDS * 3)).map(|(command, part)| wire(command, part))
}
