//! A simulated "AA" keyboard for developing the family without one (plan
//! K-11), in a debug build made with the `sim` feature (`pnpm tauri dev
//! --features sim`). `KEYMOTION_SIM` names it:
//!
//! * `aa769`: the AK980 PRO on firmware 769 (USB 0C45:8039);
//! * `aa8802`: the AK980 V2 PRO of issue #221 (USB 0C45:8802, firmware
//!   0x0129), as far as it is known: its own name, ids, descriptors and
//!   device information on the 769 board's behaviour (kb_core
//!   `Sim::ak980_v2_pro`);
//! * `rx980`: the AK980 PRO (firmware 1.06) behind its 2.4 GHz receiver
//!   (`0C45:FEFE`), answering as measured on 2026-12-12
//!   (kb_core `receiver::sim`).
//! * `aa-mk87`: a keyboard known from AJAZZ's own driver only
//!   (kb_devices `boards.json`), the MK87 with a screen (USB 0C45:8047
//!   "AJAZZ KEYBOARD", firmware 1.19, the "AA" layout, model code 18);
//! * `aa-sk98`: an AJAZZ SK98 (`0C45:800D`), whose maker lists eight effects
//!   of its own and few of the family's;
//! * `aa-unknown`: the `aa-mk87` board under a name on no list (made up, so no
//!   list ever has it: "AJAZZ TEST BOARD"), for the card of a keyboard
//!   Keymotion doesn't know and its "Read its identity" (plan Konu 3.4).
//!   Only that read reaches it;
//! * `aa-nameless`: a board that only says "Gaming Keyboard" (USB
//!   0C45:8810), for the user to pick from the keyboards it may be;
//! * `ff13-aks075`: a keyboard of the other family, "04 xx", known from its
//!   maker's program only: the AJAZZ AKS075 (USB 0C45:8009, firmware 1.10;
//!   kb_core `sonix::sim`). Its screen takes no pictures here;
//! * `ff13-ak980`: the same channels as the AJAZZ AK980 PRO with firmware
//!   1.06, the keyboard this project tried: nothing waits for the guide;
//! * `aa-he80`: an Epomaker HE80 (USB 0C45:8092, firmware 1.16) as its
//!   owner measured it (issue #374): it never answers for its factory Fn
//!   layer, and has no battery and no screen;
//! * `shinetek-ak820max` (USB 1A2C:A036), `shinetek-ak108v2` (1A2C:A143) and
//!   `shinetek-ak820` (1A2C:6E81): Shinetek's boards, with the collections of
//!   their owners' reports (kb_core `shinetek::sim`), tried through the
//!   guide that has them do one thing at a time;
//! * `sparklink-ak820v2` (1CA6:090E) and `sparklink-ak980max` (1CA6:5405):
//!   the same for SparkLink's (kb_core `spark::sim`), which tell everything
//!   about themselves, their drawing too;
//! * `shinetek-other` (1A2C:A036 under another name) and `sparklink-other`
//!   (1CA6:5405 under another name): keyboards of the same families that
//!   Keymotion recognizes and has no model for. They take questions only, and
//!   only when "Send keyboard details" is pressed.
//!
//!   Of the faults these seven know `silent` and `unplugged`.
//!
//! The device actor then lists this keyboard and nothing else: no HID
//! device is enumerated or opened and Bluetooth is not scanned, so a real
//! keyboard on the same computer is never reached (driver.rs `Ports::Sim`).
//! The app also runs under its own identifier (`dev.keymotion.sim`), with
//! its own data folder, log folder and single-instance lock, beside an
//! installed copy.
//!
//! The keyboard starts as AJAZZ's 769 updater leaves it (per-key table and
//! macros all 00). `KEYMOTION_SIM_FAULTS` (comma-separated) makes it
//! misbehave: `insane` (a base layer nobody knows: read-only), `silent` (no
//! answer to the device information), `color-unknown` (another tool wrote
//! the effect, so its colour reads back white), `erased` (a per-key table
//! never programmed: all FF), `booting` (its power-on animation runs for
//! 3 s after the app starts: writes meanwhile are dropped), `stalled` (it is
//! on the cable and takes nothing, until the cable was out), `odd-light` (it
//! takes every light and reports one nobody knows). Three make its
//! screen one of another kind, as its device information would say:
//! `turned` (it stands the other way round), `high-first` (the high byte of
//! every pixel first), `odd-screen` (a direction the makers' tools don't
//! know either). With any of them pictures wait for the test guide. The
//! receiver
//! has its own: `away` (the keyboard is off the radio), `joins-later` (it
//! joins 15 s after the app starts, with the receiver's notice), `lossy`
//! (the first request is lost and has to be sent again). The cable has
//! `unplugged` (the cable is out: the keyboard is not listed on it).
//!
//! `KEYMOTION_SIM_BT` adds an AK980 PRO paired over Bluetooth: `connected`
//! (its collections listed, battery 87 %) or `away` (paired, but Windows
//! does not see it connected: another channel, asleep, off). The `sim_radio`
//! command changes the cable and Bluetooth while the app runs, through the
//! same path as Windows' Bluetooth events.
//!
//! `KEYMOTION_SIM_RECEIVER` plugs in another keyboard's 2.4 GHz receiver
//! beside it, under the name given ("2.4G Dongle"), with Apple's ids as AULA
//! and EPOMAKER sell it (`05AC:024F`). Nothing answers behind it. With the
//! fault `unplugged` it is all there is, until `sim_radio` connects the
//! cable: what happens to somebody who only plugged the receiver in.
//!
//! Release builds never contain this module: it needs the `sim` feature,
//! which does not build without debug assertions (lib.rs).

use crate::aa::AaPort;
use crate::driver::Ff13Port;
use kb_core::aa::sim::{Faults, Sim};
use kb_core::aa::UsbIdentity;
use kb_core::shinetek::command_board;
use kb_core::sonix::sim as ff13;
use kb_transport::hid::{Bus, HidInterface};

/// The environment variable that turns the simulator on.
pub const ENV: &str = "KEYMOTION_SIM";
/// Faults to simulate.
pub const ENV_FAULTS: &str = "KEYMOTION_SIM_FAULTS";
/// A keyboard paired over Bluetooth: `connected` or `away`.
pub const ENV_BT: &str = "KEYMOTION_SIM_BT";
/// Another keyboard's receiver: the name it gives.
pub const ENV_RECEIVER: &str = "KEYMOTION_SIM_RECEIVER";
/// The simulated Bluetooth keyboard's paired name (channel 1) and battery.
const BT_NAME: &str = "AK980 PRO-1";
const BT_BATTERY: u8 = 87;
const BT_ADDRESS: u64 = 0x00_00_5E_00_53_01;
/// The identifier the app runs under meanwhile.
pub const IDENTIFIER: &str = "dev.keymotion.sim";
/// WebView2's debugging port, for the end-to-end checks (tools/e2e). On a CI
/// runner WebView2 ignored `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS`, so the
/// simulator passes the port to its window itself.
#[cfg(feature = "sim")]
pub const ENV_CDP_PORT: &str = "KEYMOTION_SIM_CDP_PORT";

/// The windows' WebView2 arguments with the debugging port, when asked for.
#[cfg(feature = "sim")]
pub fn browser_args() -> Option<String> {
    args_with_port(std::env::var(ENV_CDP_PORT).ok().as_deref())
}

/// Tauri's own default WebView2 arguments (used when none are given), and
/// the debugging port; nothing for a missing or unreadable port.
fn args_with_port(port: Option<&str>) -> Option<String> {
    let port: u16 = port?.trim().parse().ok()?;
    Some(format!("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --remote-debugging-port={port}"))
}

const COMMAND: &str = "sim:aa769:ff68";
const DISPLAY: &str = "sim:aa769:ff67";
const KEYBOARD: &str = "sim:aa769:keyboard";
const V2_PRO_COMMAND: &str = "sim:aa8802:ff68";
const V2_PRO_DISPLAY: &str = "sim:aa8802:ff67";
const V2_PRO_KEYBOARD: &str = "sim:aa8802:keyboard";
const RX_KEYBOARD: &str = "sim:rx980:keyboard";
const RX_NOTICES: &str = "sim:rx980:ffff";
const RX_COMMAND: &str = "sim:rx980:ff60";
const RX_FF59: &str = "sim:rx980:ff59";
/// Another keyboard's receiver (`KEYMOTION_SIM_RECEIVER`).
const OTHER_RX_COMMAND: &str = "sim:receiver:ff60";
const OTHER_RX_FF59: &str = "sim:receiver:ff59";
/// How long after the start the keyboard joins with `joins-later`.
const RX_JOINS_AFTER: std::time::Duration = std::time::Duration::from_secs(15);
const MK87_COMMAND: &str = "sim:mk87:ff68";
const MK87_DISPLAY: &str = "sim:mk87:ff67";
const MK87_KEYBOARD: &str = "sim:mk87:keyboard";
const HE80_COMMAND: &str = "sim:he80:ff68";
const HE80_DISPLAY: &str = "sim:he80:ff67";
const HE80_KEYBOARD: &str = "sim:he80:keyboard";
const FF13_COMMAND: &str = "sim:ff13:ff13";
const FF13_DISPLAY: &str = "sim:ff13:ff68";
const FF13_KEYBOARD: &str = "sim:ff13:keyboard";
/// Every board's media keys and second keyboard collection.
const MEDIA: &str = "sim:consumer";
const BITMAP: &str = "sim:keyboard-bitmap";
const RX_MEDIA: &str = "sim:rx980:consumer";
const RX_BITMAP: &str = "sim:rx980:keyboard-bitmap";

// Firmware 769's collections, from its "Request support" report (#154).
const FF68: &str = "06 68 FF 09 61 A1 01 09 62 15 00 26 FF 00 75 08 95 40 81 02 09 63 15 00 26 FF 00 75 08 95 40 91 \
                    02 C0";
const FF67: &str = "06 67 FF 09 61 A1 01 09 64 15 00 26 FF 00 75 08 95 40 81 02 09 63 15 00 26 FF 00 75 08 96 08 10 \
                    91 02 09 62 15 00 26 FF 00 75 08 95 40 B1 02 C0";
// The AK980 V2 PRO's screen collection, from its "Request support" report
// (#221): 769's with the input and output usages swapped. Its FF68 is 769's.
const V2_PRO_FF67: &str = "06 67 FF 09 61 A1 01 09 63 15 00 26 FF 00 75 08 95 40 81 02 09 64 15 00 26 FF 00 75 08 96 \
                           08 10 91 02 09 62 15 00 26 FF 00 75 08 95 40 B1 02 C0";
// The HE80's: no input reports, 4096-byte output (issue #374).
const HE80_FF67: &str = "06 67 FF 09 61 A1 01 09 63 15 00 26 FF 00 75 08 96 00 10 91 02 09 62 15 00 26 FF 00 75 08 95 \
                         40 B1 02 C0";

// The keyboard collections, from the same reports: an array of the keys held
// down, whose codes end at 0x65 (firmware 769, #154; the MK87's report says
// the same) or at 0xFF (the V2 PRO, #221; the HE80, #374).
const KEYS_65: &str = "05 01 09 06 A1 01 05 07 19 E0 29 E7 15 00 25 01 75 01 95 08 81 02 75 08 95 01 81 03 19 00 29 \
                       65 15 00 26 FF 00 75 08 95 06 81 00 05 08 19 01 29 05 15 00 25 01 75 01 95 05 91 02 75 03 95 \
                       01 91 03 C0";
const KEYS_FF: &str = "05 01 09 06 A1 01 05 07 19 E0 29 E7 15 00 25 01 75 01 95 08 81 02 75 08 95 01 81 03 19 00 29 \
                       FF 15 00 26 FF 00 75 08 95 06 81 00 05 08 19 01 29 05 15 00 25 01 75 01 95 05 91 02 75 03 95 \
                       01 91 03 C0";
// Beside it, a bitmap (one bit per key) and the media keys, alike on every
// board.
const KEY_BITS: &str = "05 01 09 06 A1 01 85 01 05 07 19 00 29 77 15 00 25 01 75 01 95 78 81 02 C0";
const MEDIA_KEYS: &str = "05 0C 09 01 A1 01 85 03 19 00 2A 3C 03 15 00 26 3C 03 75 10 95 01 81 00 C0";
// A receiver's on `0C45:FEFE`, from an owner's report. The AK980 PRO's own
// was measured to have the same ranges (2026-12-12).
const RX_KEYS: &str = "05 01 09 06 A1 01 05 07 19 E0 29 E7 15 00 25 01 75 01 95 08 81 02 75 08 95 01 81 03 19 00 29 \
                       FF 15 00 26 FF 00 75 08 95 05 81 00 05 FF 09 03 15 00 26 FF 00 75 08 95 01 81 02 05 08 19 01 \
                       29 03 15 00 25 01 75 01 95 03 91 02 75 05 95 01 91 03 C0";
const FF59: &str = "06 59 FF 09 61 A1 01 09 62 15 00 26 FF 00 75 08 95 40 81 02 09 63 15 00 26 FF 00 75 08 95 40 91 \
                    02 C0";
const RX_KEY_BITS: &str = "05 01 09 06 A1 01 85 03 05 07 19 00 29 77 15 00 25 01 75 01 95 78 81 02 C0";
const RX_MEDIA_KEYS: &str = "05 0C 09 01 A1 01 85 01 19 00 2A 3C 03 15 00 26 3C 03 75 10 95 01 81 00 C0";

fn hex(s: &str) -> Vec<u8> {
    s.split_whitespace().filter_map(|b| u8::from_str_radix(b, 16).ok()).collect()
}

/// A keyboard the simulator can be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Board {
    /// `aa769`: the AK980 PRO on firmware 769.
    Ak980,
    /// `aa8802`: the AK980 V2 PRO.
    V2Pro,
    /// `rx980`: the AK980 PRO behind its 2.4 GHz receiver.
    Receiver,
    /// `aa-mk87`: AJAZZ's MK87, known from its maker's driver only.
    Mk87,
    /// `aa-sk98`: an AJAZZ SK98, one of the keyboards with effects of their
    /// own.
    Sk98,
    /// `aa-unknown`: the same board as `aa-mk87` under a made-up name.
    Unknown,
    /// `aa-nameless`: a board that only says "Gaming Keyboard".
    Nameless,
    /// `aa-he80`: an Epomaker HE80, which has no factory Fn layer to report.
    He80,
    /// `ff13-aks075`: the AJAZZ AKS075, of the "04 xx" family.
    Aks075,
    /// `ff13-ak980`: the AK980 PRO with the firmware it is sold with.
    Ak980Ff13,
}

impl Board {
    fn named(name: &str) -> Option<Self> {
        match name {
            "aa769" => Some(Self::Ak980),
            "aa8802" => Some(Self::V2Pro),
            "rx980" => Some(Self::Receiver),
            "aa-mk87" => Some(Self::Mk87),
            "aa-sk98" => Some(Self::Sk98),
            "aa-unknown" => Some(Self::Unknown),
            "aa-nameless" => Some(Self::Nameless),
            "aa-he80" => Some(Self::He80),
            "ff13-aks075" => Some(Self::Aks075),
            "ff13-ak980" => Some(Self::Ak980Ff13),
            _ => None,
        }
    }

    /// Of the "04 xx" family.
    fn ff13(self) -> bool {
        matches!(self, Self::Aks075 | Self::Ak980Ff13)
    }

    fn sim(self) -> Sim {
        match self {
            // Never listed or opened: the receiver board and the "04 xx" ones
            // have no "AA" channel.
            Self::Ak980 | Self::Receiver | Self::Aks075 | Self::Ak980Ff13 => Sim::ak980(),
            Self::V2Pro => Sim::ak980_v2_pro(),
            Self::He80 => Sim::he80(),
            Self::Sk98 => Sim::listed("board-ajazz-sk98-aa", self.usb()),
            Self::Mk87 | Self::Unknown | Self::Nameless => {
                let sim = Sim::ak980();
                {
                    let mut s = sim.state();
                    let usb = self.usb();
                    s.info[6..8].copy_from_slice(&usb.pid.to_le_bytes());
                    s.info[8..10].copy_from_slice(&usb.release.to_le_bytes());
                    s.info[12..14].copy_from_slice(&1u16.to_le_bytes());
                    s.info[14..16].copy_from_slice(&18u16.to_le_bytes());
                    if self == Self::Mk87 {
                        s.lights = Sim::listed_lights("board-ajazz-keyboard-aa-8047", usb);
                    }
                }
                sim
            }
        }
    }

    fn usb(self) -> UsbIdentity {
        match self {
            Self::Ak980 | Self::Receiver => Sim::usb(),
            Self::V2Pro => Sim::v2_pro_usb(),
            Self::Mk87 | Self::Unknown => UsbIdentity { vid: 0x0C45, pid: 0x8047, release: 0x0119 },
            Self::Sk98 => UsbIdentity { vid: 0x0C45, pid: 0x800D, release: 0x0100 },
            Self::Nameless => UsbIdentity { vid: 0x0C45, pid: 0x8810, release: 0x0119 },
            Self::He80 => Sim::he80_usb(),
            Self::Aks075 => UsbIdentity { vid: 0x0C45, pid: 0x8009, release: 0x0110 },
            Self::Ak980Ff13 => UsbIdentity { vid: 0x0C45, pid: 0x8009, release: 0x0106 },
        }
    }

    /// Product and maker strings, as each keyboard's report gives them.
    fn names(self) -> (&'static str, &'static str) {
        match self {
            Self::Ak980 | Self::Ak980Ff13 => ("AK980 PRO", "SONiX"),
            // As measured: the receiver names no maker.
            Self::Receiver => ("AJAZZ AK980 PRO 2.4G", ""),
            Self::V2Pro => ("AJAZZ AK980 V2 PRO", "SONiX."),
            Self::Mk87 => ("AJAZZ KEYBOARD", "SONiX"),
            Self::Sk98 => ("AJAZZ SK98", "SONiX"),
            Self::Unknown => ("AJAZZ TEST BOARD", "SONiX"),
            Self::Nameless => ("Gaming Keyboard", "SONiX"),
            Self::He80 => ("Epomaker HE80", "KEYBOARD"),
            Self::Aks075 => ("AKS075", "SONiX"),
        }
    }

    /// Paths of the keyboard, command and screen collections.
    fn paths(self) -> [&'static str; 3] {
        match self {
            Self::Ak980 => [KEYBOARD, COMMAND, DISPLAY],
            Self::Receiver => [RX_KEYBOARD, RX_COMMAND, RX_NOTICES],
            Self::V2Pro => [V2_PRO_KEYBOARD, V2_PRO_COMMAND, V2_PRO_DISPLAY],
            Self::Mk87 | Self::Sk98 | Self::Unknown | Self::Nameless => [MK87_KEYBOARD, MK87_COMMAND, MK87_DISPLAY],
            Self::He80 => [HE80_KEYBOARD, HE80_COMMAND, HE80_DISPLAY],
            Self::Aks075 | Self::Ak980Ff13 => [FF13_KEYBOARD, FF13_COMMAND, FF13_DISPLAY],
        }
    }

    fn display_descriptor(self) -> Vec<u8> {
        match self {
            Self::Ak980 | Self::Receiver | Self::Mk87 | Self::Sk98 | Self::Unknown | Self::Nameless => hex(FF67),
            Self::V2Pro => hex(V2_PRO_FF67),
            Self::He80 => hex(HE80_FF67),
            Self::Aks075 | Self::Ak980Ff13 => ff13::FF68.to_vec(),
        }
    }

    fn command_descriptor(self) -> Vec<u8> {
        match self {
            Self::Aks075 | Self::Ak980Ff13 => ff13::FF13.to_vec(),
            _ => hex(FF68),
        }
    }

    /// Usage page and usage of the command and screen collections.
    fn channels(self) -> [(u16, u16); 2] {
        match self {
            Self::Aks075 | Self::Ak980Ff13 => [(0xFF13, 0x0001), (0xFF68, 0x0061)],
            _ => [(0xFF68, 0x0061), (0xFF67, 0x0061)],
        }
    }

    fn keyboard_descriptor(self) -> &'static str {
        match self {
            Self::V2Pro | Self::He80 => KEYS_FF,
            Self::Receiver => RX_KEYS,
            _ => KEYS_65,
        }
    }
}

/// A keyboard of a family nobody of this project has one of.
#[derive(Debug, Clone)]
pub enum Kind {
    Shinetek(kb_core::shinetek::sim::Sim),
    Spark(kb_core::spark::sim::Sim, &'static kb_core::spark::sim::UsbBoard),
}

impl Kind {
    fn named(name: &str) -> Option<Self> {
        use kb_core::{shinetek, spark};
        match name {
            "shinetek-ak820max" => Some(Self::Shinetek(shinetek::sim::Sim::ak820_max())),
            "shinetek-ak108v2" => Some(Self::Shinetek(shinetek::sim::Sim::ak108_v2())),
            "shinetek-other" => Some(Self::Shinetek(shinetek::sim::Sim::ak820_max().named("K87 Max"))),
            "shinetek-ak820" => Some(Self::Shinetek(shinetek::sim::Sim::ak820())),
            "sparklink-ak820v2" => Some(Self::Spark(spark::sim::Sim::ak820_v2(), &spark::sim::AK820_V2)),
            "sparklink-ak980max" => Some(Self::Spark(spark::sim::Sim::ak980_max(), &spark::sim::AK980_MAX)),
            "sparklink-other" => Some(Self::Spark(spark::sim::Sim::ak980_max(), &spark::sim::OTHER)),
            _ => None,
        }
    }

    fn silence(&self) {
        match self {
            Self::Shinetek(sim) => sim.state().faults.silent = true,
            Self::Spark(sim, _) => sim.state().faults.mute_from = Some(1),
        }
    }

    /// Its collections, with their report descriptors.
    fn collections(&self) -> Vec<(HidInterface, Vec<u8>)> {
        match self {
            Self::Shinetek(sim) => sim.interfaces().into_iter().map(|(i, d)| (i, d.to_vec())).collect(),
            Self::Spark(_, usb) => {
                usb.interfaces().into_iter().enumerate().map(|(n, i)| (i, usb.descriptor(n))).collect()
            }
        }
    }

    /// Packets it received so far.
    #[cfg(test)]
    pub fn received(&self) -> usize {
        match self {
            Self::Shinetek(sim) => sim.state().packets.len(),
            Self::Spark(sim, _) => sim.state().requests.len(),
        }
    }
}

/// The cable and the Bluetooth side of the simulator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SimRadio {
    /// The simulated keyboard is on the cable.
    pub cable: bool,
    /// An AK980 PRO paired over Bluetooth: `None` not paired, else whether
    /// Windows sees it connected.
    pub bluetooth: Option<bool>,
}

/// A simulated keyboard on the cable, or behind its receiver.
pub struct SimBoard {
    board: Board,
    sim: Sim,
    /// The keyboard instead of `board`, when it is of such a family.
    kind: Option<Kind>,
    radio: SimRadio,
    /// The keyboard behind the receiver (`rx980` only).
    rx: Option<kb_core::receiver::sim::Sim>,
    /// The keyboard of the "04 xx" family ([`Board::ff13`]).
    ff13: Option<ff13::Sim>,
    /// Another keyboard's receiver, by the name it gives.
    other_receiver: Option<String>,
    /// Tests: every command channel opened from now on fails its writes,
    /// as a keyboard whose USB handle died while it stays listed.
    #[cfg(test)]
    pub dead: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Tests: command channels opened so far.
    #[cfg(test)]
    pub opened: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    /// Tests: the looks at the held modifier keys.
    #[cfg(test)]
    pub held: std::sync::Arc<std::sync::Mutex<HeldKeys>>,
    /// Tests: whether it may be written to is its family's to say, as on a
    /// real one (`kb_devices::Facts::writable`).
    pub real: bool,
}

/// When the held modifier keys were looked at, and after how many looks Ctrl
/// is held.
#[cfg(test)]
#[derive(Debug, Default)]
pub struct HeldKeys {
    pub asked: Vec<std::time::Instant>,
    pub from: Option<usize>,
}

impl SimBoard {
    /// The modifier keys Windows sees held: none, or as a test says.
    pub fn held_modifiers(&self) -> Vec<kb_winsys::held::Modifier> {
        #[cfg(test)]
        {
            let mut held = self.held.lock().unwrap();
            held.asked.push(std::time::Instant::now());
            if held.from.is_some_and(|n| held.asked.len() > n) {
                return vec![kb_winsys::held::Modifier::LeftCtrl];
            }
        }
        Vec::new()
    }

    /// Whether it is taken for a real one ([`Self::real`]).
    pub fn as_if_real(&self) -> bool {
        self.real
    }

    /// The keyboard `name` asks for (`aa769`, `aa8802`), misbehaving as
    /// `faults` says.
    pub fn new(name: &str, faults: &str) -> Result<Self, String> {
        let kind = Kind::named(name);
        let Some(board) = Board::named(name).or(kind.as_ref().map(|_| Board::Ak980)) else {
            return Err(format!(
                "{ENV}={name}: the simulator knows `aa769`, `aa8802`, `aa-mk87`, `aa-sk98`, `aa-unknown`, \
                 `aa-nameless`, `aa-he80`, `ff13-aks075`, `ff13-ak980`, `rx980`, `shinetek-ak820max`, `shinetek-ak108v2`, \
                 `shinetek-ak820`, `shinetek-other`, `sparklink-ak820v2`, `sparklink-ak980max` and \
                 `sparklink-other`"
            ));
        };
        let sim = board.sim();
        let mut radio = SimRadio { cable: true, bluetooth: None };
        let rx = (board == Board::Receiver).then(kb_core::receiver::sim::Sim::ak980);
        let ff13 = board.ff13().then(ff13::Sim::default);
        if let Some(ff13) = &ff13 {
            for fault in faults.split(',').map(str::trim).filter(|f| !f.is_empty()) {
                match fault {
                    "garbles" => ff13.state().garbles = true,
                    "unplugged" => radio.cable = false,
                    other => return Err(format!("{ENV_FAULTS}: unknown fault `{other}` for the \"04 xx\" keyboard")),
                }
            }
        } else if let Some(rx) = &rx {
            let mut s = rx.state();
            s.wait = kb_core::receiver::ATTEMPT_WAIT;
            for fault in faults.split(',').map(str::trim).filter(|f| !f.is_empty()) {
                match fault {
                    "away" => s.leave(),
                    "joins-later" => {
                        s.leave();
                        s.joins_at = Some(std::time::Instant::now() + RX_JOINS_AFTER);
                    }
                    "lossy" => s.lose_next = 1,
                    other => return Err(format!("{ENV_FAULTS}: unknown fault `{other}` for the receiver")),
                }
            }
        } else if let Some(kind) = &kind {
            for fault in faults.split(',').map(str::trim).filter(|f| !f.is_empty()) {
                match fault {
                    "silent" => kind.silence(),
                    "unplugged" => radio.cable = false,
                    other => return Err(format!("{ENV_FAULTS}: unknown fault `{other}` for this keyboard")),
                }
            }
        } else {
            let mut s = sim.state();
            for fault in faults.split(',').map(str::trim).filter(|f| !f.is_empty()) {
                match fault {
                    // A base layer of entries nobody knows.
                    "insane" => s.strange_keys(),
                    "silent" => s.faults = Faults { silent_info: true, ..s.faults.clone() },
                    "erased" => s.erased_per_key(),
                    "booting" => s.power_on(std::time::Duration::from_secs(3)),
                    "stalled" => s.faults.stalls = usize::MAX,
                    "unplugged" => radio.cable = false,
                    "odd-light" => s.faults.effect_reads = Some(254),
                    "turned" => s.info[28] = 1,
                    "high-first" => s.info[35] = 1,
                    "odd-screen" => s.info[28] = 2,
                    "color-unknown" => {
                        let e = s.effect;
                        s.set_effect_by_another_tool(e);
                    }
                    other => return Err(format!("{ENV_FAULTS}: unknown fault `{other}`")),
                }
            }
        }
        Ok(Self {
            board,
            sim,
            kind,
            rx,
            ff13,
            radio,
            other_receiver: None,
            #[cfg(test)]
            dead: Default::default(),
            #[cfg(test)]
            opened: Default::default(),
            #[cfg(test)]
            held: Default::default(),
            real: false,
        })
    }

    /// The keyboard from the environment, if it asks for one.
    pub fn from_env() -> Option<Result<Self, String>> {
        let board = Self::from_vars(std::env::var(ENV).ok(), std::env::var(ENV_FAULTS).ok())?;
        Some(board.and_then(|mut b| {
            b.radio.bluetooth = bluetooth_of(std::env::var(ENV_BT).ok().as_deref())?;
            b.other_receiver = std::env::var(ENV_RECEIVER).ok().filter(|v| !v.trim().is_empty());
            Ok(b)
        }))
    }

    pub fn set_radio(&mut self, radio: SimRadio) {
        if let Some(ff13) = &self.ff13 {
            ff13.state().gone = !radio.cable;
        }
        if !radio.cable {
            self.sim.state().faults.stalls = 0;
        }
        self.radio = radio;
    }

    /// The paired Bluetooth devices, as Windows' events would list them.
    pub fn peers(&self) -> Vec<kb_core::detect::BlePeer> {
        self.radio
            .bluetooth
            .map(|connected| kb_core::detect::BlePeer {
                name: BT_NAME.into(),
                address: BT_ADDRESS,
                address_text: "00:00:5E:00:53:01".into(),
                connected,
            })
            .into_iter()
            .collect()
    }

    /// The Bluetooth keyboard's battery, while it is connected.
    pub fn battery(&self) -> Option<u8> {
        (self.radio.bluetooth == Some(true)).then_some(BT_BATTERY)
    }

    fn from_vars(name: Option<String>, faults: Option<String>) -> Option<Result<Self, String>> {
        let name = name.filter(|v| !v.trim().is_empty())?;
        Some(Self::new(name.trim(), &faults.unwrap_or_default()))
    }

    /// The simulated keyboard (what it holds and received).
    #[cfg(test)]
    pub fn sim(&self) -> &Sim {
        &self.sim
    }

    pub fn usb(&self) -> UsbIdentity {
        self.board.usb()
    }

    /// Its collections, as the OS would list them: the keyboard's two, its
    /// media keys, FF68 and FF67, with the keyboard's name and USB ids
    /// ("AK980 PRO", `0C45:8039` at release 0x0301; "AJAZZ AK980 V2 PRO",
    /// `0C45:8802` at 0x0129).
    pub fn interfaces(&self) -> Vec<HidInterface> {
        if self.board == Board::Receiver {
            return self.receiver_interfaces();
        }
        if let Some(kind) = &self.kind {
            let own = if self.radio.cable { kind.collections() } else { Vec::new() };
            return own.into_iter().map(|(i, _)| i).chain(self.other_receiver()).collect();
        }
        let usb = self.usb();
        let (product, maker) = self.board.names();
        let [keyboard, command, display] = self.board.paths();
        // Over Bluetooth Windows lists the keyboard's collections only while
        // it is connected, with the receiver's ids (measured 2026-12-12).
        let bluetooth = [(0x0001, 0x0006, "sim:bt:keyboard"), (0x000C, 0x0001, "sim:bt:consumer")]
            .into_iter()
            .filter(|_| self.radio.bluetooth == Some(true))
            .map(|(usage_page, usage, path)| HidInterface {
                vid: 0x0C45,
                pid: 0xFEFE,
                release: 0x0138,
                usage_page,
                usage,
                interface_number: -1,
                bus: Bus::Bluetooth,
                manufacturer: None,
                product: None,
                product_stored: false,
                serial: None,
                path: path.into(),
            });
        let [commands, screen] = self.board.channels();
        let cable = if self.radio.cable {
            vec![
                (0x0001, 0x0006, keyboard),
                (0x000C, 0x0001, MEDIA),
                (0x0001, 0x0006, BITMAP),
                (commands.0, commands.1, command),
                (screen.0, screen.1, display),
            ]
        } else {
            Vec::new()
        };
        cable
            .into_iter()
            .map(|(usage_page, usage, path)| HidInterface {
                vid: 0x0C45,
                pid: usb.pid,
                release: usb.release,
                usage_page,
                usage,
                interface_number: -1,
                bus: Bus::Usb,
                manufacturer: Some(maker.into()),
                product: Some(product.into()),
                product_stored: false,
                serial: None,
                path: path.into(),
            })
            .chain(bluetooth)
            .chain(self.other_receiver())
            .collect()
    }

    /// Another keyboard's receiver, with the collections of the ones in
    /// owners' reports.
    fn other_receiver(&self) -> impl Iterator<Item = HidInterface> + '_ {
        [
            (0x0001, 0x0006, "sim:receiver:keyboard", 0),
            (0x0001, 0x0002, "sim:receiver:mouse", 1),
            (0x000C, 0x0001, "sim:receiver:consumer", 2),
            (0x0001, 0x0006, "sim:receiver:keyboard-bitmap", 2),
            (0xFF60, 0x0061, OTHER_RX_COMMAND, 3),
            (0xFF59, 0x0061, OTHER_RX_FF59, 4),
        ]
        .into_iter()
        .filter(move |_| self.other_receiver.is_some())
        .map(move |(usage_page, usage, path, interface_number)| HidInterface {
            vid: 0x05AC,
            pid: 0x024F,
            release: 0x0138,
            usage_page,
            usage,
            interface_number,
            bus: Bus::Usb,
            manufacturer: None,
            product: self.other_receiver.clone(),
            product_stored: false,
            serial: None,
            path: path.into(),
        })
    }

    /// The receiver's collections, as Windows lists them (2026-12-12): the
    /// keyboard's two, its media keys, the `FFFF` collection, `FF60`
    /// (commands) and `FF59`.
    fn receiver_interfaces(&self) -> Vec<HidInterface> {
        let (product, _) = self.board.names();
        [
            (0x0001, 0x0006, RX_KEYBOARD, 0),
            (0x000C, 0x0001, RX_MEDIA, 2),
            (0x0001, 0x0006, RX_BITMAP, 2),
            (0xFFFF, 0x0001, RX_NOTICES, 2),
            (0xFF60, 0x0061, RX_COMMAND, 3),
            (0xFF59, 0x0061, RX_FF59, 4),
        ]
        .into_iter()
        .map(|(usage_page, usage, path, interface_number)| HidInterface {
            vid: 0x0C45,
            pid: 0xFEFE,
            release: 0x0138,
            usage_page,
            usage,
            interface_number,
            bus: Bus::Usb,
            manufacturer: None,
            product: Some(product.into()),
            product_stored: false,
            serial: None,
            path: path.into(),
        })
        .collect()
    }

    /// The keyboard behind the receiver (`rx980`).
    #[cfg(test)]
    pub fn receiver(&self) -> Option<&kb_core::receiver::sim::Sim> {
        self.rx.as_ref()
    }

    pub fn receiver_port(&self, path: &str) -> Result<Box<dyn kb_core::receiver::ReceiverPort>, String> {
        match &self.rx {
            Some(rx) if path == RX_COMMAND => Ok(Box::new(rx.command())),
            _ => Err("receiver unplugged".into()),
        }
    }

    pub fn receiver_notices(&self, path: &str) -> Result<Box<dyn kb_core::receiver::ReceiverPort>, String> {
        match &self.rx {
            Some(rx) if path == RX_NOTICES => Ok(Box::new(rx.notices())),
            _ => Err("receiver unplugged".into()),
        }
    }

    pub fn report_descriptor_at(&self, path: &str) -> Result<Vec<u8>, String> {
        if self.board == Board::Receiver {
            return match path {
                RX_COMMAND => Ok(kb_core::receiver::sim::FF60.to_vec()),
                RX_KEYBOARD => Ok(hex(self.board.keyboard_descriptor())),
                RX_BITMAP => Ok(hex(RX_KEY_BITS)),
                RX_MEDIA => Ok(hex(RX_MEDIA_KEYS)),
                _ => Err("no descriptor".into()),
            };
        }
        if let Some(kind) = &self.kind {
            let own = kind.collections().into_iter().find(|(i, _)| i.path == path);
            return own.map(|(_, d)| d).ok_or_else(|| "no descriptor".into());
        }
        // The Bluetooth keyboard's have none: only their ranges were
        // measured, never their bytes.
        let [keyboard, command, display] = self.board.paths();
        match path {
            p if p == keyboard => Ok(hex(self.board.keyboard_descriptor())),
            MEDIA => Ok(hex(MEDIA_KEYS)),
            BITMAP => Ok(hex(KEY_BITS)),
            p if p == command => Ok(self.board.command_descriptor()),
            p if p == display => Ok(self.board.display_descriptor()),
            OTHER_RX_COMMAND => Ok(kb_core::receiver::sim::FF60.to_vec()),
            OTHER_RX_FF59 => Ok(hex(FF59)),
            _ => Err("no descriptor".into()),
        }
    }

    /// The keyboard of a family nobody here has one of, if it is one.
    #[cfg(test)]
    pub fn kind(&self) -> Option<&Kind> {
        self.kind.as_ref()
    }

    /// The same simulated keyboard, plugged in again.
    #[cfg(test)]
    pub fn again(&self) -> Self {
        let mut board = Self::new("aa769", "").expect("a board");
        board.kind = self.kind.clone();
        board
    }

    /// The Shinetek keyboard whose command collection is at `path`.
    pub fn shinetek(&self, path: &str) -> Result<&kb_core::shinetek::sim::Sim, String> {
        match self.kind.as_ref().filter(|_| self.radio.cable) {
            Some(Kind::Shinetek(sim))
                if sim.interfaces().iter().any(|(i, _)| i.path == path && command_board(i).is_ok()) =>
            {
                #[cfg(test)]
                self.opened.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Ok(sim)
            }
            _ => Err("keyboard disconnected".into()),
        }
    }

    /// What it says about itself (kinds.rs), asked over the collection at
    /// `path`; `None` when that is not its command channel.
    pub fn ask_kind(&self, path: &str) -> Option<String> {
        let kind = self.kind.as_ref().filter(|_| self.radio.cable)?;
        let (iface, _) = kind.collections().into_iter().find(|(i, _)| i.path == path)?;
        match kind {
            Kind::Shinetek(sim) => {
                let board = command_board(&iface).ok()?;
                (board.dialect() == kb_core::shinetek::Dialect::Ff02).then(|| crate::kinds::ask_shinetek(sim.open()))
            }
            Kind::Spark(sim, usb) => {
                let fits = kb_core::spark::could_be(&iface, &usb.interfaces());
                let limit = crate::kinds::SPARK_ASKING;
                fits.then(|| crate::kinds::ask_spark(sim.open_to_ask(limit)).ok()).flatten()
            }
        }
    }

    /// The keyboard of the "04 xx" family.
    #[cfg(test)]
    pub fn ff13(&self) -> Option<&ff13::Sim> {
        self.ff13.as_ref()
    }

    pub fn ff13_port(&self, path: &str) -> Result<Ff13Port, String> {
        match &self.ff13 {
            Some(sim) if path == FF13_COMMAND && self.radio.cable => Ok(Ff13Port::new(sim.command())),
            _ => Err("keyboard disconnected".into()),
        }
    }

    pub fn command_port(&self, path: &str) -> Result<AaPort, String> {
        if self.board == Board::Receiver || self.board.ff13() || self.kind.is_some() {
            return Err("keyboard disconnected".into());
        }
        let [_, command, _] = self.board.paths();
        #[cfg(test)]
        {
            use std::sync::atomic::Ordering;
            self.opened.fetch_add(1, Ordering::SeqCst);
            if path == command && self.dead.load(Ordering::SeqCst) {
                return Ok(AaPort::new(crate::aa::tests::Dying { port: self.sim.command(), left: 0 }));
            }
        }
        match path {
            p if p == command && self.radio.cable => Ok(AaPort::new(self.sim.command())),
            _ => Err("keyboard disconnected".into()),
        }
    }

    /// The simulated SparkLink keyboard whose command channel is at `path`.
    pub fn spark(&self, path: &str) -> Result<(&kb_core::spark::sim::Sim, UsbIdentity), String> {
        let Some(Kind::Spark(sim, usb)) = &self.kind else { return Err("keyboard disconnected".into()) };
        let all = usb.interfaces();
        let iface = all.iter().find(|i| i.path == path && kb_core::spark::could_be(i, &all));
        let i = iface.filter(|_| self.radio.cable).ok_or("keyboard disconnected")?;
        #[cfg(test)]
        self.opened.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok((sim, UsbIdentity { vid: i.vid, pid: i.pid, release: i.release }))
    }

    pub fn display_port(&self, path: &str) -> Result<AaPort, String> {
        if self.board == Board::Receiver || self.board.ff13() || self.kind.is_some() {
            return Err("keyboard disconnected".into());
        }
        let [_, _, display] = self.board.paths();
        match path {
            p if p == display && self.radio.cable => Ok(AaPort::new(self.sim.display())),
            _ => Err("keyboard disconnected".into()),
        }
    }
}

/// `KEYMOTION_SIM_BT`: nothing paired, `connected` or `away`.
fn bluetooth_of(value: Option<&str>) -> Result<Option<bool>, String> {
    match value.map(str::trim).filter(|v| !v.is_empty()) {
        None => Ok(None),
        Some("connected") => Ok(Some(true)),
        Some("away") => Ok(Some(false)),
        Some(other) => Err(format!("{ENV_BT}={other}: `connected` or `away`")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_debugging_port_keeps_tauris_own_arguments() {
        let args = args_with_port(Some(" 9333 ")).unwrap();
        assert!(args.starts_with("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection "));
        assert!(args.ends_with(" --remote-debugging-port=9333"));
        assert_eq!(args_with_port(None), None);
        assert_eq!(args_with_port(Some("nope")), None);
        assert_eq!(args_with_port(Some("70000")), None);
    }

    #[test]
    fn the_simulated_keyboard_is_the_ak980_pro_on_firmware_769() {
        let board = SimBoard::new("aa769", "").unwrap();
        let found = kb_core::classify(&board.interfaces(), &[], |i| board.report_descriptor_at(&i.path).ok());
        assert!(found.unknown.is_empty());
        assert_eq!(found.keyboards.len(), 1);
        let k = &found.keyboards[0];
        assert_eq!(k.protocol(), kb_devices::Protocol::AjazzAa);
        assert_eq!((k.mode.pid, k.firmware), (0x8039, Some(0x0301)));
        assert_eq!(k.record_id(), "ajazz-ak980-pro.aa");
        assert_eq!(k.command.as_ref().map(|c| c.path.as_str()), Some(COMMAND));
        assert_eq!(k.display.as_ref().map(|c| c.path.as_str()), Some(DISPLAY));
        assert!(board.command_port(DISPLAY).is_err() && board.display_port(COMMAND).is_err());
    }

    #[test]
    fn aa8802_is_the_ak980_v2_pro_of_issue_221() {
        let board = SimBoard::new("aa8802", "").unwrap();
        let found = kb_core::classify(&board.interfaces(), &[], |i| board.report_descriptor_at(&i.path).ok());
        assert!(found.unknown.is_empty());
        assert_eq!(found.keyboards.len(), 1);
        let k = &found.keyboards[0];
        assert_eq!((k.model.id.as_str(), k.protocol()), ("ajazz-ak980-v2-pro", kb_devices::Protocol::AjazzAa));
        assert_eq!((k.mode.pid, k.firmware), (0x8802, Some(0x0129)));
        assert_eq!(k.product.as_deref(), Some("AJAZZ AK980 V2 PRO"));
        assert_eq!(k.record_id(), "ajazz-ak980-v2-pro.aa");
        assert_eq!(k.command.as_ref().map(|c| c.path.as_str()), Some(V2_PRO_COMMAND));
        assert_eq!(k.display.as_ref().map(|c| c.path.as_str()), Some(V2_PRO_DISPLAY));
        assert_eq!(board.usb(), Sim::v2_pro_usb());
        // Its screen collection is #221's, not 769's; both have the "AA" layout.
        let ff67 = board.report_descriptor_at(V2_PRO_DISPLAY).unwrap();
        assert_ne!(ff67, hex(FF67));
        assert!(kb_core::shape::is_aa_display_shape(&ff67));
        // The other board's channels are not this one's.
        for path in [COMMAND, DISPLAY, KEYBOARD] {
            assert!(board.command_port(path).is_err() && board.display_port(path).is_err(), "{path}");
            assert!(board.report_descriptor_at(path).is_err(), "{path}");
        }
        assert!(board.command_port(V2_PRO_COMMAND).is_ok() && board.display_port(V2_PRO_DISPLAY).is_ok());
        // Its device information says the same.
        let info = board.sim().state().info_read();
        let i = kb_core::aa::DeviceInfo::parse(&info).unwrap();
        assert_eq!((i.pid, i.version, i.product), (0x8802, 0x0129, 14));
    }

    #[test]
    fn rx980_is_the_ak980_pro_behind_its_receiver() {
        let board = SimBoard::new("rx980", "").unwrap();
        let found = kb_core::classify(&board.interfaces(), &[], |i| board.report_descriptor_at(&i.path).ok());
        assert!(found.unknown.is_empty(), "{:?}", found.unknown);
        assert_eq!(found.keyboards.len(), 1);
        let k = &found.keyboards[0];
        assert_eq!((k.model.id.as_str(), k.connection), ("ajazz-ak980-pro", kb_devices::ConnectionKind::Dongle));
        assert_eq!(k.command.as_ref().map(|c| c.path.as_str()), Some(RX_COMMAND));
        assert!(kb_core::receiver::is_command_shape(&board.report_descriptor_at(RX_COMMAND).unwrap()));
        assert!(board.receiver_port(RX_COMMAND).is_ok() && board.receiver_notices(RX_NOTICES).is_ok());
        assert!(board.receiver_port(RX_NOTICES).is_err() && board.receiver_notices(RX_COMMAND).is_err());
        assert!(board.command_port(RX_COMMAND).is_err(), "no \"AA\" channel");
        assert!(SimBoard::new("aa769", "").unwrap().receiver_port(RX_COMMAND).is_err());
        // Faults of its own, none of the "AA" boards'.
        assert!(!SimBoard::new("rx980", "away").unwrap().receiver().unwrap().state().joined);
        let later = SimBoard::new("rx980", "joins-later").unwrap();
        assert!(later.receiver().unwrap().state().joins_at.is_some());
        assert_eq!(SimBoard::new("rx980", "lossy").unwrap().receiver().unwrap().state().lose_next, 1);
        assert!(SimBoard::new("rx980", "erased").is_err());
        assert!(SimBoard::new("aa769", "away").is_err());
    }

    #[test]
    fn aa_mk87_is_known_from_its_makers_driver() {
        let board = SimBoard::new("aa-mk87", "").unwrap();
        let found = kb_core::classify(&board.interfaces(), &[], |i| board.report_descriptor_at(&i.path).ok());
        assert_eq!((found.keyboards.len(), found.unknown.len()), (1, 0));
        let m = found.keyboards[0].model;
        assert!(m.id.starts_with("board-"), "{}", m.id);
        assert_eq!((m.name.as_str(), m.key_count, m.tested()), ("AJAZZ MK87", 87, false));
    }

    #[test]
    fn aa_he80_is_the_keyboard_of_issue_374() {
        let board = SimBoard::new("aa-he80", "").unwrap();
        let found = kb_core::classify(&board.interfaces(), &[], |i| board.report_descriptor_at(&i.path).ok());
        assert_eq!((found.keyboards.len(), found.unknown.len()), (1, 0));
        let k = &found.keyboards[0];
        assert_eq!((k.model.id.as_str(), k.model.magnetic), ("board-epomaker-he80-aa", true));
        assert_eq!((k.mode.pid, k.firmware), (0x8092, Some(0x0116)));
        assert_eq!(k.command.as_ref().map(|c| c.path.as_str()), Some(HE80_COMMAND));
        // Its FF67 has another shape than the family's screens: not used.
        assert!(!kb_core::shape::is_aa_display_shape(&board.report_descriptor_at(HE80_DISPLAY).unwrap()));
    }

    #[test]
    fn ff13_aks075_is_of_the_other_family() {
        let mut board = SimBoard::new("ff13-aks075", "").unwrap();
        let found = kb_core::classify(&board.interfaces(), &[], |i| board.report_descriptor_at(&i.path).ok());
        assert_eq!((found.keyboards.len(), found.unknown.len()), (1, 0));
        let k = &found.keyboards[0];
        assert_eq!((k.model.id.as_str(), k.protocol()), ("board-aks075", kb_devices::Protocol::SonixFf13));
        assert_eq!((k.mode.pid, k.firmware, k.model.tested()), (0x8009, Some(0x0110), false));
        assert_eq!(k.command.as_ref().map(|c| c.path.as_str()), Some(FF13_COMMAND));
        assert!(board.ff13_port(FF13_COMMAND).is_ok() && board.ff13_port(FF13_DISPLAY).is_err());
        assert!(board.command_port(FF13_COMMAND).is_err(), "no \"AA\" channel");
        assert!(SimBoard::new("aa769", "").unwrap().ff13_port(COMMAND).is_err());
        board.set_radio(SimRadio { cable: false, bluetooth: None });
        assert!(board.interfaces().is_empty() && board.ff13_port(FF13_COMMAND).is_err());
        assert!(board.ff13().unwrap().state().gone);
        assert!(SimBoard::new("ff13-aks075", "erased").is_err() && SimBoard::new("ff13-aks075", "garbles").is_ok());
        // The one this project tried, on the same channels.
        let board = SimBoard::new("ff13-ak980", "").unwrap();
        let found = kb_core::classify(&board.interfaces(), &[], |i| board.report_descriptor_at(&i.path).ok());
        let k = &found.keyboards[0];
        assert_eq!((k.model.id.as_str(), k.protocol()), ("ajazz-ak980-pro", kb_devices::Protocol::SonixFf13));
        assert!(k.model.tested() && k.mode.firmware_verified(k.firmware.unwrap()));
    }

    #[test]
    fn aa_unknown_is_a_keyboard_keymotion_does_not_know() {
        let board = SimBoard::new("aa-unknown", "").unwrap();
        let found = kb_core::classify(&board.interfaces(), &[], |i| board.report_descriptor_at(&i.path).ok());
        assert!(found.keyboards.is_empty(), "on no list");
        assert_eq!(found.unknown.len(), 1);
        let k = &found.unknown[0];
        assert_eq!((k.key().as_str(), k.name()), ("0C45:8047:usb", Some("AJAZZ TEST BOARD")));
        // Its identity, read the one way the app reads it.
        let mut port = board.command_port(MK87_COMMAND).unwrap();
        let i = kb_core::aa::read_identity(&mut port).unwrap();
        assert_eq!((i.pid, i.version, i.manufacturer, i.product), (0x8047, 0x0119, 1, 18));
        assert_eq!(board.sim().state().packets.len(), 1, "nothing else was sent");
    }

    #[test]
    fn keyboards_of_the_new_families_are_recognised_and_not_driven() {
        use kb_devices::Protocol;
        for (name, key, speaks, product) in [
            ("shinetek-other", "1A2C:A036:usb", Protocol::ShinetekFf02, "K87 Max"),
            ("sparklink-other", "1CA6:5405:usb", Protocol::SparkLink, "AJAZZ TEST BOARD"),
        ] {
            let board = SimBoard::new(name, "").unwrap();
            let found = kb_core::classify(&board.interfaces(), &[], |i| board.report_descriptor_at(&i.path).ok());
            assert!(found.keyboards.is_empty(), "{name}");
            let [k] = &found.unknown[..] else { panic!("{name}: {:?}", found.unknown) };
            assert_eq!((k.key().as_str(), k.speaks, k.name()), (key, Some(speaks), Some(product)));
            // Only its command channel leads to it, and no driver's does.
            for (path, &(page, usage, _)) in k.paths.iter().zip(&k.collections) {
                let asked = board.ask_kind(path).is_some();
                let command = kb_core::shape::command_usage(page, usage) == Some(speaks);
                assert_eq!(asked, command && speaks.facts().reports_itself, "{name} {page:04X}");
                assert!(board.command_port(path).is_err() && board.display_port(path).is_err());
            }
            assert!(SimBoard::new(name, "silent,unplugged").unwrap().interfaces().is_empty());
            assert!(SimBoard::new(name, "insane").is_err());
        }
    }

    /// How far each board's key and media key codes go, as its owner's
    /// report says.
    #[test]
    fn the_boards_say_how_far_their_codes_go() {
        for (name, key) in [
            ("aa769", 0x65),
            ("aa-mk87", 0x65),
            ("aa-sk98", 0x65),
            ("aa8802", 0xFF),
            ("aa-he80", 0xFF),
            ("rx980", 0xFF),
            ("ff13-aks075", 0x65),
            ("ff13-ak980", 0x65),
        ] {
            let board = SimBoard::new(name, "").unwrap();
            let read = |i: &HidInterface| board.report_descriptor_at(&i.path).ok();
            let found = kb_core::classify(&board.interfaces(), &[], read);
            assert_eq!(found.keyboards.len(), 1, "{name}");
            let reach = found.keyboards[0].reach(read);
            assert_eq!(reach, kb_core::Reach { key: Some(key), media: Some(0x33C) }, "{name}");
        }
    }

    #[test]
    fn the_environment_names_the_keyboard() {
        assert!(SimBoard::from_vars(None, Some("insane".into())).is_none(), "no simulator asked for");
        assert!(SimBoard::from_vars(Some(" ".into()), None).is_none());
        let b = SimBoard::from_vars(Some("aa769".into()), Some("erased".into())).unwrap().unwrap();
        assert!(b.sim().state().per_key.iter().all(|&x| x == 0xFF));
        assert!(SimBoard::from_vars(Some("aa769".into()), Some("nope".into())).unwrap().is_err());
        let b = SimBoard::from_vars(Some(" aa8802 ".into()), Some("erased".into())).unwrap().unwrap();
        assert_eq!(b.usb().pid, 0x8802);
        assert!(b.sim().state().per_key.iter().all(|&x| x == 0xFF));
        // The real variables: not set where tests run.
        if std::env::var(ENV).is_err() {
            assert!(SimBoard::from_env().is_none());
        }
        // Not the installed app's identifier: its own folders and lock.
        assert_ne!(IDENTIFIER, "dev.keymotion");
        assert!(IDENTIFIER.starts_with("dev.keymotion."));
    }

    /// The Bluetooth side: the collections only while connected, the paired
    /// entry either way, and the cable out with `unplugged`.
    #[test]
    fn bluetooth_and_the_cable() {
        let mut b = SimBoard::new("aa769", "unplugged").unwrap();
        assert!(b.interfaces().is_empty() && b.peers().is_empty());
        assert!(b.command_port(COMMAND).is_err(), "nothing on a cable that is out");
        b.set_radio(SimRadio { cable: false, bluetooth: Some(true) });
        let found = kb_core::classify(&b.interfaces(), &b.peers(), |i| b.report_descriptor_at(&i.path).ok());
        assert_eq!(found.keyboards.len(), 1);
        let k = &found.keyboards[0];
        assert_eq!((k.model.id.as_str(), k.connection), ("ajazz-ak980-pro", kb_devices::ConnectionKind::Bluetooth));
        assert_eq!(k.standard_collections, 2);
        assert_eq!(b.battery(), Some(BT_BATTERY));
        b.set_radio(SimRadio { cable: true, bluetooth: Some(false) });
        let found = kb_core::classify(&b.interfaces(), &b.peers(), |i| b.report_descriptor_at(&i.path).ok());
        let kinds: Vec<_> = found.keyboards.iter().map(|k| k.connection).collect();
        assert_eq!(kinds, [kb_devices::ConnectionKind::Usb, kb_devices::ConnectionKind::Bluetooth]);
        assert_eq!(found.keyboards[1].standard_collections, 0, "away: no collections");
        assert_eq!(b.battery(), None);
        assert_eq!(bluetooth_of(Some("away")), Ok(Some(false)));
        assert_eq!(bluetooth_of(None), Ok(None));
        assert!(bluetooth_of(Some("on")).is_err());
    }

    /// Another keyboard's receiver alone, and the keyboard on the cable
    /// after it.
    #[test]
    fn a_receiver_and_then_the_cable() {
        let mut b = SimBoard::new("aa-mk87", "unplugged").unwrap();
        b.other_receiver = Some("2.4G Dongle".into());
        let see = |b: &SimBoard| kb_core::classify(&b.interfaces(), &[], |i| b.report_descriptor_at(&i.path).ok());
        let found = see(&b);
        assert!(found.keyboards.is_empty(), "nothing is driven over it");
        assert_eq!(found.unknown.len(), 1);
        assert!(found.unknown[0].receiver);
        assert_eq!((found.unknown[0].key().as_str(), found.unknown[0].name()), ("05AC:024F:usb", Some("2.4G Dongle")));
        assert!(b.command_port(OTHER_RX_COMMAND).is_err() && b.receiver_port(OTHER_RX_COMMAND).is_err());
        b.set_radio(SimRadio { cable: true, bluetooth: None });
        let found = see(&b);
        assert_eq!(found.keyboards.iter().map(|k| k.model.name.as_str()).collect::<Vec<_>>(), ["AJAZZ MK87"]);
        assert_eq!(found.unknown.iter().map(|k| k.receiver).collect::<Vec<_>>(), [true], "it can stay plugged in");
    }

    #[test]
    fn faults_are_named() {
        for board in ["aa769", "aa8802"] {
            assert!(SimBoard::new(board, "insane, erased,silent,color-unknown, booting, unplugged").is_ok());
            assert!(SimBoard::new(board, "loud").is_err());
            assert!(SimBoard::new(board, "update-pending").is_err(), "no such field on 769");
            let b = SimBoard::new(board, "booting").unwrap();
            assert!(b.sim().state().booting_until.is_some());
        }
        assert!(SimBoard::new("ff13", "").is_err(), "only the \"AA\" boards");
        assert!(SimBoard::new("aa8803", "").is_err(), "no such board");
    }
}
