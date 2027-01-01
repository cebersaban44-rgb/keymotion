//! Colours stored key by key, on the `FF02` boards: `0B`, six packets
//! `F6`–`FB` of 18 colours, `0A`.
//!
//! * AK820 MAX: its Windows program first switches to "own colours" with an
//!   effect packet, its page does not. The program's sequence is the one
//!   sent here: a sister board's owner recorded it whole, and a real
//!   AK820 MAX obeyed it. Nobody has seen the page's shorter one at work.
//! * AK108 V2: three such tables, and its page sends everything but the
//!   closing `0A` twice.
//!
//! The colours painted before are lost, and the keyboard can't be asked for
//! them; its light goes back with an effect packet ([`super::light::set`]).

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

/// The five data bytes of the `07` that goes before `0B` where the board's
/// tool sends one: "own colours", with the knobs it sends along.
pub(super) fn mode_data(board: Board) -> Option<[u8; 5]> {
    match board {
        Board::Ak820Max => Some([0x17, 4, 3, 0, 7]),
        Board::Ak108V2 | Board::Ak820 => None,
    }
}

/// Store the colour of each LED named, black for the rest, as the board's
/// first table, and show it.
pub fn store(board: Board, colors: &[(u8, Rgb)]) -> Result<Vec<Step>, CodecError> {
    let (Dialect::Ff02, Some(&first)) = (board.dialect(), tables(board).first()) else {
        return Err(CodecError::Unsupported("colours per key"));
    };
    let table = color_table(board, colors)?;
    let mut steps = Vec::new();
    if let Some(mode) = mode_data(board) {
        steps.push(Step { wire: wire(cmd::EFFECT, &mode), pause_ms: 50 });
    }
    for pass in 1..=board.repeats() {
        steps.push(Step { wire: wire(cmd::PAINT, &[first]), pause_ms: 10 });
        steps.extend(color_parts(cmd::PAINT_PARTS, &table).map(|wire| Step { wire, pause_ms: 3 }));
        if let Some(last) = steps.last_mut().filter(|_| pass < board.repeats()) {
            last.pause_ms += 100;
        }
    }
    steps.push(Step { wire: wire(cmd::SAVE_PAINT, &[]), pause_ms: 10 });
    Ok(steps)
}
