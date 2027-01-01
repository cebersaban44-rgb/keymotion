//! Macros: `07 01` and `07 03` read, `07 02` and `07 04` write. How often a
//! macro plays is kept with the macro, not with the key that starts it.

use super::request::MACRO_PARTS;
use super::{data, range, u16_at, CodecError};
use crate::sonix::keymap::is_key_usage;
use crate::sonix::macros::{MacroStep as Step, StepKind};

/// Steps in one part of `07 03` and `07 04`.
pub const STEPS_PER_PART: usize = 15;
/// The longest pause after a step: 15 bits of milliseconds.
pub const MAX_DELAY_MS: u16 = 0x7FFF;
/// The most often a macro can repeat (AJAZZ's program allows no more).
pub const MAX_REPEAT: u16 = 9999;

/// How a macro plays. AJAZZ's program shows the four modes 0–3 all as "on
/// a click, this many times"; it isn't known what sets them apart, so only
/// 0 is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Play {
    /// Mode 0–3: so many times for one press.
    Times(u8),
    /// Mode 4: again and again while the key is held, stopping at once.
    WhileHeldStop,
    /// Mode 5: the same, but the round that runs is finished.
    WhileHeldFinish,
}

impl Play {
    pub fn byte(self) -> u8 {
        match self {
            Self::Times(mode) => mode,
            Self::WhileHeldStop => 4,
            Self::WhileHeldFinish => 5,
        }
    }

    pub fn from_byte(b: u8) -> Option<Self> {
        Some(match b {
            0..=3 => Self::Times(b),
            4 => Self::WhileHeldStop,
            5 => Self::WhileHeldFinish,
            _ => return None,
        })
    }

    /// The repeat count written beside it: a macro that plays while held
    /// carries `FFFF`.
    pub fn repeat(self, times: u16) -> u16 {
        match self {
            Self::Times(_) => times,
            _ => u16::MAX,
        }
    }
}

/// `07 01 slot`: a macro's length and how it plays, as the bytes are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MacroHead {
    /// 1 when there is a macro.
    pub valid: u8,
    pub steps: u16,
    pub repeat: u16,
    /// See [`Play`].
    pub play: u8,
}

impl MacroHead {
    /// What AJAZZ's program writes to take a macro out of its slot.
    pub const EMPTY: Self = Self { valid: 1, steps: 0, repeat: 1, play: 0 };
    /// How memory reads that was never written to.
    pub const ERASED: Self = Self { valid: 0xFF, steps: u16::MAX, repeat: u16::MAX, play: 0xFF };

    /// There is no macro: none of its steps, or never anything.
    pub fn is_empty(self) -> bool {
        (self.valid <= 1 && self.steps == 0) || self == Self::ERASED
    }

    pub fn parse(reply: &[u8]) -> Result<Self, CodecError> {
        let d = data(reply, 3, 6)?;
        Ok(Self { valid: d[0], steps: u16_at(d, 1), repeat: u16_at(d, 3), play: d[5] })
    }

    /// The head of a macro somebody made. Of the modes that play it so many
    /// times only 0 is written ([`Play`]).
    pub fn chosen(steps: u16, play: Play, times: u16) -> Result<Self, CodecError> {
        range("macro steps", steps.into(), 1, u32::from(MACRO_PARTS) * STEPS_PER_PART as u32)?;
        match play {
            Play::Times(0) => range("macro repeat", times.into(), 1, MAX_REPEAT.into())?,
            Play::Times(_) => return Err(CodecError::Unsupported("a macro play mode nobody knows apart")),
            Play::WhileHeldStop | Play::WhileHeldFinish => {}
        }
        Ok(Self { valid: 1, steps, repeat: play.repeat(times), play: play.byte() })
    }

    /// Whether [`Self::chosen`] makes it.
    pub fn can_be_chosen(self) -> bool {
        Play::from_byte(self.play).is_some_and(|play| Self::chosen(self.steps, play, self.repeat) == Ok(self))
    }

    /// Parts to ask for its steps; an error for a length no macro can have
    /// (an erased slot could read `FFFF`).
    pub fn parts(self) -> Result<u8, CodecError> {
        let parts = self.steps.div_ceil(STEPS_PER_PART as u16);
        u8::try_from(parts).ok().filter(|&p| p <= MACRO_PARTS).ok_or(CodecError::Malformed("macro length"))
    }

    pub(super) fn bytes(self) -> Result<[u8; 6], CodecError> {
        range("macro valid", self.valid.into(), 0, 1)?;
        if Play::from_byte(self.play).is_none() {
            return Err(CodecError::Invalid("macro play mode"));
        }
        let (steps, repeat) = (self.steps.to_le_bytes(), self.repeat.to_le_bytes());
        Ok([self.valid, steps[0], steps[1], repeat[0], repeat[1], self.play])
    }
}

/// One step: press or release, then wait. 32 bits: down or up, 15 bits of
/// pause, 16 bits of key code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MacroStep {
    pub down: bool,
    pub delay_ms: u16,
    /// A code as a key carries it ([`super::keymap::Code`]).
    pub code: u16,
}

impl MacroStep {
    pub fn from_bytes(b: [u8; 4]) -> Self {
        let raw = u32::from_le_bytes(b);
        Self { down: raw >> 31 == 1, delay_ms: (raw >> 16) as u16 & MAX_DELAY_MS, code: raw as u16 }
    }

    pub fn bytes(self) -> Result<[u8; 4], CodecError> {
        range("macro pause", self.delay_ms.into(), 0, MAX_DELAY_MS.into())?;
        Ok((u32::from(self.down) << 31 | u32::from(self.delay_ms) << 16 | u32::from(self.code)).to_le_bytes())
    }

    /// The app's step, when it presses or releases a key of the keyboard.
    pub fn to_step(self) -> Option<Step> {
        let code = u8::try_from(self.code).ok().filter(|&c| is_key_usage(c) || (0xE0..=0xE7).contains(&c))?;
        let kind = if self.down { StepKind::KeyDown } else { StepKind::KeyUp };
        Some(Step::new(kind, code, self.delay_ms))
    }

    /// The step for one of the app's. Mouse buttons are refused: how a macro
    /// carries one has not been seen.
    pub fn from_step(step: &Step) -> Result<Self, CodecError> {
        let down = match step.kind {
            StepKind::KeyDown => true,
            StepKind::KeyUp => false,
            StepKind::MouseDown | StepKind::MouseUp => {
                return Err(CodecError::Unsupported("a mouse button in a macro"))
            }
        };
        if !is_key_usage(step.code) && !(0xE0..=0xE7).contains(&step.code) {
            return Err(CodecError::Invalid("macro step: unknown key"));
        }
        range("macro pause", step.delay_ms.into(), 0, MAX_DELAY_MS.into())?;
        Ok(Self { down, delay_ms: step.delay_ms, code: step.code.into() })
    }
}

/// One part as the wire has it: these steps, and zeros behind them.
pub fn whole_part(steps: &[MacroStep]) -> [MacroStep; STEPS_PER_PART] {
    std::array::from_fn(|i| steps.get(i).copied().unwrap_or_default())
}

/// The 15 steps in the reply to `07 03 slot part`; the last part's steps
/// past the macro's length are not its own.
pub fn steps(reply: &[u8]) -> Result<[MacroStep; STEPS_PER_PART], CodecError> {
    let d = data(reply, 4, 4 * STEPS_PER_PART)?;
    let mut out = [MacroStep::default(); STEPS_PER_PART];
    for (step, b) in out.iter_mut().zip(d.chunks_exact(4)) {
        *step = MacroStep::from_bytes([b[0], b[1], b[2], b[3]]);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spark::frame;

    #[test]
    fn a_step_keeps_all_its_bits() {
        for (down, delay_ms, code) in [(true, 0, 4), (false, MAX_DELAY_MS, 0xE7), (true, 0x1234, 0xF50F)] {
            let s = MacroStep { down, delay_ms, code };
            assert_eq!(MacroStep::from_bytes(s.bytes().unwrap()), s);
        }
        assert_eq!(MacroStep { down: true, delay_ms: 10, code: 0x29 }.bytes().unwrap(), [0x29, 0, 10, 0x80]);
        assert!(MacroStep { down: true, delay_ms: 0x8000, code: 4 }.bytes().is_err());
    }

    #[test]
    fn the_apps_steps_go_there_and_back() {
        let step = Step::new(StepKind::KeyUp, 0xE1, 250);
        assert_eq!(MacroStep::from_step(&step).unwrap().to_step(), Some(step));
        assert!(MacroStep::from_step(&Step::new(StepKind::MouseDown, 1, 0)).is_err());
        assert!(MacroStep::from_step(&Step::new(StepKind::KeyDown, 0xFF, 0)).is_err());
        assert!(MacroStep::from_step(&Step::new(StepKind::KeyDown, 4, 0x8000)).is_err());
        assert_eq!(MacroStep { down: true, delay_ms: 0, code: 0x4100 }.to_step(), None);
    }

    #[test]
    fn a_macro_says_its_length_and_how_it_plays() {
        let reply = frame::wire(&[7, 1, 3, 1, 17, 0, 0xFF, 0xFF, 5])[1..].to_vec();
        let head = MacroHead::parse(&reply).unwrap();
        assert_eq!(head, MacroHead { valid: 1, steps: 17, repeat: 0xFFFF, play: 5 });
        assert_eq!((head.parts(), MacroHead::default().parts()), (Ok(2), Ok(0)));
        assert_eq!(MacroHead { steps: 960, ..head }.parts(), Ok(64));
        assert!(
            MacroHead { steps: 961, ..head }.parts().is_err() && MacroHead { steps: 0xFFFF, ..head }.parts().is_err()
        );
        assert_eq!(head.bytes().unwrap()[..], reply[3..9]);
        assert!(MacroHead { play: 6, ..head }.bytes().is_err());
        for b in 0..=5 {
            assert_eq!(Play::from_byte(b).unwrap().byte(), b);
        }
        assert_eq!(Play::from_byte(6), None);
        assert_eq!((Play::Times(0).repeat(3), Play::WhileHeldStop.repeat(3)), (3, 0xFFFF));
    }

    #[test]
    fn a_part_has_15_steps() {
        let mut bytes = vec![7, 3, 3, 0];
        bytes.extend((0..15u8).flat_map(|i| [4 + i, 0, i, 0x80]));
        let s = steps(&frame::wire(&bytes)[1..]).unwrap();
        assert_eq!(s[14], MacroStep { down: true, delay_ms: 14, code: 18 });
    }

    #[test]
    fn a_head_is_chosen_or_was_there() {
        let head = |valid, steps, repeat, play| MacroHead { valid, steps, repeat, play };
        assert_eq!(MacroHead::chosen(17, Play::Times(0), 3), Ok(head(1, 17, 3, 0)));
        assert_eq!(MacroHead::chosen(1, Play::WhileHeldStop, 3), Ok(head(1, 1, 0xFFFF, 4)));
        for (steps, play, times) in [
            (0, Play::Times(0), 1),
            (961, Play::Times(0), 1),
            (1, Play::Times(0), 0),
            (1, Play::Times(0), 10_000),
            (1, Play::Times(2), 1),
        ] {
            assert!(MacroHead::chosen(steps, play, times).is_err(), "{steps} {play:?} {times}");
        }
        for (empty, other) in [
            (head(0, 0, 0, 0), head(0, 1, 0, 0)),
            (MacroHead::EMPTY, head(7, 0, 1, 0)),
            (MacroHead::ERASED, head(0xFF, 0xFFFF, 1, 0)),
        ] {
            assert!(empty.is_empty() && !other.is_empty(), "{empty:?} {other:?}");
        }
        for good in [head(1, 960, 9999, 0), head(1, 1, 0xFFFF, 5)] {
            assert!(good.can_be_chosen(), "{good:?}");
        }
        for other in [head(0, 0, 0, 0), head(0, 1, 1, 0), head(1, 1, 1, 1), head(1, 1, 5, 4), head(1, 1, 1, 9)] {
            assert!(!other.can_be_chosen(), "{other:?}");
        }
    }
}
