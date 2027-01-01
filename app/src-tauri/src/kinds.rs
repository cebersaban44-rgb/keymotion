//! What a keyboard of a family Keymotion knows and doesn't drive yet says
//! about itself (`kb_core::UnknownKeyboard::speaks`): asked once, when its
//! owner presses "Send keyboard details", for the support request they then
//! read and send themselves.
//!
//! Only questions go out, and each passes its family's own guard
//! (`kb_core::shinetek`, `kb_core::spark`). The text holds what the keyboard
//! is, its light and, where it tells, where its keys are; never its serial
//! number (`kb_core::spark` blanks it where a report comes in), a profile's
//! name, a macro or what its owner set on a key: those are not asked for.

use kb_core::shinetek::{self, Keyboard, Link, Status};
use kb_core::spark::{Spark, SparkError};
use std::time::{Duration, Instant};

/// More reports than this are not kept: the keyboard also sends some by
/// itself.
const MAX_REPORTS: usize = 16;

/// A [`shinetek::Port`] that keeps the reports that came in.
struct Recorder<P> {
    port: P,
    reports: std::rc::Rc<std::cell::RefCell<Vec<Vec<u8>>>>,
}

impl<P: shinetek::Port> shinetek::Port for Recorder<P> {
    fn write(&mut self, wire: &[u8]) -> shinetek::Result<usize> {
        self.port.write(wire)
    }

    fn read(&mut self, timeout: Duration) -> shinetek::Result<Option<Vec<u8>>> {
        let report = self.port.read(timeout)?;
        let mut kept = self.reports.borrow_mut();
        if let Some(r) = report.as_ref().filter(|r| !kept.contains(r)) {
            if kept.len() < MAX_REPORTS {
                kept.push(r.clone());
            }
        }
        Ok(report)
    }

    fn version_report(&mut self) -> shinetek::Result<Vec<u8>> {
        self.port.version_report()
    }

    fn now(&self) -> Instant {
        self.port.now()
    }

    fn pause(&mut self, time: Duration) {
        self.port.pause(time);
    }
}

/// Ask a Shinetek keyboard for its status (`0E`) and, when it answered as
/// the keyboard it is listed as and on the cable, for the colours its keys
/// show (`12`). One that gives no ids is not asked for more.
pub fn ask_shinetek<P: shinetek::Port>(port: P, board: shinetek::Board) -> String {
    let reports = std::rc::Rc::default();
    let mut k = Keyboard::new(Recorder { port, reports: std::rc::Rc::clone(&reports) }, board);
    let mut text = match k.status() {
        Ok(s) => {
            let colors = if s.ids.is_some() && s.link == Link::Cable {
                match k.colors() {
                    Ok(c) => format!("the colors of {} keys were read (12)", c.len()),
                    Err(e) => format!("colors not read: {e}"),
                }
            } else {
                "colors not asked for".into()
            };
            format!("{}; {colors}", status_words(&s))
        }
        Err(e) => format!("no status (0E): {e}"),
    };
    add_reports(&mut text, &reports.borrow());
    text
}

fn status_words(s: &Status) -> String {
    let or = |v: Option<String>| v.unwrap_or_else(|| "not told".into());
    format!(
        "status (0E): battery {}, link {:?}, charge {}, ids {}, firmware {}",
        or(s.battery.map(|b| format!("{b} %"))),
        s.link,
        s.charge,
        or(s.ids.map(|(vid, pid)| format!("{vid:04X}:{pid:04X}"))),
        or(s.firmware.map(kb_devices::firmware_text)),
    )
}

/// Ask a SparkLink keyboard what it is and for its drawing, its factory keys
/// and its light ([`Spark::read_board`]: 25 questions with those `opened` has
/// asked). A mouse or a keyboard in its bootloader is asked nothing after
/// `01 02`. `Err`: the channel was not opened, and nothing was sent.
pub fn ask_spark(opened: Result<Spark, SparkError>) -> Result<String, String> {
    let mut k = match opened {
        Ok(k) => k,
        Err(e @ SparkError::Channel(_)) => return Err(e.to_string()),
        Err(e) => return Ok(format!("not asked further: {e}")),
    };
    let (info, features) = (k.info().clone(), k.features());
    let mut text = format!(
        "protocol {}, board {:08X}, firmware {} ({}), board version {}, magnetic {}, knob {}, screen {}, wireless {}",
        k.protocol(),
        info.board,
        info.firmware,
        info.built,
        info.board_version,
        features.magnetic(),
        features.knob(),
        features.screen(),
        features.wireless(),
    );
    match k.read_board() {
        Ok(b) => {
            let keys = b.places.iter().flatten().flatten().filter(|p| p.shape.is_key()).count();
            text.push_str(&format!("; {keys} keys, {} profiles, {:?}", b.profiles, b.system));
        }
        Err(e) => text.push_str(&format!("; not all of it was read: {e}")),
    }
    // Also what came before an error: an answer that makes no sense to this
    // version is the one to look at.
    add_reports(&mut text, k.replies());
    let w = k.watch();
    if w.foreign > 0 || w.notices > 0 || w.profile_changes > 0 {
        text.push_str(&format!(
            "  reports nobody here asked for: {} of other programs, {} notices, {} profile changes\n",
            w.foreign, w.notices, w.profile_changes
        ));
    }
    Ok(text)
}

/// The reports as they came, without the zeros at their end.
fn add_reports(text: &mut String, reports: &[Vec<u8>]) {
    text.push('\n');
    for r in reports {
        let end = r.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
        let hex: String = r[..end].iter().map(|b| format!("{b:02X}")).collect();
        text.push_str(&format!("  {hex}\n"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kb_core::shinetek::sim::Sim as Shinetek;
    use kb_core::spark::sim::Sim as SparkLink;

    #[test]
    fn a_shinetek_keyboard_is_asked_two_things_and_told_nothing() {
        let sim = Shinetek::ak820_max();
        let text = ask_shinetek(sim.port(), shinetek::Board::Ak820Max);
        assert!(text.contains("ids 1A2C:A036, firmware 0.37"), "{text}");
        assert!(text.contains("the colors of 82 keys were read"), "{text}");
        assert!(text.lines().nth(1).is_some_and(|l| l.starts_with("  AA55CC330E")), "{text}");
        let s = sim.state();
        let asked: Vec<u8> = s.packets.iter().map(|p| p[5]).collect();
        assert!(!asked.is_empty() && asked.iter().all(|c| [0x0E, 0x12].contains(c)), "{asked:02X?}");
        drop(s);
        // One whose status stops before its ids: the status alone.
        let old = Shinetek::ak820_max_old();
        let text = ask_shinetek(old.port(), shinetek::Board::Ak820Max);
        assert!(text.contains("ids not told") && text.contains("colors not asked for"), "{text}");
        assert!(old.state().packets.iter().all(|p| p[5] == 0x0E));
        // One that answers as another keyboard, and one that doesn't answer.
        for faults in [
            shinetek::sim::Faults { ids: Some((0x1A2C, 0xA143)), ..Default::default() },
            shinetek::sim::Faults { silent: true, ..Default::default() },
        ] {
            let sim = Shinetek::ak820_max().with_faults(faults);
            let text = ask_shinetek(sim.port(), shinetek::Board::Ak820Max);
            assert!(text.starts_with("no status (0E): "), "{text}");
            assert!(sim.state().packets.iter().all(|p| p[5] == 0x0E));
        }
    }

    #[test]
    fn a_sparklink_keyboard_tells_its_drawing_and_keeps_its_serial_number() {
        let sim = SparkLink::ak820_v2();
        let text = ask_spark(sim.open()).unwrap();
        assert!(text.contains("magnetic true, knob true") && text.contains(" keys, 4 profiles"), "{text}");
        assert_eq!(text.lines().filter(|l| l.starts_with("  0")).count(), 25, "{text}");
        let hex = |s: &str| -> String { s.bytes().map(|b| format!("{b:02X}")).collect() };
        // Neither the serial number nor a profile's name, as text or bytes.
        for secret in ["SERIALNUMBER", "Oyun"] {
            assert!(!text.contains(secret) && !text.contains(&hex(secret)), "{secret}: {text}");
        }
        for r in &sim.state().requests {
            let (group, command) = (r[0], r[1]);
            assert!(
                matches!((group, command), (1, 1..=3) | (2, 3 | 4 | 8 | 0x0A | 0x0B) | (3, 5 | 6) | (5, 1)),
                "{group:02X} {command:02X} was asked"
            );
            assert!((group, command, r[2]) != (2, 3, 3), "a profile's name");
        }
    }

    #[test]
    fn a_mouse_and_a_bootloader_are_left_alone() {
        for (kind, bootloader) in [(2, false), (1, true)] {
            let sim = SparkLink::ak980_max();
            {
                let mut s = sim.state();
                (s.kind, s.bootloader) = (kind, bootloader);
            }
            let text = ask_spark(sim.open()).unwrap();
            assert!(text.starts_with("not asked further: "), "{text}");
            assert_eq!(sim.state().requests.len(), 2, "who are you, and no more");
        }
    }

    #[test]
    fn a_drawing_that_makes_no_sense_is_in_the_text_as_it_came() {
        let sim = SparkLink::ak820_v2();
        sim.state().places.fill(0);
        let text = ask_spark(sim.open()).unwrap();
        assert!(text.contains("; not all of it was read: "), "{text}");
        // The rows of the drawing are the last of them.
        let came: Vec<&str> = text.lines().filter(|l| l.starts_with("  0")).collect();
        assert_eq!(came.len(), sim.state().requests.len(), "{text}");
        assert!(came.last().is_some_and(|l| l.starts_with("  0305")), "{text}");
        assert!(!text.contains("SERIALNUMBER") && !text.contains("53455249414C"), "{text}");
    }

    #[test]
    fn a_channel_that_was_not_opened_says_so() {
        let refused = ask_spark(Err(SparkError::Channel("not its command channel".into())));
        assert!(refused.is_err_and(|e| e.contains("not its command channel")));
    }
}
