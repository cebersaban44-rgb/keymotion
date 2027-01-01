//! A simulated keyboard of the "04 xx" family on the cable, for tests and
//! for the app's simulator (`KEYMOTION_SIM=ff13-aks075`). It answers on the
//! command collection the way the AK980 PRO (firmware 1.06) was measured to
//! (docs site: developers/protocol): a header is echoed with status 01, a
//! data packet as it is, and `04 02` with the byte sum of the data since the
//! header. What a session wrote is kept when its `04 02` comes. Its settings
//! page (`04 17`) can only be looked at here: like the real one, it has no
//! command that reads it back.
//!
//! After a live frame it stays in its real-time state for a while
//! ([`LIVE_LASTS`]) and takes no keys and macros then: every packet is echoed
//! as always, and the sum at the end is 0. Measured with macros on
//! 2026-12-13; an owner's report (121) shows the same sum for keys.

use super::{DriverError, FeaturePort, Result};
use kb_protocol::sonix::{Op, PAYLOAD, REPORT_LEN};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The command collection's report descriptor (FF13).
pub const FF13: &[u8] = &[
    0x06, 0x13, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x09, 0x02, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x40, 0x81,
    0x02, 0x09, 0x03, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x40, 0x91, 0x02, 0x0A, 0x00, 0xFF, 0x15, 0x00,
    0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x40, 0xB1, 0x02, 0xC0,
];
/// The screen collection's (FF68, 4096-byte pages).
pub const FF68: &[u8] = &[
    0x06, 0x68, 0xFF, 0x09, 0x61, 0xA1, 0x01, 0x09, 0x62, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x40, 0x81,
    0x02, 0x09, 0x63, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x96, 0x00, 0x10, 0x91, 0x02, 0xC0,
];

/// How long the real-time state lasts after the last command in it (measured:
/// no macro at 3 s, half of one at 4.5 s, all of it at 6 s).
pub const LIVE_LASTS: Duration = Duration::from_millis(5500);
/// What it takes nothing of in that state. Of the settings page nobody has
/// measured it; here it is as with the others.
const NOT_WHILE_LIVE: [Op; 4] = [Op::KeymapBase, Op::KeymapFn, Op::MacroData, Op::Settings];
/// The sessions that store something.
const STORES: [Op; 6] = [Op::Lighting, Op::PerKeyColors, Op::KeymapBase, Op::KeymapFn, Op::MacroData, Op::Settings];

/// What the keyboard holds and got.
#[derive(Debug, Default)]
pub struct SimState {
    /// The settings page it holds, once one was written.
    pub settings: Option<[u8; PAYLOAD]>,
    /// Every settings page written, in order.
    pub settings_written: Vec<[u8; PAYLOAD]>,
    /// The opcode of every header it got, in order.
    pub ops: Vec<u8>,
    /// From now on it says it got other bytes than were sent, and keeps
    /// nothing.
    pub garbles: bool,
    /// From now on it opens no session: `04 18` is refused.
    pub busy: bool,
    /// From now on its `04 02` echo carries no sum (status 00).
    pub sumless: bool,
    /// So many reads of the next `04 02` echoes say status 00, without the
    /// sum, before it is there.
    pub late_sum: usize,
    /// The cable is out: every operation on an open channel fails.
    pub gone: bool,
    /// It is in its real-time state until then.
    pub live_until: Option<Instant>,
    /// So many of the next saves get nothing stored, live light or not.
    pub deaf: usize,
    /// What was stored, in order: the opcode and the data.
    pub stored: Vec<(u8, Vec<u8>)>,
    /// The session's data so far, its opcode and how many packets are due.
    data: Vec<u8>,
    op: u8,
    due: usize,
    /// Reports to read before the latest echo again.
    queue: VecDeque<Vec<u8>>,
    last: Vec<u8>,
}

/// A handle on the simulated keyboard.
#[derive(Debug, Clone, Default)]
pub struct Sim(Arc<Mutex<SimState>>);

impl Sim {
    pub fn state(&self) -> MutexGuard<'_, SimState> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Its command collection.
    pub fn command(&self) -> SimPort {
        SimPort(self.clone())
    }
}

/// The command collection, opened.
#[derive(Debug)]
pub struct SimPort(Sim);

fn unplugged() -> DriverError {
    DriverError::Transport(kb_transport::TransportError::Timeout(1000))
}

impl FeaturePort for SimPort {
    fn set_feature(&mut self, report: &[u8; REPORT_LEN]) -> Result<()> {
        let mut s = self.0.state();
        if s.gone {
            return Err(unplugged());
        }
        let packet = &report[1..];
        if s.due > 0 {
            s.due -= 1;
            s.data.extend_from_slice(packet);
            s.last = report.to_vec();
            return Ok(());
        }
        if packet[0] != 0x04 {
            return Ok(());
        }
        let op = packet[1];
        s.ops.push(op);
        let now = Instant::now();
        let live = s.live_until.is_some_and(|until| now < until);
        if live || op == Op::Realtime as u8 {
            s.live_until = Some(now + LIVE_LASTS);
        }
        let mut echo = report.to_vec();
        echo[4] = if s.busy { 0xFF } else { 0x01 };
        if op == Op::Commit as u8 {
            let of = |ops: &[Op]| ops.iter().any(|&o| o as u8 == s.op);
            let stores = of(&STORES);
            let nothing = (live && of(&NOT_WHILE_LIVE)) || (stores && s.deaf > 0);
            if nothing {
                s.deaf = s.deaf.saturating_sub(1);
                s.data.clear();
            }
            let sum = s.data.iter().fold(0u16, |sum, &b| sum.wrapping_add(u16::from(b)));
            let sum = if s.garbles { sum ^ 1 } else { sum };
            if stores && !nothing && !s.garbles {
                let stored = (s.op, s.data.clone());
                s.stored.push(stored);
            }
            echo[5..7].copy_from_slice(&sum.to_le_bytes());
            if s.sumless {
                echo[4..7].fill(0);
            }
            let page: Option<[u8; PAYLOAD]> = s.data.as_slice().try_into().ok();
            if let Some(page) = page.filter(|_| s.op == Op::Settings as u8 && !s.garbles) {
                s.settings = Some(page);
                s.settings_written.push(page);
            }
            s.data.clear();
            s.op = 0;
        } else {
            s.data.clear();
            if s.busy {
                s.last = echo;
                return Ok(());
            }
            s.op = op;
            let count = usize::from(packet[8]) | usize::from(packet[9]) << 8;
            if op == Op::ReadColors as u8 {
                // The keys are dark: its echo, then the empty table.
                s.queue.push_back(echo.clone());
                s.queue.extend(std::iter::repeat_n(vec![0u8; REPORT_LEN], count));
            } else {
                s.due = count;
            }
        }
        s.last = echo;
        Ok(())
    }

    fn get_feature(&mut self) -> Result<Vec<u8>> {
        let mut s = self.0.state();
        if s.gone {
            return Err(unplugged());
        }
        if let Some(r) = s.queue.pop_front() {
            return Ok(r);
        }
        let mut last = if s.last.is_empty() { vec![0; REPORT_LEN] } else { s.last.clone() };
        if s.late_sum > 0 && last[1..3] == [0x04, Op::Commit as u8] {
            s.late_sum -= 1;
            last[4..7].fill(0);
        }
        Ok(last)
    }
}

#[cfg(test)]
mod tests {
    use super::super::SonixFf13;
    use super::*;
    use kb_protocol::sonix::settings::{KeyboardSettings, Sleep};
    use kb_protocol::sonix::ClockTime;

    #[test]
    fn it_has_the_familys_channels() {
        assert!(crate::shape::fits(kb_devices::Protocol::SonixFf13, kb_devices::InterfaceRole::Command, FF13));
        assert!(crate::shape::fits(kb_devices::Protocol::SonixFf13, kb_devices::InterfaceRole::Display, FF68));
    }

    #[test]
    fn it_keeps_the_settings_page_it_was_sent() {
        let sim = Sim::default();
        let mut d = SonixFf13::new(sim.command());
        let s = KeyboardSettings { sleep: Sleep::OneMinute, response_level: 3, ..KeyboardSettings::driver_default() };
        d.write_settings(&s, || ()).unwrap();
        assert_eq!(sim.state().settings.map(|p| (p[1], p[5], p[6], p[8])), Some((1, 0, 1, 3)));
        assert_eq!(sim.state().ops, [0x18, 0x17, 0x02]);
        // The clock and the colours of the keys go another way.
        let t = ClockTime { year: 2026, month: 12, day: 31, hour: 5, minute: 9, second: 0, weekday: 4 };
        d.set_clock(&t).unwrap();
        assert!(d.read_colors().unwrap().iter().all(|(_, c)| *c == [0, 0, 0]));
        assert_eq!(sim.state().settings_written.len(), 1);
    }

    #[test]
    fn it_takes_no_keys_and_macros_for_some_seconds_after_a_live_frame() {
        use kb_protocol::sonix::keymap::{KeyAction, Layer};
        use kb_protocol::sonix::macros::{MacroStep, StepKind};
        let sim = Sim::default();
        let mut d = SonixFf13::new(sim.command());
        let key = [(1, KeyAction::key(0x04))];
        let slots = [vec![MacroStep::new(StepKind::KeyDown, 4, 10), MacroStep::new(StepKind::KeyUp, 4, 10)]];
        d.realtime_frame([(1, [255, 0, 0])]).unwrap();
        for layer in [Layer::Base, Layer::Fn] {
            let e = d.apply_keymap(layer, key).unwrap_err();
            assert!(matches!(e, DriverError::Checksum { got: 0, .. }), "{e:?}");
        }
        assert!(matches!(d.write_macros(&slots), Err(DriverError::Checksum { got: 0, .. })));
        assert!(sim.state().stored.is_empty());
        // Any command starts the time anew, a question too.
        sim.state().live_until = Some(Instant::now() + Duration::from_millis(500));
        d.read_colors().unwrap();
        assert!(sim.state().live_until.unwrap() > Instant::now() + LIVE_LASTS / 2);
        // Left alone for long enough it takes them.
        sim.state().live_until = Some(Instant::now());
        d.apply_keymap(Layer::Base, key).unwrap();
        d.write_macros(&slots).unwrap();
        assert_eq!(sim.state().stored.iter().map(|(op, _)| *op).collect::<Vec<_>>(), [0x11, 0x15]);
    }

    #[test]
    fn a_page_that_arrived_wrong_is_not_kept() {
        let sim = Sim::default();
        sim.state().garbles = true;
        let mut d = SonixFf13::new(sim.command());
        let e = d.write_settings(&KeyboardSettings::driver_default(), || ()).unwrap_err();
        assert!(matches!(e, DriverError::Checksum { .. }), "{e:?}");
        assert_eq!(sim.state().settings, None);
        // Nor is one it says nothing about a success.
        sim.state().garbles = false;
        sim.state().sumless = true;
        let (mut went, page) = (false, KeyboardSettings::driver_default());
        let e = d.write_settings(&page, || went = true).unwrap_err();
        assert!(matches!(e, DriverError::NoEcho(0x02)) && went, "{e:?}");
        // One that says it a moment later is.
        sim.state().sumless = false;
        sim.state().late_sum = 5;
        d.write_settings(&page, || ()).unwrap();
        assert_eq!(sim.state().late_sum, 0);
        sim.state().late_sum = 3;
        sim.state().garbles = true;
        let e = d.write_settings(&page, || ()).unwrap_err();
        assert!(matches!(e, DriverError::Checksum { .. }), "a wrong sum that comes late is wrong: {e:?}");
        sim.state().garbles = false;
        // No session: the page never goes.
        sim.state().sumless = false;
        sim.state().busy = true;
        let (mut went, written) = (false, sim.state().settings_written.len());
        let e = d.write_settings(&page, || went = true).unwrap_err();
        assert!(matches!(e, DriverError::Busy) && !went, "{e:?}");
        assert_eq!(sim.state().settings_written.len(), written);
        sim.state().gone = true;
        assert!(matches!(d.write_settings(&KeyboardSettings::driver_default(), || ()), Err(DriverError::Transport(_))));
    }
}
