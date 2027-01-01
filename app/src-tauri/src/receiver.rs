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
//! * `20 01` (the battery) as soon as it answers: when the receiver
//!   appears, when the keyboard joins the radio again (it woke up, or came
//!   back in reach) and when it answers after a silence. After that every
//!   [`BATTERY_EVERY`], during a game session too.
//! * While it does not answer, the next `02 00` waits longer each time
//!   ([`SILENT_BACKOFF`]), but the receiver's `05 A6 FF 01` notice (the
//!   keyboard joined the radio) asks at once.
//!
//! A screen gone dark is not a keyboard off the radio: it answered in 13 ms
//! with its screen asleep.

use crate::dto::{Battery, ReceiverLink};
use kb_core::receiver::{self as rx, Identity, ReceiverPort, Request};
use std::time::{Duration, Instant};

/// Battery reading while the keyboard answers, after the first one.
///
/// Not measured yet: whether a request through the receiver counts as use
/// and starts the keyboard's sleep timer over. If it does, a request more
/// often than the keyboard's sleep time would keep it awake for good, and
/// the longest sleep time it offers is 30 minutes (`Sleep::ThirtyMinutes`).
/// An hour lets every setting sleep. The device actor does not know whether
/// the window is on screen, so this is the pace whether or not anyone
/// looks, and during a game session too. A battery runs down over days, so
/// the low battery warning (tray.rs) comes at most this much later.
pub const BATTERY_EVERY: Duration = Duration::from_secs(60 * 60);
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
/// A request that is due waits this long while another program talks to
/// the keyboard.
pub const CONFLICT_WAIT: Duration = Duration::from_secs(30);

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
}

/// Writes through the receiver today, and which day (Unix days). Kept by
/// the device actor, so neither reopening the channel nor plugging the
/// receiver in again starts the count over.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WriteBudget {
    day: u64,
    used: u32,
}

impl WriteBudget {
    /// Take one write of `day`'s budget, if any is left.
    fn take(&mut self, day: u64) -> bool {
        if self.day != day {
            *self = Self { day, used: 0 };
        }
        if self.used >= WRITES_PER_DAY {
            return false;
        }
        self.used += 1;
        true
    }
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
        }
    }

    /// The channel failed and was dropped: the actor opens it again
    /// ([`Self::reopen`]).
    pub fn broken(&self) -> bool {
        self.port.is_none()
    }

    /// The channels opened again after a failure. What the link knows and
    /// when it asks next stay as they were, so a channel that keeps failing
    /// is not asked any more often.
    pub fn reopen(&mut self, port: Box<dyn ReceiverPort>, notices: Option<Box<dyn ReceiverPort>>) {
        self.port = Some(port);
        if notices.is_some() {
            self.notices = notices;
        }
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
    /// radio (then who it is, too: it may be another keyboard). Returns
    /// whether anything the UI shows changed. `busy`: another program talks
    /// to the keyboard now; nothing is asked meanwhile.
    pub fn poll(&mut self, now: Instant, now_ms: u64, busy: &mut dyn FnMut() -> bool) -> bool {
        let before = (self.state, self.identity, self.battery.clone());
        if let Some(n) = self.notices.as_mut() {
            match rx::joined_since(n.as_mut()) {
                Ok(true) => {
                    tracing::info!("the keyboard joined the 2.4 GHz radio");
                    self.next_ask = now;
                    self.state = ReceiverLink::Checking;
                    self.misses = 0;
                }
                Ok(false) => {}
                Err(e) => {
                    tracing::debug!("receiver notices not read: {e}");
                    self.notices = None;
                }
            }
        }
        if now < self.next_ask || self.port.is_none() {
            return before != (self.state, self.identity, self.battery.clone());
        }
        if busy() {
            self.postpone(CONFLICT_WAIT);
            return before != (self.state, self.identity, self.battery.clone());
        }
        if self.answering() {
            self.read_battery(now_ms);
        } else {
            self.read_identity();
            if self.answering() {
                self.read_battery(now_ms);
            }
        }
        before != (self.state, self.identity, self.battery.clone())
    }

    /// Whether the keyboard behind it said it is the one with these wired ids.
    pub fn identity_is(&self, ids: (u16, u16)) -> bool {
        self.identity.is_some_and(|id| (id.vid, id.pid) == ids)
    }

    fn read_identity(&mut self) {
        // Known to be off the radio, with the join notice watched: one
        // request is enough (the notice says when to ask again).
        let once = self.state == ReceiverLink::Silent && self.notices.is_some();
        match self.ask(&Request::Info, once) {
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
                    // It answers, but nothing may be written to it (Link::write).
                    tracing::warn!("the receiver's info reply names no keyboard");
                    self.identity = None;
                    self.answered();
                }
            },
            Ok(None) => self.silent(),
            Err(e) => self.failed(&e),
        }
    }

    fn read_battery(&mut self, now_ms: u64) {
        match self.ask(&Request::Battery, false) {
            Ok(Some(report)) => {
                if let Some(percent) = kb_protocol::receiver::battery_percent(&report) {
                    self.battery = Some(Battery { percent, read_at_ms: now_ms });
                }
                self.answered();
                self.next_ask = Instant::now() + BATTERY_EVERY;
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

    fn ask(&mut self, req: &Request, once: bool) -> rx::Result<Option<Vec<u8>>> {
        let port = self
            .port
            .as_mut()
            .ok_or(rx::ReceiverError::Transport(kb_transport::TransportError::Refused("receiver channel closed")))?;
        let reply = if once { rx::ask_once(port.as_mut(), req)? } else { rx::ask(port.as_mut(), req)? };
        Ok(reply.map(|r| r.report))
    }

    /// Write `req` (the clock or an effect) through the receiver. The
    /// caller checked that the registry offers it here and that nothing
    /// blocks the write ([`crate::device`]). The keyboard must have
    /// answered and named itself as the expected model (`expect`: its wired
    /// USB ids); a keyboard that answered without naming itself gets
    /// nothing. `budget`: the day's writes ([`WRITES_PER_DAY`]).
    pub fn write(
        &mut self,
        req: Request,
        expect: (u16, u16),
        budget: &mut WriteBudget,
        day: u64,
    ) -> Result<(), String> {
        debug_assert!(req.command().writes());
        if !self.answering() {
            return Err(ERR_SILENT.into());
        }
        if !self.identity_is(expect) {
            return Err(ERR_OTHER_KEYBOARD.into());
        }
        if !budget.take(day) {
            return Err(ERR_TOO_MANY.into());
        }
        if matches!(req, Request::Effect(_)) {
            if let Some(left) = self.last_effect.map(|at| EFFECT_GAP.saturating_sub(at.elapsed())) {
                std::thread::sleep(left);
            }
            self.last_effect = Some(Instant::now());
        }
        match self.ask(&req, false) {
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
                // The receiver took nothing: what helps a keyboard on its
                // cable doesn't help here.
                Err(if kb_transport::stalled(&text) { ERR_SILENT.into() } else { text })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kb_core::receiver::sim::Sim;
    use kb_protocol::sonix::{ClockTime, EffectSettings};

    const AK980: (u16, u16) = (0x0C45, 0x8009);

    fn link(sim: &Sim) -> Link {
        Link::new("sim:rx".into(), Box::new(sim.command()), Some(Box::new(sim.notices())))
    }

    #[test]
    fn a_keyboard_on_the_radio_is_named_and_its_battery_read() {
        let sim = Sim::ak980();
        sim.state().battery = 87;
        let mut l = link(&sim);
        assert_eq!(l.state, ReceiverLink::Checking);
        assert!(l.poll(Instant::now(), 5, &mut || false));
        assert_eq!(l.state, ReceiverLink::Answering);
        assert_eq!(l.identity, Some(Identity { vid: 0x0C45, pid: 0x8009, firmware: 0x0106 }));
        assert_eq!(l.battery, Some(Battery { percent: 87, read_at_ms: 5 }));
        // Info, then the battery; nothing more until the battery is due.
        assert_eq!(sim.state().sent.len(), 2);
        assert!(!l.poll(Instant::now(), 6, &mut || false));
        assert_eq!(sim.state().sent.len(), 2);
        assert!(l.next_due() > Instant::now() + BATTERY_EVERY - Duration::from_secs(2));
        // When it is due, only the battery is asked.
        sim.state().battery = 86;
        assert!(l.poll(l.next_due(), 7, &mut || false));
        assert_eq!(l.battery.as_ref().map(|b| b.percent), Some(86));
        assert_eq!(sim.state().sent.len(), 3);
        assert_eq!(sim.state().sent[2][1], 0x20);
    }

    #[test]
    fn a_keyboard_off_the_radio_is_asked_less_often_until_it_joins() {
        let sim = Sim::ak980();
        sim.state().leave();
        let mut l = link(&sim);
        assert!(l.poll(Instant::now(), 1, &mut || false));
        assert_eq!(l.state, ReceiverLink::Silent);
        assert_eq!(l.battery, None);
        let first = l.next_due();
        assert!(first > Instant::now() + SILENT_BACKOFF[0] - Duration::from_secs(1));
        l.poll(first, 2, &mut || false);
        assert!(l.next_due() > Instant::now() + SILENT_BACKOFF[1] - Duration::from_secs(1), "longer each time");
        let asked = sim.state().sent.len();
        // Nothing is asked before it is due…
        assert!(!l.poll(Instant::now(), 3, &mut || false));
        assert_eq!(sim.state().sent.len(), asked);
        // …but the join notice asks at once.
        sim.state().join();
        assert!(l.poll(Instant::now(), 4, &mut || false));
        assert_eq!(l.state, ReceiverLink::Answering);
        assert!(l.battery.is_some());
    }

    #[test]
    fn a_keyboard_that_leaves_loses_its_battery_reading() {
        let sim = Sim::ak980();
        let mut l = link(&sim);
        l.poll(Instant::now(), 1, &mut || false);
        assert!(l.battery.is_some());
        sim.state().leave();
        assert!(l.poll(l.next_due(), 2, &mut || false));
        assert_eq!((l.state, l.battery.clone()), (ReceiverLink::Silent, None));
    }

    #[test]
    fn the_battery_is_read_on_connect_and_on_joining_then_seldom() {
        let sim = Sim::ak980();
        sim.state().battery = 87;
        let mut l = link(&sim);
        l.poll(Instant::now(), 1, &mut || false);
        assert_eq!(l.battery.as_ref().map(|b| b.percent), Some(87), "read as it connects");
        // Not a minute later, nor half an hour (the keyboard may want to
        // sleep after its longest sleep time, 30 minutes).
        let asked = sim.state().sent.len();
        assert!(!l.poll(Instant::now() + Duration::from_secs(31 * 60), 2, &mut || false));
        assert_eq!(sim.state().sent.len(), asked);
        assert_eq!(BATTERY_EVERY, Duration::from_secs(60 * 60));
        // Woken up, it joins the radio again: read at once.
        sim.state().battery = 80;
        sim.state().join();
        assert!(l.poll(Instant::now(), 3, &mut || false));
        assert_eq!(l.battery, Some(Battery { percent: 80, read_at_ms: 3 }));
        assert!(l.next_due() > Instant::now() + BATTERY_EVERY - Duration::from_secs(2));
    }

    #[test]
    fn writes_go_only_to_the_expected_keyboard_while_it_answers() {
        let sim = Sim::ak980();
        let mut l = link(&sim);
        let mut budget = WriteBudget::default();
        let t = ClockTime { year: 2026, month: 12, day: 13, hour: 9, minute: 41, second: 0, weekday: 0 };
        assert_eq!(l.write(Request::Clock(t), AK980, &mut budget, 1), Err(ERR_SILENT.into()), "not asked yet");
        l.poll(Instant::now(), 1, &mut || false);
        assert_eq!(l.write(Request::Clock(t), (0x0C45, 0x8039), &mut budget, 1), Err(ERR_OTHER_KEYBOARD.into()));
        assert_eq!(l.write(Request::Clock(t), AK980, &mut budget, 1), Ok(()));
        assert_eq!(sim.state().clock, Some(t));
        // Two effects in a row: the second waits for the gap.
        let s = EffectSettings { mode: 7, color: [1, 2, 3], rainbow: false, brightness: 3, speed: 2, direction: 0 };
        let start = Instant::now();
        l.write(Request::Effect(s), AK980, &mut budget, 1).unwrap();
        l.write(Request::Effect(EffectSettings { mode: 0, ..s }), AK980, &mut budget, 1).unwrap();
        assert!(start.elapsed() >= EFFECT_GAP);
        assert_eq!(sim.state().effect.map(|e| e.mode), Some(0));
        // A keyboard that stops answering fails the write and shows silent.
        sim.state().leave();
        assert_eq!(l.write(Request::Clock(t), AK980, &mut budget, 1), Err(ERR_SILENT.into()));
        assert_eq!(l.state, ReceiverLink::Silent);
    }

    /// What helps a keyboard on its cable (the cable out for a while) is
    /// not said about one behind its receiver.
    #[test]
    fn a_receiver_that_takes_nothing_says_the_keyboard_does_not_answer() {
        let sim = Sim::ak980();
        let mut l = link(&sim);
        l.poll(Instant::now(), 1, &mut || false);
        let sent = sim.state().sent.len();
        sim.state().takes_nothing = true;
        let t = ClockTime { year: 2026, month: 12, day: 13, hour: 9, minute: 41, second: 0, weekday: 0 };
        let mut budget = WriteBudget::default();
        assert_eq!(l.write(Request::Clock(t), AK980, &mut budget, 1), Err(ERR_SILENT.into()));
        assert_eq!(sim.state().sent.len(), sent, "nothing reached it");
        assert_eq!(sim.state().clock, None);
    }

    #[test]
    fn a_day_has_a_write_limit() {
        let sim = Sim::ak980();
        let mut l = link(&sim);
        l.poll(Instant::now(), 1, &mut || false);
        let t = ClockTime { year: 2026, month: 12, day: 13, hour: 9, minute: 41, second: 0, weekday: 0 };
        let mut budget = WriteBudget { day: 7, used: WRITES_PER_DAY };
        assert_eq!(l.write(Request::Clock(t), AK980, &mut budget, 7), Err(ERR_TOO_MANY.into()));
        assert_eq!(l.write(Request::Clock(t), AK980, &mut budget, 8), Ok(()), "a new day");
        assert_eq!(budget, WriteBudget { day: 8, used: 1 });
    }

    #[test]
    fn a_keyboard_that_names_no_one_gets_no_write() {
        let sim = Sim::ak980();
        sim.state().identity = Identity { vid: 0xFFFF, pid: 0xFFFF, firmware: 0 };
        let mut l = link(&sim);
        assert!(l.poll(Instant::now(), 1, &mut || false));
        assert_eq!((l.state, l.identity), (ReceiverLink::Answering, None), "it answers, unnamed");
        let t = ClockTime { year: 2026, month: 12, day: 13, hour: 9, minute: 41, second: 0, weekday: 0 };
        let mut budget = WriteBudget::default();
        assert_eq!(l.write(Request::Clock(t), AK980, &mut budget, 1), Err(ERR_OTHER_KEYBOARD.into()));
        assert_eq!(sim.state().clock, None);
        assert_eq!(budget, WriteBudget::default(), "nothing taken from the budget");
    }

    #[test]
    fn nothing_is_asked_while_another_program_talks_to_the_keyboard() {
        let sim = Sim::ak980();
        let mut l = link(&sim);
        assert!(!l.poll(Instant::now(), 1, &mut || true));
        assert!(sim.state().sent.is_empty());
        assert!(l.next_due() > Instant::now() + CONFLICT_WAIT - Duration::from_secs(2));
        // The join notice asks at once, but not past the other program either.
        sim.state().join();
        l.poll(Instant::now(), 2, &mut || true);
        assert!(sim.state().sent.is_empty());
        assert!(l.poll(Instant::now() + CONFLICT_WAIT, 3, &mut || false));
        assert_eq!(l.state, ReceiverLink::Answering);
    }

    #[test]
    fn a_silent_keyboard_is_asked_once_when_the_notice_is_watched() {
        let sim = Sim::ak980();
        sim.state().leave();
        let mut l = link(&sim);
        l.poll(Instant::now(), 1, &mut || false);
        assert_eq!(sim.state().sent.len(), 2, "the first look asks twice");
        l.poll(l.next_due(), 2, &mut || false);
        assert_eq!(sim.state().sent.len(), 3, "known silent: once");
        // Without the notice collection, twice again.
        let sim = Sim::ak980();
        sim.state().leave();
        let mut l = Link::new("sim:rx".into(), Box::new(sim.command()), None);
        l.poll(Instant::now(), 1, &mut || false);
        l.poll(l.next_due(), 2, &mut || false);
        assert_eq!(sim.state().sent.len(), 4);
    }

    #[test]
    fn the_join_notice_reads_who_it_is_again_and_reopening_keeps_the_pace() {
        let sim = Sim::ak980();
        let mut l = link(&sim);
        l.poll(Instant::now(), 1, &mut || false);
        sim.state().identity = Identity { vid: 0x0C45, pid: 0x8009, firmware: 0x0107 };
        sim.state().join();
        assert!(l.poll(Instant::now(), 2, &mut || false));
        assert_eq!(l.identity.map(|i| i.firmware), Some(0x0107), "another firmware after the notice");
        // Reopened channels keep when the next request is due.
        let due = l.next_due();
        l.reopen(Box::new(sim.command()), None);
        assert_eq!(l.next_due(), due);
        assert!(!l.broken());
    }
}
