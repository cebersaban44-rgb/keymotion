//! Keyboards that describe themselves: USB vendor `1CA6`, among them the
//! AJAZZ AK820 V2 (`1CA6:090E`) and AK980 MAX (`1CA6:5405`). Their chip
//! maker's platform is called SparkLink.
//!
//! Every fact here is read from the vendor's own program for the AK820 V2
//! (K1: "AJAZZ Driver (X)", the packet builders and parsers of its script)
//! unless it says otherwise. **K0** marks what one other project measured on
//! one keyboard of the platform (an SU66 Max, `1CA6:3009`). No reply of an
//! AJAZZ keyboard has been seen yet.
//!
//! Wire format:
//! * 64-byte output and input reports on usage page `FFB0`, usage 1, without
//!   a report ID (Windows takes 65 bytes, `00` first).
//! * `GROUP COMMAND ARGUMENTS…`, then zeros. No checksum, no length, no
//!   sequence number: **a request cut short is another valid request**, and
//!   `02 01` with zeros after it is a factory reset. 16-bit values are
//!   little-endian.
//! * The reply repeats the request's bytes and puts its data after them.
//!   `FF` in the second byte, or in the third where the request had an
//!   argument there, means "I don't know that" (K0).
//! * Replies go to every program that has the keyboard open (K0), and the
//!   keyboard sends some of the same reports by itself when its own keys
//!   change something ([`frame::notice`]). So a report is a reply only when
//!   it repeats the whole request ([`frame::echoes`]).
//!
//! In group `02` a zero third byte does not mean "read": `02 03 00` lists,
//! `02 01 00` erases everything, `02 06 00` starts a calibration. The
//! [`guard`] therefore knows whole packets, not commands.
//!
//! What can be asked is [`Read`], what could be written [`Write`]. The guard
//! lets reads through only: each write opens with the package that uses it.
//!
//! The keys sit in a grid of [`ROWS`] × [`COLS`] cells, the same for places
//! ([`layout`]), key codes ([`keymap`]) and lamps ([`light`]). There are
//! [`LAYERS`] layers. A request about keys means the active profile, and in
//! `03 01` and `03 04` the active system (Windows or Mac).

pub mod frame;
pub mod global;
pub mod guard;
pub mod info;
pub mod keymap;
pub mod layout;
pub mod light;
pub mod macros;
mod request;

pub use request::{Read, Write};

/// Rows of the key grid.
pub const ROWS: u8 = 6;
/// Columns of the key grid.
pub const COLS: u8 = 21;
/// Cells of the key grid; a key's cell is also its lamp.
pub const CELLS: usize = ROWS as usize * COLS as usize;
/// Key layers: the base layer and three Fn layers.
pub const LAYERS: u8 = 4;

/// The cell in `row` and `col`, 0–125.
pub fn cell(row: u8, col: u8) -> Option<u8> {
    (row < ROWS && col < COLS).then(|| row * COLS + col)
}

/// The row and column of `cell`.
pub fn row_col(cell: u8) -> Option<(u8, u8)> {
    (usize::from(cell) < CELLS).then_some((cell / COLS, cell % COLS))
}

/// Which of the two sets of key layers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum System {
    Windows,
    Mac,
}

impl System {
    pub fn byte(self) -> u8 {
        match self {
            Self::Windows => 0,
            Self::Mac => 1,
        }
    }

    pub fn from_byte(b: u8) -> Option<Self> {
        [Self::Windows, Self::Mac].into_iter().find(|s| s.byte() == b)
    }
}

/// What a value or a reply violates.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CodecError {
    #[error("{field} {value} is outside {min}–{max}")]
    Range { field: &'static str, value: u32, min: u32, max: u32 },
    #[error("malformed {0}")]
    Malformed(&'static str),
    #[error("not possible on this keyboard: {0}")]
    Unsupported(&'static str),
    #[error("invalid {0}")]
    Invalid(&'static str),
}

pub(crate) fn range(field: &'static str, value: u32, min: u32, max: u32) -> Result<(), CodecError> {
    if (min..=max).contains(&value) {
        Ok(())
    } else {
        Err(CodecError::Range { field, value, min, max })
    }
}

/// The data of a reply: its bytes from `at` on, `len` of them.
pub(crate) fn data(reply: &[u8], at: usize, len: usize) -> Result<&[u8], CodecError> {
    if reply.len() != frame::REPORT_LEN {
        return Err(CodecError::Malformed("reply length"));
    }
    reply.get(at..at + len).ok_or(CodecError::Malformed("reply length"))
}

pub(crate) fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_are_rows_of_21() {
        assert_eq!((cell(0, 0), cell(0, 20), cell(1, 0), cell(5, 20)), (Some(0), Some(20), Some(21), Some(125)));
        assert_eq!((cell(6, 0), cell(0, 21)), (None, None));
        for c in 0..=255u8 {
            assert_eq!(row_col(c).and_then(|(r, k)| cell(r, k)), (usize::from(c) < CELLS).then_some(c));
        }
    }
}
