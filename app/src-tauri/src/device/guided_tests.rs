//! The device actor with the simulated keyboards of a family that is tried
//! through the guide's own steps (guide.rs): what goes to them, and when.

use super::*;
use crate::aa::tests::TempDir;
use crate::guide::{GuideState, LightChange, Unread};
use crate::sim::{Kind, SimBoard, SimRadio};
use crate::trial::StepAnswer;
use kb_core::shinetek::sim::Sim;
use kb_core::shinetek::Light;
use kb_protocol::shinetek::cmd;
use std::sync::atomic::Ordering;

mod spark;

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

/// Two turns of the run loop, but for the requests. What the driver has to do
/// at once is done then: the loop would turn without rest otherwise, and never
/// do it.
fn look(a: &mut Actor) {
    for _ in 0..2 {
        a.next_enumerate = Instant::now();
        a.pass();
    }
    assert!(a.driver_due().is_none_or(|due| due > Instant::now()), "still due after its turn");
}

/// A minute in which nobody does anything.
fn idle(a: &mut Actor, sim: &Sim) {
    for _ in 0..12 {
        sim.wait(Duration::from_secs(5));
        std::thread::sleep(HEAR_EVERY);
        look(a);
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

/// The answers. They are about this firmware too: saving asks nothing more.
fn worked(a: &mut Actor, steps: &[UnlockStep]) {
    let key = a.trial_key().unwrap();
    for &step in steps {
        show_step(a, Some(step));
        a.step_done(step);
        a.trial_answer(&key, step, StepAnswer::Worked).unwrap();
    }
    show_step(a, None);
}

/// The light `mode` as the page sends it.
fn effect(mode: u8) -> EffectSettings {
    EffectSettings { mode, color: [0, 0, 255], rainbow: false, brightness: 3, speed: 3, direction: 0 }
}

fn save(a: &mut Actor, mode: u8) -> Result<(), String> {
    call(a, |reply| Request::ApplyEffect(effect(mode), None, FeatureId::LightingEffect, reply))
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
        // Nothing else would keep a real one from being written to.
        assert!(a.facts().unwrap().writable);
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
    assert_eq!(asked.unread, Some(vec![Unread::Colors, Unread::Keys]));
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
    // Nothing was changed yet, so nothing goes back over the owner's key.
    let sent = sim.state().packets.len();
    assert_eq!(step(&mut a, GuideAction::KeyBack).state, GuideState::NotNow);
    assert_eq!(sim.state().sent(cmd::KEY), 0);
    assert!(sim.state().packets[sent..].iter().all(|p| p[5] == cmd::STATUS));
    step(&mut a, GuideAction::KeyChange);
    // Its owner doesn't see it go back: the same button once more.
    for _ in 0..2 {
        assert_eq!(step(&mut a, GuideAction::KeyBack).state, GuideState::Done);
    }
    assert_eq!(sim.state().sent(cmd::KEY), 3);
    step(&mut a, GuideAction::KeyChange);
    assert_eq!(sim.state().keys.get(&0x4E), Some(&0x48));
    // Left in the middle: the key goes back.
    assert_eq!(stop(&mut a).state, GuideState::Done);
    assert!(sim.state().keys.is_empty());
    assert_eq!(sim.state().light, old);
}

/// "Worked" opens the way of writing, so it is taken only once the step did
/// something its owner could look at: putting it back is not that.
#[test]
fn worked_needs_something_to_look_at() {
    use UnlockStep::{Effect, Keymap, Live, PerKey};
    let dir = TempDir::new("guided-worked");
    let (mut a, _) = guided("shinetek-ak820max", &dir);
    let key = a.trial_key().unwrap();
    for (shown, back, action) in [
        (Effect, Some(GuideAction::LightBack), GuideAction::LightDimmer),
        (Live, None, GuideAction::LiveShow),
        // The light from before takes the painted key with it.
        (PerKey, Some(GuideAction::LightBack), GuideAction::PaintEsc),
        (Keymap, Some(GuideAction::KeyBack), GuideAction::KeyChange),
    ] {
        show_step(&mut a, Some(shown));
        if let Some(back) = back.clone() {
            step(&mut a, back);
        }
        assert!(a.trial_answer(&key, shown, StepAnswer::Worked).is_err(), "{shown:?}");
        assert!(a.step_locked(shown), "{shown:?}");
        step(&mut a, action);
        if let Some(back) = back {
            step(&mut a, back);
        }
        a.trial_answer(&key, shown, StepAnswer::Worked).unwrap();
        assert!(!a.step_locked(shown), "{shown:?}");
    }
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
    assert_eq!(save(&mut a, 202).unwrap_err(), WriteBlock::GuideStopped.to_string());
    // Nor when the app closes now.
    call(&mut a, Request::PutBack).unwrap();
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
        for brief in [LightLayer::Reminders, LightLayer::Agent, LightLayer::Profile] {
            a.handle(lit(brief));
        }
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

/// What is told of who lights the keys: a program's profile opens no stream,
/// so it isn't on them by itself, and below the gauges neither.
#[test]
fn a_programs_light_is_told_only_where_it_shows() {
    use crate::on_keys::HiddenBy;
    let dir = TempDir::new("guided-on-keys");
    let (mut a, sim) = guided("shinetek-ak820max", &dir);
    worked(&mut a, &[UnlockStep::Effect, UnlockStep::Live]);
    look(&mut a);
    save(&mut a, 203).unwrap();
    let told = |a: &mut Actor| {
        a.tell_on_keys();
        let s = a.shared.lock().unwrap().on_keys.clone();
        let hidden = s.lights.iter().find(|l| l.light == LightLayer::Profile).unwrap().hidden;
        (hidden, s.recent.iter().any(|r| r.light == LightLayer::Profile))
    };
    a.handle(lit(LightLayer::Profile));
    assert_eq!(told(&mut a), (Some(HiddenBy::Alone), false));
    assert!(!a.streaming(), "so the loop sends nothing");
    a.handle(lit(LightLayer::Gauges));
    assert_eq!(told(&mut a), (Some(HiddenBy::Light { light: LightLayer::Gauges }), false));
    // Brought forward, it does show.
    let mut order = LightLayer::DEFAULT_ORDER;
    order.rotate_right(1);
    a.board.set_order(LightOrder::of(&order));
    assert_eq!(told(&mut a), (None, true));
    assert!(a.streaming());
    a.send_live();
    assert!(sim.state().live);
}

/// The Lighting page has the keyboard's list before the channel is open, and
/// follows a light chosen on the keyboard.
#[test]
fn the_page_gets_the_keyboards_own_effects() {
    for (name, effects, tells) in
        [("shinetek-ak820max", 16, true), ("shinetek-ak108v2", 20, false), ("shinetek-ak820", 19, false)]
    {
        let dir = TempDir::new("guided-own-effects");
        assert!(info(&actor(name, &dir).0).own_effects.is_some(), "{name}");
        let (mut a, sim) = guided(name, &dir);
        let k = info(&a);
        let own = k.own_effects.unwrap();
        assert_eq!((own.len(), k.tells_light), (effects, tells), "{name}");
        assert_eq!(k.effects, own.iter().map(|e| e.mode).collect::<Vec<_>>());
        assert_eq!((k.own_colors.is_none(), k.facts.confirms_saves), (k.one_color, false));
        if tells {
            let theirs = Light { effect: 8, brightness: 1, speed: 5, reversed: false, color: 0 };
            later(&mut a);
            sim.state().press_light_keys(theirs);
            a.hear();
            a.enumerate();
            let now = info(&a).effect_now.expect("it said so");
            assert_eq!((now.mode, now.color.as_str(), now.brightness), (208, "#ff0000", 1));
        } else {
            assert_eq!(k.effect_now, None, "{name}");
        }
    }
}

#[test]
fn the_ak820_has_effects_and_its_keys_and_nothing_live() {
    let dir = TempDir::new("guided-ak820");
    let (mut a, sim) = guided("shinetek-ak820", &dir);
    let k = info(&a);
    assert!(k.one_color && !k.facts.live_lights && k.battery.is_none());
    let off = |id: FeatureId| k.feature_states.iter().find(|s| s.id == id).and_then(|s| s.reason);
    for id in [FeatureId::Music, FeatureId::Gauges, FeatureId::LightingPerKey, FeatureId::Macros] {
        assert_eq!(off(id), Some(Reason::Unsupported), "{id:?}");
    }
    for id in [FeatureId::LightingEffect, FeatureId::Keymap] {
        assert_eq!(off(id), Some(Reason::Untested), "{id:?}");
    }
    step(&mut a, GuideAction::LightSteady);
    step(&mut a, GuideAction::LightDimmer);
    assert_eq!(sim.state().frames, 0);
    let now = sim.state().light;
    // The first of its lights is the steady one: the guide shows another.
    assert_eq!((now.effect, now.brightness), (3, 4));
    step(&mut a, GuideAction::LightBack);
    for action in [GuideAction::LiveShow, GuideAction::PaintEsc] {
        let sent = sim.state().packets.len();
        show_step(&mut a, action.step());
        let key = a.trial_key().unwrap();
        let (tx, rx) = mpsc::channel();
        a.handle(Request::GuideStep { key, action, reply: tx });
        a.run_guide();
        assert!(!matches!(rx.try_recv(), Ok(Ok(GuideAnswer { state: GuideState::Done, .. }))));
        assert_eq!(sim.state().packets.len(), sent);
    }
    // Its keys go all together, and are all their own after the step.
    sim.state().keys.insert(0x29, 0x39);
    step(&mut a, GuideAction::KeyChange);
    assert_eq!(sim.state().keys, std::collections::BTreeMap::from([(0x4E, 0x48)]));
    // Left in the middle.
    assert_eq!(stop(&mut a).state, GuideState::Done);
    assert!(sim.state().keys.is_empty());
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

/// The AK820's list of changed keys gets stuck in the middle of a save: the
/// record keeps what was there, and the keyboard gets that back by itself once
/// its cable was out.
#[test]
fn a_list_of_keys_that_got_stuck_goes_again_after_the_cable() {
    let dir = TempDir::new("guided-list");
    let (mut a, sim) = guided("shinetek-ak820", &dir);
    worked(&mut a, &[UnlockStep::Keymap]);
    let model = a.usb.as_ref().unwrap().model;
    let led = |id: &str| model.geometry.as_ref().unwrap().keys.iter().find(|k| k.id == id).unwrap().led;
    let put = |a: &mut Actor, ids: &[&str]| {
        let entries = ids.iter().map(|id| (led(id), KeyAction::key(0x48))).collect();
        call(a, |reply| Request::ApplyKeymap {
            layer: Layer::Base,
            entries,
            base: None,
            check_keys: false,
            by: FeatureId::Keymap,
            reply,
        })
    };
    put(&mut a, &["a"]).unwrap();
    let tried = sim.state().tried;
    sim.state().faults.stuck = (tried + 7..tried + 100).collect();
    let e = put(&mut a, &["a", "b"]).unwrap_err();
    assert!(kb_transport::stalled(&e), "{e}");
    a.enumerate();
    assert!(info(&a).stalled, "the pages say so");
    let stored = |a: &Actor| a.keymaps.models.get("ajazz-ak820.st1").map(|k| k.base.entries.len());
    assert_eq!(stored(&a), Some(1));
    sim.state().faults.stuck.clear();
    call(&mut a, |r| Request::SimRadio(SimRadio { cable: false, bluetooth: None }, r)).unwrap();
    look(&mut a);
    call(&mut a, |r| Request::SimRadio(SimRadio { cable: true, bluetooth: None }, r)).unwrap();
    look(&mut a);
    look(&mut a);
    assert_eq!(sim.state().keys, std::collections::BTreeMap::from([(0x04, 0x48)]));
    assert!(!info(&a).stalled);

    // It gets stuck again when it is put back: that is tried once, and then
    // not before the cable was out.
    worked(&mut a, &[UnlockStep::Effect]);
    let tried = sim.state().tried;
    sim.state().faults.stuck = (tried + 7..tried + 400).collect();
    put(&mut a, &["a", "b"]).unwrap_err();
    let soon = |a: &mut Actor| {
        if let Some(f) = a.channel_failed.as_mut() {
            f.until = Instant::now();
        }
        look(a);
    };
    let before = sim.state().tried;
    soon(&mut a);
    let after = sim.state().tried;
    assert!(after > before && a.wants_replug.is_some());
    sim.state().faults.stuck.clear();
    for _ in 0..3 {
        soon(&mut a);
        assert_eq!(save(&mut a, 224).unwrap_err(), put(&mut a, &["b"]).unwrap_err());
    }
    assert_eq!(sim.state().tried, after);
    call(&mut a, |r| Request::SimRadio(SimRadio { cable: false, bluetooth: None }, r)).unwrap();
    look(&mut a);
    call(&mut a, |r| Request::SimRadio(SimRadio { cable: true, bluetooth: None }, r)).unwrap();
    look(&mut a);
    look(&mut a);
    assert!(a.wants_replug.is_none());
    assert_eq!(sim.state().keys, std::collections::BTreeMap::from([(0x04, 0x48)]));
}

type Block = (&'static str, fn(&mut Actor));

/// What keeps every other write back.
const BLOCKS: [Block; 4] = [
    ("paused", |_| crate::remote::PAUSED.set(Some(FeatureId::LightingEffect))),
    ("two keyboards", |a| a.wired = 2),
    ("another program", |a| a.programs = || Some(Conflict::AjazzDriver)),
    ("the page's music lights", |a| a.programs = || Some(Conflict::AjazzMusic)),
];

/// The way is free again. What waited for that looks again by itself
/// ([`later`]).
fn unblock(a: &mut Actor) {
    crate::remote::PAUSED.set(None);
    a.wired = 1;
    a.programs = || None;
}

/// The run loop goes on until what had to wait has been looked at again.
fn later(a: &mut Actor) {
    let wired = a.wired;
    std::thread::sleep(PUT_BACK_RETRY + Duration::from_millis(20));
    assert!(a.driver_due().is_none_or(|due| due <= Instant::now()));
    look(a);
    a.wired = wired;
}

/// Putting back by itself is a write like every other one: it waits for the
/// same things, and the note stays until it went.
#[test]
fn what_is_put_back_waits_for_what_a_save_waits_for() {
    for (name, block) in BLOCKS {
        let dir = TempDir::new("guided-blocked");
        let (mut a, sim) = guided("shinetek-ak820max", &dir);
        let old = Light::FACTORY;
        step(&mut a, GuideAction::LightSteady);
        step(&mut a, GuideAction::KeyChange);
        block(&mut a);
        let sent = sim.state().packets.len();
        // The guide ends, the app closes, and by itself.
        let key = a.trial_key().unwrap();
        assert!(call(&mut a, |reply| Request::GuideStop { key, reply }).is_err(), "{name}");
        call(&mut a, Request::PutBack).unwrap_err();
        show_step(&mut a, None);
        assert!(a.driver_due().is_some(), "{name}");
        a.run_driver_due();
        assert!(a.driver_due().is_some_and(|due| due > Instant::now()), "{name}: later");
        assert_eq!(sim.state().packets.len(), sent, "{name}");
        assert_ne!(sim.state().light, old);
        // The pages know what is on its way.
        a.enumerate();
        assert_eq!(info(&a).put_back_waits, Some(vec![UnlockStep::Effect, UnlockStep::Keymap]), "{name}");
        unblock(&mut a);
        later(&mut a);
        assert_eq!(info(&a).put_back_waits, None, "{name}");
        assert_eq!(sim.state().light, old, "{name}");
        assert!(sim.state().keys.is_empty() && a.driver_due().is_none(), "{name}");
    }
}

/// A live stream costs a write where it ends, so it starts only where one
/// may go. One that runs always ends with the light from before; painted
/// keys follow when they may.
#[test]
fn a_stream_starts_and_ends_around_what_keeps_writes_back() {
    for (name, block) in BLOCKS {
        let dir = TempDir::new("guided-stream");
        let (mut a, sim) = guided("shinetek-ak108v2", &dir);
        worked(&mut a, &[UnlockStep::Effect, UnlockStep::Live, UnlockStep::PerKey]);
        save(&mut a, 203).unwrap();
        let old = sim.state().light;
        let colors = vec![(15, [200, 0, 0])];
        let by = FeatureId::LightingPerKey;
        call(&mut a, |reply| Request::ApplyPerKey { colors, brightness: 5, by, reply }).unwrap();
        let painted = sim.state().paint;
        a.handle(lit(LightLayer::Music));
        block(&mut a);
        let sent = sim.state().packets.len();
        for _ in 0..3 {
            a.send_live();
        }
        assert_eq!(sim.state().packets.len(), sent, "{name}: it doesn't start");
        unblock(&mut a);
        later(&mut a);
        a.send_live();
        assert!(sim.state().live, "{name}");
        block(&mut a);
        a.end_live();
        assert!(!sim.state().live, "{name}: it ends");
        assert!(!sim.state().painted);
        assert_eq!(sim.state().light, old, "{name}");
        a.run_driver_due();
        assert!(!sim.state().painted, "{name}: not yet");
        // The painted keys come back once no light wants the stream again.
        a.handle(Request::SetLayer(LightLayer::Music, None));
        a.handle(Request::TurnedOff(FeatureId::Music));
        unblock(&mut a);
        later(&mut a);
        assert!(sim.state().painted, "{name}");
        assert_eq!(sim.state().paint, painted, "{name}");
    }
}

/// While a step is open, nobody else's save goes in between, also not where
/// that way of writing worked before.
#[test]
fn a_step_has_the_keyboard_to_itself() {
    let dir = TempDir::new("guided-alone");
    let (mut a, sim) = guided("shinetek-ak820max", &dir);
    worked(&mut a, &[UnlockStep::Effect, UnlockStep::Live, UnlockStep::Keymap]);
    step(&mut a, GuideAction::PaintEsc);
    let sent = sim.state().packets.len();
    a.handle(lit(LightLayer::Music));
    a.send_live();
    assert_eq!(save(&mut a, 203).unwrap_err(), WriteBlock::Guide.to_string());
    let by_a_profile = call(&mut a, |reply| Request::ApplyKeymap {
        layer: Layer::Base,
        entries: vec![(15, KeyAction::key(0x48))],
        base: None,
        check_keys: false,
        by: FeatureId::Profiles,
        reply,
    });
    assert_eq!(by_a_profile.unwrap_err(), WriteBlock::Guide.to_string());
    assert_eq!(sim.state().packets.len(), sent);
    show_step(&mut a, None);
    save(&mut a, 203).unwrap();
}

/// The cable goes in the middle of each step: the next connection makes it
/// good before anything else, and only once.
#[test]
fn a_cable_pulled_in_a_step_is_made_good_when_it_is_back() {
    for name in ["shinetek-ak820max", "shinetek-ak108v2"] {
        for action in [
            GuideAction::LightSteady,
            GuideAction::LiveShow,
            GuideAction::PaintEsc,
            GuideAction::KeyChange,
            GuideAction::MacroPut,
        ] {
            let mut cuts = 0;
            for packet in 1.. {
                let dir = TempDir::new("guided-cut");
                let (mut a, sim) = guided(name, &dir);
                let next = sim.state().packets.len() + packet;
                sim.state().faults.fail_write = Some(next);
                let answer = step(&mut a, action.clone());
                let cut = answer.state == GuideState::Stopped;
                plug(&mut a, false);
                sim.state().faults.fail_write = None;
                plug(&mut a, true);
                let s = sim.state().clone();
                let at = format!("{name}, {action:?}, packet {packet}");
                assert!(s.light == Light::FACTORY && !s.live && !s.painted, "{at}");
                assert!(s.keys.is_empty() && s.macros.is_empty(), "{at}");
                look(&mut a);
                assert_eq!(sim.state().packets.len(), s.packets.len(), "{at}: once");
                if !cut {
                    break;
                }
                cuts += 1;
            }
            // More than the question before it.
            assert!(cuts > 1, "{name}, {action:?}: {cuts}");
        }
    }
}

/// A page's save in each way there is, and a profile's, which writes the same
/// ways: all of them are refused.
fn pages_are_refused(a: &mut Actor, at: &str) {
    assert!(save(a, 201).is_err(), "{at}");
    for by in [FeatureId::LightingPerKey, FeatureId::Profiles] {
        let colors = vec![(15, [0, 200, 0])];
        let r = call(a, |reply| Request::ApplyPerKey { colors, brightness: 5, by, reply });
        assert!(r.is_err(), "{at}: colours, {by:?}");
        let r = call(a, |reply| Request::ApplyEffect(effect(201), None, by, reply));
        assert!(r.is_err(), "{at}: effect, {by:?}");
        let entries = vec![(15, KeyAction::key(0x48))];
        let r = call(a, |reply| Request::ApplyKeymap {
            layer: Layer::Base,
            entries,
            base: None,
            check_keys: true,
            by,
            reply,
        });
        assert!(r.is_err(), "{at}: keys, {by:?}");
        let r = call(a, |reply| Request::ApplyMacros { slots: Vec::new(), base: None, check_keys: true, by, reply });
        assert!(r.is_err(), "{at}: macros, {by:?}");
    }
}

/// A real keyboard is as well kept as the simulated one: it is sent nothing
/// before its owner starts the guide, and then only what they start.
#[test]
fn a_real_keyboard_waits_for_its_owner() {
    for name in ALL {
        let dir = TempDir::new("guided-real");
        let mut board = SimBoard::new(name, "").unwrap();
        board.real = true;
        let Some(Kind::Shinetek(sim)) = board.kind() else { panic!("{name} is not one of them") };
        let sim = sim.clone();
        let mut a = actor_with(board, &dir);
        plug(&mut a, false);
        plug(&mut a, true);
        assert!(a.facts().unwrap().writable && info(&a).facts.writable, "{name}");
        a.handle(Request::Refresh);
        a.mirror = Some(MirrorExpect::default());
        a.handle(lit(LightLayer::Music));
        for &way in UnlockStep::ALL {
            show_step(&mut a, Some(way));
            a.send_live();
            a.send_mirror();
            look(&mut a);
            pages_are_refused(&mut a, &format!("{name}, {way:?}"));
        }
        show_step(&mut a, None);
        pages_are_refused(&mut a, name);
        call(&mut a, Request::PutBack).unwrap();
        assert!(sim.state().packets.is_empty(), "{name}");

        let old = sim.state().light;
        assert_eq!(step(&mut a, GuideAction::Ask).state, GuideState::Done, "{name}");
        let key = a.trial_key().unwrap();
        let lights = call(&mut a, |reply| Request::GuideLights { key, reply }).unwrap();
        let light = lights.into_iter().next().unwrap();
        assert_eq!(sim.state().light, old, "{name}: asked, and nothing changed");
        assert_eq!(step(&mut a, GuideAction::OldLight { light }).state, GuideState::Done, "{name}");
        assert_eq!(step(&mut a, GuideAction::LightSteady).state, GuideState::Done, "{name}");
        assert_ne!(sim.state().light, old, "{name}");
        assert_eq!(step(&mut a, GuideAction::LightBack).state, GuideState::Done, "{name}");
    }
}

/// Another program runs for hours. The owner chooses a light on the keyboard
/// meanwhile: where the keyboard tells, that one stays; where it doesn't, the
/// old one comes back, as the page says.
#[test]
fn a_light_chosen_while_the_old_one_waits() {
    for (name, tells) in [("shinetek-ak820max", true), ("shinetek-ak108v2", false)] {
        let dir = TempDir::new("guided-meanwhile");
        let (mut a, sim) = guided(name, &dir);
        step(&mut a, GuideAction::LightSteady);
        step(&mut a, GuideAction::KeyChange);
        a.programs = || Some(Conflict::AjazzDriver);
        show_step(&mut a, None);
        later(&mut a);
        let theirs = Light { effect: 9, ..Light::FACTORY };
        sim.state().press_light_keys(theirs);
        later(&mut a);
        a.enumerate();
        let waits = if tells { vec![UnlockStep::Keymap] } else { vec![UnlockStep::Effect, UnlockStep::Keymap] };
        assert_eq!(info(&a).put_back_waits, Some(waits), "{name}");
        a.programs = || None;
        later(&mut a);
        assert_eq!(sim.state().light, if tells { theirs } else { Light::FACTORY }, "{name}");
        assert!(sim.state().keys.is_empty() && a.driver_due().is_none(), "{name}");
    }
}

/// A light the app sent a while ago, the guide's blue or one saved since, is a
/// choice like any other when its owner picks it on the keyboard: it is no
/// echo any more, though nothing else was asked of the keyboard meanwhile.
#[test]
fn a_light_sent_before_can_be_chosen_later() {
    let dir = TempDir::new("guided-long-ago");
    let (mut a, sim) = guided("shinetek-ak820max", &dir);
    step(&mut a, GuideAction::LightSteady);
    let blue = sim.state().light;
    step(&mut a, GuideAction::LightBack);
    stop(&mut a);
    worked(&mut a, &[UnlockStep::Effect, UnlockStep::Live]);
    save(&mut a, 203).unwrap();
    let saved = sim.state().light;
    save(&mut a, 204).unwrap();
    look(&mut a);
    for theirs in [blue, saved] {
        let sent = sim.state().packets.len();
        idle(&mut a, &sim);
        assert_eq!(sim.state().packets.len(), sent, "hearing sends nothing");
        sim.state().press_light_keys(theirs);
        // Nothing is heard until the music starts: its first frame waits for
        // that.
        a.handle(lit(LightLayer::Music));
        for _ in 0..3 {
            a.send_live();
        }
        assert!(sim.state().live);
        a.handle(Request::SetLayer(LightLayer::Music, None));
        a.end_live();
        assert!(!sim.state().live);
        assert_eq!(sim.state().light, theirs);
    }
}

/// The guide waits for a light to be picked on the keyboard, and the app hears
/// it in between two of the guide's questions: the guide is told all the same.
#[test]
fn a_light_heard_in_between_is_told_to_the_guide() {
    let dir = TempDir::new("guided-in-between");
    let (mut a, sim) = guided("shinetek-ak820max", &dir);
    let theirs = Light { effect: 9, ..Light::FACTORY };
    sim.state().press_light_keys(theirs);
    std::thread::sleep(HEAR_EVERY);
    look(&mut a);
    let key = a.trial_key().unwrap();
    let listen = |a: &mut Actor| {
        let (tx, rx) = mpsc::channel();
        a.handle(Request::GuideStep { key: key.clone(), action: GuideAction::Listen, reply: tx });
        a.run_guide();
        a.guide.hurry();
        a.run_guide();
        rx.try_recv().expect("answered").unwrap()
    };
    let light = listen(&mut a).light.expect("told");
    assert_eq!(light.effect.mode, 209);
    assert!(listen(&mut a).light.is_none(), "once");
}

/// A pause holds back only what was changed that way.
#[test]
fn a_pause_of_something_else_holds_nothing_back() {
    for (paused, goes) in [(FeatureId::Macros, true), (FeatureId::Keymap, true), (FeatureId::LightingEffect, false)] {
        let dir = TempDir::new("guided-pause");
        let (mut a, sim) = guided("shinetek-ak820max", &dir);
        step(&mut a, GuideAction::LightSteady);
        crate::remote::PAUSED.set(Some(paused));
        show_step(&mut a, None);
        look(&mut a);
        assert_eq!(sim.state().light == Light::FACTORY, goes, "{paused:?}");
        crate::remote::PAUSED.set(None);
    }
}

/// A stream whose first frame failed, or that ended by itself, doesn't count
/// as running: the live mode is opened again only where a write may go.
#[test]
fn a_stream_that_is_over_asks_again_before_the_next() {
    let dir = TempDir::new("guided-over");
    let (mut a, sim) = guided("shinetek-ak820max", &dir);
    worked(&mut a, &[UnlockStep::Effect, UnlockStep::Live]);
    save(&mut a, 203).unwrap();
    a.handle(lit(LightLayer::Music));
    a.send_live();
    assert!(sim.state().live);
    // The keyboard falls silent, and the stream ends with its light.
    sim.state().faults.silent = true;
    for _ in 0..200 {
        a.send_live();
    }
    sim.state().faults.silent = false;
    assert!(!sim.state().live && a.command.as_ref().is_some_and(|c| c.live));
    a.programs = || Some(Conflict::AjazzDriver);
    a.stream_asked = None;
    let Some(Driver::St(d)) = a.command.as_mut().map(|c| &mut c.driver) else { panic!("open") };
    d.rested();
    let sent = sim.state().packets.len();
    a.send_live();
    assert_eq!(sim.state().packets.len(), sent, "not next to another program");
    a.programs = || None;
    later(&mut a);
    a.send_live();
    assert!(sim.state().live);
}

/// Keys can be painted where no effect was tried: the light goes back on that
/// step too, as often as its owner asks, and not before anything changed.
#[test]
fn the_light_goes_back_on_the_painting_and_the_live_step() {
    let dir = TempDir::new("guided-paint-back");
    let (mut a, sim) = guided("shinetek-ak820max", &dir);
    show_step(&mut a, Some(UnlockStep::PerKey));
    assert!(a.step_locked(UnlockStep::Effect));
    let ask = |a: &mut Actor, action| {
        let key = a.trial_key().unwrap();
        call(a, |reply| Request::GuideStep { key, action, reply }).unwrap().state
    };
    assert_eq!(ask(&mut a, GuideAction::LightBack), GuideState::NotNow);
    assert_eq!(ask(&mut a, GuideAction::PaintEsc), GuideState::Done);
    assert!(sim.state().painted);
    for _ in 0..2 {
        assert_eq!(ask(&mut a, GuideAction::LightBack), GuideState::Done);
        assert!(!sim.state().painted);
        assert_eq!(sim.state().light, Light::FACTORY);
    }
    // After the live keys it went back by itself: once more, until the guide
    // is over.
    step(&mut a, GuideAction::LiveShow);
    for _ in 0..2 {
        let sent = sim.state().sent(cmd::EFFECT);
        assert_eq!(ask(&mut a, GuideAction::LightBack), GuideState::Done);
        assert!(sim.state().sent(cmd::EFFECT) > sent);
    }
    stop(&mut a);
    step(&mut a, GuideAction::Ask);
    show_step(&mut a, Some(UnlockStep::Live));
    assert_eq!(ask(&mut a, GuideAction::LightBack), GuideState::NotNow);
    // On the key step there is no light to put back.
    show_step(&mut a, Some(UnlockStep::Keymap));
    assert_eq!(ask(&mut a, GuideAction::LightBack), GuideState::NotNow);
}

/// The live step counts only once its keys were lit.
#[test]
fn a_live_step_nobody_saw_does_not_count() {
    let dir = TempDir::new("guided-unseen");
    let (mut a, _) = guided("shinetek-ak820max", &dir);
    show_step(&mut a, Some(UnlockStep::Live));
    let key = a.trial_key().unwrap();
    let (tx, rx) = mpsc::channel();
    a.handle(Request::GuideStep { key: key.clone(), action: GuideAction::LiveShow, reply: tx });
    a.guide.hurry();
    a.run_guide();
    assert_eq!(rx.try_recv().unwrap().unwrap().state, GuideState::Done);
    assert!(a.trial_answer(&key, UnlockStep::Live, StepAnswer::Worked).is_err());
    step(&mut a, GuideAction::LiveShow);
    a.trial_answer(&key, UnlockStep::Live, StepAnswer::Worked).unwrap();
}

/// A macro of one key, pressed and let go, in the first slot.
fn types_a() -> Vec<Option<StoredMacro>> {
    let step = |kind| settings::StoredStep(kb_protocol::sonix::macros::MacroStep { kind, code: 0x04, delay_ms: 20 });
    use kb_protocol::sonix::macros::StepKind::{KeyDown, KeyUp};
    vec![Some(StoredMacro { name: "a".into(), steps: vec![step(KeyDown), step(KeyUp)] })]
}

fn save_macros(a: &mut Actor, slots: Vec<Option<StoredMacro>>) -> Result<StoredMacros, String> {
    let by = FeatureId::Macros;
    call(a, |reply| Request::ApplyMacros { slots, base: None, check_keys: false, by, reply })
}

/// Esc plays the first macro, or is itself.
fn save_esc(a: &mut Actor, plays: bool) -> Result<StoredKeymap, String> {
    let play = kb_protocol::sonix::keymap::MacroPlay::Once;
    let entries = plays.then_some((15, KeyAction::Macro { slot: 0, play })).into_iter().collect();
    let (layer, by) = (Layer::Base, FeatureId::Keymap);
    call(a, |reply| Request::ApplyKeymap { layer, entries, base: None, check_keys: false, by, reply })
}

/// The macro step counts once the macro is off its key again, and not where
/// that took the second way. Then the pages save macros, onto the keys that
/// play them; nothing of a macro is written before.
#[test]
fn the_macro_step_opens_the_apps_macros() {
    for name in ["shinetek-ak820max", "shinetek-ak108v2"] {
        let dir = TempDir::new("guided-macros");
        let (mut a, sim) = guided(name, &dir);
        worked(&mut a, &[UnlockStep::Keymap]);
        let sent = sim.state().packets.len();
        let locked = |r: Result<(), String>| assert!(r.unwrap_err().starts_with("not tried on this keyboard yet"));
        locked(save_macros(&mut a, types_a()).map(drop));
        locked(save_esc(&mut a, true).map(drop));
        assert_eq!(sim.state().packets.len(), sent, "{name}");

        let key = a.trial_key().unwrap();
        let answer = |a: &mut Actor| a.trial_answer(&key, UnlockStep::Macros, StepAnswer::Worked);
        for (anew, twice, counts) in [(true, false, false), (false, true, false), (false, false, true)] {
            assert_eq!(step(&mut a, GuideAction::MacroPut).state, GuideState::Done);
            assert!(sim.state().macros.contains_key(&0x4E), "{name}");
            assert!(answer(&mut a).is_err(), "{name}: still on its key");
            assert_eq!(step(&mut a, GuideAction::KeyAnew).state, GuideState::NotNow);
            assert_eq!(step(&mut a, GuideAction::MacroBack).state, GuideState::Done);
            // The pages take a macro off with one plain command.
            if anew {
                assert_eq!(step(&mut a, GuideAction::KeyAnew).state, GuideState::Done);
                assert_eq!(step(&mut a, GuideAction::MacroBack).state, GuideState::Done);
            }
            if twice {
                assert_eq!(step(&mut a, GuideAction::MacroBack).state, GuideState::Done);
            }
            assert!(sim.state().macros.is_empty());
            assert_eq!(answer(&mut a).is_ok(), counts, "{name}");
        }
        // Left before its owner saw Page Down, and the app started again: it is
        // still to be asked about.
        step(&mut a, GuideAction::MacroPut);
        stop(&mut a);
        show_step(&mut a, None);
        a.enumerate();
        assert_eq!(info(&a).macro_unseen, Some(true), "{name}");
        let mut a = started_again(a, &dir);
        assert_eq!(info(&a).macro_unseen, Some(true), "{name}: before anything is opened");
        let sent = sim.state().packets.len();
        assert_eq!(step(&mut a, GuideAction::MacroGone).state, GuideState::Done);
        assert_eq!(sim.state().packets.len(), sent, "nothing is sent for it");
        a.enumerate();
        assert_eq!(info(&a).macro_unseen, None);
        assert_eq!(step(&mut a, GuideAction::MacroGone).state, GuideState::NotNow);
        show_step(&mut a, None);

        save_macros(&mut a, types_a()).unwrap();
        assert!(sim.state().macros.is_empty(), "no key plays it yet");
        save_esc(&mut a, true).unwrap();
        assert_eq!(sim.state().macros.keys().copied().collect::<Vec<_>>(), [0x29], "{name}");
        save_macros(&mut a, Vec::new()).unwrap();
        assert!(sim.state().macros.is_empty(), "{name}: it is gone, and Esc is Esc");
        save_esc(&mut a, false).unwrap();
        assert!(sim.state().keys.is_empty() && a.driver_due().is_none());
    }
}

/// The older AK820's model file has no macros: nothing of one goes to it,
/// whatever else its owner opened, not from the guide, not from the Macros
/// page, and not with the keys.
#[test]
fn no_macro_goes_to_a_keyboard_without_them() {
    let dir = TempDir::new("guided-no-macros");
    let (mut a, sim) = guided("shinetek-ak820", &dir);
    worked(&mut a, &[UnlockStep::Effect]);
    assert!(!info(&a).features.contains(&crate::dto::Feature::Macros));
    let sent = sim.state().packets.len();
    show_step(&mut a, Some(UnlockStep::Macros));
    let key = a.trial_key().unwrap();
    let put = call(&mut a, |reply| Request::GuideStep { key, action: GuideAction::MacroPut, reply });
    assert!(put.map_or(true, |answer| answer.state == GuideState::NotNow));
    show_step(&mut a, None);
    assert!(save_macros(&mut a, types_a()).is_err());
    assert!(save_esc(&mut a, true).is_err());
    assert_eq!(sim.state().packets.len(), sent);
}

/// Nothing is changed whose way back is paused; what takes a macro off its
/// key is the keys' way of writing, so a pause of macros doesn't stop it.
#[test]
fn a_macro_waits_for_its_way_back() {
    let dir = TempDir::new("guided-macro-paused");
    let (mut a, sim) = guided("shinetek-ak820max", &dir);
    let refused = |a: &mut Actor, action: GuideAction, by| {
        show_step(a, action.step());
        let key = a.trial_key().unwrap();
        let r = call(a, |reply| Request::GuideStep { key, action, reply });
        assert_eq!(r.unwrap_err(), WriteBlock::Paused(by).to_string());
    };
    let sent = sim.state().packets.len();
    crate::remote::PAUSED.set(Some(FeatureId::Keymap));
    refused(&mut a, GuideAction::MacroPut, FeatureId::Keymap);
    crate::remote::PAUSED.set(Some(FeatureId::LightingEffect));
    refused(&mut a, GuideAction::PaintEsc, FeatureId::LightingEffect);
    refused(&mut a, GuideAction::LiveShow, FeatureId::LightingEffect);
    assert_eq!(sim.state().packets.len(), sent);
    crate::remote::PAUSED.set(None);
    step(&mut a, GuideAction::MacroPut);
    crate::remote::PAUSED.set(Some(FeatureId::Macros));
    assert_eq!(step(&mut a, GuideAction::MacroBack).state, GuideState::Done);
    assert!(sim.state().macros.is_empty());
    crate::remote::PAUSED.set(None);

    // The guide is left with the macro on its key, and another program runs:
    // the pages can say what Page Down does until then.
    step(&mut a, GuideAction::MacroPut);
    a.programs = || Some(Conflict::AjazzDriver);
    show_step(&mut a, None);
    later(&mut a);
    a.enumerate();
    assert_eq!(info(&a).put_back_waits, Some(vec![UnlockStep::Macros]));
    assert!(!sim.state().macros.is_empty());
    a.programs = || None;
    later(&mut a);
    assert!(sim.state().macros.is_empty());
    assert_eq!(info(&a).put_back_waits, None);
}

/// The stream that is open for alerts alone ends without waiting for it.
fn alerts_over(a: &mut Actor) {
    a.follow_alerts(Instant::now());
    if let Some(session) = a.alerts.session.as_mut() {
        session.ends = Some(Instant::now());
    }
    a.follow_alerts(Instant::now());
    if !a.streaming() {
        a.end_live();
    }
}

/// No live light is open any more, and the keyboard has `light`.
fn has_back(sim: &Sim, light: Light) -> bool {
    let s = sim.state();
    !s.live && s.light == light
}

/// `layer` lights up for a moment, and its stream is over. Whether the keys
/// were lit.
fn alert(a: &mut Actor, sim: &Sim, layer: LightLayer) -> bool {
    a.handle(lit(layer));
    for _ in 0..2 {
        a.follow_alerts(Instant::now());
        // The first one opens the keyboard.
        if a.streaming() {
            a.send_live();
        }
    }
    let shown = sim.state().live;
    a.handle(Request::SetLayer(layer, None));
    alerts_over(a);
    shown
}

fn alerts(a: &mut Actor) -> crate::dto::AlertLightsInfo {
    a.enumerate();
    info(a).alert_lights.expect("they cost writes here")
}

fn turn_alerts(a: &mut Actor, on: bool) -> Result<(), String> {
    call(a, |reply| Request::SetAlertLights { on, reply })
}

/// Reminder, calendar and agent lights open a stream of their own only where
/// its owner allowed it, and 40 light packets a day at most.
#[test]
fn alert_lights_come_by_themselves_so_many_times_a_day() {
    use AlertLightsState::{Full, Locked, Off, On};
    for (name, most) in [("shinetek-ak820max", 20), ("shinetek-ak108v2", 10)] {
        let dir = TempDir::new("guided-alerts");
        let (mut a, sim) = guided(name, &dir);
        assert_eq!(alerts(&mut a).state, Locked, "{name}");
        assert!(turn_alerts(&mut a, true).is_err());
        worked(&mut a, &[UnlockStep::Effect, UnlockStep::Live]);
        save(&mut a, 203).unwrap();
        let old = sim.state().light;
        assert_eq!(alerts(&mut a).state, Off);
        assert!(!alert(&mut a, &sim, LightLayer::Nudges), "{name}: nobody allowed it");
        turn_alerts(&mut a, true).unwrap();
        let now = alerts(&mut a);
        assert_eq!((now.state, now.used, now.limit, now.agents), (On, 0, Some(most), Some(most / 2)));
        assert_eq!((now.agents_left, now.over), (Some(most / 2), false));
        // Not the lights that come all the time.
        for layer in [LightLayer::Profile, LightLayer::Alerts] {
            assert!(!alert(&mut a, &sim, layer), "{name}");
        }
        let before = sim.state().sent(cmd::EFFECT);
        let count = |a: &mut Actor, layer| (0..15).filter(|_| alert(a, &sim, layer)).count() as u32;
        assert_eq!(count(&mut a, LightLayer::Agent), most / 2, "{name}: half of it");
        let now = alerts(&mut a);
        assert_eq!((now.state, now.agents_left), (On, Some(0)));
        // The app is started again in between.
        let mut a = started_again(a, &dir);
        assert_eq!(count(&mut a, LightLayer::Nudges), most / 2, "{name}");
        assert_eq!(sim.state().sent(cmd::EFFECT) - before, 40, "{name}");
        assert!(has_back(&sim, old), "{name}");
        let now = alerts(&mut a);
        assert_eq!((now.state, now.used, now.shows), (Full, most, false));
        // Over a light that is on they show as ever, and cost nothing.
        a.handle(lit(LightLayer::Music));
        a.send_live();
        let sent = sim.state().sent(cmd::EFFECT);
        a.handle(lit(LightLayer::Nudges));
        a.send_live();
        let now = alerts(&mut a);
        assert!(sim.state().live && now.shows && now.over);
        assert_eq!(sim.state().sent(cmd::EFFECT), sent);
        a.handle(Request::SetLayer(LightLayer::Nudges, None));
        a.handle(Request::SetLayer(LightLayer::Music, None));
        alerts_over(&mut a);
        assert!(!sim.state().live);
        turn_alerts(&mut a, false).unwrap();
        assert_eq!(alerts(&mut a).state, Off);
    }
}

/// A turn of the run loop at `now`, as far as the lights go.
fn turn(a: &mut Actor, now: Instant) {
    a.follow_alerts(now);
    a.follow_lights(now);
    if a.streaming() {
        a.send_live();
    } else {
        a.end_live();
    }
}

/// `layer` lights up at `now` and goes again.
fn lights_up(a: &mut Actor, layer: LightLayer, now: Instant) {
    a.handle(lit(layer));
    turn(a, now);
    // The stream is open now.
    turn(a, now);
    a.handle(Request::SetLayer(layer, None));
    turn(a, now);
}

/// Each opening and each end of a live stream costs light packets: music that
/// pauses, and everything else that comes and goes by itself, shares one. It
/// ends after ten minutes, after one where the keyboard doesn't say when its
/// owner chooses another light, or at once when its owner turns it off.
#[test]
fn music_with_pauses_opens_one_stream() {
    for (name, each, stays) in [("shinetek-ak820max", 1, 600), ("shinetek-ak108v2", 2, 60)] {
        let dir = TempDir::new("guided-pauses");
        let (mut a, sim) = guided(name, &dir);
        worked(&mut a, &[UnlockStep::Effect, UnlockStep::Live]);
        save(&mut a, 203).unwrap();
        let old = sim.state().light;
        let before = sim.state().sent(cmd::EFFECT);
        let sent = || sim.state().sent(cmd::EFFECT) - before;
        // Twenty pauses of five seconds in ten minutes.
        let start = Instant::now();
        let at = |secs: u64| start + Duration::from_secs(secs);
        for i in 0..20 {
            lights_up(&mut a, LightLayer::Music, at(30 * i));
            turn(&mut a, at(30 * i + 5));
            assert!(sim.state().live, "{name}: pause {i}");
        }
        assert_eq!(sent(), each, "{name}: opened once");
        // Its own light shows meanwhile, and short lights over it.
        let frames = sim.state().frames;
        turn(&mut a, at(580));
        assert!(sim.state().frames > frames && alerts(&mut a).shows);
        lights_up(&mut a, LightLayer::Alerts, at(590));
        turn(&mut a, at(570 + stays - 1));
        assert!(sim.state().live, "{name}");
        turn(&mut a, at(570 + stays + 1));
        assert!(has_back(&sim, old), "{name}: so long after the last one");
        assert_eq!(sent(), 2 * each, "{name}");

        // Its owner turns it off: at once, and nothing else does that.
        lights_up(&mut a, LightLayer::Music, at(2000));
        a.handle(Request::TurnedOff(FeatureId::Gauges));
        turn(&mut a, at(2001));
        assert!(sim.state().live, "{name}");
        a.handle(Request::TurnedOff(FeatureId::Music));
        turn(&mut a, at(2002));
        assert!(has_back(&sim, old), "{name}");

        // So does everything that needs the keyboard, and it stays so.
        type Ends = (&'static str, fn(&mut Actor));
        let ends: [Ends; 4] = [
            ("a save", |a| save(a, 203).unwrap()),
            ("the guide", |a| show_step(a, Some(UnlockStep::Keymap))),
            ("a pause", |_| crate::remote::PAUSED.set(Some(FeatureId::Music))),
            ("the app closes", |a| call(a, Request::PutBack).unwrap()),
        ];
        for (what, end) in ends {
            lights_up(&mut a, LightLayer::Music, at(3000));
            assert!(sim.state().live, "{name}: {what}");
            end(&mut a);
            turn(&mut a, at(3001));
            let packets = sim.state().sent(cmd::EFFECT);
            crate::remote::PAUSED.set(None);
            show_step(&mut a, None);
            turn(&mut a, at(3002));
            turn(&mut a, at(3003));
            assert!(has_back(&sim, old), "{name}: {what}");
            assert_eq!(sim.state().sent(cmd::EFFECT), packets, "{name}: {what}");
        }
        // A game and the focus timer are such lights too, and share it.
        let opened = sim.state().sent(cmd::EFFECT);
        for i in 0..5 {
            lights_up(&mut a, LightLayer::Game, at(4000 + 20 * i));
            lights_up(&mut a, LightLayer::Timer, at(4010 + 20 * i));
        }
        assert_eq!(sim.state().sent(cmd::EFFECT) - opened, each, "{name}");
        // The timer was stopped.
        a.handle(Request::TurnedOff(LightLayer::Timer.feature()));
        turn(&mut a, at(4091));
        assert!(has_back(&sim, old), "{name}");
    }
}

/// A game that wants the keyboard left alone is no time for a picture that
/// only bridges a pause. A light that shows all the same still has the stream.
#[test]
fn a_quiet_game_ends_what_stays_open() {
    let dir = TempDir::new("guided-pauses-quiet");
    let (mut a, sim) = guided("shinetek-ak820max", &dir);
    worked(&mut a, &[UnlockStep::Effect, UnlockStep::Live]);
    save(&mut a, 203).unwrap();
    let old = sim.state().light;
    for plays_on in [false, true] {
        let now = Instant::now();
        lights_up(&mut a, LightLayer::Music, now);
        if plays_on {
            a.handle(lit(LightLayer::Music));
            turn(&mut a, now);
        }
        assert!(sim.state().live);
        a.handle(Request::SetQuiet(Quiet::All));
        turn(&mut a, now);
        assert!(has_back(&sim, old), "plays on {plays_on}");
        let frames = sim.state().frames;
        turn(&mut a, now);
        assert_eq!(sim.state().frames, frames);
        a.handle(Request::SetLayer(LightLayer::Music, None));
        a.handle(Request::SetQuiet(Quiet::Off));
        turn(&mut a, now);
        assert!(has_back(&sim, old), "and it doesn't come back with the end of the game");
    }
    let now = Instant::now();
    lights_up(&mut a, LightLayer::Music, now);
    a.handle(lit(LightLayer::Reminders));
    a.handle(Request::SetQuiet(Quiet::ButReminders));
    turn(&mut a, now);
    assert!(sim.state().live, "a reminder shows");
    a.handle(Request::SetLayer(LightLayer::Reminders, None));
    turn(&mut a, now);
    assert!(has_back(&sim, old));
}

/// The still picture goes once a second and not twenty times: enough to hear a
/// light chosen on the keyboard, and the music doesn't wait for it.
#[test]
fn the_still_picture_goes_once_a_second() {
    let dir = TempDir::new("guided-still");
    let (mut a, sim) = guided("shinetek-ak820max", &dir);
    worked(&mut a, &[UnlockStep::Effect, UnlockStep::Live]);
    save(&mut a, 203).unwrap();
    let wait = |a: &Actor| a.next_live.saturating_duration_since(Instant::now());
    a.handle(lit(LightLayer::Music));
    a.live_pass();
    a.follow_lights(Instant::now());
    assert!(sim.state().live && wait(&a) <= LIVE_EVERY);
    a.handle(Request::SetLayer(LightLayer::Music, None));
    a.follow_lights(Instant::now());
    assert!(wait(&a) <= LIVE_EVERY, "the first one at once");
    a.live_pass();
    assert!(wait(&a) > STILL_EVERY / 2);
    a.handle(lit(LightLayer::Music));
    assert!(wait(&a) <= LIVE_EVERY, "nor does the music wait");
    a.handle(Request::SetLayer(LightLayer::Music, None));
    let theirs = Light { effect: 8, brightness: 2, speed: 3, reversed: false, color: 1 };
    sim.state().press_light_keys(theirs);
    for _ in 0..2 {
        if a.streaming() {
            a.live_pass();
        }
        a.follow_lights(Instant::now());
    }
    assert!(!a.streaming() && has_back(&sim, theirs));
}

/// What a page shows its owner ends with their own hand: the light is back at
/// once, and the page doesn't make the stream of a pause last longer.
#[test]
fn a_pages_live_picture_ends_with_the_page() {
    let dir = TempDir::new("guided-page-ends");
    let (mut a, sim) = guided("shinetek-ak820max", &dir);
    worked(&mut a, &[UnlockStep::Effect, UnlockStep::Live]);
    save(&mut a, 203).unwrap();
    let old = sim.state().light;
    let start = Instant::now();
    let at = |secs: u64| start + Duration::from_secs(secs);
    let page = |a: &mut Actor, shows: bool, now: Instant| {
        let color = LiveFrame { colors: vec![(15, [9, 9, 9])], level: 1.0 };
        a.handle(Request::SetLive(shows.then_some(color), FeatureId::LightingPreview));
        for _ in 0..2 {
            turn(a, now);
        }
    };
    page(&mut a, true, at(0));
    assert!(sim.state().live);
    page(&mut a, false, at(5));
    assert!(has_back(&sim, old));
    // In a pause of the music.
    lights_up(&mut a, LightLayer::Music, at(10));
    page(&mut a, true, at(20));
    page(&mut a, false, at(500));
    assert!(sim.state().live, "the pause goes on");
    page(&mut a, true, at(600));
    turn(&mut a, at(620));
    assert!(sim.state().live);
    page(&mut a, false, at(621));
    assert!(has_back(&sim, old));
}

/// Painted keys would be saved anew after each stream: they show as they are
/// while it stays open.
#[test]
fn painted_keys_show_while_the_stream_stays_open() {
    let dir = TempDir::new("guided-pauses-painted");
    let (mut a, sim) = guided("shinetek-ak820max", &dir);
    worked(&mut a, &[UnlockStep::Effect, UnlockStep::Live, UnlockStep::PerKey]);
    save(&mut a, 203).unwrap();
    let (colors, by) = (vec![(15, [255, 0, 0])], FeatureId::LightingPerKey);
    call(&mut a, |reply| Request::ApplyPerKey { colors, brightness: 5, by, reply }).unwrap();
    let saves = sim.state().sent(cmd::SAVE_PAINT);
    for i in 0..5 {
        lights_up(&mut a, LightLayer::Music, Instant::now() + Duration::from_secs(20 * i));
        assert!(sim.state().live);
        let shown = a.open_driver().unwrap().own_light_frame();
        assert!(matches!(shown[..], [(15, [red, 0, 0])] if red > 0), "{shown:?}");
    }
    assert_eq!(sim.state().sent(cmd::SAVE_PAINT), saves);
}

/// A pause of a light that runs takes it off the keys: the last frame would
/// stay there until the feature is turned off.
#[test]
fn a_pause_ends_a_stream_that_runs() {
    let dir = TempDir::new("guided-paused");
    let (mut a, sim) = guided("shinetek-ak820max", &dir);
    worked(&mut a, &[UnlockStep::Effect, UnlockStep::Live]);
    save(&mut a, 203).unwrap();
    let old = sim.state().light;
    a.handle(lit(LightLayer::Music));
    a.send_live();
    assert!(sim.state().live);
    crate::remote::PAUSED.set(Some(FeatureId::Music));
    for _ in 0..3 {
        turn(&mut a, Instant::now());
    }
    assert!(has_back(&sim, old));
    let sent = sim.state().packets.len();
    turn(&mut a, Instant::now());
    assert_eq!(sim.state().packets.len(), sent, "once");
    crate::remote::PAUSED.set(None);
    turn(&mut a, Instant::now());
    assert!(sim.state().live, "the music plays on");
}

/// Alerts within ten seconds are one: the stream stays for the next, with the
/// keyboard's own light as well as it can be drawn.
#[test]
fn alerts_that_follow_each_other_share_a_stream() {
    let dir = TempDir::new("guided-alerts-shared");
    let (mut a, sim) = guided("shinetek-ak820max", &dir);
    worked(&mut a, &[UnlockStep::Effect, UnlockStep::Live]);
    save(&mut a, 203).unwrap();
    turn_alerts(&mut a, true).unwrap();
    let before = sim.state().sent(cmd::EFFECT);
    for layer in [LightLayer::Nudges, LightLayer::Agent, LightLayer::Reminders] {
        a.handle(lit(layer));
        a.follow_alerts(Instant::now());
        assert!(a.streaming());
        a.send_live();
        a.handle(Request::SetLayer(layer, None));
        a.follow_alerts(Instant::now());
        let frames = sim.state().frames;
        assert!(a.streaming(), "for the next one");
        a.send_live();
        let now = sim.state().clone();
        assert!(now.live && now.frames > frames);
    }
    assert!(a.open_driver().unwrap().own_light_frame().iter().any(|(_, c)| *c != [0, 0, 0]));
    alerts_over(&mut a);
    assert!(!sim.state().live);
    assert_eq!(sim.state().sent(cmd::EFFECT) - before, 2);
    assert_eq!(alerts(&mut a).used, 1);
    // Its owner chooses a light meanwhile: that one stays, and the next alert
    // comes again.
    a.handle(lit(LightLayer::Nudges));
    a.send_live();
    let theirs = Light { effect: 8, brightness: 2, speed: 3, reversed: false, color: 1 };
    sim.state().press_light_keys(theirs);
    for _ in 0..3 {
        a.follow_alerts(Instant::now());
        a.send_live();
    }
    assert!(has_back(&sim, theirs));
    assert_eq!(alerts(&mut a).used, 2, "once");
    a.handle(Request::SetLayer(LightLayer::Nudges, None));
    alerts_over(&mut a);
    assert!(alert(&mut a, &sim, LightLayer::Nudges));
    assert_eq!(sim.state().light, theirs);
}

/// Never over painted keys, which would be saved anew each time, and not
/// while Keymotion holds them back. Everything else goes on then.
#[test]
fn alert_lights_stay_off_over_painted_keys_and_in_a_pause() {
    let dir = TempDir::new("guided-alerts-closed");
    let (mut a, sim) = guided("shinetek-ak820max", &dir);
    worked(&mut a, &[UnlockStep::Effect, UnlockStep::Live, UnlockStep::PerKey]);
    save(&mut a, 203).unwrap();
    turn_alerts(&mut a, true).unwrap();
    crate::remote::PAUSED.set(Some(FeatureId::AlertLights));
    assert_eq!(alerts(&mut a).state, AlertLightsState::Paused);
    assert!(!alert(&mut a, &sim, LightLayer::Nudges));
    assert!(alert(&mut a, &sim, LightLayer::Music), "only these");
    crate::remote::PAUSED.set(None);
    assert!(alert(&mut a, &sim, LightLayer::Nudges), "its owner's yes is kept");
    call(&mut a, |reply| Request::ApplyPerKey {
        colors: vec![(15, [255, 0, 0])],
        brightness: 5,
        by: FeatureId::LightingPerKey,
        reply,
    })
    .unwrap();
    assert_eq!(alerts(&mut a).state, AlertLightsState::Painted);
    assert!(!alert(&mut a, &sim, LightLayer::Nudges) && turn_alerts(&mut a, true).is_err());
}

/// A light that is on, or the seconds after it, end at once when its owner
/// turns them off or Keymotion holds them back.
#[test]
fn an_alert_light_that_is_on_ends_with_the_permission() {
    let dir = TempDir::new("guided-alerts-end");
    let (mut a, sim) = guided("shinetek-ak820max", &dir);
    worked(&mut a, &[UnlockStep::Effect, UnlockStep::Live]);
    save(&mut a, 203).unwrap();
    let old = sim.state().light;
    for (pause, shows) in [(false, true), (false, false), (true, true), (true, false)] {
        turn_alerts(&mut a, true).unwrap();
        a.handle(lit(LightLayer::Nudges));
        a.send_live();
        if !shows {
            a.handle(Request::SetLayer(LightLayer::Nudges, None));
        }
        a.follow_alerts(Instant::now());
        assert!(a.streaming());
        assert!(sim.state().live);
        if pause {
            crate::remote::PAUSED.set(Some(FeatureId::AlertLights));
        } else {
            turn_alerts(&mut a, false).unwrap();
        }
        a.follow_alerts(Instant::now());
        assert!(!a.streaming(), "pause {pause}, shows {shows}");
        a.end_live();
        assert!(has_back(&sim, old), "pause {pause}, shows {shows}");
        a.handle(Request::SetLayer(LightLayer::Nudges, None));
        crate::remote::PAUSED.set(None);
    }
}

/// Once today's are used up the news comes another way, and the first time it
/// says why.
#[test]
fn what_has_no_light_left_is_said() {
    type Said = Arc<Mutex<Vec<(LightLayer, Option<String>, bool)>>>;
    struct Notes(Said);
    impl UiSink for Notes {
        fn emit(&self, _: &str, _: serde_json::Value) -> Result<(), String> {
            Ok(())
        }
        fn hold_shutdown(&self, _: Option<String>) {}
        fn alert_missed(&self, layer: LightLayer, about: Option<String>, first: bool) {
            self.0.lock().unwrap().push((layer, about, first));
        }
    }
    let dir = TempDir::new("guided-alerts-said");
    let (mut a, sim) = guided("shinetek-ak820max", &dir);
    let said = Said::default();
    a.app = Ui(Some(Arc::new(Notes(said.clone()))));
    worked(&mut a, &[UnlockStep::Effect, UnlockStep::Live]);
    save(&mut a, 203).unwrap();
    alert(&mut a, &sim, LightLayer::Agent);
    assert!(said.lock().unwrap().is_empty(), "off: as it was");
    turn_alerts(&mut a, true).unwrap();
    for _ in 0..10 {
        assert!(alert(&mut a, &sim, LightLayer::Agent));
    }
    assert!(said.lock().unwrap().is_empty());
    a.handle(Request::LightAbout(LightLayer::Agent, Some("claude-code:done".into())));
    for _ in 0..3 {
        assert!(!alert(&mut a, &sim, LightLayer::Agent));
    }
    let about = Some("claude-code:done".to_string());
    assert_eq!(*said.lock().unwrap(), [(LightLayer::Agent, about, true)], "not one for each signal");
    let waits = Some("claude-code:attention".to_string());
    a.handle(Request::LightAbout(LightLayer::Agent, waits.clone()));
    for _ in 0..2 {
        assert!(!alert(&mut a, &sim, LightLayer::Agent));
    }
    assert_eq!(said.lock().unwrap()[1..], [(LightLayer::Agent, waits, false)], "that one is told, once");
    assert!(!call(&mut a, Request::AlertsFull).unwrap(), "only the agents' part is");
    for _ in 0..10 {
        assert!(alert(&mut a, &sim, LightLayer::Nudges));
    }
    said.lock().unwrap().clear();
    alert(&mut a, &sim, LightLayer::Nudges);
    assert!(said.lock().unwrap().is_empty(), "reminders.rs asks");
    assert!(call(&mut a, Request::AlertsFull).unwrap());
    alert(&mut a, &sim, LightLayer::Reminders);
    assert_eq!(*said.lock().unwrap(), [(LightLayer::Reminders, None, false)]);
    // A game that wants quiet gets it.
    a.handle(Request::SetQuiet(Quiet::All));
    said.lock().unwrap().clear();
    alert(&mut a, &sim, LightLayer::Reminders);
    assert!(said.lock().unwrap().is_empty());
}

fn seen(a: &mut Actor, trial: LightTrial, answer: LightSeen) -> GuideAnswer {
    let key = a.trial_key().unwrap();
    call(a, |reply| Request::GuideLightAnswer { key, trial, answer, reply }).unwrap()
}

/// The guide's look at whether the light comes back by itself: nothing goes
/// out until its owner answers, and a yes saves the packet at the end.
#[test]
fn a_light_that_comes_back_by_itself_costs_half() {
    for (name, most, each) in [("shinetek-ak820max", 20, 1), ("shinetek-ak108v2", 10, 2)] {
        let dir = TempDir::new("guided-alone");
        let (mut a, sim) = guided(name, &dir);
        worked(&mut a, &[UnlockStep::Effect, UnlockStep::Live]);
        let old = sim.state().light;
        show_step(&mut a, Some(UnlockStep::Live));
        assert_eq!(seen(&mut a, LightTrial::Returns, LightSeen::Yes).state, GuideState::NotNow, "nothing to see");
        for answer in [LightSeen::Unsure, LightSeen::No, LightSeen::Yes] {
            let key = a.trial_key().unwrap();
            let (tx, rx) = mpsc::channel();
            a.handle(Request::GuideStep { key, action: GuideAction::LiveAlone, reply: tx });
            a.run_guide();
            assert!(sim.state().live);
            a.guide.hurry();
            a.run_guide();
            let sent = sim.state().packets.len();
            look(&mut a);
            assert!(rx.try_recv().is_err(), "its seconds aren't over");
            a.guide.hurry();
            a.run_guide();
            assert_eq!(rx.try_recv().unwrap().unwrap().state, GuideState::Done);
            look(&mut a);
            assert_eq!(sim.state().packets.len(), sent, "{name}: not a single packet");
            assert!(sim.state().live);
            assert_eq!(seen(&mut a, LightTrial::Returns, answer).state, GuideState::Done);
            assert!(has_back(&sim, old));
            let limit = if answer == LightSeen::Yes { 2 * most } else { most };
            assert_eq!(alerts(&mut a).limit, Some(limit), "{name}, {answer:?}");
        }
        // Left without an answer, the light goes back too.
        let key = a.trial_key().unwrap();
        a.handle(Request::GuideStep { key, action: GuideAction::LiveAlone, reply: mpsc::channel().0 });
        for _ in 0..2 {
            a.run_guide();
            a.guide.hurry();
        }
        a.run_guide();
        stop(&mut a);
        assert!(has_back(&sim, old));
        show_step(&mut a, None);
        turn_alerts(&mut a, true).unwrap();
        let sent = sim.state().sent(cmd::EFFECT);
        assert!(alert(&mut a, &sim, LightLayer::Nudges));
        assert_eq!(sim.state().sent(cmd::EFFECT) - sent, each, "{name}: only its beginning");
        // As its owner saw it.
        sim.state().live = false;
        assert!(alert(&mut a, &sim, LightLayer::Nudges));
        assert_eq!(alerts(&mut a).used, 2);
    }
}

/// The guide's look at the light after the cable was out: nothing goes out
/// before the answer, and with both answers good there is no limit.
#[test]
fn a_live_light_that_is_not_kept_costs_nothing() {
    for (name, most) in [("shinetek-ak820max", 20), ("shinetek-ak108v2", 10)] {
        let dir = TempDir::new("guided-kept");
        let (mut a, sim) = guided(name, &dir);
        worked(&mut a, &[UnlockStep::Effect, UnlockStep::Live]);
        let old = sim.state().light;
        // The cable stays in.
        assert_eq!(step(&mut a, GuideAction::LiveUnplug).state, GuideState::Done);
        assert!(has_back(&sim, old));
        assert_eq!(seen(&mut a, LightTrial::Kept, LightSeen::Yes).state, GuideState::NotNow);
        for (answer, limit) in
            [(LightSeen::Lit, most), (LightSeen::No, most), (LightSeen::Yes, 2 * most), (LightSeen::Lit, 2 * most)]
        {
            step(&mut a, GuideAction::Ask);
            show_step(&mut a, Some(UnlockStep::Live));
            let key = a.trial_key().unwrap();
            let (tx, rx) = mpsc::channel();
            a.handle(Request::GuideStep { key: key.clone(), action: GuideAction::LiveUnplug, reply: tx });
            a.run_guide();
            assert!(sim.state().live);
            plug(&mut a, false);
            assert_eq!(rx.try_recv().unwrap().unwrap().why, Some(StopReason::Unplugged));
            let sent = sim.state().packets.len();
            // Its step is closed with the cable, or not.
            a.handle(Request::TrialTry { key, step: None, reply: mpsc::channel().0 });
            plug(&mut a, true);
            look(&mut a);
            assert_eq!(sim.state().packets.len(), sent, "{name}: not before the answer");
            assert_eq!(seen(&mut a, LightTrial::Kept, answer).state, GuideState::Done);
            assert!(has_back(&sim, old), "{name}, {answer:?}");
            assert_eq!(alerts(&mut a).limit, Some(limit), "{name}, {answer:?}");
        }
        let Some(Driver::St(d)) = a.command.as_mut().map(|c| &mut c.driver) else { panic!("open") };
        crate::guide::Steps::light_answer(&mut **d, LightTrial::Returns, true).unwrap();
        turn_alerts(&mut a, true).unwrap();
        let now = alerts(&mut a);
        assert_eq!((now.state, now.used, now.limit, now.agents), (AlertLightsState::On, 0, None, None));
    }
}
