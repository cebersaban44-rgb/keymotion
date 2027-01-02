use super::*;
use crate::aa::tests::TempDir;
use crate::driver::{Driver, OpenTarget, Ports};
use crate::keyboard_backups::{list, load, KeyboardBackup, Reason};
use kb_core::spark::sim::Sim;
use kb_devices::Protocol;
use std::path::Path;
use std::time::Duration;

const USB: UsbIdentity = UsbIdentity { vid: 0x1CA6, pid: 0x5405, release: 0x0100 };
/// `A` in the simulated drawing.
const A: usize = 64;

fn driver(sim: &Sim, dir: Option<&Path>) -> SparkDriver {
    let target = Target { record_id: "ak980-max.spark".into(), usb: USB, data_dir: dir.map(Path::to_path_buf) };
    let mut d = SparkDriver::new(sim.open().unwrap(), target);
    d.connect();
    d
}

fn backups_in(dir: &TempDir) -> Vec<(String, KeyboardBackup<SparkSnapshot>)> {
    list(&backups::dir(&dir.0))
}

fn reasons(dir: &TempDir) -> Vec<Reason> {
    backups_in(dir).into_iter().map(|(_, b)| b.reason).collect()
}

/// As AJAZZ's program does it, without us.
fn change_key(sim: &Sim, code: u16) {
    sim.state().profile_mut().keys[0][A] = code;
}

fn key(sim: &Sim) -> u16 {
    sim.state().profile().keys[0][A]
}

fn writes(sim: &Sim) -> usize {
    sim.state().requests.iter().filter(|r| matches!(r[..2], [5, 2 | 4] | [3, 4] | [7, 2 | 4])).count()
}

#[test]
fn opening_reads_everything_and_backs_it_up_once() {
    let (sim, dir) = (Sim::ak980_max(), TempDir::new("spark-open"));
    let d = driver(&sim, Some(&dir.0));
    assert_eq!(d.read_only(), None);
    let all = backups_in(&dir);
    assert_eq!(all.len(), 1);
    let (file, backup) = &all[0];
    assert_eq!(d.status().backup.as_ref(), Some(file));
    assert!(file.starts_with("spark-5405-0100-"), "{file}");
    assert_eq!((backup.reason, backup.vid), (Reason::FirstConnect, Some(0x1CA6)));
    assert_eq!(Some(&backup.snapshot), d.snapshot());
    assert_eq!(writes(&sim), 0);

    // The same keyboard again: nothing new to keep.
    assert_eq!(driver(&sim, Some(&dir.0)).status().backup.as_ref(), Some(file));
    assert_eq!(backups_in(&dir).len(), 1);
    // Another program changed a key meanwhile: kept before anything could be
    // written over it; the first backup stays the one offered.
    change_key(&sim, 0x05);
    assert_eq!(driver(&sim, Some(&dir.0)).status().backup.as_ref(), Some(file));
    assert_eq!(reasons(&dir), [Reason::FirstConnect, Reason::Changed]);
    // The effect alone is no reason: the keyboard's own keys change it.
    sim.state().profile_mut().areas[0].base[1] = 7;
    driver(&sim, Some(&dir.0));
    assert_eq!(backups_in(&dir).len(), 2);
    // Its eight colours are: only a program changes those.
    sim.state().profile_mut().areas[0].palette[9] ^= 0xFF;
    driver(&sim, Some(&dir.0));
    assert_eq!(backups_in(&dir).len(), 3);
}

#[test]
fn each_profile_has_a_backup_of_its_own() {
    let (sim, dir) = (Sim::ak980_max(), TempDir::new("spark-profiles"));
    let mut d = driver(&sim, Some(&dir.0));
    let first = backups_in(&dir)[0].clone();
    change_key(&sim, 0x05);
    // The owner switches the profile on the keyboard: it is read again and
    // kept before the next write, and the other profile's backup doesn't go
    // into this one.
    sim.state().switch_profile(2);
    let refused = d.restore(&first.1.snapshot, Some(first.0.as_str())).unwrap_err().to_string();
    assert!(refused.contains("profile 3") && refused.contains("profile 1"), "{refused}");
    assert_eq!(d.snapshot().unwrap().profile, 2);
    assert_eq!(reasons(&dir), [Reason::FirstConnect, Reason::FirstConnect]);
    assert_eq!(writes(&sim), 0);
    // Back on the first, it goes.
    sim.state().switch_profile(0);
    assert_eq!(d.restore(&first.1.snapshot, Some(first.0.as_str())).unwrap().keys, 1);
    assert_eq!(key(&sim), 0x04);
}

#[test]
fn a_restore_backs_up_first_and_reads_what_it_left() {
    let (sim, dir) = (Sim::ak980_max(), TempDir::new("spark-restore"));
    let first = {
        driver(&sim, Some(&dir.0));
        backups_in(&dir)[0].clone()
    };
    change_key(&sim, 0x05);
    sim.state().profile_mut().areas[0].base = [1, 9, 20, 30, 1, 2];
    let mut d = driver(&sim, Some(&dir.0));
    let back = d.restore(&first.1.snapshot, Some(first.0.as_str())).unwrap();
    assert_eq!((back.keys, back.lights.len(), back.macros.len()), (1, 1, 0));
    assert_eq!(d.snapshot(), Some(&first.1.snapshot), "read again after the save");
    assert!(d.status().read_back.restore.is_some() && d.status().read_back.keymap.is_none());
    assert_eq!(reasons(&dir), [Reason::FirstConnect, Reason::Changed, Reason::BeforeRestore]);
    // What the restore left is Keymotion's own doing: no new backup for it.
    driver(&sim, Some(&dir.0));
    assert_eq!(backups_in(&dir).len(), 3);
    // Never more than five, and the first is always there.
    for code in 0x06..0x0E {
        change_key(&sim, code);
        d.restore(&first.1.snapshot, Some(first.0.as_str())).unwrap();
    }
    let kept = backups_in(&dir);
    assert_eq!((kept.len(), &kept[0].0), (backups::KEPT, &first.0));
}

#[test]
fn a_changed_magnetic_setting_locks_the_keyboard_for_good() {
    let (sim, dir) = (Sim::ak980_max(), TempDir::new("spark-lock"));
    let mut d = driver(&sim, Some(&dir.0));
    let first = backups_in(&dir)[0].clone();
    change_key(&sim, 0x05);
    sim.state().faults.touched = Some(30);
    assert!(
        matches!(d.restore(&first.1.snapshot, None), Err(Error::Spark(SparkError::MagneticChanged(k))) if k == [30])
    );
    assert_eq!(d.read_only(), Some(ReadOnly::MagneticChanged(1)));
    assert!(matches!(d.status().read_only, Some(ReadOnlyReason::MagneticChanged { keys: 1 })));
    let n = writes(&sim);
    change_key(&sim, 0x06);
    assert!(matches!(d.restore(&first.1.snapshot, None), Err(Error::Refused(_))));
    // After a restart of the app too, on this model only.
    let mut again = driver(&sim, Some(&dir.0));
    assert!(again.restore(&first.1.snapshot, None).is_err());
    assert_eq!((again.next_due(), writes(&sim)), (None, n));
    let other = Sim::ak820_v2();
    let target = Target {
        record_id: "ak820-v2.spark".into(),
        usb: UsbIdentity { pid: 0x090E, ..USB },
        data_dir: Some(dir.0.clone()),
    };
    let mut d = SparkDriver::new(other.open().unwrap(), target);
    d.connect();
    assert_eq!(d.read_only(), None);
}

#[test]
fn a_save_the_cable_cut_off_is_compared_before_anything_else_is_written() {
    for touched in [None, Some(30)] {
        let (sim, dir) = (Sim::ak980_max(), TempDir::new("spark-unproven"));
        let mut d = driver(&sim, Some(&dir.0));
        let first = backups_in(&dir)[0].clone();
        change_key(&sim, 0x05);
        {
            let mut st = sim.state();
            st.faults.gone_after_write = true;
            st.faults.touched = touched;
        }
        let e = d.restore(&first.1.snapshot, None).unwrap_err();
        assert!(matches!(e, Error::Spark(SparkError::Unproven(_))), "{e}");
        assert!(d.take_reopen().is_some(), "the channel is broken");
        drop(d);

        // The app was closed and the owner switched the profile meanwhile.
        sim.state().faults = Default::default();
        sim.state().switch_profile(1);
        let n = writes(&sim);
        let mut d = driver(&sim, Some(&dir.0));
        assert_eq!(d.read_only(), Some(ReadOnly::Unproven(0)));
        assert!(matches!(d.status().read_only, Some(ReadOnlyReason::Unproven { profile: 0 })));
        assert!(matches!(d.restore(&first.1.snapshot, None), Err(Error::Refused(_))));
        assert!(d.next_due().is_some_and(|t| t > Instant::now() + Duration::from_secs(20)));
        assert_eq!(writes(&sim), n);

        // Back on the profile the save went to.
        sim.state().switch_profile(0);
        d.read_at = Instant::now().checked_sub(REREAD_EVERY);
        d.run_due().unwrap();
        // A difference found only now is no reason to lock it: its owner may
        // have made it meanwhile.
        assert_eq!((d.read_only(), d.next_due()), (None, None), "{touched:?}");
        assert!(kept::closed(&dir.0, USB, d.kb.info().board).unwrap().1.is_none());
        change_key(&sim, 0x06);
        assert_eq!(d.restore(&first.1.snapshot, None).unwrap().keys, 1);
        assert_eq!(driver(&sim, Some(&dir.0)).read_only(), None);
    }
}

#[test]
fn a_profile_switched_right_after_a_save_gets_a_backup_of_its_own() {
    let (sim, dir) = (Sim::ak980_max(), TempDir::new("spark-after"));
    let mut d = driver(&sim, Some(&dir.0));
    d.save(|_, _| {
        sim.state().switch_profile(2);
        Ok(())
    })
    .unwrap();
    assert_eq!(d.snapshot().unwrap().profile, 2);
    let kept: Vec<u8> = backups_in(&dir).iter().map(|(_, b)| b.snapshot.profile).collect();
    assert_eq!(kept, [0, 2]);
    assert_eq!(d.status().backup, backups_in(&dir).last().map(|(name, _)| name.clone()));
}

#[test]
fn every_save_proves_itself() {
    let (sim, dir) = (Sim::ak980_max(), TempDir::new("spark-proofs"));
    let mut d = driver(&sim, Some(&dir.0));
    let proofs = |sim: &Sim| sim.state().requests.iter().filter(|r| r[..4] == [4, 1, 0, 0]).count();
    let mut asked = proofs(&sim);
    // Before it, after it if something went out, and once in the full read
    // that follows.
    for (code, written, questions) in [(0x04, 0, 2), (0x05, 1, 3), (0x06, 1, 3)] {
        let keys = [(A as u8, kb_protocol::spark::keymap::Code(code))].into();
        assert_eq!(d.save(move |kb, s| kb.set_keys(s, &keys)).unwrap(), written);
        assert_eq!(proofs(&sim) - asked, questions, "{code:02X}");
        asked = proofs(&sim);
    }
    assert!(kept::closed(&dir.0, USB, d.kb.info().board).unwrap().1.is_none(), "nothing is open");
}

#[test]
fn what_is_not_read_in_full_is_read_only_and_tried_again() {
    let (sim, dir) = (Sim::ak980_max(), TempDir::new("spark-cut"));
    sim.state().faults.mute_from = Some(100);
    let mut d = driver(&sim, Some(&dir.0));
    assert!(matches!(d.status().read_only, Some(ReadOnlyReason::NotSane { read_failed: true, .. })));
    assert!(backups_in(&dir).is_empty() && d.snapshot().is_none());
    let due = d.next_due().unwrap();
    assert!(due > Instant::now() + Duration::from_secs(20), "not at every turn");
    d.read_at = Instant::now().checked_sub(REREAD_EVERY);
    sim.state().faults.mute_from = None;
    d.run_due().unwrap();
    assert_eq!((d.read_only(), d.next_due(), backups_in(&dir).len()), (None, None, 1));

    // Answers that make no sense: read-only, and not asked again and again.
    let odd = Sim::ak980_max();
    odd.state().profile_mut().areas[0].base[1] = 200;
    let other = TempDir::new("spark-odd");
    let d = driver(&odd, Some(&other.0));
    assert!(matches!(d.status().read_only, Some(ReadOnlyReason::NotSane { read_failed: false, .. })));
    assert!(d.next_due().is_none() && backups_in(&other).is_empty());

    // No place for a backup: no writes.
    let d = driver(&Sim::ak980_max(), None);
    assert!(matches!(d.read_only(), Some(ReadOnly::NoBackup(_))));
}

#[test]
fn a_profile_switched_while_reading_is_read_again_at_once() {
    let (sim, dir) = (Sim::ak980_max(), TempDir::new("spark-switched"));
    sim.state().faults.switched = Some((150, 3));
    let d = driver(&sim, Some(&dir.0));
    assert_eq!((d.read_only(), d.snapshot().unwrap().profile), (None, 3));
}

#[test]
fn a_broken_channel_is_opened_again() {
    let (sim, dir) = (Sim::ak980_max(), TempDir::new("spark-broken"));
    let mut d = driver(&sim, Some(&dir.0));
    let n = sim.state().requests.len();
    sim.state().faults.fail_write = Some(n + 1);
    let backup = d.snapshot().unwrap().clone();
    assert!(d.restore(&backup, None).is_err_and(|e| e.is_transport()));
}

#[test]
fn the_report_names_nobody() {
    let (sim, dir) = (Sim::ak980_max(), TempDir::new("spark-report"));
    sim.state().switch_profile(1);
    let text = driver(&sim, Some(&dir.0)).diagnostics().join("\n");
    assert!(text.contains("1CA6:5405") && text.contains("profile 2 of 4"), "{text}");
    assert!(!text.contains("Oyun") && !text.contains("SERIAL"), "{text}");
    // The name is in the backup, on this computer.
    assert_eq!(backups_in(&dir)[0].1.snapshot.profile_name, "Oyun");
}

#[test]
fn it_is_opened_through_the_ports_and_shows_its_keys() {
    let dir = TempDir::new("spark-ports");
    let board = crate::sim::SimBoard::new("sparklink-ak820v2", "").unwrap();
    let path = board.interfaces().into_iter().find(|i| i.usage_page == 0xFFB0).unwrap().path;
    let ports = Ports::Sim(board);
    let target = OpenTarget {
        protocol: Protocol::SparkLink,
        model: kb_core::aa::sim::Sim::model(),
        record_id: "ak820-v2.spark".into(),
        firmware: Some(0x0100),
        data_dir: Some(dir.0.clone()),
        app_effect: None,
    };
    let mut d = ports.open_command(&path, &target).unwrap();
    assert_eq!((d.protocol(), d.read_only()), (Protocol::SparkLink, None));
    assert_eq!(d.usb().map(|u| (u.vid, u.pid)), Some((0x1CA6, 0x090E)));
    let Driver::Spark(s) = &mut d else { panic!("another family's driver") };
    let keys = s.snapshot().unwrap().keys_there().len();
    assert_eq!(s.mirror_colors().unwrap().len(), keys);
    assert!(ports.open_command("sim:elsewhere", &target).is_err());
    // It shows no live lights.
    assert!(matches!(d.live_frame(Vec::new()), Err(Error::Waits(_))));
}

/// Which keyboards are closed is in two files: one that can't be read closes
/// them all, and stays where it is.
#[test]
fn notes_that_cannot_be_read_close_the_keyboard() {
    for file in ["spark-locked.json", "spark-unproven.json"] {
        for text in ["{", r#"{"version":9,"keyboards":{}}"#] {
            let (sim, dir) = (Sim::ak980_max(), TempDir::new("spark-notes"));
            driver(&sim, Some(&dir.0));
            let first = backups_in(&dir).remove(0).1.snapshot;
            change_key(&sim, 0x05);
            std::fs::write(dir.0.join(file), text).unwrap();
            for _ in 0..2 {
                let mut d = driver(&sim, Some(&dir.0));
                assert_eq!(d.read_only(), Some(ReadOnly::NotesDamaged));
                assert!(matches!(d.restore(&first, None), Err(Error::Refused(_))));
                assert_eq!(std::fs::read_to_string(dir.0.join(file)).unwrap(), text);
            }
            assert_eq!(writes(&sim), 0);
        }
    }
}

#[test]
fn a_damaged_backup_is_none() {
    let (sim, dir) = (Sim::ak980_max(), TempDir::new("spark-damaged"));
    driver(&sim, Some(&dir.0));
    let at = backups::dir(&dir.0);
    let (file, backup) = backups_in(&dir).remove(0);
    let text = std::fs::read_to_string(at.join(&file)).unwrap();
    let steps = text.find("\"keys\"").unwrap();
    let digit = steps + text[steps..].find("14").unwrap();
    let mut other = text.clone();
    other.replace_range(digit..digit + 2, "15");
    let unchecked = text.replace("\"check\"", "\"note\"");
    for damaged in [other, unchecked] {
        assert_ne!(damaged, text);
        std::fs::write(at.join(&file), damaged).unwrap();
        let e = load::<SparkSnapshot>(&at, &file).unwrap_err();
        assert!(e.contains("not what was saved"), "{e}");
        assert!(backups_in(&dir).is_empty());
        // The list says that it is there and can't go back.
        let shown = crate::device::list_keyboard_backups(&at, Some(USB));
        assert_eq!((shown.len(), &shown[0].file), (1, &file));
        assert!(shown[0].damaged && shown[0].matches && shown[0].saved_at_ms == backup.saved_at_ms);
    }
    std::fs::write(at.join(&file), text).unwrap();
    assert_eq!(load::<SparkSnapshot>(&at, &file).unwrap(), backup);
}

/// The hash doesn't go by the order a file, or a library, puts things in.
#[test]
fn a_backups_hash_stays_the_same() {
    let snapshot = serde_json::json!({ "b": 1, "a": { "d": [1, 2], "c": "x" } });
    assert_eq!(backups::check_of(&snapshot), "b8f50fee386dc590ac2097dc5baeecd6");
}

#[test]
fn backups_of_two_families_lie_side_by_side() {
    let (sim, dir) = (Sim::ak980_max(), TempDir::new("spark-two"));
    driver(&sim, Some(&dir.0));
    let at = backups::dir(&dir.0);
    let (file, _) = backups_in(&dir).remove(0);
    assert!(crate::aa::backups::list(&at).is_empty());
    assert!(crate::aa::backups::load(&at, &file).is_err());
    assert!(load::<SparkSnapshot>(&at, "aa-8039-0301-1.json").is_err());
    for bad in ["spark-seen.json", "spark-../x-0100-1.json", "spark-5405-0100-.json", "spark-5405-0100-1.txt"] {
        assert!(load::<SparkSnapshot>(&at, bad).is_err(), "{bad}");
    }
    let shown = crate::device::list_keyboard_backups(&at, Some(USB));
    assert_eq!(shown.len(), 1);
    assert!(shown[0].matches && shown[0].profile == Some(1) && !shown[0].holds_fn);
    assert!(shown[0].holds_magnetic, "kept to compare with, and never put back");
}

const Q: u8 = 43;
const W: u8 = 44;

/// The simulated AK980 MAX with a macro of two keys in slot 2, and one with a
/// mouse button in slot 5.
fn with_macros() -> Sim {
    macros_on(Sim::ak980_max())
}

fn macros_on(sim: Sim) -> Sim {
    {
        let mut st = sim.state();
        let macros = &mut st.profile_mut().macros;
        let held =
            |steps: [[u8; 4]; 2]| kb_core::spark::sim::MacroState { head: [1, 2, 0, 1, 0, 0], steps: steps.to_vec() };
        macros[2] = held([[4, 0, 20, 0x80], [4, 0, 20, 0]]);
        macros[5] = held([[0, 0x41, 20, 0x80], [0, 0x41, 20, 0]]);
    }
    sim
}

mod saves {
    use super::*;
    use crate::aa::{MacroContents, ERR_KEYS_CHANGED, ERR_MACROS_CHANGED};
    use crate::dto::OwnColors;
    use kb_core::keymap::LayerMap;
    use kb_protocol::sonix::keymap::{KeyAction, Layer, MacroPlay, MouseButton};
    use kb_protocol::sonix::macros::{MacroStep, StepKind};
    use kb_protocol::sonix::EffectSettings;

    fn refusal<T: std::fmt::Debug>(r: Result<T, Error>) -> String {
        match r {
            Err(Error::Refused(why)) => why,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn its_effects_have_numbers_of_their_own() {
        let (sim, dir) = (Sim::ak980_max(), TempDir::new("spark-effects"));
        let mut d = driver(&sim, Some(&dir.0));
        let own = d.own_effects().unwrap();
        assert_eq!((own.len(), own[0].mode, own[1].mode, own[20].mode), (21, 0, 64, 83));
        assert!(own[0].colors == OwnColors::None && own[1].colors == OwnColors::Row);
        // The simulator's [1, 3, 80, 50, 0, 0]: effect 3, many colours.
        let now = d.effect_now().unwrap();
        assert_eq!((now.mode, now.rainbow, now.brightness, now.speed, now.direction), (67, true, 4, 3, 0));

        // A new colour takes the place of the first of its eight.
        let new = EffectSettings { mode: 70, color: [1, 2, 3], rainbow: false, brightness: 5, speed: 2, direction: 1 };
        d.apply_effect(&new, None).unwrap();
        let light = || sim.state().profile().areas[0].clone();
        assert_eq!((light().base, &light().palette[4..7]), ([1, 6, 100, 40, 1, 1], &[3, 2, 1][..]));
        assert_eq!(d.effect_now(), Some(new));
        assert!(d.status().read_back.effect.is_some());
        // One it has already is only chosen.
        let before = light().palette;
        d.apply_effect(&EffectSettings { color: [8, 255 - 48, 48], ..new }, None).unwrap();
        assert_eq!((light().base[5], light().palette), (3, before));
        // Off, and the rest stays for the next time.
        d.apply_effect(&EffectSettings { mode: 0, ..new }, None).unwrap();
        assert_eq!(light().base, [0, 6, 100, 40, 1, 3]);
        assert_eq!(d.effect_now().unwrap().mode, 0);

        let n = writes(&sim);
        for other in [1, 11, 63, 84, 127, 200] {
            assert!(refusal(d.apply_effect(&EffectSettings { mode: other, ..new }, None)).contains("no effect"));
        }
        assert_eq!(writes(&sim), n);
    }

    /// "Change this color" is about the square it is pressed for, also where
    /// another has the same color.
    #[test]
    fn a_color_changes_in_its_own_square() {
        let (sim, dir) = (Sim::ak980_max(), TempDir::new("spark-swatches"));
        let mut d = driver(&sim, Some(&dir.0));
        let row = |d: &SparkDriver| d.own_colors().unwrap();
        let first = row(&d);
        assert_eq!((first.colors.len(), first.fades.len(), first.change), (7, 0, true));
        assert_eq!((first.colors[2].as_str(), d.swatch_now()), ("#08cf30", None), "many at once is on");

        let new = EffectSettings { mode: 70, color: [1, 2, 3], rainbow: false, brightness: 5, speed: 2, direction: 1 };
        let mut wanted = first.colors.clone();
        for n in [3, 5] {
            d.apply_effect(&new, Some(n)).unwrap();
            wanted[usize::from(n) - 1] = "#010203".into();
            assert_eq!((row(&d).colors, d.swatch_now()), (wanted.clone(), Some(n)));
        }
        d.apply_effect(&EffectSettings { color: [9, 9, 9], ..new }, Some(5)).unwrap();
        wanted[4] = "#090909".into();
        assert_eq!((row(&d).colors, d.swatch_now()), (wanted.clone(), Some(5)), "the third keeps it");
        // Chosen without a change, and many at once.
        d.apply_effect(&new, Some(3)).unwrap();
        assert_eq!((row(&d).colors, d.swatch_now()), (wanted.clone(), Some(3)));
        d.apply_effect(&EffectSettings { rainbow: true, ..new }, None).unwrap();
        assert_eq!((row(&d).colors, d.swatch_now()), (wanted, None));

        // AJAZZ's program changes the third meanwhile: who chose only the
        // brightness doesn't get the old color back. Another color does come.
        sim.state().profile_mut().areas[0].palette[12..15].copy_from_slice(&[7, 7, 7]);
        d.apply_effect(&EffectSettings { brightness: 2, ..new }, Some(3)).unwrap();
        assert_eq!((row(&d).colors[2].as_str(), d.swatch_now()), ("#070707", Some(3)));
        d.apply_effect(&new, Some(3)).unwrap();
        assert_eq!((row(&d).colors[2].as_str(), d.swatch_now()), ("#010203", Some(3)));

        let n = writes(&sim);
        for none in [0, 8] {
            assert!(refusal(d.apply_effect(&new, Some(none))).contains("no color"));
        }
        assert_eq!(writes(&sim), n);
    }

    #[test]
    fn keys_follow_the_page_and_the_page_follows_the_keyboard() {
        let (sim, dir) = (with_macros(), TempDir::new("spark-keymap"));
        let mut d = driver(&sim, Some(&dir.0));
        let factory = d.contents().unwrap();
        assert!(factory.base.actions.is_empty() && factory.base.fixed.is_empty());
        assert_eq!(factory.base.builtin.len(), 1, "the Fn key");
        assert!(factory.fn_layer.builtin.is_empty(), "nothing of the Fn layer is shown");

        let held = KeyAction::Macro { slot: 2, play: MacroPlay::WhileHeld };
        let map = LayerMap::from([(Q, KeyAction::key(0x05)), (W, held), (A as u8, KeyAction::Consumer(0xE9))]);
        assert_eq!(d.apply_keymap_from(Layer::Base, &map, Some(&factory.keys_source)).unwrap(), 0);
        let code = |cell: u8| sim.state().profile().keys[0][usize::from(cell)];
        assert_eq!([code(Q), code(W), key(&sim)], [0x0005, 0xF502, 0x20E9]);
        assert_eq!(sim.state().profile().macros[2].head, [1, 2, 0, 0xFF, 0xFF, 4], "how it plays is the macro's");
        let now = d.contents().unwrap();
        assert_eq!(now.base.actions, map);
        assert_ne!((&now.keys_source, &now.fingerprint), (&factory.keys_source, &factory.fingerprint));

        // Against what it no longer holds: nothing is written.
        let n = writes(&sim);
        let stale = d.apply_keymap_from(Layer::Base, &LayerMap::new(), Some(&factory.keys_source));
        assert_eq!(refusal(stale), ERR_KEYS_CHANGED);
        // What it can't do.
        for odd in [
            LayerMap::from([(Q, held), (W, KeyAction::Macro { slot: 2, play: MacroPlay::Once })]),
            LayerMap::from([(Q, KeyAction::Macro { slot: 2, play: MacroPlay::Toggle })]),
            LayerMap::from([(Q, KeyAction::Mouse(MouseButton::DoubleClick))]),
        ] {
            refusal(d.apply_keymap_from(Layer::Base, &odd, None));
        }
        // F13, and a media key its maker's page doesn't offer: the guard.
        for odd in [KeyAction::key(0x68), KeyAction::Consumer(0x0224)] {
            let r = d.apply_keymap_from(Layer::Base, &LayerMap::from([(Q, odd)]), None);
            assert!(matches!(r, Err(Error::Spark(SparkError::Blocked(_)))), "{r:?}");
        }
        refusal(d.apply_keymap_from(Layer::Fn, &map, None));
        assert_eq!(d.apply_keymap_from(Layer::Fn, &LayerMap::new(), None).unwrap(), 0);
        assert_eq!(writes(&sim), n);

        // And back: no key in the map is every key as the factory made it.
        d.apply_keymap_from(Layer::Base, &LayerMap::new(), Some(&now.keys_source)).unwrap();
        assert_eq!([code(Q), code(W), key(&sim)], [0x14, 0x1A, 0x04]);
        assert!(d.contents().unwrap().base.actions.is_empty());
    }

    #[test]
    fn a_key_the_app_cannot_show_keeps_what_it_does() {
        let (sim, dir) = (Sim::ak980_max(), TempDir::new("spark-fixed"));
        {
            let mut st = sim.state();
            let p = st.profile_mut();
            p.keys[0][usize::from(Q)] = 0x5001;
            p.advanced[usize::from(W)][0] = 6;
        }
        let mut d = driver(&sim, Some(&dir.0));
        assert_eq!(d.contents().unwrap().base.fixed, [Q, W]);
        let map =
            LayerMap::from([(Q, KeyAction::key(0x05)), (W, KeyAction::key(0x05)), (A as u8, KeyAction::key(0x05))]);
        assert_eq!(d.apply_keymap_from(Layer::Base, &map, None).unwrap(), 2, "kept");
        assert_eq!((key(&sim), sim.state().profile().keys[0][usize::from(Q)]), (0x05, 0x5001));
    }

    #[test]
    fn macros_are_replaced_but_for_those_the_app_cannot_express() {
        let (sim, dir) = (with_macros(), TempDir::new("spark-macros"));
        let mut d = driver(&sim, Some(&dir.0));
        let press = |code, ms| [StepKind::KeyDown, StepKind::KeyUp].map(|k| MacroStep::new(k, code, ms)).to_vec();
        let held = d.contents().unwrap();
        assert_eq!(held.macros.len(), 16);
        assert_eq!((&held.macros[2], &held.macros[5]), (&MacroContents::Steps(press(4, 20)), &MacroContents::Fixed(2)));

        // Slot 0 is new, slot 2 goes, slot 5 stays although it isn't named.
        let slots = vec![press(9, 30)];
        d.write_macros_from(&slots, Some(&held.macros_source)).unwrap();
        let now = d.contents().unwrap();
        assert_eq!((&now.macros[0], &now.macros[2]), (&MacroContents::Steps(press(9, 30)), &MacroContents::Empty));
        assert_eq!(now.macros[5], MacroContents::Fixed(2));
        assert_eq!(sim.state().profile().macros[0].head, [1, 2, 0, 1, 0, 0], "once, for a start");

        let n = writes(&sim);
        assert_eq!(refusal(d.write_macros_from(&slots, Some(&held.macros_source))), ERR_MACROS_CHANGED);
        let over = [vec![Vec::new(); 5], vec![press(4, 20)]].concat();
        assert!(refusal(d.write_macros_from(&over, None)).contains("another program"));
        let far = [vec![Vec::new(); 16], vec![press(4, 20)]].concat();
        assert!(refusal(d.write_macros_from(&far, None)).contains("16 macros"));
        let click = vec![vec![MacroStep::new(StepKind::MouseDown, 1, 20), MacroStep::new(StepKind::MouseUp, 1, 20)]];
        refusal(d.write_macros_from(&click, None));
        // Every key that goes down comes up again.
        let down = vec![press(9, 30), vec![MacroStep::new(StepKind::KeyDown, 4, 20)]];
        assert!(d.write_macros_from(&down, None).unwrap_err().to_string().contains("ends with a key held down"));
        // The same again: nothing to write.
        d.write_macros_from(&slots, None).unwrap();
        assert_eq!(writes(&sim), n);

        // Taken out while a key plays it, and another one in its place.
        d.apply_keymap_from(
            Layer::Base,
            &LayerMap::from([(Q, KeyAction::Macro { slot: 0, play: MacroPlay::Once })]),
            None,
        )
        .unwrap();
        d.write_macros_from(&[], None).unwrap();
        let now = d.contents().unwrap();
        assert_eq!(now.macros[0], MacroContents::Empty);
        assert!(now.base.actions.is_empty(), "the page says that its keys go back to default");
        d.write_macros_from(&[press(5, 30)], None).unwrap();
        assert_eq!(d.contents().unwrap().macros[0], MacroContents::Steps(press(5, 30)));
    }

    #[test]
    fn keys_get_colours_of_their_own_and_lose_them_with_the_next_effect() {
        let (sim, dir) = (Sim::ak980_max(), TempDir::new("spark-painted"));
        let mut d = driver(&sim, Some(&dir.0));
        let keys = d.snapshot().unwrap().real_keys();
        d.apply_per_key(vec![(Q, [1, 2, 3]), (20, [9, 9, 9])], 2).unwrap();
        let painted = |sim: &Sim| sim.state().profile().areas[0].painted.clone();
        let now = painted(&sim);
        assert_eq!((now[usize::from(Q)], now[usize::from(W)], now[20]), (Some([3, 2, 1]), Some([0; 3]), None));
        assert_eq!(now.iter().flatten().count(), keys.len(), "a key without a colour is dark");
        assert_eq!(sim.state().profile().areas[0].base, [1, 3, 40, 50, 0, 0], "and the effect is as bright as asked");
        assert!(d.status().read_back.per_key.is_some());

        // Another design, also after the app was closed.
        drop(d);
        let mut d = driver(&sim, Some(&dir.0));
        d.apply_per_key(vec![(W, [5, 5, 5])], 5).unwrap();
        assert_eq!(painted(&sim)[usize::from(Q)], Some([0; 3]));
        // The first backup has no painted keys.
        let first = backups_in(&dir).remove(0).1.snapshot;
        d.restore(&first, None).unwrap();
        assert!(painted(&sim).iter().all(Option::is_none));
        assert_eq!(sim.state().profile().areas[0].base, [1, 3, 80, 50, 0, 0]);
        d.apply_per_key(vec![(W, [5, 5, 5])], 5).unwrap();
        let effect = EffectSettings { mode: 70, color: [0; 3], rainbow: true, brightness: 5, speed: 2, direction: 0 };
        d.apply_effect(&effect, None).unwrap();
        assert!(painted(&sim).iter().all(Option::is_none), "the design would hide the effect");
        assert_eq!(sim.state().profile().areas[0].base[1], 6);
    }

    /// Keymotion's design, and then AJAZZ's program gives one of its keys
    /// another colour; or the app is new on this computer.
    #[test]
    fn a_design_changed_elsewhere_or_from_elsewhere_goes_only_when_asked() {
        for new_here in [false, true] {
            let (sim, dir) = (Sim::ak980_max(), TempDir::new("spark-painted-since"));
            let mut d = driver(&sim, Some(&dir.0));
            d.apply_per_key(vec![(Q, [10, 200, 30]), (W, [90, 90, 90])], 5).unwrap();
            assert!(!d.status().painted_elsewhere);
            drop(d);
            if new_here {
                std::fs::remove_file(dir.0.join("spark-painted.json")).unwrap();
            } else {
                // `B G R`: all of it darker is the same design still.
                for cell in sim.state().profile_mut().areas[0].painted.iter_mut().flatten() {
                    *cell = cell.map(|c| c / 2);
                }
                assert!(!driver(&sim, Some(&dir.0)).status().painted_elsewhere);
                sim.state().profile_mut().areas[0].painted[usize::from(Q)] = Some([0, 0, 250]);
            }
            let painted = sim.state().profile().areas[0].painted.clone();
            let mut d = driver(&sim, Some(&dir.0));
            assert!(d.status().painted_elsewhere);
            let r = d.apply_per_key(vec![(Q, [1, 2, 3])], 2);
            assert!(matches!(r, Err(Error::Spark(SparkError::PaintedByOthers(_)))), "{r:?}");
            let effect =
                EffectSettings { mode: 70, color: [0; 3], rainbow: true, brightness: 5, speed: 2, direction: 0 };
            d.apply_effect(&effect, None).unwrap();
            assert_eq!(sim.state().profile().areas[0].painted, painted, "an effect runs under it");
            assert!(d.status().painted_elsewhere, "and the page says so");

            d.remove_key_colors().unwrap();
            assert!(sim.state().profile().areas[0].painted.iter().all(Option::is_none));
            assert!(!d.status().painted_elsewhere);
            d.apply_per_key(vec![(Q, [1, 2, 3])], 2).unwrap();
            assert!(!d.status().painted_elsewhere);
        }
    }

    #[test]
    fn colours_of_another_program_stay() {
        let (sim, dir) = (Sim::ak980_max(), TempDir::new("spark-painted-elsewhere"));
        sim.state().profile_mut().areas[0].painted[usize::from(W)] = Some([5, 5, 5]);
        let mut d = driver(&sim, Some(&dir.0));
        for _ in 0..2 {
            let r = d.apply_per_key(vec![(Q, [1, 2, 3])], 2);
            assert!(matches!(r, Err(Error::Spark(SparkError::PaintedByOthers(_)))), "{r:?}");
        }
        // An effect runs under them.
        let effect = EffectSettings { mode: 70, color: [0; 3], rainbow: true, brightness: 5, speed: 2, direction: 0 };
        d.apply_effect(&effect, None).unwrap();
        assert_eq!(sim.state().profile().areas[0].painted[usize::from(W)], Some([5, 5, 5]));
        assert_eq!(sim.state().requests.iter().filter(|r| r[..2] == [5, 4]).count(), 0);
        // Another profile has other keys painted.
        sim.state().switch_profile(1);
        d.apply_per_key(vec![(Q, [1, 2, 3])], 2).unwrap();
        sim.state().switch_profile(0);
        assert!(d.apply_per_key(vec![(Q, [1, 2, 3])], 2).is_err());
    }

    #[test]
    fn a_key_whose_macro_is_gone_can_get_another_job() {
        let (sim, dir) = (with_macros(), TempDir::new("spark-macro-gone"));
        sim.state().profile_mut().keys[0][usize::from(Q)] = 0xF507;
        let mut d = driver(&sim, Some(&dir.0));
        let now = d.contents().unwrap();
        assert_eq!(now.base.actions[&Q], KeyAction::Macro { slot: 7, play: MacroPlay::Once });
        assert!(now.base.fixed.is_empty());
        d.apply_keymap_from(Layer::Base, &LayerMap::from([(Q, KeyAction::key(0x05))]), None).unwrap();
        assert_eq!(sim.state().profile().keys[0][usize::from(Q)], 0x05);
    }

    /// A key that plays it 300 times keeps what it does, as the app has no word
    /// for that: nor does another key change it behind its owner's back.
    #[test]
    fn a_second_key_does_not_change_how_a_macro_plays() {
        let (sim, dir) = (with_macros(), TempDir::new("spark-second-key"));
        {
            let mut st = sim.state();
            st.profile_mut().macros[2].head = [1, 2, 0, 44, 1, 0];
            st.profile_mut().keys[0][usize::from(Q)] = 0xF502;
        }
        let mut d = driver(&sim, Some(&dir.0));
        assert_eq!(d.contents().unwrap().base.fixed, [Q]);
        let once = |cell| LayerMap::from([(cell, KeyAction::Macro { slot: 2, play: MacroPlay::Once })]);
        assert_eq!(refusal(d.apply_keymap_from(Layer::Base, &once(W), None)), super::super::pages::ERR_ONE_WAY);
        assert_eq!(writes(&sim), 0);
        sim.state().profile_mut().keys[0][usize::from(Q)] = 0x14;
        d.apply_keymap_from(Layer::Base, &once(W), None).unwrap();
        assert_eq!(sim.state().profile().macros[2].head, [1, 2, 0, 1, 0, 0]);
    }

    #[test]
    fn a_macro_goes_on_playing_as_it_did() {
        let (sim, dir) = (Sim::ak980_max(), TempDir::new("spark-plays-on"));
        let mut d = driver(&sim, Some(&dir.0));
        let press = |code, ms| [StepKind::KeyDown, StepKind::KeyUp].map(|k| MacroStep::new(k, code, ms)).to_vec();
        let head = |sim: &Sim| sim.state().profile().macros[0].head;
        // As a profile does it: its keys, and then the macros they play.
        let held = LayerMap::from([(Q, KeyAction::Macro { slot: 0, play: MacroPlay::WhileHeld })]);
        d.apply_keymap_from(Layer::Base, &held, None).unwrap();
        assert_eq!((head(&sim)[0], d.contents().unwrap().base.actions), (0, held.clone()));
        d.write_macros_from(&[press(4, 20)], None).unwrap();
        assert_eq!(head(&sim), [1, 2, 0, 0xFF, 0xFF, 4]);
        // The next profile has other steps for the same key, and then one
        // step is changed on the page.
        for ms in [30, 40] {
            d.write_macros_from(&[press(5, ms)], None).unwrap();
            assert_eq!(head(&sim), [1, 2, 0, 0xFF, 0xFF, 4]);
            assert_eq!(d.contents().unwrap().base.actions, held);
        }
        // 300 times, in a mode AJAZZ's page shows like the others: the app has
        // no word for that many.
        sim.state().profile_mut().macros[0].head = [1, 2, 0, 44, 1, 2];
        d.write_macros_from(&[press(6, 20)], None).unwrap();
        assert_eq!(head(&sim), [1, 2, 0, 44, 1, 0]);
    }

    /// A macro and the key that runs it are one save and two writes. The first
    /// one changes what the second was made against, so the page has to read
    /// it again in between (app/src/lib/jointSave.ts).
    #[test]
    fn a_macro_and_its_key_go_one_after_the_other() {
        let (sim, dir) = (Sim::ak980_max(), TempDir::new("spark-both"));
        let mut d = driver(&sim, Some(&dir.0));
        let steps = [StepKind::KeyDown, StepKind::KeyUp].map(|k| MacroStep::new(k, 4, 20)).to_vec();
        let before = d.contents().unwrap();
        d.write_macros_from(&[steps], Some(&before.macros_source)).unwrap();
        let between = d.contents().unwrap();
        assert_eq!(between.base.actions, before.base.actions, "no key does anything else");
        assert_ne!(between.keys_source, before.keys_source);
        let held = LayerMap::from([(Q, KeyAction::Macro { slot: 0, play: MacroPlay::WhileHeld })]);
        let stale = d.apply_keymap_from(Layer::Base, &held, Some(&before.keys_source));
        assert_eq!(refusal(stale), ERR_KEYS_CHANGED);
        d.apply_keymap_from(Layer::Base, &held, Some(&between.keys_source)).unwrap();
        let both = d.contents().unwrap();
        assert_eq!(both.base.actions, held);
        // How it runs is the macro's: now that part is another one too.
        assert_ne!(both.macros_source, between.macros_source);

        // Deleted: its key first, and then the macro.
        d.apply_keymap_from(Layer::Base, &LayerMap::new(), Some(&both.keys_source)).unwrap();
        let between = d.contents().unwrap();
        assert_eq!(between.macros, both.macros, "it only stays in the memory");
        d.write_macros_from(&[], Some(&between.macros_source)).unwrap();
        let now = d.contents().unwrap();
        assert!(now.base.actions.is_empty() && now.macros[0] == MacroContents::Empty);
        assert_eq!(sim.state().profile().keys[0][usize::from(Q)], 0x14);
    }

    /// The cable goes anywhere in a macro save: the next connection puts the
    /// slots right, each as it was or as it was to be.
    #[test]
    fn a_macro_save_that_broke_off_is_put_right() {
        let press = |code, n: usize| {
            let steps = [StepKind::KeyDown, StepKind::KeyUp].map(|k| MacroStep::new(k, code, 20));
            steps.iter().cycle().take(2 * n).copied().collect::<Vec<_>>()
        };
        // Slot 0 is new, slot 2 gets another one, slot 3 goes.
        let wanted = vec![press(9, 20), Vec::new(), press(7, 10)];
        // A broken off save of another profile isn't forgotten for this one's.
        {
            let dir = TempDir::new("spark-halfway-two");
            let sim = with_macros();
            let mut d = driver(&sim, Some(&dir.0));
            let slots = vec![Halfway { slot: 1, held: None, gets: None }];
            let other = HalfwaySave { record_id: d.record_id().into(), profile: 3, slots };
            d.halfway.push(other.clone());
            d.write_macros_from(&[press(4, 1)], None).unwrap();
            drop(d);
            assert_eq!(driver(&sim, Some(&dir.0)).halfway, [other]);
        }
        let begun = |dir: &TempDir| {
            let sim = with_macros();
            let mut d = driver(&sim, Some(&dir.0));
            d.write_macros_from(&[Vec::new(), Vec::new(), press(4, 1), press(8, 20)], None).unwrap();
            let at = sim.state().requests.len();
            (sim, d, at)
        };
        let dir = TempDir::new("spark-halfway");
        let (sim, mut d, at) = begun(&dir);
        d.write_macros_from(&wanted, None).unwrap();
        let after = d.contents().unwrap().macros;
        let asked = sim.state().requests[at..].to_vec();
        let writes: Vec<usize> = (0..asked.len()).filter(|&i| matches!(asked[i][..2], [7, 2 | 4])).collect();
        assert!(writes.len() > 8, "{writes:?}");
        for write in writes {
            for cut in [write + 1, write + 2] {
                let dir = TempDir::new("spark-halfway");
                let (sim, mut d, at) = begun(&dir);
                let before = d.contents().unwrap().macros;
                sim.state().faults.gone_from = Some(at + cut);
                assert!(d.write_macros_from(&wanted, None).is_err());
                let record = d.record_id().to_string();
                drop(d);
                assert!(left_behind(&dir.0, &record) && !left_behind(&dir.0, "another"), "it is opened for that");
                sim.state().faults = Default::default();
                let mut d = driver(&sim, Some(&dir.0));
                assert_eq!(d.left().is_empty(), d.next_due().is_none(), "a pause of macros holds it back");
                while d.next_due().is_some_and(|t| t <= Instant::now()) {
                    d.run_due().unwrap();
                }
                let now = d.contents().unwrap().macros;
                for slot in 0..16 {
                    assert!([&before[slot], &after[slot]].contains(&&now[slot]), "request {cut}, slot {slot}: {now:?}");
                }
                assert!(d.next_due().is_none() && !left_behind(&dir.0, &record));
            }
        }
    }

    #[test]
    fn a_save_that_ended_after_a_part_says_so() {
        let (sim, dir) = (Sim::ak980_max(), TempDir::new("spark-partly"));
        let mut d = driver(&sim, Some(&dir.0));
        let press = |code, n: usize| {
            let steps = [StepKind::KeyDown, StepKind::KeyUp].map(|k| MacroStep::new(k, code, 20));
            steps.iter().cycle().take(2 * n).copied().collect::<Vec<_>>()
        };
        // Too many steps in all: nothing is written, not even the first.
        let n = writes(&sim);
        let over = d.write_macros_from(&[press(4, 1), press(5, 480)], None).unwrap_err().to_string();
        assert!(over.contains("room for 958 more steps") && !over.contains("only a part"), "{over}");
        assert_eq!(writes(&sim), n);
        // The second one's second part gets lost.
        sim.state().faults.lost_part = Some(1);
        let e = d.write_macros_from(&[press(4, 1), press(5, 10)], None).unwrap_err().to_string();
        assert!(e.contains("only a part of it was saved"), "{e}");
        sim.state().faults.lost_part = None;
        d.run_due().unwrap();
        let now = d.contents().unwrap().macros;
        assert_eq!((&now[0], &now[1]), (&MacroContents::Steps(press(4, 1)), &MacroContents::Empty));
    }

    #[test]
    fn what_another_program_did_is_backed_up_before_an_effect_too() {
        let (sim, dir) = (Sim::ak980_max(), TempDir::new("spark-effect-fresh"));
        let mut d = driver(&sim, Some(&dir.0));
        change_key(&sim, 0x05);
        let effect = EffectSettings { mode: 70, color: [0; 3], rainbow: true, brightness: 5, speed: 2, direction: 0 };
        d.apply_effect(&effect, None).unwrap();
        assert_eq!(reasons(&dir), [Reason::FirstConnect, Reason::Changed]);
    }

    #[test]
    fn without_a_drawing_no_key_is_changed() {
        let (sim, dir) = (Sim::ak980_max(), TempDir::new("spark-no-drawing"));
        {
            // Codes that say nothing about a key's name.
            let mut st = sim.state();
            st.factory[0].iter_mut().filter(|c| matches!(c, 4..=0xE7)).for_each(|c| *c = 0x5001);
        }
        let mut d = driver(&sim, Some(&dir.0));
        assert!(d.told().as_ref().and_then(kb_devices::drawn::geometry).is_none());
        d.apply_keymap_from(Layer::Base, &LayerMap::from([(Q, KeyAction::key(0x05))]), None).unwrap_err();
        assert_eq!(writes(&sim), 0);
    }

    #[test]
    fn slots_nothing_was_ever_written_to_are_empty() {
        let (sim, dir) = (Sim::ak980_max(), TempDir::new("spark-erased"));
        sim.state().profile_mut().macros.iter_mut().for_each(|m| m.head = [0xFF; 6]);
        let mut d = driver(&sim, Some(&dir.0));
        assert!(d.contents().unwrap().macros.iter().all(|m| *m == MacroContents::Empty));
        let steps = [StepKind::KeyDown, StepKind::KeyUp].map(|k| MacroStep::new(k, 4, 20)).to_vec();
        d.write_macros_from(std::slice::from_ref(&steps), None).unwrap();
        assert_eq!(d.contents().unwrap().macros[0], MacroContents::Steps(steps));
    }

    #[test]
    fn another_profile_has_other_keys_for_the_page() {
        let (sim, dir) = (Sim::ak980_max(), TempDir::new("spark-pages-profile"));
        let mut d = driver(&sim, Some(&dir.0));
        let first = d.contents().unwrap();
        // Its owner switches the profile and saves: the page shows the other
        // one's keys, which hold the same codes.
        sim.state().switch_profile(2);
        let map = LayerMap::from([(Q, KeyAction::key(0x05))]);
        let r = d.apply_keymap_from(Layer::Base, &map, Some(&first.keys_source));
        assert_eq!(refusal(r), ERR_KEYS_CHANGED);
        assert_eq!(writes(&sim), 0);
        let second = d.contents().unwrap();
        d.apply_keymap_from(Layer::Base, &map, Some(&second.keys_source)).unwrap();
        let keys = |profile: usize| sim.state().profiles[profile].keys[0][usize::from(Q)];
        assert_eq!((keys(0), keys(2)), (0x14, 0x05));
    }
}

mod guide {
    use super::*;
    use crate::guide::{GuideState, LightChange, Steps, StopReason};
    use kb_core::spark::snapshot::find_key;
    use kb_protocol::spark::keymap::Code;

    // The AK820 V2, whose made-up drawing has a Page Down.
    fn light(sim: &Sim) -> [u8; 6] {
        sim.state().profile().areas[0].base
    }

    fn page_down(sim: &Sim) -> u16 {
        let s = driver(sim, None).snapshot().unwrap().clone();
        let cell = (0..126).find(|&c| s.factory_code(kb_protocol::spark::System::Windows, 0, c) == Some(Code(0x4E)));
        sim.state().profile().keys[0][usize::from(cell.unwrap())]
    }

    /// Everything on the profile that is on, read by somebody else.
    fn holds(sim: &Sim) -> SparkSnapshot {
        sim.open().unwrap().read_all().unwrap()
    }

    fn stopped<T: std::fmt::Debug>(r: Result<T, Error>) -> StopReason {
        r.unwrap_err().stops().expect("the keyboard's own error")
    }

    #[test]
    fn the_whole_guide_leaves_the_keyboard_as_it_was() {
        let (sim, dir) = (macros_on(Sim::ak820_v2()), TempDir::new("spark-guide"));
        let before = holds(&sim);
        let mut d = driver(&sim, Some(&dir.0));
        let asked = d.ask().unwrap();
        assert_eq!((asked.state, asked.firmware.as_deref()), (GuideState::Done, Some("1.2.0.1")));
        assert_eq!((asked.unread, asked.tells_light), (Some(Vec::new()), None));
        let old = asked.light.unwrap();
        assert_eq!((old.effect.mode, old.exact, old.change), (67, true, LightChange::Same));

        let (_, drawing) = d.backup().unwrap();
        assert_eq!((drawing.keys.len(), drawing.knob.is_some()), (82, true));
        assert_eq!(writes(&sim), 0, "questions only");

        assert_eq!(d.same_light().unwrap(), old);
        assert_eq!(writes(&sim), 1);
        let dimmer = d.dimmer().unwrap();
        assert_eq!((light(&sim), dimmer.change), ([1, 3, 60, 50, 0, 0], LightChange::Dimmer));
        // The next effect, and everything else as it was before the guide.
        let other = d.other_light().unwrap();
        assert_eq!((light(&sim), other.effect.mode, other.change), ([1, 4, 80, 50, 0, 0], 68, LightChange::Same));
        assert_eq!(d.back().unwrap(), old);
        d.compare().unwrap();

        // The cable out and in again.
        drop(d);
        let mut d = driver(&sim, Some(&dir.0));
        d.ask().unwrap();
        assert_eq!(d.after_replug().unwrap(), old);

        d.change_key(&Default::default()).unwrap();
        assert_eq!(page_down(&sim), 0x48);
        d.key_back().unwrap();
        d.put_macro(&Default::default()).unwrap();
        assert_eq!(page_down(&sim), 0xF50F);
        assert_eq!(sim.state().profile().macros[15].steps.len(), 18, "nine letters, down and up");
        d.macro_back(&Default::default()).unwrap();
        // One after the other without the way back in between.
        d.change_key(&Default::default()).unwrap();
        d.put_macro(&Default::default()).unwrap();
        d.put_macro(&Default::default()).unwrap();
        d.change_key(&Default::default()).unwrap();
        assert_eq!((page_down(&sim), sim.state().profile().macros[15].steps.len()), (0x48, 0));
        d.key_back().unwrap();
        d.paint_esc().unwrap();
        let painted = |sim: &Sim| sim.state().profile().areas[0].painted.iter().flatten().count();
        assert_eq!((painted(&sim), light(&sim)), (1, [1, 3, 80, 50, 0, 0]), "Esc alone, over the light");
        d.paint_back().unwrap();
        // Nothing it could answer with a light of its own.
        assert!(matches!(d.show(), Err(Error::Waits(_))));
        d.end_show().unwrap();
        // What an owner may send: what it is, and nothing they set.
        let heads: Vec<_> = Steps::reports(&d).iter().map(|r| [r[0], r[1]]).collect();
        assert_eq!(heads, [[1, 1], [1, 2], [1, 3]]);
        d.undo().unwrap();
        assert_eq!(holds(&sim), before);
        assert!(!left_behind(&dir.0, "ak980-max.spark") && d.next_due().is_none());
    }

    #[test]
    fn what_an_interrupted_step_changed_goes_back_on_the_next_connection() {
        type Step = fn(&mut SparkDriver) -> Result<(), Error>;
        let steps: [Step; 5] = [
            |d| d.paint_esc(),
            |d| d.other_light().map(drop),
            |d| d.dimmer().map(drop),
            |d| d.change_key(&Default::default()),
            |d| d.put_macro(&Default::default()),
        ];
        for (i, step) in steps.into_iter().enumerate() {
            for cut in [false, true] {
                let (sim, dir) = (macros_on(Sim::ak820_v2()), TempDir::new("spark-interrupted"));
                let before = holds(&sim);
                let mut d = driver(&sim, Some(&dir.0));
                d.ask().unwrap();
                sim.state().faults.gone_after_write = cut;
                assert_eq!(step(&mut d).is_err(), cut, "step {i}");
                drop(d);
                sim.state().faults = Default::default();
                assert_ne!(holds(&sim), before, "step {i}");

                assert!(left_behind(&dir.0, "ak980-max.spark") && !left_behind(&dir.0, "ak820-v2.spark"));
                let mut d = driver(&sim, Some(&dir.0));
                // Its light is the one from before, not the one that shows.
                assert_eq!(Steps::light(&d).unwrap().effect.mode, 67);
                assert!(matches!(d.backup(), Err(Error::NotNow)), "its owner's settings first");
                assert!(d.next_due().is_some_and(|t| t <= Instant::now()));
                d.run_due().unwrap();
                assert_eq!(holds(&sim), before, "step {i}, cut: {cut}");
                assert!(d.next_due().is_none() && !left_behind(&dir.0, "ak980-max.spark"));
            }
        }
    }

    #[test]
    fn what_cannot_go_back_now_is_tried_again_later() {
        let (sim, dir) = (Sim::ak820_v2(), TempDir::new("spark-later"));
        let mut d = driver(&sim, Some(&dir.0));
        d.other_light().unwrap();
        // Its owner switches the profile: the other one's light is theirs.
        sim.state().switch_profile(1);
        let (n, other) = (writes(&sim), sim.state().profiles[1].clone());
        let asked = sim.state().requests.len();
        d.run_due().unwrap();
        assert_eq!((writes(&sim), &sim.state().profiles[1]), (n, &other));
        let asked = sim.state().requests.len() - asked;
        assert!(asked < 10, "every half a minute, for days: {asked}");
        assert!(d.next_due().is_some_and(|t| t > Instant::now() + Duration::from_secs(20)));
        assert_eq!(stopped(d.back()), StopReason::SettingsChanged);
        sim.state().switch_profile(0);
        d.back().unwrap();
        assert_eq!(light(&sim), [1, 3, 80, 50, 0, 0]);
        assert!(d.next_due().is_none());
    }

    #[test]
    fn anything_unexpected_stops_the_guide() {
        let with = |name: &str, change: &dyn Fn(&mut kb_core::spark::sim::SimState)| {
            let (sim, dir) = (Sim::ak820_v2(), TempDir::new(name));
            let mut d = driver(&sim, Some(&dir.0));
            d.ask().unwrap();
            d.backup().unwrap();
            change(&mut sim.state());
            (sim, dir, d)
        };
        let (_sim, _dir, mut d) = with("spark-stop-write", &|s| s.faults.ignore_writes = true);
        assert_eq!(stopped(d.other_light()), StopReason::WriteFailed);
        let (_sim, _dir, mut d) = with("spark-stop-silent", &|s| s.faults.mute_from = Some(s.requests.len() + 1));
        assert_eq!(stopped(d.other_light()), StopReason::NoAnswer);
        let (_sim, _dir, mut d) = with("spark-stop-profile", &|s| {
            s.faults.switched_silently = Some((s.requests.len() + 40, 1));
        });
        assert_eq!(stopped(d.other_light()), StopReason::SettingsChanged);
        // A key's magnetic settings: for good.
        let (_sim, dir, mut d) = with("spark-stop-magnetic", &|s| s.faults.touched = Some(30));
        assert_eq!(stopped(d.other_light()), StopReason::MagneticChanged);
        assert_eq!(StopReason::MagneticChanged.lock(), crate::guide::GuideLock::ForGood);
        assert_eq!(stopped(d.ask()), StopReason::MagneticChanged);
        assert!(d.next_due().is_none(), "nothing more goes out, not even the way back");
        drop(dir);
    }

    /// It holds for days, and a difference only it finds stops the guide and
    /// locks nothing.
    #[test]
    fn the_comparison_is_with_the_guides_backup() {
        let (sim, dir) = (Sim::ak820_v2(), TempDir::new("spark-compare"));
        let mut d = driver(&sim, Some(&dir.0));
        assert!(matches!(d.compare(), Err(Error::NotNow)), "no backup yet");
        d.backup().unwrap();
        d.compare().unwrap();
        // Left in the middle of the light step, and opened again the next day.
        d.other_light().unwrap();
        d.undo().unwrap();
        drop(d);
        let mut d = driver(&sim, Some(&dir.0));
        d.other_light().unwrap();
        d.back().unwrap();
        d.compare().unwrap();

        sim.state().profile_mut().magnetic[30][1] ^= 1;
        assert_eq!(stopped(d.compare()), StopReason::MagneticDiffers);
        assert_eq!((StopReason::MagneticDiffers.lock(), d.read_only()), (crate::guide::GuideLock::UntilReplug, None));
        drop(d);
        let mut d = driver(&sim, Some(&dir.0));
        assert_eq!(stopped(d.compare()), StopReason::MagneticDiffers);
        // Its owner did it.
        let n = writes(&sim);
        assert!(d.own_change().unwrap().1.keys.len() == 82 && writes(&sim) == n);
        d.compare().unwrap();
    }

    /// What one of our saves may have done locks it, and its owner can say
    /// that it was them, or that it is another keyboard.
    #[test]
    fn its_owner_can_end_the_lock() {
        let (sim, dir) = (macros_on(Sim::ak820_v2()), TempDir::new("spark-own-change"));
        let before = holds(&sim);
        let mut d = driver(&sim, Some(&dir.0));
        d.backup().unwrap();
        sim.state().faults.touched = Some(30);
        assert_eq!(stopped(d.other_light()), StopReason::MagneticChanged);
        sim.state().faults.touched = None;
        for _ in 0..2 {
            assert_eq!(stopped(d.ask()), StopReason::MagneticChanged);
            assert_eq!(d.stays(), [UnlockStep::Effect]);
            assert!(d.left().is_empty() && d.next_due().is_none());
            // After a restart too.
            d = driver(&sim, Some(&dir.0));
        }
        let n = writes(&sim);
        d.own_change().unwrap();
        assert_eq!((d.read_only(), writes(&sim)), (None, n));
        assert!(d.stays().is_empty());
        d.compare().unwrap();
        // What the guide had changed goes back by itself now.
        d.run_due().unwrap();
        assert_eq!((light(&sim), &holds(&sim).keys), ([1, 3, 80, 50, 0, 0], &before.keys));
        let d = driver(&sim, Some(&dir.0));
        assert_eq!(d.read_only(), None);
        let said = |l: &String| l.contains("1 keys' magnetic settings changed after a save; lifted by its owner at ");
        assert!(d.diagnostics().iter().any(said), "and it isn't forgotten");

        // Notes nobody can read are another matter.
        std::fs::write(dir.0.join("spark-locked.json"), "{").unwrap();
        let mut d = driver(&sim, Some(&dir.0));
        assert!(matches!(d.own_change(), Err(Error::NotNow)));
    }

    /// The save broke off, and its way back has to wait: what its owner
    /// chooses meanwhile stays all the same.
    #[test]
    fn a_light_chosen_while_the_way_back_waits_stays() {
        let (sim, dir) = (Sim::ak820_v2(), TempDir::new("spark-wait-chose"));
        let mut d = driver(&sim, Some(&dir.0));
        sim.state().faults.gone_after_write = true;
        d.other_light().unwrap_err();
        drop(d);
        sim.state().faults = Default::default();
        // Read, and nothing may be written yet.
        drop(driver(&sim, Some(&dir.0)));
        sim.state().profile_mut().areas[0].base = [1, 9, 100, 50, 0, 0];
        let mut d = driver(&sim, Some(&dir.0));
        d.run_due().unwrap();
        assert_eq!(light(&sim), [1, 9, 100, 50, 0, 0]);
        assert!(d.next_due().is_none());
    }

    #[test]
    fn painted_keys_go_in_the_guide_when_their_owner_says_so() {
        let (sim, dir) = (Sim::ak820_v2(), TempDir::new("spark-colors-off"));
        sim.state().profile_mut().areas[0].painted[usize::from(Q)] = Some([5, 5, 5]);
        let mut d = driver(&sim, Some(&dir.0));
        d.other_light().unwrap();
        d.colors_off().unwrap();
        assert!(sim.state().profile().areas[0].painted.iter().all(Option::is_none));
        assert_eq!(light(&sim), [1, 3, 80, 50, 0, 0], "the guide's own light went back first");
        d.paint_esc().unwrap();
        assert!(d
            .diagnostics()
            .iter()
            .any(|l| l.starts_with("key colors: 1 cells painted, 1 read, 0 of them otherwise")));
        assert!(d.paint_back().unwrap());
    }

    #[test]
    fn esc_is_painted_only_where_no_key_is() {
        let (sim, dir) = (Sim::ak820_v2(), TempDir::new("spark-esc"));
        sim.state().profile_mut().areas[0].painted[usize::from(Q)] = Some([5, 5, 5]);
        let mut d = driver(&sim, Some(&dir.0));
        assert!(matches!(d.paint_esc(), Err(Error::NotNow)));
        assert_eq!(writes(&sim), 0);
        // Painted in another program while the step is open: that stays.
        sim.state().profile_mut().areas[0].painted[usize::from(Q)] = None;
        d.connect();
        d.paint_esc().unwrap();
        assert!(!d.status().painted_elsewhere, "the guide's own goes back by itself");
        assert!(d.paint_back().unwrap());
        d.paint_esc().unwrap();
        sim.state().profile_mut().areas[0].painted[usize::from(Q)] = Some([5, 5, 5]);
        assert!(!d.paint_back().unwrap(), "Esc keeps the colour too, and that is said");
        assert_eq!(sim.state().profile().areas[0].painted[usize::from(Q)], Some([5, 5, 5]));
        assert!(d.next_due().is_none() && d.status().painted_elsewhere);
    }

    /// The page promises it: what its owner chose on the keyboard since stays.
    #[test]
    fn what_its_owner_chose_since_stays() {
        let (sim, dir) = (macros_on(Sim::ak820_v2()), TempDir::new("spark-chose"));
        let before = holds(&sim);
        let cell = find_key(&before, Code(0x4E)).unwrap();
        for again in [false, true] {
            let mut d = driver(&sim, Some(&dir.0));
            d.other_light().unwrap();
            d.dimmer().unwrap();
            d.put_macro(&Default::default()).unwrap();
            {
                let mut st = sim.state();
                st.profile_mut().areas[0].base = [1, 9, 100, 50, 0, 0];
                st.profile_mut().keys[0][usize::from(cell)] = 0x4B;
            }
            if again {
                // The app was closed meanwhile.
                drop(d);
                d = driver(&sim, Some(&dir.0));
            }
            d.run_due().unwrap();
            assert_eq!((light(&sim), page_down(&sim)), ([1, 9, 100, 50, 0, 0], 0x4B), "{again}");
            assert_eq!(holds(&sim).macros, before.macros, "{again}: the guide's macro goes all the same");
            assert!(d.next_due().is_none() && !left_behind(&dir.0, "ak980-max.spark"));
            let mut st = sim.state();
            st.profile_mut().areas[0].base = [1, 3, 80, 50, 0, 0];
            st.profile_mut().keys[0][usize::from(cell)] = 0x4E;
        }
    }

    #[test]
    fn without_a_page_down_or_a_free_slot_the_step_is_not_now() {
        let (sim, dir) = (Sim::ak820_v2(), TempDir::new("spark-none"));
        let mut d = driver(&sim, Some(&dir.0));
        let cell = find_key(d.snapshot().unwrap(), Code(0x4E)).unwrap();
        sim.state().profile_mut().keys[0][usize::from(cell)] = 0x05;
        d.connect();
        assert!(matches!(d.change_key(&Default::default()), Err(Error::NotNow)));
        assert!(matches!(d.put_macro(&Default::default()), Err(Error::NotNow)));
        assert_eq!(writes(&sim), 0);
    }
}
