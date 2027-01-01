//! The key table of the `FF01` dialect (AK820, `6E81`): which keys act as
//! others, at most [`MOST`] of them, always written whole.
//!
//! The name is older than what is known now: it is no table of the 81 keys
//! but a list of the ones that were changed. It always goes in the same 21
//! packets, without a checksum, a number or an answer:
//!
//! | | |
//! |---|---|
//! | 1 | `01 23 45 67` |
//! | 2–17 | the twelve macro and shortcut slots, 768 bytes, six behind each `07 88` |
//! | 18 | `AB CD EF` |
//! | 19 | `76 54 32 10` |
//! | 20 | 48 bytes, six behind each `07 99`: twelve keys, what the twelve become, zeros |
//! | 21 | `FE DC BA` |
//!
//! What is not in it is forgotten: an **empty** table is what AJAZZ's page
//! sends for "reset all keys", and the way back from everything here. It
//! takes with it what another program assigned, macros too, and none of that
//! can be read first. The slots go out empty: macros are not written yet.
//!
//! Nobody has sent this to a keyboard and written down what came of it. The
//! packets are AJAZZ's page's, byte for byte (`shinetek-6e81-keys.json`).

use super::{Board, CodecError, Step, FF01_REPORT_ID, FF01_WIRE_LEN};
use std::collections::BTreeMap;

/// Keys that can be changed at the same time; the page refuses a 13th.
pub const MOST: usize = 12;
/// Packets of one table.
pub const PACKETS: u8 = 21;
/// Of which this many carry the macro and shortcut slots.
pub const SLOT_PACKETS: u8 = 16;

/// Silence after the last packet: the page's before it goes on to something
/// else.
pub const AFTER_MS: u32 = 200;
/// Silence after the packet that closes a table cut off half-way.
pub const CLOSED_MS: u32 = 30;

const START: [u8; 4] = [0x01, 0x23, 0x45, 0x67];
const SLOTS_END: [u8; 3] = [0xAB, 0xCD, 0xEF];
const KEYS_START: [u8; 4] = [0x76, 0x54, 0x32, 0x10];
const END: [u8; 3] = [0xFE, 0xDC, 0xBA];
/// What stands before every six bytes of the slots, and of the keys.
const SLOTS: u8 = 0x88;
const KEYS: u8 = 0x99;

/// The keys that can be changed, all but Fn, in the order the page writes
/// them: row by row, whatever order they were changed in.
pub const SOURCES: [u8; 80] = [
    0x29, 0x3A, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x41, 0x42, 0x43, 0x44, 0x45, 0x35, 0x1E, 0x1F, 0x20, 0x21, 0x22,
    0x23, 0x24, 0x25, 0x26, 0x27, 0x2D, 0x2E, 0x2A, 0x4A, 0x2B, 0x14, 0x1A, 0x08, 0x15, 0x17, 0x1C, 0x18, 0x0C, 0x12,
    0x13, 0x2F, 0x30, 0x31, 0x4B, 0x39, 0x04, 0x16, 0x07, 0x09, 0x0A, 0x0B, 0x0D, 0x0E, 0x0F, 0x33, 0x34, 0x28, 0x4E,
    0xE1, 0x1D, 0x1B, 0x06, 0x19, 0x05, 0x11, 0x10, 0x36, 0x37, 0x38, 0xE5, 0x52, 0x4D, 0xE0, 0xE3, 0xE2, 0x2C, 0xE6,
    0xE4, 0x50, 0x51, 0x4F,
];

/// Whether a key can become `code`: the keys in the page's picture of a full
/// keyboard. Left out of what the page offers: `66`, which it takes for the
/// key between `/` and the right Shift and which USB calls **Power**, and its
/// media keys, numbers of the maker's own that nobody saw work here.
pub fn is_target(code: u8) -> bool {
    matches!(code, 0x04..=0x31 | 0x33..=0x65 | 0xE0..=0xE6)
}

fn packet(data: &[u8]) -> Vec<u8> {
    let mut w = vec![0u8; FF01_WIRE_LEN];
    w[0] = FF01_REPORT_ID;
    w[1..=data.len()].copy_from_slice(data);
    w
}

/// Six bytes of `data` behind each `07 mark`, eight times over.
fn groups(mark: u8, data: &[u8; 48]) -> Vec<u8> {
    data.chunks(6).flat_map(|six| [FF01_REPORT_ID, mark].into_iter().chain(six.iter().copied())).collect()
}

/// Packet 20 for `changed`, which fits ([`listed`]).
fn keys_packet(changed: &[(u8, u8)]) -> Vec<u8> {
    let mut data = [0u8; 48];
    for (i, &(key, code)) in changed.iter().enumerate() {
        data[i] = key;
        data[i + MOST] = code;
    }
    groups(KEYS, &data)
}

/// `changed` as the table lists it: in the page's order, without the keys
/// that are themselves.
fn listed(changed: &BTreeMap<u8, u8>) -> Result<Vec<(u8, u8)>, CodecError> {
    for (&key, &code) in changed {
        if !SOURCES.contains(&key) {
            return Err(CodecError::Key(key));
        }
        if !is_target(code) {
            return Err(CodecError::Target(code));
        }
    }
    let list: Vec<(u8, u8)> =
        SOURCES.iter().filter_map(|k| Some((*k, *changed.get(k)?))).filter(|(key, code)| key != code).collect();
    if list.len() > MOST {
        return Err(CodecError::TableFull(list.len()));
    }
    Ok(list)
}

fn has_table(board: Board) -> Result<(), CodecError> {
    match board {
        Board::Ak820 => Ok(()),
        // They take one key at a time ([`super::keys`]).
        Board::Ak820Max | Board::Ak108V2 => Err(CodecError::Unsupported("a table of changed keys")),
    }
}

/// The whole table: the keys of `changed` act as what they are given, every
/// other key is its own again, and macros are gone.
pub fn write(board: Board, changed: &BTreeMap<u8, u8>) -> Result<Vec<Step>, CodecError> {
    has_table(board)?;
    let keys = keys_packet(&listed(changed)?);
    let step = |wire, pause_ms| Step { wire, pause_ms };
    let mut steps = vec![step(packet(&START), 50)];
    steps.extend((1..=SLOT_PACKETS).map(|n| step(groups(SLOTS, &[0; 48]), if n == SLOT_PACKETS { 60 } else { 30 })));
    steps.extend([
        step(packet(&SLOTS_END), 130),
        step(packet(&KEYS_START), 60),
        step(keys, 30),
        step(packet(&END), AFTER_MS),
    ]);
    Ok(steps)
}

/// What the page sends before it starts over when a table got stuck: the
/// slots' end, by itself.
pub fn close(board: Board) -> Result<Step, CodecError> {
    has_table(board)?;
    Ok(Step { wire: packet(&SLOTS_END), pause_ms: CLOSED_MS })
}

/// A packet of the table, by its place in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Start,
    /// One of sixteen that are all the same: twelve empty slots.
    Slots,
    SlotsEnd,
    KeysStart,
    /// The keys, and how many are changed.
    Keys(u8),
    End,
}

impl Part {
    /// Whether it can be packet `n` (0–20) of a table.
    pub fn is_at(self, n: u8) -> bool {
        match self {
            Self::Start => n == 0,
            Self::Slots => (1..=SLOT_PACKETS).contains(&n),
            Self::SlotsEnd => n == SLOT_PACKETS + 1,
            Self::KeysStart => n == SLOT_PACKETS + 2,
            Self::Keys(_) => n == SLOT_PACKETS + 3,
            Self::End => n == SLOT_PACKETS + 4,
        }
    }
}

/// Which packet of a table `wire` is. `None` for anything that [`write`]
/// does not build, down to the last byte.
pub fn part(wire: &[u8]) -> Option<Part> {
    let fixed =
        [(&START[..], Part::Start), (&SLOTS_END, Part::SlotsEnd), (&KEYS_START, Part::KeysStart), (&END, Part::End)];
    if let Some((_, part)) = fixed.into_iter().find(|(data, _)| packet(data) == wire) {
        return Some(part);
    }
    if groups(SLOTS, &[0; 48]) == wire {
        return Some(Part::Slots);
    }
    Some(Part::Keys(parse_keys(wire)?.len() as u8))
}

/// The keys in packet 20, with what they become, in the page's order.
pub fn parse_keys(wire: &[u8]) -> Option<Vec<(u8, u8)>> {
    if wire.len() != FF01_WIRE_LEN {
        return None;
    }
    let data: Vec<u8> = wire.chunks(8).flat_map(|group| group[2..].iter().copied()).collect();
    let pairs = (0..MOST).map(|i| (data[i], data[i + MOST])).take_while(|&(key, _)| key != 0);
    let changed: BTreeMap<u8, u8> = pairs.collect();
    // Built again from what it says: a hole, a key twice or out of place, a
    // byte too many all come out different.
    let list = listed(&changed).ok()?;
    (keys_packet(&list) == wire).then_some(list)
}
