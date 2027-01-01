use super::sim::{Sim, SimPort};
use super::*;
use kb_protocol::spark::keymap::{Binding, Code};
use kb_protocol::spark::layout::Shape;

fn opened(sim: &Sim) -> Spark<SimPort> {
    open(sim.port()).unwrap()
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
    assert!(matches!(open(mouse.port()), Err(SparkError::Stopped(Stop::NotAKeyboard(Kind::Mouse)))));
    assert_eq!(heads(&mouse), [[1, 1], [1, 2]]);

    let boot = Sim::ak820_v2();
    boot.state().bootloader = true;
    assert!(matches!(open(boot.port()), Err(SparkError::Stopped(Stop::Bootloader))));
    assert_eq!(heads(&boot), [[1, 1], [1, 2]]);
}

#[test]
fn a_silent_device_is_asked_three_times_and_nothing_else() {
    let sim = Sim::ak980_max();
    sim.state().faults.mute_from = Some(1);
    assert!(matches!(open(sim.port()), Err(SparkError::Timeout(r)) if r == [1, 1]));
    assert_eq!(heads(&sim), [[1, 1], [1, 1], [1, 1]]);
}

#[test]
fn the_board_is_24_questions_and_none_about_what_a_person_wrote() {
    for sim in [Sim::ak980_max(), Sim::ak820_v2()] {
        let board = opened(&sim).read_board().unwrap();
        let asked = heads(&sim);
        assert_eq!((asked.len(), board.replies.len()), (24, 24));
        for r in &asked {
            // Not a profile's name, a macro, the keys as they are now, the
            // painted lamps or the magnetic settings.
            assert!(!r.starts_with(&[2, 3, 3]) && !r.starts_with(&[3, 1]) && !r.starts_with(&[5, 3]), "{r:?}");
            assert!(![4, 6, 7].contains(&r[0]), "{r:?}");
        }
        assert_eq!((board.profiles, board.profile, board.system), (4, 0, System::Windows));
        assert_eq!((board.double_lamps, board.space_lamps, board.areas.len()), (false, 3, 2));
        let light = board.light.unwrap();
        assert_eq!((light.base.effect, light.base.brightness, light.correction), (3, 80, [100, 90, 80]));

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
    }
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
        assert!(board.replies.iter().all(|r| r.len() == 64 && !holds(r)));
        assert!(!holds(&kb.ask(Read::Info).unwrap()));
        // As text, and as the numbers Rust prints ("SER").
        let text = format!("{:?} {board:?}", kb.info());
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
    assert_eq!(kb.watch(), Watch { profile_changes: 0, notices: 1, changes: 0, foreign: 2 });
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
    let base = Base::parse(&kb.ask(Read::Effect { area: 0 }).unwrap()).unwrap();
    assert_eq!(base.effect, 7);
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
    assert_eq!(kb.ask_optional(Read::Effect { area: 3 }).unwrap(), None, "a strip it doesn't have");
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
    for read in Read::all() {
        // Not every strip exists.
        if let Some(reply) = kb.ask_optional(read).unwrap() {
            assert!(reply.starts_with(&read.bytes()), "{read:?}");
        }
    }
    let before = Sim::ak980_max().state().profiles.clone();
    assert_eq!(sim.state().profiles, before, "asking changes nothing, the magnetic settings least of all");
}

/// Every key's own settings, layers and lights, as the simulator holds them.
#[test]
fn a_full_read_is_all_of_the_active_profile() {
    for sim in [Sim::ak980_max(), Sim::ak820_v2()] {
        {
            let mut s = sim.state();
            s.switch_profile(1);
            let p = s.profile_mut();
            p.areas[0].painted[22] = Some([1, 2, 3]);
            p.areas[1].painted[37] = Some([4, 5, 6]);
            p.macros[3] =
                sim::MacroState { head: [1, 17, 0, 2, 0, 0], steps: (0..17).map(|i| [4, 0, i, 0x80]).collect() };
            p.advanced[25][0] = 6;
        }
        let mut kb = opened(&sim);
        let s = kb.read_all().unwrap();
        let state = sim.state();
        let p = state.profile();
        assert_eq!((s.profile, s.profile_name.as_str(), s.profiles), (1, "Oyun", 4));
        for (layer, told) in s.keys.iter().enumerate() {
            let held: Vec<u8> =
                p.keys[0][126 * layer..126 * (layer + 1)].iter().flat_map(|c| c.to_le_bytes()).collect();
            assert_eq!(told.0, held, "layer {layer}");
        }
        assert_eq!((s.keys.len(), s.factory.len()), (4, 8));
        let area = s.area(0).unwrap();
        assert_eq!(
            (area.effect.0[..].to_vec(), area.palette.0.clone()),
            (p.areas[0].base.to_vec(), p.areas[0].palette.to_vec())
        );
        assert_eq!(area.painted, [snapshot::Painted { lamp: 22, rgb: [3, 2, 1] }]);
        assert_eq!(s.areas[1].painted, [snapshot::Painted { lamp: 37, rgb: [6, 5, 4] }]);
        assert_eq!(s.macros.len(), 1);
        let steps = snapshot::steps(&s.macros[0]);
        assert_eq!((s.macros[0].slot, steps.len(), steps[16].delay_ms), (3, 17, 16));
        assert_eq!(s.own.len(), s.keys_there().len());
        assert!(s.own.iter().all(|k| k.magnetic.0[..] == p.magnetic[usize::from(k.cell)][..]));
        assert_eq!(s.own.iter().filter(|k| !k.advanced.0.is_empty()).map(|k| k.cell).collect::<Vec<_>>(), [25]);
        assert!(check(&s).is_empty() && check_drawing(&s).is_empty(), "{:?} {:?}", check(&s), check_drawing(&s));

        // As the app keeps it, and no serial number in it.
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<SparkSnapshot>(&json).unwrap(), s);
        let serial: String = state.serial.iter().map(|b| format!("{b:02x}")).collect();
        assert!(!json.to_lowercase().contains(&serial[..8]) && !json.contains("SERIAL"));
    }
}

/// How many questions a backup of the AK820 V2 takes, the introduction
/// counted.
fn questions_of_a_backup() -> usize {
    let sim = Sim::ak820_v2();
    opened(&sim).read_all().unwrap();
    let state = sim.state();
    state.requests.len()
}

#[test]
fn a_read_cut_short_anywhere_gives_no_backup() {
    let requests = questions_of_a_backup();
    assert!((250..400).contains(&requests), "{requests} questions");
    for n in 4..=requests {
        let sim = Sim::ak820_v2();
        let mut kb = opened(&sim);
        sim.state().faults.mute_from = Some(n);
        assert!(matches!(kb.read_all(), Err(SparkError::Timeout(_))), "silent from question {n}");
    }
    // The cable pulled.
    let sim = Sim::ak820_v2();
    let mut kb = opened(&sim);
    sim.state().faults.fail_write = Some(requests - 1);
    assert!(kb.read_all().is_err_and(|e| e.needs_reopen()));
}

#[test]
fn a_change_in_between_gives_no_backup() {
    let requests = questions_of_a_backup();
    // The user switches the profile, at any moment after the first question.
    for n in (5..=requests).step_by(7) {
        let sim = Sim::ak820_v2();
        let mut kb = opened(&sim);
        sim.state().faults.switched = Some((n, 2));
        assert!(matches!(kb.read_all(), Err(SparkError::Changed)), "switched before question {n}");
    }
    // Another program writes: a key, a magnetic setting, a macro.
    for reply in [[3, 4, 0, 1, 1, 5], [4, 2, 1, 1, 0, 9], [7, 2, 0, 1, 1, 0]] {
        let sim = Sim::ak820_v2();
        let mut kb = opened(&sim);
        sim.state().faults.before = vec![(100, reply.to_vec())];
        assert!(matches!(kb.read_all(), Err(SparkError::Changed)), "{reply:?}");
    }
    // Another program that only reads doesn't matter.
    let sim = Sim::ak820_v2();
    let mut kb = opened(&sim);
    sim.state().faults.before = vec![(100, vec![5, 3, 0, 8, 1, 2, 3]), (200, vec![4, 1, 5, 20, 9])];
    kb.read_all().unwrap();
    assert_eq!(kb.watch().foreign, 2);
}

#[test]
fn an_older_or_simpler_keyboard_can_be_read_too() {
    let sim = Sim::ak820_v2();
    {
        let mut s = sim.state();
        s.protocol = [1, 0, 0, 9];
        s.faults.unknown = vec![(2, 0x0A), (2, 0x0B), (2, 0x0D), (4, 1), (6, 1)];
    }
    let s = opened(&sim).read_all().unwrap();
    assert_eq!((s.double_lamps, s.space_lamps, s.light_sleep, s.factory.len()), (false, 1, 0, 0));
    assert!(s.own.iter().all(|k| k.magnetic.0.is_empty() && k.advanced.0.is_empty()));
    let asked = heads(&sim).iter().filter(|r| r[0] == 4 || r[0] == 6).count();
    assert_eq!(asked, 2, "each asked once, not for every key");
    assert!(check(&s).is_empty());
}

#[test]
fn a_drawing_that_makes_no_sense_is_told() {
    let s = opened(&Sim::ak980_max()).read_all().unwrap();
    let put = |cell: usize, raw: u16, s: &SparkSnapshot| {
        let mut s = s.clone();
        s.places.0[2 * cell..2 * cell + 2].copy_from_slice(&raw.to_le_bytes());
        s
    };
    // A second key where Esc is.
    assert_eq!(check_drawing(&put(20, 1, &s)), [Reason::Drawing("two keys in one place")]);
    let mut none = s.clone();
    none.places.0.fill(0);
    assert_eq!(check_drawing(&none), [Reason::Drawing("too few keys")]);
    // An ISO Enter beside the key that reaches under its upper half.
    let mut iso = none;
    for (i, (x, y, shape)) in [(54, 9, 11), (51, 13, 1)].into_iter().enumerate() {
        iso = put(i, y << 11 | x << 4 | shape, &iso);
    }
    assert!(!check_drawing(&iso).contains(&Reason::Drawing("two keys in one place")));
    // The lights don't need the drawing.
    assert!(check(&iso).is_empty());
}

#[test]
fn a_keyboard_that_makes_no_sense_is_told() {
    let s = opened(&Sim::ak980_max()).read_all().unwrap();
    let mut bad = s.clone();
    bad.areas[0].effect.0[1] = bad.areas[0].effects;
    assert_eq!(check(&bad), [Reason::Effect { area: 0 }]);
    let mut bad = s.clone();
    bad.areas[1].effect.0[2] = 101;
    assert_eq!(check(&bad), [Reason::Effect { area: 1 }]);
    let mut bad = s.clone();
    bad.areas.remove(0);
    assert_eq!(check(&bad), [Reason::NoKeyLights]);
    let mut bad = s.clone();
    bad.keys.pop();
    bad.format = 2;
    assert_eq!(check(&bad), [Reason::Format(2), Reason::Length("key layers")]);
    let mut dark = s;
    dark.areas.clear();
    assert!(check(&dark).is_empty(), "no lights at all is fine");
}

fn writes(sim: &Sim) -> Vec<Vec<u8>> {
    heads(sim).into_iter().filter(|r| r[..2] == [5, 2]).collect()
}

/// An opened keyboard, read, with the light it shows and what it has.
fn read(sim: &Sim) -> (Spark<SimPort>, SparkSnapshot, Light) {
    let mut kb = opened(sim);
    let s = kb.read_all().unwrap();
    let area = s.area(0).unwrap();
    let light = Light { base: area.base().unwrap(), palette: area.palette().unwrap() };
    (kb, s, light)
}

#[test]
fn a_save_writes_what_differs_once_and_reads_it_back() {
    let sim = Sim::ak980_max();
    let (mut kb, s, old) = read(&sim);
    assert!(!kb.set_light(&s.room(), 0, &old).unwrap(), "the same: nothing to write");
    assert!(writes(&sim).is_empty());

    let mut new = old;
    new.base.brightness -= 20;
    assert!(kb.set_light(&s.room(), 0, &new).unwrap());
    assert_eq!(writes(&sim), [[5, 2, 0, 0, 1, 3, 60, 50]], "the effect alone");
    assert_eq!(sim.state().profile().areas[0].base, [1, 3, 60, 50, 0, 0]);

    // A colour: the palette first, then the effect that uses it.
    new.palette.0[1].rgb = [9, 8, 7];
    new.base.colour = 1;
    kb.set_light(&s.room(), 0, &new).unwrap();
    let sent = writes(&sim);
    assert_eq!((sent.len(), sent[1][3], sent[2][..4].to_vec()), (3, 1, vec![5, 2, 0, 0]));
    assert_eq!(sim.state().profile().areas[0].palette[4..7], [7, 8, 9]);

    // And back to what the backup says, byte for byte.
    assert_eq!(kb.restore_lights(&s).unwrap(), [0]);
    assert_eq!(kb.read_all().unwrap(), s);
    assert_eq!(kb.restore_lights(&s).unwrap(), [] as [u8; 0]);
}

#[test]
fn a_write_is_never_repeated_by_itself() {
    // Not answered, but done: the read-back tells.
    let sim = Sim::ak980_max();
    let (mut kb, s, old) = read(&sim);
    let new = Light { base: Base { brightness: 10, ..old.base }, ..old };
    sim.state().faults.silent_writes = true;
    assert!(kb.set_light(&s.room(), 0, &new).unwrap());
    assert_eq!(writes(&sim).len(), 1);

    // Answered, but not done.
    let sim = Sim::ak980_max();
    let (mut kb, s, _) = read(&sim);
    sim.state().faults.ignore_writes = true;
    assert!(matches!(kb.set_light(&s.room(), 0, &new), Err(SparkError::Readback("effect"))));
    assert_eq!(writes(&sim).len(), 1);

    // The old value for a while, then the new one.
    let sim = Sim::ak980_max();
    let (mut kb, s, _) = read(&sim);
    sim.state().faults.stale_reads = 3;
    assert!(kb.set_light(&s.room(), 0, &new).unwrap());
    assert_eq!(writes(&sim).len(), 1);

    // Refused.
    let sim = Sim::ak980_max();
    let (mut kb, s, old) = read(&sim);
    sim.state().faults.highest_effect = Some(3);
    let other = Light { base: Base { effect: 19, ..old.base }, ..old };
    assert!(matches!(kb.set_light(&s.room(), 0, &other), Err(SparkError::Readback("effect"))));
    kb.restore_lights(&s).unwrap();
    assert_eq!(sim.state().profile().areas[0].base, [1, 3, 80, 50, 0, 0]);
}

#[test]
fn what_it_does_not_have_is_not_written() {
    let sim = Sim::ak980_max();
    let (mut kb, s, old) = read(&sim);
    let mut palette = old.palette;
    palette.0[2].rgb = [1, 1, 1];
    for (area, base) in [
        (0, Base { effect: 20, ..old.base }),
        (1, Base { effect: 5, ..old.base }),
        (0, Base { on: 3, ..old.base }),
        (0, Base { brightness: 101, ..old.base }),
        (0, Base { colour: 8, ..old.base }),
    ] {
        // Not even the colours, which would be fine: both or nothing.
        assert!(kb.set_light(&s.room(), area, &Light { base, palette }).is_err(), "{base:?}");
    }
    assert!(writes(&sim).is_empty());
}

#[test]
fn a_profile_switched_during_a_save_stops_it() {
    let sim = Sim::ak980_max();
    let (mut kb, s, old) = read(&sim);
    let new = Light { base: Base { brightness: 10, ..old.base }, ..old };
    sim.state().switch_profile(2);
    // Seen before the save: it goes to the profile that is active, which the
    // caller has to have read first.
    assert!(matches!(kb.restore_lights(&s), Err(SparkError::OtherProfile { now: 2, wanted: 0 })));
    // Seen only after the read: nothing goes out.
    let n = sim.state().requests.len();
    sim.state().faults.switched = Some((n + 2, 3));
    assert!(matches!(kb.set_light(&s.room(), 0, &new), Err(SparkError::Changed)));
    assert!(writes(&sim).is_empty());
}

#[test]
fn another_keyboards_backup_is_not_put_back() {
    let sim = Sim::ak980_max();
    let (mut kb, mut s, _) = read(&sim);
    s.device.board += 1;
    assert!(matches!(kb.restore_lights(&s), Err(SparkError::OtherKeyboard)));
    s.device.board -= 1;
    s.areas[0].effect.0[2] = 200;
    assert!(matches!(kb.restore_lights(&s), Err(SparkError::NotSane(_))));
    assert!(writes(&sim).is_empty());
}

#[test]
fn a_changed_magnetic_setting_is_noticed_whatever_else_happens() {
    for ignored in [false, true] {
        let sim = Sim::ak980_max();
        let (mut kb, s, old) = read(&sim);
        let cells = s.keys_there();
        let new = Light { base: Base { brightness: 10, ..old.base }, ..old };
        // As it should be: nothing but the light changes.
        assert!(kb.proving(&cells, |kb| kb.set_light(&s.room(), 0, &new)).unwrap());
        // The keyboard changes a key's settings with the light, in a save
        // that works and in one that doesn't read back.
        {
            let mut st = sim.state();
            st.faults.touched = Some(44);
            st.faults.highest_effect = ignored.then_some(0);
        }
        let save = kb.proving(&cells, |kb| kb.set_light(&s.room(), 0, &old));
        assert!(matches!(save, Err(SparkError::MagneticChanged(c)) if c == [44]), "ignored: {ignored}");
    }
}

#[test]
fn a_switched_profile_is_no_changed_magnetic_setting() {
    let sim = Sim::ak980_max();
    let (mut kb, s, _) = read(&sim);
    let cells = s.keys_there();
    let r = kb.proving(&cells, |kb| {
        sim.state().switch_profile(1);
        kb.ask(Read::Profile)
    });
    assert!(r.is_ok());
}
