//! The device actor with the simulated keyboards of a family that is tried
//! through the guide's own steps (guide.rs): what goes to them, and when.

use super::*;
use crate::aa::tests::TempDir;
use crate::guide::{GuideState, LightChange};
use crate::sim::{Kind, SimBoard, SimRadio};
use crate::trial::StepAnswer;
use kb_core::shinetek::sim::Sim;
use kb_core::shinetek::Light;
use kb_protocol::shinetek::cmd;

fn actor_with(board: SimBoard, dir: &TempDir) -> Actor {
    crate::trial::NO_PROOFS.set(true);
    let keymaps = settings::load_keymaps(&dir.0);
    let mut a = Actor::new(
        Ui(None),
        Arc::new(Mutex::new(Snapshot::default())),
        LedCalibration::default(),
        ClockSettings::default(),
        keymaps,
        MacroRecord::default(),
        Some(dir.0.clone()),
    );
    a.ports = Ports::Sim(board);
    a.programs = || None;
    look(&mut a);
    a
}

fn actor(name: &str, dir: &TempDir) -> (Actor, Sim) {
    let board = SimBoard::new(name, "").unwrap();
    let Some(Kind::Shinetek(sim)) = board.kind() else { panic!("{name} is not one of them") };
    let sim = sim.clone();
    (actor_with(board, dir), sim)
}

/// Two turns of the run loop, but for the requests.
fn look(a: &mut Actor) {
    for _ in 0..2 {
        a.enumerate();
        if a.driver_due().is_some_and(|due| Instant::now() >= due) {
            a.run_driver_due();
        }
    }
}

/// The app goes down here, and is started again with the same keyboard.
fn started_again(mut a: Actor, dir: &TempDir) -> Actor {
    let Ports::Sim(board) = &a.ports else { unreachable!("simulated") };
    let board = board.again();
    // Nothing is run any more, the driver's own way out included.
    std::mem::forget(a.command.take());
    drop(a);
    actor_with(board, dir)
}

fn plug(a: &mut Actor, cable: bool) {
    let Ports::Sim(board) = &mut a.ports else { unreachable!("simulated") };
    board.set_radio(SimRadio { cable, bluetooth: None });
    look(a);
}

fn call<T>(a: &mut Actor, make: impl FnOnce(Reply<T>) -> Request) -> Result<T, String> {
    let (tx, rx) = mpsc::channel();
    a.handle(make(tx));
    rx.try_recv().expect("answered")
}

fn info(a: &Actor) -> KeyboardInfo {
    let s = a.shared.lock().unwrap();
    assert_eq!(s.keyboards.len(), 1);
    s.keyboards[0].clone()
}

fn show_step(a: &mut Actor, step: Option<UnlockStep>) {
    let key = a.trial_key().unwrap();
    call(a, |reply| Request::TrialTry { key, step, reply }).unwrap();
}

/// What the guide gets for `action`, with its step showing; what takes its
/// time is over at once.
fn step(a: &mut Actor, action: GuideAction) -> GuideAnswer {
    if let Some(step) = action.step() {
        show_step(a, Some(step));
    }
    let key = a.trial_key().unwrap();
    let (tx, rx) = mpsc::channel();
    a.handle(Request::GuideStep { key, action, reply: tx });
    a.run_guide();
    a.guide.hurry();
    a.run_guide();
    rx.try_recv().expect("answered").unwrap()
}

fn stop(a: &mut Actor) -> GuideAnswer {
    let key = a.trial_key().unwrap();
    call(a, |reply| Request::GuideStop { key, reply }).unwrap()
}

/// The answers, and the yes to the firmware nobody tried that the first save
/// of a session asks for.
fn worked(a: &mut Actor, steps: &[UnlockStep]) {
    let key = a.trial_key().unwrap();
    a.handle(Request::ConfirmFirmware(kb_devices::firmware_text(a.usb_firmware.unwrap())));
    for &step in steps {
        a.trial_answer(&key, step, StepAnswer::Worked).unwrap();
    }
    show_step(a, None);
}

/// The light `mode` as the page sends it.
fn effect(mode: u8) -> EffectSettings {
    EffectSettings { mode, color: [0, 0, 255], rainbow: false, brightness: 3, speed: 3, direction: 0 }
}

fn save(a: &mut Actor, mode: u8) -> Result<(), String> {
    call(a, |reply| Request::ApplyEffect(effect(mode), FeatureId::LightingEffect, reply))
}

fn lit(layer: LightLayer) -> Request {
    Request::SetLayer(layer, Some(LiveFrame { colors: vec![(15, [0, 255, 0])], level: 1.0 }))
}

/// Guided up to a light to go back to.
fn guided(name: &str, dir: &TempDir) -> (Actor, Sim) {
    let (mut a, sim) = actor(name, dir);
    assert_eq!(step(&mut a, GuideAction::Ask).state, GuideState::Done);
    let key = a.trial_key().unwrap();
    let lights = call(&mut a, |reply| Request::GuideLights { key, reply }).unwrap();
    let light = lights.into_iter().next().unwrap();
    assert_eq!(step(&mut a, GuideAction::OldLight { light }).state, GuideState::Done);
    (a, sim)
}

const ALL: [&str; 3] = ["shinetek-ak820max", "shinetek-ak108v2", "shinetek-ak820"];

/// The card says so: nothing goes to the keyboard before its owner starts
/// the guide, whatever the app is busy with.
#[test]
fn until_the_guide_nothing_is_sent_at_all() {
    for name in ALL {
        let dir = TempDir::new("guided-silent");
        let (mut a, sim) = actor(name, &dir);
        a.handle(Request::Refresh);
        a.mirror = Some(MirrorExpect::default());
        a.handle(lit(LightLayer::Music));
        a.handle(lit(LightLayer::Reminders));
        for _ in 0..5 {
            a.send_live();
            a.send_mirror();
            look(&mut a);
        }
        plug(&mut a, false);
        plug(&mut a, true);
        assert!(save(&mut a, 201).unwrap_err().starts_with("not tried on this keyboard yet"));
        // Showing a step opens nothing by itself either.
        for &step in UnlockStep::ALL {
            show_step(&mut a, Some(step));
            a.send_live();
            look(&mut a);
            assert!(save(&mut a, 201).is_err());
        }
        assert!(sim.state().packets.is_empty(), "{name}");
        let k = info(&a);
        assert!(k.trial.is_some_and(|t| t.open.is_empty()) && k.battery.is_none(), "{name}");
        // On a real one nothing would go even then.
        assert!(!a.facts().unwrap().writable);
    }
}

#[test]
fn the_guide_goes_through_its_steps_in_order() {
    let dir = TempDir::new("guided-steps");
    let (mut a, sim) = actor("shinetek-ak820max", &dir);
    // First it has to say what it is.
    for action in [GuideAction::Listen, GuideAction::LightSteady, GuideAction::KeyChange] {
        assert_eq!(step(&mut a, action).state, GuideState::NotNow);
    }
    assert!(sim.state().packets.is_empty());
    let asked = step(&mut a, GuideAction::Ask);
    assert_eq!((asked.state, asked.firmware.as_deref()), (GuideState::Done, Some("0.37")));
    assert_eq!((asked.battery, asked.tells_light, asked.light), (Some(100), Some(true), None));
    // Then the light it has: nothing changes before it is known.
    assert_eq!(step(&mut a, GuideAction::LightDimmer).state, GuideState::NotNow);
    assert_eq!(step(&mut a, GuideAction::Listen).light, None, "nobody changed it in that time");
    let old = Light { effect: 9, brightness: 4, speed: 2, reversed: false, color: 6 };
    let (tx, rx) = mpsc::channel();
    let key = a.trial_key().unwrap();
    a.handle(Request::GuideStep { key, action: GuideAction::Listen, reply: tx });
    a.run_guide();
    assert!(rx.try_recv().is_err(), "it listens on");
    sim.state().press_light_keys(old);
    a.run_guide();
    let heard = rx.try_recv().unwrap().unwrap().light.expect("heard");
    assert!(heard.exact && heard.effect.mode == 209 && heard.effect.brightness == 4);
    assert!(sim.state().packets.iter().all(|p| p[5] == cmd::STATUS));

    // The step has to show on the page, too.
    show_step(&mut a, Some(UnlockStep::Live));
    let key = a.trial_key().unwrap();
    let out_of_step = call(&mut a, |reply| Request::GuideStep { key, action: GuideAction::LightSteady, reply });
    assert_eq!(out_of_step.unwrap().state, GuideState::NotNow);

    let light = step(&mut a, GuideAction::LightDimmer).light.unwrap();
    assert_eq!((light.change, sim.state().light.brightness), (LightChange::Dimmer, 3));
    step(&mut a, GuideAction::LightSteady);
    assert_eq!(sim.state().light.effect, 7);
    // While the step shows, the app doesn't put it back by itself.
    look(&mut a);
    assert_eq!(sim.state().light.effect, 7);
    step(&mut a, GuideAction::LightBack);
    assert_eq!(sim.state().light, old);
    assert_eq!(step(&mut a, GuideAction::LiveShow).state, GuideState::Done);
    assert_eq!(sim.state().frames, 1);
    assert_eq!(sim.state().light, old);
    step(&mut a, GuideAction::PaintEsc);
    assert!(sim.state().painted);
    step(&mut a, GuideAction::LightBack);
    step(&mut a, GuideAction::KeyChange);
    assert_eq!(sim.state().keys.get(&0x4E), Some(&0x48));
    // Left in the middle: the key goes back.
    assert_eq!(stop(&mut a).state, GuideState::Done);
    assert!(sim.state().keys.is_empty());
    assert_eq!(sim.state().light, old);
}

/// A guide that was closed without a word: as soon as no step shows, what it
/// changed is put back.
#[test]
fn a_guide_that_is_gone_leaves_nothing_behind() {
    for name in ["shinetek-ak820max", "shinetek-ak108v2"] {
        let dir = TempDir::new("guided-gone");
        let (mut a, sim) = guided(name, &dir);
        let old = Light::FACTORY;
        step(&mut a, GuideAction::LightSteady);
        step(&mut a, GuideAction::KeyChange);
        assert_ne!(sim.state().light, old);
        assert!(!sim.state().keys.is_empty());
        show_step(&mut a, None);
        look(&mut a);
        assert_eq!(sim.state().light, old, "{name}");
        assert!(sim.state().keys.is_empty(), "{name}");
        // The same when the app goes down, or the cable comes out.
        for cable in [false, true] {
            step(&mut a, GuideAction::Ask);
            step(&mut a, GuideAction::LightSteady);
            step(&mut a, GuideAction::KeyChange);
            if cable {
                plug(&mut a, false);
                plug(&mut a, true);
            } else {
                a = started_again(a, &dir);
            }
            assert_eq!(sim.state().light, old, "{name}");
            assert!(sim.state().keys.is_empty(), "{name}");
            let sent = sim.state().packets.len();
            look(&mut a);
            assert_eq!(sim.state().packets.len(), sent, "{name}: and no more than that");
        }
    }
}

#[test]
fn anything_unexpected_stops_everything_until_the_cable_was_out() {
    let dir = TempDir::new("guided-stop");
    let (mut a, sim) = guided("shinetek-ak820max", &dir);
    worked(&mut a, &[UnlockStep::Effect, UnlockStep::Live]);
    save(&mut a, 201).unwrap();
    sim.state().faults.silent = true;
    let answer = step(&mut a, GuideAction::LightSteady);
    assert_eq!((answer.state, answer.why), (GuideState::Stopped, Some(StopReason::NoAnswer)));
    assert_eq!(answer.locked, Some(crate::guide::GuideLock::UntilReplug));
    sim.state().faults.silent = false;
    let sent = sim.state().packets.len();
    // It answers again: still nothing goes, from the pages neither.
    for action in [GuideAction::Ask, GuideAction::LightBack, GuideAction::KeyChange] {
        assert_eq!(step(&mut a, action).why, Some(StopReason::NoAnswer));
    }
    assert_eq!(stop(&mut a).state, GuideState::Stopped);
    assert!(save(&mut a, 202).is_err());
    a.handle(lit(LightLayer::Music));
    assert!(!a.streaming());
    show_step(&mut a, None);
    look(&mut a);
    assert_eq!(sim.state().packets.len(), sent);
    plug(&mut a, false);
    plug(&mut a, true);
    assert_eq!(step(&mut a, GuideAction::LightSteady).state, GuideState::NotNow, "asked first, again");
    assert_eq!(step(&mut a, GuideAction::Ask).state, GuideState::Done);
    assert_eq!(step(&mut a, GuideAction::LightSteady).state, GuideState::Done);
}

#[test]
fn another_keyboards_answer_is_shown_as_it_came() {
    let dir = TempDir::new("guided-stranger");
    let (mut a, sim) = actor("shinetek-ak108v2", &dir);
    sim.state().faults.ids = Some((0x1A2C, 0xA128));
    let answer = step(&mut a, GuideAction::Ask);
    assert_eq!(answer.why, Some(StopReason::WrongAnswer));
    assert!(answer.reports.is_some_and(|r| r.iter().any(|r| r.starts_with("AA55CC330E") && r.contains("1A2CA128"))));
    plug(&mut a, false);
    let key = "ajazz-ak108-v2@0.29".to_string();
    let gone = call(&mut a, |reply| Request::GuideStep { key, action: GuideAction::Ask, reply }).unwrap();
    assert_eq!((gone.state, gone.why), (GuideState::Stopped, Some(StopReason::Unplugged)));
}

/// What worked is open on the pages. Lights that stay open a live stream,
/// brief ones show on top of one and never open their own.
#[test]
fn what_worked_is_used_and_brief_lights_open_no_stream() {
    for name in ["shinetek-ak820max", "shinetek-ak108v2"] {
        let dir = TempDir::new("guided-open");
        let (mut a, sim) = guided(name, &dir);
        worked(&mut a, &[UnlockStep::Effect, UnlockStep::Live]);
        look(&mut a);
        assert!(info(&a).battery.is_some(), "asked now and then from here on");
        // A page's colour goes as it is, calibrated for no LED.
        save(&mut a, 203).unwrap();
        let old = Light { effect: 3, brightness: 3, speed: 3, reversed: false, color: 2 };
        assert_eq!(sim.state().light, old);
        a.handle(lit(LightLayer::Reminders));
        a.handle(lit(LightLayer::Agent));
        assert!(!a.streaming(), "{name}");
        a.handle(lit(LightLayer::Music));
        assert!(a.streaming());
        a.send_live();
        assert!(sim.state().live, "{name}");
        a.handle(Request::SetLayer(LightLayer::Music, None));
        assert!(!a.streaming());
        a.end_live();
        assert_eq!(sim.state().light, old);
        assert!(!sim.state().live, "{name}");
        // The app closes while a stream runs.
        a.handle(lit(LightLayer::Game));
        a.send_live();
        assert!(sim.state().live && a.shared.lock().unwrap().put_back_at_quit);
        call(&mut a, Request::PutBack).unwrap();
        assert!(!sim.state().live);
        // And goes down while one runs: the next start ends it.
        a.send_live();
        assert!(sim.state().live);
        let a = started_again(a, &dir);
        assert!(!sim.state().live && a.command.is_some());
        assert_eq!(sim.state().light, old);
    }
}

#[test]
fn the_ak820_has_effects_and_nothing_live() {
    let dir = TempDir::new("guided-ak820");
    let (mut a, sim) = guided("shinetek-ak820", &dir);
    let k = info(&a);
    assert!(k.one_color && !k.facts.live_lights && k.battery.is_none());
    let off = |id: FeatureId| k.feature_states.iter().find(|s| s.id == id).and_then(|s| s.reason);
    for id in [FeatureId::Music, FeatureId::Gauges, FeatureId::LightingPerKey, FeatureId::Keymap] {
        assert_eq!(off(id), Some(Reason::Unsupported), "{id:?}");
    }
    assert_eq!(off(FeatureId::LightingEffect), Some(Reason::Untested));
    step(&mut a, GuideAction::LightSteady);
    step(&mut a, GuideAction::LightDimmer);
    assert_eq!(sim.state().frames, 0);
    let now = sim.state().light;
    assert_eq!((now.effect, now.brightness), (1, 4));
    step(&mut a, GuideAction::LightBack);
    for action in [GuideAction::LiveShow, GuideAction::PaintEsc, GuideAction::KeyChange] {
        let sent = sim.state().packets.len();
        show_step(&mut a, action.step());
        let key = a.trial_key().unwrap();
        let (tx, rx) = mpsc::channel();
        a.handle(Request::GuideStep { key, action, reply: tx });
        a.run_guide();
        assert!(!matches!(rx.try_recv(), Ok(Ok(GuideAnswer { state: GuideState::Done, .. }))));
        assert_eq!(sim.state().packets.len(), sent);
    }
    // One step, and the keyboard is used.
    worked(&mut a, &[UnlockStep::Effect]);
    save(&mut a, 224).unwrap();
    assert_eq!(sim.state().light.effect, 4);
    assert!(save(&mut a, 204).is_err(), "the other boards' number");
}

#[test]
fn keys_are_recorded_as_they_go_and_forgotten_after_a_reset() {
    let dir = TempDir::new("guided-keys");
    let (mut a, sim) = guided("shinetek-ak820max", &dir);
    worked(&mut a, &[UnlockStep::Keymap]);
    let model = a.usb.as_ref().unwrap().model;
    let led = |id: &str| model.geometry.as_ref().unwrap().keys.iter().find(|k| k.id == id).unwrap().led;
    let keys =
        |ids: &[&str]| -> Vec<(u8, KeyAction)> { ids.iter().map(|id| (led(id), KeyAction::key(0x48))).collect() };
    let put = |a: &mut Actor, entries| {
        call(a, |reply| Request::ApplyKeymap {
            layer: Layer::Base,
            entries,
            base: None,
            check_keys: false,
            by: FeatureId::Keymap,
            reply,
        })
    };
    let stored = |a: &Actor| a.keymaps.models.get("ajazz-ak820-max.st").map(|k| k.base.entries.len());
    assert_eq!(put(&mut a, keys(&["a", "b"])).unwrap().base.entries.len(), 2);
    assert_eq!(sim.state().keys.len(), 2);
    // The second of two fails: the record has the first.
    let next = sim.state().packets.len() + 2;
    sim.state().faults.fail_write = Some(next);
    assert!(put(&mut a, keys(&["a", "b", "c", "d"])).is_err());
    let went = sim.state().keys.len();
    assert!(went < 4);
    assert_eq!(stored(&a), Some(went), "the record has those that went");
    sim.state().faults.fail_write = None;
    put(&mut a, keys(&["a", "b", "c", "d"])).unwrap();
    assert_eq!((stored(&a), sim.state().keys.len()), (Some(4), 4));
    assert!(put(&mut a, vec![(led("a"), KeyAction::Disabled)]).is_err());
    // Its owner resets it with the keys: the record would be wrong.
    sim.state().press_reset_keys();
    assert!(put(&mut a, keys(&["a"])).is_err());
    assert_eq!(stored(&a), None);
    assert_eq!(settings::load_keymaps(&dir.0).models.len(), 0);
    put(&mut a, keys(&["a"])).unwrap();
    assert_eq!((stored(&a), sim.state().keys.len()), (Some(1), 1));
}
