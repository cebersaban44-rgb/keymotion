//! A simulated AK980 PRO behind its 2.4 GHz receiver, for tests and for the
//! app's simulator (`KEYMOTION_SIM=rx980`). It answers the way the real one
//! did on 2026-12-12: the info reply with `0C45:8009` and firmware 1.06, the
//! battery level, an echo for each write, nothing while the keyboard is off
//! the radio, and `05 A6 FF 01` on the `FFFF` collection when it joins.
//! Every frame it gets must pass the guard: a refused one is an error, as
//! on the real channel, which never sees it.

use super::{ReceiverPort, Result};
use kb_protocol::receiver::{self as rx, Command, Identity};
use kb_protocol::sonix::{ClockTime, EffectSettings};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The receiver's command collection (`FF60`, 32-byte reports), as
/// measured.
pub const FF60: &[u8] = &[
    0x06, 0x60, 0xFF, 0x09, 0x61, 0xA1, 0x01, 0x09, 0x62, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x20, 0x81,
    0x02, 0x09, 0x63, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x20, 0x91, 0x02, 0xC0,
];

/// What the simulated keyboard holds and got.
#[derive(Debug)]
pub struct SimState {
    /// The keyboard is on the radio and answers.
    pub joined: bool,
    /// It joins the radio at this moment (and sends the notice then).
    pub joins_at: Option<Instant>,
    pub battery: u8,
    pub identity: Identity,
    /// Requests to lose from now on, as the real first request after a
    /// pause sometimes is.
    pub lose_next: u32,
    /// The receiver takes nothing: every write fails as on a real one
    /// Windows still holds the write of.
    pub takes_nothing: bool,
    /// Every frame written, in order.
    pub sent: Vec<Vec<u8>>,
    /// Replies waiting to be read on the command collection.
    pub replies: VecDeque<Vec<u8>>,
    /// Reports waiting on the `FFFF` collection.
    pub notices: VecDeque<Vec<u8>>,
    pub clock: Option<ClockTime>,
    pub effect: Option<EffectSettings>,
    /// How long an attempt waits for a reply ([`super::ATTEMPT_WAIT`] in
    /// the app's simulator; short in tests).
    pub wait: Duration,
}

impl SimState {
    /// The keyboard joins the radio now: it answers, and the notice goes
    /// out.
    pub fn join(&mut self) {
        self.joined = true;
        self.joins_at = None;
        self.notices.push_back(vec![0x05, 0xA6, 0xFF, 0x01]);
    }

    /// The keyboard leaves the radio (switched off, another mode): no
    /// notice, it just stops answering.
    pub fn leave(&mut self) {
        self.joined = false;
    }

    fn tick(&mut self) {
        if self.joins_at.is_some_and(|at| Instant::now() >= at) {
            self.join();
        }
    }

    fn take(&mut self, wire: &[u8]) -> Result<()> {
        rx::guard(wire)?;
        self.tick();
        if self.takes_nothing {
            return Err(kb_transport::hid::stalled_write().into());
        }
        self.sent.push(wire.to_vec());
        if self.lose_next > 0 {
            self.lose_next -= 1;
            return Ok(());
        }
        if !self.joined {
            return Ok(());
        }
        let mut r = [0u8; rx::REPORT_LEN];
        r[..2].copy_from_slice(&wire[1..3]);
        let command = Command::ALL.into_iter().find(|c| c.code() == [wire[1], wire[2]]).expect("guarded");
        match command {
            Command::Info => {
                // `02 00 00 40 30 00 00 VID PID FW FF FF`, as measured.
                r[3..5].copy_from_slice(&[0x40, 0x30]);
                r[7..9].copy_from_slice(&self.identity.vid.to_le_bytes());
                r[9..11].copy_from_slice(&self.identity.pid.to_le_bytes());
                r[11..13].copy_from_slice(&self.identity.firmware.to_le_bytes());
                r[13..15].copy_from_slice(&[0xFF, 0xFF]);
            }
            Command::Battery => r[3] = self.battery,
            Command::Clock => {
                self.clock = Some(ClockTime {
                    year: 2000 + u16::from(wire[7]),
                    month: wire[8],
                    day: wire[9],
                    hour: wire[10],
                    minute: wire[11],
                    second: wire[12],
                    weekday: wire[14],
                });
            }
            Command::Effect => {
                self.effect = Some(EffectSettings {
                    mode: wire[4],
                    color: [wire[5], wire[6], wire[7]],
                    rainbow: wire[12] != 0,
                    brightness: wire[13],
                    speed: wire[14],
                    direction: wire[15],
                });
            }
        }
        r[rx::REPORT_LEN - 1] = rx::checksum(&r[..rx::REPORT_LEN - 1]);
        self.replies.push_back(r.to_vec());
        Ok(())
    }
}

/// A simulated keyboard behind its receiver. Clones share it.
#[derive(Debug, Clone)]
pub struct Sim(Arc<Mutex<SimState>>);

impl Sim {
    /// The AK980 PRO on firmware 1.06, on the radio, battery full.
    pub fn ak980() -> Self {
        Self(Arc::new(Mutex::new(SimState {
            joined: true,
            joins_at: None,
            battery: 100,
            identity: Identity { vid: 0x0C45, pid: 0x8009, firmware: 0x0106 },
            lose_next: 0,
            takes_nothing: false,
            sent: Vec::new(),
            replies: VecDeque::new(),
            notices: VecDeque::new(),
            clock: None,
            effect: None,
            wait: Duration::from_millis(20),
        })))
    }

    pub fn state(&self) -> MutexGuard<'_, SimState> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The command collection (`FF60`).
    pub fn command(&self) -> SimPort {
        SimPort { sim: self.clone(), notices: false }
    }

    /// The `FFFF` collection (notices only; nothing is written there).
    pub fn notices(&self) -> SimPort {
        SimPort { sim: self.clone(), notices: true }
    }
}

/// One collection of the simulated receiver.
#[derive(Debug)]
pub struct SimPort {
    sim: Sim,
    notices: bool,
}

impl ReceiverPort for SimPort {
    fn write(&mut self, wire: &[u8]) -> Result<usize> {
        if self.notices {
            return Err(kb_transport::TransportError::Refused("nothing is written to the FFFF collection").into());
        }
        self.sim.state().take(wire)?;
        Ok(wire.len())
    }

    fn read(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>> {
        let report = {
            let mut s = self.sim.state();
            s.tick();
            if self.notices {
                s.notices.pop_front()
            } else {
                s.replies.pop_front()
            }
        };
        if report.is_none() && !timeout.is_zero() {
            std::thread::sleep(timeout.min(Duration::from_millis(5)));
        }
        Ok(report)
    }

    fn attempt_wait(&self) -> Duration {
        self.sim.state().wait
    }
}
