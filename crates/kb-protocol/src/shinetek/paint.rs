//! Colours stored key by key, on the `FF02` boards: `0B`, six packets
//! `F6`–`FB` of 18 colours, `0A`.
//!
//! The AK108 V2 has three such tables, and its page sends everything but
//! the closing `0A` twice. The colours painted before are lost, and the
//! keyboard can't be asked for them; its light goes back with an effect
//! packet ([`super::light::set`]).

use super::{cmd, color_parts, color_table, wire, Board, CodecError, Dialect, Step};
use crate::sonix::Rgb;

/// The number of the board's stored tables: what follows `0B`. The AK820
/// MAX has one, under number 0.
pub(super) fn tables(board: Board) -> &'static [u8] {
    match board {
        Board::Ak820Max => &[0],
        Board::Ak108V2 => &[1, 2, 3],
        Board::Ak820 => &[],
    }
}

/// Store the colour of each LED named, black for the rest, as the board's
/// first table, and show it.
pub fn store(board: Board, colors: &[(u8, Rgb)]) -> Result<Vec<Step>, CodecError> {
    let (Dialect::Ff02, Some(&first)) = (board.dialect(), tables(board).first()) else {
        return Err(CodecError::Unsupported("colours per key"));
    };
    let table = color_table(board, colors)?;
    let mut steps: Vec<Step> = Vec::new();
    for _ in 0..board.repeats() {
        if let Some(last) = steps.last_mut() {
            last.pause_ms = 100;
        }
        steps.push(Step { wire: wire(cmd::PAINT, &[first]), pause_ms: 10 });
        steps.extend(color_parts(cmd::PAINT_PARTS, &table).map(|wire| Step { wire, pause_ms: 3 }));
    }
    steps.push(Step { wire: wire(cmd::SAVE_PAINT, &[]), pause_ms: 10 });
    Ok(steps)
}
