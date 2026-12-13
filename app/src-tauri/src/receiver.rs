//! The keyboard behind the 2.4 GHz receiver (Konu 5, "Dalga 1"): whether it
//! answers, who it is, its battery level, and the two writes that may go
//! through the receiver (the clock and the lighting effect, each only once
//! the feature registry offers it there).
//!
//! The receiver shows up whether or not the keyboard is on, so the app asks
//! (measured 2026-12-12, `donanim-dogrulama.md`):
//!
//! * `02 00` when the receiver appears, and again whenever the keyboard did
//!   not answer last time: a reply means it is on the radio, and it names
//!   the keyboard and its firmware. No reply after the second attempt means
//!   it is not (off, out of reach, or its switch is on USB or Bluetooth).
//! * `20 01` every [`BATTERY_EVERY`] while it answers, every
//!   [`BATTERY_EVERY_QUIET`] while a game wants the keyboard left alone.
//! * While it does not answer, the next `02 00` waits longer each time
//!   ([`SILENT_BACKOFF`]), but the receiver's `05 A6 FF 01` notice (the
//!   keyboard joined the radio) asks at once.
//!
//! A screen gone dark is not a keyboard off the radio: it answered in 13 ms
//! with its screen asleep.

use crate::dto::{Battery, ReceiverLink};
use kb_core::receiver::{self as rx, Identity, ReceiverPort, Request};
use std::time::{Duration, Instant};

/// Battery reading while the keyboard answers.
pub const BATTERY_EVERY: Duration = Duration::from_secs(60);
/// … while a game wants the keyboard left alone.
pub const BATTERY_EVERY_QUIET: Duration = Duration::from_secs(5 * 60);
/// Waits before asking again after the keyboard did not answer, one per
/// miss in a row; the last repeats.
pub const SILENT_BACKOFF: [Duration; 4] =
    [Duration::from_secs(30), Duration::from_secs(60), Duration::from_secs(120), Duration::from_secs(300)];
/// Least time between two lighting effect writes through the receiver
/// (Konu 5.7).
pub const EFFECT_GAP: Duration = Duration::from_secs(2);
/// Most writes through the receiver in one day of the app running (Konu
/// 5.7): a loop gone wrong stops here.
pub const WRITES_PER_DAY: u32 = 200;

/// The keyboard did not answer through the receiver. English, like every
/// backend error; the UI shows its own text (lib/errorRules.ts).
pub const ERR_SILENT: &str = "the keyboard does not answer through the 2.4 GHz receiver";
/// A feature the registry does not offer over the receiver.
pub const ERR_NOT_OFFERED: &str = "not available over the 2.4 GHz receiver";
/// Someone else's keyboard behind the receiver (another wired id).
pub const ERR_OTHER_KEYBOARD: &str = "the keyboard behind the 2.4 GHz receiver is not this model";
/// [`WRITES_PER_DAY`] reached.
pub const ERR_TOO_MANY: &str = "too many writes through the 2.4 GHz receiver today";

/// The keyboard behind one receiver, as far as the app knows.
pub struct Link {
    /// Path of the receiver's command collection (`FF60`).
    pub path: String,
    port: Option<Box<dyn ReceiverPort>>,
    /// The `FFFF` collection, for the join notice; `None` when it was not
    /// found or did not open (then only the timer asks).
    notices: Option<Box<dyn ReceiverPort>>,
    pub state: ReceiverLink,
    /// Who answered last (`02 00`).
    pub identity: Option<Identity>,
    /// The last battery reading, kept while the keyboard answers.
    pub battery: Option<Battery>,
    /// When the next request is due.
    next_ask: Instant,
    /// Times in a row the keyboard did not answer.
    misses: usize,
    last_effect: Option<Instant>,
    /// Writes through the receiver today, and which day (Unix days).
    writes: (u64, u32),
}

impl Link {
    pub fn new(path: String, port: Box<dyn ReceiverPort>, notices: Option<Box<dyn ReceiverPort>>) -> Self {
        Self {
            path,
            port: Some(port),
            notices,
            state: ReceiverLink::Checking,
            identity: None,
            battery: None,
            next_ask: Instant::now(),
            misses: 0,
            last_effect: None,
            writes: (0, 0),
        }
    }

    /// The channel failed and was dropped: the actor opens a new link.
    pub fn broken(&self) -> bool {
        self.port.is_none()
    }

    pub fn answering(&self) -> bool {
        self.state == ReceiverLink::Answering
    }

    /// When [`Self::poll`] has something to ask.
    pub fn next_due(&self) -> Instant {
        self.next_ask
    }

    /// Ask nothing for `wait` (another program talks to the keyboard).
    pub fn postpone(&mut self, wait: Duration) {
        self.next_ask = Instant::now() + wait;
    }

    /// Ask what is due, and at once when the keyboard just joined the
    /// radio. Returns whether anything the UI shows changed. `quiet`: a game
    /// wants the keyboard left alone (the battery is read less often).
    pub fn poll(&mut self, now: Instant, quiet: bool, now_ms: u64) -> bool {
        if let Some(n) = self.notices.as_mut() {
            match rx::joined_since(n.as_mut()) {
                Ok(true) => {
                    tracing::info!("the keyboard joined the 2.4 GHz radio");
                    self.next_ask = now;
                }
                Ok(false) => {}
                Err(e) => {
                    tracing::debug!("receiver notices not read: {e}");
                    self.notices = None;
                }
            }
        }
        if now < self.next_ask || self.port.is_none() {
            return false;
        }
        let before = (self.state, self.identity, self.battery.clone());
        if self.answering() {
            self.read_battery(quiet, now_ms);
        } else {
            self.read_identity();
            if self.answering() {
                self.read_battery(quiet, now_ms);
            }
        }
        before != (self.state, self.identity, self.battery.clone())
    }

    fn read_identity(&mut self) {
        match self.ask(&Request::Info) {
            Ok(Some(report)) => match kb_protocol::receiver::identity(&report) {
                Some(id) => {
                    if self.identity != Some(id) {
                        tracing::info!(
                            keyboard = format_args!("{:04X}:{:04X}", id.vid, id.pid),
                            firmware = %kb_devices::firmware_text(id.firmware),
                            "keyboard answers through the 2.4 GHz receiver"
                        );
                    }
                    self.identity = Some(id);
                    self.answered();
                }
                None => {
                    tracing::warn!("the receiver's info reply names no keyboard");
                    self.answered();
                }
            },
            Ok(None) => self.silent(),
            Err(e) => self.failed(&e),
        }
    }

    fn read_battery(&mut self, quiet: bool, now_ms: u64) {
        match self.ask(&Request::Battery) {
            Ok(Some(report)) => {
                if let Some(percent) = kb_protocol::receiver::battery_percent(&report) {
                    self.battery = Some(Battery { percent, read_at_ms: now_ms });
                }
                self.answered();
                self.next_ask = Instant::now() + if quiet { BATTERY_EVERY_QUIET } else { BATTERY_EVERY };
            }
            Ok(None) => self.silent(),
            Err(e) => self.failed(&e),
        }
    }

    fn answered(&mut self) {
        if self.state != ReceiverLink::Answering {
            tracing::debug!(misses = self.misses, "2.4 GHz link answers");
        }
        self.state = ReceiverLink::Answering;
        self.misses = 0;
    }

    fn silent(&mut self) {
        if self.state != ReceiverLink::Silent {
            tracing::info!("the keyboard does not answer through the 2.4 GHz receiver");
        }
        self.state = ReceiverLink::Silent;
        self.battery = None;
        let wait = SILENT_BACKOFF[self.misses.min(SILENT_BACKOFF.len() - 1)];
        self.misses += 1;
        self.next_ask = Instant::now() + wait;
    }

    fn failed(&mut self, e: &rx::ReceiverError) {
        tracing::warn!("2.4 GHz receiver: {e}");
        if e.needs_reopen() {
            self.port = None;
        }
        self.silent();
    }

    fn ask(&mut self, req: &Request) -> rx::Result<Option<Vec<u8>>> {
        let port = self
            .port
            .as_mut()
            .ok_or(rx::ReceiverError::Transport(kb_transport::TransportError::Refused("receiver channel closed")))?;
        Ok(rx::ask(port.as_mut(), req)?.map(|r| r.report))
    }

    /// Write `req` (the clock or an effect) through the receiver. The
    /// caller checked that the registry offers it here and that nothing
    /// blocks the write ([`crate::device`]). The keyboard must have
    /// answered as the expected model (`pid`: its wired product id).
    pub fn write(&mut self, req: Request, pid: u16, day: u64) -> Result<(), String> {
        debug_assert!(req.command().writes());
        if !self.answering() {
            return Err(ERR_SILENT.into());
        }
        if self.identity.is_some_and(|id| id.pid != pid) {
            return Err(ERR_OTHER_KEYBOARD.into());
        }
        if self.writes.0 != day {
            self.writes = (day, 0);
        }
        if self.writes.1 >= WRITES_PER_DAY {
            return Err(ERR_TOO_MANY.into());
        }
        if matches!(req, Request::Effect(_)) {
            if let Some(left) = self.last_effect.map(|at| EFFECT_GAP.saturating_sub(at.elapsed())) {
                std::thread::sleep(left);
            }
            self.last_effect = Some(Instant::now());
        }
        self.writes.1 += 1;
        match self.ask(&req) {
            Ok(Some(_)) => {
                self.answered();
                Ok(())
            }
            Ok(None) => {
                self.silent();
                Err(ERR_SILENT.into())
            }
            Err(e) => {
                let text = e.to_string();
                self.failed(&e);
                Err(text)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kb_core::receiver::sim::Sim;
    use kb_protocol::sonix::{ClockTime, EffectSettings};

    fn link(sim: &Sim) -> Link {
        Link::new("sim:rx".into(), Box::new(sim.command()), Some(Box::new(sim.notices())))
    }

    #[test]
    fn a_keyboard_on_the_radio_is_named_and_its_battery_read() {
        let sim = Sim::ak980();
        sim.state().battery = 87;
        let mut l = link(&sim);
        assert_eq!(l.state, ReceiverLink::Checking);
        assert!(l.poll(Instant::now(), false, 5));
        assert_eq!(l.state, ReceiverLink::Answering);
        assert_eq!(l.identity, Some(Identity { vid: 0x0C45, pid: 0x8009, firmware: 0x0106 }));
        assert_eq!(l.battery, Some(Battery { percent: 87, read_at_ms: 5 }));
        // Info, then the battery; nothing more until the battery is due.
        assert_eq!(sim.state().sent.len(), 2);
        assert!(!l.poll(Instant::now(), false, 6));
        assert_eq!(sim.state().sent.len(), 2);
        assert!(l.next_due() > Instant::now() + BATTERY_EVERY - Duration::from_secs(2));
        // When it is due, only the battery is asked.
        sim.state().battery = 86;
        assert!(l.poll(l.next_due(), false, 7));
        assert_eq!(l.battery.as_ref().map(|b| b.percent), Some(86));
        assert_eq!(sim.state().sent.len(), 3);
        assert_eq!(sim.state().sent[2][1], 0x20);
    }

    #[test]
    fn a_keyboard_off_the_radio_is_asked_less_often_until_it_joins() {
        let sim = Sim::ak980();
        sim.state().leave();
        let mut l = link(&sim);
        assert!(l.poll(Instant::now(), false, 1));
        assert_eq!(l.state, ReceiverLink::Silent);
        assert_eq!(l.battery, None);
        let first = l.next_due();
        assert!(first > Instant::now() + SILENT_BACKOFF[0] - Duration::from_secs(1));
        l.poll(first, false, 2);
        assert!(l.next_due() > Instant::now() + SILENT_BACKOFF[1] - Duration::from_secs(1), "longer each time");
        let asked = sim.state().sent.len();
        // Nothing is asked before it is due…
        assert!(!l.poll(Instant::now(), false, 3));
        assert_eq!(sim.state().sent.len(), asked);
        // …but the join notice asks at once.
        sim.state().join();
        assert!(l.poll(Instant::now(), false, 4));
        assert_eq!(l.state, ReceiverLink::Answering);
        assert!(l.battery.is_some());
    }

    #[test]
    fn a_keyboard_that_leaves_loses_its_battery_reading() {
        let sim = Sim::ak980();
        let mut l = link(&sim);
        l.poll(Instant::now(), false, 1);
        assert!(l.battery.is_some());
        sim.state().leave();
        assert!(l.poll(l.next_due(), false, 2));
        assert_eq!((l.state, l.battery.clone()), (ReceiverLink::Silent, None));
    }

    #[test]
    fn the_battery_is_read_less_often_while_quiet() {
        let sim = Sim::ak980();
        let mut l = link(&sim);
        l.poll(Instant::now(), true, 1);
        assert!(l.next_due() > Instant::now() + BATTERY_EVERY_QUIET - Duration::from_secs(2));
    }

    #[test]
    fn writes_go_only_to_the_expected_keyboard_while_it_answers() {
        let sim = Sim::ak980();
        let mut l = link(&sim);
        let t = ClockTime { year: 2026, month: 12, day: 13, hour: 9, minute: 41, second: 0, weekday: 0 };
        assert_eq!(l.write(Request::Clock(t), 0x8009, 1), Err(ERR_SILENT.into()), "not asked yet");
        l.poll(Instant::now(), false, 1);
        assert_eq!(l.write(Request::Clock(t), 0x8039, 1), Err(ERR_OTHER_KEYBOARD.into()));
        assert_eq!(l.write(Request::Clock(t), 0x8009, 1), Ok(()));
        assert_eq!(sim.state().clock, Some(t));
        // Two effects in a row: the second waits for the gap.
        let s = EffectSettings { mode: 7, color: [1, 2, 3], rainbow: false, brightness: 3, speed: 2, direction: 0 };
        let start = Instant::now();
        l.write(Request::Effect(s), 0x8009, 1).unwrap();
        l.write(Request::Effect(EffectSettings { mode: 0, ..s }), 0x8009, 1).unwrap();
        assert!(start.elapsed() >= EFFECT_GAP);
        assert_eq!(sim.state().effect.map(|e| e.mode), Some(0));
        // A keyboard that stops answering fails the write and shows silent.
        sim.state().leave();
        assert_eq!(l.write(Request::Clock(t), 0x8009, 1), Err(ERR_SILENT.into()));
        assert_eq!(l.state, ReceiverLink::Silent);
    }

    #[test]
    fn a_day_has_a_write_limit() {
        let sim = Sim::ak980();
        let mut l = link(&sim);
        l.poll(Instant::now(), false, 1);
        let t = ClockTime { year: 2026, month: 12, day: 13, hour: 9, minute: 41, second: 0, weekday: 0 };
        l.writes = (7, WRITES_PER_DAY);
        assert_eq!(l.write(Request::Clock(t), 0x8009, 7), Err(ERR_TOO_MANY.into()));
        assert_eq!(l.write(Request::Clock(t), 0x8009, 8), Ok(()), "a new day");
    }
}
