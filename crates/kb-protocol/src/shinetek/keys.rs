//! One key's assignment on the `FF02` boards: `04 LAYER KEY NEW`.
//!
//! Only the base layer. Keys go by their HID usage, and the media keys a
//! key can become by numbers of the maker's own ([`MEDIA`]). There is no
//! reading back: the way to a key's own function is to give it its own
//! usage, which is what the page's "reset this key" sends. `0F`, which the
//! page sends for "reset all keys", forgets both layers at once and is
//! never sent here.

use super::{cmd, wire, Board, CodecError, Dialect, Step, FN_KEY};

/// The base layer's number (the Fn layer is 2, and never written).
pub const BASE_LAYER: u8 = 1;

/// Milliseconds the page waits between two keys.
pub const KEY_PAUSE_MS: u32 = 200;

/// The media keys the maker's tool assigns, by its own numbers: E8 media
/// player, E9/EA volume down and up, EB mute, EC stop, ED/EF previous and
/// next track, EE play/pause, F0 mail, F1 home page, F2 calculator, F3–F6
/// browser back, forward, stop and refresh, F7 search, F8 favourites, F9 my
/// computer.
///
/// AJAZZ's pages also list FA and FC, screen brighter and darker. They are
/// left out: the Windows program has neither, and the pages themselves name
/// FB for "darker" in another place.
pub const MEDIA: [u8; 18] =
    [0xE8, 0xE9, 0xEA, 0xEB, 0xEC, 0xED, 0xEE, 0xEF, 0xF0, 0xF1, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8, 0xF9];

/// Whether the maker's tool lets a key become `code`: the keys of a full
/// keyboard (its picture shows every usage up to `65` but `32`, the
/// Japanese `87` and the modifiers) and [`MEDIA`].
pub fn is_target(code: u8) -> bool {
    matches!(code, 0x04..=0x31 | 0x33..=0x65 | 0x87 | 0xE0..=0xE7) || MEDIA.contains(&code)
}

/// Whether `key` is one of the board's keys that can be changed: all but Fn.
pub fn is_source(board: Board, key: u8) -> bool {
    board.dialect() == Dialect::Ff02 && key != FN_KEY && board.leds().any(|(_, hid)| hid == key)
}

/// Make `key` act as `code`.
pub fn assign(board: Board, key: u8, code: u8) -> Result<Vec<Step>, CodecError> {
    if board.dialect() != Dialect::Ff02 {
        // The other dialect only takes every key at once, and forgets the
        // ones it isn't told about.
        return Err(CodecError::Unsupported("changing a single key"));
    }
    if !is_source(board, key) {
        return Err(CodecError::Key(key));
    }
    if !is_target(code) && code != key {
        return Err(CodecError::Target(code));
    }
    Ok(vec![Step { wire: wire(cmd::KEY, &[BASE_LAYER, key, code]), pause_ms: KEY_PAUSE_MS }])
}

/// Give `key` its own function back.
pub fn reset(board: Board, key: u8) -> Result<Vec<Step>, CodecError> {
    assign(board, key, key)
}
