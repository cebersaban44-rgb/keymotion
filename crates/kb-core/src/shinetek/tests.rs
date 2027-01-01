//! The driver against the simulated keyboards.

use super::channel::{command_board, fits};
use super::sim::{Faults, Sim, FF01_COMMAND, FF02_COMMAND, UNASKED_EVERY};
use super::*;
use kb_devices::Protocol;
use kb_protocol::shinetek::{cmd, table, FN_KEY, VID};
use kb_transport::hid::{Bus, HidInterface};

fn connect(sim: &Sim) -> Keyboard {
    sim.open()
}

/// Whether its live mode is open, and the light behind it.
fn live_and_light(sim: &Sim) -> (bool, Light) {
    let s = sim.state();
    (s.live, s.light)
}

/// A folder of its own for the notes of one keyboard, gone with it.
struct Notes(std::path::PathBuf);

impl Notes {
    fn new() -> Self {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let n = COUNT.fetch_add(1, Ordering::Relaxed);
        Self(std::env::temp_dir().join(format!("keymotion-shinetek-{}-{n}", std::process::id())))
    }

    fn journal(&self) -> Journal {
        Journal::at(self.0.join("keyboard.json"))
    }

    fn open(&self, sim: &Sim) -> Keyboard {
        sim.open_with(self.journal())
    }

    fn left(&self) -> Option<LeftOpen> {
        self.journal().read()
    }
}

impl Drop for Notes {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn both() -> [Sim; 2] {
    [Sim::ak820_max(), Sim::ak108_v2()]
}

fn blue() -> Light {
    Light { effect: 4, brightness: 3, speed: 2, reversed: false, color: 2 }
}

#[test]
fn only_the_command_collection_of_a_known_board_opens() {
    for (sim, page) in
        [(Sim::ak820_max(), 0xFF02), (Sim::ak820_max_old(), 0xFF02), (Sim::ak108_v2(), 0xFF02), (Sim::ak820(), 0xFF01)]
    {
        let board = sim.state().board;
        let all = sim.interfaces();
        let opens: Vec<_> = all.iter().filter(|(i, _)| command_board(i).is_ok()).collect();
        assert_eq!(opens.len(), 1, "{board:?}");
        let (command, desc) = opens[0];
        assert_eq!((command.usage_page, command_board(command).unwrap()), (page, board));
        assert!(fits(board, desc));
        // No other collection has the layout either.
        assert_eq!(all.iter().filter(|(_, d)| fits(board, d)).count(), 1, "{board:?}");
        // The channel's limit from the descriptor is the packets' length.
        assert_eq!(kb_transport::descriptor::output_limit(desc), board.dialect().wire_len());

        let changed = |change: fn(&mut HidInterface)| {
            let mut i = command.clone();
            change(&mut i);
            command_board(&i)
        };
        // A sister board (AK820 V2), the receiver, another vendor.
        assert!(changed(|i| i.pid = 0xA128).is_err());
        assert!(changed(|i| i.pid = 0x8FFF).is_err());
        assert!(changed(|i| i.vid = 0x0C45).is_err());
        assert!(changed(|i| i.bus = Bus::Bluetooth).is_err());
        // No name, or only the one Windows kept: a bootloader looks so.
        assert!(changed(|i| i.product = None).is_err());
        assert!(changed(|i| i.product = Some("  ".into())).is_err());
        assert!(changed(|i| i.product_stored = true).is_err());
    }
}

#[test]
fn the_layouts_of_other_families_do_not_fit() {
    // "AA" (FF68) has the FF02 boards' sizes: there only the usage page
    // tells them apart, which is why it is looked at first.
    let aa: Vec<u8> =
        "06 68 FF 09 61 A1 01 09 62 15 00 26 FF 00 75 08 95 40 81 02 09 63 15 00 26 FF 00 75 08 95 40 91 \
                       02 C0"
            .split_whitespace()
            .map(|b| u8::from_str_radix(b, 16).unwrap())
            .collect();
    assert!(fits(Board::Ak820Max, &aa));
    assert!(crate::shape::is_aa_command_shape(FF02_COMMAND));
    assert!(!fits(Board::Ak820, FF02_COMMAND) && !fits(Board::Ak820Max, FF01_COMMAND));
    // Another report ID is another board.
    let mut other = FF01_COMMAND.to_vec();
    other[8] = 0x06;
    assert!(!fits(Board::Ak820, &other));
}

#[test]
fn the_status_is_read_and_nothing_else_is_sent() {
    for sim in both() {
        let mut kb = connect(&sim);
        assert_eq!((kb.last_status(), kb.shown()), (None, None));
        let s = kb.status().unwrap();
        assert_eq!((s.battery, s.link, s.event), (Some(100), Link::Cable, Event::None));
        assert_eq!(s.ids, Some((VID, sim.state().board.pid())));
        assert_eq!(s.firmware, Some(sim.state().firmware));
        // Its light isn't known from that: the maker's page doesn't take it
        // for the running one either.
        assert_eq!(kb.shown(), None);
        assert_eq!(sim.state().packets.len(), 1);
    }
    // Firmware that says less is still this keyboard.
    let old = Sim::ak820_max_old();
    let s = connect(&old).status().unwrap();
    assert_eq!((s.battery, s.ids, s.firmware), (Some(100), None, None));
}

#[test]
fn a_silent_keyboard_is_never_written_to() {
    for sim in both() {
        let sim = sim.with_faults(Faults { silent: true, ..Faults::default() });
        let mut kb = connect(&sim);
        assert!(matches!(kb.status(), Err(StError::NoAnswer)));
        assert!(matches!(kb.set_light(blue()), Err(StError::NoAnswer)));
        assert!(matches!(kb.open_live(blue()), Err(StError::NoAnswer)));
        assert!(matches!(kb.paint(&[]), Err(StError::NoAnswer)));
        assert!(matches!(kb.assign_key(0x4E, 0x48), Err(StError::NoAnswer)));
        assert!(matches!(kb.colors(), Err(StError::NoAnswer)));
        let s = sim.state();
        assert_eq!(s.sent(cmd::STATUS), s.packets.len(), "only the question was asked");
        assert_eq!(s.packets.len(), 6 * STATUS_ATTEMPTS);
    }
    // One that wakes up slowly answers the third time.
    let sim = Sim::ak820_max().with_faults(Faults { slow_start: 2, ..Faults::default() });
    assert!(connect(&sim).status().is_ok());
}

#[test]
fn a_keyboard_that_says_it_is_another_one_is_never_written_to() {
    // The AK108 V2's ids, and those of a sister board, behind the AK820
    // MAX's USB ids.
    for ids in [(VID, 0xA143), (VID, 0xA034), (0x0C45, 0xA036)] {
        let sim = Sim::ak820_max().with_faults(Faults { ids: Some(ids), ..Faults::default() });
        let mut kb = connect(&sim);
        let other = |r: Result<()>| assert!(matches!(r, Err(StError::OtherKeyboard { vid, pid }) if (vid, pid) == ids));
        other(kb.set_light(blue()));
        other(kb.set_light(blue()));
        other(kb.status().map(|_| ()));
        other(kb.listen(UNASKED_EVERY).map(|_| ()));
        assert_eq!(sim.state().packets.len(), 1);
        // It also says so unasked.
        let mut kb = connect(&sim);
        other(kb.listen(UNASKED_EVERY).map(|_| ()));
        assert_eq!(sim.state().packets.len(), 1);
    }
}

#[test]
fn nothing_is_written_off_the_cable() {
    for (byte, link) in [(1, Link::Receiver), (0, Link::Away), (2, Link::Other(2))] {
        let sim = Sim::ak820_max();
        sim.state().link = byte;
        let mut kb = connect(&sim);
        assert!(kb.status().is_ok());
        assert!(matches!(kb.set_light(blue()), Err(StError::NotOnCable(l)) if l == link));
        assert!(matches!(kb.colors(), Err(StError::NotOnCable(_))));
        let s = sim.state();
        assert_eq!(s.sent(cmd::STATUS), s.packets.len());
    }
}

#[test]
fn the_keyboard_is_asked_again_when_its_answer_is_old() {
    let sim = Sim::ak820_max();
    let mut kb = connect(&sim);
    let sent = |c: u8| sim.state().sent(c);
    kb.set_light(blue()).unwrap();
    assert_eq!((sent(cmd::STATUS), sent(cmd::EFFECT)), (1, 1));
    // Still fresh.
    kb.set_light(Light::FACTORY).unwrap();
    assert_eq!(sent(cmd::STATUS), 1);
    sim.wait(FRESH + Duration::from_millis(1));
    kb.set_light(blue()).unwrap();
    assert_eq!(sent(cmd::STATUS), 2);
    // Gone since: no light is sent after it.
    sim.wait(FRESH + Duration::from_millis(1));
    sim.state().faults.silent = true;
    let effects = sent(cmd::EFFECT);
    assert!(matches!(kb.set_light(blue()), Err(StError::NoAnswer)));
    assert_eq!(sent(cmd::EFFECT), effects);
}

#[test]
fn a_light_is_set_and_known_afterwards() {
    for sim in both() {
        let mut kb = connect(&sim);
        kb.set_light(blue()).unwrap();
        assert_eq!(sim.state().light, blue());
        assert_eq!(kb.shown(), Some(Shown::Effect(blue())));
        // As often as the board's own tool sends it.
        assert_eq!(sim.state().sent(cmd::EFFECT), usize::from(kb.board().repeats()));
        // What no menu has goes nowhere.
        let packets = sim.state().packets.len();
        assert!(matches!(kb.set_light(Light { effect: 21, ..blue() }), Err(StError::Invalid(_))));
        assert!(matches!(kb.set_light(Light { brightness: 0, ..blue() }), Err(StError::Invalid(_))));
        assert_eq!(sim.state().packets.len(), packets);
    }
}

#[test]
fn the_running_light_is_learned_without_a_write() {
    let sim = Sim::ak820_max();
    let mut kb = connect(&sim);
    assert_eq!(kb.listen(Duration::from_secs(10)).unwrap(), None, "nobody pressed anything");
    let light = Light { effect: 3, brightness: 2, speed: 5, reversed: true, color: 6 };
    sim.state().press_light_keys(light);
    assert_eq!(kb.listen(Duration::from_secs(10)).unwrap(), Some(Shown::Effect(light)));
    assert_eq!(kb.shown(), Some(Shown::Effect(light)));
    assert!(sim.state().packets.is_empty());
    // Set again, it is the same light.
    kb.set_light(light).unwrap();
    assert_eq!(sim.state().light, light);
    // Pressed while nobody listens: noticed before the next write.
    sim.state().press_light_keys(blue());
    kb.assign_key(0x4E, 0x48).unwrap();
    assert_eq!(kb.shown(), Some(Shown::Effect(blue())));
    // The AK108 V2 sends such a report too, maybe: nobody showed what is in
    // it, so nobody listens, and it changes nothing.
    let sim = Sim::ak108_v2();
    sim.state().press_light_keys(blue());
    let mut kb = connect(&sim);
    assert!(matches!(kb.listen(Duration::from_secs(1)), Err(StError::Invalid(CodecError::Unsupported(_)))));
    kb.status().unwrap();
    assert_eq!(kb.shown(), None);
}

#[test]
fn a_frame_shows_until_the_live_mode_is_closed() {
    for sim in both() {
        let notes = Notes::new();
        // Not before the live mode is open.
        assert!(matches!(notes.open(&sim).frame(&[]), Err(StError::Blocked(Blocked::Order(..)))));
        let mut kb = notes.open(&sim);
        kb.open_live(blue()).unwrap();
        assert!(kb.is_live() && sim.state().live);
        assert_eq!(notes.left(), Some(LeftOpen::Live(blue())), "noted down while it is open");
        let asked = sim.state().sent(cmd::STATUS);
        let began = kb.port.now();
        for i in 0..100u8 {
            kb.frame(&[(15, [i, 0, 0]), (101, [0, i, 255])]).unwrap();
        }
        let took = kb.port.now() - began;
        assert!(took >= FRAME_INTERVAL * 99, "at most 20 a second: {took:?}");
        {
            let s = sim.state();
            assert_eq!((s.frames, s.frame[15], s.frame[101]), (100, [99, 0, 0], [0, 99, 254]));
            assert_eq!(s.frame.iter().filter(|&&c| c != [0; 3]).count(), 2);
            assert_eq!((s.table, s.paint), (None, [[0; 3]; 108]), "nothing was stored");
            // It was asked now and then whether it is still there.
            let asked = s.sent(cmd::STATUS) - asked;
            assert!((1..=4).contains(&asked), "{asked}");
        }
        // It does not end by itself.
        sim.wait(Duration::from_secs(60));
        assert!(sim.state().live);
        kb.close_live().unwrap();
        assert!(!kb.is_live());
        assert_eq!(live_and_light(&sim), (false, blue()));
        assert_eq!((kb.shown(), notes.left()), (Some(Shown::Effect(blue())), None));
        // Closed once.
        let sent = sim.state().packets.len();
        kb.close_live().unwrap();
        drop(kb);
        assert_eq!(sim.state().packets.len(), sent);
    }
}

/// Every way a stream can go wrong ends with the light on the keys again,
/// where anything can still be sent.
#[test]
fn whatever_goes_wrong_the_light_comes_back() {
    /// Its name, how it comes about, and the error it ends in.
    type Trouble = (&'static str, fn(&Sim), fn(&StError) -> bool);
    let troubles: [Trouble; 4] = [
        // Firmware that answers nothing while the live mode is open.
        ("silent when live", |s| s.state().faults.silent_when_live = true, |e| matches!(e, StError::NoAnswer)),
        ("silent", |s| s.state().faults.silent = true, |e| matches!(e, StError::NoAnswer)),
        ("switch turned", |s| s.state().link = 1, |e| matches!(e, StError::NotOnCable(Link::Receiver))),
        ("a LED it lacks", |_| {}, |e| matches!(e, StError::Invalid(CodecError::Led(200)))),
    ];
    for sim in [Sim::ak820_max, Sim::ak108_v2] {
        for (name, trouble, expected) in troubles {
            let (sim, notes) = (sim(), Notes::new());
            let mut kb = notes.open(&sim);
            kb.open_live(blue()).unwrap();
            kb.frame(&[(15, [200, 0, 0])]).unwrap();
            trouble(&sim);
            let bad: &[(u8, Rgb)] = if name == "a LED it lacks" { &[(200, [1; 3])] } else { &[] };
            let mut shown = 0;
            let error = loop {
                match kb.frame(bad) {
                    Ok(()) => shown += 1,
                    Err(e) => break e,
                }
            };
            assert!(expected(&error), "{name}: {error}");
            assert!(shown <= 40, "{name}: {shown} frames, two seconds' worth");
            assert_eq!((kb.is_live(), live_and_light(&sim)), (false, (false, blue())), "{name}");
            assert_eq!(notes.left(), None, "{name}");
            // No frame goes after it.
            let frames = sim.state().frames;
            assert!(kb.frame(&[]).is_err());
            assert_eq!(sim.state().frames, frames);
        }
    }
}

#[test]
fn a_dropped_keyboard_leaves_its_light_behind() {
    for sim in both() {
        let notes = Notes::new();
        let mut kb = notes.open(&sim);
        kb.open_live(blue()).unwrap();
        kb.frame(&[(15, [200, 0, 0])]).unwrap();
        drop(kb);
        assert_eq!(live_and_light(&sim), (false, blue()));
        assert_eq!(notes.left(), None);
    }
}

/// The app goes down, or the cable goes, in the middle of it: the next
/// connection knows the light, and sends nothing but it.
#[test]
fn a_live_mode_left_open_is_closed_by_the_next_connection() {
    for sim in both() {
        for cable in [false, true] {
            let notes = Notes::new();
            let mut kb = notes.open(&sim);
            kb.open_live(blue()).unwrap();
            kb.frame(&[(15, [200, 0, 0])]).unwrap();
            if cable {
                let next = sim.state().packets.len() + 3;
                sim.state().faults.fail_write = Some(next);
                assert!(kb.frame(&[]).unwrap_err().needs_reopen());
                drop(kb);
                sim.state().faults.fail_write = None;
            } else {
                // Nothing is run any more, `Drop` included.
                std::mem::forget(kb);
            }
            assert!(sim.state().live);
            let mut kb = notes.open(&sim);
            assert_eq!(kb.left_open(), Some(LeftOpen::Live(blue())));
            assert!(!kb.is_live());
            let order = |r: Result<()>| assert!(matches!(r, Err(StError::Blocked(Blocked::Order(..)))), "{r:?}");
            order(kb.assign_key(0x4E, 0x48));
            order(kb.paint(&[]));
            order(kb.open_live(Light::FACTORY));
            order(kb.frame(&[]));
            assert_eq!(notes.left(), Some(LeftOpen::Live(blue())), "the light is still known");
            kb.status().unwrap();
            kb.set_light(blue()).unwrap();
            assert_eq!((kb.left_open(), notes.left()), (None, None));
            assert_eq!(live_and_light(&sim), (false, blue()));
            kb.assign_key(0x4E, 0x48).unwrap();
        }
    }
}

/// Somebody presses Fn and picks a light while frames run: theirs stays.
#[test]
fn a_light_chosen_on_the_keyboard_ends_the_live_mode() {
    let (sim, notes) = (Sim::ak820_max(), Notes::new());
    let mut kb = notes.open(&sim);
    kb.open_live(blue()).unwrap();
    // The keyboard may say the new mode back, and late news of the light
    // from before: neither ends it.
    sim.state().report_live_mode();
    kb.frame(&[(15, [200, 0, 0])]).unwrap();
    let theirs = Light { effect: 9, brightness: 5, speed: 1, reversed: false, color: 0 };
    sim.state().press_light_keys(theirs);
    let sent = sim.state().packets.len();
    assert!(matches!(kb.frame(&[]), Err(StError::LiveEnded)));
    assert_eq!((kb.is_live(), kb.shown(), notes.left()), (false, Some(Shown::Effect(theirs)), None));
    assert!(kb.frame(&[]).is_err());
    kb.close_live().unwrap();
    drop(kb);
    let s = sim.state();
    assert_eq!(s.light, theirs, "nothing went over it");
    assert!(s.packets[sent..].iter().all(|p| p[5] == cmd::STATUS), "and nothing was written");
}

/// The keyboard marks a light the computer sent as chosen on it, in every
/// answer or in a report that comes late: that is no news, and ends nothing.
#[test]
fn a_light_said_back_is_not_taken_for_a_choice() {
    let marks = [
        Faults { marks_answers: true, ..Faults::default() },
        Faults { echo_after: Some(0), ..Faults::default() },
        Faults { echo_after: Some(3), ..Faults::default() },
    ];
    for faults in marks {
        let (sim, notes) = (Sim::ak820_max().with_faults(faults), Notes::new());
        let mut kb = notes.open(&sim);
        // The light it had before: that one is news.
        kb.status().unwrap();
        assert!(kb.take_heard().iter().all(|l| *l == Light::FACTORY));
        kb.set_light(blue()).unwrap();
        kb.set_light_unless_chosen(Light::FACTORY).unwrap();
        kb.set_light_unless_chosen(blue()).unwrap();
        kb.open_live(Light::FACTORY).unwrap();
        for _ in 0..100 {
            kb.frame(&[(15, [200, 0, 0])]).unwrap();
        }
        kb.close_live().unwrap();
        assert_eq!(live_and_light(&sim), (false, Light::FACTORY));
        kb.paint_unless_chosen(&[(15, [200, 0, 0])]).unwrap();
        sim.wait(Duration::from_secs(2));
        kb.status().unwrap();
        assert!(kb.take_heard().is_empty());
        assert_eq!(kb.last_set(), Some(Shown::Painted));
    }
    // Much later the same light is a choice again.
    let sim = Sim::ak820_max();
    let mut kb = connect(&sim);
    kb.set_light(blue()).unwrap();
    kb.set_light(Light::FACTORY).unwrap();
    sim.wait(ECHO + Duration::from_secs(1));
    kb.hear().unwrap();
    sim.state().press_light_keys(blue());
    kb.hear().unwrap();
    assert_eq!((kb.take_heard(), kb.last_set()), (vec![blue()], None));
}

/// Nothing goes over a light the caller hasn't heard of, and what its owner
/// saves in the app does.
#[test]
fn a_light_chosen_right_before_a_write_stops_it() {
    let (sim, notes) = (Sim::ak820_max(), Notes::new());
    let theirs = Light { effect: 9, ..Light::FACTORY };
    let mut kb = notes.open(&sim);
    sim.state().press_light_keys(theirs);
    let chosen = |r: Result<()>| assert!(matches!(r, Err(StError::Chosen)), "{r:?}");
    chosen(kb.set_light_unless_chosen(blue()));
    chosen(kb.paint_unless_chosen(&[(15, [1, 2, 3])]));
    chosen(kb.open_live(blue()));
    assert_eq!((live_and_light(&sim), notes.left()), ((false, theirs), None));
    assert_eq!(kb.take_heard(), [theirs]);
    kb.open_live(theirs).unwrap();
    // Chosen right before the live mode would be closed: it is closed.
    sim.state().press_light_keys(blue());
    assert!(matches!(kb.close_live(), Err(StError::LiveEnded)));
    assert_eq!((live_and_light(&sim), notes.left()), ((false, blue()), None));
    kb.set_light(theirs).unwrap();
    assert_eq!(sim.state().light, theirs);
}

/// Something nobody can name, in the middle of live light: the mode is left
/// the sure way, with the light from before.
#[test]
fn an_unknown_light_closes_the_live_mode_with_the_old_one() {
    for said in [[9, 0, 0, 0, 0], [0x17, 4, 3, 0, 7]] {
        let (sim, notes) = (Sim::ak820_max(), Notes::new());
        let mut kb = notes.open(&sim);
        kb.open_live(blue()).unwrap();
        kb.frame(&[]).unwrap();
        sim.state().report_light(said);
        assert!(matches!(kb.frame(&[]), Err(StError::Unclear)));
        assert_eq!((live_and_light(&sim), notes.left()), ((false, blue()), None));
        assert!(kb.take_heard().is_empty());
    }
}

#[test]
fn nothing_is_left_open_that_cannot_be_noted_down() {
    for sim in both() {
        let mut kb = connect(&sim);
        kb.set_light(blue()).unwrap();
        let sent = sim.state().packets.len();
        assert!(matches!(kb.open_live(blue()), Err(StError::NoJournal(_))));
        assert!(matches!(kb.paint(&[]), Err(StError::NoJournal(_))));
        assert_eq!(sim.state().packets.len(), sent);
        // A folder that can't be made: a file is in its place.
        let notes = Notes::new();
        std::fs::write(&notes.0, "x").unwrap();
        let mut kb = notes.open(&sim);
        assert!(matches!(kb.open_live(blue()), Err(StError::NoJournal(_))));
        drop(kb);
        std::fs::remove_file(&notes.0).unwrap();
        // A note that makes no sense was written for something all the same.
        std::fs::create_dir_all(&notes.0).unwrap();
        std::fs::write(notes.0.join("keyboard.json"), "{").unwrap();
        let mut kb = notes.open(&sim);
        assert_eq!(kb.left_open(), Some(LeftOpen::Painting));
        kb.set_light(blue()).unwrap();
        assert_eq!(notes.left(), None);
    }
}

#[test]
fn colours_are_painted_and_read_back() {
    for sim in both() {
        let notes = Notes::new();
        let mut kb = notes.open(&sim);
        kb.paint(&[(15, [1, 2, 3]), (94, [255, 0, 9])]).unwrap();
        assert_eq!((kb.shown(), notes.left()), (Some(Shown::Painted), None));
        {
            let s = sim.state();
            assert!(s.painted);
            assert_eq!((s.paint[15], s.paint[94], s.paint[16]), ([1, 2, 3], [254, 0, 9], [0; 3]));
            let table = if s.board == Board::Ak108V2 { 1 } else { 0 };
            assert_eq!(s.table, Some(table));
        }
        let colors = kb.colors().unwrap();
        assert_eq!(colors.len(), kb.board().leds().count());
        assert!(colors.contains(&(15, [1, 2, 3])) && colors.contains(&(94, [254, 0, 9])));
        // The way back is an effect.
        kb.set_light(blue()).unwrap();
        assert!(!sim.state().painted);
        // A LED the board lacks.
        assert!(matches!(kb.paint(&[(200, [0; 3])]), Err(StError::Invalid(CodecError::Led(200)))));
    }
}

/// One that doesn't name its own ids is asked for nothing more; one that
/// does and leaves the question unanswered is asked once.
#[test]
fn not_every_keyboard_is_asked_for_its_colours() {
    let sim = Sim::ak820_max().with_faults(Faults { mute_from: Some(2), ..Faults::default() });
    let mut kb = connect(&sim);
    assert!(matches!(kb.colors(), Err(StError::NoAnswer)));
    assert!(matches!(kb.colors(), Err(StError::NoAnswer)));
    assert_eq!(sim.state().sent(cmd::READ_COLORS), 1);
    let sim = Sim::ak820_max_old();
    let mut kb = connect(&sim);
    assert!(matches!(kb.colors(), Err(StError::Nameless)));
    assert_eq!(sim.state().sent(cmd::READ_COLORS), 0);
    // The rest works.
    kb.set_light(blue()).unwrap();
    assert_eq!(sim.state().light, blue());
}

#[test]
fn a_key_is_changed_and_given_back() {
    for sim in both() {
        let mut kb = connect(&sim);
        // Page Down as Pause, Page Up as the maker's "volume up".
        kb.assign_key(0x4E, 0x48).unwrap();
        kb.assign_key(0x4B, 0xEA).unwrap();
        assert_eq!(sim.state().keys.len(), 2);
        assert_eq!(sim.state().keys.get(&0x4E), Some(&0x48));
        kb.reset_key(0x4E).unwrap();
        assert_eq!(sim.state().keys.get(&0x4E), None);
        assert!(matches!(kb.assign_key(FN_KEY, 0x04), Err(StError::Invalid(CodecError::Key(FN_KEY)))));
        assert!(matches!(kb.assign_key(0x4E, 0x00), Err(StError::Invalid(CodecError::Target(0)))));
        let s = sim.state();
        assert!(s.packets.iter().all(|p| p[5] != cmd::KEY || p[6] == 1), "the base layer only");
    }
}

/// "ab", each key let go again.
fn ab() -> Vec<MacroKey> {
    [(4, true), (4, false), (5, true), (5, false)].map(|(key, down)| MacroKey { key, down, wait_ms: 50 }).to_vec()
}

#[test]
fn a_macro_goes_onto_a_key_and_off_again() {
    for sim in both() {
        let mut kb = connect(&sim);
        kb.assign_key(0x4E, 0x48).unwrap();
        // In the other key's place, and the other way round.
        kb.assign_macro(0x4E, 3, &ab()).unwrap();
        assert!(sim.state().keys.is_empty());
        assert_eq!(sim.state().macros.get(&0x4E), Some(&(3, ab())));
        kb.assign_key(0x4E, 0x48).unwrap();
        assert!(sim.state().macros.is_empty());
        kb.assign_macro(0x4E, 1, &ab()).unwrap();
        kb.assign_macro(0x4B, 1, &ab()).unwrap();
        kb.reset_key(0x4E).unwrap();
        assert!(sim.state().keys.is_empty());
        assert_eq!(sim.state().macros.keys().collect::<Vec<_>>(), [&0x4B]);
        // Nothing of one that leaves a key down goes out.
        let sent = sim.state().packets.len();
        let held = kb.assign_macro(0x4E, 1, &ab()[..3]);
        assert!(matches!(held, Err(StError::Invalid(CodecError::MacroHolds(5)))));
        assert_eq!(sim.state().packets.len(), sent);
        // Nor any of it into the live mode: it would stop half-way.
        kb.status().unwrap();
        let sent = sim.state().packets.len();
        let notes = Notes::new();
        let mut kb = notes.open(&sim);
        kb.open_live(blue()).unwrap();
        assert!(matches!(kb.assign_macro(0x4E, 1, &ab()), Err(StError::Blocked(Blocked::Order(..)))));
        assert!(sim.state().packets[sent..].iter().all(|p| !cmd::MACRO_PARTS.contains(&p[5])));
        kb.close_live().unwrap();
    }
}

/// Cut off between its parts: the next connection gives the key its own
/// code, and that is all there is to do.
#[test]
fn a_macro_cut_off_leaves_a_key_that_can_be_given_back() {
    for part in 2..=4 {
        let sim = Sim::ak820_max().with_faults(Faults { fail_write: Some(part), ..Faults::default() });
        let mut kb = connect(&sim);
        assert!(kb.assign_macro(0x4E, 1, &ab()).unwrap_err().needs_reopen());
        assert!(matches!(kb.reset_key(0x4E), Err(StError::Broken)));
        sim.state().faults = Faults::default();
        let mut kb = connect(&sim);
        kb.reset_key(0x4E).unwrap();
        let s = sim.state();
        assert!(s.keys.is_empty() && s.macros.is_empty());
    }
}

#[test]
fn a_reset_with_the_keyboards_own_keys_stops_everything() {
    let (sim, notes) = (Sim::ak820_max(), Notes::new());
    let mut kb = notes.open(&sim);
    kb.open_live(blue()).unwrap();
    kb.frame(&[]).unwrap();
    sim.state().press_reset_keys();
    let effects = sim.state().sent(cmd::EFFECT);
    assert!(matches!(kb.frame(&[]), Err(StError::Reset)));
    assert_eq!((kb.is_live(), kb.shown(), notes.left()), (false, None, None));
    assert_eq!(sim.state().sent(cmd::EFFECT), effects, "nothing was sent after it");
    // Said once; afterwards the keyboard is as new.
    kb.set_light(blue()).unwrap();
    assert_eq!(sim.state().light, blue());
    // In the middle of a question.
    let sim = Sim::ak820_max().with_faults(Faults { reset_before: Some(1), ..Faults::default() });
    let mut kb = connect(&sim);
    assert!(matches!(kb.set_light(blue()), Err(StError::Reset)));
    assert_eq!(sim.state().sent(cmd::EFFECT), 0);
}

#[test]
fn a_failed_write_ends_the_connection() {
    for faults in
        [Faults { fail_write: Some(4), ..Faults::default() }, Faults { short_write: Some(4), ..Faults::default() }]
    {
        // Packet 4 is in the middle of the colours.
        let (sim, notes) = (Sim::ak820_max().with_faults(faults), Notes::new());
        let mut kb = notes.open(&sim);
        let error = kb.paint(&[(15, [1, 2, 3])]).unwrap_err();
        assert!(error.needs_reopen(), "{error}");
        let sent = sim.state().packets.len();
        for r in [kb.set_light(blue()), kb.status().map(|_| ()), kb.reset_key(0x4E)] {
            assert!(matches!(r, Err(StError::Broken)));
        }
        assert_eq!(sim.state().packets.len(), sent, "nothing is sent again by itself");
        // What was stored before is still what shows: `0A` never came.
        assert!(!sim.state().painted);
        sim.state().faults = Faults::default();
        // The next connection knows, and starts with an effect.
        let mut kb = notes.open(&sim);
        assert_eq!(kb.left_open(), Some(LeftOpen::Painting));
        assert!(matches!(kb.reset_key(0x4E), Err(StError::Blocked(Blocked::Order(..)))));
        kb.set_light(blue()).unwrap();
        assert_eq!((sim.state().light, notes.left()), (blue(), None));
        kb.reset_key(0x4E).unwrap();
    }
}

#[test]
fn the_ak820_takes_effects_and_nothing_else() {
    let sim = Sim::ak820();
    let mut kb = connect(&sim);
    kb.set_light(blue()).unwrap();
    // No colour, no direction; brightness and speed as asked.
    let l = sim.state().light;
    assert_eq!((l.effect, l.brightness, l.speed), (4, 3, 2));
    assert_eq!(sim.state().packets.len(), 1);
    assert_eq!(kb.version().unwrap(), 0x0008);
    let unsupported = |r: Result<()>| {
        assert!(matches!(r, Err(StError::Invalid(CodecError::Unsupported(_)))), "{r:?}");
    };
    unsupported(kb.open_live(blue()));
    unsupported(kb.frame(&[]));
    unsupported(kb.paint(&[]));
    unsupported(kb.assign_key(0x4E, 0x48));
    unsupported(kb.assign_macro(0x4E, 1, &ab()));
    unsupported(kb.status().map(|_| ()));
    unsupported(kb.colors().map(|_| ()));
    unsupported(kb.listen(FRESH).map(|_| ()));
    assert_eq!(sim.state().packets.len(), 1);
    // The others have no such report to read.
    unsupported(connect(&Sim::ak820_max()).version().map(|_| ()));
    // One whose version can't be read isn't written to.
    let sim = Sim::ak820().with_faults(Faults { silent: true, ..Faults::default() });
    assert!(connect(&sim).set_light(blue()).is_err());
    assert!(sim.state().packets.is_empty());
}

/// Reports pile up while nobody reads. They tell what happened, not that the
/// keyboard is still there.
#[test]
fn an_old_report_is_no_sign_of_life() {
    let sim = Sim::ak820_max();
    let mut kb = connect(&sim);
    kb.status().unwrap();
    // A minute's worth of reports, then the keyboard goes.
    sim.wait(Duration::from_secs(60));
    sim.state().faults.silent = true;
    assert!(matches!(kb.set_light(blue()), Err(StError::NoAnswer)));
    assert_eq!(sim.state().sent(cmd::EFFECT), 0);
    // What it says still counts, unasked too: off the cable since it answered.
    let sim = Sim::ak820_max();
    let mut kb = connect(&sim);
    sim.wait(UNASKED_EVERY - Duration::from_millis(100));
    assert_eq!(kb.status().unwrap().link, Link::Cable);
    sim.state().link = 1;
    sim.wait(Duration::from_millis(200));
    assert!(matches!(kb.set_light(blue()), Err(StError::NotOnCable(Link::Receiver))));
    assert_eq!(sim.state().packets.len(), 1);
}

#[test]
fn a_new_connection_waits_before_it_speaks() {
    let sim = Sim::ak820_max();
    let mut kb = connect(&sim);
    kb.assign_key(0x4E, 0x48).unwrap();
    // The simulator panics on a packet too soon after a key's.
    connect(&sim).set_light(blue()).unwrap();
}

#[test]
fn what_came_in_is_kept_for_a_support_request() {
    let sim = Sim::ak820_max();
    let mut kb = connect(&sim);
    kb.colors().unwrap();
    kb.status().unwrap();
    // The status, and the parts of the colours: each report once.
    let replies = kb.replies();
    assert!(replies.iter().any(|r| r[4] == cmd::STATUS) && replies.iter().any(|r| r[4] == cmd::READ_COLORS));
    for (i, r) in replies.iter().enumerate() {
        assert!(!replies[..i].contains(r));
    }
    let mut kb = connect(&sim);
    for i in 0..40 {
        sim.state().battery = i;
        kb.status().unwrap();
    }
    assert_eq!(kb.replies().len(), 16);
}

/// "04 xx" and "AA" don't take any of these keyboards' collections for
/// theirs.
#[test]
fn no_other_family_opens_these_keyboards() {
    for sim in [Sim::ak820_max(), Sim::ak820_max_old(), Sim::ak108_v2(), Sim::ak820()] {
        for (iface, desc) in sim.interfaces() {
            let family = crate::shape::command_family(iface.usage_page, iface.usage, desc);
            assert!(!matches!(family, Some(Protocol::SonixFf13 | Protocol::AjazzAa)), "{:04X}", iface.usage_page);
        }
    }
}

/// PgDn acts as Pause, F1 as A.
fn two_keys() -> BTreeMap<u8, u8> {
    BTreeMap::from([(0x4E, 0x48), (0x3A, 0x04)])
}

/// An AK820 that somebody gave a key and a macro with another program.
fn ak820_in_use(faults: Faults) -> Sim {
    let sim = Sim::ak820().with_faults(faults);
    sim.state().keys.insert(0x29, 0x39);
    sim.state().macros.insert(0x05, (1, ab()));
    sim
}

fn parts(sim: &Sim) -> Vec<Packet> {
    let s = sim.state();
    s.packets.iter().map(|w| kb_protocol::shinetek::guard::check(s.board, w).unwrap()).collect()
}

#[test]
fn the_key_table_is_written_whole_and_emptied_again() {
    let sim = ak820_in_use(Faults::default());
    let mut kb = sim.open();
    kb.write_table(&two_keys(), false).unwrap();
    assert_eq!(kb.writes_sent(), u64::from(table::PACKETS));
    assert_eq!(sim.state().keys, two_keys(), "what was there before is gone");
    assert!(sim.state().macros.is_empty());
    // The same connection goes on with other things.
    kb.set_light(Light { effect: 4, brightness: 3, speed: 2, reversed: false, color: 0 }).unwrap();
    kb.write_table(&BTreeMap::new(), false).unwrap();
    assert!(sim.state().keys.is_empty());
    assert_eq!(sim.state().packets.len(), 2 * 21 + 1);
}

/// AJAZZ's page gives a packet two seconds, hidapi one: up to two it is a
/// keyboard that takes its time, not one that got stuck.
#[test]
fn a_slow_keyboard_gets_the_time_its_page_gives_it() {
    for ms in [990, 1500, 2000] {
        let sim = ak820_in_use(Faults { slow: Duration::from_millis(ms), ..Faults::default() });
        sim.open().write_table(&two_keys(), false).unwrap();
        let s = sim.state();
        assert_eq!((&s.keys, s.packets.len()), (&two_keys(), 21), "{ms} ms");
    }
    let sim = ak820_in_use(Faults { slow: Duration::from_millis(2001), ..Faults::default() });
    assert!(sim.open().write_table(&two_keys(), false).unwrap_err().touched);
    assert_eq!(sim.state().tried, TABLE_ATTEMPTS);
    // An effect keeps hidapi's second.
    let sim = ak820_in_use(Faults { slow: Duration::from_millis(1500), ..Faults::default() });
    let light = Light { effect: 4, brightness: 3, speed: 2, reversed: false, color: 0 };
    assert!(sim.open().set_light(light).unwrap_err().needs_reopen());
}

#[test]
fn a_table_that_gets_stuck_is_closed_and_sent_from_the_start() {
    for at in 1..=usize::from(table::PACKETS) {
        let sim = ak820_in_use(Faults { stuck: vec![at], ..Faults::default() });
        let mut kb = sim.open();
        kb.write_table(&two_keys(), false).unwrap();
        assert_eq!(sim.state().keys, two_keys());
        let sent = parts(&sim);
        // What came before it, the end of the slots by itself, the table.
        assert_eq!(sent.len(), at - 1 + 1 + 21, "packet {at}");
        assert_eq!(sent[at - 1], Packet::Table(table::Part::SlotsEnd));
        assert_eq!(sent[at], Packet::Table(table::Part::Start));
        kb.write_table(&BTreeMap::new(), false).expect("the connection is as good as before");
    }
}

#[test]
fn a_table_that_stays_stuck_is_given_up_and_nothing_follows() {
    let sim = ak820_in_use(Faults { stuck: (5..1000).collect(), ..Faults::default() });
    let mut kb = sim.open();
    let end = kb.write_table(&two_keys(), false).unwrap_err();
    assert!(end.touched && kb_transport::stalled(&end.to_string()), "{end}");
    // Four of the first try, and not one of the rest over it.
    let (arrived, tried) = {
        let s = sim.state();
        (s.packets.len(), s.tried)
    };
    assert_eq!((arrived, tried), (4, 4 + TABLE_ATTEMPTS));
    assert!(matches!(kb.write_table(&two_keys(), true).unwrap_err().why, StError::Broken));
    assert!(end.why.needs_reopen());
    // The next connection is told, and an empty table puts everything right.
    sim.state().faults.stuck.clear();
    sim.open().write_table(&BTreeMap::new(), true).unwrap();
    assert!(sim.state().keys.is_empty());
    let sent = parts(&sim);
    assert_eq!((sent.len(), sent[4]), (4 + 1 + 21, Packet::Table(table::Part::SlotsEnd)));
}

/// What an earlier connection left half sent is closed first, after a rest in
/// which the keyboard isn't even asked for its version.
#[test]
fn a_table_cut_off_before_is_closed_before_the_next() {
    let sim = ak820_in_use(Faults::default());
    sim.open().write_table(&two_keys(), true).unwrap();
    assert!(sim.state().version_read_at.unwrap() >= TABLE_REST);
    let sent = parts(&sim);
    assert_eq!(sent[..2], [Packet::Table(table::Part::SlotsEnd), Packet::Table(table::Part::Start)]);
    assert_eq!(sent.len(), 22);
    assert_eq!(sim.state().keys, two_keys());
}

#[test]
fn a_table_is_not_begun_where_it_cannot_be() {
    let sim = ak820_in_use(Faults::default());
    let end = sim.open().write_table(&BTreeMap::from([(FN_KEY, 0x48)]), false).unwrap_err();
    assert!(!end.touched && matches!(end.why, StError::Invalid(CodecError::Key(FN_KEY))));
    let thirteen = table::SOURCES[..13].iter().map(|&k| (k, 0x65)).collect();
    let end = sim.open().write_table(&thirteen, false).unwrap_err();
    assert!(!end.touched && matches!(end.why, StError::Invalid(CodecError::TableFull(13))));
    assert!(sim.state().packets.is_empty());
    for sim in both() {
        let end = sim.open().write_table(&two_keys(), false).unwrap_err();
        assert!(!end.touched && matches!(end.why, StError::Invalid(CodecError::Unsupported(_))));
        assert!(sim.state().packets.is_empty());
    }
    // It doesn't even say its version: written to never.
    let sim = ak820_in_use(Faults { silent: true, ..Faults::default() });
    let end = sim.open().write_table(&two_keys(), false).unwrap_err();
    assert!(!end.touched && sim.state().tried == 0, "{end}");
    // The cable went in the middle: begun, not finished, and not tried again.
    let sim = ak820_in_use(Faults { fail_write: Some(9), ..Faults::default() });
    let end = sim.open().write_table(&two_keys(), false).unwrap_err();
    assert!(end.touched && sim.state().tried == 9, "{end}");
}

/// The keyboard confirms nothing: a packet that got lost goes unnoticed, and
/// only the key itself tells. The same table once more puts it right.
#[test]
fn a_lost_packet_is_not_heard_of() {
    for at in 1..=usize::from(table::PACKETS) {
        let sim = ak820_in_use(Faults { lost: vec![at], ..Faults::default() });
        let mut kb = sim.open();
        kb.write_table(&two_keys(), false).unwrap();
        assert_ne!(sim.state().keys, two_keys(), "packet {at}");
        kb.write_table(&two_keys(), false).unwrap();
        assert_eq!(sim.state().keys, two_keys(), "packet {at}");
    }
}
