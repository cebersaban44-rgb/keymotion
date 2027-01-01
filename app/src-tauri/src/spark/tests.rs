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
    // Nothing of the app's pages reaches it yet.
    assert!(matches!(d.apply_per_key(Vec::new(), 3), Err(Error::Refused(_))));
    assert!(matches!(d.live_frame(Vec::new()), Err(Error::Refused(_))));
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
}
