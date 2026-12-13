//! Talking to the keyboard behind its 2.4 GHz receiver: one request, its
//! reply, and once more when nothing answers (the first request after a
//! pause is sometimes lost; measured 2026-12-12). The frames, their
//! evidence and the guard are in [`kb_protocol::receiver`]; this module
//! moves them through a [`ReceiverPort`]: the HID channel, or the
//! simulator ([`sim`]).
//!
//! Only typed requests exist ([`Request`]): there is no raw frame path, and
//! every frame passes [`kb_protocol::receiver::guard`] right before it is
//! written.

use kb_protocol::receiver as rx;
use kb_transport::hid::HidChannel;
use kb_transport::TransportError;
use std::time::{Duration, Instant};

pub use rx::{Command, Identity, Request};

pub mod sim;

#[derive(Debug, thiserror::Error)]
pub enum ReceiverError {
    #[error(transparent)]
    Transport(#[from] TransportError),
    #[error("only {written} of {expected} bytes were written")]
    ShortWrite { written: usize, expected: usize },
    #[error("blocked by the safety guard: {0}")]
    Blocked(#[from] rx::Blocked),
    #[error(transparent)]
    Invalid(#[from] kb_protocol::sonix::Invalid),
}

impl ReceiverError {
    /// The channel must be dropped and opened again before it is used (a
    /// write failed or stalled; hidapi keeps it pending).
    pub fn needs_reopen(&self) -> bool {
        matches!(self, Self::Transport(_) | Self::ShortWrite { .. })
    }
}

pub type Result<T> = std::result::Result<T, ReceiverError>;

/// One receiver collection: output reports out, input reports in.
/// Implemented by the HID channel and by the simulator.
pub trait ReceiverPort: Send {
    /// Write one output report (report ID first); returns the bytes
    /// written.
    fn write(&mut self, wire: &[u8]) -> Result<usize>;
    /// Wait up to `timeout` for one input report; `None` when none came.
    /// An unnumbered report comes without its zero report ID; a numbered
    /// one (the `FFFF` collection's report 05) keeps its ID.
    fn read(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>>;
    /// How long one attempt waits for its reply ([`ATTEMPT_WAIT`]; the
    /// simulator's tests wait less).
    fn attempt_wait(&self) -> Duration {
        ATTEMPT_WAIT
    }
}

impl ReceiverPort for HidChannel {
    fn write(&mut self, wire: &[u8]) -> Result<usize> {
        Ok(self.write_output(wire)?)
    }

    fn read(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>> {
        let ms = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
        match self.read_input(rx::WIRE_LEN, ms) {
            Ok(r) => Ok(Some(rx::report(&r).to_vec())),
            Err(TransportError::Timeout(_)) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
}

/// How long one attempt waits for its reply. Measured: 11–13 ms usually,
/// up to ~1 s from an idle keyboard.
pub const ATTEMPT_WAIT: Duration = Duration::from_millis(1200);

/// Attempts per request: the first may only wake the radio.
pub const ATTEMPTS: u8 = 2;

/// A reply and how it came.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    /// The report, without a report ID.
    pub report: Vec<u8>,
    /// Which attempt it answered (1 or 2).
    pub attempt: u8,
    pub elapsed: Duration,
}

/// What happened while a request was asked, for logs a person reads
/// (`kb dongle-*`).
#[derive(Debug, Clone, Copy)]
pub enum Event<'a> {
    /// A report was already queued and is dropped.
    Stale(&'a [u8]),
    Sent {
        attempt: u8,
        wire: &'a [u8],
    },
    /// A report came; `answer`: it is the reply.
    Got {
        report: &'a [u8],
        answer: bool,
    },
    /// Nothing answered this attempt.
    Silent {
        attempt: u8,
    },
}

/// Ask `req`; `Ok(None)` when nothing answered either attempt (the keyboard
/// is not on the radio, or out of reach).
pub fn ask(port: &mut dyn ReceiverPort, req: &Request) -> Result<Option<Reply>> {
    ask_watching(port, req, &mut |_| {})
}

/// [`ask`], telling `watch` every step.
pub fn ask_watching(
    port: &mut dyn ReceiverPort,
    req: &Request,
    watch: &mut dyn FnMut(Event<'_>),
) -> Result<Option<Reply>> {
    ask_attempts(port, req, ATTEMPTS, watch)
}

/// [`ask`] with a single attempt: for a keyboard already known to be off
/// the radio while the receiver's join notice is watched (the notice says
/// when to ask again, so a lost request costs nothing).
pub fn ask_once(port: &mut dyn ReceiverPort, req: &Request) -> Result<Option<Reply>> {
    ask_attempts(port, req, 1, &mut |_| {})
}

fn ask_attempts(
    port: &mut dyn ReceiverPort,
    req: &Request,
    attempts: u8,
    watch: &mut dyn FnMut(Event<'_>),
) -> Result<Option<Reply>> {
    let wire = req.frame()?;
    rx::guard(&wire)?;
    let command = req.command();
    let start = Instant::now();
    let mut stale = 0;
    while stale < 64 {
        match port.read(Duration::ZERO)? {
            Some(r) => watch(Event::Stale(&r)),
            None => break,
        }
        stale += 1;
    }
    for attempt in 1..=attempts.max(1) {
        watch(Event::Sent { attempt, wire: &wire });
        let written = port.write(&wire)?;
        if written < wire.len() {
            return Err(ReceiverError::ShortWrite { written, expected: wire.len() });
        }
        let until = Instant::now() + port.attempt_wait();
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let Some(report) = port.read(left.min(Duration::from_millis(50)))? else { continue };
            let answer = rx::answers(command, &report);
            watch(Event::Got { report: &report, answer });
            if answer {
                return Ok(Some(Reply { report, attempt, elapsed: start.elapsed() }));
            }
        }
        watch(Event::Silent { attempt });
    }
    Ok(None)
}

/// Read the receiver's `FFFF` collection without waiting: whether the
/// keyboard joined the radio since the last look. Other reports are
/// dropped.
pub fn joined_since(notices: &mut dyn ReceiverPort) -> Result<bool> {
    let mut joined = false;
    for _ in 0..16 {
        match notices.read(Duration::ZERO)? {
            Some(r) => joined |= rx::is_connect_notice(&r),
            None => break,
        }
    }
    Ok(joined)
}

/// The receiver's command collection: 32-byte input and output reports, no
/// feature report, no report IDs. Measured on this project's receiver.
pub fn is_command_shape(desc: &[u8]) -> bool {
    let s = crate::shape::report_shape(desc);
    s.input == rx::REPORT_LEN && s.output == rx::REPORT_LEN && s.feature == 0 && !s.has_report_ids
}

#[cfg(test)]
mod tests {
    use super::*;
    use kb_protocol::sonix::{ClockTime, EffectSettings};

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
    }

    #[test]
    fn a_joined_keyboard_answers_both_reads() {
        let sim = sim::Sim::ak980();
        let mut port = sim.command();
        let r = ask(&mut port, &Request::Info).unwrap().expect("answered");
        assert_eq!(rx::identity(&r.report), Some(Identity { vid: 0x0C45, pid: 0x8009, firmware: 0x0106 }));
        assert_eq!(r.attempt, 1);
        let b = ask(&mut port, &Request::Battery).unwrap().expect("answered");
        assert_eq!(rx::battery_percent(&b.report), Some(100));
        assert_eq!(rx::checksum_ok(&b.report), Some(true));
    }

    #[test]
    fn a_lost_first_request_is_sent_once_more() {
        let sim = sim::Sim::ak980();
        sim.state().lose_next = 1;
        let mut port = sim.command();
        let mut log = Vec::new();
        let r = ask_watching(&mut port, &Request::Battery, &mut |e| log.push(format!("{e:?}"))).unwrap().unwrap();
        assert_eq!(r.attempt, 2);
        assert!(log.iter().any(|l| l.starts_with("Silent { attempt: 1")), "{log:?}");
        assert_eq!(sim.state().sent.len(), 2);
    }

    #[test]
    fn ask_once_sends_a_single_request() {
        let sim = sim::Sim::ak980();
        sim.state().leave();
        let mut port = sim.command();
        assert_eq!(ask_once(&mut port, &Request::Info).unwrap(), None);
        assert_eq!(sim.state().sent.len(), 1);
    }

    #[test]
    fn nothing_answers_when_the_keyboard_is_away() {
        let sim = sim::Sim::ak980();
        sim.state().joined = false;
        let mut port = sim.command();
        let t = Instant::now();
        assert_eq!(ask(&mut port, &Request::Info).unwrap(), None);
        assert_eq!(sim.state().sent.len(), 2, "asked twice");
        // The simulator does not sleep; the real wait is ATTEMPTS × ATTEMPT_WAIT.
        assert!(t.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn stale_reports_are_not_taken_for_the_reply() {
        let sim = sim::Sim::ak980();
        sim.state().replies.push_back(hex("20 01 00 32"));
        let mut port = sim.command();
        let r = ask(&mut port, &Request::Battery).unwrap().unwrap();
        assert_eq!(rx::battery_percent(&r.report), Some(100), "the old 50 % was dropped first");
    }

    #[test]
    fn writes_reach_the_simulated_keyboard() {
        let sim = sim::Sim::ak980();
        let mut port = sim.command();
        let t = ClockTime { year: 2026, month: 12, day: 13, hour: 9, minute: 41, second: 0, weekday: 0 };
        assert!(ask(&mut port, &Request::Clock(t)).unwrap().is_some());
        let s = EffectSettings { mode: 7, color: [1, 2, 3], rainbow: false, brightness: 3, speed: 2, direction: 0 };
        assert!(ask(&mut port, &Request::Effect(s)).unwrap().is_some());
        let st = sim.state();
        assert_eq!(st.clock, Some(t));
        assert_eq!(st.effect, Some(s));
    }

    #[test]
    fn the_join_notice_is_seen_once() {
        let sim = sim::Sim::ak980();
        let mut notices = sim.notices();
        assert!(!joined_since(&mut notices).unwrap());
        sim.state().join();
        assert!(joined_since(&mut notices).unwrap());
        assert!(!joined_since(&mut notices).unwrap());
    }

    #[test]
    fn only_the_measured_ff60_shape_fits() {
        // This project's receiver, 2026-12-12 (`kb descriptors`).
        let ff60 = hex(
            "06 60 ff 09 61 a1 01 09 62 15 00 26 ff 00 75 08 95 20 81 02 09 63 15 00 26 ff 00 75 08 95 20 91 02 c0",
        );
        let ff59 = hex(
            "06 59 ff 09 61 a1 01 09 62 15 00 26 ff 00 75 08 95 40 81 02 09 63 15 00 26 ff 00 75 08 95 40 91 02 c0",
        );
        let ff13 =
            hex("06 13 ff 09 01 a1 01 09 02 15 00 26 ff 00 75 08 95 40 81 02 09 03 15 00 26 ff 00 75 08 95 40 91 02 \
             0a 00 ff 15 00 26 ff 00 75 08 95 40 b1 02 c0");
        assert!(is_command_shape(&ff60));
        assert!(!is_command_shape(&ff59));
        assert!(!is_command_shape(&ff13));
        assert_eq!(sim::FF60, &ff60[..]);
    }
}
