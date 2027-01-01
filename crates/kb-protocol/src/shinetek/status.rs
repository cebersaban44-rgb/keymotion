//! The status of an `FF02` board: `0E`, read only.
//!
//! The keyboard answers `AA 55 CC 33 0E` and:
//!
//! | Byte | Meaning |
//! |---|---|
//! | 5 | battery in percent; more than 100 means nothing |
//! | 6 | 3 on the cable, 1 through the receiver, 0 receiver without its keyboard |
//! | 7 | charging |
//! | 8–11 | USB vendor and product id, high byte first |
//! | 12–13 | firmware version, high byte first |
//! | 14–18 | the light: effect−1, colour, brightness−1, speed−1, direction |
//! | 19 | 1: the light was just changed with the keyboard's own keys; `AA`: the keyboard was reset to its factory state |
//!
//! It also sends the same report unasked, every few seconds and at each of
//! the two events. Some firmware leaves everything from byte 8 on empty.
//!
//! The light's bytes stand in **another order** than in the packet that sets
//! it ([`super::light`]): copied over as they are, they would set a
//! different light. AJAZZ's page for the AK820 MAX reads them only when
//! byte 19 is 1 and byte 14 is not the live mode's own number, so nothing
//! else is taken for the running light. Its page for the AK108 V2 looks at
//! none of them, byte 19 included: there a status says nothing about the
//! light or a reset ([`tells_its_light`]).

use super::light::Light;
use super::{cmd, live, wire, Board, CodecError, Dialect, FF01_REPORT_ID, MAGIC, REPORT_LEN};

/// The request.
pub fn request(board: Board) -> Result<Vec<u8>, CodecError> {
    match board.dialect() {
        Dialect::Ff02 => Ok(wire(cmd::STATUS, &[])),
        Dialect::Ff01 => Err(CodecError::Unsupported("this keyboard has no status to ask for")),
    }
}

/// Whether `board` says by itself that its light was changed, and to what.
pub fn tells_its_light(board: Board) -> bool {
    board == Board::Ak820Max
}

/// Where the keyboard is connected, as it says itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    Cable,
    Receiver,
    /// The receiver answers, its keyboard is off or away.
    Away,
    Other(u8),
}

/// What the keyboard says happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    None,
    /// The light was changed with the keyboard's own keys.
    LightChanged,
    /// The keyboard was reset to its factory state.
    FactoryReset,
    Other(u8),
}

/// The light the keyboard says it changed to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    /// One of the board's effects, ready to be set again.
    Effect(Light),
    /// The colours painted key by key.
    Painted,
    /// The live mode, which a program opened.
    Live,
    /// Bytes 14–18 as they came: nothing that is known.
    Unknown([u8; 5]),
}

/// A status report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    /// Percent.
    pub battery: Option<u8>,
    pub link: Link,
    /// Byte 7 as it came: the makers' tools show a charging sign for it.
    pub charge: u8,
    /// USB vendor and product id; `None` on firmware that leaves them empty.
    pub ids: Option<(u16, u16)>,
    /// `None` on firmware that leaves it empty.
    pub firmware: Option<u16>,
    pub event: Event,
    /// Only with [`Event::LightChanged`].
    pub shown: Option<Shown>,
}

/// The AK820 MAX's running effect while its painted colours show: the
/// page takes the first two numbers for them, and the last is the one it
/// sends to show them (`07 17`), should the keyboard say that one back.
const PAINTED: [u8; 3] = [0x13, 0x14, 0x17];

/// Whether `report` (64 bytes, no report ID) is a status report.
pub fn is_status(report: &[u8]) -> bool {
    report.len() == REPORT_LEN && report[..4] == MAGIC && report[4] == cmd::STATUS
}

impl Status {
    /// `None` when `report` is no status report.
    pub fn parse(board: Board, report: &[u8]) -> Option<Self> {
        if board.dialect() != Dialect::Ff02 || !is_status(report) {
            return None;
        }
        let pair = |at: usize| u16::from_be_bytes([report[at], report[at + 1]]);
        let event = match report[19] {
            _ if !tells_its_light(board) => Event::None,
            0 => Event::None,
            1 => Event::LightChanged,
            0xAA => Event::FactoryReset,
            other => Event::Other(other),
        };
        let light = [report[14], report[15], report[16], report[17], report[18]];
        Some(Self {
            battery: Some(report[5]).filter(|&b| b <= 100),
            link: match report[6] {
                0 => Link::Away,
                1 => Link::Receiver,
                3 => Link::Cable,
                other => Link::Other(other),
            },
            charge: report[7],
            ids: Some((pair(8), pair(10))).filter(|&ids| ids != (0, 0)),
            firmware: Some(pair(12)).filter(|&v| v != 0),
            event,
            shown: (event == Event::LightChanged).then(|| shown(board, light)),
        })
    }

    /// Whether the report can be `board`'s own: its ids, or none at all.
    pub fn is_from(&self, board: Board) -> bool {
        self.ids.is_none_or(|ids| Board::from_usb(ids.0, ids.1) == Some(board))
    }
}

/// Bytes 14–18, put into the order [`super::light`] sets them in.
fn shown(board: Board, reported: [u8; 5]) -> Shown {
    let [effect, color, brightness, speed, direction] = reported;
    if live::start_data(board).is_some_and(|start| start[0] == effect) {
        return Shown::Live;
    }
    if PAINTED.contains(&effect) {
        return Shown::Painted;
    }
    let spec = board.effects().iter().find(|e| e.effect.checked_sub(1) == Some(effect));
    let Some(spec) = spec else { return Shown::Unknown(reported) };
    // A knob the effect lacks may hold anything: the tool's value goes there.
    let light = Light {
        effect: spec.effect,
        brightness: brightness.saturating_add(1),
        speed: speed.saturating_add(1),
        reversed: direction == 1,
        color,
    };
    let known = !spec.direction || direction <= 1;
    match light.fitted(board) {
        Ok(fitted) if known => Shown::Effect(fitted),
        _ => Shown::Unknown(reported),
    }
}

/// The firmware version in the AK820's feature report `07` (`report` starts
/// with that ID): two bytes, high one first. The only thing its maker's page
/// reads from it.
pub fn ff01_version(report: &[u8]) -> Option<u16> {
    match report {
        [FF01_REPORT_ID, high, low, ..] => Some(u16::from_be_bytes([*high, *low])).filter(|&v| v != 0),
        _ => None,
    }
}
