//! The last line of defence before bytes reach a Shinetek keyboard.
//!
//! [`check`] looks at one packet on its own and says what it is, or refuses
//! it: the board's packet length and frame, a command of [`super::cmd`],
//! every data byte inside what the maker's own tool can put there, and
//! zeros after them. There is no "looks harmless": a packet the tool never
//! sends is refused, whatever it would do.
//!
//! [`Talk`] looks at the order: frames only in a live mode that was opened,
//! part after part; colours stored only from part one to six and closed
//! only then; nothing but an effect in between; a macro in its three parts,
//! with every key it presses let go of; the AK820's key table in its 21
//! packets and nothing in between. A packet has to pass both.

use super::{cmd, keys, light, live, macros, paint, table, Board, Dialect};
use super::{FF01_REPORT_ID, LEDS, MACRO_PART_LEN, MAGIC, MAX_LEVEL, PART_LEDS};

/// What the makers' tools know besides [`super::cmd`], and why none of it is
/// ever sent. [`check`] works from its own allow-list, not from this one: a
/// command missing here is refused all the same.
pub const NEVER: [(u8, &str); 14] = [
    (0x05, "turns the light off on the AK820 MAX's page; nobody has seen a keyboard take it"),
    (0x08, "factory reset, Bluetooth pairings included"),
    (0x09, "goes before live and stored colours alike in the Windows program; meaning not known"),
    (0x0C, "sleep time"),
    (0x0D, "key response"),
    (0x0F, "forgets every key assignment, on both layers"),
    (0x10, "swaps the F row and the media keys"),
    (0x13, "dot-matrix picture (AK108 V2)"),
    (0x14, "clock on one board, dot-matrix picture on another"),
    (0x15, "screen upload"),
    (0x16, "screen upload"),
    (0x17, "screen upload"),
    (0x18, "screen upload"),
    (0x19, "screen upload"),
];

/// How packets start that must never go out: the factory reset of the
/// `FF01` dialect, its question for the key slots (other keyboards' programs
/// ask it, the AK820's page doesn't), and the third dialect in the same
/// Windows program, whose own factory reset is this header and six `AA`.
pub const FOREIGN: [&[u8]; 3] =
    [&[FF01_REPORT_ID, 0xF0, 0xAA], &[FF01_REPORT_ID, 0xFB], &[0x00, 0xBB, 0xAA, 0x99, 0x88]];

/// A packet [`check`] lets through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Packet {
    /// Asks for the status. Reads only.
    Status,
    /// Asks for one part of the colours shown. Reads only.
    ReadColors(u8),
    /// Sets an effect.
    Effect(light::Light),
    /// Opens the live mode.
    LiveStart,
    /// Part 0–5 of a live frame.
    LivePart(u8),
    /// Switches to the colours stored key by key, before they are sent.
    PaintMode,
    /// Colours to be stored in this table follow.
    PaintStart(u8),
    /// Part 0–5 of them.
    PaintPart(u8),
    /// Keeps them.
    PaintSave,
    /// Makes a key of the base layer act as another.
    Key { key: u8, code: u8 },
    /// Starts a macro on a key of the base layer.
    MacroStart { key: u8, times: u8 },
    /// Part 1 or 2 of it.
    MacroPart(u8),
    /// One of the 21 packets of the AK820's key table ([`table`]).
    Table(table::Part),
}

impl Packet {
    /// Whether the packet only asks: nothing on the keyboard changes.
    pub fn is_read(self) -> bool {
        matches!(self, Self::Status | Self::ReadColors(_))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Blocked {
    #[error("packet is {len} bytes; this keyboard takes exactly {expected}")]
    Length { len: usize, expected: usize },
    #[error("the packet does not start as this keyboard's own packets do")]
    Frame,
    #[error("command 0x{0:02X} is never sent to this keyboard")]
    Command(u8),
    #[error("command 0x{0:02X}: the maker's tool never sends these values")]
    Values(u8),
    #[error("command 0x{0:02X}: bytes after its data must be 0")]
    Trailing(u8),
    #[error("command 0x{0:02X} does not belong here: {1}")]
    Order(u8, &'static str),
}

/// Check one packet exactly as it will be written (report ID included).
pub fn check(board: Board, wire: &[u8]) -> Result<Packet, Blocked> {
    let expected = board.dialect().wire_len();
    if wire.len() != expected {
        return Err(Blocked::Length { len: wire.len(), expected });
    }
    match board.dialect() {
        Dialect::Ff02 => ff02(board, wire),
        Dialect::Ff01 => ff01(board, wire),
    }
}

fn ff02(board: Board, wire: &[u8]) -> Result<Packet, Blocked> {
    if wire[0] != 0 || wire[1..5] != MAGIC {
        return Err(Blocked::Frame);
    }
    let (command, data) = (wire[5], &wire[6..]);
    let values = Blocked::Values(command);
    // How many bytes the command takes, and what the packet then is.
    let (used, packet) = match command {
        cmd::STATUS => (0, Packet::Status),
        cmd::READ_COLORS => {
            let part = cmd::LIVE_PARTS.iter().position(|&p| p == data[0]).ok_or(values)?;
            (1, Packet::ReadColors(part as u8))
        }
        cmd::EFFECT => {
            let knobs = [data[0], data[1], data[2], data[3], data[4]];
            if live::start_data(board) == Some(knobs) {
                (5, Packet::LiveStart)
            } else if paint::mode_data(board) == Some(knobs) {
                (5, Packet::PaintMode)
            } else {
                (5, Packet::Effect(light::parse(board, knobs).ok_or(values)?))
            }
        }
        cmd::PAINT => {
            let table = *paint::tables(board).iter().find(|&&t| t == data[0]).ok_or(values)?;
            (1, Packet::PaintStart(table))
        }
        cmd::SAVE_PAINT => (0, Packet::PaintSave),
        cmd::KEY => {
            let (layer, key, code) = (data[0], data[1], data[2]);
            let known = code == key || keys::is_target(code);
            if layer != keys::BASE_LAYER || !known || !keys::is_source(board, key) {
                return Err(values);
            }
            (3, Packet::Key { key, code })
        }
        cmd::MACRO => {
            let (key, times, _) = macros::Reading::begin(board, &data[..MACRO_PART_LEN]).ok_or(values)?;
            (MACRO_PART_LEN, Packet::MacroStart { key, times })
        }
        cmd::MACRO_2 | cmd::MACRO_3 => {
            if !macros::part_fits(&data[..MACRO_PART_LEN]) {
                return Err(values);
            }
            (MACRO_PART_LEN, Packet::MacroPart(if command == cmd::MACRO_2 { 1 } else { 2 }))
        }
        _ => {
            let part_of = |parts: [u8; 6]| parts.iter().position(|&p| p == command).map(|p| p as u8);
            let (part, packet) = match (part_of(cmd::LIVE_PARTS), part_of(cmd::PAINT_PARTS)) {
                (Some(part), _) => (part, Packet::LivePart(part)),
                (None, Some(part)) => (part, Packet::PaintPart(part)),
                (None, None) => return Err(Blocked::Command(command)),
            };
            if !colors_fit(board, part, &data[..PART_LEDS * 3]) {
                return Err(values);
            }
            (PART_LEDS * 3, packet)
        }
    };
    if data[used..].iter().any(|&b| b != 0) {
        return Err(Blocked::Trailing(command));
    }
    Ok(packet)
}

/// Colours of part `part`: no byte over [`MAX_LEVEL`], and black where the
/// board has no LED.
fn colors_fit(board: Board, part: u8, colors: &[u8]) -> bool {
    let first = usize::from(part) * PART_LEDS;
    colors.chunks(3).enumerate().all(|(i, rgb)| {
        let led = first + i;
        let there = led < LEDS && board.hid(led as u8).is_some();
        rgb.iter().all(|&c| c == 0 || (there && c <= MAX_LEVEL))
    })
}

fn ff01(board: Board, wire: &[u8]) -> Result<Packet, Blocked> {
    if let Some(part) = table::part(wire) {
        return Ok(Packet::Table(part));
    }
    if wire[..3] != [FF01_REPORT_ID, 0xFF, 0xFF] {
        return Err(Blocked::Frame);
    }
    let light =
        light::parse(board, [wire[3], wire[4], wire[5], 0, light::RAINBOW]).ok_or(Blocked::Values(FF01_REPORT_ID))?;
    if wire[6..].iter().any(|&b| b != 0) {
        return Err(Blocked::Trailing(FF01_REPORT_ID));
    }
    Ok(Packet::Effect(light))
}

/// Where a conversation stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// An effect shows, as far as this side knows.
    Rest,
    /// A connection before this one left the live mode or a table of colours
    /// open.
    LeftOpen,
    /// The live mode was opened `starts` times, and part `next` comes next.
    Live { starts: u8, next: u8, framed: bool },
    /// The stored colours were switched to and nothing of them sent yet.
    PaintMode,
    /// Table `table`, `passes` times begun, part `next` comes next (6: all
    /// were sent).
    Painting { table: u8, passes: u8, next: u8 },
    /// Part `next` of a macro comes next.
    Macro { next: u8, reading: macros::Reading },
    /// Packet `next` (1–20) of the key table comes next.
    Table { next: u8 },
    /// The connection before this one stopped inside a key table.
    TableCutOff,
}

/// The order of the packets of one conversation, for one open channel. Make
/// a new one when the channel is opened again: [`Talk::new`], or
/// [`Talk::after_unfinished`] when the one before it stopped in the middle
/// of something.
#[derive(Debug, Clone)]
pub struct Talk {
    board: Board,
    state: State,
}

const PARTS: u8 = live::PARTS as u8;

impl Talk {
    pub fn new(board: Board) -> Self {
        Self { board, state: State::Rest }
    }

    /// The conversation before this one stopped in the live mode or between
    /// the parts of a table of colours: only questions and an effect pass
    /// until an effect has closed it.
    pub fn after_unfinished(board: Board) -> Self {
        Self { board, state: State::LeftOpen }
    }

    /// The conversation before this one stopped inside a key table: nothing
    /// passes before [`table::close`].
    pub fn after_cut_table(board: Board) -> Self {
        Self { board, state: State::TableCutOff }
    }

    /// The keyboard left the live mode by itself: no frame passes any more.
    pub fn live_ended(&mut self) {
        if self.is_live() {
            self.state = State::Rest;
        }
    }

    pub fn board(&self) -> Board {
        self.board
    }

    /// The live mode is open: the keyboard shows frames, or nothing, until
    /// an effect is set.
    pub fn is_live(&self) -> bool {
        matches!(self.state, State::Live { .. })
    }

    /// Check a packet ([`check`]) and its place in the conversation, and
    /// take it as sent. When the write then fails, the channel is of no use
    /// any more and neither is this.
    pub fn pass(&mut self, wire: &[u8]) -> Result<Packet, Blocked> {
        let packet = check(self.board, wire)?;
        let repeats = self.board.repeats();
        let command = match self.board.dialect() {
            Dialect::Ff02 => wire[5],
            Dialect::Ff01 => FF01_REPORT_ID,
        };
        let refuse = |why| Err(Blocked::Order(command, why));
        // What has to come before a table of colours.
        let before_paint = if paint::mode_data(self.board).is_some() { State::PaintMode } else { State::Rest };
        let steps = || &wire[6..6 + MACRO_PART_LEN];
        self.state = match (packet, self.state) {
            // Its parts follow each other, or the connection is over.
            (Packet::MacroPart(part), State::Macro { next, reading }) if part == next => {
                let last = part == cmd::MACRO_PARTS.len() as u8 - 1;
                match reading.go_on(steps()) {
                    Some(r) if last && r.done() => State::Rest,
                    Some(reading) if !last => State::Macro { next: next + 1, reading },
                    _ => return Err(Blocked::Values(command)),
                }
            }
            (_, State::Macro { .. }) => return refuse("a macro is being written"),
            (Packet::MacroPart(_), _) => return refuse("no macro was started"),
            (Packet::Table(table::Part::SlotsEnd), State::TableCutOff) => State::Rest,
            (_, State::TableCutOff) => return refuse("a key table was cut off and has to be closed first"),
            (Packet::Table(part), State::Table { next }) if part.is_at(next) => match next + 1 {
                table::PACKETS => State::Rest,
                next => State::Table { next },
            },
            (_, State::Table { .. }) => return refuse("the key table is being written"),
            (Packet::Table(table::Part::Start), State::Rest) => State::Table { next: 1 },
            (Packet::Table(_), _) => return refuse("no key table was started"),
            // The way out of everything else.
            (Packet::Effect(_), _) => State::Rest,
            (Packet::Status, State::Rest | State::Live { .. }) => self.state,
            (Packet::Status | Packet::ReadColors(_), State::LeftOpen) => State::LeftOpen,
            (_, State::LeftOpen) => return refuse("something was left open: an effect has to close it first"),
            (Packet::ReadColors(_) | Packet::Key { .. }, State::Rest) => State::Rest,
            (Packet::MacroStart { .. }, State::Rest) => match macros::Reading::begin(self.board, steps()) {
                Some((_, _, reading)) => State::Macro { next: 1, reading },
                None => return Err(Blocked::Values(command)),
            },
            (Packet::LiveStart, State::Rest) => State::Live { starts: 1, next: 0, framed: false },
            (Packet::LiveStart, State::Live { starts, framed: false, .. }) if starts < repeats => {
                State::Live { starts: starts + 1, next: 0, framed: false }
            }
            (Packet::LivePart(part), State::Live { starts, next, .. }) => {
                if starts != repeats {
                    return refuse("the live mode is not fully open");
                }
                // A frame given up half-way starts over from its first part.
                if part != next && part != 0 {
                    return refuse("a part of the frame is missing");
                }
                State::Live { starts, next: (part + 1) % PARTS, framed: true }
            }
            (Packet::PaintMode, State::Rest) => State::PaintMode,
            (Packet::PaintStart(table), state) if state == before_paint => {
                State::Painting { table, passes: 1, next: 0 }
            }
            (Packet::PaintStart(again), State::Painting { table, passes, next: PARTS })
                if again == table && passes < repeats =>
            {
                State::Painting { table, passes: passes + 1, next: 0 }
            }
            (Packet::PaintPart(part), State::Painting { table, passes, next }) if part == next => {
                State::Painting { table, passes, next: next + 1 }
            }
            (Packet::PaintSave, State::Painting { passes, next: PARTS, .. }) if passes == repeats => State::Rest,
            (Packet::LivePart(_), _) => return refuse("no live mode is open"),
            (_, State::Live { .. }) => return refuse("the live mode is open"),
            (_, State::PaintMode | State::Painting { .. }) => return refuse("colours are being stored"),
            (Packet::PaintStart(_) | Packet::PaintPart(_) | Packet::PaintSave, State::Rest) => {
                return refuse("no colours are being stored");
            }
        };
        Ok(packet)
    }
}
