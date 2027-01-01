//! A macro on one key of the `FF02` boards: `00`, `01`, `02`, a third of a
//! block of 162 bytes each.
//!
//! The block: the layer, the key, how often it plays, how many steps it has,
//! then two bytes a step: the key, and how long to wait after it. Every
//! macro belongs to the key it is on; there is no list of them, and no
//! reading back. What the key did before is replaced.
//!
//! The way back is the key's own code ([`super::keys::reset`]). That packet
//! was recorded at work on a key that had been given another key's code;
//! AJAZZ's pages send the same one for a key with a macro. Nobody has
//! recorded that.
//!
//! Stricter than the makers' tools in two things. A macro that doesn't let
//! go of every key it pressed is refused: the key would stay pressed. So is
//! one of more than 60 steps, which AJAZZ's pages cut off in silence.

use super::{cmd, keys, wire, Board, CodecError, Dialect, Step, MACRO_PART_LEN};

/// Steps a macro can have.
pub const MAX_STEPS: usize = 60;
/// The longest wait after a step, in milliseconds.
pub const MAX_WAIT_MS: u32 = 31_000;
/// Layer, key, times and number of steps, before the steps.
const HEAD: usize = 4;
const BLOCK: usize = MACRO_PART_LEN * cmd::MACRO_PARTS.len();

/// How long a wait byte's count counts, by its bits 5 and 6.
const UNITS_MS: [u32; 4] = [10, 50, 100, 1000];
const RELEASE: u8 = 0x80;
const COUNT: u8 = 0x1F;

/// One step: a key goes down or up, then a wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MacroKey {
    /// HID usage, the modifiers as `E0`–`E7`.
    pub key: u8,
    pub down: bool,
    /// Sent as 10 ms at least, and rounded to what the keyboard can count:
    /// tens up to 310 ms, fifties up to 1550, hundreds up to 3100, seconds
    /// above ([`rounded_ms`]).
    pub wait_ms: u32,
}

/// The wait byte of AJAZZ's pages, without its release bit. The Windows
/// program cuts where they round, and writes waits from 1551 to 3100 ms with
/// the wrong unit.
fn wait_byte(ms: u32) -> Result<u8, CodecError> {
    let unit = match ms {
        0..=310 => 0,
        311..=1550 => 1,
        1551..=3100 => 2,
        3101..=MAX_WAIT_MS => 3,
        _ => return Err(CodecError::MacroWait(ms)),
    };
    let per = UNITS_MS[unit];
    let count = (ms.max(10) + per / 2) / per;
    Ok(((unit as u8) << 5) | count as u8)
}

/// How long the keyboard waits for a wait of `ms`.
pub fn rounded_ms(ms: u32) -> Result<u32, CodecError> {
    wait_byte(ms).map(wait_of)
}

fn wait_of(byte: u8) -> u32 {
    UNITS_MS[usize::from((byte >> 5) & 3)] * u32::from(byte & COUNT)
}

/// Whether a macro can press `code`: a key a key can become, the media keys
/// left out.
fn is_key(code: u8) -> bool {
    keys::is_target(code) && !keys::MEDIA.contains(&code)
}

/// Make `key` play `steps`, `times` times over.
pub fn assign(board: Board, key: u8, times: u8, steps: &[MacroKey]) -> Result<Vec<Step>, CodecError> {
    if board.dialect() != Dialect::Ff02 {
        return Err(CodecError::Unsupported("macros"));
    }
    if !keys::is_source(board, key) {
        return Err(CodecError::Key(key));
    }
    super::range("times", times, 1, u8::MAX)?;
    if steps.is_empty() || steps.len() > MAX_STEPS {
        return Err(CodecError::MacroSteps(steps.len()));
    }
    let mut block = [0u8; BLOCK];
    block[..HEAD].copy_from_slice(&[keys::BASE_LAYER, key, times, steps.len() as u8]);
    let mut held = Held::default();
    for (step, at) in steps.iter().zip(block[HEAD..].chunks_exact_mut(2)) {
        if !is_key(step.key) {
            return Err(CodecError::Target(step.key));
        }
        if !held.take(step.key, step.down) {
            return Err(CodecError::MacroLetsGo(step.key));
        }
        at.copy_from_slice(&[step.key, wait_byte(step.wait_ms)? | if step.down { 0 } else { RELEASE }]);
    }
    if let Some(key) = held.first() {
        return Err(CodecError::MacroHolds(key));
    }
    let last = cmd::MACRO_PARTS.len() - 1;
    let parts = cmd::MACRO_PARTS.into_iter().zip(block.chunks(MACRO_PART_LEN)).enumerate();
    Ok(parts
        .map(|(i, (command, part))| Step {
            wire: wire(command, part),
            pause_ms: if i == last { keys::KEY_PAUSE_MS } else { 20 },
        })
        .collect())
}

/// Which keys are down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Held([u128; 2]);

impl Held {
    /// `false`: the key goes up without having gone down.
    fn take(&mut self, key: u8, down: bool) -> bool {
        let (word, bit) = (&mut self.0[usize::from(key >> 7)], 1u128 << (key & 0x7F));
        let was = *word & bit != 0;
        *word = if down { *word | bit } else { *word & !bit };
        down || was
    }

    fn first(self) -> Option<u8> {
        (0..=u8::MAX).find(|&k| self.0[usize::from(k >> 7)] & (1 << (k & 0x7F)) != 0)
    }
}

/// A block read part by part, as the keyboard gets it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Reading {
    /// Steps still to come.
    left: u8,
    held: Held,
}

impl Reading {
    /// Read the first part: the key, how often, and where the block stands
    /// then. `None`: nothing the maker's tool and this app would both send.
    pub fn begin(board: Board, part: &[u8]) -> Option<(u8, u8, Self)> {
        let (head, steps) = part.split_at(HEAD);
        let (layer, key, times, count) = (head[0], head[1], head[2], head[3]);
        let fits = layer == keys::BASE_LAYER
            && keys::is_source(board, key)
            && times > 0
            && (1..=MAX_STEPS).contains(&usize::from(count));
        if !fits {
            return None;
        }
        let reading = Self { left: count, held: Held::default() }.go_on(steps)?;
        Some((key, times, reading))
    }

    /// Read on. `None`: a step that is none, or something after the last.
    pub fn go_on(mut self, steps: &[u8]) -> Option<Self> {
        for step in steps.chunks_exact(2) {
            if self.left == 0 {
                if step != [0, 0] {
                    return None;
                }
                continue;
            }
            self.left -= 1;
            let (key, wait) = (step[0], step[1]);
            if !is_key(key) || wait & COUNT == 0 || !self.held.take(key, wait & RELEASE == 0) {
                return None;
            }
        }
        // It ends with a key down.
        (self.left > 0 || self.held == Held::default()).then_some(self)
    }

    /// Every step was read.
    pub fn done(self) -> bool {
        self.left == 0
    }
}

/// Whether a second or third part can be one: steps, then zeros. Which of
/// them belong to the macro only [`Reading`] can tell.
pub(super) fn part_fits(part: &[u8]) -> bool {
    let mut steps = part.chunks_exact(2).skip_while(|s| is_key(s[0]) && s[1] & COUNT != 0);
    steps.all(|s| s == [0, 0])
}

/// The steps of a whole block, for the simulated keyboard: how often, and
/// each step with the wait the keyboard makes of it.
pub fn parse(block: &[u8]) -> Option<(u8, Vec<MacroKey>)> {
    let (head, steps) = block.split_at_checked(HEAD)?;
    let step = |s: &[u8]| MacroKey { key: s[0], down: s[1] & RELEASE == 0, wait_ms: wait_of(s[1]) };
    Some((head[2], steps.chunks_exact(2).take(head[3].into()).map(step).collect()))
}
