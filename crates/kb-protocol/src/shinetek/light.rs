//! The lighting effect: `07`, five bytes, on both dialects.
//!
//! * `FF02`: `AA 55 CC 33 07 EFFECT−1 BRIGHTNESS−1 SPEED−1 DIRECTION COLOUR`;
//! * `FF01`: report `07`: `FF FF EFFECT−1 BRIGHTNESS−1 SPEED−1 00 00`.
//!
//! Each board has its own menu, and every effect its own knobs. Where the
//! maker's tool shows no knob it still sends a value: its default. Those
//! are the only values taken here, so the packets of a board can be
//! counted, and a light the tool could never set is never sent.

use super::{cmd, range, wire, Board, CodecError, Dialect, Step, FF01_REPORT_ID, FF01_WIRE_LEN};

/// The highest brightness and speed.
pub const MAX_STEP: u8 = 5;
/// The colour number that stands for "rainbow", and what the makers' tools
/// send for an effect without a colour choice.
pub const RAINBOW: u8 = 7;
/// The speed AJAZZ's pages send for an effect without a speed choice.
const PAGE_PLAIN_SPEED: u8 = 3;
/// The speed its Windows program sends there. It knows the AK820 MAX only.
const WINDOWS_PLAIN_SPEED: u8 = 4;

/// What is sent as the speed of an effect without a speed choice. On the
/// AK820 MAX both tools' values pass the guard, and the Windows program's is
/// written: it is the one a real keyboard was seen to take, at every
/// brightness and in every colour.
pub const fn plain_speed(board: Board) -> u8 {
    match board {
        Board::Ak820Max => WINDOWS_PLAIN_SPEED,
        Board::Ak108V2 | Board::Ak820 => PAGE_PLAIN_SPEED,
    }
}

/// What the eight colour numbers of an effect are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Colors {
    /// No choice.
    None,
    /// Red, green, blue, yellow, purple, cyan, white, rainbow.
    Palette,
    /// Eight fades between two colours ([`GRADIENTS`]).
    Gradients,
}

/// The palette's fixed colours, by colour number; 7 is [`RAINBOW`].
pub const PALETTE: [[u8; 3]; 7] =
    [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 0], [255, 0, 255], [0, 255, 255], [255, 255, 255]];

/// The fades of [`Colors::Gradients`], by colour number: from, to (as
/// AJAZZ's page draws them).
pub const GRADIENTS: [[[u8; 3]; 2]; 8] = [
    [[255, 255, 0], [255, 0, 0]],
    [[255, 255, 0], [0, 255, 0]],
    [[136, 0, 255], [0, 0, 255]],
    [[0, 255, 255], [0, 255, 0]],
    [[0, 255, 255], [0, 0, 255]],
    [[255, 255, 255], [255, 0, 0]],
    [[255, 255, 255], [0, 255, 0]],
    [[255, 255, 255], [0, 0, 255]],
];

/// An effect of a board and the knobs it has. Every effect has brightness.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectSpec {
    /// The maker's number, from 1.
    pub effect: u8,
    pub speed: bool,
    /// It can run the other way round.
    pub direction: bool,
    pub colors: Colors,
}

const fn spec(effect: u8, speed: bool, direction: bool, colors: Colors) -> EffectSpec {
    EffectSpec { effect, speed, direction, colors }
}

/// AK820 MAX. The page and the Windows program (`kb-k600t.xml`) list the
/// same 16 effects; the direction is the Windows program's.
const AK820_MAX: [EffectSpec; 16] = [
    spec(1, true, true, Colors::Palette),
    spec(2, true, false, Colors::None),
    spec(3, true, true, Colors::Palette),
    spec(4, true, false, Colors::Palette),
    spec(5, true, false, Colors::None),
    spec(6, true, true, Colors::Palette),
    spec(7, false, false, Colors::Palette),
    spec(8, true, false, Colors::Palette),
    spec(9, true, true, Colors::Palette),
    spec(11, true, false, Colors::Palette),
    spec(12, true, false, Colors::Palette),
    spec(15, true, false, Colors::Palette),
    spec(16, true, false, Colors::Palette),
    spec(17, true, false, Colors::Palette),
    spec(18, true, false, Colors::Palette),
    spec(19, true, true, Colors::Palette),
];

/// AK108 V2: its page is the only tool there is, and offers no direction.
const AK108_V2: [EffectSpec; 20] = [
    spec(1, true, false, Colors::Palette),
    spec(2, true, false, Colors::None),
    spec(3, true, false, Colors::Palette),
    spec(4, true, false, Colors::Palette),
    spec(5, true, false, Colors::None),
    spec(6, true, false, Colors::Palette),
    spec(7, false, false, Colors::Palette),
    spec(8, true, false, Colors::Palette),
    spec(9, true, false, Colors::Palette),
    spec(10, true, false, Colors::Gradients),
    spec(11, true, false, Colors::Palette),
    spec(12, true, false, Colors::Palette),
    spec(13, true, false, Colors::Palette),
    spec(14, true, false, Colors::Palette),
    spec(15, true, false, Colors::Palette),
    spec(16, true, false, Colors::Palette),
    spec(17, true, false, Colors::Palette),
    spec(18, true, false, Colors::Palette),
    spec(19, true, false, Colors::Palette),
    spec(20, true, false, Colors::Palette),
];

/// AK820: one colour of light, so neither colour nor direction. There is no
/// effect 2.
const AK820: [EffectSpec; 19] = [
    spec(1, false, false, Colors::None),
    spec(3, true, false, Colors::None),
    spec(4, true, false, Colors::None),
    spec(5, true, false, Colors::None),
    spec(6, true, false, Colors::None),
    spec(7, true, false, Colors::None),
    spec(8, true, false, Colors::None),
    spec(9, true, false, Colors::None),
    spec(10, true, false, Colors::None),
    spec(11, true, false, Colors::None),
    spec(12, true, false, Colors::None),
    spec(13, true, false, Colors::None),
    spec(14, true, false, Colors::None),
    spec(15, true, false, Colors::None),
    spec(16, true, false, Colors::None),
    spec(17, true, false, Colors::None),
    spec(18, true, false, Colors::None),
    spec(19, true, false, Colors::None),
    spec(20, true, false, Colors::None),
];

pub(super) fn menu(board: Board) -> &'static [EffectSpec] {
    match board {
        Board::Ak820Max => &AK820_MAX,
        Board::Ak108V2 => &AK108_V2,
        Board::Ak820 => &AK820,
    }
}

/// A light as a person sets it. A knob the effect lacks is not looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Light {
    /// The maker's number, from 1.
    pub effect: u8,
    /// 1–5.
    pub brightness: u8,
    /// 1–5.
    pub speed: u8,
    pub reversed: bool,
    /// 0–7 ([`Colors`]).
    pub color: u8,
}

impl Light {
    /// The light the `FF02` boards leave the factory with, as AJAZZ's page
    /// has it.
    pub const FACTORY: Self = Self { effect: 1, brightness: 5, speed: 3, reversed: false, color: RAINBOW };

    /// This light as `board` takes it: a knob the effect lacks set to what
    /// the maker's tool sends for it. An error when the board has no such
    /// effect, or a knob it does have is out of its range.
    pub fn fitted(self, board: Board) -> Result<Self, CodecError> {
        let spec = board.effects().iter().find(|e| e.effect == self.effect).ok_or(CodecError::Effect(self.effect))?;
        range("brightness", self.brightness, 1, MAX_STEP)?;
        if spec.speed {
            range("speed", self.speed, 1, MAX_STEP)?;
        }
        if spec.colors != Colors::None {
            range("colour", self.color, 0, RAINBOW)?;
        }
        Ok(Self {
            effect: self.effect,
            brightness: self.brightness,
            speed: if spec.speed { self.speed } else { plain_speed(board) },
            reversed: spec.direction && self.reversed,
            color: if spec.colors == Colors::None { RAINBOW } else { self.color },
        })
    }
}

/// What the maker's tool sends to show `light`, in order. The keyboard
/// answers none of it.
pub fn set(board: Board, light: Light) -> Result<Vec<Step>, CodecError> {
    let l = light.fitted(board)?;
    let (effect, brightness, speed) = (l.effect - 1, l.brightness - 1, l.speed - 1);
    Ok(match board.dialect() {
        Dialect::Ff02 => {
            repeated(board, &wire(cmd::EFFECT, &[effect, brightness, speed, u8::from(l.reversed), l.color]))
        }
        Dialect::Ff01 => {
            let mut w = vec![0u8; FF01_WIRE_LEN];
            w[0] = FF01_REPORT_ID;
            w[1..6].copy_from_slice(&[0xFF, 0xFF, effect, brightness, speed]);
            // The page waits 10 ms; a sister board needed 100 ms between
            // writes in another project's hands.
            vec![Step { wire: w, pause_ms: 100 }]
        }
    })
}

/// An `07` packet as often as the board's tool sends it, with its silences:
/// 50 ms after the first, 10 ms after the second.
pub(super) fn repeated(board: Board, wire: &[u8]) -> Vec<Step> {
    [50, 10]
        .into_iter()
        .take(usize::from(board.repeats()))
        .map(|pause_ms| Step { wire: wire.to_vec(), pause_ms })
        .collect()
}

/// The light in an `07` packet's five data bytes, `None` for one the
/// board's own tools never send. Stricter than [`Light::fitted`]: a knob
/// the effect lacks must hold the tool's own value.
pub(super) fn parse(board: Board, data: [u8; 5]) -> Option<Light> {
    let [effect, brightness, speed, direction, color] = data;
    let spec = board.effects().iter().find(|e| e.effect.checked_sub(1) == Some(effect))?;
    let speed_ok = if spec.speed {
        speed < MAX_STEP
    } else {
        speed == PAGE_PLAIN_SPEED - 1 || (board == Board::Ak820Max && speed == WINDOWS_PLAIN_SPEED - 1)
    };
    let direction_ok = direction == 0 || (spec.direction && direction == 1);
    let color_ok = color == RAINBOW || (spec.colors != Colors::None && color < RAINBOW);
    if brightness >= MAX_STEP || !speed_ok || !direction_ok || !color_ok {
        return None;
    }
    Some(Light { effect: spec.effect, brightness: brightness + 1, speed: speed + 1, reversed: direction == 1, color })
}
