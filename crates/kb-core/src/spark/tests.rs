use super::sim::Sim;
use super::*;
use kb_protocol::spark::keymap::{Binding, Code};
use kb_protocol::spark::layout::Shape;

fn opened(sim: &Sim) -> Spark {
    sim.open().unwrap()
}

fn heads(sim: &Sim) -> Vec<Vec<u8>> {
    sim.state()
        .requests
        .iter()
        .map(|r| {
            let end = r.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
            r[..end.max(2)].to_vec()
        })
        .collect()
}

#[test]
fn a_keyboard_is_asked_who_it_is_first_and_in_the_makers_order() {
    let sim = Sim::ak980_max();
    let kb = opened(&sim);
    assert_eq!(heads(&sim), [[1, 1], [1, 2], [1, 3]]);
    assert_eq!((kb.protocol().to_string().as_str(), kb.info().kind), ("1.3.0.0", Kind::Keyboard));
    assert_eq!(kb.info().firmware.to_string(), "1.2.0.1");
    assert!(kb.features().magnetic() && kb.features().knob());
    assert_eq!(kb.watch(), Watch::default());
}

#[test]
fn a_mouse_or_a_bootloader_is_asked_nothing_more() {
    let mouse = Sim::ak980_max();
    mouse.state().kind = 2;
    assert!(matches!(mouse.open(), Err(SparkError::Stopped(Stop::NotAKeyboard(Kind::Mouse)))));
    assert_eq!(heads(&mouse), [[1, 1], [1, 2]]);

    let boot = Sim::ak820_v2();
    boot.state().bootloader = true;
    assert!(matches!(boot.open(), Err(SparkError::Stopped(Stop::Bootloader))));
    assert_eq!(heads(&boot), [[1, 1], [1, 2]]);
}

#[test]
fn a_silent_device_is_asked_three_times_and_nothing_else() {
    let sim = Sim::ak980_max();
    sim.state().faults.mute_from = Some(1);
    assert!(matches!(sim.open(), Err(SparkError::Timeout(r)) if r == [1, 1]));
    assert_eq!(heads(&sim), [[1, 1], [1, 1], [1, 1]]);
}

#[test]
fn the_board_is_25_questions_and_none_about_what_a_person_wrote() {
    for sim in [Sim::ak980_max(), Sim::ak820_v2()] {
        let mut kb = opened(&sim);
        let board = kb.read_board().unwrap();
        let asked = heads(&sim);
        assert_eq!((asked.len(), kb.replies().len()), (25, 25));
        for r in &asked {
            // Not a profile's name, a macro, the keys as they are now, the
            // painted lamps or the magnetic settings.
            assert!(!r.starts_with(&[2, 3, 3]) && !r.starts_with(&[3, 1]) && !r.starts_with(&[5, 3]), "{r:?}");
            assert!(![4, 6, 7].contains(&r[0]), "{r:?}");
        }
        assert_eq!((board.profiles, board.profile, board.system), (4, 0, System::Windows));
        assert_eq!((board.double_lamps, board.space_lamps, board.areas.len()), (false, 3, 2));
        let light = board.light.unwrap();
        assert_eq!((light.effect.bytes(), light.correction), ([1, 3, 80, 50, 0, 0], [100, 90, 80]));

        // Each key has a place and a factory code, and the other way round.
        let factory = board.factory.unwrap();
        for (places, codes) in board.places.iter().zip(&factory) {
            for (place, code) in places.iter().zip(codes) {
                assert_eq!(place.is_some(), *code != Code::NOTHING);
            }
        }
        assert_eq!(factory[0][0].binding(), Binding::Action(kb_protocol::sonix::keymap::KeyAction::key(0x29)));
        assert_eq!(board.places[5][3].unwrap().shape, Shape::Key { quarters: 25 });
        assert!(board.places[0].iter().flatten().any(|p| p.shape == Shape::Knob));
        // Once more: the same board, and its replies once.
        assert_eq!(kb.read_board().unwrap(), board);
        assert_eq!(kb.replies().len(), 25);
    }
}

#[test]
fn a_board_that_makes_no_sense_is_none_and_its_replies_are_kept() {
    let refused = |change: &dyn Fn(&mut sim::SimState)| {
        let sim = Sim::ak980_max();
        change(&mut sim.state());
        let mut kb = opened(&sim);
        let e = kb.read_board().unwrap_err();
        (e, kb.replies().len())
    };
    let (e, kept) = refused(&|s| s.places.fill(0));
    assert!(matches!(e, SparkError::Reply(_)), "a drawing without keys: {e}");
    assert_eq!(kept, 15, "the six rows of the drawing are the last of them");
    // A second key where Esc is.
    let (e, _) = refused(&|s| s.places[20] = s.places[0]);
    assert!(matches!(e, SparkError::Reply(_)), "{e}");
    // The profile is switched halfway, on the keyboard or by another program.
    let (e, _) = refused(&|s| s.faults.switched = Some((20, 2)));
    assert!(matches!(e, SparkError::Changed), "{e}");
    let (e, kept) = refused(&|s| s.faults.switched_silently = Some((20, 2)));
    assert!(matches!(e, SparkError::Changed) && kept == 25, "{e}");
    // There and back: the lights may be the other profile's.
    let (e, _) = refused(&|s| {
        s.faults.switched = Some((20, 2));
        s.faults.switched_silently = Some((24, 0));
    });
    assert!(matches!(e, SparkError::Changed), "{e}");
}

#[test]
fn the_serial_number_never_gets_in() {
    for keep_report_id in [false, true] {
        let sim = Sim::ak980_max();
        // Also not from an answer to another program, before or after ours.
        let mut foreign = vec![1, 2, 1];
        foreign.resize(17, 0);
        foreign.extend(sim.state().serial);
        {
            let mut s = sim.state();
            s.keep_report_id = keep_report_id;
            s.faults.before = vec![(1, foreign.clone()), (3, foreign.clone())];
        }
        let mut kb = opened(&sim);
        let board = kb.read_board().unwrap();
        let serial = sim.state().serial;
        let holds = |bytes: &[u8]| bytes.windows(4).any(|w| serial.windows(4).any(|s| s == w));
        assert!(holds(&foreign), "the test looks for the right thing");
        assert!(kb.replies().iter().all(|r| r.len() == 64 && !holds(r)));
        assert!(!holds(&kb.ask(Read::Info).unwrap()));
        // As text, and as the numbers Rust prints ("SER").
        let text = format!("{kb:?} {:?} {board:?}", kb.info());
        assert!(!text.contains("SER") && !text.contains("83, 69, 82"));
    }
}

#[test]
fn an_older_protocol_gets_no_newer_question() {
    let sim = Sim::ak820_v2();
    sim.state().protocol = [1, 0, 5, 9];
    let mut kb = opened(&sim);
    let board = kb.read_board().unwrap();
    assert_eq!(board.factory, None);
    assert!(!kb.answers(Read::MacroSpace) && kb.answers(Read::Keys { layer: 0, row: 0 }));
    assert!(matches!(kb.ask(Read::MacroSpace), Err(SparkError::Blocked(_))));
    assert!(heads(&sim).iter().all(|r| !r.starts_with(&[3, 6]) && !r.starts_with(&[2, 14])));

    // The oldest isn't asked about a second lamp either: it has none.
    let sim = Sim::ak820_v2();
    {
        let mut s = sim.state();
        s.protocol = [1, 0, 0, 9];
        s.double_lamps = 1;
    }
    let mut kb = opened(&sim);
    assert!(!kb.read_board().unwrap().double_lamps);
    assert!(!kb.answers(Read::LightSleep));
    assert!(heads(&sim).iter().all(|r| !r.starts_with(&[2, 10]) && !r.starts_with(&[2, 13])));
}

#[test]
fn what_it_did_not_say_it_has_is_not_asked_about() {
    let sim = Sim::ak980_max();
    sim.state().macro_slots = 8;
    let mut kb = opened(&sim);
    // Before it said anything, and about what it didn't name.
    assert!(matches!(kb.ask(Read::Effect { area: 0 }), Err(SparkError::Blocked(_))));
    for list in [Read::Areas, Read::ProfileCount, Read::MacroSpace] {
        kb.ask(list).unwrap();
    }
    for (read, ok) in [
        (Read::Effect { area: 1 }, true),
        (Read::Effect { area: 2 }, false),
        (Read::Lamps { area: 1, part: 2 }, true),
        (Read::Lamps { area: 1, part: 3 }, false),
        (Read::MacroHead { slot: 7 }, true),
        (Read::MacroHead { slot: 8 }, false),
        (Read::ProfileName(3), true),
        (Read::ProfileName(4), false),
    ] {
        assert_eq!((kb.answers(read), kb.ask(read).is_ok()), (ok, ok), "{read:?}");
    }
}

#[test]
fn other_reports_are_not_taken_for_the_reply() {
    let sim = Sim::ak980_max();
    let mut kb = opened(&sim);
    // Another program reads another row, and the keyboard tells a change.
    let mut row = vec![3, 1, 0, 2];
    row.extend([0xEE; 42]);
    sim.state().faults.before = vec![(4, row), (4, vec![5, 1, 0, 0, 1, 9]), (4, vec![0xAA; 64])];
    let codes = keymap::parse_row(&kb.ask(Read::Keys { layer: 0, row: 1 }).unwrap()).unwrap();
    assert_eq!(codes[0], Code(0x35));
    assert_eq!(kb.watch(), Watch { profile_changes: 0, notices: 1, foreign: 2 });
}

#[test]
fn a_profile_change_is_noticed() {
    let sim = Sim::ak980_max();
    let mut kb = opened(&sim);
    kb.ask(Read::Keys { layer: 0, row: 1 }).unwrap();
    sim.state().switch_profile(1);
    kb.ask(Read::Keys { layer: 0, row: 2 }).unwrap();
    assert_eq!(kb.watch().profile_changes, 1);
    sim.state().switch_effect(7);
    kb.ask(Read::Keys { layer: 0, row: 3 }).unwrap();
    assert_eq!(kb.watch().notices, 1);
    kb.ask(Read::Areas).unwrap();
    let effect = Effect::as_read(&kb.ask(Read::Effect { area: 0 }).unwrap()).unwrap();
    assert_eq!(effect.base().effect, 7);
}

#[test]
fn a_lost_reply_is_asked_for_again() {
    let sim = Sim::ak980_max();
    let mut kb = opened(&sim);
    sim.state().faults.drop_reply = Some(4);
    assert_eq!(global::profile_count(&kb.ask(Read::ProfileCount).unwrap()), Ok(4));
    assert_eq!(heads(&sim)[3..], [[2, 3], [2, 3]]);
    assert_eq!(kb.watch(), Watch::default());
}

#[test]
fn a_late_reply_is_neither_the_next_ones_nor_another_programs() {
    let sim = Sim::ak980_max();
    let mut kb = opened(&sim);
    // The reply to the first try comes with the second: two of them.
    sim.state().faults.late_reply = Some(4);
    kb.ask(Read::Places { row: 1 }).unwrap();
    let row = layout::parse_row(&kb.ask(Read::Places { row: 2 }).unwrap()).unwrap();
    assert_eq!(row[0].unwrap().y, 9, "row 2, not row 1 once more");
    assert_eq!(kb.watch(), Watch::default());
}

#[test]
fn what_it_does_not_know_is_not_asked_three_times() {
    let sim = Sim::ak980_max();
    let mut kb = opened(&sim);
    sim.state().faults.unknown = vec![(2, 0x0E)];
    assert!(matches!(kb.ask(Read::MacroSpace), Err(SparkError::Unknown(r)) if r == [2, 14, 0]));
    assert_eq!(kb.ask_optional(Read::MacroSpace).unwrap(), None);
    assert_eq!(sim.state().requests.len(), 5);
    // A board that lacks part of its drawing gives none.
    sim.state().faults.unknown = vec![(3, 5)];
    assert!(kb.read_board().is_err());
}

#[test]
fn a_failed_write_wants_the_channel_opened_again() {
    let sim = Sim::ak980_max();
    let mut kb = opened(&sim);
    sim.state().faults.fail_write = Some(4);
    let e = kb.ask(Read::Profile).unwrap_err();
    assert!(e.needs_reopen(), "{e}");
    sim.state().faults.short_write = Some((5, 33));
    let e = kb.ask(Read::Profile).unwrap_err();
    assert!(matches!(e, SparkError::ShortWrite { written: 33, expected: 65 }) && e.needs_reopen());
    assert!(!SparkError::Timeout(vec![]).needs_reopen());
}

#[test]
fn every_question_is_answered_with_itself() {
    let sim = Sim::ak980_max();
    let mut kb = opened(&sim);
    for list in [Read::Areas, Read::ProfileCount, Read::MacroSpace] {
        kb.ask(list).unwrap();
    }
    // Not every strip and every profile name exists.
    for read in Read::all().into_iter().filter(|&r| kb.answers(r)).collect::<Vec<_>>() {
        assert!(kb.ask(read).unwrap().starts_with(&read.bytes()), "{read:?}");
    }
    let before = Sim::ak980_max().state().profiles.clone();
    assert_eq!(sim.state().profiles, before, "asking changes nothing, the magnetic settings least of all");
}
