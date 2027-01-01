use super::sim::Sim;
use super::*;
use kb_protocol::spark::keymap::{Binding, Code};
use kb_protocol::spark::layout::Shape;
use kb_protocol::spark::light::Base;
use kb_protocol::spark::macros::{MacroStep, Play};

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
    // The lights don't need the drawing.
    assert!(check(&none).is_empty());
}

#[test]
fn a_keyboard_that_makes_no_sense_is_told() {
    let s = opened(&Sim::ak980_max()).read_all().unwrap();
    let mut bad = s.clone();
    bad.areas[0].effect.0[1] = bad.areas[0].effects;
    assert_eq!(check(&bad), [Reason::Effect { area: 0 }]);
    let mut bad = s.clone();
    bad.areas[1].effect.0.pop();
    assert_eq!(check(&bad), [Reason::Effect { area: 1 }], "a damaged file");
    let mut odd = s.clone();
    odd.areas[1].effect.0[2] = 101;
    assert!(check(&odd).is_empty(), "odd, and still the person's light");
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
fn read(sim: &Sim) -> (Spark, SparkSnapshot, Light) {
    let mut kb = opened(sim);
    let s = kb.read_all().unwrap();
    let area = s.area(0).unwrap();
    let light = Light { effect: area.effect().unwrap(), palette: area.palette().unwrap() };
    (kb, s, light)
}

/// `light` with a value of its effect changed.
fn with(light: Light, change: impl Fn(&mut Base)) -> Light {
    let mut base = light.effect.base();
    change(&mut base);
    Light { effect: Effect::chosen(base).unwrap(), ..light }
}

#[test]
fn a_save_writes_what_differs_once_and_reads_it_back() {
    let sim = Sim::ak980_max();
    let (mut kb, s, old) = read(&sim);
    assert!(!kb.set_light(0, &old).unwrap(), "the same: nothing to write");
    assert!(writes(&sim).is_empty());

    let new = with(old, |b| b.brightness -= 20);
    assert!(kb.set_light(0, &new).unwrap());
    assert_eq!(writes(&sim), [[5, 2, 0, 0, 1, 3, 60, 50]], "the effect alone");
    assert_eq!(sim.state().profile().areas[0].base, [1, 3, 60, 50, 0, 0]);

    // A colour: the palette first, then the effect that uses it.
    let mut new = with(new, |b| b.colour = 1);
    new.palette = new.palette.with(1, [9, 8, 7]).unwrap();
    kb.set_light(0, &new).unwrap();
    let sent = writes(&sim);
    assert_eq!((sent.len(), sent[1][3], sent[2][..4].to_vec()), (3, 1, vec![5, 2, 0, 0]));
    assert_eq!(sim.state().profile().areas[0].palette[4..7], [7, 8, 9]);

    // And back to what the backup says, byte for byte.
    assert_eq!(kb.restore_lights(&s).unwrap(), [0]);
    assert_eq!(kb.read_all().unwrap(), s);
    assert_eq!(kb.restore_lights(&s).unwrap(), [] as [u8; 0]);
}

#[test]
fn the_first_write_changes_nothing() {
    for silent in [false, true] {
        let sim = Sim::ak980_max();
        // Also when nobody could choose it.
        sim.state().profile_mut().areas[0].base = [1, 3, 80, 50, 0, 8];
        let (mut kb, s, _) = read(&sim);
        sim.state().faults.silent_writes = silent;
        assert_eq!(kb.rewrite_effect(0).unwrap(), !silent);
        assert_eq!(writes(&sim), [[5, 2, 0, 0, 1, 3, 80, 50, 0, 8]]);
        assert_eq!(kb.read_all().unwrap(), s);
    }
}

#[test]
fn a_write_is_never_repeated_by_itself() {
    // Not answered, but done: the read-back tells.
    let sim = Sim::ak980_max();
    let (mut kb, _, old) = read(&sim);
    let new = with(old, |b| b.brightness = 10);
    sim.state().faults.silent_writes = true;
    assert!(kb.set_light(0, &new).unwrap());
    assert_eq!(writes(&sim).len(), 1);

    // Answered, but not done.
    let sim = Sim::ak980_max();
    let (mut kb, _, _) = read(&sim);
    sim.state().faults.ignore_writes = true;
    assert!(matches!(kb.set_light(0, &new), Err(SparkError::Readback("effect"))));
    assert_eq!(writes(&sim).len(), 1);

    // The old value for a while, then the new one.
    let sim = Sim::ak980_max();
    let (mut kb, _, _) = read(&sim);
    sim.state().faults.stale_reads = 3;
    assert!(kb.set_light(0, &new).unwrap());
    assert_eq!(writes(&sim).len(), 1);

    // Refused.
    let sim = Sim::ak980_max();
    let (mut kb, s, old) = read(&sim);
    sim.state().faults.highest_effect = Some(3);
    let other = with(old, |b| b.effect = 19);
    assert!(matches!(kb.set_light(0, &other), Err(SparkError::Readback("effect"))));
    kb.restore_lights(&s).unwrap();
    assert_eq!(sim.state().profile().areas[0].base, [1, 3, 80, 50, 0, 0]);
}

#[test]
fn an_effect_nobody_could_choose_goes_back_as_it_was() {
    let sim = Sim::ak980_max();
    let odd = [5, 3, 130, 255, 2, 8];
    sim.state().profile_mut().areas[0].base = odd;
    let (mut kb, s, old) = read(&sim);
    assert!(check(&s).is_empty());
    let plain = Base { on: 1, effect: 4, brightness: 50, speed: 50, direction: 0, colour: 0 };
    kb.set_light(0, &Light { effect: Effect::chosen(plain).unwrap(), ..old }).unwrap();
    assert!(kb.set_light(0, &old).is_err(), "nobody chose it");
    assert_eq!(kb.restore_lights(&s).unwrap(), [0]);
    assert_eq!(sim.state().profile().areas[0].base, odd);
}

#[test]
fn what_it_does_not_have_is_not_written() {
    let sim = Sim::ak980_max();
    let (mut kb, _, old) = read(&sim);
    let mut palette = old.palette;
    palette.0[2].rgb = [1, 1, 1];
    let old = old.effect.base();
    for (area, base) in [
        (0, Base { effect: 20, ..old }),
        (1, Base { effect: 5, ..old }),
        (0, Base { on: 3, ..old }),
        (0, Base { brightness: 101, ..old }),
        (0, Base { colour: 8, ..old }),
    ] {
        // Not even the colours, which would be fine: both or nothing.
        let b = base;
        let raw = [5, 1, area, 0, b.on, b.effect, b.brightness, b.speed, b.direction, b.colour];
        let effect = Effect::as_read(&frame::wire(&raw)[1..]).unwrap();
        assert!(kb.set_light(area, &Light { effect, palette }).is_err(), "{base:?}");
    }
    assert!(writes(&sim).is_empty());
}

#[test]
fn a_profile_switched_during_a_save_stops_it() {
    let sim = Sim::ak980_max();
    let (mut kb, s, old) = read(&sim);
    let new = with(old, |b| b.brightness = 10);
    sim.state().switch_profile(2);
    // Seen before the save: it goes to the profile that is active, which the
    // caller has to have read first.
    assert!(matches!(kb.restore_lights(&s), Err(SparkError::OtherProfile { now: 2, wanted: 0 })));
    // Seen only after the read: nothing goes out.
    let n = sim.state().requests.len();
    sim.state().faults.switched = Some((n + 2, 3));
    assert!(matches!(kb.set_light(0, &new), Err(SparkError::Changed)));
    assert!(writes(&sim).is_empty());
}

#[test]
fn another_keyboards_backup_is_not_put_back() {
    let sim = Sim::ak980_max();
    let (mut kb, mut s, _) = read(&sim);
    s.device.board += 1;
    assert!(matches!(kb.restore_lights(&s), Err(SparkError::OtherKeyboard)));
    s.device.board -= 1;
    s.areas[0].effect.0[1] = 200;
    assert!(matches!(kb.restore_lights(&s), Err(SparkError::NotSane(_))));
    assert!(writes(&sim).is_empty());
}

#[test]
fn a_changed_magnetic_setting_is_noticed_whatever_else_happens() {
    for ignored in [false, true] {
        let sim = Sim::ak980_max();
        let (mut kb, s, old) = read(&sim);
        let cells = s.keys_there();
        let new = with(old, |b| b.brightness = 10);
        // As it should be: nothing but the light changes.
        assert!(kb.proving(&cells, |kb| kb.set_light(0, &new)).unwrap());
        // The keyboard changes a key's settings with the light, in a save
        // that works and in one that doesn't read back.
        {
            let mut st = sim.state();
            st.faults.touched = Some(44);
            st.faults.highest_effect = ignored.then_some(0);
        }
        let save = kb.proving(&cells, |kb| kb.set_light(0, &old));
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

// Cells of the drawing: `Tab Q W` in row 2, `Caps A` in row 3.
const Q: u8 = 43;
const W: u8 = 44;
const A: u8 = 64;

fn keys(list: &[(u8, u16)]) -> std::collections::BTreeMap<u8, Code> {
    list.iter().map(|&(cell, code)| (cell, Code(code))).collect()
}

fn held(sim: &Sim, cell: u8) -> u16 {
    sim.state().profile().keys[0][usize::from(cell)]
}

fn key_writes(sim: &Sim) -> Vec<Vec<u8>> {
    sim.state().requests.iter().filter(|r| r[..2] == [3, 4]).map(|r| r[..7].to_vec()).collect()
}

#[test]
fn a_key_is_changed_alone_and_put_back() {
    let sim = Sim::ak980_max();
    let (mut kb, s, _) = read(&sim);
    assert_eq!([held(&sim, Q), held(&sim, W), held(&sim, A)], [0x14, 0x1A, 0x04]);
    // A is what it is already; W and Q differ.
    let wanted = keys(&[(Q, 0x48), (W, 0x1106), (A, 0x04)]);
    assert_eq!(kb.set_keys(System::Windows, &wanted).unwrap(), 2);
    assert_eq!(key_writes(&sim), [[3, 4, 0, 2, 1, 0x48, 0], [3, 4, 0, 2, 2, 0x06, 0x11]]);
    let now = kb.read_all().unwrap();
    for cell in s.keys_there() {
        let changed = [Q, W].contains(&cell);
        assert_eq!(now.code(0, cell) != s.code(0, cell), changed, "cell {cell}");
    }
    assert_eq!((&now.keys[1..], &now.own, &now.areas), (&s.keys[1..], &s.own, &s.areas), "and nothing else");

    assert_eq!(kb.restore_keys(&s).unwrap(), (2, vec![]));
    assert_eq!(kb.read_all().unwrap(), s);
    assert_eq!(kb.restore_keys(&s).unwrap(), (0, vec![]));
}

#[test]
fn a_key_with_a_function_of_its_own_is_left_alone() {
    let sim = Sim::ak980_max();
    sim.state().profile_mut().advanced[usize::from(W)][0] = 6;
    let (mut kb, s, _) = read(&sim);
    let fn_key = snapshot::find_key(&s, Code(0xF101)).unwrap();
    let knob = snapshot::find_key(&s, Code(0x20E2)).unwrap();
    for (cell, code, why) in [
        (fn_key, 0x04, Kept::Own),
        (Q, 0xF200, Kept::Own),
        (Q, 0xF101, Kept::Own),
        (W, 0x04, Kept::Advanced),
        (knob, 0x04, Kept::NoKey),
        (20, 0x04, Kept::NoKey),
        (126, 0x04, Kept::NoKey),
        (255, 0x04, Kept::NoKey),
    ] {
        // The other key could be changed: all or none.
        let refused = kb.set_keys(System::Windows, &keys(&[(A, 0x05), (cell, code)]));
        assert!(matches!(refused, Err(SparkError::KeptKey { cell: c, why: w }) if (c, w) == (cell, why)), "{cell}");
    }
    // A code the app doesn't build goes only back to where it was.
    assert!(matches!(kb.set_keys(System::Windows, &keys(&[(Q, 0x5001)])), Err(SparkError::Blocked(_))));
    assert!(key_writes(&sim).is_empty());
}

#[test]
fn a_backups_keys_go_back_except_those_to_be_left_alone() {
    let sim = Sim::ak980_max();
    sim.state().profile_mut().keys[0][usize::from(Q)] = 0x5001;
    let (mut kb, s, _) = read(&sim);
    kb.set_keys(System::Windows, &keys(&[(Q, 0x04), (A, 0x05)])).unwrap();
    // Meanwhile AJAZZ's program gave W another key and A an advanced
    // function.
    {
        let mut st = sim.state();
        let p = st.profile_mut();
        p.keys[0][usize::from(W)] = 0x06;
        p.advanced[usize::from(A)][0] = 1;
    }
    assert_eq!(kb.restore_keys(&s).unwrap(), (2, vec![A]));
    assert_eq!([held(&sim, Q), held(&sim, W), held(&sim, A)], [0x5001, 0x1A, 0x05]);
}

#[test]
fn keys_are_written_to_the_system_and_profile_they_are_for() {
    let sim = Sim::ak980_max();
    let (mut kb, s, _) = read(&sim);
    assert!(matches!(kb.set_keys(System::Mac, &keys(&[(Q, 4)])), Err(SparkError::OtherSystem)));
    sim.state().system = 1;
    assert!(matches!(kb.restore_keys(&s), Err(SparkError::OtherSystem)));
    sim.state().system = 0;
    sim.state().switch_profile(1);
    assert!(matches!(kb.restore_keys(&s), Err(SparkError::OtherProfile { now: 1, wanted: 0 })));
    // The profile is switched while the keys are looked at.
    let n = sim.state().requests.len();
    sim.state().faults.switched = Some((n + 3, 2));
    assert!(matches!(kb.set_keys(System::Windows, &keys(&[(Q, 4)])), Err(SparkError::Changed)));
    assert!(key_writes(&sim).is_empty());
}

#[test]
fn a_key_that_does_not_read_back_is_an_error_and_is_not_written_again() {
    for (ignored, neighbour) in [(true, None), (false, Some(usize::from(W)))] {
        let sim = Sim::ak980_max();
        let (mut kb, _, _) = read(&sim);
        {
            let mut st = sim.state();
            st.faults.ignore_writes = ignored;
            st.faults.neighbour = neighbour;
        }
        assert!(matches!(kb.set_keys(System::Windows, &keys(&[(Q, 4)])), Err(SparkError::Readback("keys"))));
        assert_eq!(key_writes(&sim).len(), 1);
    }
    // Done and not answered: the row tells.
    let sim = Sim::ak980_max();
    let (mut kb, s, _) = read(&sim);
    sim.state().faults.silent_writes = true;
    let cells = s.keys_there();
    assert_eq!(kb.proving(&cells, |kb| kb.set_keys(System::Windows, &keys(&[(Q, 4)]))).unwrap(), 1);
    // And a changed magnetic setting is noticed here too.
    sim.state().faults.touched = Some(usize::from(A));
    let save = kb.proving(&cells, |kb| kb.set_keys(System::Windows, &keys(&[(Q, 5)])));
    assert!(matches!(save, Err(SparkError::MagneticChanged(c)) if c == [A]));
}

fn made(count: u16) -> NewMacro {
    let step = |n: u16| MacroStep { down: n % 2 == 0, delay_ms: 10 + n, code: 4 + (n / 2) % 26 };
    NewMacro { steps: (0..count).map(step).collect(), play: Play::Times(0), times: 2 }
}

fn macro_writes(sim: &Sim) -> Vec<[u8; 4]> {
    let writes = |r: &&Vec<u8>| r[0] == 7 && (r[1] == 2 || r[1] == 4);
    sim.state().requests.iter().filter(writes).map(|r| [r[0], r[1], r[2], r[3]]).collect()
}

/// An AK980 MAX whose owner has a macro in slot 2, with a mouse button in it
/// and in a play mode the app doesn't write, and a key that plays slot 15.
fn with_macro() -> Sim {
    let sim = Sim::ak980_max();
    {
        let mut st = sim.state();
        let p = st.profile_mut();
        let steps = [[0x00, 0x41, 10, 0x80], [0x00, 0x41, 0, 0]];
        p.macros[2] = sim::MacroState { head: [1, 2, 0, 5, 0, 1], steps: steps.to_vec() };
        p.keys[0][usize::from(Q)] = 0xF50F;
    }
    sim
}

#[test]
fn a_macro_goes_into_a_free_slot_and_out_again() {
    let sim = with_macro();
    let (mut kb, s, _) = read(&sim);
    let slot = macros::free_slot(&s).unwrap();
    assert_eq!(slot, 14, "15 is empty, and a key plays it");
    kb.set_macro(slot, &made(17)).unwrap();
    assert_eq!(macro_writes(&sim), [[7, 2, 14, 1], [7, 4, 14, 0], [7, 4, 14, 1]]);
    let now = kb.read_all().unwrap();
    assert_eq!(snapshot::steps(now.macros.iter().find(|m| m.slot == 14).unwrap()), made(17).steps);
    assert_eq!((&now.macros[0], &now.keys, &now.own), (&s.macros[0], &s.keys, &s.own), "and nothing else");

    kb.restore_macro(&s, slot).unwrap();
    assert_eq!(kb.read_all().unwrap(), s);
}

#[test]
fn a_macro_that_was_there_goes_back_byte_for_byte() {
    let sim = with_macro();
    let (mut kb, s, _) = read(&sim);
    let held = sim.state().profile().macros[2].clone();
    kb.set_macro(2, &made(31)).unwrap();
    assert_ne!(sim.state().profile().macros[2], held);
    kb.restore_macro(&s, 2).unwrap();
    assert_eq!(sim.state().profile().macros[2], held);
    sim.state().switch_profile(1);
    assert!(matches!(kb.restore_macro(&s, 2), Err(SparkError::OtherProfile { .. })));
}

#[test]
fn a_macro_that_cannot_be_is_not_written() {
    let sim = with_macro();
    let (mut kb, _, _) = read(&sim);
    // 960 steps for all of them together, and two are taken.
    assert!(matches!(kb.set_macro(0, &made(959)), Err(SparkError::MacroRoom { free: 958 })));
    for new in [
        made(0),
        made(961),
        NewMacro { times: 0, ..made(2) },
        NewMacro { play: Play::Times(1), ..made(2) },
        NewMacro { steps: vec![MacroStep { down: true, delay_ms: 1, code: 0x4100 }], ..made(1) },
        NewMacro { steps: vec![MacroStep { down: true, delay_ms: 1, code: 0xF200 }], ..made(1) },
        NewMacro { steps: vec![MacroStep { down: true, delay_ms: 0x8000, code: 4 }], ..made(1) },
    ] {
        assert!(kb.set_macro(0, &new).is_err(), "{new:?}");
    }
    assert!(kb.set_macro(16, &made(2)).is_err());
    // One that couldn't be put back is not written over.
    sim.state().profile_mut().macros[5].head = [7, 0, 0, 0, 0, 0];
    assert!(kb.set_macro(5, &made(2)).is_err());
    assert!(macro_writes(&sim).is_empty());
    kb.set_macro(0, &made(958)).unwrap();
    assert_eq!(macro_writes(&sim).len(), 1 + 64);
}

#[test]
fn a_macro_half_written_is_an_error() {
    let sim = Sim::ak980_max();
    let (mut kb, s, _) = read(&sim);
    sim.state().faults.lost_part = Some(1);
    assert!(matches!(kb.set_macro(0, &made(31)), Err(SparkError::Readback("macro"))));
    assert_eq!(macro_writes(&sim).len(), 4, "each packet once");
    sim.state().faults.lost_part = None;
    kb.restore_macro(&s, 0).unwrap();
    assert_eq!(kb.read_all().unwrap(), s);
    // The profile is switched as the head goes out: no packet follows it.
    let n = sim.state().requests.len();
    sim.state().faults.switched = Some((n + 16 + 1, 1));
    assert!(matches!(kb.set_macro(0, &made(31)), Err(SparkError::Changed)));
    assert_eq!(macro_writes(&sim).len(), 4 + 1 + 1);
}

#[test]
fn a_backup_goes_back_whole_and_writes_only_what_differs() {
    let sim = with_macro();
    let (mut kb, s, old) = read(&sim);
    kb.set_macro(2, &made(4)).unwrap();
    kb.set_macro(7, &made(3)).unwrap();
    kb.set_keys(System::Windows, &keys(&[(W, 0x05), (A, 0xF507)])).unwrap();
    kb.set_light(0, &with(old, |b| b.brightness = 10)).unwrap();
    let back = kb.restore(&s).unwrap();
    assert_eq!(back, Restored { macros: vec![2, 7], keys: 2, kept: vec![], lights: vec![0] });
    assert_eq!(kb.read_all().unwrap(), s);

    // Nothing differs: nothing is written.
    let before = (writes(&sim).len(), key_writes(&sim).len(), macro_writes(&sim).len());
    assert_eq!(kb.restore(&s).unwrap(), Restored::default());
    assert_eq!((writes(&sim).len(), key_writes(&sim).len(), macro_writes(&sim).len()), before);

    // Another profile or system: nothing at all.
    kb.set_light(0, &with(old, |b| b.brightness = 10)).unwrap();
    let before = writes(&sim).len();
    sim.state().system = 1;
    assert!(matches!(kb.restore(&s), Err(SparkError::OtherSystem)));
    sim.state().system = 0;
    sim.state().switch_profile(3);
    assert!(matches!(kb.restore(&s), Err(SparkError::OtherProfile { .. })));
    assert_eq!(writes(&sim).len(), before);
}

#[test]
fn a_key_goes_back_to_what_the_factory_gave_it_whatever_that_is() {
    let sim = Sim::ak980_max();
    {
        // A gamepad button, which the app builds for no key.
        let mut st = sim.state();
        st.factory[0][usize::from(Q)] = 0x5001;
        st.profile_mut().keys[0][usize::from(Q)] = 0x05;
    }
    let (mut kb, _, _) = read(&sim);
    assert!(kb.set_keys(System::Windows, &keys(&[(W, 0x5001)])).is_err(), "not this key's");
    assert!(kb.set_keys(System::Windows, &keys(&[(Q, 0x5002)])).is_err());
    assert_eq!(kb.set_keys(System::Windows, &keys(&[(Q, 0x5001), (W, 0x06)])).unwrap(), 2);
    assert_eq!([held(&sim, Q), held(&sim, W)], [0x5001, 0x06]);
}

#[test]
fn a_macro_is_taken_out_or_plays_another_way() {
    let sim = with_macro();
    let (mut kb, s, _) = read(&sim);
    // The steps stay, the mouse button among them.
    kb.set_macro_play(2, Play::WhileHeldStop, 1).unwrap();
    let held = sim.state().profile().macros[2].clone();
    assert_eq!((held.head, held.steps.len()), ([1, 2, 0, 0xFF, 0xFF, 4], 2));
    assert!(kb.set_macro_play(3, Play::Times(0), 1).is_err(), "there is none");
    kb.clear_macro(2).unwrap();
    assert!(kb.read_all().unwrap().macros.is_empty());
    kb.restore(&s).unwrap();
    assert_eq!(kb.read_all().unwrap(), s);
}

#[test]
fn the_keyboards_own_drawing_is_its_models() {
    for (sim, keys, knob_x) in [(Sim::ak980_max(), 95, 20.0), (Sim::ak820_v2(), 82, 14.5)] {
        let (_, s, _) = read(&sim);
        let told = drawing::told(&s).unwrap();
        assert_eq!(told.keys.len(), keys);
        assert!(told.knob.is_some_and(|k| k.d == 1.0 && k.x > knob_x - 5.0));
        let base = &kb_devices::catalogue().unwrap()[0];
        let m = kb_devices::drawn::model(base, &told).unwrap();
        let g = m.geometry.as_ref().unwrap();
        let key = |id: &str| g.keys.iter().find(|k| k.id == id).unwrap();
        assert_eq!((key("q").led, key("a").led, key("w").hid), (Q, A, 0x1A));
        assert_eq!((key("fn").label.as_str(), key("space").w), ("Fn", 6.25));
        let (q, w) = (key("q"), key("w"));
        assert_eq!((w.x - q.x, w.y), (1.0, q.y));
        assert!(g.keys.iter().all(|k| k.x + k.w <= g.width + 0.01 && k.y + k.h <= g.height + 0.01));
        assert!(!g.keys.iter().any(|k| k.label.is_empty()), "every key has a name");
    }
    // What the user set on a key is not what is printed on it.
    let sim = Sim::ak980_max();
    sim.state().profile_mut().keys[0][usize::from(Q)] = 0x05;
    let (_, mut s, _) = read(&sim);
    assert_eq!(drawing::told(&s).unwrap().keys.iter().find(|k| k.led == Q).unwrap().hid, 0x14);
    s.factory.clear();
    assert!(drawing::told(&s).is_none(), "an old protocol can't tell");
}
