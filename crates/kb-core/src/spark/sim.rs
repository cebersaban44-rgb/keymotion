//! Two simulated keyboards, for tests and for developing without one: the
//! AK980 MAX and the AK820 V2, with the USB collections their owners'
//! reports show (inbox reports 28 and 97; K3).
//!
//! **Only the collections are real.** Nobody has seen a reply of these
//! keyboards. What the simulator answers follows the vendor's program and
//! one other project's measurements (`kb_protocol::spark`); its key
//! positions, codes and effect counts are made up.
//!
//! It checks the driver from the keyboard's side, without asking the guard:
//! a command that isn't a question, one with anything but zeros behind it, a
//! question before the introduction, one its protocol doesn't know, one about
//! an area or a macro it doesn't have, or anything after it said it is a
//! mouse or in its bootloader makes it panic, failing the test. The magnetic
//! settings sit in their own memory, which nothing here can change.

use super::{Result, Spark, SparkError, SparkPort, VID};
use kb_protocol::spark::{frame, CELLS, COLS, LAYERS, ROWS};
use kb_transport::hid::{Bus, HidInterface};
use kb_transport::TransportError;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// One top-level collection, as Windows lists it.
#[derive(Debug)]
pub struct Collection {
    pub usage_page: u16,
    pub usage: u16,
    pub interface: i32,
    descriptor: &'static str,
}

/// A keyboard as USB shows it.
#[derive(Debug)]
pub struct UsbBoard {
    pub pid: u16,
    pub product: &'static str,
    pub collections: &'static [Collection],
}

const KEYBOARD: &str = "05 01 09 06 A1 01 05 07 19 E0 29 E7 15 00 25 01 75 01 95 08 81 02 75 08 95 01 81 03 19 00 29 \
                        91 15 00 26 FF 00 75 08 95 06 81 00 05 08 19 01 29 03 15 00 25 01 75 01 95 03 91 02 75 05 95 \
                        01 91 03 C0";
const KEYBOARD_ALL_KEYS: &str = "05 01 09 06 A1 01 85 01 05 07 19 04 29 70 15 00 25 01 75 01 95 78 81 02 C0";
const CONSUMER: &str = "05 0C 09 01 A1 01 85 02 19 00 2A 3C 03 15 00 26 3C 03 75 10 95 01 81 00 C0";
const SYSTEM: &str = "05 01 09 80 A1 01 85 03 19 81 29 83 15 00 25 01 75 01 95 03 81 02 75 05 95 01 81 03 C0";
const MOUSE: &str = "05 01 09 02 A1 01 09 01 A1 00 85 04 05 09 19 01 29 03 15 00 25 01 75 01 95 08 81 02 05 01 09 30 \
                     09 31 09 38 15 81 25 7F 75 08 95 03 81 06 C0 C0";
const FFB0: &str = "06 B0 FF 09 01 A1 01 09 02 15 00 26 FF 00 75 08 95 40 81 02 09 03 15 00 26 FF 00 75 08 95 40 91 \
                    02 C0";
const FFF0: &str = "06 F0 FF 09 01 A1 01 09 02 15 00 26 FF 00 75 08 95 40 81 02 09 03 15 00 26 FF 00 75 08 95 40 91 \
                    02 C0";

const fn at(usage_page: u16, usage: u16, interface: i32, descriptor: &'static str) -> Collection {
    Collection { usage_page, usage, interface, descriptor }
}

/// Report 28: `1CA6:5405`, which its owner calls an AK980 MAX.
pub const AK980_MAX: UsbBoard = UsbBoard {
    pid: 0x5405,
    product: "AJAZZ Keyboard",
    collections: &[
        at(0x0001, 0x0006, 0, KEYBOARD),
        at(0x0001, 0x0006, 1, KEYBOARD_ALL_KEYS),
        at(0x000C, 0x0001, 1, CONSUMER),
        at(0x0001, 0x0080, 1, SYSTEM),
        at(0x0001, 0x0002, 1, MOUSE),
        at(0xFFB0, 0x0001, 2, FFB0),
    ],
};

/// The same board in a keyboard of AJAZZ's that has no model file.
pub static OTHER: UsbBoard =
    UsbBoard { pid: AK980_MAX.pid, product: "AJAZZ TEST BOARD", collections: AK980_MAX.collections };

/// Report 97: `1CA6:090E`. Its `FFF0` collection has the command channel's
/// shape, and no file of the vendor mentions it.
pub static AK820_V2: UsbBoard = UsbBoard {
    pid: 0x090E,
    product: "AJAZZ AK820 V2",
    collections: &[
        at(0x0001, 0x0006, 2, KEYBOARD_ALL_KEYS),
        at(0xFFB0, 0x0001, 3, FFB0),
        at(0x0001, 0x0006, 1, KEYBOARD),
        at(0xFFF0, 0x0001, 0, FFF0),
        at(0x000C, 0x0001, 2, CONSUMER),
        at(0x0001, 0x0080, 2, SYSTEM),
        at(0x0001, 0x0002, 2, MOUSE),
    ],
};

impl UsbBoard {
    pub fn interfaces(&self) -> Vec<HidInterface> {
        self.collections
            .iter()
            .enumerate()
            .map(|(i, c)| HidInterface {
                vid: VID,
                pid: self.pid,
                release: 0x0100,
                usage_page: c.usage_page,
                usage: c.usage,
                interface_number: c.interface,
                bus: Bus::Usb,
                manufacturer: None,
                product: Some(self.product.into()),
                product_stored: false,
                serial: None,
                path: format!("sim:{:04X}:{i}", self.pid),
            })
            .collect()
    }

    /// The report descriptor of collection `i`.
    pub fn descriptor(&self, i: usize) -> Vec<u8> {
        self.collections[i].descriptor.split_whitespace().filter_map(|b| u8::from_str_radix(b, 16).ok()).collect()
    }
}

/// A key of the made-up drawings: the gap before it in quarter keys, its
/// shape as `03 05` numbers it, its code.
type Key = (u8, u8, u16);

/// Where each row starts, in quarter keys from the top.
const ROW_Y: [u16; ROWS as usize] = [0, 5, 9, 13, 17, 21];

const F_ROW: [Key; 13] = [
    (0, 1, 0x29),
    (4, 1, 0x3A),
    (0, 1, 0x3B),
    (0, 1, 0x3C),
    (0, 1, 0x3D),
    (2, 1, 0x3E),
    (0, 1, 0x3F),
    (0, 1, 0x40),
    (0, 1, 0x41),
    (2, 1, 0x42),
    (0, 1, 0x43),
    (0, 1, 0x44),
    (0, 1, 0x45),
];
const NUMBERS: [Key; 14] = [
    (0, 1, 0x35),
    (0, 1, 0x1E),
    (0, 1, 0x1F),
    (0, 1, 0x20),
    (0, 1, 0x21),
    (0, 1, 0x22),
    (0, 1, 0x23),
    (0, 1, 0x24),
    (0, 1, 0x25),
    (0, 1, 0x26),
    (0, 1, 0x27),
    (0, 1, 0x2D),
    (0, 1, 0x2E),
    (0, 5, 0x2A),
];
const TOP: [Key; 14] = [
    (0, 3, 0x2B),
    (0, 1, 0x14),
    (0, 1, 0x1A),
    (0, 1, 0x08),
    (0, 1, 0x15),
    (0, 1, 0x17),
    (0, 1, 0x1C),
    (0, 1, 0x18),
    (0, 1, 0x0C),
    (0, 1, 0x12),
    (0, 1, 0x13),
    (0, 1, 0x2F),
    (0, 1, 0x30),
    (0, 3, 0x31),
];
const HOME: [Key; 13] = [
    (0, 4, 0x39),
    (0, 1, 0x04),
    (0, 1, 0x16),
    (0, 1, 0x07),
    (0, 1, 0x09),
    (0, 1, 0x0A),
    (0, 1, 0x0B),
    (0, 1, 0x0D),
    (0, 1, 0x0E),
    (0, 1, 0x0F),
    (0, 1, 0x33),
    (0, 1, 0x34),
    (0, 6, 0x28),
];
const BOTTOM: [Key; 13] = [
    (0, 6, 0xE1),
    (0, 1, 0x1D),
    (0, 1, 0x1B),
    (0, 1, 0x06),
    (0, 1, 0x19),
    (0, 1, 0x05),
    (0, 1, 0x11),
    (0, 1, 0x10),
    (0, 1, 0x36),
    (0, 1, 0x37),
    (0, 1, 0x38),
    (0, 4, 0xE5),
    (0, 1, 0x52),
];
const SPACE: [Key; 10] = [
    (0, 2, 0xE0),
    (0, 2, 0xE3),
    (0, 2, 0xE2),
    (0, 9, 0x2C),
    (0, 1, 0xE6),
    (0, 1, 0xF101),
    (0, 1, 0xE4),
    (0, 1, 0x50),
    (0, 1, 0x51),
    (0, 1, 0x4F),
];

/// The last keys of each row: one column and a knob.
const COLUMN: [&[Key]; ROWS as usize] =
    [&[(2, 1, 0x4C), (0, 12, 0x20E2)], &[(0, 1, 0x4A)], &[(0, 1, 0x4B)], &[(0, 1, 0x4E)], &[(0, 1, 0x4D)], &[]];
/// The last keys of each row: a knob and a number pad.
const PAD: [&[Key]; ROWS as usize] = [
    &[(2, 1, 0x4C), (2, 12, 0x20E2)],
    &[(1, 1, 0x53), (0, 1, 0x54), (0, 1, 0x55), (0, 1, 0x56)],
    &[(1, 1, 0x5F), (0, 1, 0x60), (0, 1, 0x61), (0, 10, 0x57)],
    &[(1, 1, 0x5C), (0, 1, 0x5D), (0, 1, 0x5E)],
    &[(1, 1, 0x59), (0, 1, 0x5A), (0, 1, 0x5B), (0, 10, 0x58)],
    &[(1, 1, 0x62), (0, 1, 0x63)],
];

/// Quarter keys a shape is wide (as `kb_protocol::spark::layout` reads it).
fn wide(shape: u8) -> u16 {
    match shape {
        1..=8 => u16::from(shape) + 3,
        9 => 25,
        _ => 4,
    }
}

/// The cells and base codes of a drawing with these last keys.
fn drawing(last: [&[Key]; ROWS as usize]) -> (Vec<u16>, Vec<u16>) {
    let common: [&[Key]; ROWS as usize] = [&F_ROW, &NUMBERS, &TOP, &HOME, &BOTTOM, &SPACE];
    let (mut places, mut codes) = (vec![0; CELLS], vec![0; CELLS]);
    for (row, y) in ROW_Y.into_iter().enumerate() {
        let mut x = 0;
        for (col, &(gap, shape, code)) in common[row].iter().chain(last[row]).enumerate() {
            x += u16::from(gap);
            let cell = row * usize::from(COLS) + col;
            places[cell] = y << 11 | x << 4 | u16::from(shape);
            codes[cell] = code;
            x += wide(shape);
        }
    }
    (places, codes)
}

/// The lights of one area.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AreaState {
    pub effects: u8,
    pub rows: u8,
    pub cols: u8,
    /// On, effect, brightness, speed, direction, colour.
    pub base: [u8; 6],
    /// Eight times `B G R H`.
    pub palette: [u8; 32],
    pub correction: [u8; 3],
    /// What the user painted, `B G R` by lamp.
    pub painted: Vec<Option<[u8; 3]>>,
}

/// One stored macro.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MacroState {
    /// Valid, steps, repeat, play mode, as `07 01` answers.
    pub head: [u8; 6],
    pub steps: Vec<[u8; 4]>,
}

/// Everything that belongs to a profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    /// Codes by system, layer and cell.
    pub keys: [Vec<u16>; 2],
    pub areas: Vec<AreaState>,
    pub macros: Vec<MacroState>,
    /// The magnetic settings by cell (`04 01`, from byte 4).
    pub magnetic: Vec<[u8; 23]>,
    /// The advanced function by cell (`06 01`, from byte 4); 0 for none.
    pub advanced: Vec<[u8; 17]>,
}

/// What it answers about a cell that holds no key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Empty {
    Silent,
    Refused,
}

/// What the simulated keyboard gets wrong, or what happens to it, by the
/// number of the request (from 1).
#[derive(Debug, Clone, Default)]
pub struct Faults {
    /// No reply to this request.
    pub drop_reply: Option<usize>,
    /// The reply to this request comes only with the next one.
    pub late_reply: Option<usize>,
    /// No reply from this request on.
    pub mute_from: Option<usize>,
    /// These reports come before the reply to this request: the keyboard's
    /// own, or replies to another program.
    pub before: Vec<(usize, Vec<u8>)>,
    /// Every reply takes so long.
    pub slow: Duration,
    /// It says nothing about the magnetic settings of a cell without a key,
    /// nor of the knob; or that it doesn't know them.
    pub empty_cells: Option<Empty>,
    /// Commands it says it doesn't know.
    pub unknown: Vec<(u8, u8)>,
    /// Writing this request fails.
    pub fail_write: Option<usize>,
    /// The same from this request on: the cable went.
    pub gone_from: Option<usize>,
    /// Only so many bytes of this request are written.
    pub short_write: Option<(usize, usize)>,
    /// Writes are answered and not done.
    pub ignore_writes: bool,
    /// The same for these alone: area, and 0 for the effect or 1 for the
    /// colours.
    pub ignored: Vec<[u8; 2]>,
    /// These are answered as unknown, done or not.
    pub refused: Vec<[u8; 2]>,
    /// The cable goes right after a write ([`Self::gone_from`]).
    pub gone_after_write: bool,
    /// Writes are done and not answered.
    pub silent_writes: bool,
    /// So many reads of the effect after a write still tell the old one.
    pub stale_reads: usize,
    /// The effect is never stored above this number (K0: a real one did so).
    pub highest_effect: Option<u8>,
    /// A write also changes this key's magnetic settings: what must never
    /// happen, and what the app must notice.
    pub touched: Option<usize>,
    /// A key that is written takes this one along.
    pub neighbour: Option<usize>,
    /// This part of a macro's steps, or of the painted keys, is answered and
    /// not stored.
    pub lost_part: Option<u8>,
    /// A macro's head is answered and not stored.
    pub lost_head: bool,
    /// A macro's steps also change the first step of this slot.
    pub shared_steps: Option<usize>,
    /// The user switches to this profile right before this request, and the
    /// keyboard says so.
    pub switched: Option<(usize, u8)>,
    /// The same, and nothing says so.
    pub switched_silently: Option<(usize, u8)>,
    /// The user switches to the other system right before this request.
    pub other_system: Option<usize>,
    /// Another program gives a key (by cell) this code right before this
    /// request.
    pub key_given: Option<(usize, usize, u16)>,
}

impl Faults {
    /// A packet may land where nobody sent it: its profile was switched.
    fn switches(&self) -> bool {
        self.switched.is_some() || self.switched_silently.is_some()
    }
}

/// Everything the simulated keyboard holds and saw.
#[derive(Debug, Clone)]
pub struct SimState {
    pub protocol: [u8; 4],
    /// 1 for a keyboard, 2 for a mouse.
    pub kind: u8,
    pub bootloader: bool,
    /// Never to be seen outside the simulator.
    pub serial: [u8; 12],
    /// `01 03`: switches, links, basics, extras.
    pub features: [u8; 4],
    /// The version it tells (`01 02`).
    pub firmware: [u8; 4],
    pub system: u8,
    pub active: u8,
    pub profiles: Vec<Profile>,
    pub places: Vec<u16>,
    /// The factory's codes by system, layer and cell.
    pub factory: [Vec<u16>; 2],
    pub double_lamps: u8,
    /// Macros it says it has.
    pub macro_slots: u8,
    /// 0, 1 or 2 for 1, 3 or 5.
    pub space_lamps: u8,
    pub light_sleep: u16,
    pub faults: Faults,
    /// Every request, without the report ID.
    pub requests: Vec<Vec<u8>>,
    /// How long a try waits for its reply.
    pub wait: Duration,
    /// Leave the report ID in front of replies, as some backends do.
    pub keep_report_id: bool,
    /// How long the keyboard is left alone after a write.
    pub settle: Duration,
    replies: VecDeque<Vec<u8>>,
    late: Option<Vec<u8>>,
    /// The effect before the last write, and reads that still tell it.
    stale: Option<([u8; 6], usize)>,
}

fn layered(base: &[u16]) -> Vec<u16> {
    let mut all = base.to_vec();
    // The factory's Fn layer: F1–F12 on the numbers, the factory reset on
    // the space bar, the rest as below.
    let mut fn_layer: Vec<u16> = base.iter().map(|&c| u16::from(c != 0)).collect();
    for (cell, code) in base.iter().enumerate() {
        match code {
            0x1E..=0x27 => fn_layer[cell] = code + 0x1C,
            0x2C => fn_layer[cell] = 0xF200,
            _ => {}
        }
    }
    all.extend(fn_layer);
    for _ in 2..LAYERS {
        all.extend(base.iter().map(|&c| u16::from(c != 0)));
    }
    all
}

fn area(effects: u8, rows: u8, cols: u8, lamps: usize) -> AreaState {
    let mut palette = [0; 32];
    for (i, swatch) in palette.chunks_exact_mut(4).enumerate() {
        swatch[..3].copy_from_slice(&[16 * i as u8, 255 - 16 * i as u8, 8]);
    }
    AreaState {
        effects,
        rows,
        cols,
        base: [1, 3, 80, 50, 0, 0],
        palette,
        correction: [100, 90, 80],
        painted: vec![None; lamps],
    }
}

impl SimState {
    fn new(last: [&[Key]; ROWS as usize]) -> Self {
        let (places, base) = drawing(last);
        let layers = layered(&base);
        let profile = |i: usize| Profile {
            name: if i == 1 { "Oyun".into() } else { String::new() },
            keys: [layers.clone(), layers.clone()],
            areas: vec![area(20, 6, 21, CELLS), area(5, 1, 38, 38)],
            macros: vec![MacroState::default(); 16],
            // A different depth on every key, so that none can be mixed up.
            magnetic: (0..CELLS).map(|c| std::array::from_fn(|b| (c + 7 * b + i) as u8)).collect(),
            advanced: vec![[0; 17]; CELLS],
        };
        Self {
            protocol: [1, 3, 0, 0],
            kind: 1,
            bootloader: false,
            serial: *b"SERIALNUMBER",
            features: [2, 1, 3, 0],
            firmware: [1, 2, 0, 1],
            system: 0,
            active: 0,
            profiles: (0..4).map(profile).collect(),
            places,
            factory: [layers.clone(), layers.clone()],
            double_lamps: 0,
            macro_slots: 16,
            space_lamps: 1,
            light_sleep: 5,
            faults: Faults::default(),
            requests: Vec::new(),
            wait: Duration::from_millis(20),
            keep_report_id: false,
            settle: Duration::ZERO,
            replies: VecDeque::new(),
            late: None,
            stale: None,
        }
    }

    /// The active profile.
    pub fn profile(&self) -> &Profile {
        &self.profiles[usize::from(self.active)]
    }

    pub fn profile_mut(&mut self) -> &mut Profile {
        &mut self.profiles[usize::from(self.active)]
    }

    /// The user switches the profile on the keyboard: it says so.
    pub fn switch_profile(&mut self, to: u8) {
        self.active = to;
        self.replies.push_back(report(&[&[2, 3, 1, to]]));
    }

    /// A report that no question of the app's brought.
    pub fn says(&mut self, bytes: &[u8]) {
        self.replies.push_back(report(&[bytes]));
    }

    /// The user changes the effect on the keyboard: it says so.
    pub fn switch_effect(&mut self, effect: u8) {
        self.profile_mut().areas[0].base[1] = effect;
        let base = self.profile().areas[0].base;
        self.replies.push_back(report(&[&[5, 1, 0, 0], &base]));
    }

    /// What a lamp shows: what was painted, or the effect.
    fn lamp(area: &AreaState, lamp: usize) -> [u8; 4] {
        match area.painted.get(lamp) {
            Some(Some([b, g, r])) => [*b, *g, *r, 0xFF],
            Some(None) if area.base[0] != 0 => [lamp as u8, 40, 200, 0],
            _ => [0; 4],
        }
    }

    fn receive(&mut self, wire: &[u8]) -> Result<usize> {
        assert_eq!((wire.len(), wire[0]), (frame::WIRE_LEN, 0), "a packet of another shape");
        self.requests.push(wire[1..].to_vec());
        let n = self.requests.len();
        if self.faults.fail_write == Some(n) || self.faults.gone_from.is_some_and(|from| n >= from) {
            return Err(SparkError::Transport(TransportError::Refused("simulated write failure")));
        }
        if let Some((_, written)) = self.faults.short_write.filter(|&(at, _)| at == n) {
            return Ok(written);
        }
        if let Some(late) = self.late.take() {
            self.replies.push_back(late);
        }
        if let Some((_, to)) = self.faults.switched.filter(|&(at, _)| at == n) {
            self.switch_profile(to);
        }
        if let Some((_, to)) = self.faults.switched_silently.filter(|&(at, _)| at == n) {
            self.active = to;
        }
        if self.faults.other_system == Some(n) {
            self.system ^= 1;
        }
        if let Some((_, cell, code)) = self.faults.key_given.filter(|&(at, ..)| at == n) {
            self.profile_mut().keys[0][cell] = code;
        }
        let Some(reply) = self.store(&wire[1..]).or_else(|| Some(self.answer(&wire[1..]))).filter(|r| !r.is_empty())
        else {
            return Ok(wire.len());
        };
        for (_, r) in self.faults.before.iter().filter(|(at, _)| *at == n) {
            self.replies.push_back(report(&[r]));
        }
        if self.faults.drop_reply == Some(n) || self.faults.mute_from.is_some_and(|m| n >= m) {
            return Ok(wire.len());
        }
        if self.faults.late_reply == Some(n) {
            self.late = Some(reply);
        } else {
            self.replies.push_back(reply);
        }
        Ok(wire.len())
    }

    /// A write, done as the vendor's page expects it; its reply, empty for
    /// none. `None` for a question.
    fn store(&mut self, req: &[u8]) -> Option<Vec<u8>> {
        if !matches!(req[..2], [5, 2 | 4] | [3, 4] | [7, 2 | 4]) {
            return None;
        }
        assert!(self.kind == 1 && !self.bootloader, "written to no keyboard");
        let used = match req[..4] {
            [5, 2, _, 0] => 4 + 6,
            [5, 2, _, 1] => 4 + 32,
            [5, 4, 0, _] => 64,
            [3, 4, 0, _] => 7,
            [7, 2, ..] => 9,
            [7, 4, ..] => 64,
            _ => panic!("the keyboard received a write it must not: {:02X?}", &req[..10]),
        };
        assert!(req[used..].iter().all(|&b| b == 0), "bytes behind a write");
        let faults = self.faults.clone();
        let light = [req[2], req[3]];
        let of_light = req[..2] == [5, 2];
        let done = !faults.ignore_writes && !(of_light && faults.ignored.contains(&light));
        match req[0] {
            5 if of_light => self.store_light(&req[..used], done),
            5 => self.store_lamps(&req[..used], done && faults.lost_part != Some(req[3])),
            3 => self.store_key(req[3], req[4], u16::from_le_bytes([req[5], req[6]]), done),
            _ => self.store_macro(&req[..used], done),
        }
        if let (Some(cell), true) = (faults.touched, done) {
            self.profile_mut().magnetic[cell][1] ^= 1;
        }
        if faults.gone_after_write {
            self.faults.gone_from = Some(self.requests.len() + 1);
        }
        Some(if faults.silent_writes {
            Vec::new()
        } else if of_light && faults.refused.contains(&light) {
            report(&[&[5, 0xFF]])
        } else if req[0] == 7 && faults.refused.contains(&[7, req[1]]) {
            report(&[&[7, 0xFF]])
        } else {
            req.to_vec()
        })
    }

    /// Whether an earlier request started with these bytes.
    fn read_before(&self, head: &[u8]) -> bool {
        self.requests.iter().any(|r| r.starts_with(head))
    }

    fn store_light(&mut self, req: &[u8], done: bool) {
        let (area, what) = (req[2], req[3]);
        assert!(self.read_before(&[5, 1, area, what]), "a light written before it was read: {req:02X?}");
        if !done {
            return;
        }
        let (stale, highest) = (self.faults.stale_reads, self.faults.highest_effect.unwrap_or(u8::MAX));
        let a = &mut self.profile_mut().areas[usize::from(area)];
        let old = a.base;
        if what == 0 {
            a.base.copy_from_slice(&req[4..]);
            a.base[1] = a.base[1].min(highest);
        } else {
            a.palette.copy_from_slice(&req[4..]);
        }
        self.stale = (what == 0 && stale > 0).then_some((old, stale));
    }

    fn store_lamps(&mut self, req: &[u8], done: bool) {
        let part = req[3];
        assert!(part < 9 && self.read_before(&[5, 3, 0, part]), "lamps painted before they were read: {part}");
        let area = &mut self.profile_mut().areas[0];
        for (i, lamp) in req[4..].chunks_exact(4).enumerate() {
            let at = 15 * usize::from(part) + i;
            if at >= CELLS {
                assert!(lamp == [0; 4], "a lamp behind the last cell");
                continue;
            }
            assert!(matches!(lamp[3], 0 | 0xFF), "a mark nobody writes: {lamp:02X?}");
            if done {
                area.painted[at] = (lamp[3] == 0xFF).then_some([lamp[0], lamp[1], lamp[2]]);
            }
        }
    }

    fn store_macro(&mut self, req: &[u8], done: bool) {
        let slot = req[2];
        assert!(slot < self.macro_slots, "a macro it doesn't have: {slot}");
        assert!(self.read_before(&[7, 1, slot]), "a macro written before it was read");
        let (lost, switches) = (self.faults.lost_part, self.faults.switches());
        let (no_head, shared) = (self.faults.lost_head, self.faults.shared_steps);
        let m = &mut self.profile_mut().macros[usize::from(slot)];
        if req[1] == 2 {
            assert!(req[3] <= 1 && req[8] <= 5, "a macro's head: {req:02X?}");
            if done && !no_head {
                m.head.copy_from_slice(&req[3..]);
                // What the steps were stays until they are written, and
                // where there were none the memory is erased.
                m.steps.resize(usize::from(u16::from_le_bytes([req[4], req[5]])), [0xFF; 4]);
            }
            return;
        }
        let from = 15 * usize::from(req[3]);
        for (i, step) in req[4..].chunks_exact(4).enumerate() {
            let step = [step[0], step[1], step[2], step[3]];
            match m.steps.get_mut(from + i) {
                Some(to) if done && lost != Some(req[3]) => *to = step,
                // Behind the end of the macro there is room for what the
                // others have: nothing may be there.
                None if done => assert!(step == [0; 4] || switches, "a step behind the macro's end"),
                _ => {}
            }
        }
        if let Some(other) = shared {
            self.profile_mut().macros[other].steps[0][2] ^= 1;
        }
    }

    fn store_key(&mut self, row: u8, col: u8, code: u16, done: bool) {
        assert!(row < ROWS && col < COLS, "no cell of the grid");
        assert!(self.read_before(&[3, 1, 0, row]), "a key written before its row was read");
        let cell = usize::from(row) * usize::from(COLS) + usize::from(col);
        assert!(matches!(self.places[cell] & 0x0F, 1..=11), "no key in cell {cell}");
        // Written out once more, without the driver's words for it.
        let own = |c: u16| c >= 0xF000 && !(0xF500..=0xF50F).contains(&c);
        let system = usize::from(self.system);
        let neighbour = self.faults.neighbour;
        let p = self.profile_mut();
        assert!(!own(code) && !own(p.keys[system][cell]), "one of the keyboard's own functions in cell {cell}");
        assert!(p.advanced[cell][0] == 0, "a key with an advanced function in cell {cell}");
        if done {
            p.keys[system][cell] = code;
            if let Some(other) = neighbour {
                p.keys[system][other] = code;
            }
        }
    }

    /// Whether an earlier request was these two bytes.
    fn asked(&self, command: [u8; 2]) -> bool {
        self.requests[..self.requests.len() - 1].iter().any(|r| r[..2] == command)
    }

    fn answer(&mut self, req: &[u8]) -> Vec<u8> {
        let (group, command) = (req[0], req[1]);
        // How long each question is; `02 03 03 i` names a profile.
        let len = match (group, command, req[2]) {
            (1, ..) => 2,
            (2, 3, 3) => 4,
            (2, ..) | (3, 5, _) | (7, 1, _) => 3,
            _ => 4,
        };
        assert!(req[len..].iter().all(|&b| b == 0), "more than a question: {req:02X?}");
        if group != 1 {
            assert!(self.asked([1, 1]) && self.asked([1, 2]), "asked before it said what it is: {:02X?}", &req[..5]);
        }
        if self.asked([1, 2]) {
            assert!(self.kind == 1 || command == 2, "a device that is no keyboard was asked {:02X?}", &req[..5]);
            assert!(!self.bootloader || command == 2, "a bootloader was asked {:02X?}", &req[..5]);
        }
        if self.faults.unknown.contains(&(group, command)) {
            return report(&[&[group, 0xFF]]);
        }
        if let ([4 | 6, 1, row, col], Some(empty)) = (&req[..4], self.faults.empty_cells) {
            let cell = usize::from(*row) * usize::from(COLS) + usize::from(*col);
            if !matches!(self.places[cell] & 0x0F, 1..=11) {
                return match empty {
                    Empty::Silent => Vec::new(),
                    Empty::Refused => report(&[&[group, 0xFF]]),
                };
            }
        }
        if let ([5, 1, 0, 0], Some((old, left))) = (&req[..4], self.stale) {
            self.stale = (left > 1).then_some((old, left - 1));
            return report(&[&[5, 1, 0, 0], &old]);
        }
        let p = self.profile();
        let grid = |cells: &[u16], row: u8| -> Vec<u8> {
            let from = usize::from(row) * usize::from(COLS);
            cells[from..from + usize::from(COLS)].iter().flat_map(|c| c.to_le_bytes()).collect()
        };
        let layer = |codes: &[u16], layer: u8, row: u8| {
            let from = usize::from(layer) * CELLS;
            grid(&codes[from..from + CELLS], row)
        };
        let cell = |row: u8, col: u8| usize::from(row) * usize::from(COLS) + usize::from(col);
        match [req[0], req[1], req[2], req[3]] {
            [1, 1, ..] => report(&[&[1, 1], &self.protocol]),
            [1, 2, ..] => {
                let mut r = report(&[&[1, 2, self.kind, 0, 0, 0x30, 0, 9], &self.firmware, &[1, 0, 0, 0]]);
                r[16] = if self.bootloader { 0xFF } else { 0 };
                r[frame::SERIAL].copy_from_slice(&self.serial);
                r[29..41].copy_from_slice(b"202612011200");
                r
            }
            [1, 3, ..] => report(&[&[1, 3], &self.features]),
            [2, 3, 0, _] => report(&[&[2, 3, 0, self.profiles.len() as u8, 0, 1, 2, 3]]),
            [2, 3, 1, _] => report(&[&[2, 3, 1, self.active]]),
            [2, 3, 3, i] => match self.profiles.get(usize::from(i)) {
                Some(named) => report(&[&[2, 3, 3, i], named.name.as_bytes()]),
                None => report(&[&[2, 3, 0xFF]]),
            },
            [2, 4, 1, _] => report(&[&[2, 4, 1, self.system]]),
            [2, 8, 0, _] => {
                let mut r = vec![2, 8, 0, p.areas.len() as u8];
                for (i, a) in p.areas.iter().enumerate() {
                    r.extend([i as u8, a.effects, a.rows, a.cols]);
                }
                report(&[&r])
            }
            [2, 10, 0, _] => {
                assert!(self.protocol >= [1, 0, 1, 0], "02 0A on an old protocol");
                report(&[&[2, 10, 0, self.double_lamps]])
            }
            [2, 11, 0, _] => report(&[&[2, 11, 0, self.space_lamps]]),
            [2, 13, 1, _] => {
                assert!(self.protocol >= [1, 0, 4, 0], "02 0D on an old protocol");
                report(&[&[2, 13, 1], &self.light_sleep.to_le_bytes()])
            }
            [2, 14, 0, _] => {
                assert!(self.protocol >= [1, 1, 4, 0], "02 0E on an old protocol");
                report(&[&[2, 14, 0, self.macro_slots, 0xC0, 3]])
            }
            [3, 1, l, row] if l < LAYERS && row < ROWS => {
                report(&[&[3, 1, l, row], &layer(&p.keys[usize::from(self.system)], l, row)])
            }
            [3, 5, row, _] if row < ROWS => report(&[&[3, 5, row], &grid(&self.places, row)]),
            [3, 6, set, row] if set & 0x0F < LAYERS && set >> 4 < 2 && row < ROWS => {
                assert!(self.protocol >= [1, 0, 6, 0], "03 06 on an old protocol");
                report(&[&[3, 6, set, row], &layer(&self.factory[usize::from(set >> 4)], set & 0x0F, row)])
            }
            [4, 1, row, col] if row < ROWS && col < COLS => report(&[&[4, 1, row, col], &p.magnetic[cell(row, col)]]),
            [6, 1, row, col] if row < ROWS && col < COLS => report(&[&[6, 1, row, col], &p.advanced[cell(row, col)]]),
            [5, 1, a, what] if usize::from(a) < p.areas.len() && what < 3 => {
                let area = &p.areas[usize::from(a)];
                let data: &[u8] = match what {
                    0 => &area.base,
                    1 => &area.palette,
                    _ => &area.correction,
                };
                report(&[&[5, 1, a, what], data])
            }
            [5, 3, a, part] if usize::from(a) < p.areas.len() => {
                let area = &p.areas[usize::from(a)];
                let from = 15 * usize::from(part);
                assert!(from < area.painted.len(), "lamps past the end of area {a}: part {part}");
                let lamps: Vec<u8> = (from..from + 15).flat_map(|i| Self::lamp(area, i)).collect();
                report(&[&[5, 3, a, part], &lamps])
            }
            [7, 1, slot, _] if slot < self.macro_slots => report(&[&[7, 1, slot], &p.macros[usize::from(slot)].head]),
            [7, 3, slot, part] if slot < self.macro_slots => {
                let steps: Vec<u8> = p.macros[usize::from(slot)]
                    .steps
                    .iter()
                    .skip(15 * usize::from(part))
                    .take(15)
                    .flatten()
                    .copied()
                    .collect();
                report(&[&[7, 3, slot, part], &steps])
            }
            other => panic!("the keyboard received something that is not a question about it: {other:02X?}"),
        }
    }
}

/// A report of these parts, filled with zeros.
fn report(parts: &[&[u8]]) -> Vec<u8> {
    let mut r = parts.concat();
    assert!(r.len() <= frame::REPORT_LEN);
    r.resize(frame::REPORT_LEN, 0);
    r
}

/// A simulated keyboard. Clones share it.
#[derive(Debug, Clone)]
pub struct Sim(Arc<Mutex<SimState>>);

impl Sim {
    /// A keyboard with a number pad and a knob.
    pub fn ak980_max() -> Self {
        Self(Arc::new(Mutex::new(SimState::new(PAD))))
    }

    /// A 75 % keyboard with a knob.
    pub fn ak820_v2() -> Self {
        Self(Arc::new(Mutex::new(SimState::new(COLUMN))))
    }

    pub fn state(&self) -> MutexGuard<'_, SimState> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// [`super::open`] for this one.
    pub fn open(&self) -> Result<Spark> {
        super::introduce(Box::new(SimPort(self.clone())), None).map_err(|unmet| unmet.why)
    }

    /// [`super::open_to_ask`] for this one.
    pub fn open_to_ask(&self, limit: Duration) -> std::result::Result<Spark, super::Unmet> {
        super::introduce(Box::new(SimPort(self.clone())), Some(limit))
    }
}

/// The command collection of a simulated keyboard.
struct SimPort(Sim);

impl SparkPort for SimPort {
    fn write(&mut self, wire: &[u8]) -> Result<usize> {
        self.0.state().receive(wire)
    }

    fn read(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>> {
        let slow = self.0.state().faults.slow;
        if !slow.is_zero() {
            std::thread::sleep(slow.min(timeout));
            if timeout < slow {
                return Ok(None);
            }
        }
        let mut s = self.0.state();
        let keep = s.keep_report_id;
        Ok(s.replies.pop_front().map(|mut r| {
            if keep {
                r.insert(0, 0);
            }
            r
        }))
    }

    fn wait(&self) -> Duration {
        self.0.state().wait
    }

    fn settle(&self) -> Duration {
        self.0.state().settle
    }
}
