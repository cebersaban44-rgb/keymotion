//! Where the keys are: `03 05 row`, 21 cells of 16 bits. The keyboard tells
//! its own drawing, so no list of layouts is needed.

use super::{data, u16_at, CodecError, COLS};

/// What fills a cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// A key one row high, this many quarter keys wide (4 to 25).
    Key {
        quarters: u8,
    },
    /// A key two rows high (the number pad's + and Enter).
    Tall,
    /// The ISO Enter: 1.5 keys wide above, 1.25 below, flush right.
    IsoEnter,
    Knob,
    /// A screen, in one of three sizes (raw 13, 14, 15).
    Screen(u8),
}

/// The widths of shapes 1–9, in quarter keys.
const WIDTHS: [u8; 9] = [4, 5, 6, 7, 8, 9, 10, 11, 25];

impl Shape {
    /// `None` for 0, a cell without a key.
    fn from_raw(raw: u8) -> Option<Self> {
        Some(match raw {
            1..=9 => Self::Key { quarters: WIDTHS[usize::from(raw) - 1] },
            10 => Self::Tall,
            11 => Self::IsoEnter,
            12 => Self::Knob,
            13..=15 => Self::Screen(raw),
            _ => return None,
        })
    }

    /// How wide it is at its widest, in quarter keys.
    pub fn width(self) -> u8 {
        match self {
            Self::Key { quarters } => quarters,
            Self::Tall | Self::Knob => 4,
            Self::IsoEnter => 6,
            Self::Screen(14) => 7,
            Self::Screen(_) => 8,
        }
    }

    /// How high it is, in quarter keys.
    pub fn height(self) -> u8 {
        match self {
            Self::Tall | Self::IsoEnter => 8,
            Self::Screen(15) => 7,
            _ => 4,
        }
    }

    /// Something to press or turn, not a screen.
    pub fn is_key(self) -> bool {
        !matches!(self, Self::Screen(_))
    }
}

/// One cell's place, its corner in quarter keys from the top left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub x: u8,
    pub y: u8,
    pub shape: Shape,
}

/// A row of cells; `None` where there is no key.
pub type PlaceRow = [Option<Place>; COLS as usize];

/// One cell: 5 bits of row, 7 of column, both in quarter keys, and 4 of
/// shape.
pub fn place(raw: u16) -> Option<Place> {
    let shape = Shape::from_raw((raw & 0x0F) as u8)?;
    Some(Place { x: ((raw >> 4) & 0x7F) as u8, y: (raw >> 11) as u8, shape })
}

/// The places in the reply to `03 05 row`.
pub fn parse_row(reply: &[u8]) -> Result<PlaceRow, CodecError> {
    let d = data(reply, 3, 2 * usize::from(COLS))?;
    let mut out = [None; COLS as usize];
    for (i, cell) in out.iter_mut().enumerate() {
        *cell = place(u16_at(d, 2 * i));
    }
    Ok(out)
}

/// Left, right, top, bottom, in quarter keys.
type Side = (u8, u8, u8, u8);

/// What a key covers, as boxes. The lower half of
/// the ISO Enter starts a quarter key further right, beside another key.
fn boxes(p: &Place) -> [Side; 2] {
    let (right, bottom) = (p.x + p.shape.width(), p.y + p.shape.height());
    let (middle, inset) = (p.y + 4, u8::from(p.shape == Shape::IsoEnter));
    [(p.x, right, p.y, middle), (p.x + inset, right, middle.min(bottom), bottom)]
}

/// Whether a keyboard can look like this: it has keys, and none lies on
/// another. If not, these bytes don't mean what this module thinks.
pub fn check(places: &[Place]) -> Result<(), CodecError> {
    let keys: Vec<_> = places.iter().filter(|p| p.shape.is_key()).map(boxes).collect();
    if keys.is_empty() {
        return Err(CodecError::Malformed("drawing (no keys)"));
    }
    let meet = |a: &Side, b: &Side| a.0 < b.1 && b.0 < a.1 && a.2 < b.3 && b.2 < a.3;
    let on_another = |(i, key): (usize, &[Side; 2])| keys[..i].iter().flatten().any(|b| key.iter().any(|a| meet(a, b)));
    if keys.iter().enumerate().any(on_another) {
        return Err(CodecError::Malformed("drawing (two keys in one place)"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spark::frame;

    fn raw(x: u16, y: u16, shape: u16) -> u16 {
        y << 11 | x << 4 | shape
    }

    #[test]
    fn a_cell_is_a_corner_and_a_shape() {
        assert_eq!(place(raw(0, 0, 1)), Some(Place { x: 0, y: 0, shape: Shape::Key { quarters: 4 } }));
        assert_eq!(place(raw(127, 31, 9)), Some(Place { x: 127, y: 31, shape: Shape::Key { quarters: 25 } }));
        assert_eq!(place(raw(15, 5, 0)), None, "an empty cell, wherever it says it is");
        assert_eq!(place(raw(60, 4, 11)).unwrap().shape, Shape::IsoEnter);
        for s in 1..=15 {
            let shape = place(raw(0, 0, s)).unwrap().shape;
            assert!((4..=25).contains(&shape.width()) && (4..=8).contains(&shape.height()), "{shape:?}");
            assert_eq!(shape.is_key(), s < 13);
        }
    }

    #[test]
    fn keys_lie_beside_each_other() {
        let keys = |list: &[(u16, u16, u16)]| -> Vec<Place> {
            list.iter().filter_map(|&(x, y, shape)| place(raw(x, y, shape))).collect()
        };
        assert!(check(&keys(&[])).is_err());
        assert!(check(&keys(&[(0, 0, 13)])).is_err(), "a screen alone");
        assert!(check(&keys(&[(0, 0, 1), (4, 0, 1), (0, 4, 9), (127, 31, 9)])).is_ok());
        assert!(check(&keys(&[(0, 0, 1), (3, 0, 1)])).is_err(), "side by side, a quarter too near");
        assert!(check(&keys(&[(0, 0, 10), (0, 4, 1)])).is_err(), "under the lower half of a tall key");
        // The key left of an ISO Enter's lower half reaches under its upper.
        assert!(check(&keys(&[(54, 9, 11), (51, 13, 1)])).is_ok());
        assert!(check(&keys(&[(54, 9, 11), (52, 13, 1)])).is_err());
        assert!(check(&keys(&[(54, 9, 11), (51, 9, 1)])).is_err());
        // What a screen shares its place with doesn't matter.
        assert!(check(&keys(&[(0, 0, 1), (0, 0, 14)])).is_ok());
    }

    #[test]
    fn a_row_has_21_cells_behind_its_number() {
        let mut bytes = vec![3, 5, 2];
        bytes.extend((0..21).flat_map(|i| raw(4 * i, 8, 1).to_le_bytes()));
        // What follows the 21 cells is not theirs.
        bytes.extend([0xFF; 19]);
        let row = parse_row(&frame::wire(&bytes)[1..]).unwrap();
        assert_eq!(row[20], Some(Place { x: 80, y: 8, shape: Shape::Key { quarters: 4 } }));
        assert_eq!(row.iter().flatten().count(), 21);
        assert!(parse_row(&bytes[..40]).is_err());
    }
}
