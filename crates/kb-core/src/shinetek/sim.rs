//! Simulated Shinetek keyboards, for tests and for the app's development
//! without one (cargo feature `sim`).
//!
//! What is known of them is their owners' "Request support" reports (ids,
//! names, every collection's descriptor), what the makers' tools do, and
//! what other projects measured. The simulator claims no more than that:
//!
//! * `0E` is answered with the battery, the connection, the ids, the
//!   firmware and the light; the same report comes unasked every five
//!   seconds. Old firmware ([`SimState::bare`]) leaves everything from byte
//!   8 on empty and never answers `12`.
//! * No write is answered. A packet the guard refuses, a packet too soon
//!   after the last one, or a frame outside the live mode panics: the driver
//!   sent what it must not.
//! * The live mode stays until an effect is set
//!   ([`SimState::live`]). Two projects saw it end by itself, in a mode the
//!   maker's page doesn't use; a driver that counted on that would leave a
//!   real keyboard stuck.
//! * The AK820's key table takes hold with its last packet, and only if all
//!   21 came. That is a guess, and the careful one: what a real keyboard does
//!   with half a table nobody has seen.
//! * Time is the simulator's own: a wait takes none.
//!
//! [`Faults`] make it misbehave further.

use super::{Journal, Keyboard, Port, Result, StError, TABLE_PACKET_WAIT};
use kb_protocol::shinetek::guard::{check, Packet};
use kb_protocol::shinetek::light::Light;
use kb_protocol::shinetek::macros::{self, MacroKey};
use kb_protocol::shinetek::table::{self, Part};
use kb_protocol::shinetek::{cmd, Board, Dialect, LEDS, MACRO_PART_LEN, MAGIC, PART_LEDS, REPORT_LEN, VID};
use kb_protocol::sonix::Rgb;
use kb_transport::hid::{Bus, HidInterface};
use kb_transport::TransportError;
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How often the keyboard sends its status unasked.
pub const UNASKED_EVERY: Duration = Duration::from_secs(5);

/// One collection of a keyboard: usage page, usage, interface, descriptor.
type Collection = (u16, u16, i32, &'static [u8]);

/// The `FF02` boards' collections, the same bytes on all ten reports from
/// an AK820 MAX or an AK108 V2, as Windows rebuilds them.
const FF02_COLLECTIONS: [Collection; 7] = [
    (0xFF02, 0x0002, 0, FF02_COMMAND),
    (0x0001, 0x0006, 1, BOOT_KEYBOARD),
    (0x0001, 0x0006, 2, &numbered_keyboard(1)),
    (0x0001, 0x0080, 2, SYSTEM),
    (0x000C, 0x0001, 2, &consumer(3)),
    (0x0001, 0x0006, 2, &numbered_keyboard(4)),
    (0xFF01, 0xFF01, 2, FF01_OTHER),
];

/// The AK820's collections, the same bytes on all six reports.
const FF01_COLLECTIONS: [Collection; 8] = [
    (0x0001, 0x0006, 0, BOOT_KEYBOARD),
    (0x0001, 0x0006, 1, &bitmap(5, 0x30, 0x67)),
    (0x0001, 0x0006, 1, AK820_KEYBOARD),
    (0x000C, 0x0001, 1, &consumer(1)),
    (0x0001, 0x0080, 1, SYSTEM),
    (0xFF00, 0x0001, 1, FF00_OTHER),
    (0x0001, 0x0006, 1, &bitmap(6, 0x68, 0x9F)),
    (0xFF01, 0x0001, 1, FF01_COMMAND),
];

/// `FF02`/`0002`: 64 bytes in, 64 out, no report ID.
pub const FF02_COMMAND: &[u8] = &[
    0x06, 0x02, 0xFF, 0x09, 0x02, 0xA1, 0x01, 0x09, 0x03, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x40, 0x81,
    0x00, 0x09, 0x04, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x40, 0x91, 0x00, 0xC0,
];
/// `FF01`/`0001`, report ID 07: 63 bytes out, and a feature report of 63.
pub const FF01_COMMAND: &[u8] = &[
    0x06, 0x01, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x85, 0x07, 0x09, 0x04, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95,
    0x3F, 0x91, 0x02, 0x09, 0x03, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x3F, 0xB1, 0x02, 0xC0,
];
/// The `FF02` boards' `FF01`/`FF01`, report ID 06: three bytes in.
const FF01_OTHER: &[u8] = &[
    0x06, 0x01, 0xFF, 0x0A, 0x01, 0xFF, 0xA1, 0x01, 0x85, 0x06, 0x09, 0x2F, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08,
    0x95, 0x03, 0x81, 0x00, 0xC0,
];
/// The AK820's `FF00`/`0001`, report ID 03: eight bits in.
const FF00_OTHER: &[u8] = &[
    0x06, 0x00, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x85, 0x03, 0x19, 0xF1, 0x29, 0xF8, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01,
    0x95, 0x08, 0x81, 0x02, 0xC0,
];
const BOOT_KEYBOARD: &[u8] = &[
    0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x05, 0x07, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95,
    0x08, 0x81, 0x02, 0x75, 0x08, 0x95, 0x01, 0x81, 0x03, 0x19, 0x00, 0x29, 0xFF, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75,
    0x08, 0x95, 0x06, 0x81, 0x00, 0x05, 0x08, 0x19, 0x01, 0x29, 0x05, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x05,
    0x91, 0x02, 0x75, 0x03, 0x95, 0x01, 0x91, 0x03, 0xC0,
];
const SYSTEM: &[u8] = &[
    0x05, 0x01, 0x09, 0x80, 0xA1, 0x01, 0x85, 0x02, 0x19, 0x81, 0x29, 0x83, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95,
    0x03, 0x81, 0x02, 0x75, 0x05, 0x95, 0x01, 0x81, 0x03, 0xC0,
];
const AK820_KEYBOARD: &[u8] = &[
    0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x85, 0x04, 0x05, 0x07, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0x00, 0x25, 0x01, 0x75,
    0x01, 0x95, 0x08, 0x81, 0x00, 0x19, 0x00, 0x29, 0x2F, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x30, 0x81, 0x02,
    0xC0,
];

/// The `FF02` boards' full keyboards (62 keys at once), told apart by their
/// report ID.
const fn numbered_keyboard(id: u8) -> [u8; 40] {
    [
        0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x85, id, 0x05, 0x07, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0x00, 0x25, 0x01, 0x75,
        0x01, 0x95, 0x08, 0x81, 0x02, 0x19, 0x00, 0x29, 0xFF, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x3E,
        0x81, 0x00, 0xC0,
    ]
}

const fn consumer(id: u8) -> [u8; 25] {
    [
        0x05, 0x0C, 0x09, 0x01, 0xA1, 0x01, 0x85, id, 0x19, 0x00, 0x2A, 0x80, 0x03, 0x15, 0x00, 0x26, 0x80, 0x03, 0x75,
        0x10, 0x95, 0x01, 0x81, 0x00, 0xC0,
    ]
}

/// One of the AK820's bitmaps: a bit for each key from `first` to `last`.
const fn bitmap(id: u8, first: u8, last: u8) -> [u8; 25] {
    [
        0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x85, id, 0x05, 0x07, 0x19, first, 0x29, last, 0x15, 0x00, 0x25, 0x01,
        0x75, 0x01, 0x95, 0x38, 0x81, 0x02, 0xC0,
    ]
}

/// What the simulated keyboard gets wrong, on purpose.
#[derive(Debug, Clone, Default)]
pub struct Faults {
    /// Nothing is answered while the live mode is open.
    pub silent_when_live: bool,
    /// Nothing is answered.
    pub silent: bool,
    /// So many requests go unanswered first.
    pub slow_start: usize,
    /// No answer from the n-th packet on (1-based).
    pub mute_from: Option<usize>,
    /// The n-th packet fails to go out (as a stalled write does).
    pub fail_write: Option<usize>,
    /// The n-th packet goes out short.
    pub short_write: Option<usize>,
    /// The n-th packet finds the keyboard reset to its factory state by its
    /// own keys.
    pub reset_before: Option<usize>,
    /// The ids the status reports instead of the keyboard's own.
    pub ids: Option<(u16, u16)>,
    /// Every answer to a status request says that the light was just changed
    /// with the keyboard's keys, whoever changed it and when.
    pub marks_answers: bool,
    /// A light or painted colours from the computer are reported the same
    /// way, as if chosen on the keyboard, when this many more packets have
    /// come, or a second later.
    pub echo_after: Option<usize>,
    /// The n-th packet finds this light just chosen with the keyboard's keys.
    pub light_before: Option<(usize, Light)>,
    /// These packets are not taken in the time there is for them
    /// ([`TransportError::WriteStalled`]). Counted over every try to write
    /// one (1-based, [`SimState::tried`]), on whichever connection.
    pub stuck: Vec<usize>,
    /// These packets, counted the same way, are taken and lost: the sender
    /// hears nothing of it.
    pub lost: Vec<usize>,
    /// How long the keyboard takes for each packet; too long is not taken.
    pub slow: Duration,
}

/// Everything the simulated keyboard holds and saw.
#[derive(Debug, Clone)]
pub struct SimState {
    pub board: Board,
    /// The name it gives over USB, where that isn't the board's usual one.
    pub name: Option<&'static str>,
    pub firmware: u16,
    /// Firmware that leaves its status empty from byte 8 on.
    pub bare: bool,
    pub battery: u8,
    /// Byte 6 of the status: 3 cable, 1 receiver, 0 away.
    pub link: u8,
    /// The effect that shows when neither frames nor painted colours do.
    pub light: Light,
    /// The painted colours show.
    pub painted: bool,
    /// The live mode is open: the keyboard shows [`Self::frame`].
    pub live: bool,
    /// What the LEDs show in the live mode.
    pub frame: [Rgb; LEDS],
    /// Complete frames received.
    pub frames: usize,
    /// The colours stored key by key, once closed with `0A`.
    pub paint: [Rgb; LEDS],
    /// The table those went into.
    pub table: Option<u8>,
    /// Keys that act as others.
    pub keys: BTreeMap<u8, u8>,
    /// Keys that play a macro: how often, and its steps. A key's own code
    /// takes it off again, as AJAZZ's pages have it.
    pub macros: BTreeMap<u8, (u8, Vec<MacroKey>)>,
    /// Packets received, as written.
    pub packets: Vec<Vec<u8>>,
    /// Packets somebody tried to write, the stuck and the lost among them.
    pub tried: usize,
    /// When the AK820's version was first read, by the simulator's clock.
    pub version_read_at: Option<Duration>,
    /// The parts of a key table that came since its start, and its keys.
    incoming_table: (Vec<Part>, Vec<(u8, u8)>),
    pub faults: Faults,
    /// Colours on their way into the table.
    incoming: [Rgb; LEDS],
    /// Reports for [`Faults::echo_after`], the packet each waits for, and the
    /// time it doesn't wait longer than.
    echoes: VecDeque<(usize, Duration, Vec<u8>)>,
    /// A macro on its way.
    incoming_macro: Vec<u8>,
    replies: VecDeque<Vec<u8>>,
    started: Instant,
    clock: Duration,
    /// When the next packet may come at the earliest, and why.
    quiet_until: (Duration, &'static str),
    unasked_at: Duration,
}

impl SimState {
    fn new(board: Board, firmware: u16) -> Self {
        Self {
            board,
            name: None,
            firmware,
            bare: false,
            battery: 100,
            link: 3,
            light: Light::FACTORY.fitted(board).expect("every board has effect 1"),
            painted: false,
            live: false,
            frame: [[0; 3]; LEDS],
            frames: 0,
            paint: [[0; 3]; LEDS],
            table: None,
            keys: BTreeMap::new(),
            macros: BTreeMap::new(),
            packets: Vec::new(),
            tried: 0,
            version_read_at: None,
            incoming_table: Default::default(),
            faults: Faults::default(),
            incoming: [[0; 3]; LEDS],
            echoes: VecDeque::new(),
            incoming_macro: Vec::new(),
            replies: VecDeque::new(),
            started: Instant::now(),
            clock: Duration::ZERO,
            quiet_until: (Duration::ZERO, ""),
            unasked_at: UNASKED_EVERY,
        }
    }

    /// Packets whose command is `c` (`FF02` boards).
    pub fn sent(&self, c: u8) -> usize {
        self.packets.iter().filter(|p| p[5] == c).count()
    }

    /// Somebody changes the light with the keyboard's own keys. It says so.
    pub fn press_light_keys(&mut self, light: Light) {
        self.light = light.fitted(self.board).expect("an effect of the board");
        self.painted = false;
        self.live = false;
        let report = self.status_report(1);
        self.replies.push_back(report);
    }

    /// Somebody holds the keys that reset the keyboard. It says so.
    pub fn press_reset_keys(&mut self) {
        self.light = Light::FACTORY.fitted(self.board).expect("every board has effect 1");
        self.painted = false;
        self.live = false;
        self.keys.clear();
        self.macros.clear();
        let report = self.status_report(0xAA);
        self.replies.push_back(report);
    }

    fn silent(&self) -> bool {
        self.faults.silent || (self.faults.silent_when_live && self.live)
    }

    /// The keyboard says that its light changed because a program opened the
    /// live mode: AJAZZ's page knows that report and passes over it.
    pub fn report_live_mode(&mut self) {
        self.report_light([if self.board == Board::Ak820Max { 0xAA } else { 0x7F }, 0, 0, 0, 0]);
    }

    /// The keyboard says that its light changed, in these words: bytes 14 to
    /// 18 of its status.
    pub fn report_light(&mut self, bytes: [u8; 5]) {
        let mut report = self.status_report(1);
        report[14..19].copy_from_slice(&bytes);
        self.replies.push_back(report);
    }

    fn status_report(&self, event: u8) -> Vec<u8> {
        let mut r = vec![0u8; REPORT_LEN];
        r[..4].copy_from_slice(&MAGIC);
        r[4] = cmd::STATUS;
        r[5..8].copy_from_slice(&[self.battery, self.link, u8::from(self.link == 3)]);
        if self.bare {
            return r;
        }
        let (vid, pid) = self.faults.ids.unwrap_or((VID, self.board.pid()));
        r[8..10].copy_from_slice(&vid.to_be_bytes());
        r[10..12].copy_from_slice(&pid.to_be_bytes());
        r[12..14].copy_from_slice(&self.firmware.to_be_bytes());
        let l = self.light;
        let effect = if self.painted { 0x14 } else { l.effect - 1 };
        r[14..20].copy_from_slice(&[effect, l.color, l.brightness - 1, l.speed - 1, u8::from(l.reversed), event]);
        r
    }

    /// What LED `led` shows, as `12` reports it. An effect is one colour
    /// here: what the real ones draw is not known.
    fn led(&self, led: usize) -> Rgb {
        if self.board.hid(led as u8).is_none() {
            [0; 3]
        } else if self.live {
            self.frame[led]
        } else if self.painted {
            self.paint[led]
        } else {
            [self.light.effect, self.light.brightness, self.light.color]
        }
    }

    fn receive(&mut self, wire: &[u8]) -> Result<usize> {
        let packet = check(self.board, wire)
            .unwrap_or_else(|b| panic!("the keyboard received a packet the guard refuses ({b}): {wire:02X?}"));
        let (until, why) = self.quiet_until;
        assert!(self.clock >= until, "a packet {:?} too soon after {why}: {packet:?}", until - self.clock);
        self.tried += 1;
        // hidapi waits a second.
        let wait = if matches!(packet, Packet::Table(_)) { TABLE_PACKET_WAIT } else { Duration::from_secs(1) };
        if self.faults.stuck.contains(&self.tried) || self.faults.slow > wait {
            self.clock += wait;
            return Err(StError::Transport(kb_transport::hid::stalled_write()));
        }
        self.clock += self.faults.slow;
        if self.faults.lost.contains(&self.tried) {
            return Ok(wire.len());
        }
        let n = self.packets.len() + 1;
        if self.faults.fail_write == Some(n) {
            return Err(StError::Transport(TransportError::Refused("simulated write failure")));
        }
        self.packets.push(wire.to_vec());
        if self.faults.short_write == Some(n) {
            return Ok(wire.len() - 1);
        }
        if self.faults.reset_before == Some(n) {
            self.press_reset_keys();
        }
        if let Some((_, light)) = self.faults.light_before.filter(|(at, _)| *at == n) {
            self.press_light_keys(light);
        }
        let answers = !self.silent() && n > self.faults.slow_start && self.faults.mute_from.is_none_or(|m| n < m);
        // The shortest silences the makers' tools keep.
        let mut quiet = (3, "another packet");
        match packet {
            Packet::Status if answers => {
                let report = self.status_report(u8::from(self.faults.marks_answers));
                self.replies.push_back(report);
            }
            Packet::ReadColors(part) if answers && !self.bare => {
                let mut r = vec![0u8; REPORT_LEN];
                r[..4].copy_from_slice(&MAGIC);
                r[4] = cmd::READ_COLORS;
                for i in 0..PART_LEDS {
                    r[5 + i * 3..8 + i * 3].copy_from_slice(&self.led(usize::from(part) * PART_LEDS + i));
                }
                self.replies.push_back(r);
            }
            Packet::Status | Packet::ReadColors(_) => {}
            Packet::Effect(light) => {
                quiet = (if self.board == Board::Ak820 { 100 } else { 10 }, "an effect");
                self.light = light;
                self.live = false;
                self.painted = false;
            }
            Packet::LiveStart => {
                quiet = (10, "the live mode's start");
                self.live = true;
                self.frame = [[0; 3]; LEDS];
            }
            Packet::LivePart(part) => {
                assert!(self.live, "a frame outside the live mode");
                put(&mut self.frame, part, wire);
                self.frames += usize::from(part == 5);
            }
            Packet::PaintMode => quiet = (10, "the switch to stored colours"),
            Packet::PaintStart(table) => {
                quiet = (10, "the start of stored colours");
                self.table = Some(table);
                self.incoming = [[0; 3]; LEDS];
            }
            Packet::PaintPart(part) => put(&mut self.incoming, part, wire),
            Packet::PaintSave => {
                quiet = (10, "stored colours");
                self.paint = self.incoming;
                self.painted = true;
            }
            Packet::MacroStart { .. } => {
                quiet = (20, "a macro's first part");
                self.incoming_macro = wire[6..6 + MACRO_PART_LEN].to_vec();
            }
            Packet::MacroPart(part) => {
                quiet = (20, "a macro's second part");
                self.incoming_macro.extend(&wire[6..6 + MACRO_PART_LEN]);
                if part == 2 {
                    quiet = (200, "a macro");
                    let block = std::mem::take(&mut self.incoming_macro);
                    assert_eq!(block.len(), 3 * MACRO_PART_LEN, "a macro without its first parts");
                    self.keys.remove(&block[1]);
                    self.macros.insert(block[1], macros::parse(&block).expect("a whole block"));
                }
            }
            Packet::Table(part) => {
                // The page's silences.
                quiet = match part {
                    Part::Start => (50, "the key table's start"),
                    Part::Slots | Part::Keys(_) | Part::SlotsEnd => (30, "a packet of the key table"),
                    Part::KeysStart => (60, "the start of its keys"),
                    Part::End => (200, "a key table"),
                };
                if part == Part::Start {
                    self.incoming_table.0.clear();
                }
                self.incoming_table.0.push(part);
                if matches!(part, Part::Keys(_)) {
                    self.incoming_table.1 = table::parse_keys(wire).expect("the guard read it");
                }
                let parts = &self.incoming_table.0;
                let whole = parts.len() == usize::from(table::PACKETS) && (0..).zip(parts).all(|(n, p)| p.is_at(n));
                if part == Part::End && whole {
                    self.keys = self.incoming_table.1.iter().copied().collect();
                    self.macros.clear();
                }
            }
            Packet::Key { key, code } => {
                quiet = (200, "a key's assignment");
                self.macros.remove(&key);
                if key == code {
                    self.keys.remove(&key);
                } else {
                    self.keys.insert(key, code);
                }
            }
        }
        self.quiet_until = (self.clock + Duration::from_millis(quiet.0), quiet.1);
        if let (Some(more), Packet::Effect(_) | Packet::PaintSave) = (self.faults.echo_after, packet) {
            let report = self.status_report(1);
            self.echoes.push_back((n + more, self.clock + Duration::from_secs(1), report));
        }
        self.say_back(n);
        Ok(wire.len())
    }

    /// What is due of [`Self::echoes`] once `packets` have come.
    fn say_back(&mut self, packets: usize) {
        while self.echoes.front().is_some_and(|(packet, until, _)| *packet <= packets || *until <= self.clock) {
            self.replies.extend(self.echoes.pop_front().map(|(_, _, report)| report));
        }
    }

    /// Time passes: the keyboard speaks up by itself now and then.
    fn pass(&mut self, time: Duration) {
        self.clock += time;
        self.say_back(self.packets.len());
        while self.clock >= self.unasked_at {
            self.unasked_at += UNASKED_EVERY;
            if self.board.dialect() == Dialect::Ff02 && !self.silent() {
                let report = self.status_report(0);
                self.replies.push_back(report);
            }
        }
    }
}

/// The 18 colours of a packet, into their place.
fn put(table: &mut [Rgb; LEDS], part: u8, wire: &[u8]) {
    let first = usize::from(part) * PART_LEDS;
    for (led, rgb) in table[first..first + PART_LEDS].iter_mut().zip(wire[6..].chunks_exact(3)) {
        led.copy_from_slice(rgb);
    }
}

/// A simulated keyboard; clones share it.
#[derive(Debug, Clone)]
pub struct Sim(Arc<Mutex<SimState>>);

impl Sim {
    fn new(board: Board, firmware: u16) -> Self {
        Self(Arc::new(Mutex::new(SimState::new(board, firmware))))
    }

    /// An AK820 MAX on the newest firmware seen (0x0037).
    pub fn ak820_max() -> Self {
        Self::new(Board::Ak820Max, 0x0037)
    }

    /// An AK820 MAX on the oldest firmware seen (0x0024), taken to be of the
    /// kind that leaves its status half empty: which one that is, nobody
    /// noted down.
    pub fn ak820_max_old() -> Self {
        let sim = Self::new(Board::Ak820Max, 0x0024);
        sim.state().bare = true;
        sim
    }

    /// An AK108 V2 (0x0029).
    pub fn ak108_v2() -> Self {
        Self::new(Board::Ak108V2, 0x0029)
    }

    /// An AK820 (0x0008).
    pub fn ak820() -> Self {
        Self::new(Board::Ak820, 0x0008)
    }

    /// The same board sold under another name.
    pub fn named(self, name: &'static str) -> Self {
        self.state().name = Some(name);
        self
    }

    pub fn with_faults(self, faults: Faults) -> Self {
        self.state().faults = faults;
        self
    }

    pub fn state(&self) -> MutexGuard<'_, SimState> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Let time pass without anybody talking.
    pub fn wait(&self, time: Duration) {
        self.state().pass(time);
    }

    /// Open its command collection, with nowhere to note down what is open
    /// ([`Journal::none`]).
    pub fn open(&self) -> Keyboard {
        self.open_with(Journal::none())
    }

    pub fn open_with(&self, journal: Journal) -> Keyboard {
        let board = self.state().board;
        Keyboard::new(Box::new(SimPort(self.clone())), board, journal)
    }

    /// Every collection the keyboard has, as Windows lists them, with its
    /// report descriptor.
    pub fn interfaces(&self) -> Vec<(HidInterface, &'static [u8])> {
        let (board, release, other_name) = {
            let s = self.state();
            (s.board, s.firmware, s.name)
        };
        let (maker, name) = match board {
            Board::Ak820Max => ("Shinetek Technology", "AK820MAX"),
            Board::Ak108V2 => ("Shinetek Technology", "AJAZZ Keyboard"),
            Board::Ak820 => ("SEMICO", "AK820"),
        };
        let collections: &'static [Collection] = match board.dialect() {
            Dialect::Ff02 => &FF02_COLLECTIONS,
            Dialect::Ff01 => &FF01_COLLECTIONS,
        };
        let one = |(i, &(usage_page, usage, interface_number, descriptor)): (usize, &'static Collection)| {
            let iface = HidInterface {
                vid: VID,
                pid: board.pid(),
                release,
                usage_page,
                usage,
                interface_number,
                bus: Bus::Usb,
                manufacturer: Some(maker.into()),
                product: Some(other_name.unwrap_or(name).into()),
                product_stored: false,
                serial: None,
                path: format!("sim:shinetek:{:04x}:{i}", board.pid()),
            };
            (iface, descriptor)
        };
        collections.iter().enumerate().map(one).collect()
    }
}

/// The command collection of a [`Sim`].
#[derive(Debug)]
struct SimPort(Sim);

impl Port for SimPort {
    fn write(&mut self, wire: &[u8]) -> Result<usize> {
        self.0.state().receive(wire)
    }

    fn read(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>> {
        let mut s = self.0.state();
        if s.replies.is_empty() && !timeout.is_zero() {
            // Nothing waiting: time passes until something comes, or it is up.
            let step = timeout.min(s.unasked_at.saturating_sub(s.clock));
            s.pass(step);
            if s.replies.is_empty() {
                s.pass(timeout - step);
            }
        }
        Ok(s.replies.pop_front())
    }

    fn version_report(&mut self) -> Result<Vec<u8>> {
        let mut s = self.0.state();
        assert_eq!(s.board, Board::Ak820, "a feature report of a board that has none");
        let now = s.clock;
        s.version_read_at.get_or_insert(now);
        if s.faults.silent {
            return Err(StError::Transport(TransportError::Refused("simulated read failure")));
        }
        let mut r = vec![0u8; 64];
        r[0] = 7;
        r[1..3].copy_from_slice(&s.firmware.to_be_bytes());
        Ok(r)
    }

    fn now(&self) -> Instant {
        let s = self.0.state();
        s.started + s.clock
    }

    fn pause(&mut self, time: Duration) {
        self.0.state().pass(time);
    }
}
