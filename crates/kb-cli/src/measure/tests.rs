//! The whole measurement against a stand-in keyboard and an owner who does
//! what the screen says. No keyboard, no window, no waiting.

use super::events::{Seen, Shortcut, Way, What};
use super::plan::*;
use super::store::Backup;
use anyhow::{bail, Result};
use kb_core::keymap::LayerMap;
use kb_protocol::sonix::keymap::KeyAction;
use std::collections::VecDeque;
use std::time::Duration;

/// The LEDs of the five keys on the AK980 PRO.
fn led(id: &str) -> Option<u8> {
    kb_devices::reference().unwrap().geometry.as_ref().unwrap().keys.iter().find(|k| k.id == id).map(|k| k.led)
}

struct Fake {
    now: Duration,
    said: Vec<String>,
    inbox: VecDeque<Heard>,
    /// Every layer written, in order; the last is on the keyboard.
    written: Vec<LayerMap>,
    link: Link,
    listening: bool,
    open: Option<(Way, String)>,
    saves: usize,
    idle: u32,
    /// What this keyboard does not pass on.
    deaf_to: Vec<&'static str>,
    /// Happens once that many things were said, instead of what was asked.
    end_at: Option<(usize, Heard)>,
    panic_at: Option<usize>,
    fail_writes: u32,
    /// The yes/no question answered with no.
    no_to: Option<&'static str>,
}

impl Fake {
    fn new() -> Self {
        Self {
            now: Duration::ZERO,
            said: Vec::new(),
            inbox: VecDeque::new(),
            written: Vec::new(),
            link: Link::Cable,
            listening: false,
            open: None,
            saves: 0,
            idle: 0,
            deaf_to: Vec::new(),
            end_at: None,
            panic_at: None,
            fail_writes: 0,
            no_to: None,
        }
    }

    fn device(&self) -> String {
        match self.link {
            Link::Cable => "0C45:8009 MI_00 COL02",
            Link::Receiver => "0C45:FEFE MI_00 COL02",
            Link::Bluetooth => "0C45:FEFE COL02 BT",
        }
        .into()
    }

    fn see(&mut self, what: What) {
        if self.listening {
            let ms = self.now.as_millis() as u64;
            self.inbox.push_back(Heard::Seen(Seen { ms, what }));
            self.now += Duration::from_millis(40);
        }
    }

    fn line(&mut self, l: &str) {
        self.inbox.push_back(Heard::Line(l.into()));
    }

    fn opened(&mut self, way: Way, program: String) {
        self.open = None;
        let in_front = way != Way::Code;
        self.see(What::Opened { way, program, in_front, front: "x.exe".into(), after_ms: 300 });
    }

    /// Press one of the five keys, as the keyboard now has it.
    fn press(&mut self, key: &TestKey, held: Duration) {
        let action = self.written.last().and_then(|layer| layer.get(&led(key.id).unwrap())).copied();
        let test = action == key.action().ok();
        if test && self.deaf_to.contains(&key.sends) {
            return;
        }
        let from = self.device();
        match action {
            Some(KeyAction::Consumer(code)) => {
                let [lo, hi] = code.to_le_bytes();
                let bytes = format!("03 {lo:02x} {hi:02x}");
                self.see(What::Media { from: from.clone(), bytes, codes: Some(vec![code]) });
                if let Some((way @ (Way::Code | Way::Own), program)) = self.open.clone() {
                    self.opened(way, program);
                }
                self.now += held;
                self.see(What::Media { from, bytes: "03 00 00".into(), codes: Some(vec![]) });
            }
            _ if test => {
                let base = key.sends.rsplit('+').next().unwrap();
                self.see(What::Shortcut { shortcut: key.sends.into() });
                self.see(What::Key { from: from.clone(), key: base.into(), down: true });
                self.now += held;
                self.see(What::Key { from: from.clone(), key: base.into(), down: true });
                self.see(What::Key { from, key: base.into(), down: false });
                if let Some((Way::Shortcut, program)) = self.open.clone() {
                    self.opened(Way::Shortcut, program);
                }
            }
            _ => {
                let own = key.cap.replace("Num ", "num");
                self.see(What::Key { from: from.clone(), key: own.clone(), down: true });
                self.see(What::Key { from, key: own, down: false });
            }
        }
    }

    /// The owner reads `text` and does it.
    fn obey(&mut self, text: &str) {
        let named = || KEYS.iter().find(|k| text.contains(&format!("{} tuşu", k.cap))).unwrap();
        let short = Duration::from_millis(80);
        if self.no_to.is_some_and(|no| text.contains(no)) {
            self.line("h");
        } else if text.contains("3 kez basın.") && !text.contains("Enter") {
            for _ in 0..3 {
                self.press(named(), short);
            }
        } else if text.contains("2 saniye basılı") {
            self.press(named(), Duration::from_secs(2));
        } else if text.contains("e yazıp Enter") || text.contains("(e/h)") {
            self.line("e");
        } else if text.contains("tarayıcınızı açın") {
            self.see(What::Front { program: "msedge.exe".into() });
            self.press(named(), short);
            self.see(What::Front { program: "WindowsTerminal.exe".into() });
            self.line("");
        } else if text.contains("3 kez, Num *") {
            self.see(What::Lock { locked: text.contains("Win + L") });
            for key in [CODE, SHORTCUT, CODE, SHORTCUT, CODE, SHORTCUT] {
                self.press(key, short);
            }
            self.see(What::Lock { locked: false });
            self.line("");
        } else if text.contains("(olduysa e") {
            self.line("h");
        } else if text.contains("── 2.4 GHz ──\n") {
            self.link = Link::Receiver;
            self.line("");
        } else if text.contains("── Bluetooth ──\n") {
            self.link = Link::Bluetooth;
            self.line("");
        } else if text.contains("kabloyu takın") {
            self.link = Link::Cable;
        } else if text.contains("Son denetim") {
            for key in &KEYS {
                self.press(key, short);
            }
            // Their own characters landed in the terminal's line.
            self.line("+.-*/");
        } else if text.contains("Enter'a basın") {
            self.line("");
        }
    }
}

impl World for Fake {
    fn next(&mut self, wait: Duration) -> Option<Heard> {
        if let Some(h) = self.inbox.pop_front() {
            self.idle = 0;
            self.now += Duration::from_millis(1);
            return Some(h);
        }
        self.now += wait;
        self.idle += 1;
        assert!(self.idle < 5_000, "waits for ever after: {:?}", self.said.last());
        None
    }

    fn clock(&self) -> Duration {
        self.now
    }

    fn say(&mut self, text: &str) {
        self.said.push(text.into());
        let n = self.said.len();
        if self.panic_at == Some(n) {
            panic!("a bug in a step (the test's own)");
        }
        let ends = self.end_at.take_if(|(at, _)| *at == n);
        // The cable is put in all the same: nothing else would end the wait.
        if ends.is_none() || text.contains("kabloyu takın") {
            self.obey(text);
        }
        if let Some((_, how)) = ends {
            self.inbox.push_front(how);
        }
    }

    fn write_base(&mut self, layer: &LayerMap) -> Result<()> {
        assert_eq!(self.link, Link::Cable, "written over the cable only");
        if self.fail_writes > 0 {
            self.fail_writes -= 1;
            bail!("sağlama toplamı tutmadı");
        }
        self.written.push(layer.clone());
        Ok(())
    }

    fn connected(&mut self, link: Link) -> bool {
        self.link == link
    }

    fn reach(&mut self, link: Link) -> (Option<u16>, Option<u16>) {
        (Some(if link == Link::Cable { 0x65 } else { 0xFF }), Some(0x33C))
    }

    fn link_of(&self, from: &str) -> Option<Link> {
        Some(match from {
            f if f.ends_with(" BT") => Link::Bluetooth,
            f if f.starts_with("0C45:8009") => Link::Cable,
            _ => Link::Receiver,
        })
    }

    fn start_probe(&mut self) -> Result<()> {
        self.listening = true;
        let shortcuts = shortcuts().map(|s| Shortcut { shortcut: s.into(), taken: true }).collect();
        self.see(What::Ready { shortcuts, own: true });
        Ok(())
    }

    fn stop_probe(&mut self) {
        self.listening = false;
    }

    fn ask_probe(&mut self, order: &str) {
        let words: Vec<&str> = order.split(' ').collect();
        self.open = match words[..] {
            ["open", "off"] => None,
            ["open", way, program] => Some((Way::parse(way).unwrap(), program.into())),
            _ => panic!("{order}"),
        };
    }

    fn save(&mut self, outcome: &Outcome) {
        serde_json::to_string(outcome).unwrap();
        self.saves += 1;
    }
}

fn outcome() -> Outcome {
    Outcome::new("now".into(), "AJAZZ AK980 PRO".into(), "0x0106".into())
}

/// The owner has Caps Lock off and Num + on Win+L.
fn own() -> LayerMap {
    LayerMap::from([
        (led("caps").unwrap(), KeyAction::Disabled),
        (led("kp-plus").unwrap(), KeyAction::Key { mods: 8, code: 0x0F }),
    ])
}

fn go(mut fake: Fake) -> (Fake, Outcome) {
    let own = own();
    let backup = Backup::new("ajazz-ak980-pro", "now", None, &own).unwrap();
    let mut out = outcome();
    measure(&mut fake, &mut out, &backup, &test_layer(&own, led).unwrap()).unwrap();
    (fake, out)
}

#[test]
fn the_test_keys_go_on_top_of_the_owners() {
    let test = test_layer(&own(), led).unwrap();
    assert_eq!(test.len(), 6);
    assert_eq!(test[&led("caps").unwrap()], KeyAction::Disabled);
    assert_eq!(test[&led("kp-plus").unwrap()], KeyAction::Consumer(0x1D0));
    assert_eq!(test[&led("kp-star").unwrap()].encode().unwrap(), [0x02, 0x07, 0x41, 0x00]);
    assert!(test_layer(&own(), |_| None).is_err(), "a keyboard without a number pad");
    assert_eq!(shortcuts().collect::<Vec<_>>(), ["ctrl+alt+shift+f8", "f20"]);
}

#[test]
fn a_whole_measurement() {
    let (fake, out) = go(Fake::new());
    assert_eq!(out.ended, "done", "{:?}", fake.said);
    assert_eq!(fake.written.len(), 2);
    assert_eq!(fake.written[1], own());
    assert_eq!(out.restored, Restored { written: true, tries: 1, checked_by_presses: Some(true) });
    let of = |measure: &'static str| out.steps.iter().filter(move |s| s.measure == measure);
    assert_eq!(of("M1").count(), 15, "five keys on three connections");
    for s in of("M1") {
        assert_eq!((s.keys[0].presses, s.keys[0].releases), (3, 3), "{s:?}");
    }
    assert_eq!(of("M2").count(), 2);
    for s in of("M2") {
        assert_eq!(s.keys[0].presses, 1, "{s:?}");
        assert!(s.keys[0].longest_hold_ms >= 2_000, "{s:?}");
    }
    assert_eq!(of("M4").count(), 2);
    assert_eq!(of("M5").filter(|s| s.opened.is_some() && s.in_front.contains("msedge.exe")).count(), 4);
    let locked = of("M6").next().unwrap();
    assert!(locked.keys.iter().all(|t| (t.presses, t.while_locked) == (3, 3)), "{locked:?}");
    assert_eq!((of("M3").count(), of("M7").count(), out.reach.len()), (2, 2, 3));
    assert_eq!(of("look").count(), 6, "the colours and the picture on three connections");
    assert!(
        out.verdict.iter().any(|l| l.contains("ekran resmi") && l.contains("Bluetooth görünüyor")),
        "{:?}",
        out.verdict
    );
    assert!(out.verdict.last().unwrap().contains("birinci yol"), "{:?}", out.verdict);
    assert!(fake.saves > 20, "kept after every step");
}

#[test]
fn a_code_that_never_comes_is_said_and_decides() {
    let (fake, out) = go(Fake { deaf_to: vec!["media:0x1d0", "f20"], ..Fake::new() });
    assert_eq!(out.ended, "done");
    assert!(fake.said.iter().any(|t| t.contains("Hiçbir şey gelmedi")));
    assert!(out.verdict[0].contains("Kablo GELMEDİ"), "{:?}", out.verdict);
    assert!(out.verdict.last().unwrap().contains("ikinci yol"), "{:?}", out.verdict);
    assert_eq!(fake.written.last(), Some(&own()));
}

/// Without a picture of the owner's own there is nothing to compare, and
/// nothing is written to have one.
#[test]
fn no_saved_colours_no_questions_about_them() {
    let mut fake = Fake::new();
    fake.no_to = Some("tek tek seçip");
    let (fake, out) = go(fake);
    let looks: Vec<_> = out.steps.iter().filter(|s| s.measure == "look").map(|s| (s.what, s.link)).collect();
    assert_eq!(looks.iter().filter(|(what, _)| *what == "key colours").count(), 1, "{looks:?}");
    assert_eq!(looks.iter().filter(|(what, _)| *what == "screen picture").count(), 3, "{looks:?}");
    assert_eq!(fake.written.len(), 2, "the test keys and the owner's, nothing else");
}

/// Ctrl+C, the window closed, or the probe gone, after each thing said: the
/// owner's keys are the last thing written whenever the cable is in or can
/// be waited for, and never thought to be back when they are not.
#[test]
fn stopped_anywhere_the_keys_come_back() {
    let said = go(Fake::new()).0.said.len();
    for how in [Heard::Stop, Heard::Closing, Heard::ProbeGone] {
        for n in 1..=said {
            let (fake, out) = go(Fake { end_at: Some((n, how.clone())), ..Fake::new() });
            let back = fake.written.last() == Some(&own());
            assert_eq!(out.restored.written, back, "{how:?} after {n}: {:?}", fake.said);
            if how != Heard::Closing || fake.link == Link::Cable {
                assert!(back, "{how:?} after {n}: {:?}", fake.said);
            }
        }
    }
}

#[test]
fn a_bug_in_a_step_still_puts_the_keys_back() {
    for n in [1, 4, 20, 60] {
        let (fake, out) = go(Fake { panic_at: Some(n), ..Fake::new() });
        assert!(out.ended.contains("beklenmeyen"), "{}", out.ended);
        assert_eq!(fake.written.last(), Some(&own()));
        assert!(out.restored.written);
    }
}

#[test]
fn a_failed_write_is_not_the_end() {
    // The test layer fails, then the way back twice.
    let (fake, out) = go(Fake { fail_writes: 3, ..Fake::new() });
    assert!(out.ended.contains("yazılamadı"), "{}", out.ended);
    assert_eq!(out.restored, Restored { written: true, tries: 3, checked_by_presses: None });
    assert_eq!(fake.written, [own()]);
}

/// The way back seemed to work, but the keys still send the test codes.
#[test]
fn keys_that_did_not_come_back_are_written_again() {
    let own = own();
    let mut out = outcome();
    out.restored = Restored { written: true, tries: 1, checked_by_presses: None };
    let mut fake = Fake { listening: true, written: vec![test_layer(&own, led).unwrap()], ..Fake::new() };
    check_back(&mut fake, &mut out, &own);
    assert_eq!(fake.written.last(), Some(&own));
    assert_eq!(out.restored, Restored { written: true, tries: 2, checked_by_presses: Some(true) });
}

/// Leaving with the test codes still on the keys takes asking twice.
#[test]
fn one_more_ctrl_c_does_not_leave_the_keys() {
    let own = own();
    let mut fake = Fake { link: Link::Bluetooth, inbox: [Heard::Stop].into(), ..Fake::new() };
    assert!(put_back(&mut fake, &own, false).written);
    assert!(fake.said.iter().any(|t| t.contains("bir daha Ctrl + C")));
    let mut fake = Fake { link: Link::Bluetooth, inbox: [Heard::Stop, Heard::Stop].into(), ..Fake::new() };
    assert_eq!(put_back(&mut fake, &own, false), Restored::default());
    assert!(fake.written.is_empty());
}

#[test]
fn a_press_by_another_connection_does_not_count() {
    let (mut fake, mut out) = (Fake::new(), outcome());
    let mut run = Run::new(&mut fake, &mut out);
    let mut step = StepRecord { link: Some(Link::Receiver), keys: vec![Tally::new(CODE, 3)], ..Default::default() };
    let seen = |from: &str| Seen {
        ms: 1,
        what: What::Media { from: from.into(), bytes: String::new(), codes: Some(vec![0x1D0]) },
    };
    assert_eq!(run.note(&mut step, seen("0C45:8009 MI_00 COL02")), None);
    assert_eq!(run.note(&mut step, seen("0C45:FEFE MI_00 COL02")), Some("kp-plus"));
}

#[test]
fn a_held_key_is_one_press() {
    let mut t = Tally::new(CODE, 1);
    let media = |ms, codes: &[u16]| Seen {
        ms,
        what: What::Media { from: String::new(), bytes: String::new(), codes: Some(codes.to_vec()) },
    };
    assert!(t.take(&media(100, &[0x1D0]), false));
    assert!(!t.take(&media(600, &[0x1D0]), false));
    assert!(!t.take(&media(2_100, &[]), false));
    assert_eq!((t.presses, t.repeats, t.releases, t.longest_hold_ms), (1, 1, 1, 2_000));
    // Volume up is not the measurement's.
    assert!(!t.take(&media(3_000, &[0xE9]), false));
    assert_eq!(t.presses, 1);
}
