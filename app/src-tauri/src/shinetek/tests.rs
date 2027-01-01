//! The driver on the simulated keyboards of `kb_core::shinetek::sim`, which
//! fail a test on any packet the guard refuses or that comes too soon, and
//! never leave their live mode by themselves.

use super::*;
use crate::aa::tests::TempDir;
use crate::guide::StopReason;
use kb_core::shinetek::sim::{Faults, Sim};
use kb_core::shinetek::{TABLE_ATTEMPTS, TABLE_PACKET_WAIT, TABLE_REST};
use kb_protocol::shinetek::cmd;
use kb_protocol::sonix::keymap::CONSUMER;

const RECORD: &str = "test.st";

fn connect(sim: &Sim, dir: &TempDir) -> StDriver {
    let protocol = match sim.state().board.dialect() {
        Dialect::Ff02 => Protocol::ShinetekFf02,
        Dialect::Ff01 => Protocol::ShinetekFf01,
    };
    StDriver::new(sim.open_with(journal(Some(&dir.0), RECORD)), protocol, RECORD, Some(&dir.0))
}

fn boards() -> [Sim; 3] {
    [Sim::ak820_max(), Sim::ak108_v2(), Sim::ak820()]
}

fn with_colors() -> [Sim; 2] {
    [Sim::ak820_max(), Sim::ak108_v2()]
}

fn settings(r: &EffectRequest) -> EffectSettings {
    EffectSettings {
        mode: r.mode,
        color: parse_hex(&r.color).unwrap(),
        rainbow: r.rainbow,
        brightness: r.brightness,
        speed: r.speed,
        direction: r.direction,
    }
}

/// A light no keyboard leaves the factory with.
fn old_light(board: Board) -> Light {
    Light { effect: 4, brightness: 3, speed: 2, reversed: false, color: 1 }.fitted(board).unwrap()
}

/// A keyboard that has [`old_light`], and a driver that knows it does.
fn known(sim: &Sim, dir: &TempDir) -> StDriver {
    let board = sim.state().board;
    sim.state().light = old_light(board);
    let mut d = connect(sim, dir);
    d.ask().unwrap();
    d.pick(&request_of(board, old_light(board))).unwrap();
    d
}

/// Its live mode is open, painted keys show, and the light behind both.
fn shows(sim: &Sim) -> (bool, bool, Light) {
    let s = sim.state();
    (s.live, s.painted, s.light)
}

fn shows_painted(sim: &Sim, colors: &[Rgb]) -> bool {
    let s = sim.state();
    !s.live && s.painted && s.paint == colors
}

/// What the app's record says, without macros.
fn keys_held<const N: usize>(keys: [(u8, KeyAction); N]) -> Held {
    Held { keys: LayerMap::from(keys), macros: Vec::new() }
}

/// The keyboard is as its owner had it.
fn untouched(sim: &Sim) -> bool {
    let s = sim.state();
    let shows_it = s.light == old_light(s.board) && !s.live && !s.painted;
    shows_it && s.macros.is_empty() && s.keys.iter().all(|(key, code)| key == code)
}

#[test]
fn every_effect_has_a_number_of_its_own_and_is_what_it_says() {
    for sim in boards() {
        let (dir, board) = (TempDir::new("st-effects"), sim.state().board);
        let mut d = connect(&sim, &dir);
        let lights = d.lights();
        assert_eq!(lights.len(), board.effects().len());
        for (request, spec) in lights.iter().zip(board.effects()) {
            assert_eq!(request.mode, spec.effect + if board == Board::Ak820 { 220 } else { 200 });
            for (brightness, speed) in [(0, 0), (1, 1), (3, 4), (5, 5)] {
                d.apply_effect(&EffectSettings { brightness, speed, ..settings(request) }).unwrap();
                let l = sim.state().light;
                assert_eq!((l.effect, l.brightness), (spec.effect, brightness.max(1)), "{board:?} {spec:?}");
                if spec.speed {
                    assert_eq!(l.speed, speed.max(1), "{board:?} {spec:?}");
                }
            }
        }
        // Every other number is another keyboard's: nothing goes out.
        let sent = sim.state().packets.len();
        for mode in 0..=u8::MAX {
            if !lights.iter().any(|l| l.mode == mode) {
                assert!(d.apply_effect(&EffectSettings { mode, ..settings(&lights[0]) }).is_err(), "{mode}");
            }
        }
        assert_eq!(sim.state().packets.len(), sent);
    }
}

#[test]
fn a_color_is_one_of_the_eight_or_refused() {
    for sim in with_colors() {
        let (dir, board) = (TempDir::new("st-colors"), sim.state().board);
        let mut d = connect(&sim, &dir);
        for color in 0..=7 {
            let light = Light { color, ..old_light(board) };
            d.apply_effect(&settings(&request_of(board, light))).unwrap();
            assert_eq!(sim.state().light, light);
        }
        let sent = sim.state().packets.len();
        let orange = EffectSettings { color: [255, 138, 61], ..settings(&request_of(board, old_light(board))) };
        assert_eq!(d.apply_effect(&orange).unwrap_err().to_string(), OTHER_COLOR);
        let way = EffectSettings { direction: 2, color: [255, 0, 0], ..orange };
        assert!(d.apply_effect(&way).is_err());
        assert_eq!(sim.state().packets.len(), sent);
        // The other way round, where the board has one.
        d.apply_effect(&EffectSettings { mode: 201, direction: 1, rainbow: true, ..orange }).unwrap();
        assert_eq!(sim.state().light.reversed, board == Board::Ak820Max);
    }
}

/// What the Lighting page offers can be saved: every effect with every colour
/// of its row, and both ways where it has two.
#[test]
fn what_the_pages_offer_is_taken() {
    for sim in boards() {
        let dir = TempDir::new("st-own-effects");
        let (mut d, board) = (connect(&sim, &dir), sim.state().board);
        let own = own_lights((0x1A2C, board.pid())).unwrap();
        let row = own.colors;
        assert_eq!(row.is_some(), board != Board::Ak820);
        assert_eq!(own.effects.len(), board.effects().len());
        for e in own.effects {
            let colors = match e.colors {
                OwnColors::Row => row.as_ref().unwrap().colors.len() + 1,
                OwnColors::Fades => row.as_ref().unwrap().fades.len(),
                OwnColors::None => 1,
            };
            for color in 0..colors {
                // As lib/effects.ts `swatchesOf` asks for it.
                let named = row.as_ref().and_then(|r| r.colors.get(color));
                let r = EffectRequest {
                    mode: e.mode,
                    color: named.cloned().unwrap_or("#ffffff".into()),
                    rainbow: named.is_none(),
                    brightness: 4,
                    speed: 2,
                    direction: u8::from(e.direction),
                    swatch: None,
                };
                d.apply_effect(&settings(&r)).unwrap();
                let shown = sim.state().light;
                assert_eq!((shown.effect, shown.reversed), (e.mode - effects_from(board), e.direction), "{board:?}");
                if e.colors != OwnColors::None {
                    assert_eq!(usize::from(shown.color), color, "{e:?}");
                }
            }
        }
    }
}

/// Which light is on is said only where the keyboard tells it, and not while
/// it shows something else.
#[test]
fn the_page_knows_the_light_that_is_on_where_it_is_told() {
    for sim in boards() {
        let dir = TempDir::new("st-effect-now");
        let (mut d, board) = (connect(&sim, &dir), sim.state().board);
        assert_eq!(d.effect_now(), None, "nothing said yet");
        let first = settings_of(board, board.effects().iter().map(|e| fitting(board, e.effect)).next().unwrap());
        d.apply_effect(&first).unwrap();
        let tells = board == Board::Ak820Max;
        assert_eq!((d.tells_its_light(), d.effect_now()), (tells, tells.then_some(first)));
        if !tells {
            continue;
        }
        sim.wait(Duration::from_secs(5));
        let theirs = Light { effect: 9, brightness: 2, speed: 4, reversed: true, color: 3 };
        sim.state().press_light_keys(theirs);
        d.hear().unwrap();
        assert_eq!(d.effect_now(), Some(settings_of(board, theirs)));
        let esc = d.led_of(0x29).unwrap();
        d.apply_per_key(vec![(esc, [1, 2, 3])], 5).unwrap();
        assert_eq!(d.effect_now(), None, "its keys are painted");
    }
}

fn fitting(board: Board, effect: u8) -> Light {
    Light { effect, brightness: 3, speed: 3, reversed: false, color: 2 }.fitted(board).unwrap()
}

#[test]
fn live_light_goes_back_to_the_light_that_was_chosen() {
    for sim in with_colors() {
        let (dir, board) = (TempDir::new("st-live"), sim.state().board);
        let mut d = connect(&sim, &dir);
        d.live_starting();
        let e = d.live_frame(vec![(15, [200, 0, 0])]).unwrap_err();
        assert_eq!(e.to_string(), NO_LIGHT_YET);
        assert_eq!(sim.state().sent(cmd::EFFECT), 0);
        // Once a light is saved it starts at once, not after the rest.
        d.apply_effect(&settings(&request_of(board, old_light(board)))).unwrap();
        let effects = sim.state().sent(cmd::EFFECT);
        for i in 0..50u8 {
            // An LED the keyboard doesn't have is left out.
            d.live_frame(vec![(15, [i, 0, 0]), (200, [1; 3])]).unwrap();
        }
        assert!(sim.state().live && left_behind(&dir.0, RECORD));
        assert_eq!(sim.state().frames, 50);
        d.close_live().unwrap();
        assert!(untouched(&sim) && !left_behind(&dir.0, RECORD));
        // The live mode and the way back: `07` twice, as often as the board
        // wants them.
        let times = usize::from(board.repeats()) * 2;
        assert_eq!(sim.state().sent(cmd::EFFECT) - effects, times);
        d.close_live().unwrap();
        assert_eq!(sim.state().sent(cmd::EFFECT) - effects, times);
        // A save while a stream runs: the next frames go over the new light,
        // and it is the one that comes back.
        let new = Light { effect: 9, ..old_light(board) };
        d.live_frame(vec![]).unwrap();
        d.apply_effect(&settings(&request_of(board, new))).unwrap();
        d.live_frame(vec![]).unwrap();
        d.close_live().unwrap();
        assert_eq!(shows(&sim), (false, false, new));
    }
}

#[test]
fn painted_keys_come_back_after_a_stream() {
    for sim in with_colors() {
        let (dir, board) = (TempDir::new("st-painted"), sim.state().board);
        let mut d = connect(&sim, &dir);
        d.apply_effect(&settings(&request_of(board, old_light(board)))).unwrap();
        d.apply_per_key(vec![(15, [200, 100, 0]), (16, [255; 3])], 3).unwrap();
        let level = |v| scale_to_level(v, 3);
        let painted = sim.state().paint;
        assert_eq!((painted[15], painted[16]), ([level(200), level(100), 0], [level(255); 3]));
        d.live_frame(vec![(15, [1; 3])]).unwrap();
        assert!(sim.state().live);
        // The stream ends with the light behind them; they follow when the
        // actor lets them, and the light isn't written a second time.
        d.close_live().unwrap();
        assert!(untouched(&sim) && left_behind(&dir.0, RECORD));
        let effects = sim.state().sent(cmd::EFFECT);
        assert!(d.next_due().is_some());
        d.run_due().unwrap();
        assert!(shows_painted(&sim, &painted) && d.next_due().is_none());
        let shown_by_effect = usize::from(board == Board::Ak820Max);
        assert_eq!(sim.state().sent(cmd::EFFECT) - effects, shown_by_effect);
        // The app went down in between: the next connection paints them, and
        // nothing goes live before.
        d.live_frame(vec![(15, [1; 3])]).unwrap();
        std::mem::forget(d);
        let mut d = connect(&sim, &dir);
        let sent = sim.state().packets.len();
        d.live_starting();
        assert!(matches!(d.live_frame(vec![]), Err(Error::Waits(_))));
        assert_eq!(sim.state().packets.len(), sent);
        d.run_due().unwrap();
        assert!(shows_painted(&sim, &painted));
        assert!(d.next_due().is_none() && !left_behind(&dir.0, RECORD));
        // An effect saved later takes their place for good.
        d.apply_effect(&settings(&request_of(board, old_light(board)))).unwrap();
        d.live_frame(vec![]).unwrap();
        d.close_live().unwrap();
        assert!(untouched(&sim));
    }
}

/// The cable goes at every single packet of a save of painted keys: the next
/// connection finishes it, or nothing of it had gone out.
#[test]
fn painted_keys_that_were_cut_off_are_painted_again() {
    for make in [Sim::ak820_max, Sim::ak108_v2] {
        let (mut again, mut kept) = (0, 0);
        for packet in 1.. {
            let (sim, dir) = (make(), TempDir::new("st-cut"));
            let mut d = known(&sim, &dir);
            d.apply_per_key(vec![(15, [200, 0, 0])], 5).unwrap();
            let old = sim.state().paint;
            let next = sim.state().packets.len() + packet;
            sim.state().faults.fail_write = Some(next);
            let Err(e) = d.apply_per_key(vec![(16, [0, 200, 0]), (17, [0, 0, 200])], 5) else { break };
            assert!(e.is_transport(), "packet {packet}: {e}");
            drop(d);
            sim.state().faults = Faults::default();
            let begun = left_behind(&dir.0, RECORD);
            let mut d = connect(&sim, &dir);
            assert_eq!(d.next_due().is_some(), begun, "packet {packet}");
            if begun {
                d.run_due().unwrap();
                let now = sim.state().paint;
                let full = scale_to_level(200, 5);
                assert_eq!((now[15], now[16], now[17]), ([0; 3], [0, full, 0], [0, 0, full]), "packet {packet}");
                assert!(shows_painted(&sim, &now));
                again += 1;
            } else {
                assert!(shows_painted(&sim, &old), "packet {packet}");
                kept += 1;
            }
            assert!(d.next_due().is_none() && !left_behind(&dir.0, RECORD));
            // They are what comes back from now on, and so is the light.
            let now = sim.state().paint;
            d.live_starting();
            d.live_frame(vec![]).unwrap();
            d.close_live().unwrap();
            assert!(untouched(&sim));
            d.run_due().unwrap();
            assert!(shows_painted(&sim, &now), "packet {packet}");
        }
        // Everything after the question, and the question.
        assert!(again > 1 && kept <= 1, "{again} {kept}");
    }
}

/// The guide's Esc is cut off: the owner's painted keys come back, not it.
#[test]
fn a_cut_off_esc_gives_way_to_what_was_painted_before() {
    for make in [Sim::ak820_max, Sim::ak108_v2] {
        for packet in 1.. {
            let (sim, dir) = (make(), TempDir::new("st-esc"));
            let mut d = known(&sim, &dir);
            d.apply_per_key(vec![(15, [200, 0, 0])], 5).unwrap();
            let theirs = sim.state().paint;
            let next = sim.state().packets.len() + packet;
            sim.state().faults.fail_write = Some(next);
            let painted = d.paint_esc();
            drop(d);
            sim.state().faults = Faults::default();
            let mut d = connect(&sim, &dir);
            if d.next_due().is_some() {
                d.run_due().unwrap();
            }
            assert!(shows_painted(&sim, &theirs) && !left_behind(&dir.0, RECORD), "packet {packet}");
            if painted.is_ok() {
                break;
            }
        }
    }
}

#[test]
fn what_is_refused_forgets_nothing() {
    for sim in with_colors() {
        let dir = TempDir::new("st-refused");
        let mut d = known(&sim, &dir);
        d.apply_per_key(vec![(15, [200, 0, 0])], 5).unwrap();
        let theirs = sim.state().paint;
        let sent = sim.state().packets.len();
        // An LED it doesn't have, next to one it has.
        assert!(d.apply_per_key(vec![(16, [1; 3]), (200, [1; 3])], 5).is_err());
        // The guide's own way back, without a key of the guide's.
        assert!(matches!(d.key_back(), Err(Error::NotNow)));
        assert_eq!(sim.state().packets.len(), sent);
        // It doesn't answer: nothing went out, and nothing is painted later.
        sim.wait(Duration::from_secs(1));
        sim.state().faults.silent = true;
        assert!(d.apply_per_key(vec![(16, [1; 3])], 5).is_err());
        sim.state().faults.silent = false;
        assert!(d.next_due().is_none() && !left_behind(&dir.0, RECORD));
        d.live_frame(vec![]).unwrap();
        d.close_live().unwrap();
        d.run_due().unwrap();
        assert!(shows_painted(&sim, &theirs));
        // Its owner says it shows an effect: then no painted keys do.
        let board = sim.state().board;
        d.pick(&request_of(board, old_light(board))).unwrap();
        sim.state().painted = false;
        d.dimmer().unwrap();
        d.back().unwrap();
        assert!(untouched(&sim) && d.next_due().is_none());
    }
}

/// What the guide shows, said back in other words or in none that are known:
/// the light from before is not forgotten over that.
#[test]
fn what_the_keyboard_says_of_a_tried_light_changes_nothing() {
    let steady = [6, BLUE, 1, 2, 0];
    for said in [steady, [0x17, 4, 3, 0, 7], [0x40, 0, 0, 0, 0], [0xFF; 5]] {
        let (sim, dir) = (Sim::ak820_max(), TempDir::new("st-echo"));
        let mut d = known(&sim, &dir);
        d.steady().unwrap();
        sim.state().report_light(said);
        d.ask().unwrap();
        assert!(d.next_due().is_some(), "{said:02X?}");
        d.back().unwrap();
        assert!(untouched(&sim), "{said:02X?}");
    }
    // Another effect is its owner's choice, in the middle of a step too.
    let (sim, dir) = (Sim::ak820_max(), TempDir::new("st-theirs-too"));
    let mut d = known(&sim, &dir);
    d.steady().unwrap();
    let theirs = Light { effect: 9, ..Light::FACTORY };
    sim.state().press_light_keys(theirs);
    d.ask().unwrap();
    assert!(d.next_due().is_none());
    assert!(matches!(d.back(), Err(Error::NotNow)));
    assert_eq!(sim.state().light, theirs);
    // And painted keys it says are shown are the ones painted here.
    d.apply_per_key(vec![(15, [200, 0, 0])], 5).unwrap();
    let painted = sim.state().paint;
    sim.state().report_light([0x17, 4, 3, 0, 7]);
    d.ask().unwrap();
    d.live_frame(vec![]).unwrap();
    d.close_live().unwrap();
    d.run_due().unwrap();
    assert!(shows_painted(&sim, &painted));
}

/// Two keyboards of a model with different firmware don't get each other's
/// light.
#[test]
fn the_notes_are_one_firmwares() {
    let (sim, dir) = (Sim::ak820_max(), TempDir::new("st-firmware"));
    let id = |firmware| notes_id("ajazz-ak820-max.st", firmware);
    assert_eq!(id(Some(0x0137)), "ajazz-ak820-max.st@0137");
    let open = |id: &str| {
        let kb = sim.open_with(journal(Some(&dir.0), id));
        StDriver::new(kb, Protocol::ShinetekFf02, id, Some(&dir.0))
    };
    let mut d = open(&id(Some(0x0137)));
    d.pick(&request_of(Board::Ak820Max, old_light(Board::Ak820Max))).unwrap();
    d.steady().unwrap();
    std::mem::forget(d);
    assert!(left_behind(&dir.0, &id(Some(0x0137))));
    for other in [id(Some(0x0138)), id(None)] {
        assert!(!left_behind(&dir.0, &other));
        assert!(open(&other).light().is_none());
    }
}

#[test]
fn a_light_chosen_on_the_keyboard_is_left_alone() {
    let (sim, dir) = (Sim::ak820_max(), TempDir::new("st-theirs"));
    let mut d = known(&sim, &dir);
    d.live_starting();
    d.live_frame(vec![(15, [200, 0, 0])]).unwrap();
    let theirs = Light { effect: 9, ..Light::FACTORY };
    sim.state().press_light_keys(theirs);
    let e = d.live_frame(vec![(15, [200, 0, 0])]).unwrap_err();
    assert!(e.is_noise() && !e.is_transport(), "{e}");
    let sent = sim.state().packets.len();
    for _ in 0..20 {
        assert!(matches!(d.live_frame(vec![]), Err(Error::Waits(_))));
    }
    d.close_live().unwrap();
    assert_eq!(sim.state().packets.len(), sent, "nothing went over it");
    assert_eq!(shows(&sim), (false, false, theirs));
    // The next stream goes back to theirs.
    d.live_starting();
    d.live_frame(vec![]).unwrap();
    d.close_live().unwrap();
    assert_eq!(shows(&sim), (false, false, theirs));
}

/// The same when something else than a frame hears of it: the battery is asked
/// for now and then.
#[test]
fn a_light_heard_by_a_question_ends_the_stream_too() {
    let (sim, dir) = (Sim::ak820_max(), TempDir::new("st-theirs-asked"));
    let mut d = known(&sim, &dir);
    d.live_starting();
    d.live_frame(vec![(15, [200, 0, 0])]).unwrap();
    let theirs = Light { effect: 9, ..Light::FACTORY };
    sim.state().press_light_keys(theirs);
    assert!(matches!(d.device_info(), Err(Error::St(StError::LiveEnded))));
    for _ in 0..20 {
        assert!(matches!(d.live_frame(vec![]), Err(Error::Waits(_))));
    }
    assert_eq!(shows(&sim), (false, false, theirs));
    d.live_starting();
    d.live_frame(vec![]).unwrap();
    d.close_live().unwrap();
    assert_eq!(shows(&sim), (false, false, theirs));
}

/// The same with keys painted over the old light: they don't come back over
/// the new one, be it the same effect in another colour. One nobody knows
/// replaces nothing.
#[test]
fn a_light_chosen_during_a_stream_stays_over_painted_keys() {
    let same = Light { color: 5, ..old_light(Board::Ak820Max) };
    for known_light in [true, false] {
        let (sim, dir) = (Sim::ak820_max(), TempDir::new("st-theirs-painted"));
        let mut d = known(&sim, &dir);
        d.apply_per_key(vec![(15, [200, 0, 0])], 5).unwrap();
        // The second stream begins before they were painted again.
        for _ in 0..2 {
            d.close_live().unwrap();
            d.live_starting();
            d.live_frame(vec![]).unwrap();
        }
        if known_light {
            sim.state().press_light_keys(same);
        } else {
            sim.state().live = false;
            sim.state().report_light([9, 0, 0, 0, 0]);
        }
        let painted = sim.state().paint;
        let e = std::iter::repeat_with(|| d.live_frame(vec![])).take(100).find_map(Result::err).expect("it is heard");
        d.close_live().unwrap();
        if !known_light {
            // Nobody could set that one again: everything comes back.
            assert!(matches!(e, Error::St(StError::Unclear)), "{e}");
            d.run_due().unwrap();
            assert!(shows_painted(&sim, &painted));
            assert_eq!(d.light().unwrap().effect, request_of(Board::Ak820Max, old_light(Board::Ak820Max)));
            continue;
        }
        assert!(matches!(e, Error::St(StError::LiveEnded)), "{e}");
        let sent = sim.state().packets.len();
        d.close_live().unwrap();
        assert!(d.next_due().is_none() && !left_behind(&dir.0, RECORD));
        assert_eq!(sim.state().packets.len(), sent);
        assert_eq!(d.light().unwrap().effect, request_of(Board::Ak820Max, same));
    }
}

/// The old light waits to go back (another program runs, a pause), for days
/// if need be. What its owner chooses on the keyboard until then stays, where
/// the keyboard tells: also the effect that was only tried, in another colour.
#[test]
fn a_light_chosen_while_the_old_one_waits_is_the_one_that_stays() {
    type Change = fn(&mut StDriver);
    let changes: [Change; 3] = [
        |d| {
            d.steady().unwrap();
        },
        |d| d.paint_esc().unwrap(),
        // The app went down in the live mode.
        |d| {
            d.show().unwrap();
        },
    ];
    let tried = Light { effect: 7, color: 5, ..old_light(Board::Ak820Max) }.fitted(Board::Ak820Max).unwrap();
    for (i, change) in changes.into_iter().enumerate() {
        for theirs in [Light { effect: 9, ..Light::FACTORY }, tried] {
            let (sim, dir) = (Sim::ak820_max(), TempDir::new("st-waits"));
            let mut d = known(&sim, &dir);
            change(&mut d);
            if i == 0 {
                // Said back right away, and heard late: no choice of anybody's.
                sim.state().report_light([6, BLUE, 1, 2, 0]);
                let sent = sim.state().packets.len();
                d.hear().unwrap();
                d.hear().unwrap();
                assert_eq!(sim.state().packets.len(), sent, "hearing sends nothing");
                assert!(d.left().contains(&UnlockStep::Effect));
            } else {
                std::mem::forget(d);
                d = connect(&sim, &dir);
            }
            sim.state().press_light_keys(theirs);
            // Heard while it waits, or only when it would go back.
            if theirs == tried {
                d.hear().unwrap();
            }
            if d.next_due().is_some() {
                d.run_due().unwrap();
            }
            assert_eq!(shows(&sim), (false, false, theirs), "{i}");
            assert!(d.left().is_empty() && !left_behind(&dir.0, RECORD), "{i}");
            assert_eq!(d.light().unwrap().effect, request_of(Board::Ak820Max, theirs));
        }
    }
}

/// How a keyboard may say a light back that the computer sent, as if it had
/// been chosen on it: in every answer, or in a report of its own, sooner or
/// later.
fn echoes() -> Vec<Faults> {
    let late = [0, 1, 3, 8].map(|n| Faults { echo_after: Some(n), ..Faults::default() });
    [Faults { marks_answers: true, ..Faults::default() }].into_iter().chain(late).collect()
}

/// Nobody chose the guide's light: the old one comes back when the guide puts
/// it back, when that has to wait, and when the app was started again in
/// between. And what is said back later still changes nothing.
#[test]
fn the_guides_own_light_said_back_is_nobodys_choice() {
    type Change = (&'static str, fn(&mut StDriver) -> Result<()>);
    const CHANGES: [Change; 5] = [
        ("dimmer", |d| d.dimmer().map(|_| ())),
        ("steady", |d| d.steady().map(|_| ())),
        ("both", |d| {
            d.dimmer()?;
            d.steady().map(|_| ())
        }),
        ("paint", |d| {
            d.steady()?;
            d.paint_esc()
        }),
        ("live", |d| {
            d.steady()?;
            d.show().map(|_| ())
        }),
    ];
    for echo in echoes() {
        for (name, change) in CHANGES {
            for how in ["at once", "later", "started again"] {
                let at = format!("{name}, {how}, {echo:?}");
                let (sim, dir) = (Sim::ak820_max(), TempDir::new("st-said-back"));
                let mut d = known(&sim, &dir);
                sim.state().faults = echo.clone();
                change(&mut d).unwrap();
                match how {
                    "at once" => d.undo().unwrap(),
                    "later" => {
                        d.end_show().unwrap();
                        for _ in 0..3 {
                            sim.wait(Duration::from_secs(15));
                            d.hear().unwrap();
                        }
                        d.run_due().unwrap();
                    }
                    _ => {
                        std::mem::forget(d);
                        d = connect(&sim, &dir);
                        d.hear().unwrap();
                        assert!(d.next_due().is_some(), "{at}: forgotten");
                        d.run_due().unwrap();
                    }
                }
                for _ in 0..12 {
                    d.ask().unwrap();
                }
                sim.wait(Duration::from_secs(2));
                d.ask().unwrap();
                assert!(untouched(&sim) && d.left().is_empty(), "{at}");
                assert_eq!(d.light().unwrap().effect, request_of(Board::Ak820Max, old_light(Board::Ak820Max)), "{at}");
            }
        }
    }
}

/// A save of painted keys is cut off, and the keyboard then says "painted" or
/// its effect: neither the colours nor the light under them are given up.
#[test]
fn a_cut_save_survives_what_the_keyboard_says() {
    for echo in echoes() {
        for packet in 1.. {
            let (sim, dir) = (Sim::ak820_max(), TempDir::new("st-cut-save"));
            let mut d = known(&sim, &dir);
            d.apply_per_key(vec![(15, [200, 0, 0])], 5).unwrap();
            let before = sim.state().paint;
            let next = sim.state().packets.len() + packet;
            sim.state().faults = Faults { fail_write: Some(next), ..echo.clone() };
            let saved = d.apply_per_key(vec![(16, [0, 200, 0])], 5);
            std::mem::forget(d);
            sim.state().faults.fail_write = None;
            let mut d = connect(&sim, &dir);
            for _ in 0..3 {
                d.ask().unwrap();
                d.hear().unwrap();
            }
            if d.next_due().is_some() {
                d.run_due().unwrap();
            }
            let at = format!("packet {packet}, {echo:?}");
            let new = sim.state().paint[16] != [0; 3];
            assert!(new || shows_painted(&sim, &before), "{at}");
            let s = sim.state().clone();
            assert!(s.painted && !s.live && s.light == old_light(s.board), "{at}");
            assert_eq!(d.light().unwrap().effect, request_of(Board::Ak820Max, old_light(Board::Ak820Max)), "{at}");
            if saved.is_ok() {
                assert!(new, "{at}");
                break;
            }
        }
    }
}

/// A light chosen on the keyboard in the very moment it is asked before a
/// write: that one stays.
#[test]
fn a_light_chosen_at_the_last_moment_stays() {
    type Act = (&'static str, fn(&mut StDriver) -> Result<()>);
    const ACTS: [Act; 6] = [
        ("dimmer", |d| d.dimmer().map(|_| ())),
        ("steady", |d| d.steady().map(|_| ())),
        ("paint", |d| d.paint_esc()),
        ("back", |d| d.back().map(|_| ())),
        ("undo", |d| d.undo()),
        ("live", |d| {
            for _ in 0..100 {
                d.show()?;
            }
            d.end_show()
        }),
    ];
    let theirs = Light { effect: 9, ..Light::FACTORY };
    for (name, act) in ACTS {
        // Up to right before the act, its last answer so old that the
        // keyboard is asked again.
        let begun = || {
            let (sim, dir) = (Sim::ak820_max(), TempDir::new("st-last-moment"));
            let mut d = known(&sim, &dir);
            if matches!(name, "back" | "undo") {
                d.steady().unwrap();
            }
            sim.wait(Duration::from_secs(1));
            (sim, dir, d)
        };
        let (sim, _dir, mut d) = begun();
        let before = sim.state().packets.len();
        act(&mut d).unwrap();
        let sent = sim.state().packets.clone();
        let questions: Vec<usize> = (before..sent.len()).filter(|&i| sent[i][5] == cmd::STATUS).collect();
        assert!(!questions.is_empty(), "{name}");
        for question in questions {
            let (sim, _dir, mut d) = begun();
            sim.state().faults.light_before = Some((question + 1, theirs));
            let _ = act(&mut d);
            d.undo().unwrap();
            assert_eq!(shows(&sim), (false, false, theirs), "{name}, packet {question}");
            assert!(d.left().is_empty(), "{name}, packet {question}");
            assert_eq!(d.light().unwrap().effect, request_of(Board::Ak820Max, theirs), "{name}, packet {question}");
        }
    }
}

/// The guide's live keys: a light chosen on the keyboard while they are lit
/// stays too, with keys painted in Keymotion as well.
#[test]
fn a_light_chosen_while_the_guide_shows_its_keys_stays() {
    let (sim, dir) = (Sim::ak820_max(), TempDir::new("st-guide-theirs"));
    let mut d = known(&sim, &dir);
    d.apply_per_key(vec![(15, [200, 0, 0])], 5).unwrap();
    d.steady().unwrap();
    assert!(d.show().unwrap());
    let theirs = Light { effect: 9, ..Light::FACTORY };
    sim.state().press_light_keys(theirs);
    let ended = std::iter::repeat_with(|| d.show().unwrap()).take(100).any(|lit| !lit);
    assert!(ended);
    d.end_show().unwrap();
    d.undo().unwrap();
    assert_eq!(shows(&sim), (false, false, theirs));
    assert!(d.left().is_empty());
}

#[test]
fn a_keyboard_that_stops_answering_gets_its_light_and_then_nothing() {
    for sim in with_colors() {
        let dir = TempDir::new("st-silent");
        let mut d = known(&sim, &dir);
        d.live_frame(vec![]).unwrap();
        sim.state().faults.silent = true;
        let e = std::iter::repeat_with(|| d.live_frame(vec![])).take(100).find_map(Result::err).expect("it is noticed");
        assert!(matches!(e, Error::St(StError::NoAnswer)), "{e}");
        assert!(untouched(&sim));
        // Twenty frames a second come on: none of them asks it again.
        let sent = sim.state().packets.len();
        for _ in 0..40 {
            assert!(d.live_frame(vec![]).unwrap_err().is_noise());
        }
        d.close_live().unwrap();
        assert_eq!(sim.state().packets.len(), sent);
    }
}

#[test]
fn only_the_keys_that_change_are_written() {
    for sim in with_colors() {
        let (dir, board) = (TempDir::new("st-keys"), sim.state().board);
        let mut d = known(&sim, &dir);
        let led = |key| board.leds().find(|&(_, k)| k == key).unwrap().0;
        let mut held = Held::default();
        let map = LayerMap::from([
            (led(0x4E), KeyAction::key(0x48)),
            (led(0x04), KeyAction::Consumer(0x00E9)),
            (led(0x39), KeyAction::key(0xE0)),
        ]);
        let wanted = std::collections::BTreeMap::from([(0x4E, 0x48), (0x04, 0xEA), (0x39, 0xE0)]);
        d.apply_keymap(Layer::Base, &map, &mut held).unwrap();
        assert_eq!((sim.state().sent(cmd::KEY), &held.keys), (3, &map));
        assert_eq!(sim.state().keys, wanted);
        // The same again: nothing. One fewer: that key's own code.
        d.apply_keymap(Layer::Base, &map, &mut held).unwrap();
        assert_eq!(sim.state().sent(cmd::KEY), 3);
        let fewer = LayerMap::from([(led(0x4E), KeyAction::key(0x48)), (led(0x39), KeyAction::key(0xE0))]);
        d.apply_keymap(Layer::Base, &fewer, &mut held).unwrap();
        assert_eq!((sim.state().sent(cmd::KEY), &held.keys), (4, &fewer));
        assert!(sim.state().keys.get(&0x04).is_none_or(|&code| code == 0x04));
        // What the keyboard can't do is refused before anything goes out,
        // also next to keys that could be changed.
        let sent = sim.state().packets.len();
        for action in [
            KeyAction::Disabled,
            KeyAction::Key { mods: 1, code: 0x06 },
            KeyAction::Key { mods: 3, code: 0 },
            KeyAction::key(0x68),
            KeyAction::Consumer(0x006F),
            KeyAction::Wheel { up: true },
        ] {
            let map = LayerMap::from([(led(0x05), KeyAction::key(0x06)), (led(0x07), action)]);
            assert!(d.apply_keymap(Layer::Base, &map, &mut held).is_err(), "{action:?}");
        }
        for (layer, led) in [(Layer::Fn, led(0x04)), (Layer::Base, led(FN_KEY)), (Layer::Base, 200)] {
            let map = LayerMap::from([(led, KeyAction::key(0x06))]);
            assert!(d.apply_keymap(layer, &map, &mut held).is_err(), "{layer:?} {led}");
        }
        assert_eq!((sim.state().packets.len(), &held.keys), (sent, &fewer));
    }
}

#[test]
fn a_key_that_may_not_have_arrived_is_written_again() {
    let (sim, dir) = (Sim::ak820_max(), TempDir::new("st-unsure"));
    let mut d = known(&sim, &dir);
    let led = |key| Board::Ak820Max.leds().find(|&(_, k)| k == key).unwrap().0;
    let map: LayerMap = [0x04, 0x05, 0x06].map(|key| (led(key), KeyAction::key(0x07))).into();
    let mut held = Held::default();
    d.look().unwrap();
    let next = sim.state().packets.len() + 2;
    sim.state().faults.fail_write = Some(next);
    assert!(d.apply_keymap(Layer::Base, &map, &mut held).unwrap_err().is_transport());
    assert_eq!((held.keys.len(), sim.state().sent(cmd::KEY)), (1, 1), "the record has the one that went");
    drop(d);
    sim.state().faults.fail_write = None;
    // Back to how it was before: the record says two of them never changed,
    // and they are written all the same.
    let mut d = connect(&sim, &dir);
    d.apply_keymap(Layer::Base, &LayerMap::new(), &mut held).unwrap();
    assert_eq!((held.keys.len(), sim.state().sent(cmd::KEY)), (0, 1 + 3));
    d.apply_keymap(Layer::Base, &LayerMap::new(), &mut held).unwrap();
    assert_eq!(sim.state().sent(cmd::KEY), 1 + 3, "and only once");
}

#[test]
fn every_media_key_the_app_has_is_one_of_the_makers() {
    let codes: BTreeSet<u8> = CONSUMER.iter().map(|c| code_of(0x04, KeyAction::Consumer(c.code)).unwrap()).collect();
    assert_eq!(codes, keys::MEDIA.into_iter().collect());
    assert_eq!(code_of(0x04, KeyAction::key(0xE7)).unwrap(), 0xE7);
    let refused = |action| code_of(0x04, action).unwrap_err().to_string();
    assert!(refused(KeyAction::key(NO_TARGETS[0])).contains("0x32 is not a key the maker's tool assigns"));
    assert!(refused(KeyAction::Disabled).contains(OTHER_KEY));
    assert_eq!(code_of(0x8A, KeyAction::Default).unwrap(), 0x8A, "a key of its own goes back to itself");
}

#[test]
fn a_reset_on_the_keyboard_forgets_what_was_known() {
    let (sim, dir) = (Sim::ak820_max(), TempDir::new("st-reset"));
    let mut d = known(&sim, &dir);
    d.change_key(&Held::default()).unwrap();
    assert!(!d.take_reset() && left_behind(&dir.0, RECORD));
    sim.state().press_reset_keys();
    let e = d.key_back().unwrap_err();
    assert_eq!(e.stops(), Some(StopReason::KeyboardReset));
    assert!(d.take_reset() && !d.take_reset());
    assert!(d.light().is_none() && d.next_due().is_none() && !left_behind(&dir.0, RECORD));
}

/// A reset in the middle of saving keys takes those back that had gone.
#[test]
fn a_reset_empties_the_record_of_the_keys() {
    let (sim, dir) = (Sim::ak820_max(), TempDir::new("st-reset-keys"));
    let mut d = known(&sim, &dir);
    let led = |key| Board::Ak820Max.leds().find(|&(_, k)| k == key).unwrap().0;
    let map: LayerMap = [0x04, 0x05].map(|key| (led(key), KeyAction::key(0x07))).into();
    let mut held = keys_held([(led(0x06), KeyAction::key(0x07))]);
    sim.state().press_reset_keys();
    let e = d.apply_keymap(Layer::Base, &map, &mut held).unwrap_err();
    assert_eq!(e.stops(), Some(StopReason::KeyboardReset));
    assert!(held.keys.is_empty() && d.take_reset());
    assert!(sim.state().keys.is_empty());
    // The next save starts from there.
    d.apply_keymap(Layer::Base, &map, &mut held).unwrap();
    assert_eq!((held.keys == map, sim.state().sent(cmd::KEY)), (true, 2));
}

#[test]
fn the_guides_steps_go_out_and_come_back() {
    for sim in boards() {
        let (dir, board) = (TempDir::new("st-guide"), sim.state().board);
        let old = old_light(board);
        let mut d = known(&sim, &dir);
        let asked = d.ask().unwrap();
        assert!(asked.firmware.is_some(), "{board:?}");
        assert_eq!(asked.battery.is_some(), board != Board::Ak820);
        assert_eq!(asked.tells_light, (board == Board::Ak820Max).then_some(true));
        assert!(!asked.light.unwrap().exact, "its owner picked it");
        let unread = match board {
            Board::Ak820Max => vec![Unread::Colors, Unread::Keys],
            Board::Ak108V2 => vec![Unread::Light, Unread::Colors, Unread::Keys],
            Board::Ak820 => vec![Unread::Light, Unread::AllKeys],
        };
        assert_eq!(asked.unread, Some(unread));
        // One level down, then a steady one as bright as the old light, and
        // that one dimmer too.
        let light = d.dimmer().unwrap();
        assert_eq!((light.change, sim.state().light), (LightChange::Dimmer, Light { brightness: 2, ..old }));
        assert!(left_behind(&dir.0, RECORD));
        let light = d.steady().unwrap();
        let now = sim.state().light;
        assert_eq!(
            (light.change, now.effect, now.brightness),
            (LightChange::Same, steady_effect(board, old.effect), 3)
        );
        if board != Board::Ak820 {
            assert_eq!(now.color, BLUE);
        }
        assert_eq!(light.effect, request_of(board, now));
        d.dimmer().unwrap();
        assert_eq!(sim.state().light, Light { brightness: 2, ..now });
        d.back().unwrap();
        assert!(untouched(&sim) && !left_behind(&dir.0, RECORD));
        assert!(!d.light().unwrap().exact);
        if board == Board::Ak820 {
            for r in [d.show().map(|_| ()), d.paint_esc()] {
                assert!(r.is_err());
            }
            assert!(untouched(&sim) && !left_behind(&dir.0, RECORD));
            continue;
        }
        for _ in 0..100 {
            assert!(d.show().unwrap());
        }
        let lit: Vec<_> = (0..108).filter(|&led| sim.state().frame[led] != [0; 3]).collect();
        let keys: BTreeSet<_> = lit.iter().map(|&led| board.hid(led as u8).unwrap()).collect();
        assert_eq!(keys, QWE.into_iter().collect());
        d.end_show().unwrap();
        assert!(untouched(&sim));
        d.paint_esc().unwrap();
        let lit: Vec<_> = (0..108).filter(|&led| sim.state().paint[led] != [0; 3]).collect();
        assert_eq!(lit.iter().map(|&led| board.hid(led as u8).unwrap()).collect::<Vec<_>>(), [ESC]);
        d.back().unwrap();
        d.change_key(&Held::default()).unwrap();
        assert_eq!(sim.state().keys.get(&PAGE_DOWN), Some(&PAUSE));
        d.key_back().unwrap();
        assert!(untouched(&sim) && !left_behind(&dir.0, RECORD));
        // Its owner doesn't see it: the same goes out once more. Not when
        // the guide is over, and not over keys saved since.
        type Ends = fn(&mut StDriver);
        let endings: [(bool, Ends); 4] = [
            (true, |_| {}),
            (false, |d| d.undo().unwrap()),
            (false, |d| d.ask().map(|_| ()).unwrap()),
            (false, |d| {
                let key = LayerMap::from([(d.led_of(PAGE_DOWN).unwrap(), KeyAction::key(0x4A))]);
                d.apply_keymap(Layer::Base, &key, &mut Held::default()).unwrap();
            }),
        ];
        for (again, ends) in endings {
            d.change_key(&Held::default()).unwrap();
            d.key_back().unwrap();
            ends(&mut d);
            let keys = sim.state().sent(cmd::KEY);
            assert_eq!(d.key_back().is_ok(), again);
            assert_eq!(sim.state().sent(cmd::KEY) > keys, again);
        }
        assert_eq!(sim.state().keys.get(&PAGE_DOWN), Some(&0x4A));
        // The same for the light, with the same limits. Without a change of
        // the guide's nothing goes over the owner's.
        let back_goes = |d: &mut StDriver| {
            let effects = sim.state().sent(cmd::EFFECT);
            let done = d.back();
            assert!(done.is_ok() || matches!(done, Err(Error::NotNow)), "{done:?}");
            assert_eq!(sim.state().sent(cmd::EFFECT) > effects, done.is_ok());
            done.is_ok()
        };
        assert!(!back_goes(&mut d));
        d.dimmer().unwrap();
        assert!(back_goes(&mut d) && back_goes(&mut d));
        d.paint_esc().unwrap();
        assert!(back_goes(&mut d) && back_goes(&mut d));
        assert_eq!(sim.state().light, old);
        d.undo().unwrap();
        assert!(!back_goes(&mut d));
        d.dimmer().unwrap();
        assert!(back_goes(&mut d));
        d.apply_effect(&settings(&request_of(board, old))).unwrap();
        assert!(!back_goes(&mut d));
    }
}

#[test]
fn the_guide_shows_a_light_that_can_be_told_from_the_old_one() {
    for sim in with_colors() {
        let (dir, board) = (TempDir::new("st-steady"), sim.state().board);
        let mut d = connect(&sim, &dir);
        let blue = Light { effect: 7, brightness: 1, color: BLUE, ..Light::FACTORY }.fitted(board).unwrap();
        d.pick(&request_of(board, blue)).unwrap();
        d.steady().unwrap();
        assert_eq!(sim.state().light.color, YELLOW);
        d.back().unwrap();
        // Nothing is dimmer than the lowest level.
        let light = d.dimmer().unwrap();
        assert_eq!((light.change, sim.state().light.brightness), (LightChange::Brighter, 2));
    }
    // The AK820 has no colours to tell two steady lights apart.
    let (sim, dir) = (Sim::ak820(), TempDir::new("st-steady-ff01"));
    let mut d = connect(&sim, &dir);
    for effect in Board::Ak820.effects().iter().map(|e| e.effect) {
        let old = Light { effect, ..Light::FACTORY }.fitted(Board::Ak820).unwrap();
        d.apply_effect(&settings(&request_of(Board::Ak820, old))).unwrap();
        assert!(!d.light().unwrap().exact, "another one may have been chosen on it since");
        d.steady().unwrap();
        assert_ne!(sim.state().light.effect, effect);
        d.back().unwrap();
        assert_eq!(sim.state().light, old);
    }
}

#[test]
fn page_down_goes_back_to_what_the_app_had_it_do() {
    let (sim, dir) = (Sim::ak820_max(), TempDir::new("st-page-down"));
    let mut d = known(&sim, &dir);
    let led = d.led_of(PAGE_DOWN).unwrap();
    d.change_key(&keys_held([(led, KeyAction::key(0x4A))])).unwrap();
    std::mem::forget(d);
    let mut d = connect(&sim, &dir);
    assert!(d.next_due().is_some());
    d.run_due().unwrap();
    assert_eq!(sim.state().keys.get(&PAGE_DOWN), Some(&0x4A));
    assert!(d.next_due().is_none());
}

/// `word` as the app's macro editor has it.
fn steps(word: &str) -> Vec<MacroStep> {
    let press = |c: u8| [StepKind::KeyDown, StepKind::KeyUp].map(|kind| MacroStep::new(kind, 0x04 + (c - b'a'), 20));
    word.bytes().flat_map(press).collect()
}

/// What the simulated keyboard's keys type, by key.
fn words(sim: &Sim) -> Vec<(u8, u8, String)> {
    let word = |steps: &[MacroKey]| steps.iter().filter(|s| s.down).map(|s| char::from(b'a' + s.key - 4)).collect();
    sim.state().macros.iter().map(|(key, (times, steps))| (*key, *times, word(steps))).collect()
}

const fn macro_in(slot: u8, play: MacroPlay) -> KeyAction {
    KeyAction::Macro { slot, play }
}

/// A macro is on the keys that play it: saving keys puts it there, and saving
/// macros changes it on those keys and no others.
#[test]
fn a_macro_goes_onto_the_keys_that_play_it() {
    for sim in with_colors() {
        let dir = TempDir::new("st-macros");
        let mut d = known(&sim, &dir);
        let led = |key| d.led_of(key).unwrap();
        let (a, b, c) = (led(0x04), led(0x05), led(0x06));
        let mut held = Held { keys: LayerMap::new(), macros: vec![steps("one"), steps("two")] };
        let map = LayerMap::from([
            (a, macro_in(0, MacroPlay::Once)),
            (b, macro_in(1, MacroPlay::Times(3))),
            (c, macro_in(7, MacroPlay::Once)),
        ]);
        d.apply_keymap(Layer::Base, &map, &mut held).unwrap();
        assert_eq!(held.keys, map);
        // The third has no steps yet: its key is itself until it has.
        assert_eq!(words(&sim), [(0x04, 1, "one".into()), (0x05, 3, "two".into())]);

        let mut slots = vec![steps("one"), steps("deux")];
        slots.resize(7, Vec::new());
        slots.push(steps("new"));
        let macros = sim.state().sent(cmd::MACRO);
        d.write_macros(&slots, &held).unwrap();
        assert_eq!(sim.state().sent(cmd::MACRO), macros + 2, "the first is not written again");
        assert_eq!(words(&sim), [(0x04, 1, "one".into()), (0x05, 3, "deux".into()), (0x06, 1, "new".into())]);
        held.macros = slots;
        let sent = sim.state().packets.len();
        d.write_macros(&held.macros.clone(), &held).unwrap();
        assert_eq!(sim.state().packets.len(), sent, "nothing changed");

        // One is deleted: its key is itself again.
        let mut fewer = held.macros.clone();
        fewer[1].clear();
        d.write_macros(&fewer, &held).unwrap();
        assert_eq!(words(&sim), [(0x04, 1, "one".into()), (0x06, 1, "new".into())]);
        held.macros = fewer;
        d.apply_keymap(Layer::Base, &LayerMap::new(), &mut held).unwrap();
        assert!(words(&sim).is_empty() && d.left().is_empty());
        assert!(sim.state().keys.iter().all(|(key, code)| key == code));
    }
}

/// The keys the pages don't offer are those the maker's tool has no code for.
#[test]
fn a_key_it_cannot_send_is_not_offered() {
    use kb_protocol::sonix::keymap::USAGES;
    let missing = USAGES.iter().map(|k| k.code).filter(|c| !keys::is_target(*c) && !(0x68..=0x73).contains(c));
    assert_eq!(missing.collect::<Vec<_>>(), NO_TARGETS);
}

/// What the keyboard can't play is refused before anything goes out, on a
/// key or not; the page says why by these words (errorRules.ts).
#[test]
fn a_macro_it_cannot_play_changes_nothing() {
    let (sim, dir) = (Sim::ak820_max(), TempDir::new("st-macros-refused"));
    let mut d = known(&sim, &dir);
    let sent = sim.state().packets.len();
    let step = |kind, delay_ms| MacroStep { kind, code: 4, delay_ms };
    use StepKind::{KeyDown, KeyUp, MouseDown, MouseUp};
    for (bad, why) in [
        (vec![step(KeyDown, 20)], "the macro never lets go of key"),
        (vec![step(KeyUp, 20)], "the macro lets go of key 0x04 before pressing it"),
        (vec![step(MouseDown, 20), step(MouseUp, 20)], "on this keyboard a macro presses keys only"),
        (vec![step(KeyDown, 31_001), step(KeyUp, 20)], "a macro waits 31 seconds at most on this keyboard"),
        (steps(&"a".repeat(31)), "a macro has 1 to 60 steps on this keyboard"),
        (
            [KeyDown, KeyUp].map(|kind| MacroStep { kind, code: NO_TARGETS[0], delay_ms: 20 }).to_vec(),
            "0x32 is not a key the maker's tool assigns",
        ),
    ] {
        let e = d.write_macros(&[steps("one"), bad], &Held::default()).unwrap_err().to_string();
        assert!(e.contains(why), "{e}");
    }
    let led = d.led_of(0x04).unwrap();
    for play in [MacroPlay::Toggle, MacroPlay::WhileHeld] {
        let mut held = Held { keys: LayerMap::new(), macros: vec![steps("one")] };
        let e = d.apply_keymap(Layer::Base, &LayerMap::from([(led, macro_in(0, play))]), &mut held).unwrap_err();
        assert!(e.to_string().contains("on this keyboard a macro plays once or so many times"), "{e}");
    }
    assert_eq!(sim.state().packets.len(), sent);
    assert!(connect(&Sim::ak820(), &dir).write_macros(&[steps("one")], &Held::default()).is_err());
}

/// The cable goes at every packet of a save: no key keeps half a macro. The
/// keys are then as the app's record says, and the save can be done again.
#[test]
fn a_save_with_macros_cut_off_is_taken_back_whole() {
    for make in [Sim::ak820_max, Sim::ak108_v2] {
        for of_keys in [true, false] {
            let mut cuts = 0;
            for packet in 1.. {
                let (sim, dir) = (make(), TempDir::new("st-macros-cut"));
                let mut d = known(&sim, &dir);
                let led = |d: &StDriver, key| d.led_of(key).unwrap();
                let (a, b) = (led(&d, 0x04), led(&d, 0x05));
                let mut held = Held { keys: LayerMap::new(), macros: vec![steps("one"), steps("two")] };
                let both = LayerMap::from([(a, macro_in(0, MacroPlay::Once)), (b, macro_in(0, MacroPlay::Times(2)))]);
                d.apply_keymap(Layer::Base, &both, &mut held).unwrap();
                let other = LayerMap::from([(a, macro_in(1, MacroPlay::Once)), (b, macro_in(1, MacroPlay::Once))]);
                let slots = [steps("new"), steps("two")];
                let next = sim.state().packets.len() + packet;
                sim.state().faults.fail_write = Some(next);
                let saved = if of_keys {
                    d.apply_keymap(Layer::Base, &other, &mut held)
                } else {
                    d.write_macros(&slots, &held)
                };
                drop(d);
                sim.state().faults = Faults::default();
                let mut d = connect(&sim, &dir);
                if d.next_due().is_some() {
                    assert!(left_behind(&dir.0, RECORD) && d.changed().is_empty(), "the page heard of it");
                    d.run_due().unwrap();
                }
                let at = format!("keys: {of_keys}, packet {packet}");
                assert!(!left_behind(&dir.0, RECORD), "{at}");
                let says = |d: &StDriver, key| match d.does_now(key, &held).unwrap() {
                    Does::Plays { times, steps } => (times, macro_keys(&steps)),
                    Does::Acts(_) => panic!("{at}"),
                };
                if saved.is_err() {
                    cuts += 1;
                    for key in [0x04, 0x05] {
                        assert_eq!(sim.state().macros.get(&key), Some(&says(&d, key)), "{at}");
                    }
                }
                let again = if of_keys {
                    d.apply_keymap(Layer::Base, &other, &mut held)
                } else {
                    d.write_macros(&slots, &held)
                };
                again.unwrap();
                let word = if of_keys { "two" } else { "new" };
                assert!(words(&sim).iter().all(|w| w.2 == word) && words(&sim).len() == 2, "{at}");
                if saved.is_ok() {
                    break;
                }
            }
            assert!(cuts > 5, "{cuts}");
        }
    }
}

/// It stops answering between two keys: the one that went is taken back too.
#[test]
fn a_macro_save_that_gets_no_answer_is_taken_back() {
    let (sim, dir) = (Sim::ak820_max(), TempDir::new("st-macros-silent"));
    let mut d = known(&sim, &dir);
    let keys: LayerMap = (0x04..=0x09).map(|key| (d.led_of(key).unwrap(), macro_in(0, MacroPlay::Once))).collect();
    let mut held = Held { keys: LayerMap::new(), macros: vec![steps("one")] };
    d.apply_keymap(Layer::Base, &keys, &mut held).unwrap();
    sim.wait(Duration::from_secs(1));
    let next = sim.state().packets.len() + 2;
    sim.state().faults.mute_from = Some(next);
    assert!(matches!(d.write_macros(&[steps("new")], &held), Err(Error::St(StError::NoAnswer))));
    assert!(words(&sim).iter().any(|w| w.2 == "new"));
    sim.state().faults = Faults::default();
    d.run_due().unwrap();
    assert!(words(&sim).len() == 6 && words(&sim).iter().all(|w| w.2 == "one"));
    assert!(d.left().is_empty());
}

/// Page Down plays a macro of the app's: both of the guide's steps give that
/// one back, after a new start too, and it needs the macros' way of writing.
#[test]
fn page_down_gets_the_apps_macro_back() {
    type Act = fn(&mut StDriver, &Held) -> Result<()>;
    let acts: [(Act, UnlockStep); 2] =
        [(|d, held| d.change_key(held), UnlockStep::Keymap), (|d, held| d.put_macro(held), UnlockStep::Macros)];
    for (act, named) in acts {
        for restart in [false, true] {
            let (sim, dir) = (Sim::ak820_max(), TempDir::new("st-macros-page-down"));
            let mut d = known(&sim, &dir);
            let map = LayerMap::from([(d.led_of(PAGE_DOWN).unwrap(), macro_in(0, MacroPlay::Times(2)))]);
            let mut held = Held { keys: LayerMap::new(), macros: vec![steps("mine")] };
            d.apply_keymap(Layer::Base, &map, &mut held).unwrap();
            assert_eq!(d.page_down_goes_by(&held), UnlockStep::Macros);
            act(&mut d, &held).unwrap();
            assert_eq!((d.left(), d.changed()), (vec![UnlockStep::Macros], vec![named]));
            if restart {
                std::mem::forget(d);
                connect(&sim, &dir).run_due().unwrap();
            } else {
                d.key_back().unwrap();
            }
            assert_eq!(words(&sim), [(PAGE_DOWN, 2, "mine".into())]);
        }
    }
}

/// The guide's macro types its word on Page Down, and goes again: to the
/// key's own code, or to the other key the app had it be.
#[test]
fn the_guides_macro_goes_onto_page_down_and_off_again() {
    for make in [Sim::ak820_max, Sim::ak108_v2] {
        let (sim, dir) = (make(), TempDir::new("st-macro"));
        let mut d = known(&sim, &dir);
        let none = Held::default();
        assert!(matches!(d.macro_back(&none), Err(Error::NotNow)), "there is none");
        assert!(!d.macro_unseen() && matches!(d.macro_gone(), Err(Error::NotNow)));
        d.put_macro(&Held::default()).unwrap();
        let (times, steps) = sim.state().macros.get(&PAGE_DOWN).cloned().unwrap();
        let word: String = steps.iter().filter(|s| s.down).map(|s| char::from(b'a' + s.key - 4)).collect();
        assert_eq!((times, word.as_str(), steps.len()), (1, "keymotion", 18));
        assert_eq!(d.left(), [UnlockStep::Keymap], "its way back is a key's");
        assert_eq!(d.changed(), [UnlockStep::Macros], "and the page names the macro");
        assert!(matches!(d.key_anew(&none), Err(Error::NotNow)), "the plain way first");
        assert!(d.macro_back(&none).unwrap(), "as a save takes one off");
        assert!(!d.macro_back(&none).unwrap(), "a save sends it once");
        assert!(d.macro_unseen(), "until its owner says so");
        assert!(untouched(&sim) && !left_behind(&dir.0, RECORD));
        // It still plays: another key, and then its own. The next save writes
        // that key again, though nothing of the page's changed it.
        let keys = sim.state().sent(cmd::KEY);
        d.key_anew(&none).unwrap();
        let sent: Vec<u8> = sim.state().packets.iter().filter(|p| p[5] == cmd::KEY).skip(keys).map(|p| p[8]).collect();
        assert_eq!(sent, [PAUSE, PAGE_DOWN]);
        assert!(untouched(&sim) && d.left().is_empty());
        // The plain way failed: doing it again makes no success of it, a new
        // macro that goes off that way does.
        assert!(!d.macro_back(&none).unwrap());
        d.put_macro(&none).unwrap();
        assert!(d.macro_gone().is_err(), "it is on the key");
        assert!(d.macro_back(&none).unwrap());
        d.key_anew(&none).unwrap();
        d.macro_gone().unwrap();
        assert!(!d.macro_unseen());
        let keys = sim.state().sent(cmd::KEY);
        d.apply_keymap(Layer::Base, &LayerMap::new(), &mut Held::default()).unwrap();
        assert_eq!(sim.state().sent(cmd::KEY), keys + 1);
        d.apply_keymap(Layer::Base, &LayerMap::new(), &mut Held::default()).unwrap();
        assert_eq!(sim.state().sent(cmd::KEY), keys + 1);
        // A key of the key step is no macro.
        d.change_key(&Held::default()).unwrap();
        assert!(matches!(d.macro_back(&none), Err(Error::NotNow)));
        d.key_back().unwrap();
        assert!(matches!(d.macro_back(&none), Err(Error::NotNow)) && matches!(d.key_anew(&none), Err(Error::NotNow)));

        // The app went down with it on the key.
        let led = d.led_of(PAGE_DOWN).unwrap();
        d.put_macro(&keys_held([(led, KeyAction::key(0x4A))])).unwrap();
        std::mem::forget(d);
        let mut d = connect(&sim, &dir);
        d.run_due().unwrap();
        assert!(sim.state().macros.is_empty());
        assert_eq!(sim.state().keys.get(&PAGE_DOWN), Some(&0x4A));
    }
    let (sim, dir) = (Sim::ak820(), TempDir::new("st-macro-none"));
    assert!(connect(&sim, &dir).put_macro(&Held::default()).is_err());
    assert!(sim.state().packets.is_empty());
}

/// The step is left before its owner saw Page Down back: that stays known over
/// the next connection, which can take the macro off again, and every save of
/// keys writes Page Down until they say that it is gone.
#[test]
fn a_macro_nobody_saw_gone_is_remembered() {
    for make in [Sim::ak820_max, Sim::ak108_v2] {
        let (sim, dir) = (make(), TempDir::new("st-macro-unseen"));
        let none = Held::default();
        let mut d = known(&sim, &dir);
        d.put_macro(&none).unwrap();
        d.undo().unwrap();
        assert!(sim.state().macros.is_empty() && d.left().is_empty() && d.macro_unseen());
        drop(d);
        let mut d = connect(&sim, &dir);
        assert!(d.macro_unseen() && d.left().is_empty());
        for _ in 0..2 {
            let keys = sim.state().sent(cmd::KEY);
            d.apply_keymap(Layer::Base, &LayerMap::new(), &mut Held::default()).unwrap();
            assert_eq!(sim.state().sent(cmd::KEY), keys + 1, "written again each time");
        }
        // It goes back to what the record says now.
        let led = d.led_of(PAGE_DOWN).unwrap();
        let home = keys_held([(led, KeyAction::key(0x4A))]);
        assert!(!d.macro_back(&home).unwrap(), "not the first that went out");
        assert_eq!(sim.state().keys.get(&PAGE_DOWN), Some(&0x4A));
        d.key_anew(&home).unwrap();
        assert_eq!(sim.state().keys.get(&PAGE_DOWN), Some(&0x4A));
        d.macro_gone().unwrap();
        assert!(matches!(d.macro_back(&none), Err(Error::NotNow)) && matches!(d.macro_gone(), Err(Error::NotNow)));
        drop(d);
        assert!(!connect(&sim, &dir).macro_unseen());
    }
    // A reset takes every macro off.
    let (sim, dir) = (Sim::ak820_max(), TempDir::new("st-macro-reset"));
    let mut d = known(&sim, &dir);
    d.put_macro(&Held::default()).unwrap();
    d.undo().unwrap();
    sim.state().press_reset_keys();
    let _ = d.hear();
    assert!(!d.macro_unseen());
}

/// The light is heard from the keyboard itself, without a single packet.
#[test]
fn a_light_changed_on_the_keyboard_is_heard() {
    let (sim, dir) = (Sim::ak820_max(), TempDir::new("st-listen"));
    let mut d = connect(&sim, &dir);
    let slice = Duration::from_millis(100);
    assert_eq!(d.listen(slice).unwrap(), None);
    let theirs = Light { effect: 9, color: 4, ..Light::FACTORY };
    sim.state().press_light_keys(theirs);
    let light = d.listen(slice).unwrap().expect("heard");
    assert!(light.exact && light.effect == request_of(Board::Ak820Max, theirs));
    assert!(sim.state().packets.is_empty());
    // Not while the guide shows one: it would be taken for the old light.
    d.steady().unwrap();
    assert!(matches!(d.listen(slice), Err(Error::NotNow)));
    d.back().unwrap();
    // And one changed between two steps is the one to go back to.
    let other = Light { effect: 3, ..theirs };
    sim.state().press_light_keys(other);
    d.steady().unwrap();
    d.back().unwrap();
    assert_eq!(sim.state().light, other);
    // The AK108 V2 doesn't say.
    assert!(connect(&Sim::ak108_v2(), &TempDir::new("st-listen-v2")).listen(slice).is_err());
}

/// One of the guide's steps, by name.
type Step = (&'static str, fn(&mut StDriver) -> Result<()>);

const STEPS: [Step; 10] = [
    ("dimmer", |d| d.dimmer().map(|_| ())),
    ("steady", |d| d.steady().map(|_| ())),
    ("back", |d| {
        d.dimmer()?;
        d.back().map(|_| ())
    }),
    ("show", |d| {
        for _ in 0..3 {
            d.show()?;
        }
        d.end_show()
    }),
    ("paint", |d| {
        d.paint_esc()?;
        d.back().map(|_| ())
    }),
    ("key", |d| d.change_key(&Held::default())),
    ("key back", |d| {
        d.change_key(&Held::default())?;
        d.key_back()
    }),
    ("macro", |d| d.put_macro(&Held::default())),
    ("macro back", |d| {
        d.put_macro(&Held::default())?;
        d.macro_back(&Held::default()).map(drop)
    }),
    ("key anew", |d| {
        d.put_macro(&Held::default())?;
        d.macro_back(&Held::default())?;
        d.key_anew(&Held::default())
    }),
];

/// The cable goes at every single packet of every step: nothing more is sent
/// then, and the next connection leaves the keyboard as its owner had it.
#[test]
fn a_cable_pulled_anywhere_is_made_good_by_the_next_connection() {
    for make in [Sim::ak820_max, Sim::ak108_v2] {
        for (name, step) in STEPS {
            let mut cuts = 0;
            for packet in 1.. {
                let (sim, dir) = (make(), TempDir::new("st-cable"));
                let mut d = known(&sim, &dir);
                let next = sim.state().packets.len() + packet;
                sim.state().faults.fail_write = Some(next);
                let Err(e) = step(&mut d) else { break };
                cuts += 1;
                assert!(e.is_transport(), "{name}, packet {packet}: {e}");
                assert_eq!(e.stops(), Some(StopReason::WriteFailed));
                let sent = sim.state().packets.len();
                assert!(d.undo().is_err() || d.next_due().is_none());
                drop(d);
                assert_eq!(sim.state().packets.len(), sent, "{name}, packet {packet}: something went out after it");
                sim.state().faults = Faults::default();
                let was_untouched = untouched(&sim);
                let mut d = connect(&sim, &dir);
                assert!(was_untouched || d.next_due().is_some(), "{name}, packet {packet}: forgotten");
                if d.next_due().is_some() {
                    d.run_due().unwrap_or_else(|e| panic!("{name}, packet {packet}: {e}"));
                }
                assert!(untouched(&sim) && d.next_due().is_none(), "{name}, packet {packet}");
                assert!(!left_behind(&dir.0, RECORD));
            }
            assert!(cuts > 1, "{name}: {cuts}");
        }
    }
}

/// No answer, one of another keyboard, or a switch that was turned: a step
/// sends nothing but its question.
#[test]
fn a_keyboard_that_does_not_answer_as_it_should_is_not_written_to() {
    type Trouble = (fn(&Sim), StopReason);
    let troubles: [Trouble; 3] = [
        (|s| s.state().faults.silent = true, StopReason::NoAnswer),
        (|s| s.state().faults.ids = Some((0x1A2C, 0x1234)), StopReason::WrongAnswer),
        (|s| s.state().link = 1, StopReason::WrongSwitch),
    ];
    for make in [Sim::ak820_max, Sim::ak108_v2] {
        for (name, step) in STEPS {
            for (happens, why) in troubles {
                let (sim, dir) = (make(), TempDir::new("st-answers"));
                let mut d = known(&sim, &dir);
                // Longer than an answer counts.
                sim.wait(Duration::from_secs(1));
                let before = sim.state().packets.len();
                happens(&sim);
                let e = step(&mut d).unwrap_err();
                assert_eq!(e.stops(), Some(why), "{name}: {e}");
                assert!(!e.is_transport(), "{name}: {e}");
                assert!(sim.state().packets[before..].iter().all(|p| p[5] == cmd::STATUS), "{name}");
                assert!(untouched(&sim) && !d.reports().is_empty(), "{name}");
                assert!(!left_behind(&dir.0, RECORD), "{name}: nothing changed, nothing to put back");
            }
        }
    }
}

#[test]
fn the_app_says_what_it_can_ask() {
    let (sim, dir) = (Sim::ak820_max(), TempDir::new("st-info"));
    let info = connect(&sim, &dir).device_info().unwrap().unwrap();
    assert_eq!((info.battery, info.charge), (Some(100), None));
    assert!(connect(&Sim::ak820(), &dir).device_info().unwrap().is_none(), "it has nothing to say");
}

/// The LED map that makes the AK820's keys `pairs` (by their codes) act as
/// others.
fn ak820_map(pairs: &[(u8, u8)]) -> LayerMap {
    let led = |key| Board::Ak820.leds().find(|&(_, k)| k == key).unwrap().0;
    pairs.iter().map(|&(key, code)| (led(key), KeyAction::key(code))).collect()
}

/// An AK820 whose Esc its owner gave another job in AJAZZ's program.
fn ak820_in_use() -> Sim {
    let sim = Sim::ak820();
    sim.state().keys.insert(ESC, 0x39);
    sim
}

#[test]
fn the_ak820s_keys_are_saved_together() {
    let (sim, dir) = (ak820_in_use(), TempDir::new("st-table"));
    let (mut d, mut held) = (connect(&sim, &dir), Held::default());
    let two = ak820_map(&[(0x04, 0x05), (PAGE_DOWN, 0x4A)]);
    d.apply_keymap(Layer::Base, &two, &mut held).unwrap();
    assert_eq!(sim.state().keys, BTreeMap::from([(0x04, 0x05), (PAGE_DOWN, 0x4A)]), "and nothing of AJAZZ's");
    assert!(held.keys == two && !left_behind(&dir.0, RECORD));
    // The same once more: nothing goes, also after the app was started again.
    let sent = sim.state().packets.len();
    d.apply_keymap(Layer::Base, &two, &mut held).unwrap();
    let mut d = connect(&sim, &dir);
    d.apply_keymap(Layer::Base, &two, &mut held).unwrap();
    assert_eq!(sim.state().packets.len(), sent);
    // What it can't do is refused before anything goes: a 13th key, a media
    // key, a macro, another layer.
    let many: Vec<_> = table::SOURCES[..13].iter().map(|&key| (key, 0x65)).collect();
    let e = d.apply_keymap(Layer::Base, &ak820_map(&many), &mut held).unwrap_err().to_string();
    assert!(e.contains("this keyboard keeps 12 changed keys at most, not 13"), "{e}");
    let play = KeyAction::Macro { slot: 0, play: MacroPlay::Once };
    for action in [KeyAction::Consumer(0xE9), play, KeyAction::Disabled, KeyAction::key(0x66)] {
        assert!(d.apply_keymap(Layer::Base, &LayerMap::from([(15, action)]), &mut held).is_err(), "{action:?}");
    }
    assert!(d.apply_keymap(Layer::Fn, &two, &mut held).is_err());
    assert!(sim.state().packets.len() == sent && held.keys == two && !left_behind(&dir.0, RECORD));
    // Twelve are fine, and none at all is the factory's own.
    d.apply_keymap(Layer::Base, &ak820_map(&many[..12]), &mut held).unwrap();
    assert_eq!(sim.state().keys.len(), 12);
    d.apply_keymap(Layer::Base, &LayerMap::new(), &mut held).unwrap();
    assert!(sim.state().keys.is_empty() && held.keys.is_empty());
}

/// Whatever packet a save stops at, the keys of the last one that went
/// through are what the next connection writes, whole.
#[test]
fn a_save_of_the_ak820s_keys_that_is_cut_off_is_taken_back() {
    let old = BTreeMap::from([(0x04, 0x05)]);
    for at in 1..=usize::from(table::PACKETS) {
        let (sim, dir) = (ak820_in_use(), TempDir::new("st-table-cut"));
        let (mut d, mut held) = (connect(&sim, &dir), Held::default());
        d.apply_keymap(Layer::Base, &ak820_map(&[(0x04, 0x05)]), &mut held).unwrap();
        let kept = held.clone();
        let next = sim.state().packets.len() + at;
        sim.state().faults.fail_write = Some(next);
        let e = d.apply_keymap(Layer::Base, &ak820_map(&[(0x04, 0x06)]), &mut held).unwrap_err();
        assert!(e.is_transport() && held == kept, "packet {at}");
        drop(d);
        sim.state().faults.fail_write = None;
        assert!(left_behind(&dir.0, RECORD), "packet {at}");
        let mut d = connect(&sim, &dir);
        assert_eq!(d.left(), [UnlockStep::Keymap]);
        let sent = sim.state().packets.len();
        d.run_due().unwrap();
        assert!(d.next_due().is_none() && !left_behind(&dir.0, RECORD));
        assert_eq!(sim.state().keys, old, "packet {at}");
        // Closed first, as the page does after one that got stuck.
        assert_eq!(sim.state().packets.len() - sent, 1 + usize::from(table::PACKETS));
    }
    // One that couldn't even begin leaves nothing behind.
    let (sim, dir) = (ak820_in_use(), TempDir::new("st-table-silent"));
    sim.state().faults.silent = true;
    let mut d = connect(&sim, &dir);
    assert!(d.apply_keymap(Layer::Base, &ak820_map(&[(0x04, 0x05)]), &mut Held::default()).is_err());
    assert!(!left_behind(&dir.0, RECORD) && sim.state().packets.is_empty());
}

#[test]
fn the_guide_gives_all_of_the_ak820s_keys_back() {
    let (sim, dir) = (ak820_in_use(), TempDir::new("st-table-guide"));
    let mut d = connect(&sim, &dir);
    assert!(matches!(d.key_back(), Err(Error::NotNow)), "nothing was changed");
    d.change_key(&Held::default()).unwrap();
    assert_eq!(sim.state().keys, BTreeMap::from([(PAGE_DOWN, PAUSE)]));
    assert_eq!((d.left(), d.changed()), (vec![UnlockStep::Keymap], vec![UnlockStep::Keymap]));
    d.key_back().unwrap();
    assert!(sim.state().keys.is_empty() && !left_behind(&dir.0, RECORD));
    // Not seen to work: the same once more, until the guide is over.
    d.key_back().unwrap();
    d.undo().unwrap();
    assert!(matches!(d.key_back(), Err(Error::NotNow)));
    // The app goes down in the middle of the step.
    d.change_key(&Held::default()).unwrap();
    std::mem::forget(d);
    let mut d = connect(&sim, &dir);
    d.run_due().unwrap();
    assert!(sim.state().keys.is_empty() && !left_behind(&dir.0, RECORD));
    // Keys saved here come back with it, also when there is no room for one
    // more next to them.
    for count in [3, 12] {
        let pairs: Vec<_> = table::SOURCES[..count].iter().map(|&key| (key, 0x65)).collect();
        let mut held = Held::default();
        d.apply_keymap(Layer::Base, &ak820_map(&pairs), &mut held).unwrap();
        d.change_key(&held).unwrap();
        let during = sim.state().keys.clone();
        assert_eq!((during.len(), during.get(&PAGE_DOWN)), (if count == 3 { 4 } else { 1 }, Some(&PAUSE)));
        d.key_back().unwrap();
        assert_eq!(sim.state().keys, pairs.into_iter().collect());
    }
}

/// An AK820 with one key saved from here, and a save after it that got stuck
/// half-way. The keyboard takes everything again.
fn ak820_cut_off(dir: &TempDir) -> (Sim, Held) {
    let (sim, mut held) = (Sim::ak820(), Held::default());
    let mut d = connect(&sim, dir);
    d.apply_keymap(Layer::Base, &ak820_map(&[(0x04, 0x05)]), &mut held).unwrap();
    let tried = sim.state().tried;
    sim.state().faults.stuck = (tried + 7..tried + 400).collect();
    let e = d.apply_keymap(Layer::Base, &ak820_map(&[(0x04, 0x06)]), &mut held).unwrap_err();
    assert!(e.is_stalled() && !d.gave_up(), "{e}");
    sim.state().faults.stuck.clear();
    (sim, held)
}

/// A light sent into a table that was cut off would be taken for its rest.
#[test]
fn a_light_waits_until_the_ak820s_table_is_whole_again() {
    let dir = TempDir::new("st-table-light");
    let (sim, _) = ak820_cut_off(&dir);
    let light = request_of(Board::Ak820, old_light(Board::Ak820));
    let sent = sim.state().packets.len();
    connect(&sim, &dir).apply_effect(&settings(&light)).unwrap();
    assert_eq!(sim.state().keys, BTreeMap::from([(0x04, 0x05)]));
    assert_eq!(sim.state().light, old_light(Board::Ak820));
    // Closed, the last saved one whole, and only then the light.
    assert!(sim.state().packets.len() - sent > 1 + usize::from(table::PACKETS));
    assert!(!left_behind(&dir.0, RECORD));
}

/// Put back once without success, nothing more goes out before the cable was
/// out: not by itself, not with a light, and not with other keys.
#[test]
fn a_table_that_gets_stuck_again_waits_for_the_cable() {
    let dir = TempDir::new("st-table-again");
    let (sim, mut held) = ak820_cut_off(&dir);
    let (light, old) = (old_light(Board::Ak820), sim.state().light);
    let wanted = settings(&request_of(Board::Ak820, light));
    let tried = sim.state().tried;
    sim.state().faults.stuck = (tried + 3..tried + 400).collect();
    let mut d = connect(&sim, &dir);
    assert!(d.next_due().is_some());
    assert!(d.apply_effect(&wanted).unwrap_err().is_stalled());
    assert!(d.gave_up() && d.next_due().is_none());
    // The next connection is told.
    sim.state().faults.stuck.clear();
    let tried = sim.state().tried;
    let mut d = connect(&sim, &dir);
    d.give_up();
    assert!(d.next_due().is_none());
    for e in [
        d.apply_effect(&wanted).unwrap_err(),
        d.run_due().unwrap_err(),
        d.change_key(&held).unwrap_err(),
        d.apply_keymap(Layer::Base, &LayerMap::new(), &mut held).unwrap_err(),
    ] {
        assert_eq!(e.to_string(), CUT_TABLE);
    }
    assert_eq!(sim.state().tried, tried);
    assert_eq!(sim.state().light, old);
    // The cable was out.
    let mut d = connect(&sim, &dir);
    d.run_due().unwrap();
    d.apply_effect(&wanted).unwrap();
    assert_eq!(sim.state().keys, BTreeMap::from([(0x04, 0x05)]));
    assert_eq!(sim.state().light, light);
    // Without a table that was cut off there is nothing to give up.
    d.give_up();
    assert!(!d.gave_up());
}

/// The notes are gone, the app's record is not: the keys in it come back after
/// the guide, and after a save that was cut off.
#[test]
fn without_notes_the_apps_record_says_what_comes_back() {
    let saved = BTreeMap::from([(0x04, 0x05), (0x06, 0x07)]);
    let held = Held { keys: ak820_map(&[(0x04, 0x05), (0x06, 0x07)]), ..Held::default() };
    let (sim, dir) = (Sim::ak820(), TempDir::new("st-table-record"));
    sim.state().keys = saved.clone();
    let mut d = connect(&sim, &dir);
    d.change_key(&held).unwrap();
    assert_eq!(sim.state().keys.len(), 3, "and Page Down");
    d.key_back().unwrap();
    assert_eq!(sim.state().keys, saved);

    let (sim, dir) = (Sim::ak820(), TempDir::new("st-table-record-cut"));
    let mut mine = held.clone();
    sim.state().faults.fail_write = Some(9);
    let mut d = connect(&sim, &dir);
    assert!(d.apply_keymap(Layer::Base, &LayerMap::new(), &mut mine).is_err());
    sim.state().faults.fail_write = None;
    connect(&sim, &dir).run_due().unwrap();
    assert_eq!(sim.state().keys, saved);

    // Nothing went out: the same save isn't taken for done.
    let (sim, dir) = (Sim::ak820(), TempDir::new("st-table-record-silent"));
    sim.state().faults.silent = true;
    let mut d = connect(&sim, &dir);
    assert!(d.apply_keymap(Layer::Base, &held.keys, &mut mine).is_err());
    sim.state().faults.silent = false;
    connect(&sim, &dir).apply_keymap(Layer::Base, &held.keys, &mut mine).unwrap();
    assert_eq!(sim.state().keys, saved);
}

/// The app waits for a save for as long as the slowest one may take.
#[test]
fn the_slowest_table_is_waited_for() {
    let packets = u32::from(table::PACKETS) + 1;
    let slowest = (TABLE_PACKET_WAIT * packets + TABLE_REST) * TABLE_ATTEMPTS as u32;
    assert!(Protocol::ShinetekFf01.facts().saves_take.unwrap() > slowest, "{slowest:?}");
}
