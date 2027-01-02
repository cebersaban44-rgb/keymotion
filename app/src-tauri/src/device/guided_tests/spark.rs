//! The same for SparkLink's keyboards, which tell everything they hold.

use super::*;
use kb_core::spark::sim::Sim;
use kb_core::spark::SparkSnapshot;

fn actor(name: &str, dir: &TempDir) -> (Actor, Sim) {
    let board = SimBoard::new(name, "").unwrap();
    let Some(Kind::Spark(sim, _)) = board.kind() else { panic!("{name} is not one of them") };
    let sim = sim.clone();
    (actor_with(board, dir), sim)
}

/// Everything on the profile that is on, read by somebody else.
fn held(sim: &Sim) -> SparkSnapshot {
    sim.open().unwrap().read_all().unwrap()
}

fn asked(sim: &Sim) -> usize {
    sim.state().requests.len()
}

fn writes(sim: &Sim) -> usize {
    sim.state().requests.iter().filter(|r| matches!(r[..2], [5, 2 | 4] | [3, 4] | [7, 2 | 4])).count()
}

/// Guided up to the first step that changes something.
fn backed_up(dir: &TempDir) -> (Actor, Sim) {
    let (mut a, sim) = actor("sparklink-ak820v2", dir);
    for action in [GuideAction::Ask, GuideAction::Backup] {
        assert_eq!(step(&mut a, action).state, GuideState::Done);
    }
    (a, sim)
}

/// Not even a question goes to it before its owner starts the guide, and it
/// reads everything when it is opened: so nothing opens it.
#[test]
fn until_the_guide_nothing_is_asked_at_all() {
    for name in ["sparklink-ak820v2", "sparklink-ak980max"] {
        let dir = TempDir::new("guided-spark-silent");
        let (mut a, sim) = actor(name, &dir);
        a.handle(Request::Refresh);
        a.mirror = Some(MirrorExpect::default());
        a.handle(lit(LightLayer::Music));
        for _ in 0..5 {
            a.send_live();
            a.send_mirror();
            look(&mut a);
        }
        plug(&mut a, false);
        plug(&mut a, true);
        assert!(save(&mut a, 65).unwrap_err().starts_with("not tried on this keyboard yet"));
        for &step in UnlockStep::ALL {
            show_step(&mut a, Some(step));
            look(&mut a);
            assert!(save(&mut a, 65).is_err());
        }
        assert_eq!(asked(&sim), 0, "{name}");
        let k = info(&a);
        assert!(k.trial.is_some_and(|t| t.open.is_empty()) && k.own_effects.is_none(), "{name}");
        assert!(k.magnetic && k.geometry.is_none() && !k.facts.live_lights, "{name}");
        assert!(a.facts().unwrap().writable);
    }
}

#[test]
fn the_guide_goes_through_its_steps_and_the_pages_open() {
    let dir = TempDir::new("guided-spark-steps");
    let (mut a, sim) = actor("sparklink-ak820v2", &dir);
    let before = held(&sim);
    for action in [GuideAction::Backup, GuideAction::LightSame, GuideAction::KeyChange, GuideAction::MacroPut] {
        assert_eq!(step(&mut a, action).state, GuideState::NotNow, "first it has to say what it is");
    }
    let said = step(&mut a, GuideAction::Ask);
    assert_eq!((said.state, said.unread), (GuideState::Done, Some(Vec::new())));
    let old = said.light.unwrap();
    assert!(old.exact && old.effect.mode == 67);
    let backup = step(&mut a, GuideAction::Backup);
    assert!(backup.backup.is_some() && backup.drawing.is_some_and(|d| d.keys.len() == 82));
    assert_eq!(writes(&sim), 0);
    // It has told where its keys are, and its effects.
    look(&mut a);
    let k = info(&a);
    assert_eq!((k.key_count, k.geometry.unwrap().keys.len(), k.own_effects.unwrap().len()), (82, 82, 21));
    assert!(k.own_colors.is_some_and(|row| row.change && row.colors.len() == 7));

    let restores = |a: &mut Actor| {
        look(a);
        info(a).trial.unwrap().open.contains(&UnlockStep::Restore)
    };
    assert!(!restores(&mut a), "nothing was ever saved on it");
    for action in [GuideAction::KeyBack, GuideAction::MacroBack, GuideAction::PaintBack] {
        assert_eq!(step(&mut a, action).state, GuideState::NotNow, "nothing to put back");
    }
    assert_eq!(step(&mut a, GuideAction::LightSame).light.unwrap(), old);
    assert!(restores(&mut a), "a backup, and a save that read back");
    assert_eq!(step(&mut a, GuideAction::LightDimmer).light.unwrap().change, LightChange::Dimmer);
    assert_eq!(step(&mut a, GuideAction::LightOther).light.unwrap().effect.mode, 68);
    assert_eq!(step(&mut a, GuideAction::LightBack).light.unwrap(), old);
    assert_eq!(step(&mut a, GuideAction::Compare).state, GuideState::Done);
    // The cable out and in: nobody asks it anything before the guide does.
    show_step(&mut a, None);
    plug(&mut a, false);
    let sent = asked(&sim);
    plug(&mut a, true);
    assert_eq!(asked(&sim), sent);
    assert_eq!(step(&mut a, GuideAction::Ask).state, GuideState::Done);
    assert_eq!(step(&mut a, GuideAction::AfterReplug).light.unwrap(), old);
    for action in [
        GuideAction::KeyChange,
        GuideAction::KeyBack,
        GuideAction::MacroPut,
        GuideAction::MacroBack,
        GuideAction::PaintEsc,
        GuideAction::PaintBack,
    ] {
        let name = action.name();
        assert_eq!(step(&mut a, action).state, GuideState::Done, "{name}");
    }
    assert_eq!(step(&mut a, GuideAction::KeyBack).state, GuideState::Done, "once more, if it didn't come back");
    for action in [GuideAction::LiveShow, GuideAction::LightSteady] {
        let sent = writes(&sim);
        show_step(&mut a, action.step());
        let key = a.trial_key().unwrap();
        let (tx, rx) = mpsc::channel();
        a.handle(Request::GuideStep { key, action, reply: tx });
        a.run_guide();
        assert!(!matches!(rx.try_recv(), Ok(Ok(GuideAnswer { state: GuideState::Done, .. }))));
        assert_eq!(writes(&sim), sent);
    }
    // "Worked" counts only when what the step changed is back.
    for (put, back, way) in [
        (GuideAction::MacroPut, GuideAction::MacroBack, UnlockStep::Macros),
        (GuideAction::LightOther, GuideAction::LightBack, UnlockStep::Effect),
    ] {
        step(&mut a, put);
        let key = a.trial_key().unwrap();
        let e = a.trial_answer(&key, way, StepAnswer::Worked).unwrap_err();
        assert!(e.starts_with("what this step changed is not back yet"), "{e}");
        step(&mut a, back);
    }
    assert_eq!(stop(&mut a).state, GuideState::Done);
    assert_eq!(held(&sim), before);

    worked(&mut a, &[UnlockStep::Effect, UnlockStep::Keymap, UnlockStep::PerKey]);
    look(&mut a);
    worked(&mut a, &[UnlockStep::Macros]);
    // Nothing goes on its own now either, but the question what the keys
    // show, while a page shows it.
    let (sent, written) = (asked(&sim), writes(&sim));
    for _ in 0..3 {
        look(&mut a);
    }
    assert_eq!(asked(&sim), sent);
    a.send_mirror();
    assert_eq!((asked(&sim), writes(&sim)), (sent + 9, written));
    save(&mut a, 70).unwrap();
    assert_eq!(sim.state().profile().areas[0].base[1], 6);
    assert!(save(&mut a, 5).is_err(), "another family's number");
}

/// As for the others: as soon as no step shows, what it changed is put back,
/// also after the app went down or the cable came out.
#[test]
fn a_guide_that_is_gone_leaves_nothing_behind() {
    for end in ["closed", "down", "cable"] {
        let dir = TempDir::new("guided-spark-gone");
        let (mut a, sim) = backed_up(&dir);
        let before = held(&sim);
        for action in [GuideAction::LightOther, GuideAction::PaintEsc, GuideAction::KeyChange, GuideAction::MacroPut] {
            assert_eq!(step(&mut a, action).state, GuideState::Done);
        }
        assert_ne!(held(&sim), before);
        match end {
            "closed" => {
                show_step(&mut a, None);
                look(&mut a);
            }
            "down" => a = started_again(a, &dir),
            _ => {
                show_step(&mut a, None);
                plug(&mut a, false);
                plug(&mut a, true);
            }
        }
        assert_eq!(held(&sim), before, "{end}");
        let sent = writes(&sim);
        look(&mut a);
        assert_eq!(writes(&sim), sent, "{end}: and no more than that");
    }
}

#[test]
fn a_changed_magnetic_setting_closes_it_for_good() {
    let dir = TempDir::new("guided-spark-magnetic");
    let (mut a, sim) = backed_up(&dir);
    sim.state().faults.touched = Some(30);
    assert_eq!(step(&mut a, GuideAction::OwnChange).state, GuideState::NotNow, "nothing to clear up");
    let answer = step(&mut a, GuideAction::LightOther);
    assert_eq!((answer.state, answer.why), (GuideState::Stopped, Some(StopReason::MagneticChanged)));
    assert_eq!((answer.locked, answer.stays), (Some(crate::guide::GuideLock::ForGood), Some(vec![UnlockStep::Effect])));
    sim.state().faults.touched = None;
    // The pages say why, and not that the cable would help.
    let why = save(&mut a, 70).unwrap_err();
    assert!(why.contains("magnetic settings"), "{why}");
    let sent = writes(&sim);
    assert_eq!(stop(&mut a).state, GuideState::Stopped);
    show_step(&mut a, None);
    look(&mut a);
    plug(&mut a, false);
    plug(&mut a, true);
    for action in [GuideAction::Ask, GuideAction::LightBack] {
        assert_ne!(step(&mut a, action).state, GuideState::Done);
    }
    let mut a = started_again(a, &dir);
    let asked = step(&mut a, GuideAction::Ask);
    assert_eq!((asked.why, asked.stays), (Some(StopReason::MagneticChanged), Some(vec![UnlockStep::Effect])));
    assert_eq!(writes(&sim), sent);
    show_step(&mut a, None);
    look(&mut a);
    assert!(!info(&a).trial.unwrap().open.contains(&UnlockStep::Restore), "nothing is written there any more");

    // Its owner made the difference, or it is another keyboard: with no guide
    // open either.
    let said = step(&mut a, GuideAction::OwnChange);
    assert!(said.state == GuideState::Done && said.backup.is_some());
    assert_eq!(writes(&sim), sent);
    look(&mut a);
    assert_eq!(sim.state().profile().areas[0].base, [1, 3, 80, 50, 0, 0], "what the guide left goes back");
    assert!(info(&a).aa_status.unwrap().read_only.is_none());
    assert_eq!(step(&mut a, GuideAction::LightSame).state, GuideState::Done);
    look(&mut a);
    assert!(info(&a).trial.unwrap().open.contains(&UnlockStep::Restore));
    assert_eq!(step(&mut a, GuideAction::LightOther).state, GuideState::Done);
}

/// A switched profile is named, in the answer and for as long as something
/// waits for it.
#[test]
fn what_waits_for_another_profile_says_which() {
    let dir = TempDir::new("guided-spark-profile");
    let (mut a, sim) = backed_up(&dir);
    let before = held(&sim);
    step(&mut a, GuideAction::LightOther);
    sim.state().switch_profile(1);
    let answer = step(&mut a, GuideAction::LightBack);
    assert_eq!((answer.why, answer.profile), (Some(StopReason::SettingsChanged), Some(0)));
    plug(&mut a, false);
    plug(&mut a, true);
    step(&mut a, GuideAction::Ask);
    show_step(&mut a, None);
    look(&mut a);
    let k = info(&a);
    assert_eq!((k.put_back_waits, k.put_back_profile), (Some(vec![UnlockStep::Effect]), Some(0)));
    sim.state().switch_profile(0);
    step(&mut a, GuideAction::Ask);
    step(&mut a, GuideAction::LightBack);
    look(&mut a);
    let k = info(&a);
    assert_eq!((k.put_back_waits, k.put_back_profile), (None, None));
    assert_eq!(held(&sim), before);
}

#[test]
fn what_is_put_back_waits_for_what_a_save_waits_for() {
    // AJAZZ's music program is for Shinetek's keyboards alone.
    for (name, block) in BLOCKS.into_iter().filter(|(name, _)| !name.contains("music")) {
        let dir = TempDir::new("guided-spark-blocked");
        let (mut a, sim) = backed_up(&dir);
        let before = held(&sim);
        step(&mut a, GuideAction::LightOther);
        block(&mut a);
        let sent = writes(&sim);
        let key = a.trial_key().unwrap();
        assert!(call(&mut a, |reply| Request::GuideStop { key, reply }).is_err(), "{name}");
        show_step(&mut a, None);
        assert!(a.driver_due().is_some(), "{name}");
        a.run_driver_due();
        assert_eq!(writes(&sim), sent, "{name}");
        a.enumerate();
        assert_eq!(info(&a).put_back_waits, Some(vec![UnlockStep::Effect]), "{name}");
        unblock(&mut a);
        later(&mut a);
        assert_eq!(held(&sim), before, "{name}");
        assert!(a.driver_due().is_none() && info(&a).put_back_waits.is_none(), "{name}");
    }
}

/// The next tries of the driver's are due at once, and the run loop goes on.
fn soon(a: &mut Actor) {
    if let Some(Driver::Spark(d)) = a.command.as_mut().map(|c| &mut c.driver) {
        d.rested();
    }
    (a.channel_failed, a.driver_rest_until) = (None, None);
    look(a);
}

/// What is put back and never reads back, or breaks the channel each time, is
/// sent three times on one connection. A try that sends nothing is none.
#[test]
fn what_never_comes_back_is_sent_three_times() {
    for breaks in [false, true] {
        let dir = TempDir::new("guided-spark-never");
        let (mut a, sim) = backed_up(&dir);
        let before = held(&sim);
        step(&mut a, GuideAction::LightOther);
        show_step(&mut a, None);
        // Another profile is on for a while: nothing is sent.
        sim.state().switch_profile(1);
        let sent = writes(&sim);
        for _ in 0..5 {
            soon(&mut a);
        }
        assert_eq!(writes(&sim), sent);
        assert_eq!(info(&a).put_back_replug, None);
        sim.state().switch_profile(0);

        let tries = |a: &mut Actor| {
            let mut tries = 0;
            for _ in 0..8 {
                sim.state().faults = Default::default();
                sim.state().faults.ignore_writes = true;
                sim.state().faults.gone_after_write = breaks;
                let sent = writes(&sim);
                // Opened again in one look, sent in the other.
                soon(a);
                tries += usize::from(writes(&sim) > sent);
            }
            sim.state().faults = Default::default();
            soon(a);
            tries
        };
        assert_eq!(tries(&mut a), 3, "breaks {breaks}");
        let k = info(&a);
        assert_eq!((k.put_back_waits, k.put_back_replug), (Some(vec![UnlockStep::Effect]), Some(true)), "{breaks}");
        plug(&mut a, false);
        sim.state().faults.ignore_writes = true;
        plug(&mut a, true);
        assert_eq!(1 + tries(&mut a), 3, "breaks {breaks}: three more after the cable was out");
        plug(&mut a, false);
        plug(&mut a, true);
        soon(&mut a);
        assert_eq!(held(&sim), before, "breaks {breaks}");
        let k = info(&a);
        assert_eq!((k.put_back_waits, k.put_back_replug), (None, None), "{breaks}");
    }
}

/// Its USB descriptor says the same version after an update of its firmware:
/// what worked before is asked about again, and no save goes.
#[test]
fn another_firmware_asks_again() {
    let dir = TempDir::new("guided-spark-firmware");
    let (mut a, sim) = backed_up(&dir);
    worked(&mut a, &[UnlockStep::Effect]);
    save(&mut a, 65).unwrap();
    plug(&mut a, false);
    plug(&mut a, true);
    save(&mut a, 66).unwrap();
    let open = |a: &mut Actor| {
        look(a);
        info(a).trial.unwrap().open
    };
    assert!(open(&mut a).contains(&UnlockStep::Effect), "the same one");

    sim.state().firmware = [1, 3, 0, 0];
    let sent = writes(&sim);
    let mut a = started_again(a, &dir);
    assert_eq!(save(&mut a, 65).unwrap_err(), WriteBlock::Untested(UnlockStep::Effect).to_string());
    assert_eq!(save(&mut a, 65).unwrap_err(), WriteBlock::Untested(UnlockStep::Effect).to_string());
    assert_eq!(writes(&sim), sent);
    assert!(open(&mut a).is_empty());
    // Its owner goes through the guide once more, and that counts.
    for action in [GuideAction::Ask, GuideAction::Backup] {
        assert_eq!(step(&mut a, action).state, GuideState::Done);
    }
    worked(&mut a, &[UnlockStep::Effect]);
    let mut a = started_again(a, &dir);
    save(&mut a, 65).unwrap();
}

/// What the guide had changed before such an update can't go back: the note is
/// dropped, and the guide can take a backup again.
#[test]
fn another_firmware_ends_what_the_guide_had_open() {
    let dir = TempDir::new("guided-spark-firmware-note");
    let (mut a, sim) = backed_up(&dir);
    step(&mut a, GuideAction::LightOther);
    sim.state().firmware = [1, 3, 0, 0];
    let sent = writes(&sim);
    let mut a = started_again(a, &dir);
    soon(&mut a);
    assert_eq!(writes(&sim), sent);
    assert!(a.driver_due().is_none() && info(&a).put_back_waits.is_none());
    for action in [GuideAction::Ask, GuideAction::Backup, GuideAction::LightSame] {
        assert_eq!(step(&mut a, action).state, GuideState::Done);
    }
}

/// A pause holds back what it is about, and nothing else.
#[test]
fn a_pause_of_macros_holds_back_the_macro_alone() {
    for (action, waits) in [(GuideAction::LightOther, false), (GuideAction::MacroPut, true)] {
        let dir = TempDir::new("guided-spark-pause");
        let (mut a, sim) = backed_up(&dir);
        let before = held(&sim);
        step(&mut a, action.clone());
        crate::remote::PAUSED.set(Some(FeatureId::Macros));
        show_step(&mut a, None);
        look(&mut a);
        assert_eq!(held(&sim) != before, waits, "{action:?}");
        unblock(&mut a);
        later(&mut a);
        assert_eq!(held(&sim), before, "{action:?}");
    }
}

/// A real one is asked nothing before its owner starts the guide, and isn't
/// even opened: that would read all of it. Then the guide's steps go.
#[test]
fn a_real_one_waits_for_its_owner() {
    for name in ["sparklink-ak820v2", "sparklink-ak980max"] {
        let dir = TempDir::new("guided-spark-real");
        let mut board = SimBoard::new(name, "").unwrap();
        board.real = true;
        let Some(Kind::Spark(sim, _)) = board.kind() else { panic!("{name} is not one of them") };
        let (sim, opened) = (sim.clone(), board.opened.clone());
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
            assert!(call(&mut a, Request::RemoveKeyColors).is_err(), "{name}, {way:?}: colours off");
        }
        show_step(&mut a, None);
        pages_are_refused(&mut a, name);
        assert!(call(&mut a, Request::RemoveKeyColors).is_err(), "{name}: colours off");
        call(&mut a, Request::PutBack).unwrap();
        assert_eq!((asked(&sim), opened.load(Ordering::SeqCst)), (0, 0), "{name}");

        let before = held(&sim);
        for action in [GuideAction::Ask, GuideAction::Backup, GuideAction::LightSame] {
            assert_eq!(step(&mut a, action.clone()).state, GuideState::Done, "{name}: {action:?}");
            assert_eq!(held(&sim), before, "{name}: {action:?} changes nothing");
        }
        assert_eq!(step(&mut a, GuideAction::LightOther).state, GuideState::Done, "{name}");
        assert_ne!(held(&sim), before, "{name}");
        assert_eq!(step(&mut a, GuideAction::LightBack).state, GuideState::Done, "{name}");
        assert_eq!(held(&sim), before, "{name}");
    }
}
