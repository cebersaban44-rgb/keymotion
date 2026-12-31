//! The driver against the simulated keyboards.

use super::channel::{command_board, fits};
use super::sim::{Faults, Sim, FF01_COMMAND, FF02_COMMAND, UNASKED_EVERY};
use super::*;
use kb_protocol::shinetek::{cmd, FN_KEY, VID};
use kb_transport::hid::{Bus, HidInterface};

fn connect(sim: &Sim) -> Keyboard<sim::SimPort> {
    let board = sim.state().board;
    Keyboard::new(sim.port(), board)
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
    assert_eq!(crate::shape::command_family(0xFF02, 0x0002, FF02_COMMAND), None);
    assert_eq!(crate::shape::command_family(0xFF01, 0x0001, FF01_COMMAND), None);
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
        assert!(matches!(kb.open_live(), Err(StError::NoAnswer)));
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
    // The AK108 V2 sends bytes whose meaning there nobody showed.
    let sim = Sim::ak108_v2();
    sim.state().press_light_keys(blue());
    assert!(matches!(connect(&sim).listen(Duration::from_secs(1)), Ok(Some(Shown::Unknown(_)))));
}

#[test]
fn a_frame_shows_until_an_effect_is_set() {
    for sim in both() {
        // Not before the live mode is open.
        assert!(matches!(connect(&sim).frame(&[]), Err(StError::Blocked(Blocked::Order(..)))));
        let mut kb = connect(&sim);
        kb.open_live().unwrap();
        assert!(kb.is_live() && sim.state().live);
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
        kb.set_light(blue()).unwrap();
        assert!(!kb.is_live());
        let s = sim.state();
        assert_eq!((s.live, s.light), (false, blue()));
    }
}

#[test]
fn a_live_mode_left_open_is_closed_by_the_next_connection() {
    for sim in both() {
        let mut kb = connect(&sim);
        kb.open_live().unwrap();
        kb.frame(&[(15, [200, 0, 0])]).unwrap();
        // The app goes down here.
        drop(kb);
        sim.wait(Duration::from_secs(1));
        let mut kb = connect(&sim);
        assert!(!kb.is_live(), "a new connection doesn't know");
        kb.set_light(blue()).unwrap();
        assert!(!sim.state().live);
    }
}

#[test]
fn a_keyboard_that_falls_silent_gets_no_more_frames() {
    let sim = Sim::ak820_max();
    let mut kb = connect(&sim);
    kb.open_live().unwrap();
    kb.frame(&[]).unwrap();
    sim.state().faults.silent = true;
    let mut shown = 0;
    let error = loop {
        match kb.frame(&[]) {
            Ok(()) => shown += 1,
            Err(e) => break e,
        }
    };
    assert!(matches!(error, StError::NoAnswer));
    assert!(shown <= 40, "{shown} frames, two seconds' worth");
}

#[test]
fn colours_are_painted_and_read_back() {
    for sim in both() {
        let mut kb = connect(&sim);
        kb.paint(&[(15, [1, 2, 3]), (94, [255, 0, 9])]).unwrap();
        assert_eq!(kb.shown(), Some(Shown::Painted));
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

#[test]
fn old_firmware_is_asked_for_its_colours_once() {
    let sim = Sim::ak820_max_old();
    let mut kb = connect(&sim);
    assert!(matches!(kb.colors(), Err(StError::NoAnswer)));
    assert!(matches!(kb.colors(), Err(StError::NoAnswer)));
    assert_eq!(sim.state().sent(cmd::READ_COLORS), 1);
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

#[test]
fn a_reset_with_the_keyboards_own_keys_stops_everything() {
    let sim = Sim::ak820_max();
    let mut kb = connect(&sim);
    kb.open_live().unwrap();
    kb.frame(&[]).unwrap();
    sim.state().press_reset_keys();
    assert!(matches!(kb.frame(&[]), Err(StError::Reset)));
    assert_eq!((kb.is_live(), kb.shown()), (false, None));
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
        let sim = Sim::ak820_max().with_faults(faults);
        let mut kb = connect(&sim);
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
        sim.wait(Duration::from_secs(1));
        let mut kb = connect(&sim);
        kb.set_light(blue()).unwrap();
        assert_eq!(sim.state().light, blue());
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
    unsupported(kb.open_live());
    unsupported(kb.frame(&[]));
    unsupported(kb.paint(&[]));
    unsupported(kb.assign_key(0x4E, 0x48));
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

/// The families the app drives today don't take these keyboards' collections
/// for theirs.
#[test]
fn no_other_family_opens_these_keyboards() {
    for sim in [Sim::ak820_max(), Sim::ak820_max_old(), Sim::ak108_v2(), Sim::ak820()] {
        for (iface, desc) in sim.interfaces() {
            assert_eq!(crate::shape::command_family(iface.usage_page, iface.usage, desc), None);
        }
    }
}
