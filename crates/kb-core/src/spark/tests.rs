use super::macros::{Halfway, Left, Over};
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

/// What a device that is not taken said is the thing to look at: whole, and
/// without its serial number.
#[test]
fn a_device_that_is_not_taken_still_says_what_it_answered() {
    let long = Duration::from_secs(10);
    for (kind, bootloader) in [(2, false), (1, true)] {
        let sim = Sim::ak820_v2();
        {
            let mut s = sim.state();
            (s.kind, s.bootloader) = (kind, bootloader);
        }
        let Err(unmet) = sim.open_to_ask(long) else { panic!("taken") };
        assert!(matches!(unmet.why, SparkError::Stopped(_)));
        let heads: Vec<&[u8]> = unmet.replies.iter().map(|r| &r[..3]).collect();
        assert_eq!(heads, [[1, 1, 1], [1, 2, kind]]);
        assert!(unmet.replies.iter().all(|r| r.len() == 64));
        assert_eq!(unmet.replies[1][frame::SERIAL], [0; 12], "its serial number");
        assert!(unmet.strays.is_empty());
    }
    // Something else answers: what it is about, and no more of it.
    let sim = Sim::ak820_v2();
    {
        let mut s = sim.state();
        s.faults.mute_from = Some(1);
        s.faults.before = vec![(1, vec![0x0B, 1, 2, 3, 4, 5]), (2, vec![2, 3, 3, 1, 5, b'O', b'y', b'u', b'n'])];
    }
    let Err(unmet) = sim.open_to_ask(long) else { panic!("taken") };
    assert!(matches!(unmet.why, SparkError::Timeout(_)) && unmet.replies.is_empty());
    assert_eq!(unmet.strays, [[0x0B, 1, 2, 3], [2, 3, 3, 1]]);
}

#[test]
fn a_slow_keyboard_is_asked_no_longer_than_the_limit() {
    let sim = Sim::ak820_v2();
    {
        let mut s = sim.state();
        s.wait = Duration::from_secs(1);
        s.faults.slow = Duration::from_millis(30);
    }
    let start = Instant::now();
    let why = match sim.open_to_ask(Duration::from_millis(300)) {
        Ok(mut kb) => kb.read_board().unwrap_err(),
        Err(unmet) => unmet.why,
    };
    assert!(matches!(why, SparkError::TooSlow), "{why}");
    assert!(start.elapsed() >= Duration::from_millis(300) && sim.state().requests.len() < 25);
    // Without a limit it is only slow.
    sim.state().faults.slow = Duration::from_millis(1);
    opened(&sim).read_board().unwrap();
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
    assert_eq!(kb.watch(), Watch { notices: 1, foreign: 2, ..Watch::default() });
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
        assert_eq!(s.own.len(), 126, "also where the drawing has no key");
        assert!(s.own.iter().all(|k| k.magnetic.0[..] == p.magnetic[usize::from(k.cell)][..]));
        assert_eq!(s.own.iter().filter(|k| k.has_function()).map(|k| k.cell).collect::<Vec<_>>(), [25]);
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
    // The user switches the profile, at any moment after the question which
    // one it is.
    for n in (6..=requests).step_by(7) {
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
    // It says its switches are magnetic, and not how they are set: nobody
    // could tell whether a save left them alone.
    assert_eq!(check(&s), [Reason::NoMagnetic]);
    sim.state().features[0] = 1;
    assert!(check(&opened(&sim).read_all().unwrap()).is_empty(), "a mechanical one has none");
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
    bad.own[22].magnetic.0.clear();
    assert_eq!(check(&bad), [Reason::NoMagnetic], "one key's are missing");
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

/// Everything that was written.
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

fn kept(_: &Proof) -> Result<()> {
    Ok(())
}

#[test]
fn a_save_writes_what_differs_once_and_reads_it_back() {
    let sim = Sim::ak980_max();
    let (mut kb, s, old) = read(&sim);
    assert!(!kb.set_light(&s, 0, &old).unwrap(), "the same: nothing to write");
    assert!(writes(&sim).is_empty());

    let new = with(old, |b| b.brightness -= 20);
    assert!(kb.set_light(&s, 0, &new).unwrap());
    assert_eq!(writes(&sim), [[5, 2, 0, 0, 1, 3, 60, 50]], "the effect alone");
    assert_eq!(sim.state().profile().areas[0].base, [1, 3, 60, 50, 0, 0]);

    // A colour: the palette first, then the effect, also when that stays.
    let mut new = new;
    new.palette = new.palette.with(1, [9, 8, 7]).unwrap();
    kb.set_light(&s, 0, &new).unwrap();
    let sent = writes(&sim);
    assert_eq!((sent.len(), sent[1][3], sent[2].clone()), (3, 1, vec![5, 2, 0, 0, 1, 3, 60, 50]));
    assert_eq!(sim.state().profile().areas[0].palette[4..7], [7, 8, 9]);

    // And back to what the backup says, byte for byte.
    assert_eq!(kb.restore_lights(&s).unwrap(), [0]);
    assert_eq!(kb.read_all().unwrap(), s);
    assert_eq!(kb.restore_lights(&s).unwrap(), [] as [u8; 0]);
}

#[test]
fn a_colours_fourth_byte_is_the_keyboards() {
    let sim = Sim::ak980_max();
    sim.state().profile_mut().areas[0].palette[3] = 7;
    let (mut kb, s, old) = read(&sim);
    // Chosen colours have none, and the keyboard's own are no difference.
    let mut same = old;
    same.palette = old.palette.with(2, old.palette.0[2].rgb).unwrap();
    assert!(!kb.set_light(&s, 0, &same).unwrap());
    // The brightness alone, with the colours as they were read: these stay.
    assert!(kb.set_light(&s, 0, &with(old, |b| b.brightness = 10)).unwrap());
    assert_eq!((writes(&sim).len(), sim.state().profile().areas[0].palette[3]), (1, 7));
    let mut new = old;
    new.palette = old.palette.with(2, [1, 2, 3]).unwrap();
    kb.set_light(&s, 0, &new).unwrap();
    assert_eq!(sim.state().profile().areas[0].palette[3], 0);
    kb.restore_lights(&s).unwrap();
    assert_eq!(sim.state().profile().areas[0].palette[3], 7, "it reported that itself");
}

#[test]
fn the_first_write_changes_nothing() {
    for silent in [false, true] {
        let sim = Sim::ak980_max();
        // Also when nobody could choose it.
        sim.state().profile_mut().areas[0].base = [1, 3, 80, 50, 0, 8];
        let (mut kb, s, _) = read(&sim);
        sim.state().faults.silent_writes = silent;
        assert_eq!(kb.rewrite_effect(&s, 0).unwrap(), !silent);
        assert_eq!(writes(&sim), [[5, 2, 0, 0, 1, 3, 80, 50, 0, 8]]);
        assert_eq!(kb.read_all().unwrap(), s);
    }
    // It holds the same afterwards, and still it doesn't know the command.
    let sim = Sim::ak980_max();
    let (mut kb, s, _) = read(&sim);
    sim.state().faults.refused = vec![[0, 0]];
    assert!(matches!(kb.rewrite_effect(&s, 0), Err(SparkError::Unknown(c)) if c == [5, 2, 0, 0]));
}

#[test]
fn a_write_is_never_repeated_by_itself() {
    let try_it = |change: &dyn Fn(&mut sim::Faults)| {
        let sim = Sim::ak980_max();
        let (mut kb, s, old) = read(&sim);
        change(&mut sim.state().faults);
        let r = kb.set_light(&s, 0, &with(old, |b| b.brightness = 10));
        assert_eq!(writes(&sim).len(), 1);
        r
    };
    // Not answered, but done: the read-back tells.
    assert!(try_it(&|f| f.silent_writes = true).unwrap());
    // Answered, but not done.
    assert!(matches!(try_it(&|f| f.ignore_writes = true), Err(SparkError::Readback("effect"))));
    // The old value for a while, then the new one.
    assert!(try_it(&|f| f.stale_reads = 3).unwrap());
    // Refused, and not done; refused, and done all the same.
    let refused = |done: bool| {
        try_it(&move |f| {
            f.refused = vec![[0, 0]];
            f.ignore_writes = !done;
        })
    };
    assert!(matches!(refused(false), Err(SparkError::Unknown(_))));
    assert!(refused(true).unwrap());

    // Another effect than asked for.
    let sim = Sim::ak980_max();
    let (mut kb, s, old) = read(&sim);
    sim.state().faults.highest_effect = Some(3);
    let other = with(old, |b| b.effect = 19);
    assert!(matches!(kb.set_light(&s, 0, &other), Err(SparkError::Readback("effect"))));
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
    kb.set_light(&s, 0, &Light { effect: Effect::chosen(plain).unwrap(), ..old }).unwrap();
    assert!(kb.set_light(&s, 0, &old).is_err(), "nobody chose it");
    assert_eq!(kb.restore_lights(&s).unwrap(), [0]);
    assert_eq!(sim.state().profile().areas[0].base, odd);
}

#[test]
fn what_could_not_go_back_is_not_written_over() {
    let sim = Sim::ak980_max();
    let (mut kb, s, old) = read(&sim);
    // An effect it doesn't say it has runs now.
    sim.state().profile_mut().areas[0].base[1] = 30;
    let new = with(old, |b| b.brightness = 10);
    assert!(matches!(kb.set_light(&s, 0, &new), Err(SparkError::Blocked(_))));
    assert!(writes(&sim).is_empty());
    // The backup's light takes its place all the same.
    assert_eq!(kb.restore_lights(&s).unwrap(), [0]);
    assert_eq!(kb.read_all().unwrap(), s);
}

#[test]
fn what_it_does_not_have_is_not_written() {
    let sim = Sim::ak980_max();
    let (mut kb, s, old) = read(&sim);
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
        assert!(kb.set_light(&s, area, &Light { effect, palette }).is_err(), "{base:?}");
    }
    assert!(writes(&sim).is_empty());
}

#[test]
fn a_save_never_reaches_another_profile() {
    // The user or another program switches the profile right before any one
    // of the save's requests, and the keyboard says so or not.
    let mut landed = Vec::new();
    for silently in [false, true] {
        for after in 1.. {
            let sim = Sim::ak980_max();
            let (mut kb, s, old) = read(&sim);
            let mut new = with(old, |b| b.brightness = 10);
            new.palette = old.palette.with(1, [1, 2, 3]).unwrap();
            let others = sim.state().profiles[2].clone();
            let at = sim.state().requests.len() + after;
            let fault = Some((at, 2));
            match silently {
                true => sim.state().faults.switched_silently = fault,
                false => sim.state().faults.switched = fault,
            }
            let r = kb.set_light(&s, 0, &new);
            let state = sim.state();
            if state.requests.len() < at {
                r.unwrap();
                break;
            }
            let what = format!("silently: {silently}, before request {after}: {r:?}");
            let wrote = state.requests[at - 1][..2] == [5, 2];
            assert_eq!(state.profiles[2] != others, wrote, "{what}");
            if wrote {
                // The packet was already on its way.
                landed.push(after);
                assert!(matches!(r, Err(SparkError::Changed)), "{what}");
                assert!(state.requests[at..].iter().all(|r| r[..2] != [5, 2]), "{what}");
            } else {
                let stopped = matches!(r, Err(SparkError::Changed | SparkError::OtherProfile { now: 2, wanted: 0 }));
                assert!(stopped, "{what}");
            }
        }
    }
    assert_eq!(landed.len(), 4, "the colours and the effect, twice: {landed:?}");

    // Another program says it switched, and nothing else does. Asked, the
    // keyboard says it is still on the first one: that counts too.
    let sim = Sim::ak980_max();
    let (mut kb, _, _) = read(&sim);
    let before = kb.watch().profile_changes;
    sim.state().says(&[2, 3, 2, 1]);
    kb.ask(Read::System).unwrap();
    assert_eq!(kb.watch().profile_changes, before + 1);
    kb.ask(Read::Profile).unwrap();
    assert_eq!(kb.watch().profile_changes, before + 2);
    // Switched, and nobody said so until it was asked.
    sim.state().active = 3;
    assert_eq!(kb.read_all().unwrap().profile, 3);
    assert_eq!(kb.watch().profile_changes, before + 3);
}

#[test]
fn another_keyboards_backup_is_not_put_back() {
    let sim = Sim::ak980_max();
    let (mut kb, s, old) = read(&sim);
    let new = with(old, |b| b.brightness = 10);
    let changes: [fn(&mut SparkSnapshot); 4] = [
        |s| s.device.board += 1,
        |s| s.device.firmware[3] += 1,
        |s| s.device.protocol[2] += 1,
        |s| s.device.switches = 1,
    ];
    for change in changes {
        let mut other = s.clone();
        change(&mut other);
        assert!(matches!(kb.restore_lights(&other), Err(SparkError::OtherKeyboard)));
        assert!(matches!(kb.set_light(&other, 0, &new), Err(SparkError::OtherKeyboard)));
        assert!(matches!(kb.rewrite_effect(&other, 0), Err(SparkError::OtherKeyboard)));
    }
    let mut bad = s.clone();
    bad.areas[0].effect.0[1] = 200;
    assert!(matches!(kb.restore_lights(&bad), Err(SparkError::NotSane(_))));
    assert!(matches!(kb.set_light(&bad, 0, &new), Err(SparkError::NotSane(_))));
    sim.state().switch_profile(1);
    assert!(matches!(kb.restore_lights(&s), Err(SparkError::OtherProfile { now: 1, wanted: 0 })));
    assert!(writes(&sim).is_empty());
}

#[test]
fn a_restore_goes_on_with_the_rest() {
    let sim = Sim::ak980_max();
    let (mut kb, s, _) = read(&sim);
    {
        let mut st = sim.state();
        for a in &mut st.profile_mut().areas {
            (a.base[2], a.palette[0]) = (10, 99);
        }
        // The colours of the keys don't take.
        st.faults.ignored = vec![[0, 1]];
    }
    assert!(matches!(kb.restore_lights(&s), Err(SparkError::Readback("colours"))));
    {
        let st = sim.state();
        let (now, old) = (&st.profile().areas, Sim::ak980_max().state().profile().areas.clone());
        assert_eq!((now[0].base, &now[1]), (old[0].base, &old[1]), "all but the colours that don't take");
    }
    assert_eq!(writes(&sim).len(), 4);
}

#[test]
fn a_light_goes_back_after_the_cable_was_out() {
    let sim = Sim::ak980_max();
    let (mut kb, s, old) = read(&sim);
    sim.state().faults.gone_after_write = true;
    let e = kb.set_light(&s, 0, &with(old, |b| b.brightness = 10)).unwrap_err();
    assert!(e.needs_reopen(), "{e}");
    assert_ne!(sim.state().profile().areas[0].base[2], 80);
    sim.state().faults = sim::Faults::default();
    let mut again = opened(&sim);
    assert_eq!(again.restore_lights(&s).unwrap(), [0]);
    assert_eq!(again.read_all().unwrap(), s);
}

#[test]
fn a_changed_magnetic_setting_is_noticed_whatever_else_happens() {
    for ignored in [false, true] {
        let sim = Sim::ak980_max();
        let (mut kb, mut s, old) = read(&sim);
        let new = with(old, |b| b.brightness = 10);
        // As it should be: nothing but the light changes.
        assert!(kb.proving(&s, kept, |kb| kb.set_light(&s, 0, &new)).unwrap());
        // The keyboard changes a key's settings with the light, in a save
        // that works and in one that doesn't read back. Cell 125 has no key.
        {
            let mut st = sim.state();
            st.faults.touched = Some(if ignored { 125 } else { 44 });
            st.faults.highest_effect = ignored.then_some(0);
        }
        // Nor does it matter what the drawing says.
        s.places.0.fill(0);
        let save = kb.proving(&s, kept, |kb| kb.set_light(&s, 0, &old));
        let cell = if ignored { 125 } else { 44 };
        assert!(matches!(save, Err(SparkError::MagneticChanged(c)) if c == [cell]), "ignored: {ignored}");
        // Nothing more goes out, whoever asks.
        let sent = writes(&sim).len();
        assert!(matches!(kb.restore_lights(&s), Err(SparkError::Locked)));
        assert!(matches!(kb.set_light(&s, 0, &new), Err(SparkError::Locked)));
        assert!(matches!(kb.rewrite_effect(&s, 0), Err(SparkError::Locked)));
        assert!(matches!(kb.proving(&s, kept, |kb| kb.set_light(&s, 0, &new)), Err(SparkError::Locked)));
        assert_eq!(writes(&sim).len(), sent);
    }
}

#[test]
fn without_a_proof_nothing_is_written() {
    // A magnetic keyboard that stops telling its settings.
    let sim = Sim::ak980_max();
    let (mut kb, s, old) = read(&sim);
    let new = with(old, |b| b.brightness = 10);
    sim.state().faults.unknown = vec![(4, 1)];
    let save = kb.proving(&s, kept, |kb| kb.set_light(&s, 0, &new));
    assert!(matches!(save, Err(SparkError::NotSane(r)) if r == [Reason::NoMagnetic]));
    sim.state().faults.unknown.clear();
    // One that couldn't be stored.
    let full = |_: &Proof| Err(SparkError::NotKept("disk full".into()));
    let save = kb.proving(&s, full, |kb| kb.set_light(&s, 0, &new));
    assert!(matches!(save, Err(SparkError::NotKept(_))));
    assert!(writes(&sim).is_empty());
    // A save that wrote nothing needs no comparison.
    let asked = sim.state().requests.len();
    assert!(!kb.proving(&s, kept, |kb| kb.set_light(&s, 0, &old)).unwrap());
    assert!(sim.state().requests.len() - asked < 300);
}

#[test]
fn a_save_that_was_not_compared_closes_the_keyboard_until_it_is() {
    for touched in [false, true] {
        let sim = Sim::ak980_max();
        let (mut kb, s, old) = read(&sim);
        let new = with(old, |b| b.brightness = 10);
        {
            let mut st = sim.state();
            st.faults.gone_after_write = true;
            st.faults.touched = touched.then_some(44);
        }
        let stored = std::cell::RefCell::new(None);
        let keep = |p: &Proof| {
            *stored.borrow_mut() = Some(serde_json::to_string(p).unwrap());
            Ok(())
        };
        let Err(SparkError::Unproven(proof)) = kb.proving(&s, keep, |kb| kb.set_light(&s, 0, &new)) else {
            panic!("the cable went before the comparison");
        };
        let on_disk: Proof = serde_json::from_str(stored.borrow().as_deref().unwrap()).unwrap();
        assert_eq!(on_disk, *proof);
        assert!(matches!(kb.restore_lights(&s), Err(SparkError::Unproven(_) | SparkError::Transport(_))));

        // The next connection, on another profile first.
        sim.state().faults = sim::Faults::default();
        let sent = writes(&sim).len();
        let mut kb = opened(&sim);
        // With another firmware it says nothing.
        let mut other = on_disk.clone();
        other.device.firmware[3] += 1;
        assert!(!kb.owe(other));
        kb.prove().unwrap();
        assert!(kb.owe(on_disk));
        assert!(matches!(kb.restore_lights(&s), Err(SparkError::Unproven(_))));
        assert_eq!(writes(&sim).len(), sent);
        sim.state().switch_profile(1);
        assert!(matches!(kb.prove(), Err(SparkError::OtherProfile { now: 1, wanted: 0 })));
        sim.state().switch_profile(0);
        if touched {
            // Meanwhile its owner may have set it, or it is another one.
            assert!(matches!(kb.prove(), Err(SparkError::MagneticUnclear(c)) if c == [44]));
            kb.prove().unwrap();
            assert_eq!(kb.restore_lights(&s).unwrap(), [0], "no lock");
        } else {
            kb.prove().unwrap();
            assert_eq!(kb.restore_lights(&s).unwrap(), [0]);
            assert_eq!(kb.read_all().unwrap(), s);
        }
    }
}

#[test]
fn a_switched_profile_is_no_changed_magnetic_setting() {
    let sim = Sim::ak980_max();
    let (mut kb, s, old) = read(&sim);
    let new = with(old, |b| b.brightness = 10);
    let save = kb.proving(&s, kept, |kb| {
        let r = kb.set_light(&s, 0, &new);
        sim.state().switch_profile(1);
        r
    });
    assert!(matches!(save, Err(SparkError::Unproven(_))));
    sim.state().switch_profile(0);
    kb.prove().unwrap();
    kb.restore_lights(&s).unwrap();
}

#[test]
fn what_another_program_changed_locks_nothing() {
    let sim = Sim::ak980_max();
    let (mut kb, s, old) = read(&sim);
    let new = with(old, |b| b.brightness = 10);
    let save = kb.proving(&s, kept, |kb| {
        let r = kb.set_light(&s, 0, &new);
        let mut st = sim.state();
        st.profile_mut().magnetic[30][1] ^= 1;
        st.says(&[4, 2, 1, 9]);
        r
    });
    assert!(matches!(save, Err(SparkError::MagneticByOthers(c)) if c == [30]));
    kb.restore_lights(&s).unwrap();
    // A factory reset and a calibration are such changes too.
    for reply in [[2, 1, 0, 0], [2, 6, 0, 0], [6, 2, 1, 9]] {
        let before = kb.watch().magnetic;
        sim.state().says(&reply);
        kb.ask(Read::System).unwrap();
        assert_eq!(kb.watch().magnetic, before + 1, "{reply:?}");
    }
}

#[test]
fn another_programs_change_counts_from_the_proof_on() {
    let sim = Sim::ak980_max();
    let (mut kb, s, old) = read(&sim);
    let new = with(old, |b| b.brightness = 10);
    let save = kb.proving(&s, kept, |kb| {
        let r = kb.set_light(&s, 0, &new);
        sim.state().switch_profile(1);
        r
    });
    assert!(matches!(save, Err(SparkError::Unproven(_))));
    {
        // Before the comparison starts: what it says waits to be read.
        let mut st = sim.state();
        st.switch_profile(0);
        st.profile_mut().magnetic[30][1] ^= 1;
        st.says(&[4, 2, 1, 9]);
    }
    assert!(matches!(kb.prove(), Err(SparkError::MagneticByOthers(c)) if c == [30]));
    kb.restore_lights(&s).unwrap();
}

#[test]
fn a_changed_setting_found_late_on_the_same_connection_still_locks() {
    let sim = Sim::ak980_max();
    let (mut kb, s, old) = read(&sim);
    let new = with(old, |b| b.brightness = 10);
    sim.state().faults.touched = Some(44);
    let save = kb.proving(&s, kept, |kb| {
        let r = kb.set_light(&s, 0, &new);
        sim.state().switch_profile(1);
        r
    });
    assert!(matches!(save, Err(SparkError::Unproven(_))));
    sim.state().switch_profile(0);
    assert!(matches!(kb.prove(), Err(SparkError::MagneticChanged(c)) if c == [44]));
    assert!(matches!(kb.restore_lights(&s), Err(SparkError::Locked)));
}

#[test]
fn only_keys_have_to_tell_their_magnetic_settings() {
    for empty in [sim::Empty::Silent, sim::Empty::Refused] {
        let sim = Sim::ak980_max();
        sim.state().faults.empty_cells = Some(empty);
        let (mut kb, s, old) = read(&sim);
        assert!(check(&s).is_empty(), "{empty:?}: {:?}", check(&s));
        let told = s.own.iter().filter(|k| !k.magnetic.0.is_empty()).map(|k| k.cell).collect::<Vec<_>>();
        assert_eq!((told, s.own.len()), (s.real_keys(), 126));
        let new = with(old, |b| b.brightness = 10);
        assert!(kb.proving(&s, kept, |kb| kb.set_light(&s, 0, &new)).unwrap());
        sim.state().faults.touched = Some(44);
        let save = kb.proving(&s, kept, |kb| kb.set_light(&s, 0, &old));
        assert!(matches!(save, Err(SparkError::MagneticChanged(c)) if c == [44]));
    }
}

#[test]
fn a_full_read_tells_how_far_it_is_and_can_be_stopped() {
    let sim = Sim::ak980_max();
    let mut kb = opened(&sim);
    let reading = Arc::new(Reading::default());
    // What happened before it began is no change in between.
    sim.state().says(&[2, 3, 1, 1]);
    sim.state().says(&[5, 2, 0, 0, 1]);
    kb.read_all_in(&reading, READ_TIME).unwrap();
    assert!(QUESTIONS.abs_diff(reading.asked()) < 20, "{} questions", reading.asked());

    let reading = Arc::new(Reading::default());
    reading.stop();
    assert!(matches!(kb.read_all_in(&reading, READ_TIME), Err(SparkError::Cancelled)));
    assert!(matches!(kb.read_all_in(&Arc::default(), Duration::ZERO), Err(SparkError::TooSlow)));
    // The next question is not part of it.
    kb.ask(Read::Profile).unwrap();
}

#[test]
fn an_erased_macro_slot_is_kept_as_it_is() {
    let sim = Sim::ak980_max();
    sim.state().profile_mut().macros[5].head = [0xFF; 6];
    let s = opened(&sim).read_all().unwrap();
    let [slot] = &s.macros[..] else { panic!("one slot that isn't empty") };
    assert_eq!((slot.slot, &slot.head.0[..], slot.steps.0.len()), (5, &[0xFF; 6][..], 0));
    assert_eq!(macros::free_slot(&s), Some(15));
    sim.state().profile_mut().macros.iter_mut().for_each(|m| m.head = [0xFF; 6]);
    let (mut kb, s, _) = read(&sim);
    // There is no macro in it, and a new one may go there and out again.
    assert_eq!(macros::free_slot(&s), Some(15));
    kb.set_macro(&s, 15, Over::Nothing, &made(4)).unwrap();
    assert!(kb.restore_macro(&s, 15).unwrap());
    assert_eq!(sim.state().profile().macros[15], sim::MacroState { head: [1, 0, 0, 1, 0, 0], steps: vec![] });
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
    assert_eq!(kb.set_keys(&s, &wanted).unwrap(), 2);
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
        let refused = kb.set_keys(&s, &keys(&[(A, 0x05), (cell, code)]));
        assert!(matches!(refused, Err(SparkError::KeptKey { cell: c, why: w }) if (c, w) == (cell, why)), "{cell}");
    }
    // A code the app doesn't build goes only back to where it was, in the
    // backup or from the factory.
    assert!(matches!(kb.set_keys(&s, &keys(&[(Q, 0x5001)])), Err(SparkError::Blocked(_))));
    assert!(key_writes(&sim).is_empty());
}

#[test]
fn a_backups_keys_go_back_except_those_to_be_left_alone() {
    let sim = Sim::ak980_max();
    sim.state().profile_mut().keys[0][usize::from(Q)] = 0x5001;
    let (mut kb, s, _) = read(&sim);
    kb.set_keys(&s, &keys(&[(Q, 0x04), (A, 0x05)])).unwrap();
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
    sim.state().system = 1;
    assert!(matches!(kb.restore_keys(&s), Err(SparkError::OtherSystem)));
    assert!(matches!(kb.set_keys(&s, &keys(&[(Q, 4)])), Err(SparkError::OtherSystem)));
    sim.state().system = 0;
    sim.state().switch_profile(1);
    assert!(matches!(kb.restore_keys(&s), Err(SparkError::OtherProfile { now: 1, wanted: 0 })));
    assert!(key_writes(&sim).is_empty());
}

#[test]
fn a_key_that_does_not_read_back_is_an_error_and_is_not_written_again() {
    for (ignored, neighbour) in [(true, None), (false, Some(usize::from(W)))] {
        let sim = Sim::ak980_max();
        let (mut kb, s, _) = read(&sim);
        {
            let mut st = sim.state();
            st.faults.ignore_writes = ignored;
            st.faults.neighbour = neighbour;
        }
        assert!(matches!(kb.set_keys(&s, &keys(&[(Q, 4)])), Err(SparkError::Readback("keys"))));
        assert_eq!(key_writes(&sim).len(), 1);
    }
    // Done and not answered: the row tells.
    let sim = Sim::ak980_max();
    let (mut kb, s, _) = read(&sim);
    sim.state().faults.silent_writes = true;
    assert_eq!(kb.proving(&s, kept, |kb| kb.set_keys(&s, &keys(&[(Q, 4)]))).unwrap(), 1);
    // And a changed magnetic setting is noticed here too.
    sim.state().faults.touched = Some(usize::from(A));
    let s = kb.read_all().unwrap();
    let save = kb.proving(&s, kept, |kb| kb.set_keys(&s, &keys(&[(Q, 5)])));
    assert!(matches!(save, Err(SparkError::MagneticChanged(c)) if c == [A]));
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
    let (mut kb, s, _) = read(&sim);
    assert!(matches!(kb.set_keys(&s, &keys(&[(W, 0x5001)])), Err(SparkError::Blocked(_))), "not this key's");
    assert!(matches!(kb.set_keys(&s, &keys(&[(Q, 0x5002)])), Err(SparkError::Blocked(_))));
    assert_eq!(kb.set_keys(&s, &keys(&[(Q, 0x5001), (W, 0x06)])).unwrap(), 2);
    assert_eq!([held(&sim, Q), held(&sim, W)], [0x5001, 0x06]);
}

#[test]
fn what_a_key_got_after_the_backup_is_not_lost() {
    let sim = Sim::ak980_max();
    let (mut kb, s, _) = read(&sim);
    // Its owner gave Q another key meanwhile: no backup has that one.
    for now in [0x05, 0x5001] {
        sim.state().profile_mut().keys[0][usize::from(Q)] = now;
        assert!(matches!(kb.set_keys(&s, &keys(&[(W, 6), (Q, 7)])), Err(SparkError::Changed)));
        assert!(key_writes(&sim).is_empty());
    }
    // Back to the backup's it goes, whatever it is, and no other key.
    sim.state().profile_mut().keys[0][usize::from(W)] = 0x09;
    assert_eq!(kb.set_keys(&s, &keys(&[(Q, 0x14)])).unwrap(), 1);
    assert_eq!([held(&sim, Q), held(&sim, W)], [0x14, 0x09]);

    // Or in the middle of the save: before any request up to the packet.
    let mut stopped = 0;
    for after in 1.. {
        let sim = Sim::ak980_max();
        let (mut kb, s, _) = read(&sim);
        let at = sim.state().requests.len() + after;
        sim.state().faults.key_given = Some((at, usize::from(Q), 0x09));
        let r = kb.set_keys(&s, &keys(&[(Q, 7)]));
        let sent = key_writes(&sim).len();
        if sent == 1 {
            break;
        }
        assert!(matches!(r, Err(SparkError::Changed)), "before request {after}: {r:?}");
        assert_eq!(held(&sim, Q), 0x09);
        stopped += 1;
    }
    assert!(stopped > 5, "{stopped}");
}

#[test]
fn keys_go_back_after_the_cable_was_out() {
    for all in [false, true] {
        let sim = Sim::ak980_max();
        sim.state().profile_mut().keys[0][usize::from(Q)] = 0x5001;
        let (mut kb, s, _) = read(&sim);
        sim.state().faults.gone_after_write = true;
        assert!(kb.set_keys(&s, &keys(&[(Q, 4), (A, 5)])).is_err());
        assert_eq!([held(&sim, Q), held(&sim, A)], [4, 4], "one went");
        sim.state().faults = sim::Faults::default();
        let mut kb = opened(&sim);
        if all {
            assert_eq!(kb.restore_keys(&s).unwrap(), (1, vec![]));
        } else {
            assert_eq!(kb.set_keys(&s, &keys(&[(Q, 0x5001), (A, 4)])).unwrap(), 1);
        }
        assert_eq!(kb.read_all().unwrap(), s);
    }
}

#[test]
fn a_key_never_reaches_another_profile_or_system() {
    // As for the lights: before any one of the save's requests, the profile
    // is switched, or the system.
    let quietly: fn(&mut sim::Faults, usize) = |f, at| f.switched_silently = Some((at, 2));
    let telling: fn(&mut sim::Faults, usize) = |f, at| f.switched = Some((at, 2));
    let system: fn(&mut sim::Faults, usize) = |f, at| f.other_system = Some(at);
    // The system's answer is one question old when the packet goes out.
    for (switch, late) in [(quietly, 1), (telling, 1), (system, 2)] {
        let (mut landed, mut ended) = (0, false);
        for after in 1.. {
            let sim = Sim::ak980_max();
            let (mut kb, s, _) = read(&sim);
            let at = sim.state().requests.len() + after;
            switch(&mut sim.state().faults, at);
            let r = kb.set_keys(&s, &keys(&[(Q, 4), (A, 5)]));
            let state = sim.state();
            if state.requests.len() < at {
                r.unwrap();
                ended = true;
                break;
            }
            let is_write = |r: &Vec<u8>| r[..2] == [3, 4];
            let wrote = state.requests[at - 1..].iter().take(late).any(is_write);
            landed += usize::from(wrote);
            // What belongs to the other profile, and to the other system.
            let fresh = Sim::ak980_max().state().profiles.clone();
            let same = state.profiles[2] == fresh[2] && state.profiles[0].keys[1] == fresh[0].keys[1];
            assert_eq!(same, !wrote, "before request {after}: {r:?}");
            let sent = state.requests[at - 1..].iter().filter(|r| is_write(r)).count();
            assert_eq!(sent, usize::from(wrote), "before request {after}: {r:?}");
            // Behind the last answer about the system nothing is left to ask.
            let over = late == 2 && state.requests.len() == at;
            assert!(r.is_err() || over, "before request {after}");
        }
        assert!(ended);
        assert_eq!(landed, 2 * late, "a packet that was on its way, for each key");
    }
}

#[test]
fn a_restore_of_keys_tries_each_of_them() {
    let sim = Sim::ak980_max();
    let (mut kb, s, _) = read(&sim);
    kb.set_keys(&s, &keys(&[(Q, 4), (W, 5), (A, 6)])).unwrap();
    // Every key written takes E along, in the row of Q and W.
    sim.state().faults.neighbour = Some(usize::from(W) + 1);
    assert!(matches!(kb.restore_keys(&s), Err(SparkError::Readback("keys"))));
    assert_eq!([held(&sim, Q), held(&sim, W), held(&sim, A)], [0x14, 0x1A, 0x04]);
    sim.state().faults.neighbour = None;
    kb.restore_keys(&s).unwrap();
    assert_eq!(kb.read_all().unwrap(), s);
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

/// The macro in `slot`, as it was read.
fn in_slot(s: &SparkSnapshot, slot: u8) -> Option<&snapshot::MacroRecord> {
    s.macros.iter().find(|m| m.slot == slot)
}

fn over(s: &SparkSnapshot, slot: u8) -> Over<'_> {
    Over::Macro(in_slot(s, slot).unwrap())
}

#[test]
fn a_macro_goes_into_a_free_slot_and_out_again() {
    let sim = with_macro();
    let (mut kb, s, _) = read(&sim);
    let slot = macros::free_slot(&s).unwrap();
    assert_eq!(slot, 14, "15 is empty, and a key plays it");
    kb.set_macro(&s, slot, Over::Nothing, &made(18)).unwrap();
    assert_eq!(macro_writes(&sim), [[7, 2, 14, 1], [7, 4, 14, 0], [7, 4, 14, 1]]);
    let now = kb.read_all().unwrap();
    assert_eq!(snapshot::steps(in_slot(&now, 14).unwrap()), made(18).steps);
    assert_eq!((&now.macros[0], &now.keys, &now.own), (&s.macros[0], &s.keys, &s.own), "and nothing else");

    // Out again with what was typed under zeros, and then its head.
    let sent = macro_writes(&sim).len();
    assert!(kb.take_back_macro(&s, slot, &made(18)).unwrap());
    assert_eq!(macro_writes(&sim)[sent..], [[7, 4, 14, 0], [7, 4, 14, 1], [7, 2, 14, 1]]);
    let state = sim.state().requests.clone();
    let zeros = |r: &&Vec<u8>| r[..3] == [7, 4, 14] && r[4..].iter().all(|&b| b == 0);
    assert_eq!(state.iter().filter(zeros).count(), 2);
    assert_eq!(sim.state().profile().macros[14].head, [1, 0, 0, 1, 0, 0], "as the maker's page empties one");
    assert_eq!(kb.read_all().unwrap(), s);
    assert!(!kb.take_back_macro(&s, slot, &made(18)).unwrap() && !kb.restore_macro(&s, slot).unwrap());
}

#[test]
fn a_macro_a_key_and_both_back() {
    let sim = with_macro();
    let (mut kb, s, _) = read(&sim);
    let slot = macros::free_slot(&s).unwrap();
    let plays = Code::play_macro(slot).unwrap();
    kb.proving(&s, kept, |kb| {
        kb.set_macro(&s, slot, Over::Nothing, &made(18))?;
        kb.set_keys(&s, &keys(&[(A, plays.0)]))
    })
    .unwrap();
    assert_eq!(held(&sim, A), plays.0);
    // The cable was out meanwhile, and the key goes first.
    let mut kb = opened(&sim);
    kb.proving(&s, kept, |kb| {
        kb.set_keys(&s, &keys(&[(A, 0x04)]))?;
        kb.take_back_macro(&s, slot, &made(18))
    })
    .unwrap();
    assert_eq!(kb.read_all().unwrap(), s);
    // A changed magnetic setting is noticed here too.
    sim.state().faults.touched = Some(usize::from(A));
    let save = kb.proving(&s, kept, |kb| kb.set_macro(&s, slot, Over::Nothing, &made(18)));
    assert!(matches!(save, Err(SparkError::MagneticChanged(c)) if c == [A]));
    assert!(matches!(kb.restore_macro(&s, slot), Err(SparkError::Locked)));
}

#[test]
fn a_macro_that_was_there_goes_back_byte_for_byte() {
    for reopened in [false, true] {
        let sim = with_macro();
        let (mut kb, s, _) = read(&sim);
        let held = sim.state().profile().macros[2].clone();
        kb.set_macro(&s, 2, over(&s, 2), &made(32)).unwrap();
        assert_ne!(sim.state().profile().macros[2], held);
        if reopened {
            kb = opened(&sim);
        }
        assert!(kb.restore_macro(&s, 2).unwrap());
        assert_eq!(sim.state().profile().macros[2], held);
        assert_eq!(kb.read_all().unwrap(), s);
        sim.state().switch_profile(1);
        assert!(matches!(kb.restore_macro(&s, 2), Err(SparkError::OtherProfile { .. })));
    }
}

#[test]
fn somebodys_macro_is_left_alone() {
    let sim = with_macro();
    let (mut kb, s, _) = read(&sim);
    let theirs = in_slot(&s, 2).unwrap();
    let taken = |r: Result<()>| assert!(matches!(r, Err(SparkError::MacroTaken(2))), "{r:?}");
    taken(kb.set_macro(&s, 2, Over::Nothing, &made(2)));
    // Named, and another one by now.
    sim.state().profile_mut().macros[2].steps[0][2] = 11;
    taken(kb.set_macro(&s, 2, Over::Macro(theirs), &made(2)));
    taken(kb.set_macro_play(&s, theirs, Play::Times(0), 1));
    taken(kb.clear_macro(&s, theirs));
    assert!(!kb.take_back_macro(&s, 2, &made(2)).unwrap());
    // As long as the caller's and played the same way, and other steps.
    let mut others = made(2);
    others.steps.iter_mut().for_each(|s| s.code = 0x1E);
    kb.set_macro(&s, 0, Over::Nothing, &others).unwrap();
    assert!(!kb.take_back_macro(&s, 0, &made(2)).unwrap() && kb.take_back_macro(&s, 0, &others).unwrap());
    sim.state().requests.clear();
    kb = opened(&sim);
    // An empty slot that a key plays already, on any layer.
    assert!(matches!(
        kb.set_macro(&s, 15, Over::Nothing, &made(2)),
        Err(SparkError::MacroPlayed { slot: 15, cell: Q })
    ));
    // W on the first Fn layer.
    sim.state().profile_mut().keys[0][126 + usize::from(W)] = 0xF504;
    assert!(matches!(kb.set_macro(&s, 4, Over::Nothing, &made(2)), Err(SparkError::MacroPlayed { slot: 4, cell: W })));
    assert!(macro_writes(&sim).is_empty());
    // Unless it is their owner who fills it.
    taken(kb.set_macro(&s, 2, Over::Played, &made(2)));
    kb.set_macro(&s, 15, Over::Played, &made(2)).unwrap();
}

#[test]
fn a_macro_that_cannot_be_is_not_written() {
    let sim = with_macro();
    let (mut kb, s, _) = read(&sim);
    // 960 steps for all of them together, and two are taken.
    assert!(matches!(kb.set_macro(&s, 0, Over::Nothing, &made(960)), Err(SparkError::MacroRoom { free: 958 })));
    let press = |code, delay_ms| [true, false].map(|down| MacroStep { down, delay_ms, code }).to_vec();
    for new in [
        made(0),
        made(962),
        // A key is still down at the end.
        made(3),
        NewMacro { times: 0, ..made(2) },
        NewMacro { play: Play::Times(1), ..made(2) },
        NewMacro { steps: press(0x4100, 1), ..made(2) },
        NewMacro { steps: press(0xF200, 1), ..made(2) },
        NewMacro { steps: press(4, 0x8000), ..made(2) },
    ] {
        assert!(kb.set_macro(&s, 0, Over::Nothing, &new).is_err(), "{new:?}");
    }
    assert!(kb.set_macro(&s, 16, Over::Nothing, &made(2)).is_err());
    // One that couldn't be put back is not written over, nor is a slot that
    // makes no sense.
    sim.state().profile_mut().macros[5] = sim::MacroState { head: [1, 1, 0, 1, 0, 0], steps: vec![[0xFF; 4]] };
    sim.state().profile_mut().macros[6].head = [7, 0, 0, 0, 0, 0];
    let now = kb.read_all().unwrap();
    for slot in [5, 6] {
        assert!(kb.set_macro(&now, slot, over(&now, slot), &made(2)).is_err());
        assert!(kb.set_macro(&now, slot, Over::Nothing, &made(2)).is_err());
    }
    assert!(macro_writes(&sim).is_empty());
    // Out they go, named as they are.
    for slot in [5, 6] {
        kb.clear_macro(&now, in_slot(&now, slot).unwrap()).unwrap();
    }
    assert_eq!(kb.read_all().unwrap(), s);
    let sent = macro_writes(&sim).len();
    kb.set_macro(&s, 0, Over::Nothing, &made(958)).unwrap();
    assert_eq!(macro_writes(&sim).len() - sent, 1 + 64);
}

#[test]
fn a_macro_half_written_is_an_error_and_goes_out_again() {
    let whole = |f: &mut sim::Faults| f.lost_part = Some(1);
    let cut = |f: &mut sim::Faults| f.gone_after_write = true;
    let faults: [fn(&mut sim::Faults); 2] = [whole, cut];
    for (fault, sent) in faults.into_iter().zip([3, 1]) {
        let sim = Sim::ak980_max();
        let (mut kb, s, _) = read(&sim);
        fault(&mut sim.state().faults);
        assert!(kb.set_macro(&s, 0, Over::Nothing, &made(32)).is_err());
        assert_eq!(macro_writes(&sim).len(), sent, "each packet once, and none after the lost one");
        // What was never written reads as erased memory.
        assert_eq!(sim.state().profile().macros[0].steps[31], [0xFF; 4]);
        sim.state().faults = sim::Faults::default();
        let mut kb = opened(&sim);
        if sent == 1 {
            assert!(kb.restore_macro(&s, 0).unwrap());
        } else {
            assert!(kb.take_back_macro(&s, 0, &made(32)).unwrap());
        }
        assert_eq!(kb.read_all().unwrap(), s);
    }
}

#[test]
fn no_step_goes_out_without_its_head() {
    let lost = |f: &mut sim::Faults| f.lost_head = true;
    let refused = |f: &mut sim::Faults| f.refused = vec![[7, 2]];
    let faults: [fn(&mut sim::Faults); 2] = [lost, refused];
    for fault in faults {
        let sim = with_macro();
        let (mut kb, s, _) = read(&sim);
        fault(&mut sim.state().faults);
        assert!(kb.set_macro(&s, 2, over(&s, 2), &made(32)).is_err());
        assert_eq!(macro_writes(&sim), [[7, 2, 2, 1]]);
    }
    // Nor the next part after one that was refused.
    let sim = Sim::ak980_max();
    let (mut kb, s, _) = read(&sim);
    sim.state().faults.refused = vec![[7, 4]];
    assert!(matches!(kb.set_macro(&s, 0, Over::Nothing, &made(32)), Err(SparkError::Unknown(_))));
    assert_eq!(macro_writes(&sim).len(), 2);
}

#[test]
fn another_slot_that_changed_too_is_noticed() {
    let sim = with_macro();
    let (mut kb, s, _) = read(&sim);
    sim.state().faults.shared_steps = Some(2);
    assert!(matches!(kb.set_macro(&s, 0, Over::Nothing, &made(2)), Err(SparkError::Readback("other macros"))));
}

#[test]
fn a_macro_is_taken_out_or_plays_another_way() {
    let sim = with_macro();
    let (mut kb, s, _) = read(&sim);
    // The steps stay, the mouse button among them.
    kb.set_macro_play(&s, in_slot(&s, 2).unwrap(), Play::WhileHeldStop, 1).unwrap();
    let held = sim.state().profile().macros[2].clone();
    assert_eq!((held.head, held.steps.len()), ([1, 2, 0, 0xFF, 0xFF, 4], 2));
    let now = kb.read_all().unwrap();
    kb.set_macro(&now, 2, over(&now, 2), &made(32)).unwrap();
    // A shorter one in the place of a longer leaves nothing of it.
    let now = kb.read_all().unwrap();
    let sent = macro_writes(&sim).len();
    kb.set_macro(&now, 2, over(&now, 2), &made(4)).unwrap();
    assert_eq!(macro_writes(&sim)[sent..], [[7, 4, 2, 1], [7, 4, 2, 2], [7, 2, 2, 1], [7, 4, 2, 0]]);
    let now = kb.read_all().unwrap();
    kb.clear_macro(&now, in_slot(&now, 2).unwrap()).unwrap();
    assert!(kb.read_all().unwrap().macros.is_empty());
    assert!(kb.restore_macro(&s, 2).unwrap());
    assert_eq!(kb.read_all().unwrap(), s);
}

#[test]
fn a_macro_never_reaches_another_profile() {
    let (mut landed, mut ended) = (0, false);
    for after in 1.. {
        let sim = with_macro();
        let (mut kb, s, _) = read(&sim);
        let at = sim.state().requests.len() + after;
        sim.state().faults.switched_silently = Some((at, 2));
        let r = kb.set_macro(&s, 2, over(&s, 2), &made(32));
        let state = sim.state();
        if state.requests.len() < at {
            r.unwrap();
            ended = true;
            break;
        }
        let is_write = |r: &Vec<u8>| matches!(r[..2], [7, 2 | 4]);
        let wrote = is_write(&state.requests[at - 1]);
        landed += usize::from(wrote);
        let sent = state.requests[at - 1..].iter().filter(|r| is_write(r)).count();
        assert_eq!(sent, usize::from(wrote), "before request {after}: {r:?}");
        assert!(r.is_err(), "before request {after}");
    }
    assert!(ended);
    assert_eq!(landed, 4, "a packet that was on its way: the head, and each part");
}

#[test]
fn a_backup_goes_back_whole_and_writes_only_what_differs() {
    let sim = with_macro();
    let (mut kb, s, old) = read(&sim);
    kb.set_macro(&s, 2, over(&s, 2), &made(4)).unwrap();
    kb.set_macro(&s, 7, Over::Nothing, &made(4)).unwrap();
    kb.set_keys(&s, &keys(&[(W, 0x05), (A, 0xF507)])).unwrap();
    kb.set_light(&s, 0, &with(old, |b| b.brightness = 10)).unwrap();
    let back = kb.restore(&s).unwrap();
    assert_eq!(back, Restored { macros: vec![7, 2], keys: 2, kept: vec![], lights: vec![0] });
    assert_eq!(kb.read_all().unwrap(), s);

    // Nothing differs: nothing is written.
    let before = (writes(&sim).len(), key_writes(&sim).len(), macro_writes(&sim).len());
    assert_eq!(kb.restore(&s).unwrap(), Restored::default());
    assert_eq!((writes(&sim).len(), key_writes(&sim).len(), macro_writes(&sim).len()), before);

    // Another profile or system: nothing at all.
    kb.set_light(&s, 0, &with(old, |b| b.brightness = 10)).unwrap();
    assert!(kb.restore_light(&s, 0).unwrap() && !kb.restore_light(&s, 0).unwrap());
    assert!(!kb.restore_light(&s, 2).unwrap(), "it has no such area");
    kb.set_light(&s, 0, &with(old, |b| b.brightness = 10)).unwrap();
    let before = writes(&sim).len();
    sim.state().system = 1;
    assert!(matches!(kb.restore(&s), Err(SparkError::OtherSystem)));
    sim.state().system = 0;
    sim.state().switch_profile(3);
    assert!(matches!(kb.restore(&s), Err(SparkError::OtherProfile { .. })));
    assert_eq!(writes(&sim).len(), before);
}

#[test]
fn a_restore_goes_on_after_a_macro_that_does_not_take() {
    let sim = with_macro();
    // An erased slot is in the backup, and stays as it is.
    sim.state().profile_mut().macros[9].head = [0xFF; 6];
    let (mut kb, s, old) = read(&sim);
    kb.set_macro(&s, 2, over(&s, 2), &made(4)).unwrap();
    kb.set_keys(&s, &keys(&[(W, 0x05)])).unwrap();
    kb.set_light(&s, 0, &with(old, |b| b.brightness = 10)).unwrap();
    sim.state().faults.lost_part = Some(0);
    assert!(matches!(kb.restore(&s), Err(SparkError::Readback("macro"))));
    assert_eq!((held(&sim, W), sim.state().profile().areas[0].base[2]), (0x1A, 80));
    sim.state().faults.lost_part = None;
    assert_eq!(kb.restore(&s).unwrap().macros, [2]);
    assert_eq!(kb.read_all().unwrap(), s);
}

#[test]
fn a_profile_switched_in_the_middle_of_a_restore_is_no_refusal() {
    // A refusal means that nothing was written.
    for after in (1..).step_by(3) {
        let sim = with_macro();
        let (mut kb, s, old) = read(&sim);
        kb.set_macro(&s, 2, over(&s, 2), &made(4)).unwrap();
        kb.set_light(&s, 0, &with(old, |b| b.brightness = 10)).unwrap();
        let wrote = |sim: &Sim| writes(sim).len() + key_writes(sim).len() + macro_writes(sim).len();
        let (before, at) = (wrote(&sim), sim.state().requests.len() + after);
        sim.state().faults.switched_silently = Some((at, 1));
        let r = kb.restore(&s);
        if sim.state().requests.len() < at {
            r.unwrap();
            break;
        }
        let e = r.unwrap_err();
        assert!(matches!(e, SparkError::Changed | SparkError::OtherProfile { .. }), "before request {after}: {e}");
        assert!(!e.is_refusal() || wrote(&sim) == before, "before request {after}: {e}");
    }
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

fn colours(list: &[(u8, [u8; 3])]) -> std::collections::BTreeMap<u8, [u8; 3]> {
    list.iter().copied().collect()
}

fn paints(sim: &Sim) -> Vec<u8> {
    sim.state().requests.iter().filter(|r| r[..3] == [5, 4, 0]).map(|r| r[3]).collect()
}

const NONE: std::collections::BTreeSet<u8> = std::collections::BTreeSet::new();

#[test]
fn keys_are_painted_and_lose_their_colour_again() {
    let sim = Sim::ak980_max();
    let (mut kb, s, _) = read(&sim);
    assert!(paint::painted(&s).is_empty());
    // A cell without a key is left out.
    let wanted = colours(&[(Q, [1, 2, 3]), (A, [0, 0, 0]), (20, [9, 9, 9])]);
    let mine = kb.proving(&s, kept, |kb| kb.paint(&s, &NONE, &wanted)).unwrap();
    assert_eq!(mine.iter().copied().collect::<Vec<_>>(), [Q, A]);
    assert_eq!(paints(&sim), [0, 1, 2, 3, 4, 5, 6, 7, 8], "each part once, as the maker's page sends them");
    let now = kb.read_all().unwrap();
    assert_eq!(paint::painted(&now), mine);
    let area = &now.areas[0];
    assert_eq!((area.painted[0].rgb, &area.effect, &now.keys), ([1, 2, 3], &s.areas[0].effect, &s.keys));

    // Another picture, the cable having been out.
    let mut kb = opened(&sim);
    let mine = kb.paint(&s, &mine, &colours(&[(W, [7, 7, 7])])).unwrap();
    assert_eq!(paint::painted(&kb.read_all().unwrap()), [W].into());
    assert!(kb.paint(&s, &mine, &colours(&[])).unwrap().is_empty());
    assert_eq!(kb.read_all().unwrap(), s);
    // None painted and none wanted.
    let sent = paints(&sim).len();
    assert!(kb.paint(&s, &NONE, &colours(&[])).unwrap().is_empty());
    assert_eq!(paints(&sim).len(), sent);
}

#[test]
fn what_somebody_else_painted_stays() {
    let sim = Sim::ak980_max();
    sim.state().profile_mut().areas[0].painted[usize::from(W)] = Some([5, 5, 5]);
    let (mut kb, s, _) = read(&sim);
    for (mine, wanted) in [(NONE, colours(&[(Q, [1, 1, 1])])), ([Q].into(), colours(&[]))] {
        let r = kb.paint(&s, &mine, &wanted);
        assert!(matches!(r, Err(SparkError::PaintedByOthers(c)) if c == [W]));
    }
    assert!(paints(&sim).is_empty());
}

/// A space bar with lamps of its own beside it: AJAZZ's page paints two on
/// each side.
#[test]
fn the_space_bar_is_painted_whole() {
    for (lamps, count) in [(0, 1), (1, 5), (2, 5)] {
        let sim = Sim::ak980_max();
        sim.state().space_lamps = lamps;
        let (mut kb, s, _) = read(&sim);
        let space = snapshot::find_key(&s, Code(0x2C)).unwrap();
        let free = (space - 2..=space + 2).filter(|c| *c == space || !s.keys_there().contains(c)).count();
        let mine = kb.paint(&s, &NONE, &colours(&[(space, [1, 2, 3])])).unwrap();
        assert!(mine.contains(&space) && mine.len() == if count == 1 { 1 } else { free }, "{lamps}: {mine:?}");
        assert!(kb.paint(&s, &mine, &colours(&[])).unwrap().is_empty());
        assert_eq!(kb.read_all().unwrap(), s);
    }
}

#[test]
fn a_part_that_is_not_painted_ends_it() {
    let sim = Sim::ak980_max();
    let (mut kb, s, _) = read(&sim);
    sim.state().faults.lost_part = Some(2);
    let r = kb.paint(&s, &NONE, &colours(&[(Q, [1, 2, 3]), (A, [1, 2, 3])]));
    assert!(matches!(r, Err(SparkError::Readback("painted keys"))));
    assert_eq!(paints(&sim), [0, 1, 2], "none after it");

    // Never in another profile's colours but for the one on its way.
    let mut landed = 0;
    for after in (1..).step_by(2) {
        let sim = Sim::ak980_max();
        let (mut kb, s, _) = read(&sim);
        let at = sim.state().requests.len() + after;
        sim.state().faults.switched_silently = Some((at, 2));
        let r = kb.paint(&s, &NONE, &colours(&[(Q, [1, 2, 3])]));
        let state = sim.state();
        if state.requests.len() < at {
            r.unwrap();
            break;
        }
        assert!(r.is_err(), "before request {after}");
        landed += state.requests[at - 1..].iter().filter(|r| r[..2] == [5, 4]).count();
    }
    assert!(landed <= 9);
}

/// The cable goes before any request of a macro save: what is left in the
/// slot is told from what somebody else put there, and goes back.
#[test]
fn a_macro_left_halfway_is_known_and_goes_back() {
    // Over a longer one, over a shorter one, into an empty slot, and out.
    for (held, new) in [(Some(40), Some(20)), (Some(4), Some(32)), (None, Some(32)), (Some(32), None)] {
        let mut seen = std::collections::HashSet::new();
        for after in 1.. {
            let sim = Sim::ak980_max();
            let mut kb = opened(&sim);
            let mut s = kb.read_all().unwrap();
            if let Some(count) = held {
                let mut before = made(count);
                before.steps.iter_mut().for_each(|s| s.delay_ms += 1000);
                kb.set_macro(&s, 3, Over::Nothing, &before).unwrap();
                s = kb.read_all().unwrap();
            }
            let was = in_slot(&s, 3).cloned();
            let gets = new.map(|count| made(count).record(3).unwrap());
            let halfway = Halfway { slot: 3, held: was.clone(), gets };
            let stored = serde_json::to_string(&halfway).unwrap();
            assert_eq!(serde_json::from_str::<Halfway>(&stored).unwrap(), halfway);
            let at = sim.state().requests.len() + after;
            sim.state().faults.gone_from = Some(at);
            let r = match (&was, new) {
                (Some(was), Some(count)) => kb.set_macro(&s, 3, Over::Macro(was), &made(count)),
                (None, Some(count)) => kb.set_macro(&s, 3, Over::Nothing, &made(count)),
                (Some(was), None) => kb.clear_macro(&s, was),
                (None, None) => unreachable!("nothing to do"),
            };
            sim.state().faults = sim::Faults::default();
            let mut kb = opened(&sim);
            let left = halfway.left(&kb.read_all().unwrap().macros);
            seen.insert(left);
            if r.is_ok() {
                assert_eq!(left, Left::After);
                break;
            }
            assert_ne!(left, Left::Other, "before request {after}: {r:?}");
            kb.restore_macro(&s, 3).unwrap();
            assert_eq!(kb.read_all().unwrap(), s, "before request {after}");
        }
        assert!(seen.contains(&Left::Before) && seen.contains(&Left::Between), "{held:?} {new:?}: {seen:?}");
        // Somebody else's.
        let sim = with_macro();
        let theirs = read(&sim).1;
        let halfway = Halfway { slot: 2, held: None, gets: Some(made(2).record(2).unwrap()) };
        assert_eq!(halfway.left(&theirs.macros), Left::Other);
    }
}

#[test]
fn several_macros_are_looked_at_before_the_first() {
    let sim = with_macro();
    let (kb, s, _) = read(&sim);
    let held = in_slot(&s, 2).cloned();
    let check = |clear: &[snapshot::MacroRecord], write: &[(u8, Option<snapshot::MacroRecord>, NewMacro)]| {
        kb.check_macros(&s, clear, write)
    };
    check(&[], &[(0, None, made(900)), (1, None, made(58))]).unwrap();
    check(held.as_slice(), &[(0, None, made(960))]).unwrap();
    let full = check(&[], &[(0, None, made(900)), (1, None, made(60))]);
    assert!(matches!(full, Err(SparkError::MacroRoom { free: 58 })));
    assert!(check(&[], &[(0, None, made(2)), (16, None, made(2))]).is_err());
    assert!(check(&[], &[(0, None, made(2)), (1, None, made(3))]).is_err());
    assert!(kb.check_keys(&s, &keys(&[(W, 0x06), (Q, 0x07)])).is_ok());
    assert!(kb.check_keys(&s, &keys(&[(W, 0x06), (Q, 0x5001)])).is_err());
    assert!(macro_writes(&sim).is_empty() && key_writes(&sim).is_empty());
}

/// Behind a macro the memory can hold the steps of one that was deleted long
/// ago: a save into that slot that broke off is known by its first part.
#[test]
fn a_macro_over_old_steps_is_known_by_its_first_part() {
    let old = || (0..40u8).map(|i| [4 + i % 26, 0, 77, (i % 2) << 7]).collect::<Vec<_>>();
    let sim = Sim::ak980_max();
    sim.state().profile_mut().macros[3].steps = old();
    let (mut kb, s, _) = read(&sim);
    assert!(in_slot(&s, 3).is_none());
    let new = made(40);
    let halfway = Halfway { slot: 3, held: None, gets: Some(new.record(3).unwrap()) };
    // Its second part doesn't come, and then not its first.
    for (part, left) in [(1, Left::Between), (0, Left::Other)] {
        sim.state().profile_mut().macros[3] = sim::MacroState { head: [0; 6], steps: old() };
        sim.state().faults.lost_part = Some(part);
        kb.set_macro(&s, 3, Over::Nothing, &new).unwrap_err();
        sim.state().faults.lost_part = None;
        assert_eq!(halfway.left(&kb.read_all().unwrap().macros), left, "part {part}");
        assert_eq!(kb.take_back_macro(&s, 3, &new).unwrap(), left == Left::Between, "part {part}");
    }
}

#[test]
fn painted_cells_are_the_callers_while_their_colours_stay() {
    let read = |list: &[(u8, [u8; 3])]| -> Vec<snapshot::Painted> {
        list.iter().map(|&(lamp, rgb)| snapshot::Painted { lamp, rgb }).collect()
    };
    let noted = [(1, Some([200, 100, 0])), (2, Some([0, 0, 50])), (3, None)];
    let same = |now: &[(u8, [u8; 3])]| paint::unchanged(&noted, &read(now)).into_iter().collect::<Vec<_>>();
    assert_eq!(same(&[(1, [200, 100, 0]), (2, [0, 0, 50]), (3, [9, 9, 9]), (4, [1, 1, 1])]), [1, 2, 3]);
    // Turned down, and off.
    assert_eq!(same(&[(1, [120, 60, 0]), (2, [0, 0, 31])]), [1, 2, 3]);
    assert_eq!(same(&[(1, [0; 3]), (2, [0; 3])]), [1, 2, 3]);
    // One of them, or all, in another program.
    assert_eq!(same(&[(1, [200, 100, 0]), (2, [50, 0, 0])]), [1, 3]);
    assert_eq!(same(&[(1, [0, 100, 200]), (2, [7, 7, 50])]), [3]);
    // One that has no colour any more isn't anybody's.
    assert_eq!(same(&[(2, [0, 0, 50])]), [2, 3]);
    // All dark, and then painted in another program.
    let dark = [(1, Some([0; 3])), (2, Some([0; 3]))];
    assert!(paint::unchanged(&dark, &read(&[(1, [9, 0, 0]), (2, [0, 80, 0])])).is_empty());
    assert_eq!(paint::unchanged(&dark, &read(&[(1, [0; 3]), (2, [0; 3])])).len(), 2);
    let asked = [(1, [200, 100, 0]), (2, [0, 0, 50]), (3, [1, 1, 1])].into();
    assert_eq!(
        paint::read_as(&asked, &read(&[(1, [160, 80, 0]), (2, [0, 0, 50])])),
        "3 cells painted, 2 read, 1 of them otherwise, by 40 at most; brightest 200, read 160"
    );
}
