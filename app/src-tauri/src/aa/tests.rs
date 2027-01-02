//! The "AA" arm against the simulated keyboard (`kb_core::aa::sim`), which
//! also checks the driver: a packet the guard refuses, a keymap the table
//! guard refuses or command traffic during an upload make it panic.

use super::*;
use crate::device::MirrorExpect;
use crate::driver::{Display, Driver};
use kb_core::aa::sim::{Sim, FACTORY_EFFECT};
use kb_core::color::LedCalibration;
use kb_protocol::aa::{cmd, effect as aa_effect, perkey};
use kb_protocol::sonix::macros::StepKind;
use kb_protocol::sonix::screen;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

/// A data folder of its own, removed at the end.
pub(crate) struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("keymotion-aa-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn target(dir: Option<&Path>) -> AaTarget {
    AaTarget { record_id: "ajazz-ak980-pro.aa".into(), usb: Sim::usb(), data_dir: dir.map(Path::to_path_buf) }
}

/// A driver on `sim`, connected (read whole).
fn driver(sim: &Sim, dir: Option<&Path>) -> AaDriver {
    let mut d = AaDriver::new(AaPort::new(sim.command()), Sim::model(), target(dir)).unwrap();
    d.connect(None);
    d
}

fn led(id: &str) -> u8 {
    Sim::model().geometry.as_ref().unwrap().keys.iter().find(|k| k.id == id).unwrap().led
}

fn aa(id: &str) -> u8 {
    Sim::model().geometry.as_ref().unwrap().keys.iter().find(|k| k.id == id).unwrap().aa.unwrap()
}

/// Report 88 (AK820 Pro, "AA" 1.62): the keyboard said it was reset during
/// the first read, twice, and stayed read-only for the session. Read again
/// it is fine.
#[test]
fn a_reset_notice_during_the_first_read_is_read_past() {
    let dir = TempDir::new("reset-on-connect");
    let sim = Sim::ak980();
    sim.state().faults.reset_before = Some(3);
    let mut d = driver(&sim, Some(&dir.0));
    assert!(d.read_only().is_some(), "nothing is written before a clean read");
    assert!(d.next_due().is_some_and(|t| t <= Instant::now()), "read again as soon as it settled");
    d.run_due(&|| None).unwrap();
    assert!(d.read_only().is_none(), "{:?}", d.read_only());
    assert_eq!(writes(&sim), 0);
    assert_eq!(backups_in(&dir.0).len(), 1);

    // One that says so every time stays read-only, and is left alone.
    let sim = Sim::ak980();
    let mut d = AaDriver::new(AaPort::new(sim.command()), Sim::model(), target(None)).unwrap();
    for _ in 0..RESET_READS {
        sim.state().notice_reset();
        d.connect(None);
    }
    assert!(d.read_only().is_some());
    assert_eq!(d.next_due(), None, "no more reads by itself");
}

/// Commands that change the keyboard (flash or RAM).
const WRITES: [u8; 7] = [
    cmd::SET_KEYMAP,
    cmd::SET_EFFECT,
    cmd::SET_PER_KEY,
    cmd::SET_MACROS,
    cmd::SET_FN_KEYMAP,
    cmd::REALTIME,
    cmd::CLOCK,
];

fn writes(sim: &Sim) -> usize {
    sim.state().packets.iter().filter(|p| WRITES.contains(&p[2])).count()
}

fn backups_in(dir: &Path) -> Vec<(String, backups::KeyboardBackup)> {
    backups::list(&backups::dir(dir))
}

fn effect(mode: u8, color: Rgb) -> EffectSettings {
    EffectSettings { mode, color, rainbow: false, brightness: 3, speed: 2, direction: 0 }
}

#[test]
fn a_sane_keyboard_is_backed_up_before_anything_is_written() {
    let dir = TempDir::new("backup");
    let sim = Sim::ak980();
    let d = driver(&sim, Some(&dir.0));
    assert_eq!(d.read_only(), None);
    assert_eq!(writes(&sim), 0, "reading only");
    let files = backups_in(&dir.0);
    assert_eq!(files.len(), 1);
    let (name, b) = &files[0];
    assert!(name.starts_with("aa-8039-0301-") && name.ends_with(".json"), "{name}");
    assert_eq!((b.reason, b.pid, b.release), (backups::Reason::FirstConnect, 0x8039, 0x0301));
    assert_eq!(b.record_id, "ajazz-ak980-pro.aa");
    assert_eq!(b.snapshot.keymap.0, sim.state().keymap, "the keyboard as it was");
    assert!(b.snapshot.effect_color.is_some(), "the factory colour reads back");
    assert_eq!(d.status().backup.as_deref(), Some(name.as_str()));

    // The next connect finds it: one backup per keyboard.
    drop(d);
    let mut d = driver(&sim, Some(&dir.0));
    assert_eq!(backups_in(&dir.0).len(), 1);
    assert_eq!(d.status().backup.as_deref(), Some(name.as_str()));
    d.apply_effect(&effect(2, [255, 0, 0])).unwrap();

    // Without a data folder there is no backup, so nothing is written.
    let sim = Sim::ak980();
    let mut d = driver(&sim, None);
    assert!(matches!(d.read_only(), Some(ReadOnly::NoBackup(_))), "{:?}", d.read_only());
    let e = d.apply_effect(&effect(2, [255, 0, 0])).unwrap_err();
    assert_eq!(
        e.to_string(),
        "no backup of the keyboard could be saved, so nothing is written: the app has no data folder"
    );
    assert!(!e.is_transport());
    assert_eq!(writes(&sim), 0);
}

#[test]
fn a_backup_takes_the_colour_the_app_knows() {
    // Another tool wrote the effect: its colour reads back white.
    let dir = TempDir::new("backup-colour");
    let sim = Sim::ak980();
    sim.state().set_effect_by_another_tool(FACTORY_EFFECT);
    let app = AaEffect::decode(&FACTORY_EFFECT).unwrap();
    let mut d = AaDriver::new(AaPort::new(sim.command()), Sim::model(), target(Some(&dir.0))).unwrap();
    d.connect(Some(app));
    let (_, b) = &backups_in(&dir.0)[0];
    assert_eq!(b.snapshot.effect_color, Some(app.color_part().into()), "from the app's record");
    assert!(!d.status().effect_color_known, "the keyboard itself does not tell");

    // A record of another effect tells nothing.
    let dir = TempDir::new("backup-colour-other");
    let other = AaEffect { mode: 4, ..app };
    let mut d = AaDriver::new(AaPort::new(sim.command()), Sim::model(), target(Some(&dir.0))).unwrap();
    d.connect(Some(other));
    assert_eq!(backups_in(&dir.0)[0].1.snapshot.effect_color, None);
}

#[test]
fn a_backup_knows_the_colour_of_a_level_the_keyboard_gets_no_more() {
    // An X87Pro with the 5 that 1.4.2 wrote: its maker's driver, and
    // Keymotion now, stop at 4.
    let model = Sim::listed_model("board-x87pro-aa");
    let usb = UsbIdentity { pid: 0x80A1, release: 0x0100, ..Sim::usb() };
    let mut held = FACTORY_EFFECT;
    (held[9], held[10]) = (5, 5);
    let app = AaEffect::decode(&held).unwrap();
    for level in [5, 4] {
        let dir = TempDir::new("backup-level");
        let sim = Sim::listed(&model.id, usb);
        (held[9], held[10]) = (level, level);
        sim.state().set_effect_by_another_tool(held);
        let t = AaTarget { record_id: model.id.clone(), usb, data_dir: Some(dir.0.clone()) };
        let mut d = AaDriver::new(AaPort::new(sim.command()), model, t).unwrap();
        d.connect(Some(app));
        let (_, b) = &backups_in(&dir.0)[0];
        assert_eq!(b.snapshot.effect_color, Some(app.color_part().into()), "level {level}");
        let read = b.snapshot.effect().unwrap();
        assert_eq!(d.recognised(app, &read).map(|e| e.color_part()), Some(app.color_part()));
    }
}

/// What a keyboard did with the sixth level its maker's driver writes is
/// kept for the next connection.
#[test]
fn the_sixth_level_is_remembered() {
    use kb_core::aa::sim::SixthLevel;
    let model = Sim::listed_model("board-ajazz-keyboard-aa-8047");
    let usb = UsbIdentity { pid: 0x8047, release: 0x0119, ..Sim::usb() };
    let full = EffectSettings { brightness: 5, speed: 5, ..effect(7, [255, 0, 0]) };
    for fault in [Some(SixthLevel::Kept(255)), None] {
        let dir = TempDir::new("sixth-level");
        let sim = Sim::listed(&model.id, usb);
        sim.state().faults.sixth = fault;
        let open = || {
            let t = AaTarget { record_id: model.id.clone(), usb, data_dir: Some(dir.0.clone()) };
            let mut d = AaDriver::new(AaPort::new(sim.command()), model, t).unwrap();
            d.connect(None);
            d
        };
        let mut d = open();
        d.apply_effect(&full).unwrap();
        let top = if fault.is_some() { 5 } else { 6 };
        assert_eq!(sim.state().effect[9..=10], [top, top], "{fault:?}");
        assert!(!d.status().below_top && d.read_only().is_none(), "{fault:?}");
        let app = AaEffect::from_settings(&full).unwrap();
        let mut d = open();
        let read = d.effect_now().unwrap().effect;
        assert_eq!(d.recognised(app, &read).map(|e| e.color), Some(full.color), "{fault:?}");
        sim.state().packets.clear();
        d.apply_effect(&full).unwrap();
        let s = sim.state().clone();
        let sent = s.packets.iter().filter(|p| p[2] == cmd::SET_EFFECT).count();
        assert_eq!((sent, s.effect[9]), (1, top), "{fault:?}");
    }
}

#[test]
fn every_write_goes_through_the_arm() {
    let dir = TempDir::new("writes");
    let sim = Sim::ak980();
    let mut d = Driver::<kb_transport::hid::HidChannel>::Aa(Box::new(driver(&sim, Some(&dir.0))));
    assert_eq!(d.protocol(), kb_devices::Protocol::AjazzAa);

    // Effect: levels mapped to the keyboard's 1–5.
    d.apply_effect(&effect(2, [255, 0, 0]), None).unwrap();
    let e = sim.state().effect;
    assert_eq!((e[0], [e[1], e[2], e[3]], e[9], e[10]), (2, [255, 0, 0], aa_effect::LEVELS[3], aa_effect::LEVELS[2]));

    // Per-key colours: the keys by LED, translated; the others black.
    d.apply_per_key(vec![(led("esc"), [1, 2, 3]), (led("enter"), [4, 5, 6])], 4).unwrap();
    let s = sim.state().clone();
    assert_eq!(s.effect[0], aa_effect::MODE_PER_KEY);
    assert_eq!(perkey::get(&s.per_key, aa("esc")), [1, 2, 3]);
    assert_eq!(perkey::get(&s.per_key, aa("enter")), [4, 5, 6]);
    assert_eq!(perkey::get(&s.per_key, aa("w")), [0, 0, 0]);

    // The mirror: the colours the keys show, by LED.
    let shown = d.mirror_colors(&MirrorExpect::default(), LedCalibration::RAW, &[]).unwrap();
    assert_eq!(shown.len(), 97);
    assert!(shown.contains(&(led("esc"), [1, 2, 3])) && shown.contains(&(led("enter"), [4, 5, 6])));

    // Macros and the clock.
    let steps = vec![MacroStep::new(StepKind::KeyDown, 4, 20), MacroStep::new(StepKind::KeyUp, 4, 20)];
    d.write_macros(&[steps], &crate::driver::Held::default()).unwrap();
    assert!(!sim.state().sent(cmd::SET_MACROS).is_empty());
    let t = ClockTime { year: 2026, month: 11, day: 23, hour: 21, minute: 5, second: 0, weekday: 1 };
    d.set_clock(&t).unwrap();
    assert!(sim.state().clock.is_some());

    // The device information: battery on the cable, the screen's frames.
    let report = d.device_info().unwrap().expect("a report");
    assert_eq!(report.battery, Some(100));
    assert_eq!(report.charge, None, "charge status 2 means nothing sure");
    assert_eq!(report.screen_max_frames, Some(140), "firmware 769's own 146, kept to the app's 140");

    // The screen, over its own channel, with progress.
    let anim = ScreenAnimation::still(screen::test_pattern());
    let mut display = Display::<kb_transport::hid::HidChannel>::Aa(AaPort::new(sim.display()));
    let mut seen = Vec::new();
    let done = d.upload_screen(&mut display, &anim, |n, total| seen.push((n, total)), &AtomicBool::new(false)).unwrap();
    assert_eq!(done.pages, sim.state().screen.len());
    assert_eq!(seen.last(), Some(&(done.pages, done.pages)));
}

#[test]
fn only_the_keys_that_differ_are_written() {
    let dir = TempDir::new("keymap");
    let sim = Sim::ak980();
    let mut d = driver(&sim, Some(&dir.0));
    let before = sim.state().keymap.clone();

    // The keyboard's own layer: nothing to write.
    d.apply_keymap(Layer::Base, &LayerMap::new()).unwrap();
    assert!(sim.state().sent(cmd::SET_KEYMAP).is_empty());

    // One key: only its slot changes, every other slot stays as read.
    d.apply_keymap(Layer::Base, &LayerMap::from([(led("a"), KeyAction::key(0x05))])).unwrap();
    let after = sim.state().keymap.clone();
    let changed: Vec<u8> =
        (0..128u8).filter(|&s| aa_keymap::entry(&before, s) != aa_keymap::entry(&after, s)).collect();
    assert_eq!(changed, [aa("a")]);
    assert_eq!(aa_keymap::entry(&after, aa("a")), [aa_keymap::page::KEYBOARD, 0, 0x05, 0]);

    // The same map again: nothing written.
    let writes_before = sim.state().sent(cmd::SET_KEYMAP).len();
    d.apply_keymap(Layer::Base, &LayerMap::from([(led("a"), KeyAction::key(0x05))])).unwrap();
    assert_eq!(sim.state().sent(cmd::SET_KEYMAP).len(), writes_before);

    // Back to its default: the key's own usage again.
    d.apply_keymap(Layer::Base, &LayerMap::new()).unwrap();
    assert_eq!(sim.state().keymap, before);

    // The Fn layer keeps its firmware functions (a factory reset on
    // Fn+Space): a map that names none of them sends nothing, where a
    // whole layer of defaults would be refused.
    d.apply_keymap(Layer::Fn, &LayerMap::new()).unwrap();
    assert!(sim.state().sent(cmd::SET_FN_KEYMAP).is_empty());
    let fn_before = sim.state().fn_keymap.clone();
    d.apply_keymap(Layer::Fn, &LayerMap::from([(led("q"), KeyAction::Consumer(0xE9))])).unwrap();
    let fn_after = sim.state().fn_keymap.clone();
    let changed: Vec<u8> =
        (0..128u8).filter(|&s| aa_keymap::entry(&fn_before, s) != aa_keymap::entry(&fn_after, s)).collect();
    assert_eq!(changed, [aa("q")]);
    assert!(aa_keymap::is_func(aa_keymap::entry(&fn_after, aa("space"))), "the factory reset stays");

    // What the keyboard cannot take is refused with its reason.
    let e = d.apply_keymap(
        Layer::Base,
        &LayerMap::from([(
            led("b"),
            KeyAction::Macro { slot: 1, play: kb_protocol::sonix::keymap::MacroPlay::WhileHeld },
        )]),
    );
    assert_eq!(
        e.unwrap_err().to_string(),
        "not supported on this keyboard: a macro cannot repeat while the key is held"
    );
}

/// Each way a keyboard does not look as expected, made in the simulator.
fn misbehaving() -> Vec<(&'static str, Sim)> {
    let insane = Sim::ak980();
    insane.state().strange_keys();
    let silent = Sim::ak980();
    silent.state().faults.silent_info = true;
    vec![("insane", insane), ("silent", silent)]
}

#[test]
fn a_keyboard_that_does_not_look_right_is_read_only() {
    for (name, sim) in misbehaving() {
        let dir = TempDir::new(&format!("read-only-{}", name.replace(' ', "-")));
        let mut d = driver(&sim, Some(&dir.0));
        let ro = d.read_only().unwrap_or_else(|| panic!("{name}: writable"));
        assert!(matches!(&ro, ReadOnly::NotSane(why) if !why.is_empty()), "{name}: {ro:?}");
        let shown = d.status().read_only.unwrap();
        match (&ro, &shown) {
            (ReadOnly::NotSane(why), ReadOnlyReason::NotSane { reasons, read_failed }) => {
                assert_eq!(reasons, &crate::diagnostics::summarize_reasons(why), "{name}");
                assert_eq!(*read_failed, name == "silent", "{name}: a read that did not finish, not a failed check");
            }
            _ => assert_eq!(shown, (&ro).into(), "{name}"),
        }
        let refusals = [
            d.apply_effect(&effect(2, [255, 0, 0])).unwrap_err(),
            d.apply_per_key(vec![], 5).unwrap_err(),
            d.apply_keymap(Layer::Base, &LayerMap::from([(led("a"), KeyAction::key(5))])).unwrap_err(),
            d.write_macros(&[]).unwrap_err(),
            d.set_clock(&ClockTime { year: 2026, month: 1, day: 1, hour: 0, minute: 0, second: 0, weekday: 4 })
                .unwrap_err(),
        ];
        for e in refusals {
            assert_eq!(e.to_string(), d.read_only().unwrap().to_string(), "{name}");
        }
        assert_eq!(writes(&sim), 0, "{name}: nothing written");
        assert!(backups_in(&dir.0).is_empty(), "{name}: no backup of what does not look right");

        // Live frames are RAM only: a keyboard that failed the check shows
        // them. One that left its device information unanswered is not
        // asked again with every frame (as the mirror): no I/O, no error.
        let (packets, errors) = (sim.state().packets.len(), d.diagnostics().len());
        d.live_starting();
        for _ in 0..5 {
            d.live_frame(vec![(led("esc"), [9, 9, 9])]).unwrap();
        }
        if name == "silent" {
            assert!(!d.mirror_ready(), "{name}");
            assert_eq!(sim.state().packets.len(), packets, "{name}: nothing sent");
            assert_eq!(d.diagnostics().len(), errors, "{name}: no error noted");
        } else {
            assert!(!sim.state().sent(cmd::REALTIME).is_empty(), "{name}");
            assert!(sim.state().frames.last().is_some_and(|f| f.1), "{name}: shown");
        }
        d.live_stopped();
    }

    // What firmware 769 really holds is no reason: a per-key table of all
    // 00 (issue #154, after AJAZZ's updater) or all FF, a 1 in byte 32.
    for (name, prepare) in [
        ("zeros", (|s: &mut kb_core::aa::sim::SimState| s.per_key.fill(0)) as fn(&mut kb_core::aa::sim::SimState)),
        ("erased", |s| s.erased_per_key()),
        ("byte 32", |s| s.info[32] = 1),
    ] {
        let sim = Sim::ak980();
        prepare(&mut sim.state());
        let dir = TempDir::new(&format!("writable-{}", name.replace(' ', "-")));
        let mut d = driver(&sim, Some(&dir.0));
        assert_eq!(d.read_only(), None, "{name}");
        assert_eq!(d.device_info().unwrap().battery, Some(100), "{name}");
        d.apply_per_key(vec![(led("esc"), [1, 2, 3])], 5).unwrap();
        assert_eq!(perkey::shown(&sim.state().per_key, aa("esc")), [1, 2, 3], "{name}");
    }
}

#[test]
fn a_keyboard_that_answers_again_is_read_again_before_a_write() {
    let dir = TempDir::new("silent");
    let sim = Sim::ak980();
    sim.state().faults.silent_info = true;
    let mut d = driver(&sim, Some(&dir.0));
    assert!(matches!(d.read_only(), Some(ReadOnly::NotSane(why)) if why[0].contains("0x10")));
    // In the background, at most every half minute.
    assert!(d.next_due().is_some_and(|t| t > Instant::now() + Duration::from_secs(20)));
    sim.state().faults.silent_info = false;
    // A write reads it first.
    d.apply_effect(&effect(2, [255, 0, 0])).unwrap();
    assert_eq!(d.read_only(), None);
    assert_eq!(backups_in(&dir.0).len(), 1);
    assert_eq!(sim.state().effect[0], 2);
}

/// One that looked right when it was read and answers no more: the next read
/// may clear it, and nobody is asked for a report.
#[test]
fn a_keyboard_that_stops_answering_is_not_called_strange() {
    let dir = TempDir::new("stops-answering");
    let sim = Sim::ak980();
    let mut d = driver(&sim, Some(&dir.0));
    assert_eq!(d.read_only(), None);
    sim.state().faults.silent_info = true;
    assert!(d.device_info().is_err());
    assert!(matches!(d.status().read_only, Some(ReadOnlyReason::NotSane { read_failed: true, .. })));
}

/// A wheel turn and a 2 ms pause, as AJAZZ's tool writes them: no app
/// step holds either.
fn wheel() -> Vec<AaMacroEntry> {
    use kb_protocol::aa::macros::flag;
    vec![
        AaMacroEntry { delay_ms: 2, code: 0xFF, flag: flag::MOUSE_DOWN },
        AaMacroEntry { delay_ms: 0, code: 0xFF, flag: flag::MOUSE_UP },
    ]
}

/// The keyboard's macro memory holding `slots`, as another tool left it.
fn macros_written_elsewhere(sim: &Sim, slots: &[Vec<AaMacroEntry>]) {
    let img = aa_macros::encode(slots, aa_macros::CAPACITY).unwrap();
    let mut st = sim.state();
    st.macros.fill(0);
    st.macros[..img.table.len()].copy_from_slice(&img.table);
    let at = usize::from(aa_macros::BLOCKS_AT);
    st.macros[at..at + img.blocks.len()].copy_from_slice(&img.blocks);
}

#[test]
fn keys_and_macros_set_elsewhere_are_shown_and_kept() {
    let dir = TempDir::new("elsewhere");
    let sim = Sim::ak980();
    // Set in AJAZZ's tool: B runs a firmware function, D types "b", macro
    // slot 1 turns the wheel, slot 2 types "a".
    let func = [aa_keymap::page::FUNC, 0, 0, 2];
    {
        let mut st = sim.state();
        aa_keymap::set_entry(&mut st.keymap, aa("b"), func);
        aa_keymap::set_entry(&mut st.keymap, aa("d"), [aa_keymap::page::KEYBOARD, 0, 0x05, 0]);
    }
    let typed = vec![MacroStep::new(StepKind::KeyDown, 4, 20), MacroStep::new(StepKind::KeyUp, 4, 20)];
    let typed_entries = aa_macros::from_steps(&typed).unwrap();
    macros_written_elsewhere(&sim, &[Vec::new(), wheel(), typed_entries.clone()]);
    let mut d = driver(&sim, Some(&dir.0));

    // What the Key mapping and Macros pages start from.
    let c = d.contents().expect("read and sane");
    assert_eq!(c.base.actions, LayerMap::from([(led("d"), KeyAction::key(0x05))]));
    assert_eq!(c.base.fixed, [led("b")]);
    assert!(c.fn_layer.actions.is_empty() && c.fn_layer.fixed.is_empty(), "the factory Fn layer");
    assert_eq!(c.macros[..3], [MacroContents::Empty, MacroContents::Fixed(2), MacroContents::Steps(typed.clone())]);
    assert!(c.macros[3..].iter().all(|m| *m == MacroContents::Empty));

    // A save of the page as shown (D kept, A added): B's firmware function
    // stays; only A's slot changes.
    let before = sim.state().keymap.clone();
    let map = LayerMap::from([(led("d"), KeyAction::key(0x05)), (led("a"), KeyAction::key(0x06))]);
    d.apply_keymap(Layer::Base, &map).unwrap();
    let after = sim.state().keymap.clone();
    let changed: Vec<u8> =
        (0..128u8).filter(|&s| aa_keymap::entry(&before, s) != aa_keymap::entry(&after, s)).collect();
    assert_eq!(changed, [aa("a")]);
    assert_eq!(aa_keymap::entry(&after, aa("b")), func);
    // Even a map that names no key at all leaves it.
    d.apply_keymap(Layer::Base, &LayerMap::new()).unwrap();
    assert_eq!(aa_keymap::entry(&sim.state().keymap, aa("b")), func);
    assert_eq!(d.contents().unwrap().base.fixed, [led("b")]);

    // A macro save that leaves slot 1 empty keeps the wheel, byte for byte;
    // the others are as the app asked.
    let mine = vec![MacroStep::new(StepKind::KeyDown, 5, 20), MacroStep::new(StepKind::KeyUp, 5, 20)];
    d.write_macros(std::slice::from_ref(&mine)).unwrap();
    let back = d.keyboard_mut().read_macros().unwrap();
    assert_eq!(back[0], aa_macros::from_steps(&mine).unwrap());
    assert_eq!(back[1], wheel());
    assert!(back[2].is_empty(), "a macro the app shows goes when the app leaves it out");
    let c = d.contents().unwrap();
    assert_eq!(c.macros[1], MacroContents::Fixed(2));
    let before = c.fingerprint;
    // Not even a save that fills its slot replaces it: refused, nothing
    // written.
    let sent = sim.state().sent(cmd::SET_MACROS).len();
    let e = d.write_macros(&[Vec::new(), mine.clone()]).unwrap_err();
    assert_eq!(e.to_string(), macro_elsewhere(1));
    assert_eq!(sim.state().sent(cmd::SET_MACROS).len(), sent);
    assert_eq!(d.keyboard_mut().read_macros().unwrap()[1], wheel());
    // Another slot is the app's.
    d.write_macros(&[mine.clone(), Vec::new(), mine.clone()]).unwrap();
    assert_eq!(d.keyboard_mut().read_macros().unwrap()[2], aa_macros::from_steps(&mine).unwrap());
    assert_ne!(d.contents().unwrap().fingerprint, before, "a change shows in the fingerprint");
}

#[test]
fn a_save_made_against_keys_or_macros_changed_elsewhere_is_refused() {
    let dir = TempDir::new("changed-elsewhere");
    let sim = Sim::ak980();
    let mut d = driver(&sim, Some(&dir.0));
    let (keys, macros) = {
        let c = d.contents().unwrap();
        (c.keys_source, c.macros_source)
    };
    // The page's own source: saved.
    let a = LayerMap::from([(led("a"), KeyAction::key(0x05))]);
    d.apply_keymap_from(Layer::Base, &a, Some(&keys)).unwrap();
    let keys = d.contents().unwrap().keys_source;
    // Meanwhile AJAZZ's web tool sets B; the page still shows the old keys.
    aa_keymap::set_entry(&mut sim.state().keymap, aa("b"), [aa_keymap::page::KEYBOARD, 0, 0x06, 0]);
    let before = sim.state().keymap.clone();
    let e = d.apply_keymap_from(Layer::Base, &LayerMap::from([(led("c"), KeyAction::key(0x07))]), Some(&keys));
    assert_eq!(e.unwrap_err().to_string(), ERR_KEYS_CHANGED);
    assert_eq!(sim.state().keymap, before, "nothing written: B stays as AJAZZ's tool set it");
    // The fresh read went into the snapshot: the page can show B now.
    let c = d.contents().unwrap();
    assert_eq!(c.base.actions.get(&led("b")), Some(&KeyAction::key(0x06)));
    assert_ne!(c.keys_source, keys);
    // Against the new source the save goes.
    let both = LayerMap::from([
        (led("a"), KeyAction::key(0x05)),
        (led("b"), KeyAction::key(0x06)),
        (led("c"), KeyAction::key(0x07)),
    ]);
    d.apply_keymap_from(Layer::Base, &both, Some(&c.keys_source)).unwrap();
    assert_eq!(aa_keymap::entry(&sim.state().keymap, aa("c")), [aa_keymap::page::KEYBOARD, 0, 0x07, 0]);

    // The same for macros.
    let mine = vec![MacroStep::new(StepKind::KeyDown, 5, 20), MacroStep::new(StepKind::KeyUp, 5, 20)];
    macros_written_elsewhere(&sim, &[aa_macros::from_steps(&mine).unwrap()]);
    let e = d.write_macros_from(&[], Some(&macros)).unwrap_err();
    assert_eq!(e.to_string(), ERR_MACROS_CHANGED);
    assert_eq!(d.keyboard_mut().read_macros().unwrap()[0], aa_macros::from_steps(&mine).unwrap(), "not deleted");
    let c = d.contents().unwrap();
    assert_eq!(c.macros[0], MacroContents::Steps(mine.clone()));
    d.write_macros_from(&[mine.clone(), mine.clone()], Some(&c.macros_source)).unwrap();

    // A change made elsewhere on the Fn layer refuses a save of the base
    // layer too, before anything is written (a page saves both, base first).
    let keys = d.contents().unwrap().keys_source;
    aa_keymap::set_entry(&mut sim.state().fn_keymap, aa("q"), [aa_keymap::page::KEYBOARD, 0, 0x08, 0]);
    let base_before = sim.state().keymap.clone();
    let e = d.apply_keymap_from(Layer::Base, &LayerMap::from([(led("e"), KeyAction::key(0x09))]), Some(&keys));
    assert_eq!(e.unwrap_err().to_string(), ERR_KEYS_CHANGED);
    assert_eq!(sim.state().keymap, base_before, "nothing written, as the message says");
}

#[test]
fn the_keyboards_own_fn_functions_are_kept() {
    let dir = TempDir::new("builtin");
    let sim = Sim::ak980();
    // A firmware that keeps zeros for a factory entry (N5), and a key whose
    // factory firmware function was replaced in another program.
    let default_fn = sim.state().default_fn.clone();
    let func_keys: Vec<(u8, u8)> = Sim::model()
        .geometry
        .as_ref()
        .unwrap()
        .keys
        .iter()
        .filter(|k| k.id != "space" && k.id != "fn")
        .filter_map(|k| Some((k.led, k.aa?)))
        .filter(|&(_, slot)| aa_keymap::is_func(aa_keymap::entry(&default_fn, slot)))
        .collect();
    assert!(func_keys.len() >= 2, "the simulated Fn layer has firmware functions: {func_keys:?}");
    let ((zeroed_led, zeroed), (moved_led, moved)) = (func_keys[0], func_keys[1]);
    {
        let mut st = sim.state();
        aa_keymap::set_entry(&mut st.fn_keymap, zeroed, [0; 4]);
        aa_keymap::set_entry(&mut st.fn_keymap, moved, [aa_keymap::page::KEYBOARD, 0, 0x05, 0]);
    }
    let mut d = driver(&sim, Some(&dir.0));
    let c = d.contents().unwrap();
    assert!(c.fn_layer.builtin.contains(&led("space")), "the factory reset is the keyboard's own function");
    assert!(c.fn_layer.builtin.contains(&zeroed_led), "zeros are the factory function");
    assert_eq!(c.fn_layer.actions.get(&moved_led), Some(&KeyAction::key(0x05)));
    assert_eq!(c.fn_layer.pinned, [moved_led], "its default never comes back");
    assert!(c.fn_layer.fixed.is_empty());
    assert!(c.fn_layer.factory.is_empty() && c.base.factory.is_empty(), "the keyboard says it itself");
    // A map that names the factory reset, and one that names nothing (the
    // Default profile): neither writes over a firmware function, neither
    // fails on the key whose factory function can't come back.
    let before = sim.state().fn_keymap.clone();
    let kept = d.apply_keymap_from(Layer::Fn, &LayerMap::from([(led("space"), KeyAction::key(0x04))]), None).unwrap();
    assert!(kept >= 1);
    assert_eq!(sim.state().fn_keymap, before);
    d.apply_keymap_from(Layer::Fn, &LayerMap::new(), None).unwrap();
    assert_eq!(sim.state().fn_keymap, before, "nothing written");
    assert!(sim.state().sent(cmd::SET_FN_KEYMAP).is_empty());
}

/// The driver on a simulated AK980 V2 PRO as it answers on firmware 1.33.
fn v2_pro_133(sim: &Sim, dir: &TempDir) -> AaDriver {
    v2_pro_on(sim, dir, Sim::v2_pro_133_usb().release)
}

/// The same keyboard on firmware `release`, which answers the same.
fn v2_pro_on(sim: &Sim, dir: &TempDir, release: u16) -> AaDriver {
    sim.state().info[8..10].copy_from_slice(&release.to_le_bytes());
    let model = Sim::v2_pro_model();
    let usb = UsbIdentity { release, ..Sim::v2_pro_133_usb() };
    let t = AaTarget { record_id: model.id.clone(), usb, data_dir: Some(dir.0.clone()) };
    let mut d = AaDriver::new(AaPort::new(sim.command()), model, t).unwrap();
    d.connect(None);
    assert!(d.status().read_only.is_none(), "{:?}", d.status().read_only);
    d
}

/// An AK980 V2 PRO answers the factory Fn layer with zeros (report 43): its
/// own functions are nobody's choice, and no zeros go where they are.
#[test]
fn a_factory_fn_layer_that_says_nothing_is_not_the_users_doing() {
    let dir = TempDir::new("blank-fn");
    let sim = Sim::ak980_v2_pro_133();
    let own = sim.state().fn_keymap.clone();
    let mut d = v2_pro_133(&sim, &dir);
    let fn_keys = |d: &AaDriver| d.contents().unwrap().fn_layer;
    let c = fn_keys(&d);
    assert!(c.actions.is_empty() && c.fixed.is_empty() && c.pinned.is_empty(), "nobody set any: {:?}", c.actions);
    assert!(c.builtin.contains(&led("space")), "and the reset is the keyboard's own");
    assert!(!d.status().fn_layer_closed);
    // "Reset this layer", and a profile that names no key of it.
    let source = d.keys_source();
    d.apply_keymap_from(Layer::Fn, &LayerMap::new(), source.as_deref()).unwrap();
    d.apply_keymap(Layer::Fn, &LayerMap::new()).unwrap();
    assert!(sim.state().sent(cmd::SET_FN_KEYMAP).is_empty());

    // One with an action of its own takes another, and gets its first one
    // back by name, also after a restart; one with a firmware function
    // stays as it is.
    let layout = d.kb.layout().clone();
    let is = |led: u8, f: &dyn Fn([u8; 4]) -> bool| f(aa_keymap::entry(&own, layout.aa(led).unwrap()));
    let plain = |e: [u8; 4]| matches!(aa_keymap::decode(e), Binding::Action(a) if a != KeyAction::Default);
    let keys: Vec<u8> = layout.keys().iter().map(|k| k.led).filter(|&l| Some(l) != Some(led("fn"))).collect();
    let (shown, func) =
        (*keys.iter().find(|&&l| is(l, &plain)).unwrap(), *keys.iter().find(|&&l| is(l, &aa_keymap::is_func)).unwrap());
    // What 1.4.2 had taken for set by the user, and has in its profiles.
    let mut had: Vec<u8> = keys.iter().copied().filter(|&l| is(l, &plain)).collect();
    had.sort_unstable();
    assert_eq!(c.factory.keys().copied().collect::<Vec<_>>(), had);
    let mine = LayerMap::from([(shown, KeyAction::key(0x05)), (func, KeyAction::key(0x06))]);
    assert_eq!(d.apply_keymap_from(Layer::Fn, &mine, None).unwrap(), 1, "the firmware function is kept");
    assert_eq!(fn_keys(&d).factory, c.factory, "whatever the keys do now");
    assert_eq!(fn_keys(&d).actions, LayerMap::from([(shown, KeyAction::key(0x05))]));
    drop(d);
    let mut d = v2_pro_133(&sim, &dir);
    assert_eq!(fn_keys(&d).actions, LayerMap::from([(shown, KeyAction::key(0x05))]));
    let changed = d.for_backup(d.kb.snapshot().unwrap(), None);
    d.apply_keymap(Layer::Fn, &LayerMap::new()).unwrap();
    assert_eq!(sim.state().fn_keymap, own);

    // A backup goes back, and the first one too.
    d.restore(&changed, None, None, None).unwrap();
    assert_ne!(sim.state().fn_keymap, own);
    let (_, first) = backups_in(&dir.0).remove(0);
    d.restore(&first.snapshot, None, None, None).unwrap();
    assert_eq!(sim.state().fn_keymap, own);
    let zeros = |p: &Vec<u8>| p[9..9 + usize::from(p[3])].chunks(4).filter(|e| **e == [0; 4]).count();
    let had = own.chunks(4).filter(|e| **e == [0; 4]).count();
    let wrote: usize = sim.state().sent(cmd::SET_FN_KEYMAP).iter().map(|p| zeros(p)).sum();
    let tables = sim.state().sent(cmd::SET_FN_KEYMAP).iter().filter(|p| p[4..6] == [0, 0]).count();
    assert_eq!(wrote, had * tables, "no zero but where the keyboard had one");

    // Nothing tells: the layer is left alone, the rest works.
    let dir = TempDir::new("blank-fn-none");
    let mut d = v2_pro_133(&sim, &dir);
    d.kb.set_fn_before(None);
    assert!(d.status().fn_layer_closed && fn_keys(&d) == LayerContents::default());
    let n = sim.state().sent(cmd::SET_FN_KEYMAP).len();
    assert_eq!(d.apply_keymap_from(Layer::Fn, &mine, None).unwrap(), 2, "kept");
    assert_eq!(sim.state().sent(cmd::SET_FN_KEYMAP).len(), n);
    d.apply_keymap(Layer::Base, &LayerMap::from([(led("a"), KeyAction::key(0x05))])).unwrap();
}

/// The app's record says off, and the keys were painted in another program
/// since: a backup doesn't take the record's word for it.
#[test]
fn a_backup_of_keys_painted_elsewhere_is_not_noted_as_off() {
    let sim = Sim::ak980();
    let d = driver(&sim, None);
    let off = AaEffect::from_settings(&effect(0, [255, 0, 0])).unwrap();
    let mut snap = d.kb.snapshot().unwrap().clone();
    snap.effect_mode = None;
    snap.effect.0[0] = 0;
    for (levels, known) in [(off.levels(), Some(0)), ((5, 1, 0), None)] {
        let same = levels == off.levels();
        (snap.effect.0[9], snap.effect.0[10], snap.effect.0[11]) = levels;
        assert_eq!(d.for_backup(&snap, Some(off)).effect_mode, known, "levels as in the record: {same}");
    }
}

/// Keymotion's own record says when it wrote the Fn layer (device.rs).
fn fn_layer_written(dir: &TempDir) {
    let mut all = crate::settings::load_keymaps(&dir.0);
    all.models.entry(Sim::v2_pro_model().id.clone()).or_default().fn_layer.written_ms = Some(now_ms());
    crate::settings::save_keymaps(&dir.0, &all).unwrap();
}

/// A key of `d`'s Fn layer with an ordinary action of its own from the factory.
fn own_fn_key(d: &AaDriver, own: &[u8]) -> u8 {
    let layout = d.kb.layout();
    let plain =
        |e: [u8; 4]| matches!(aa_keymap::decode(e), Binding::Action(a) if a != KeyAction::Default && e != [0; 4]);
    let mut keys = layout.keys().iter().filter(|k| !layout.is_protected(k.aa));
    keys.find(|k| plain(aa_keymap::entry(own, k.aa))).unwrap().led
}

/// The first backup is made for each firmware, so after an update the one of
/// that firmware holds the keys the user set: what was there before them is in
/// the first one of all, or nowhere.
#[test]
fn an_update_does_not_make_the_users_fn_keys_the_keyboards_own() {
    let dir = TempDir::new("blank-fn-update");
    let sim = Sim::ak980_v2_pro_133();
    let own = sim.state().fn_keymap.clone();
    let mut d = v2_pro_133(&sim, &dir);
    let key = own_fn_key(&d, &own);
    let mine = LayerMap::from([(key, KeyAction::key(0x05))]);
    d.apply_keymap(Layer::Fn, &mine).unwrap();
    fn_layer_written(&dir);
    drop(d);
    for _ in 0..2 {
        // The second time there is a first backup of the new firmware too.
        let d = v2_pro_on(&sim, &dir, 0x0134);
        assert_eq!(d.contents().unwrap().fn_layer.actions, mine);
    }
    let mut d = v2_pro_on(&sim, &dir, 0x0134);
    d.apply_keymap(Layer::Fn, &LayerMap::new()).unwrap();
    assert_eq!(sim.state().fn_keymap, own);

    // The backups are gone, the record isn't: nothing tells, and the layer is
    // left alone, also once there is a backup again, with the user's keys.
    d.apply_keymap(Layer::Fn, &mine).unwrap();
    drop(d);
    std::fs::remove_dir_all(backups::dir(&dir.0)).unwrap();
    std::thread::sleep(Duration::from_millis(5));
    for release in [0x0134, 0x0134, 0x0135] {
        assert!(v2_pro_on(&sim, &dir, release).status().fn_layer_closed);
    }
    assert!(!backups_in(&dir.0).is_empty());
}

/// 1.4.2 reset a layer with zeros, and nobody knows what such a keyboard makes
/// of them: they are no factory function, and a reset puts that back by name.
#[test]
fn a_layer_reset_to_zeros_gets_its_functions_back_by_name() {
    let dir = TempDir::new("blank-fn-zeros");
    let sim = Sim::ak980_v2_pro_133();
    let own = sim.state().fn_keymap.clone();
    let d = v2_pro_133(&sim, &dir);
    let key = own_fn_key(&d, &own);
    let slot = d.kb.layout().aa(key).unwrap();
    drop(d);
    fn_layer_written(&dir);
    aa_keymap::set_entry(&mut sim.state().fn_keymap, slot, [0; 4]);
    let mut d = v2_pro_133(&sim, &dir);
    let off = LayerMap::from([(key, KeyAction::Disabled)]);
    assert_eq!(d.contents().unwrap().fn_layer.actions, off, "the page shows that it does nothing");
    // Saved as the page shows it, nothing goes.
    let n = sim.state().sent(cmd::SET_FN_KEYMAP).len();
    d.apply_keymap(Layer::Fn, &off).unwrap();
    assert_eq!(sim.state().sent(cmd::SET_FN_KEYMAP).len(), n);
    d.apply_keymap(Layer::Fn, &LayerMap::new()).unwrap();
    assert_eq!(sim.state().fn_keymap, own);
}

#[test]
fn nothing_is_taken_from_a_keyboard_that_does_not_look_right() {
    for (name, sim) in misbehaving() {
        let d = driver(&sim, None);
        assert!(d.contents().is_none(), "{name}");
    }
}

#[test]
fn restore_writes_the_backup_back_and_says_what_it_did() {
    let dir = TempDir::new("restore");
    let sim = Sim::ak980();
    let mut d = driver(&sim, Some(&dir.0));
    let (_, first) = backups_in(&dir.0).remove(0);
    d.apply_effect(&effect(2, [255, 0, 0])).unwrap();
    d.apply_keymap(Layer::Base, &LayerMap::from([(led("a"), KeyAction::key(0x05))])).unwrap();
    d.write_macros(&[vec![MacroStep::new(StepKind::KeyDown, 4, 20), MacroStep::new(StepKind::KeyUp, 4, 20)]]).unwrap();

    let mut d = Driver::<kb_transport::hid::HidChannel>::Aa(Box::new(d));
    let report = d.restore(&first.snapshot, None, None, None).unwrap();
    for section in ["base layer", "effect", "macros"] {
        assert!(report.written.contains(&section), "{section}: {:?}", report.written);
    }
    assert!(!report.written.contains(&"Fn layer"), "unchanged sections are not written");
    assert_eq!(sim.state().keymap, first.snapshot.keymap.0);
    assert_eq!(sim.state().effect[..12], FACTORY_EFFECT[..12]);
    let result = crate::dto::KeyboardRestoreResult::from(report);
    assert!(result.written.iter().any(|s| s == "base layer"));

    // The state before was backed up first.
    let all = backups_in(&dir.0);
    assert_eq!(all.len(), 2);
    assert_eq!(all[1].1.reason, backups::Reason::BeforeRestore);
    assert_eq!(aa_keymap::entry(&all[1].1.snapshot.keymap.0, aa("a")), [aa_keymap::page::KEYBOARD, 0, 0x05, 0]);
}

#[test]
fn a_restore_without_the_effects_colour_needs_one() {
    let dir = TempDir::new("restore-colour");
    let sim = Sim::ak980();
    sim.state().set_effect_by_another_tool(FACTORY_EFFECT);
    let mut d = driver(&sim, Some(&dir.0));
    let (_, first) = backups_in(&dir.0).remove(0);
    assert_eq!(first.snapshot.effect_color, None);
    d.apply_effect(&effect(2, [255, 0, 0])).unwrap();
    let writes_before = writes(&sim);
    let e = d.restore(&first.snapshot, None, None, None).unwrap_err();
    assert!(e.to_string().contains("does not report its effect colour"), "{e}");
    assert_eq!(writes(&sim), writes_before, "refused before anything was written");
    assert_eq!(backups_in(&dir.0).len(), 1, "no backup kept for a restore that did not happen");
    // With the colour given, it goes.
    let color = EffectColor { color: [0x00, 0x80, 0xFF], color_mode: 0 };
    let report = d.restore(&first.snapshot, Some(color), None, None).unwrap();
    assert!(report.written.contains(&"effect"));
    assert_eq!(sim.state().effect[..12], FACTORY_EFFECT[..12]);
}

#[test]
fn a_cut_upload_keeps_the_command_channel_quiet_for_a_while() {
    let dir = TempDir::new("cut");
    let sim = Sim::ak980();
    sim.state().upload_quiet = Duration::from_millis(100);
    let mut d = driver(&sim, Some(&dir.0));
    d.keyboard_mut().set_upload_cooldown(Duration::from_millis(250));
    let anim = ScreenAnimation::still(screen::test_pattern());
    let cancel = AtomicBool::new(false);
    let mut display = AaPort::new(sim.display());
    let e = d
        .upload_screen(
            &mut display,
            &anim,
            |done, _| {
                if done == 2 {
                    cancel.store(true, Ordering::SeqCst);
                }
            },
            &cancel,
        )
        .unwrap_err();
    assert!(e.to_string().starts_with("screen upload cancelled after 2 of"), "{e}");
    assert!(!e.is_transport(), "the command channel stays");
    // Nothing reaches the keyboard meanwhile, and that is no warning.
    let sent = sim.state().packets.len();
    let e = d.mirror_colors().unwrap_err();
    assert!(e.is_noise(), "{e}");
    assert!(e.to_string().starts_with("a screen upload stopped part-way; no commands for another"), "{e}");
    assert!(d.apply_effect(&effect(2, [1, 2, 3])).is_err());
    assert_eq!(sim.state().packets.len(), sent);
    assert!(d.in_quiet_time(), "refusals now are on purpose (no live-frame failure)");
    // Then the device information first, and on.
    std::thread::sleep(Duration::from_millis(300));
    assert!(!d.in_quiet_time());
    d.device_info().unwrap();
    assert_eq!(sim.state().packets[sent][2], cmd::DEVICE_INFO);
}

/// A screen channel whose writes fail like a stalled one.
struct Broken;

impl OutputPort for Broken {
    fn write(&mut self, _: &[u8]) -> kb_core::aa::Result<usize> {
        Err(AaError::Transport(kb_transport::TransportError::Refused("unplugged")))
    }
    fn read(&mut self, _: u32) -> kb_core::aa::Result<Option<Vec<u8>>> {
        Ok(None)
    }
}

#[test]
fn a_broken_screen_channel_leaves_the_command_channel_open() {
    let dir = TempDir::new("broken");
    let sim = Sim::ak980();
    let mut d = driver(&sim, Some(&dir.0));
    let anim = ScreenAnimation::still(screen::test_pattern());
    let e = d.upload_screen(&mut AaPort::new(Broken), &anim, |_, _| {}, &AtomicBool::new(false)).unwrap_err();
    assert!(matches!(e, Error::AaScreen(_)), "{e:?}");
    assert!(!e.is_transport(), "the screen channel goes, the command channel and its quiet time stay");
}

/// A port that slips a report nobody asked for in before every reply, as
/// another program on the same channel would: the reply to its own read of
/// the factory Fn layer.
struct Chatty(kb_core::aa::sim::SimPort, bool);

impl OutputPort for Chatty {
    fn write(&mut self, report: &[u8]) -> kb_core::aa::Result<usize> {
        self.1 = true;
        self.0.write(report)
    }
    fn read(&mut self, timeout_ms: u32) -> kb_core::aa::Result<Option<Vec<u8>>> {
        if std::mem::take(&mut self.1) {
            let mut r = vec![0u8; 64];
            r[..5].copy_from_slice(&[0x55, cmd::DEFAULT_FN, 0x38, 0x38, 0x01]);
            return Ok(Some(r));
        }
        self.0.read(timeout_ms)
    }
}

#[test]
fn replies_nobody_asked_for_raise_the_conflict_hint() {
    let mut w = ConflictWatch::default();
    let t = Instant::now();
    assert!(!w.note(t, 0));
    assert!(!w.note(t + Duration::from_secs(1), CONFLICT_THRESHOLD - 1) && !w.suspected);
    assert!(w.note(t + Duration::from_secs(2), CONFLICT_THRESHOLD) && w.suspected, "changed");
    // A quiet minute later the hint goes.
    assert!(w.note(t + CONFLICT_WINDOW * 2, CONFLICT_THRESHOLD) && !w.suspected);
    // Spread thinly over a long time: no hint.
    let mut w = ConflictWatch::default();
    for i in 0..30u64 {
        w.note(t + CONFLICT_WINDOW * i as u32 / 2, i);
        assert!(!w.suspected, "{i}");
    }

    // On a channel another program talks on: the reads count them.
    let dir = TempDir::new("chatty");
    let sim = Sim::ak980();
    let mut d = AaDriver::new(AaPort::new(Chatty(sim.command(), false)), Sim::model(), target(Some(&dir.0))).unwrap();
    d.connect(None);
    assert!(d.status().other_program_suspected);
    assert_eq!(d.read_only(), None, "a hint, nothing is blocked");
    assert!(d.diagnostics().iter().any(|l| l.contains("another program suspected: true")));
}

#[test]
fn the_device_information_reports_what_is_known() {
    let mut raw = [0u8; kb_protocol::aa::info::LEN];
    raw[..kb_protocol::aa::info::FIRMWARE_769_CABLE.len()].copy_from_slice(&kb_protocol::aa::info::FIRMWARE_769_CABLE);
    let i = DeviceInfo::parse(&raw).unwrap();
    let r = device_report(&i, true);
    // No frame limit in the shared part of 769's reply: the app's 140.
    assert_eq!((r.battery, r.charge, r.screen_max_frames), (Some(100), None, Some(140)));
    let charging = DeviceInfo { charge_status: 1, battery_level: 40, tft_max_frames: 120, ..i };
    let r = device_report(&charging, true);
    assert_eq!((r.battery, r.charge, r.screen_max_frames), (Some(40), Some(ChargeState::Charging), Some(120)));
    // An untried firmware that reports no limit: a still picture only; one
    // that does: its own.
    let v2 = DeviceInfo { pid: 0x8802, version: 0x0129, ..i };
    assert_eq!(device_report(&v2, true).screen_max_frames, Some(1));
    assert_eq!(device_report(&DeviceInfo { tft_max_frames: 146, ..v2 }, true).screen_max_frames, Some(140));
    assert_eq!(device_report(&DeviceInfo { tft_max_frames: 30, ..v2 }, true).screen_max_frames, Some(30));
    assert_eq!(device_report(&DeviceInfo { battery_level: 0xFF, ..i }, true).battery, None);
    // 0 on the cable is no level, as the AK980 V2 PRO says it; 1 is one.
    assert_eq!(device_report(&DeviceInfo { battery_level: 0, ..i }, true).battery, None);
    assert_eq!(device_report(&DeviceInfo { battery_level: 1, ..i }, true).battery, Some(1));
    // Charging is said apart from the level.
    let empty = device_report(&DeviceInfo { battery_level: 0, charge_status: 1, ..i }, true);
    assert_eq!((empty.battery, empty.charge), (None, Some(ChargeState::Charging)));
    // Macro memory for the editor: firmware 769 one page (624), a keyboard
    // that does not vouch for its size 512.
    assert_eq!(device_report(&DeviceInfo { macro_space_size: 0x0C00, ..i }, true).macro_bytes, Some(624));
    assert_eq!(device_report(&v2, true).macro_bytes, Some(512));
    // No "waiting for an update" field on firmware 769: the byte changes
    // nothing.
    assert_eq!(device_report(&DeviceInfo { firmware_status: 1, ..i }, true), device_report(&i, true));
    // The screen: as listed, the other way round, or none.
    let screen = |direction: u8, order: u8| {
        device_report(&DeviceInfo { tft_direction: direction, tft_color_byte_order: order, ..i }, true).screen
    };
    assert_eq!((screen(0, 0), screen(0, 1)), (ReportedScreen::AsListed, ReportedScreen::AsListed));
    assert_eq!((screen(1, 0), screen(1, 1)), (ReportedScreen::Turned, ReportedScreen::Turned));
    assert_eq!((screen(255, 0), screen(255, 7)), (ReportedScreen::Missing, ReportedScreen::Missing));
    assert_eq!((screen(2, 0), screen(0, 2)), (ReportedScreen::AsListed, ReportedScreen::AsListed));
    // Wired: whatever the byte says, there is no battery (issue #374).
    let wired = device_report(&DeviceInfo { battery_level: 16, charge_status: 1, ..i }, false);
    assert_eq!((wired.battery, wired.charge), (None, None));
}

#[test]
fn backups_keep_the_first_and_the_newest() {
    let dir = TempDir::new("prune");
    let sim = Sim::ak980();
    let d = driver(&sim, Some(&dir.0));
    let first = backups_in(&dir.0)[0].0.clone();
    let snap = d.kb.snapshot().unwrap().clone();
    let t = target(Some(&dir.0));
    let mut saved = Vec::new();
    for _ in 0..7 {
        let b = backups::KeyboardBackup::new(&t, backups::Reason::BeforeRestore, snap.clone());
        saved.push(backups::save(&backups::dir(&dir.0), &b).unwrap());
        backups::prune(&backups::dir(&dir.0), t.usb, &[]);
    }
    let names: Vec<String> = backups_in(&dir.0).into_iter().map(|(n, _)| n).collect();
    assert_eq!(names.len(), backups::KEPT);
    assert_eq!(names[0], first, "the one from before the first write stays");
    assert_eq!(names[1..], saved[saved.len() - (backups::KEPT - 1)..], "then the newest");
    // Another keyboard's backups are its own.
    let other = AaTarget { usb: UsbIdentity { pid: 0x8009, ..Sim::usb() }, ..t };
    let b = backups::KeyboardBackup::new(&other, backups::Reason::FirstConnect, snap);
    backups::save(&backups::dir(&dir.0), &b).unwrap();
    backups::prune(&backups::dir(&dir.0), other.usb, &[]);
    assert_eq!(backups_in(&dir.0).len(), backups::KEPT + 1);
    // Only backup names are opened.
    for bad in ["../keymap.json", "aa-8039-0301-x.json", "aa-8039-0301-1.json/..", "keymap.json"] {
        assert!(backups::load(&backups::dir(&dir.0), bad).is_err(), "{bad}");
    }
}

#[test]
fn a_macro_save_that_stopped_part_way_leaves_the_keyboard_writable() {
    // What such a save leaves (its first chunk, the table's start, landed;
    // the rest of the page is erased): two pointers to erased flash.
    let sim = Sim::ak980();
    {
        let mut s = sim.state();
        s.macros[..1024].fill(0xFF);
        s.macros[..56].fill(0);
        s.macros[..4].copy_from_slice(&400u32.to_le_bytes());
        s.macros[4..8].copy_from_slice(&412u32.to_le_bytes());
    }
    let dir = TempDir::new("macro-cut");
    let mut d = driver(&sim, Some(&dir.0));
    assert_eq!(d.read_only(), None, "{:?}", d.diagnostics());
    let empty = |d: &AaDriver| d.diagnostics().into_iter().find(|l| l.starts_with("macro slots read as empty"));
    assert!(empty(&d).is_some_and(|l| l.ends_with(": 0, 1")), "{:?}", empty(&d));
    assert_eq!(backups_in(&dir.0).len(), 1, "backed up, the two slots as empty");
    // The next save repairs the table.
    d.write_macros(&[vec![MacroStep::new(StepKind::KeyDown, 4, 20), MacroStep::new(StepKind::KeyUp, 4, 20)]]).unwrap();
    assert_eq!(empty(&d), None);
    assert_eq!(&sim.state().macros[4..8], &[0; 4]);
}

#[test]
fn a_keymap_save_that_stopped_part_way_is_repaired_by_the_next_save() {
    for layer in [Layer::Base, Layer::Fn] {
        let sim = Sim::ak980();
        {
            // The first chunk landed; the rest of the page is erased (the
            // Fn key, two of the knob's slots, Fn+Space's factory reset).
            let mut s = sim.state();
            let t = if layer == Layer::Base { &mut s.keymap } else { &mut s.fn_keymap };
            t[56..].fill(0xFF);
        }
        let dir = TempDir::new(&format!("keymap-cut-{layer:?}"));
        let mut d = driver(&sim, Some(&dir.0));
        assert_eq!(d.read_only(), None, "{layer:?}: {:?}", d.diagnostics());
        let c = d.contents().expect("contents");
        let shown = if layer == Layer::Base { &c.base } else { &c.fn_layer };
        assert!(shown.fixed.is_empty(), "{layer:?}: erased slots are no keys set elsewhere");
        if layer == Layer::Fn {
            assert!(shown.builtin.contains(&led("space")), "the factory reset comes back");
        }
        // The records ask for nothing new: the save still repairs the layer.
        d.apply_keymap(layer, &LayerMap::new()).unwrap();
        let s = sim.state();
        let (t, factory) =
            if layer == Layer::Base { (&s.keymap, &s.factory_keymap) } else { (&s.fn_keymap, &s.default_fn) };
        assert_eq!(t, factory, "{layer:?}");
    }
}

#[test]
fn beta_1s_live_lights_note_is_removed_at_start() {
    let dir = TempDir::new("beta1-note");
    std::fs::write(dir.0.join("aa-live-armed.json"), "{}").unwrap();
    std::fs::write(dir.0.join("lighting.json"), "{}").unwrap();
    remove_beta1_live_note(&dir.0);
    assert!(!dir.0.join("aa-live-armed.json").exists());
    assert!(dir.0.join("lighting.json").exists(), "nothing else");
    // None there: nothing to do.
    remove_beta1_live_note(&dir.0);
}

#[test]
fn the_diagnostics_hold_no_keymap_macro_or_per_key_content() {
    let dir = TempDir::new("diagnostics");
    let sim = Sim::ak980();
    let mut d = driver(&sim, Some(&dir.0));
    d.apply_per_key(vec![(led("esc"), [0x12, 0x34, 0x56])], 5).unwrap();
    let text = d.diagnostics().join("\n");
    for part in [
        "ajazz-ak980-pro.aa on USB 8039, firmware 3.01",
        "device information (0x10, 48 bytes, full",
        "per-key table (0x14, 512 bytes, full",
        "writes: allowed",
        "backup: aa-8039-0301-",
    ] {
        assert!(text.contains(part), "{part}:\n{text}");
    }
    assert!(!text.contains("12 34 56") && !text.contains("123456"), "{text}");
    assert!(!text.contains("failed a check") && !text.contains("failed read"), "{text}");
}

/// A read that fails the check: the report says why in a few lines, shows
/// the effect whole, and names the read kept for the developer, which is
/// no backup.
#[test]
fn a_failed_read_is_kept_and_named_in_the_report() {
    let dir = TempDir::new("failed-read");
    let sim = Sim::ak980();
    sim.state().strange_keys();
    let d = driver(&sim, Some(&dir.0));
    let lines = d.diagnostics();
    let text = lines.join("\n");
    let kept = lines.iter().find_map(|l| l.strip_prefix("failed read saved in the app's data folder: ")).expect(&text);
    let name = kept.rsplit(['\\', '/']).next().unwrap();
    assert!(dir.0.join("keyboard-reads").join(name).is_file(), "{kept}");
    assert!(backups_in(&dir.0).is_empty(), "not a backup");
    for part in ["did not pass the sanity check (", "unknown entry page 0x04", "effect (0x13, 16 bytes, full"] {
        assert!(text.contains(part), "{part}:\n{text}");
    }
    assert!(text.contains("writes: refused, the keyboard does not look as expected (above)"), "{text}");
    // The same read on the next connect keeps the one file.
    let again = driver(&sim, Some(&dir.0));
    assert!(again.diagnostics().iter().any(|l| l.ends_with(name)));
    assert_eq!(std::fs::read_dir(dir.0.join("keyboard-reads")).unwrap().count(), 1);
}

// ---------------------------------------------------------------- review of #195

fn names(dir: &Path) -> Vec<String> {
    backups_in(dir).into_iter().map(|(n, _)| n).collect()
}

/// A channel whose USB handle dies after `left` more writes: every write
/// from then on fails as a stalled one does.
pub(crate) struct Dying {
    pub port: kb_core::aa::sim::SimPort,
    pub left: usize,
}

impl OutputPort for Dying {
    fn write(&mut self, report: &[u8]) -> kb_core::aa::Result<usize> {
        if self.left == 0 {
            return Err(AaError::Transport(kb_transport::TransportError::Refused("the handle died")));
        }
        self.left -= 1;
        self.port.write(report)
    }
    fn read(&mut self, timeout_ms: u32) -> kb_core::aa::Result<Option<Vec<u8>>> {
        self.port.read(timeout_ms)
    }
}

/// A keyboard that sends a status notice (`55 FA`) before every reply.
struct Noticing(kb_core::aa::sim::SimPort, bool);

impl OutputPort for Noticing {
    fn write(&mut self, report: &[u8]) -> kb_core::aa::Result<usize> {
        self.1 = true;
        self.0.write(report)
    }
    fn read(&mut self, timeout_ms: u32) -> kb_core::aa::Result<Option<Vec<u8>>> {
        if std::mem::take(&mut self.1) {
            let mut r = vec![0u8; 64];
            r[..3].copy_from_slice(&[0x55, 0xFA, 0x01]);
            return Ok(Some(r));
        }
        self.0.read(timeout_ms)
    }
}

#[test]
fn a_keyboard_holding_what_keymotion_had_not_seen_is_backed_up_again() {
    use backups::Reason::{Changed, FirstConnect};
    let dir = TempDir::new("seen");
    let reasons = || backups_in(&dir.0).into_iter().map(|(_, b)| b.reason).collect::<Vec<_>>();
    let sim = Sim::ak980();
    let mut d = driver(&sim, Some(&dir.0));
    assert_eq!(reasons(), [FirstConnect]);
    let first = backups_in(&dir.0).remove(0).0;

    // Keymotion's own writes are noted: the next connection finds the
    // keyboard as Keymotion left it, and takes no backup.
    d.apply_per_key(vec![(led("esc"), [255, 0, 0])], 3).unwrap();
    drop(d);
    let d = driver(&sim, Some(&dir.0));
    assert_eq!(reasons(), [FirstConnect]);
    assert!(d.read_only().is_none());
    drop(d);

    // Another keyboard of the same model and firmware (same USB ids): it
    // holds other colours, so it gets a backup of its own before anything
    // is written; the first backup stays the first.
    let other = Sim::ak980();
    let d = driver(&other, Some(&dir.0));
    assert_eq!(reasons(), [FirstConnect, Changed]);
    assert_eq!(backups::first_of(&backups::dir(&dir.0), Sim::usb()), Some(first));
    let (_, changed) = backups_in(&dir.0).remove(1);
    assert_eq!(backups::fingerprint(&changed.snapshot), backups::fingerprint(d.kb.snapshot().unwrap()));
    assert!(d.read_only().is_none(), "writes stay open");
    drop(d);

    // Seen once, it is the keyboard Keymotion knows now: no third backup.
    let _d = driver(&other, Some(&dir.0));
    assert_eq!(reasons(), [FirstConnect, Changed]);

    // A change made in another program shows the same way.
    other.state().per_key[4] ^= 0x40;
    let _d = driver(&other, Some(&dir.0));
    assert_eq!(reasons(), [FirstConnect, Changed, Changed]);
}

#[test]
fn a_backup_from_before_keymotion_noted_what_it_saw_is_compared_with_the_keyboard() {
    use backups::Reason::{Changed, FirstConnect};
    let dir = TempDir::new("no-seen");
    let reasons = || backups_in(&dir.0).into_iter().map(|(_, b)| b.reason).collect::<Vec<_>>();
    // What 1.3.x left: a backup from the first connection, nothing seen
    // (`aa-seen.json` came with 1.4.0).
    let seen = backups::dir(&dir.0).join("aa-seen.json");
    let sim = Sim::ak980();
    drop(driver(&sim, Some(&dir.0)));
    assert_eq!(reasons(), [FirstConnect]);
    std::fs::remove_file(&seen).unwrap();

    // The keyboard holds what was backed up: no second backup, and what it
    // holds is noted from now on.
    drop(driver(&sim, Some(&dir.0)));
    assert_eq!(reasons(), [FirstConnect]);
    assert!(seen.exists());

    // It holds something else (written by 1.3.x, or in another program):
    // backed up again before anything is written over it.
    std::fs::remove_file(&seen).unwrap();
    sim.state().per_key[4] ^= 0x40;
    let d = driver(&sim, Some(&dir.0));
    assert_eq!(reasons(), [FirstConnect, Changed]);
    let (_, changed) = backups_in(&dir.0).remove(1);
    assert_eq!(backups::fingerprint(&changed.snapshot), backups::fingerprint(d.kb.snapshot().unwrap()));
    assert!(seen.exists());
    assert!(d.read_only().is_none(), "writes stay open");
    drop(d);

    // Compared with the newest backup, not the first: as that one, no third.
    std::fs::remove_file(&seen).unwrap();
    let _d = driver(&sim, Some(&dir.0));
    assert_eq!(reasons(), [FirstConnect, Changed]);
}

#[test]
fn a_refused_restore_removes_no_backup_and_the_first_stays_first() {
    let dir = TempDir::new("restore-prune");
    let sim = Sim::ak980();
    sim.state().set_effect_by_another_tool(FACTORY_EFFECT);
    let mut d = driver(&sim, Some(&dir.0));
    let bdir = backups::dir(&dir.0);
    let (first, first_backup) = backups_in(&dir.0).remove(0);
    let t = target(Some(&dir.0));
    let snap = d.kb.snapshot().unwrap().clone();
    // One saved while the PC clock said earlier than at the first connect.
    let mut early = backups::KeyboardBackup::new(&t, backups::Reason::BeforeRestore, snap.clone());
    early.saved_at_ms = first_backup.saved_at_ms - 60_000;
    let early = backups::save(&bdir, &early).unwrap();
    let others: Vec<String> = (0..3)
        .map(|_| {
            let b = backups::KeyboardBackup::new(&t, backups::Reason::BeforeRestore, snap.clone());
            backups::save(&bdir, &b).unwrap()
        })
        .collect();
    let all = names(&dir.0);
    assert_eq!(all.len(), backups::KEPT);
    assert_eq!(all[0], early, "it sorts before the first");
    assert_eq!(backups::first_of(&bdir, Sim::usb()), Some(first.clone()), "the first by why it was taken");

    // The backup's effect colour is unknown and the keyboard's effect
    // differs: refused before anything is written, and nothing is pruned.
    d.apply_effect(&effect(2, [255, 0, 0])).unwrap();
    let source = others[0].clone();
    let restoring = backups::load(&bdir, &source).unwrap();
    let e = d.restore(&restoring.snapshot, None, None, Some(&source)).unwrap_err();
    assert!(e.to_string().contains("does not report its effect colour"), "{e}");
    assert_eq!(names(&dir.0), all, "a refused restore removes no backup");

    // The try again with a colour goes: the file restored and the first stay.
    let color = EffectColor { color: [0x00, 0x80, 0xFF], color_mode: 0 };
    d.restore(&restoring.snapshot, Some(color), None, Some(&source)).unwrap();
    let after = names(&dir.0);
    assert_eq!(after.len(), backups::KEPT, "{after:?}");
    assert!(after.contains(&first) && after.contains(&source), "{after:?}");
    assert!(!after.contains(&early), "the oldest other one went: {after:?}");
}

#[test]
fn a_channel_the_full_read_left_dead_is_handed_back_to_be_opened_again() {
    let dir = TempDir::new("dead-channel");
    let sim = Sim::ak980();
    let port = Dying { port: sim.command(), left: 3 };
    let mut d = AaDriver::new(AaPort::new(port), Sim::model(), target(Some(&dir.0))).unwrap();
    d.connect(None);
    assert!(d.take_reopen().is_some_and(|e| e.needs_reopen()));
    // A write: the read again fails the same way, and the actor hears it
    // as a transport error (it drops the handle), not as "does not look
    // as expected".
    let e = d.apply_effect(&effect(2, [1, 2, 3])).unwrap_err();
    assert!(e.is_transport(), "{e}");
}

#[test]
fn replies_that_queue_up_on_an_idle_keyboard_still_count() {
    let mut w = ConflictWatch::default();
    let t = Instant::now();
    w.note(t, 0);
    // Asked again only after a minute, with 25 replies nobody asked for.
    assert!(w.note(t + CONFLICT_WINDOW + Duration::from_secs(1), 25) && w.suspected);

    // The keyboard's own notices are not another program.
    let dir = TempDir::new("notices");
    let sim = Sim::ak980();
    let mut d = AaDriver::new(AaPort::new(Noticing(sim.command(), false)), Sim::model(), target(Some(&dir.0))).unwrap();
    d.connect(None);
    assert!(d.kb.notices_reported() >= CONFLICT_THRESHOLD, "{}", d.kb.notices_reported());
    assert!(!d.status().other_program_suspected);
}

// ---------------------------------------------------------------- second check of #195

#[test]
fn restores_that_stop_part_way_do_not_pile_up_backups() {
    let dir = TempDir::new("restore-incomplete");
    let sim = Sim::ak980();
    let mut d = driver(&sim, Some(&dir.0));
    let bdir = backups::dir(&dir.0);
    let first = names(&dir.0).remove(0);
    let t = target(Some(&dir.0));
    let snap = d.kb.snapshot().unwrap().clone();
    let others: Vec<String> = (0..backups::KEPT - 1)
        .map(|_| {
            let b = backups::KeyboardBackup::new(&t, backups::Reason::BeforeRestore, snap.clone());
            backups::save(&bdir, &b).unwrap()
        })
        .collect();
    assert_eq!(names(&dir.0).len(), backups::KEPT);
    // The keyboard's keymap differs from the backups', and it does not keep
    // keymap writes: every try stops in the base layer.
    d.apply_keymap(Layer::Base, &LayerMap::from([(led("a"), KeyAction::key(0x05))])).unwrap();
    sim.state().faults.ignore_writes = Some(cmd::SET_KEYMAP);
    let source = others[0].clone();
    let restoring = backups::load(&bdir, &source).unwrap();
    for i in 0..3 {
        let e = d.restore(&restoring.snapshot, None, None, Some(&source)).unwrap_err();
        assert!(e.to_string().starts_with("the restore stopped while writing the base layer"), "{e}");
        let now = names(&dir.0);
        assert_eq!(now.len(), backups::KEPT, "try {i}: {now:?}");
        assert!(now.contains(&first) && now.contains(&source), "try {i}: {now:?}");
    }
}

// ---------------------------------------------------------------- firmware 769 (beta.2)

#[test]
fn live_lights_switch_nothing_and_write_nothing() {
    // Firmware 769 shows frames in any effect mode: no switch to per-key
    // mode, no note, no hold, nothing put back.
    let dir = TempDir::new("live");
    let sim = Sim::ak980();
    let mut d = driver(&sim, Some(&dir.0));
    d.live_starting();
    for _ in 0..3 {
        d.live_frame(vec![(led("esc"), [9, 9, 9])]).unwrap();
    }
    let s = sim.state().clone();
    assert!(s.frames.last().expect("a frame").1, "shown");
    assert!(s.sent(cmd::SET_EFFECT).is_empty(), "the effect stays as it is");
    assert_eq!(s.effect, FACTORY_EFFECT);
    assert_eq!(writes(&sim), s.sent(cmd::REALTIME).len(), "frames only");
    let status = d.status();
    assert!(status.live_lights_off.is_none(), "{status:?}");
    assert!(d.diagnostics().iter().any(|l| l == "live lights: frames streaming"));
    assert!(!dir.0.join("aa-live-armed.json").exists(), "no note on disk");
    // The stream ends: nothing is due, nothing goes back.
    d.live_stopped();
    assert_eq!(d.next_due(), None);
    d.run_due(&|| None).unwrap();
    assert_eq!(sim.state().sent(cmd::SET_EFFECT).len(), 0);
}

#[test]
fn live_lights_show_on_a_read_only_keyboard_too() {
    // Frames store nothing: the sanity check, which guards flash, does not
    // hold them back.
    let dir = TempDir::new("live-read-only");
    let sim = Sim::ak980();
    sim.state().strange_keys();
    let mut d = driver(&sim, Some(&dir.0));
    assert!(d.read_only().is_some());
    d.live_starting();
    d.live_frame(vec![(led("esc"), [9, 9, 9])]).unwrap();
    assert!(sim.state().frames.last().is_some_and(|f| f.1));
    assert_eq!(d.status().live_lights_off, None);
    assert!(sim.state().sent(cmd::SET_EFFECT).is_empty());
}

#[test]
fn live_lights_wait_while_the_keyboard_ignores_writes() {
    // Just switched on (or reset): frames are held back, and the UI hears
    // why, until the keyboard takes them.
    let dir = TempDir::new("live-settling");
    let sim = Sim::ak980();
    let mut d = driver(&sim, Some(&dir.0));
    d.keyboard_mut().set_settle(Duration::from_millis(150));
    d.live_starting();
    d.live_frame(vec![(led("esc"), [9, 9, 9])]).unwrap();
    assert!(sim.state().sent(cmd::REALTIME).is_empty());
    assert_eq!(d.status().live_lights_off, Some(LiveLightsOff::Blocked { reason: LIVE_SETTLING.into() }));
    std::thread::sleep(Duration::from_millis(200));
    d.live_frame(vec![(led("esc"), [9, 9, 9])]).unwrap();
    assert!(sim.state().frames.last().is_some_and(|f| f.1));
    assert_eq!(d.status().live_lights_off, None);
}

#[test]
fn live_lights_wait_out_the_quiet_time_after_a_cut_upload() {
    let dir = TempDir::new("quiet-live");
    let sim = Sim::ak980();
    sim.state().upload_quiet = Duration::from_millis(100);
    let mut d = driver(&sim, Some(&dir.0));
    d.keyboard_mut().set_upload_cooldown(Duration::from_millis(250));
    let anim = ScreenAnimation::still(screen::test_pattern());
    let cancel = AtomicBool::new(false);
    let mut display = AaPort::new(sim.display());
    let progress = |done, _| {
        if done == 2 {
            cancel.store(true, Ordering::SeqCst);
        }
    };
    d.upload_screen(&mut display, &anim, progress, &cancel).unwrap_err();
    let status = d.status();
    d.live_starting();
    for _ in 0..5 {
        d.live_frame(vec![(led("esc"), [1, 1, 1])]).unwrap();
        assert_eq!(d.status(), status, "nothing changes for the UI meanwhile");
    }
    assert!(!d.diagnostics().iter().any(|l| l.contains("no commands for another")), "no error noted");
    assert!(sim.state().sent(cmd::REALTIME).is_empty());
    // Once it is over (not 30 s later), the next frame shows.
    std::thread::sleep(Duration::from_millis(300));
    d.live_frame(vec![(led("esc"), [1, 1, 1])]).unwrap();
    assert!(sim.state().frames.last().is_some_and(|f| f.1));
}

#[test]
fn a_backup_keeps_the_effect_mode_the_app_knows() {
    // Per-key colours saved from Keymotion in an earlier run: the keyboard
    // reads mode 0, which off would read too. The app's lighting record
    // says 128, and the first backup keeps that, not "off".
    let dir = TempDir::new("backup-mode");
    let sim = Sim::ak980();
    let pk = [128, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0, 4, 3, 0, 0, 0, 0xAA, 0x55];
    sim.state().set_effect_by_another_tool(pk);
    let app = AaEffect::decode(&pk).unwrap();
    let mut d = AaDriver::new(AaPort::new(sim.command()), Sim::model(), target(Some(&dir.0))).unwrap();
    d.connect(Some(app));
    let (_, b) = &backups_in(&dir.0)[0];
    assert_eq!((b.snapshot.effect.0[0], b.snapshot.effect_mode), (0, Some(128)));
    assert_eq!(b.snapshot.effect().unwrap().mode, 128);
    // A record of another mode (or other levels) tells nothing.
    let dir = TempDir::new("backup-mode-other");
    let mut d = AaDriver::new(AaPort::new(sim.command()), Sim::model(), target(Some(&dir.0))).unwrap();
    d.connect(Some(AaEffect { mode: 1, ..app }));
    assert_eq!(backups_in(&dir.0)[0].1.snapshot.effect_mode, None);

    // The backup before a restore keeps it too.
    let backup = backups_in(&dir.0).remove(0).1;
    d.restore(&backup.snapshot, None, Some(app), None).unwrap();
    let before = backups_in(&dir.0).into_iter().find(|(_, b)| b.reason == backups::Reason::BeforeRestore);
    assert_eq!(before.map(|(_, b)| b.snapshot.effect_mode), Some(Some(128)));
}

/// The test guide's own checks (app/src/lib/aaGuideRules.ts): a save of
/// each kind is timed only once the keyboard read it back as written, and
/// a restore counts as a restore, not as a save of what it put back.
#[test]
fn only_saves_that_read_back_are_timed() {
    let dir = TempDir::new("read-back");
    let sim = Sim::ak980();
    let mut d = driver(&sim, Some(&dir.0));
    let (_, first) = backups_in(&dir.0).remove(0);
    assert_eq!(d.status().read_back, AaReadBack::default());
    assert!(d.diagnostics().iter().any(|l| l == "saves read back as written since connected: none yet"));

    // Echoed but not kept: the read-back fails, nothing is timed.
    sim.state().faults.ignore_writes = Some(cmd::SET_EFFECT);
    d.apply_effect(&effect(2, [255, 0, 0])).unwrap_err();
    assert_eq!(d.status().read_back.effect, None);
    sim.state().faults.ignore_writes = None;

    let before = now_ms();
    d.apply_per_key(vec![(led("esc"), [1, 2, 3])], 4).unwrap();
    d.apply_effect(&effect(2, [255, 0, 0])).unwrap();
    d.apply_keymap(Layer::Base, &LayerMap::from([(led("a"), KeyAction::key(0x05))])).unwrap();
    d.write_macros(&[vec![MacroStep::new(StepKind::KeyDown, 4, 20), MacroStep::new(StepKind::KeyUp, 4, 20)]]).unwrap();
    let (held, _) = d.settings().unwrap();
    d.write_settings(held, OptionsPick { sleep: Some(1), response: None }, || ()).unwrap();
    let saved = d.status().read_back;
    for (kind, at) in [
        ("effect", saved.effect),
        ("per-key", saved.per_key),
        ("keymap", saved.keymap),
        ("macros", saved.macros),
        ("settings", saved.settings),
    ] {
        assert!(at.is_some_and(|t| t >= before), "{kind}: {saved:?}");
    }
    assert_eq!(saved.restore, None);
    let line = "saves read back as written since connected: effect, per-key colours, keymap, macros, its own settings";
    assert!(d.diagnostics().iter().any(|l| l == line), "{:?}", d.diagnostics());

    // A restore on a fresh connection (nothing saved since): only the
    // restore is timed, though it wrote the keymap, the effect, the per-key
    // table and the macros back.
    let mut fresh = driver(&sim, Some(&dir.0));
    assert_eq!(fresh.status().read_back, AaReadBack::default());
    let report = fresh.restore(&first.snapshot, None, None, None).unwrap();
    assert!(report.written.len() >= 4, "{:?}", report.written);
    let after = fresh.status().read_back;
    assert!(after.restore.is_some_and(|t| t >= before), "{after:?}");
    assert_eq!(AaReadBack { restore: None, ..after }, AaReadBack::default(), "{after:?}");
    assert!(fresh.diagnostics().iter().any(|l| l == "saves read back as written since connected: restore"));
}

/// What a settings write replaces is on disk before anything goes, whole,
/// and for as long as the keyboard may be without one.
#[test]
fn what_a_settings_write_replaces_is_kept_until_it_is_through() {
    let dir = TempDir::new("kept-settings");
    let sim = Sim::ak980();
    let kept = || backups::kept_options(&backups::dir(&dir.0), Sim::usb());
    let pick = |sleep| OptionsPick { sleep: Some(sleep), response: None };
    let set = |d: &mut AaDriver, sleep| {
        let (held, _) = d.settings().expect("read when it was opened");
        d.write_settings(held, pick(sleep), || ())
    };
    let mut d = driver(&sim, Some(&dir.0));
    let before = sim.state().options;
    let (held, _) = d.settings().unwrap();
    d.write_settings(held, pick(1), || assert_eq!(kept()[0].old.0, before)).unwrap();
    assert!(kept().is_empty(), "through");
    // Echoed and not done: it still holds a whole one.
    sim.state().faults.ignore_writes = Some(cmd::SET_OPTIONS);
    set(&mut d, 5).unwrap_err();
    assert!(kept().is_empty());
    sim.state().faults.ignore_writes = None;

    // The cable out at that moment: kept, after a restart too, whatever is
    // written to another keyboard of the model meanwhile.
    for through in [0, 28, 56] {
        let sim = Sim::ak980();
        let mut d = driver(&sim, Some(&dir.0));
        sim.state().faults.cut_options = Some(through);
        set(&mut d, 30).unwrap_err();
        assert_eq!(kept()[0].old.0, before, "{through}");
        assert_eq!((kept()[0].new.0[3], kept()[0].new.0[4]), (30, 2), "{through}");
    }
    assert_eq!(kept().len(), 3);
    let other = Sim::ak980();
    set(&mut driver(&other, Some(&dir.0)), 10).unwrap();
    assert_eq!(kept().len(), 3);
    let report = driver(&other, Some(&dir.0)).diagnostics();
    assert_eq!(report.iter().filter(|l| l.contains("not known to be through")).count(), 3);
    // Another keyboard that holds what one of them was to hold, with other
    // keys, settles nothing; the one it happened on does.
    other.state().options = kept()[0].new.0.clone().try_into().unwrap();
    other.state().per_key[5] ^= 1;
    driver(&other, Some(&dir.0));
    assert_eq!(kept().len(), 3);
    other.state().per_key[5] ^= 1;
    driver(&other, Some(&dir.0));
    assert!(kept().is_empty(), "through after all: the cable went before the answer");

    // Nowhere to keep it: nothing goes.
    let file = dir.0.join("no-folder");
    std::fs::write(&file, "a file where the folder would be").unwrap();
    d.target.data_dir = Some(file);
    let sent = sim.state().sent(cmd::SET_OPTIONS).len();
    let (held, _) = d.settings().unwrap();
    let e = d.write_settings(held, pick(20), || panic!("nothing goes")).unwrap_err();
    assert!(e.to_string().contains("could not be saved first"), "{e}");
    assert_eq!(sim.state().sent(cmd::SET_OPTIONS).len(), sent);
}

/// What was to be changed is on the keyboard no more: nothing goes, and
/// there is nothing to keep.
#[test]
fn settings_changed_since_they_were_looked_at_are_left_alone() {
    let dir = TempDir::new("changed-settings");
    let sim = Sim::ak980();
    let mut d = driver(&sim, Some(&dir.0));
    let (held, _) = d.settings().unwrap();
    sim.state().options[3] = 10;
    let pick = OptionsPick { sleep: Some(1), response: None };
    let e = d.write_settings(held, pick, || panic!("nothing goes")).unwrap_err();
    assert!(e.to_string().contains("changed meanwhile"), "{e}");
    assert!(sim.state().sent(cmd::SET_OPTIONS).is_empty());
    assert!(backups::kept_options(&backups::dir(&dir.0), Sim::usb()).is_empty());
}

/// A restore that stops part-way is no restore that read back: not timed.
#[test]
fn a_restore_that_stops_part_way_is_not_timed() {
    let dir = TempDir::new("read-back-cut");
    let sim = Sim::ak980();
    let mut d = driver(&sim, Some(&dir.0));
    let (_, first) = backups_in(&dir.0).remove(0);
    d.apply_keymap(Layer::Base, &LayerMap::from([(led("a"), KeyAction::key(0x05))])).unwrap();
    let mut d = driver(&sim, Some(&dir.0));
    sim.state().faults.ignore_writes = Some(cmd::SET_KEYMAP);
    let e = d.restore(&first.snapshot, None, None, None).unwrap_err();
    assert!(e.to_string().starts_with("the restore stopped while writing the base layer"), "{e}");
    assert_eq!(d.status().read_back, AaReadBack::default());
}

/// A keymap save that asks for what the keyboard holds writes nothing; the
/// fresh read that showed it counts as read back.
#[test]
fn a_keymap_save_with_nothing_to_write_counts_as_read_back() {
    let dir = TempDir::new("read-back-keymap");
    let sim = Sim::ak980();
    let mut d = driver(&sim, Some(&dir.0));
    let before = now_ms();
    d.apply_keymap(Layer::Base, &LayerMap::new()).unwrap();
    assert!(sim.state().sent(cmd::SET_KEYMAP).is_empty(), "nothing written");
    let r = d.status().read_back;
    assert!(r.keymap.is_some_and(|t| t >= before), "{r:?}");
    assert_eq!(AaReadBack { keymap: None, ..r }, AaReadBack::default());
}

// ------------------------------------------------ a keyboard without a Fn layer to report

/// The driver on a simulated Epomaker HE80 (issue #374), connected.
fn he80(dir: &TempDir) -> (Sim, AaDriver) {
    let sim = Sim::he80();
    let model = Sim::listed_model("board-epomaker-he80-aa");
    let t = AaTarget { record_id: model.id.clone(), usb: Sim::he80_usb(), data_dir: Some(dir.0.clone()) };
    let mut d = AaDriver::new(AaPort::new(sim.command()), model, t).unwrap();
    d.connect(None);
    (sim, d)
}

#[test]
fn a_keyboard_without_the_factory_fn_layer_is_open_but_for_that_layer() {
    let dir = TempDir::new("he80");
    let (sim, mut d) = he80(&dir);
    let s = d.status();
    assert_eq!(s.read_only, None);
    assert!(s.fn_layer_closed && s.backup.is_some());
    // The records hold the base layer, and nothing of the Fn layer.
    let c = d.contents().unwrap();
    assert_eq!(c.fn_layer, LayerContents::default());
    let source = d.keys_source();
    // A save of the base layer goes through, from the page or not.
    let key = 56u8;
    let map = LayerMap::from([(key, KeyAction::key(0x05))]);
    assert_eq!(d.apply_keymap_from(Layer::Base, &map, source.as_deref()).unwrap(), 0);
    assert_eq!(d.contents().unwrap().base.actions, map);
    // The Fn layer keeps every key it is asked to change (a profile's).
    assert_eq!(d.apply_keymap_from(Layer::Fn, &map, None).unwrap(), 1);
    assert_eq!(d.apply_keymap_from(Layer::Fn, &LayerMap::new(), None).unwrap(), 0);
    assert!(sim.state().sent(kb_protocol::aa::cmd::SET_FN_KEYMAP).is_empty());
    d.reread_contents().unwrap();
    // No battery, whatever its byte 17 says.
    assert_eq!(d.device_info().unwrap().battery, None);
    // Its report says which section stayed silent, and that writes go.
    let report = d.diagnostics();
    for want in ["factory Fn layer (0x1C, no answer)", "writes: allowed", "never written: Fn layer"] {
        assert!(report.iter().any(|l| l.contains(want)), "{want}: {report:#?}");
    }
    // Its backup goes back.
    let file = d.status().backup.unwrap();
    let backup = backups::load(&backups::dir(&dir.0), &file).unwrap();
    assert!(backup.is_of(Sim::he80_usb()));
    let r = d.restore(&backup.snapshot, None, None, Some(&file)).unwrap();
    assert_eq!((r.written.as_slice(), r.lacking.as_slice()), (&["base layer"][..], &[Section::FnLayer][..]));
}

/// Off is saved on an Epomaker HE80, which then says 25 (issue #374), and a
/// backup of it goes back as off.
#[test]
fn off_is_off_on_a_keyboard_with_another_number_for_it() {
    let dir = TempDir::new("he80-off");
    let (sim, mut d) = he80(&dir);
    let off = EffectSettings { mode: 0, color: [1, 2, 3], rainbow: false, brightness: 5, speed: 3, direction: 0 };
    d.apply_effect(&off).unwrap();
    assert!(d.status().read_back.effect.is_some() && d.status().read_only.is_none());
    let report = d.diagnostics();
    assert!(report.iter().any(|l| l.starts_with("light off: read as mode 25")), "{report:#?}");
    // Connected again, with the app's record of it.
    let app = AaEffect::from_settings(&off).unwrap();
    d.connect(Some(app));
    let now = d.effect_now().unwrap();
    assert_eq!((now.effect.mode, now.mode_known), (0, true));
    let backup = d.for_backup(d.kb.snapshot().unwrap(), Some(app));
    d.apply_effect(&EffectSettings { mode: 2, ..off }).unwrap();
    d.restore(&backup, None, None, None).unwrap();
    assert_eq!(sim.state().effect_read()[0], 25);
    assert_eq!(d.effect_now().unwrap().effect.mode, 0);
}

/// An owner's AK980 V2 PRO (firmware 0x0133) says 0 for its level on the
/// cable, although it has a battery.
#[test]
fn a_keyboard_that_gives_no_level_on_the_cable_shows_none() {
    let sim = Sim::ak980_v2_pro();
    sim.state().charge = 0;
    let usb = Sim::v2_pro_usb();
    let model = Sim::v2_pro_model();
    let t = AaTarget { record_id: model.id.clone(), usb, data_dir: None };
    let mut d = AaDriver::new(AaPort::new(sim.command()), model, t).unwrap();
    d.connect(None);
    for (level, shown) in [(0, None), (40, Some(40))] {
        sim.state().battery = level;
        assert_eq!(d.device_info().unwrap().battery, shown, "{level}");
    }
}

/// Every keyboard of the family, listed or with a model file, against every
/// pair of numbers that a wireless keyboard's receiver goes by.
#[test]
fn a_keyboard_known_only_on_a_cable_never_shows_a_battery() {
    let sim = Sim::ak980();
    let i = DeviceInfo::parse(&sim.state().info_read()).unwrap();
    // Every receiver's, and some that are nobody's.
    let mut numbers: Vec<(u16, u16)> = (0..=400)
        .flat_map(|m| (0..=400).chain([4100, 5380]).map(move |p| (m, p)))
        .filter(|(m, p)| kb_devices::receivers::known(*m, *p))
        .collect();
    let known = numbers.len();
    assert!(known > 500, "{known}");
    numbers.extend([(0, 0), (8, 0xFFFF), (0xFFFF, 51)]);
    let (mut never, mut by_numbers) = (0, 0);
    let of_the_family = |m: &&kb_devices::Model| {
        m.modes.iter().any(|q| q.protocol.unwrap_or(m.protocol) == kb_devices::Protocol::AjazzAa)
    };
    for model in kb_devices::catalogue().unwrap().iter().filter(of_the_family) {
        let t = AaTarget { record_id: model.id.clone(), usb: Sim::usb(), data_dir: None };
        let d = AaDriver::new(AaPort::new(sim.command()), model, t).unwrap();
        let shown = |work_mode: u8| {
            let on = |&&(manufacturer, product): &&(u16, u16)| {
                d.has_battery(&DeviceInfo { manufacturer, product, work_mode, ..i })
            };
            numbers.iter().filter(on).count()
        };
        // The HE80's work mode: no battery, whoever gives it.
        assert_eq!(shown(15), 0, "{}", model.id);
        let want = match model.wireless() {
            Some(true) => numbers.len(),
            Some(false) => {
                never += 1;
                0
            }
            None => {
                by_numbers += 1;
                known
            }
        };
        assert_eq!(shown(0), want, "{}", model.id);
    }
    assert!(never > 180 && by_numbers > 700, "{never} {by_numbers}");
}

#[test]
fn a_factory_fn_layer_missed_once_costs_nothing_later() {
    let dir = TempDir::new("missed");
    let sim = Sim::he80();
    // The user's own keys on the Fn layer.
    let model = Sim::listed_model("board-epomaker-he80-aa");
    let t = AaTarget { record_id: model.id.clone(), usb: Sim::he80_usb(), data_dir: Some(dir.0.clone()) };
    let connect = || {
        let mut d = AaDriver::new(AaPort::new(sim.command()), model, t.clone()).unwrap();
        d.connect(None);
        d
    };
    sim.state().faults.unanswered.clear();
    let mine = LayerMap::from([(56, KeyAction::key(0x05)), (57, KeyAction::key(0x06))]);
    connect().apply_keymap(Layer::Fn, &mine).unwrap();
    sim.state().faults.unanswered = vec![(cmd::DEFAULT_FN, 0)];
    let closed = connect();
    let missed = closed.contents().unwrap();
    assert!(closed.status().fn_layer_closed && missed.fn_layer.actions.is_empty());
    drop(closed);
    // It answers again: another read to the records, which take the keys
    // back, and a save made against the closed one is refused.
    sim.state().faults.unanswered.clear();
    let mut d = connect();
    let now = d.contents().unwrap();
    assert_ne!(now.fingerprint, missed.fingerprint);
    assert_eq!(now.fn_layer.actions, mine);
    let one = LayerMap::from([(58, KeyAction::key(0x07))]);
    assert!(d.apply_keymap_from(Layer::Fn, &one, Some(&missed.keys_source)).is_err());
    assert_eq!(d.contents().unwrap().fn_layer.actions, mine);
}

/// The report's line about magnetic switches.
fn magnetic_line(d: &AaDriver) -> String {
    d.diagnostics().into_iter().find(|l| l.starts_with("magnetic settings")).unwrap()
}

/// What the HE80's magnetic switches are set to is in its backup and never
/// goes back, and the report says whether saves left it alone.
#[test]
fn magnetic_settings_are_in_the_backup_and_the_report() {
    let dir = TempDir::new("magnetic");
    let (sim, mut d) = he80(&dir);
    let whole = "magnetic settings (0x17, 1024 bytes, full, ";
    let line = magnetic_line(&d);
    assert!(line.starts_with(whole) && line.ends_with("never written; no save compared yet"), "{line}");
    let map = LayerMap::from([(56, KeyAction::key(0x05))]);
    d.apply_keymap(Layer::Base, &map).unwrap();
    let line = magnetic_line(&d);
    assert!(line.ends_with("never written; the same after the first save of: base layer"), "{line}");

    let usb = Some(Sim::he80_usb());
    let list = crate::device::list_keyboard_backups(&backups::dir(&dir.0), usb);
    assert!(list[0].holds_magnetic && list[0].matches);
    let (file, b) = backups_in(&dir.0).remove(0);
    sim.state().magnetic.as_mut().unwrap()[2] ^= 1;
    let set = sim.state().magnetic.clone().unwrap();
    let r = d.restore(&b.snapshot, None, None, Some(&file)).unwrap();
    assert_eq!(r.written, ["base layer"]);
    assert_eq!(sim.state().magnetic.as_ref().unwrap(), &set, "left as the keyboard has it");
    let held: Vec<_> = backups_in(&dir.0).into_iter().map(|(_, b)| b.snapshot.magnetic.0).collect();
    assert_eq!(held, [b.snapshot.magnetic.0, set], "each as the keyboard was");

    // A save that changed something is told, and closes nothing.
    let dir = TempDir::new("magnetic-slip");
    let (sim, mut d) = he80(&dir);
    sim.state().faults.magnetic_slip = Some((cmd::SET_KEYMAP, Some(103)));
    d.apply_keymap(Layer::Base, &map).unwrap();
    let line = magnetic_line(&d);
    assert!(line.ends_with("NOT the same after the first save of: base layer (slots 103)"), "{line}");
    // Another keyboard's report doesn't speak of them.
    let dir = TempDir::new("magnetic-none");
    assert!(!driver(&Sim::ak980(), Some(&dir.0)).diagnostics().iter().any(|l| l.contains("magnetic")));
}

/// A keyboard that stops at its magnetic settings is not asked again, also
/// not after a restart of the app: it would never open. Another firmware, and
/// the next version of the app, try.
#[test]
fn a_keyboard_that_stops_at_its_magnetic_settings_is_remembered() {
    let dir = TempDir::new("magnetic-stops");
    let model = Sim::listed_model("board-epomaker-he80-aa");
    let connect = |sim: &Sim| {
        let t = AaTarget { record_id: model.id.clone(), usb: Sim::he80_usb(), data_dir: Some(dir.0.clone()) };
        let mut d = AaDriver::new(AaPort::new(sim.command()), model, t).unwrap();
        d.connect(None);
        d
    };
    let asked = |sim: &Sim| sim.state().sent(cmd::MAGNETIC).len();
    // Goes off USB at the first packet of it.
    let clean = Sim::he80();
    connect(&clean);
    let first = clean.state().packets.iter().position(|p| p[2] == cmd::MAGNETIC).unwrap() + 1;
    let sim = Sim::he80();
    sim.state().faults.fail_write = Some(first);
    let mut d = connect(&sim);
    assert!(d.take_reopen().is_some() && d.read_only().is_some());
    // Each new driver is a reconnect or the app started again.
    for _ in 0..2 {
        let sim = Sim::he80();
        let d = connect(&sim);
        assert_eq!((d.read_only(), asked(&sim)), (None, 0));
        assert!(magnetic_line(&d).ends_with("not asked for, the keyboard stopped at that before"));
    }
    let at = backups::dir(&dir.0);
    let usb = Sim::he80_usb();
    assert!(backups::stops_at_magnetic(&at, usb));
    assert!(!backups::stops_at_magnetic(&at, UsbIdentity { release: 0x0117, ..usb }));
    // What else is kept of it there stays.
    backups::note_sixth(&at, usb, Sixth { refused: true, written: None }).unwrap();
    assert!(backups::stops_at_magnetic(&at, usb) && backups::sixth(&at, usb).refused);
    let levels = at.join("aa-levels.json");
    let text = std::fs::read_to_string(&levels).unwrap();
    std::fs::write(&levels, text.replace(concat!('"', env!("CARGO_PKG_VERSION"), '"'), "\"0.0.1\"")).unwrap();
    let sim = Sim::he80();
    assert_eq!(connect(&sim).read_only(), None);
    assert!(asked(&sim) > 0, "by another version, it is");
}

#[test]
fn the_page_s_own_save_of_a_closed_fn_layer_is_refused() {
    let dir = TempDir::new("closed-save");
    let (sim, mut d) = he80(&dir);
    let source = d.keys_source();
    let map = LayerMap::from([(56, KeyAction::key(0x05))]);
    assert!(d.apply_keymap_from(Layer::Fn, &map, source.as_deref()).is_err());
    // Nothing to save is nothing refused.
    assert_eq!(d.apply_keymap_from(Layer::Fn, &LayerMap::new(), source.as_deref()).unwrap(), 0);
    assert!(sim.state().sent(cmd::SET_FN_KEYMAP).is_empty());
    assert_eq!(d.read_only(), None, "a refusal closes nothing");
}

#[test]
fn a_backup_that_names_no_vendor_goes_by_the_rest() {
    let dir = TempDir::new("vid");
    let (_, d) = he80(&dir);
    let file = d.status().backup.unwrap();
    let text = std::fs::read_to_string(backups::dir(&dir.0).join(&file)).unwrap();
    let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["vid"], 0x0C45);
    let new: backups::KeyboardBackup = serde_json::from_value(v.clone()).unwrap();
    v.as_object_mut().unwrap().remove("vid");
    let old: backups::KeyboardBackup = serde_json::from_value(v).unwrap();
    let usb = Sim::he80_usb();
    let brand = UsbIdentity { vid: 0x38A6, ..usb };
    // From 1.4.2, on a keyboard with its brand's own id.
    assert!(old.is_of(usb) && old.is_of(brand));
    assert!(new.is_of(usb) && !new.is_of(brand));
    assert!(!old.is_of(UsbIdentity { release: 0x0117, ..usb }));
    // What was seen on it then is still known.
    let seen = TempDir::new("seen-old");
    backups::note_seen(&seen.0, usb, "then").unwrap();
    assert_eq!(backups::seen(&seen.0, brand).as_deref(), Some("then"));
    backups::note_seen(&seen.0, brand, "now").unwrap();
    assert_eq!(
        (backups::seen(&seen.0, brand).as_deref(), backups::seen(&seen.0, usb).as_deref()),
        (Some("now"), Some("then"))
    );
}
