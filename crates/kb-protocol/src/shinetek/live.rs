//! Live light and the colours the LEDs show, on the `FF02` boards.
//!
//! AJAZZ's music mode is the only thing that sends live frames, in three
//! steps: the page switches the keyboard into its live mode ([`start`]),
//! its helper program sends frames ([`frame`]) as long as the music plays,
//! and the page then sets an effect again ([`super::light::set`]). Two
//! projects saw the keyboard go back to its effect by itself when the
//! frames stopped, in another mode; the maker doesn't count on it, and
//! neither does anything here.
//!
//! A frame is six packets `F0`–`F5` of 18 colours. The number after the
//! last one stores colours instead ([`super::paint`]).

use super::light::repeated;
use super::{
    cmd, color_parts, color_table, wire, Board, CodecError, Dialect, Step, LEDS, MAGIC, PART_LEDS, REPORT_LEN,
};
use crate::sonix::Rgb;

/// Milliseconds between the parts of a frame. The helper program sends them
/// without a pause, the page and the Windows program 1 and 3 ms apart.
pub const PART_PAUSE_MS: u32 = 3;

/// The five data bytes of the `07` that starts the live mode: "music" on
/// each board's page, with the knobs it sends along.
pub(super) fn start_data(board: Board) -> Option<[u8; 5]> {
    match board {
        Board::Ak820Max => Some([0xAA, 0, 0, 0, 0]),
        Board::Ak108V2 => Some([0x7F, 4, 2, 0, 7]),
        Board::Ak820 => None,
    }
}

const NO_LIVE: CodecError = CodecError::Unsupported("live light");

/// Switch the keyboard into its live mode.
pub fn start(board: Board) -> Result<Vec<Step>, CodecError> {
    let data = start_data(board).ok_or(NO_LIVE)?;
    Ok(repeated(board, &wire(cmd::EFFECT, &data)))
}

/// One frame: the colour of each LED named, black for the rest.
pub fn frame(board: Board, colors: &[(u8, Rgb)]) -> Result<Vec<Step>, CodecError> {
    if start_data(board).is_none() {
        return Err(NO_LIVE);
    }
    let table = color_table(board, colors)?;
    Ok(color_parts(cmd::LIVE_PARTS, &table).map(|wire| Step { wire, pause_ms: PART_PAUSE_MS }).collect())
}

/// Ask for part `part` (0–5) of the colours the LEDs show now.
pub fn read_request(board: Board, part: usize) -> Result<Vec<u8>, CodecError> {
    if board.dialect() != Dialect::Ff02 {
        return Err(CodecError::Unsupported("reading the colours"));
    }
    let named = cmd::LIVE_PARTS.get(part).ok_or(CodecError::Range {
        field: "part",
        value: u8::try_from(part).unwrap_or(u8::MAX),
        min: 0,
        max: 5,
    })?;
    Ok(wire(cmd::READ_COLORS, &[*named]))
}

/// The 18 colours in an answer to [`read_request`]. The page checks only
/// that its first five bytes are not all zero; here they must be the
/// request's own. The answer does not say which part it is, so parts are
/// asked for one at a time.
pub fn parse_part(report: &[u8]) -> Option<[Rgb; PART_LEDS]> {
    if report.len() != REPORT_LEN || report[..4] != MAGIC || report[4] != cmd::READ_COLORS {
        return None;
    }
    let mut colors = [[0u8; 3]; PART_LEDS];
    for (color, bytes) in colors.iter_mut().zip(report[5..].chunks_exact(3)) {
        color.copy_from_slice(bytes);
    }
    Some(colors)
}

/// Parts in a frame, and in a full read.
pub const PARTS: usize = LEDS / PART_LEDS;
