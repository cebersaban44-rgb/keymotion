//! The driver against the simulated keyboard.

use super::sim::{Faults, Sim, SimPort, SimState, SixthLevel, FACTORY_EFFECT};
use super::*;
use kb_devices::{Capability, ConnectionKind, ModeSpec, Model, Protocol};
use kb_protocol::aa::keymap::{func_ids, page};
use kb_protocol::sonix::keymap::{mods, MacroPlay, MouseButton};
use kb_protocol::sonix::macros::StepKind;
use kb_protocol::sonix::screen::{rgb565, test_pattern, Frame};

// LEDs ("04 xx" indices) of a few AK980 PRO keys, and their "AA" slots.
const ESC: u8 = 1;
const W: u8 = 39;
const A: u8 = 56;
const ENTER: u8 = 85;
const FN: u8 = 96;
const SPACE: u8 = 94;
const UP: u8 = 101;
const BACKSPACE: u8 = 103;
const SPACE_AA: u8 = 83;
const ENTER_AA: u8 = 76;
const FN_AA: u8 = 85;

fn layout() -> AaLayout {
    AaLayout::from_model(Sim::model()).unwrap()
}

/// A driver on the simulated keyboard that does not wait for it to settle
/// (tests that do set their own time).
fn keyboard(sim: &Sim) -> AaKeyboard<SimPort> {
    let mut k = AaKeyboard::new(sim.command(), layout(), Sim::usb());
    k.set_settle(Duration::ZERO);
    k
}

/// A keyboard that passed the sanity gate.
fn ready(sim: &Sim) -> AaKeyboard<SimPort> {
    let mut k = keyboard(sim);
    k.read_all().unwrap();
    assert!(k.is_sane(), "{:?}", k.sanity_reasons());
    k
}

fn slot(table: &[u8], s: u8) -> [u8; 4] {
    keymap::entry(table, s)
}

/// Write packets the keyboard has received.
fn writes(sim: &Sim) -> usize {
    sim.state().packets.iter().filter(|p| guard::WRITES.contains(&p[2])).count()
}

// ------------------------------------------------------------------ reading

#[test]
fn the_first_request_is_the_device_information() {
    let sim = Sim::ak980();
    let mut k = keyboard(&sim);
    let i = k.device_info().unwrap();
    assert_eq!((i.vid, i.pid, i.version, i.product, i.battery_level), (0x0C45, 0x8039, 0x0301, 0x33, 100));
    let s = sim.state();
    assert_eq!(s.packets.len(), 1, "one packet, nothing else");
    assert_eq!(&s.packets[0][..9], &[0, 0xAA, 0x10, 0x30, 0, 0, 0, 1, 0]);
}

#[test]
fn a_full_read_passes_the_sanity_gate() {
    let sim = Sim::ak980();
    let mut k = keyboard(&sim);
    assert!(!k.is_sane());
    let snap = k.read_all().unwrap();
    assert!(k.is_sane());
    assert_eq!(snap.device.pid, 0x8039);
    // Firmware 769 fills in its frame limit, 146, on every read.
    assert_eq!(snap.device.tft_max_frames, 146);
    assert_eq!((snap.keymap.0.len(), snap.default_fn.0.len(), snap.per_key.0.len()), (512, 512, 512));
    // The per-key table of a freshly flashed keyboard: all 00, and sane.
    assert!(snap.per_key.0.iter().all(|&b| b == 0));
    assert_eq!(snap.effect.0, FACTORY_EFFECT);
    assert!(snap.macro_blocks.is_empty());
    // Every read the WebHID driver makes on connect, and nothing else.
    let s = sim.state();
    let cmds: std::collections::BTreeSet<u8> = s.packets.iter().map(|p| p[2]).collect();
    assert_eq!(cmds.into_iter().collect::<Vec<_>>(), [0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x1C]);
    // A 512-byte read is the capture's 10 chunks.
    let keymap_reads = s.sent(cmd::KEYMAP);
    assert_eq!(keymap_reads.len(), 10);
    assert_eq!(&keymap_reads[9][1..9], &[0xAA, 0x12, 0x08, 0xF8, 0x01, 0x00, 0x01, 0x00]);
    assert_eq!(k.unexpected_reports(), 0);
}

#[test]
fn the_firmware_status_byte_is_only_noted() {
    // Byte 32 is no field of firmware 769 (§F.7): a 1 there stops nothing.
    let sim = Sim::ak980();
    sim.state().info[32] = 1;
    let mut k = keyboard(&sim);
    let snap = k.read_all().unwrap();
    assert_eq!(snap.device.firmware_status, 1);
    assert!(k.is_sane(), "{:?}", k.sanity_reasons());
    k.apply_effect(&EffectSettings::factory()).unwrap();
    k.set_clock(&clock_time()).unwrap();
}

#[test]
fn an_untried_firmware_waiting_for_an_update_is_not_written() {
    // On any firmware but 769, byte 32 is AJAZZ's "firmware status": 1
    // makes AJAZZ's driver stop and offer an update. The gate closes.
    let usb = Sim::v2_pro_usb();
    let sim = Sim::ak980();
    {
        let mut s = sim.state();
        s.info[6..8].copy_from_slice(&usb.pid.to_le_bytes());
        s.info[8..10].copy_from_slice(&usb.release.to_le_bytes());
        s.info[32] = 1;
    }
    let mut k = AaKeyboard::new(sim.command(), layout(), usb);
    k.set_settle(Duration::ZERO);
    let snap = k.read_all().unwrap();
    assert!(!k.is_sane());
    let why = k.sanity_reasons();
    assert!(why.len() == 1 && why[0].contains("waiting for a firmware update"), "{why:?}");
    assert!(why[0].contains("byte 32 is 1"), "{why:?}");
    assert_eq!(check_reasons(&snap, usb), [SanityReason::FirmwareStatus { status: 1 }]);
    assert_eq!(check_reasons(&snap, usb)[0].kind(), "firmware-status");
    let n = writes(&sim);
    assert!(matches!(k.apply_effect(&red_breath()), Err(AaError::NotSane(_))));
    assert!(matches!(k.write_per_key([(ENTER, [1, 2, 3])]), Err(AaError::NotSane(_))));
    assert_eq!(writes(&sim), n, "nothing written");
    // Any other value too; 0 opens the gate again.
    sim.state().info[32] = 2;
    k.read_all().unwrap();
    assert!(!k.is_sane());
    sim.state().info[32] = 0;
    k.read_all().unwrap();
    assert!(k.is_sane(), "{:?}", k.sanity_reasons());
}

#[test]
fn no_read_goes_out_before_the_device_information() {
    // A single read on a fresh driver asks the device information first.
    let sim = Sim::ak980();
    let mut k = keyboard(&sim);
    k.read_keymap(Layer::Base).unwrap();
    let sent: Vec<u8> = sim.state().packets.iter().map(|p| p[2]).take(2).collect();
    assert_eq!(sent, [cmd::DEVICE_INFO, cmd::KEYMAP]);

    // A device information that went unanswered is asked again first.
    let sim = Sim::ak980();
    sim.state().faults.silent_info = true;
    let mut k = keyboard(&sim);
    assert!(matches!(k.read_effect(), Err(AaError::Timeout { cmd: 0x10 })));
    assert!(k.info().is_none());
    sim.state().faults.silent_info = false;
    k.read_effect().unwrap();
    let sent: Vec<u8> = sim.state().packets.iter().map(|p| p[2]).collect();
    assert_eq!(sent, [0x10, 0x10, 0x10, 0x10, 0x13]);
}

#[test]
fn no_answer_gives_up_after_three_attempts() {
    let sim = Sim::ak980().with_faults(Faults { silent_info: true, ..Faults::default() });
    let mut k = keyboard(&sim);
    assert!(matches!(k.read_all(), Err(AaError::Timeout { cmd: 0x10 })));
    assert_eq!(sim.state().packets.len(), ATTEMPTS);
}

#[test]
fn a_lost_reply_is_retried() {
    let sim = Sim::ak980().with_faults(Faults { drop_reply: Some(3), ..Faults::default() });
    let mut k = keyboard(&sim);
    k.read_all().unwrap();
    assert!(k.is_sane());
    let s = sim.state();
    assert_eq!(s.packets[2], s.packets[3], "the third request went out again");
}

#[test]
fn stray_reports_are_skipped_and_counted() {
    let sim = Sim::ak980().with_faults(Faults { stray_before: Some(4), ..Faults::default() });
    let mut k = keyboard(&sim);
    k.read_all().unwrap();
    assert!(k.is_sane(), "a reply for another address is not taken for this one");
    assert_eq!(k.unexpected_reports(), 1);
    assert_eq!(k.resets_reported(), 0);
}

#[test]
fn a_reset_makes_everything_stale() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    let n = sim.state().packets.len();
    sim.state().faults.reset_before = Some(n + 1);
    k.read_effect().unwrap();
    assert_eq!((k.unexpected_reports(), k.resets_reported()), (1, 1));
    assert!(!k.is_sane());
    assert!(
        matches!(k.apply_effect(&EffectSettings::factory()), Err(AaError::NotSane(why)) if why[0].contains("reset"))
    );
    // A frame stores nothing: the closed gate does not hold it back (the
    // reset blink does, when there is one: see the settle tests).
    k.realtime_frame([]).unwrap();
    // Reading everything again clears it.
    k.read_all().unwrap();
    assert!(k.is_sane());
    // A reset during the full read leaves the gate closed.
    let n = sim.state().packets.len();
    sim.state().faults.reset_before = Some(n + 5);
    k.read_all().unwrap();
    assert!(!k.is_sane());
    assert!(k.sanity_reasons().iter().any(|r| r.contains("reset")));
}

#[test]
fn a_reset_stops_the_operation_it_arrives_in() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    // During the fresh read of a keymap change: nothing is written.
    let n = sim.state().packets.len();
    sim.state().faults.reset_before = Some(n + 3);
    let r = k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))]);
    assert!(matches!(r, Err(AaError::NotSane(why)) if why[0].contains("reset")));
    assert!(sim.state().sent(cmd::SET_KEYMAP).is_empty());

    // Between two chunks of a write: the rest is not sent.
    k.read_all().unwrap();
    let n = sim.state().packets.len();
    sim.state().faults.reset_before = Some(n + 12);
    assert!(matches!(k.write_per_key([(ENTER, [0xFF, 0, 0])]), Err(AaError::NotSane(_))));
    assert_eq!(sim.state().sent(cmd::SET_PER_KEY).len(), 2);

    // During the reads a restore plans with: nothing is written.
    k.read_all().unwrap();
    let backup = k.snapshot().unwrap().clone();
    k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))]).unwrap();
    let before = writes(&sim);
    let n = sim.state().packets.len();
    sim.state().faults.reset_before = Some(n + 2);
    assert!(matches!(k.restore(&backup, None), Err(AaError::NotSane(_))));
    assert_eq!(writes(&sim), before);
}

#[test]
fn nothing_is_written_before_a_sane_read() {
    let sim = Sim::ak980();
    let mut k = keyboard(&sim);
    assert!(matches!(k.apply_effect(&EffectSettings::factory()), Err(AaError::NotSane(_))));
    assert!(matches!(k.write_per_key([]), Err(AaError::NotSane(_))));
    assert!(matches!(k.apply_keymap(Layer::Base, []), Err(AaError::NotSane(_))));
    assert!(matches!(k.write_macros(&[]), Err(AaError::NotSane(_))));
    assert!(matches!(k.set_clock(&clock_time()), Err(AaError::NotSane(_))));
    assert!(sim.state().packets.is_empty());
}

/// A light nobody understands costs its own backup at most, and never the
/// keys: the makers' programs go by it in no write. What goes back to the
/// keyboard is in range, or nothing does.
#[test]
fn no_odd_light_closes_the_keyboard() {
    // Also where no maker's list says which effects it has.
    let model = Sim::listed_model("board-epomaker-he80-aa");
    let mut unlisted = model.clone();
    unlisted.modes.iter_mut().for_each(|m| m.effects_known = false);
    for model in [model, &unlisted] {
        let sim = Sim::he80();
        if !model.modes[0].effects_known {
            // There 25 may be an effect, so it has to say 0 for off.
            sim.state().lights.effects_known = false;
            sim.state().extra_effects = true;
            sim.state().off_reads = 0;
        }
        let mut k = on(&sim, model, Sim::he80_usb());
        let levels = [0u8, 1, 3, 5, 6, 7, 100, 254, 255];
        let numbers = (0..=255).map(|v| (0, v));
        for (at, v) in numbers.chain([9, 10, 11].into_iter().flat_map(|at| levels.map(|v| (at, v)))) {
            let name = format!("listed {}: byte {at} is {v}", model.modes[0].effects_known);
            sim.state().effect = FACTORY_EFFECT;
            sim.state().effect[at] = v;
            sim.state().faults.effect_reads = (at == 0).then_some(v);
            let backup = k.read_all().unwrap();
            assert!(k.is_sane(), "{name}: {:?}", k.sanity_reasons());
            sim.state().faults.effect_reads = None;
            sim.state().packets.clear();
            let r = k.restore(&backup, Some(PINK)).unwrap();
            assert!(r.written.iter().all(|w| *w == "effect"), "{name}: {:?}", r.written);
            for sent in sim.state().sent(cmd::SET_EFFECT) {
                let e = AaEffect::decode(&sent[9..9 + effect::LEN]).unwrap();
                e.encode_to(effect::TOP_LEVEL).unwrap_or_else(|err| panic!("{name}: {err}"));
            }
        }
        sim.state().effect[0] = 99;
        k.read_all().unwrap();
        k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))]).unwrap();
        k.apply_effect(&red_breath()).unwrap();
    }
}

#[test]
fn an_unanswered_device_information_closes_the_gate() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    sim.state().faults.silent_info = true;
    assert!(matches!(k.device_info(), Err(AaError::Timeout { cmd: 0x10 })));
    assert!(k.info().is_none());
    // The verdict and the writes agree, and say why.
    assert!(!k.is_sane());
    let why = k.sanity_reasons();
    assert!(why.len() == 1 && why[0].contains("went unanswered"), "{why:?}");
    let n = sim.state().packets.len();
    let r = k.apply_effect(&red_breath());
    assert!(matches!(&r, Err(AaError::NotSane(w)) if *w == why), "{r:?}");
    assert!(matches!(k.set_clock(&clock_time()), Err(AaError::NotSane(_))));
    assert_eq!(sim.state().packets.len(), n, "nothing sent");
    // Answered again, the gate opens again.
    sim.state().faults.silent_info = false;
    k.device_info().unwrap();
    assert!(k.is_sane(), "{:?}", k.sanity_reasons());
    k.apply_effect(&red_breath()).unwrap();
}

#[test]
fn the_sanity_gate() {
    let sim = Sim::ak980();
    let good = keyboard(&sim).read_all().unwrap();
    let usb = Sim::usb();
    assert_eq!(check_sanity(&good, usb), Ok(()));
    let fails = |change: &dyn Fn(&mut AaSnapshot), usb: UsbIdentity, want: &str| {
        let mut s = good.clone();
        change(&mut s);
        let why = check_sanity(&s, usb).expect_err(want);
        assert!(why.iter().any(|w| w.contains(want)), "{want}: {why:?}");
    };
    let notes = |change: &dyn Fn(&mut AaSnapshot), usb: UsbIdentity, want: &str| {
        let mut s = good.clone();
        change(&mut s);
        assert_eq!(check_sanity(&s, usb), Ok(()), "{want}");
        let odd = check_reasons(&s, usb);
        assert!(odd.iter().any(|w| w.to_string().contains(want)), "{want}: {odd:?}");
    };
    fails(&|_| {}, UsbIdentity { pid: 0x8009, ..usb }, "product id");
    fails(&|_| {}, UsbIdentity { release: 0x0106, ..usb }, "firmware version");
    let info = |i: usize, v: u8| {
        move |s: &mut AaSnapshot| {
            s.info.0[i] = v;
            s.device = DeviceInfo::parse(&s.info.0).unwrap().into();
        }
    };
    fails(&info(4, 0x46), usb, "vendor id");
    fails(&|s| s.info.0[17] = 99, usb, "does not match");
    // A few entries nobody knows are somebody else's, and kept; a layer full
    // of them is not the table. Only the base layer's closes the keyboard:
    // the lights go by the same slots.
    notes(&|s| s.keymap.0[4 * 20] = 0x04, usb, "unknown entry page 0x04");
    notes(&|s| s.default_fn.0[4 * 7] = 0x11, usb, "factory Fn layer slot 7: unknown entry page 0x11");
    let many = |t: &mut Hex| (20..28).for_each(|slot| t.0[4 * slot] = 0x04);
    fails(&|s| many(&mut s.keymap), usb, "base layer slot 27: unknown entry page 0x04");
    for (factory, name) in [(false, "Fn layer"), (true, "factory Fn layer")] {
        let change = |s: &mut AaSnapshot| many(if factory { &mut s.default_fn } else { &mut s.fn_keymap });
        notes(&change, usb, &format!("{name} slot 27: unknown entry page 0x04"));
        let mut s = good.clone();
        change(&mut s);
        assert!(s.lacks(Section::FnLayer) && !s.lacks(Section::Macros) && !good.lacks(Section::FnLayer));
    }
    notes(&|s| s.effect.0[0] = 99, usb, "effect mode");
    notes(&|s| s.effect.0[9] = 7, usb, "brightness 7");
    notes(&|s| s.effect.0[10] = 7, usb, "speed 7");
    notes(&|s| s.effect.0[11] = 4, usb, "direction 4");
    notes(&|s| s.effect_color = Some(ColorRecord { color: [1, 2, 3], color_mode: 2 }), usb, "colour mode");
    notes(&|s| s.effect_mode = Some(7), usb, "remembered effect mode 7");
    notes(
        &|s| {
            s.effect.0[0] = 1;
            s.effect_mode = Some(128);
        },
        usb,
        "remembered effect mode 128 does not read back as 1",
    );
    fails(&|s| s.keymap.0.truncate(504), usb, "base layer read is 504 bytes");
    // A stored block that does not hold what its header says (a backup).
    notes(
        &|s| {
            s.macro_table.0[8..12].copy_from_slice(&400u32.to_le_bytes());
            s.macro_blocks = vec![MacroBlock { slot: 2, addr: 400, bytes: Hex(vec![4, 0, 0, 0, 1, 2, 3, 4]) }];
        },
        usb,
        "macro slot 2 at address 400 does not hold",
    );
    // What a macro save that stopped part-way leaves is an empty slot, no
    // reason (the next save repairs the table): a pointer into the table,
    // and one to erased flash (an FF FF header).
    let mut s = good.clone();
    s.macro_table.0[8..12].copy_from_slice(&100u32.to_le_bytes());
    assert_eq!(check_sanity(&s, usb), Ok(()));
    assert_eq!(broken_macros(&s), [(2, 100)]);
    assert!(s.macros()[2].is_empty());
    let mut s = good.clone();
    s.macro_table.0[8..12].copy_from_slice(&400u32.to_le_bytes());
    s.macro_blocks = vec![MacroBlock { slot: 2, addr: 400, bytes: Hex(vec![0xFF; 4]) }];
    assert_eq!(check_sanity(&s, usb), Ok(()));
    assert_eq!(broken_macros(&s), [(2, 400)]);
    assert!(s.macros()[2].is_empty());
    // A pointer past the macro memory no write of the driver leaves: the
    // macros are closed, or the first save would wipe some that may be real.
    notes(&|s| s.macro_table.0[8..12].copy_from_slice(&5000u32.to_le_bytes()), usb, "macro slot 2 at address 5000");
    notes(&|s| s.macro_table.0[8..12].copy_from_slice(&0x0BFEu32.to_le_bytes()), usb, "macro slot 2 at address 3070");
    let mut s = good.clone();
    s.macro_table.0[8..12].copy_from_slice(&5000u32.to_le_bytes());
    assert!(broken_macros(&s).is_empty());
    // Levels other tools leave (0–6), any levels when off, per-key mode and
    // FUNC_V2 pages are all plausible.
    for (mode, brightness, speed) in [(1, 0, 0), (1, 6, 6), (0, 0, 9), (128, 1, 5)] {
        let mut s = good.clone();
        s.effect.0[0] = mode;
        s.effect.0[9] = brightness;
        s.effect.0[10] = speed;
        s.keymap.0[4 * 20] = 0x90;
        assert_eq!(check_sanity(&s, usb), Ok(()), "{mode} {brightness} {speed}");
    }
    // What firmware 769 really holds passes: a per-key table of all 00
    // (flashed, HID reset), all FF (never programmed), any entry without
    // its index; a 1 in byte 32 of the device information; a read-back
    // of 0 known to be per-key mode.
    for fill in [0x00u8, 0xFF] {
        let mut s = good.clone();
        s.per_key.0.fill(fill);
        assert_eq!(check_sanity(&s, usb), Ok(()), "per-key all {fill:02X}");
    }
    let mut s = good.clone();
    s.per_key.0[40] = 0;
    s.info.0[32] = 1;
    s.device = DeviceInfo::parse(&s.info.0).unwrap().into();
    s.effect.0[0] = 0;
    s.effect_mode = Some(128);
    assert_eq!(check_sanity(&s, usb), Ok(()));
    // The reasons come by kind, slot and value too.
    let mut s = good.clone();
    s.keymap.0[4 * 20] = 0x04;
    s.keymap.0[4 * 21] = 0x04;
    let kinds: Vec<(&str, String)> = check_reasons(&s, usb).iter().map(|r| (r.kind(), r.to_string())).collect();
    assert_eq!(
        kinds,
        [
            ("unknown-page", "base layer slot 20: unknown entry page 0x04".to_string()),
            ("unknown-page", "base layer slot 21: unknown entry page 0x04".to_string())
        ]
    );
    assert_eq!(check_reasons(&s, usb)[1], SanityReason::UnknownPage { layer: "base layer", slot: 21, page: 4 });
}

#[test]
fn a_flashed_keyboard_takes_per_key_colours() {
    // Issue #154: after AJAZZ's updater the per-key table is all 00, and
    // beta.1 refused every write. All FF (never programmed) is the same.
    for erased in [false, true] {
        let sim = Sim::ak980();
        if erased {
            sim.state().erased_per_key();
        }
        let mut k = ready(&sim);
        k.apply_per_key([(ENTER, [0xFF, 0, 0])], 5).unwrap();
        let s = sim.state();
        assert!(perkey::is_well_formed(&s.per_key), "every entry carries its index");
        assert_eq!(perkey::shown(&s.per_key, ENTER_AA), [0xFF, 0, 0]);
        assert_eq!(s.effect[0], 128);
        drop(s);
        assert!(k.is_sane(), "{:?}", k.sanity_reasons());
        // What the keys show now: Enter red, every other key black.
        let shown = k.read_live_colors().unwrap();
        let lit: Vec<u8> = shown.iter().filter(|(_, c)| *c != [0, 0, 0]).map(|(l, _)| *l).collect();
        assert_eq!(lit, [ENTER]);
    }
}

#[test]
fn levels_other_tools_leave_are_read_but_never_written() {
    // Brightness 6 and speed 0, as sibling boards and AJAZZ's hub leave them.
    let sim = Sim::ak980();
    sim.state().effect[9..11].copy_from_slice(&[6, 0]);
    let mut k = ready(&sim);
    assert_eq!(k.read_effect().unwrap().effect.brightness, 6);
    // Per-key mode at level 5 keeps the speed it read: 0 goes as 1.
    k.apply_per_key([], 5).unwrap();
    assert_eq!(sim.state().effect[9..11], [5, 1], "only 1–5 is ever sent");
}

#[test]
fn erased_or_impossible_macro_pointers_do_not_overflow() {
    // Erased flash: every table entry FF FF FF FF, which names no macro.
    let sim = Sim::ak980();
    sim.state().macros[..400].fill(0xFF);
    let mut k = ready(&sim);
    assert!(k.snapshot().unwrap().macro_blocks.is_empty());
    assert!(k.read_macros().unwrap().iter().all(Vec::is_empty));
    let addrs: Vec<u16> = sim.state().sent(cmd::MACROS).iter().map(|p| u16::from_le_bytes([p[4], p[5]])).collect();
    assert!(addrs.iter().all(|&a| a < 400), "only the table was read: {addrs:?}");
    // A pointer near the top of the address range is outside the memory,
    // without wrapping around to a small address: not read, and the macros
    // are closed (no write of the driver leaves one).
    sim.state().macros[..4].copy_from_slice(&0xFFFF_FFF0u32.to_le_bytes());
    let snap = k.read_all().unwrap();
    assert!(k.is_sane() && k.lacks(Section::Macros));
    let odd = check_reasons(&snap, k.usb);
    assert!(odd.iter().any(|r| r.to_string().contains("macro slot 0 at")), "{odd:?}");
    assert!(broken_macros(&snap).is_empty());
    assert!(snap.macro_blocks.is_empty(), "not read");
}

#[test]
fn live_colours_map_back_to_leds() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    // Static red, a custom colour: every key shows the effect colour.
    sim.state().effect[1..4].copy_from_slice(&[0xFF, 0, 0]);
    sim.state().custom_color = true;
    let c = k.read_live_colors().unwrap();
    assert_eq!(c.len(), 97);
    assert!(c.iter().all(|(_, rgb)| *rgb == [0xFF, 0, 0]));
    // Per-key mode with the custom colour: Enter's entry (slot 76) shows
    // on Enter's LED (85); entries without their index stay dark.
    {
        let mut s = sim.state();
        s.effect[0] = 128;
        s.custom_color = true;
        perkey::set(&mut s.per_key, ENTER_AA, [1, 2, 3]);
        perkey::set(&mut s.per_key, 34, [4, 5, 6]);
        s.per_key[34 * 4] = 35;
    }
    let c = k.read_live_colors().unwrap();
    assert_eq!(c.iter().find(|(led, _)| *led == ENTER).unwrap().1, [1, 2, 3]);
    let lit: Vec<u8> = c.iter().filter(|(_, rgb)| *rgb != [0, 0, 0]).map(|(l, _)| *l).collect();
    assert_eq!(lit, [ENTER]);
    let reqs = sim.state().sent(cmd::LIVE_COLORS).len();
    assert_eq!(reqs, 20, "two reads of 10 chunks");
}

#[test]
fn frame_version_1_lengthens_only_the_default_wait() {
    for (c, plain, v1) in [
        (cmd::EFFECT, 500, 2000),
        (cmd::DEVICE_INFO, 500, 2000),
        (cmd::SET_KEYMAP, 1000, 1000),
        (cmd::SET_PER_KEY, 2000, 2000),
        (cmd::REALTIME, 50, 50),
    ] {
        assert_eq!((timeout_ms_for(c, 0), timeout_ms_for(c, 1)), (plain, v1), "{c:02X}");
    }
}

// ------------------------------------------------------------------ effect

fn red_breath() -> EffectSettings {
    EffectSettings { mode: 7, color: [0xFF, 0x20, 0x00], rainbow: false, brightness: 4, speed: 0, direction: 1 }
}

const PINK: EffectColor = EffectColor { color: [0xFF, 0x69, 0xB4], color_mode: 0 };

/// Static pink, one colour, stored the WebHID driver's way.
fn pink_static() -> [u8; 16] {
    [1, 0xFF, 0x69, 0xB4, 0xFF, 0, 0, 0, 0, 5, 3, 0, 0, 0, 0xAA, 0x55]
}

#[test]
fn effects_are_written_in_the_keyboards_ranges() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    k.apply_effect(&red_breath()).unwrap();
    assert_eq!(sim.state().effect, [7, 0xFF, 0x20, 0x00, 0xFF, 0, 0, 0, 0, 4, 1, 1, 0, 0, 0xAA, 0x55]);
    let w = sim.state().sent(cmd::SET_EFFECT)[0].clone();
    assert_eq!(&w[1..9], &[0xAA, 0x23, 0x10, 0, 0, 0, 1, 0]);
    // The colour reads back FF FF FF; the driver remembers what it wrote.
    let raw = k.snapshot().unwrap().effect.0.clone();
    assert_eq!(raw[1..4], [0xFF; 3]);
    let (back, known) = k.effect_settings().unwrap();
    assert!(known);
    assert_eq!(back, EffectSettings { speed: 1, ..red_breath() }, "speed 0 is stored as 1");
    // Out of range or unknown: refused before anything is sent.
    let n = sim.state().packets.len();
    assert!(matches!(k.apply_effect(&EffectSettings { mode: 22, ..red_breath() }), Err(AaError::Invalid(_))));
    assert!(matches!(k.apply_effect(&EffectSettings { brightness: 6, ..red_breath() }), Err(AaError::Invalid(_))));
    assert!(matches!(k.apply_effect(&EffectSettings { direction: 4, ..red_breath() }), Err(AaError::Invalid(_))));
    let raw_bad = AaEffect { brightness: 0, ..AaEffect::from_settings(&red_breath()).unwrap() };
    assert!(matches!(k.write_effect(&raw_bad), Err(AaError::Invalid(_))));
    assert_eq!(sim.state().packets.len(), n);
}

#[test]
fn another_tools_colour_is_never_overwritten_with_the_readback() {
    // Static pink set with AJAZZ's tool: every read now says white rainbow.
    let sim = Sim::ak980();
    sim.state().set_effect_by_another_tool(pink_static());
    let mut k = ready(&sim);
    let snap = k.snapshot().unwrap();
    assert_eq!((snap.effect.0[1..4].to_vec(), snap.effect.0[8]), (vec![0xFF; 3], 1));
    assert_eq!(snap.effect_color, None, "unknown, not white");
    let (settings, known) = k.effect_settings().unwrap();
    assert!(!known);
    assert_eq!((settings.mode, settings.brightness), (1, 5));

    // Per-key mode keeps the effect's other fields; its colour, unknown,
    // goes in as the neutral one, not the read-back's white rainbow.
    k.apply_per_key([(ENTER, [1, 2, 3])], 5).unwrap();
    let s = sim.state().effect;
    assert_eq!((s[..4].to_vec(), s[8]), (vec![128, 0xFF, 0xFF, 0xFF], 0), "the neutral colour");
    assert_eq!(k.current_effect().unwrap().color(), Some(NEUTRAL_COLOR), "written, so known");
    // A colour the caller gives goes as given.
    k.write_effect(&AaEffect::decode(&pink_static()).unwrap().with_color(PINK)).unwrap();
    assert_eq!(sim.state().effect, pink_static());
}

#[test]
fn a_colour_picked_on_the_keyboard_reads_back_as_itself() {
    // A palette colour (the keyboard's Fn keys) is no custom one: it reads
    // back, and takes the place of the one this driver wrote.
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    k.apply_effect(&red_breath()).unwrap();
    assert_eq!(k.read_effect().unwrap().color(), Some(EffectColor { color: [0xFF, 0x20, 0], color_mode: 0 }));
    {
        let mut s = sim.state();
        s.custom_color = false;
        s.palette_color = [0, 0xFF, 0];
    }
    let e = k.read_effect().unwrap();
    assert_eq!(
        (e.color(), e.effect.mode, e.mode_known),
        (Some(EffectColor { color: [0, 0xFF, 0], color_mode: 0 }), 7, true)
    );
}

#[test]
fn a_snapshot_keeps_the_colour_the_driver_knew() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    // Before any write the read-back is the keyboard's own colour.
    let factory = ColorRecord { color: [0x00, 0x80, 0xFF], color_mode: 0 };
    assert_eq!(k.snapshot().unwrap().effect_color, Some(factory));
    k.apply_effect(&red_breath()).unwrap();
    let snap = k.snapshot().unwrap().clone();
    assert_eq!(snap.effect.0[1..4], [0xFF; 3]);
    let red = ColorRecord { color: [0xFF, 0x20, 0x00], color_mode: 0 };
    assert_eq!(snap.effect_color, Some(red));
    assert_eq!(k.read_all().unwrap().effect_color, Some(red), "still known in the same session");

    // A new session cannot know it, but the backup can put it back.
    let mut later = ready(&sim);
    assert_eq!(later.snapshot().unwrap().effect_color, None);
    later.apply_effect(&EffectSettings { mode: 1, ..red_breath() }).unwrap();
    let r = later.restore(&snap, None).unwrap();
    assert_eq!(r.written, ["effect"]);
    assert_eq!(sim.state().effect[..12], [7, 0xFF, 0x20, 0x00, 0xFF, 0, 0, 0, 0, 4, 1, 1]);
}

#[test]
fn a_reset_forgets_the_colour_the_driver_wrote() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    k.apply_effect(&red_breath()).unwrap();
    assert!(k.read_effect().unwrap().color_known);
    // The keyboard resets while the effect is read: whatever it holds now,
    // the colour written before is no longer vouched for.
    let n = sim.state().packets.len();
    sim.state().faults.reset_before = Some(n + 1);
    let e = k.read_effect().unwrap();
    assert_eq!(k.resets_reported(), 1);
    assert!(!e.color_known);
    assert_eq!(k.current_effect().unwrap().color(), None);
    k.read_all().unwrap();
    assert_eq!(k.snapshot().unwrap().effect_color, None);
    let (_, known) = k.effect_settings().unwrap();
    assert!(!known);
}

#[test]
fn an_effect_the_keyboard_did_not_keep_is_an_error() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    sim.state().faults.ignore_writes = Some(cmd::SET_EFFECT);
    let n = sim.state().packets.len();
    assert!(matches!(k.apply_effect(&red_breath()), Err(AaError::Readback { what: "effect" })));
    // The gate closed and the keyboard was read again at once: the read
    // after the write starts with the device information, and passed.
    let s = sim.state();
    let after: Vec<u8> = s.packets[n..].iter().map(|p| p[2]).collect();
    assert_eq!(&after[..3], &[cmd::SET_EFFECT, cmd::EFFECT, cmd::DEVICE_INFO]);
    drop(s);
    assert!(k.is_sane(), "{:?}", k.sanity_reasons());
}

#[test]
fn mode_128_reads_back_as_0_and_that_is_success() {
    // Firmware 769 reports modes 0, 20, 21 and 128 as 0 (§F.6): a per-key
    // save is no failure, and the driver knows the mode it wrote.
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    k.apply_per_key([(W, [0, 0, 0xFF])], 3).unwrap();
    assert_eq!(sim.state().effect_read()[0], 0, "what the keyboard reports");
    let e = k.read_effect().unwrap();
    assert!(e.mode_known && e.color_known);
    assert_eq!((e.effect.mode, e.effect.brightness), (128, 3));
    // The snapshot (and every backup taken from it) keeps the mode.
    let snap = k.read_all().unwrap();
    assert_eq!((snap.effect.0[0], snap.effect_mode), (0, Some(128)));
    assert_eq!(snap.effect().unwrap().mode, 128);
    assert!(snap.effect_mode_known());
    // A new session cannot tell 128 from off: it says it does not know.
    let mut later = ready(&sim);
    let e = later.read_effect().unwrap();
    assert!(!e.mode_known);
    assert_eq!(later.snapshot().unwrap().effect_mode, None);
    assert!(!later.snapshot().unwrap().effect_mode_known());
    // Off and the other per-key modes are no failure either.
    for mode in [0u8, 20, 21] {
        k.apply_effect(&EffectSettings { mode, ..red_breath() }).unwrap();
        assert_eq!(k.read_effect().unwrap().effect.mode, mode);
    }
}

#[test]
fn a_different_echo_is_an_error() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    sim.state().faults.garble_echo = true;
    assert!(matches!(k.apply_effect(&red_breath()), Err(AaError::Mismatch { cmd: 0x23 })));
    assert!(!k.is_sane(), "an unfinished write closes the gate");
}

#[test]
fn a_failed_write_asks_for_a_new_channel() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    let n = sim.state().packets.len();
    sim.state().faults.fail_write = Some(n + 1);
    let err = k.apply_effect(&red_breath()).unwrap_err();
    assert!(err.needs_reopen(), "{err:?}");
    assert_eq!(sim.state().packets.len(), n, "not retried on the same channel");
}

// ------------------------------------------------------------------ lost echoes

/// Run `op` on a fresh keyboard, losing the echo of the `offset`-th request
/// it sends (counted from 1).
fn with_lost_echo(op: fn(&mut AaKeyboard<SimPort>), offset: Option<usize>) -> SimState {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    if let Some(o) = offset {
        let n = sim.state().packets.len();
        sim.state().faults.drop_reply = Some(n + o);
    }
    op(&mut k);
    let s = sim.state().clone();
    s
}

#[test]
fn lost_write_echoes_are_resent_where_they_belong() {
    // The write chunks: first, a middle one, the last (counted from the
    // operation's first request: fresh reads come first). The chunk goes
    // again where it was: on its page's first byte it erases the page
    // again before anything else is on it, elsewhere it programs the same
    // bytes over themselves.
    type Op = fn(&mut AaKeyboard<SimPort>);
    let cases: [(&str, Op, [usize; 3]); 4] = [
        ("keymap", |k| k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))]).unwrap(), [11, 15, 20]),
        ("per-key", |k| k.write_per_key([(ENTER, [0xFF, 0, 0])]).unwrap(), [11, 15, 20]),
        ("macros", |k| k.write_macros(&[a_macro()]).unwrap(), [1, 4, 8]),
        ("frame", |k| k.realtime_frame([(ENTER, [1, 2, 3])]).unwrap(), [1, 4, 7]),
    ];
    for (what, op, offsets) in cases {
        let clean = with_lost_echo(op, None);
        for o in offsets {
            let s = with_lost_echo(op, Some(o));
            assert_eq!(s.packets.len(), clean.packets.len() + 1, "{what} {o}: one resend");
            assert_eq!(s.keymap, clean.keymap, "{what} {o}");
            assert_eq!(s.per_key, clean.per_key, "{what} {o}");
            assert_eq!(s.macros, clean.macros, "{what} {o}");
            assert_eq!(s.frames, clean.frames, "{what} {o}");
        }
    }
}

#[test]
fn a_page_start_chunk_that_times_out_is_sent_again_at_once_and_the_page_survives() {
    // A retry repeats the chunk whose echo is missing, right away, never an
    // earlier one: a page-start chunk sent again after later chunks of its
    // page would erase them (beta.1's macro write did that).
    let step = MacroStep::new(StepKind::KeyDown, 0x04, 10);
    let big = [vec![step; 300], vec![step; 300]];
    let run = |lose: Option<u16>| {
        let sim = Sim::ak980();
        sim.state().macros.fill(0);
        let mut k = ready(&sim);
        if let Some(addr) = lose {
            // The n-th request is the macro chunk at `addr`.
            let n = sim.state().packets.len();
            let at = frame::paged_chunks(400 + 4 * 602).iter().position(|c| c.addr == addr).unwrap();
            sim.state().faults.drop_reply = Some(n + 1 + at);
        }
        k.write_macros(&big).unwrap();
        let s = sim.state().clone();
        s
    };
    let clean = run(None);
    for page_start in [0u16, 1024, 2048] {
        let s = run(Some(page_start));
        let sent: Vec<u16> = s.sent(cmd::SET_MACROS).iter().map(|w| u16::from_le_bytes([w[4], w[5]])).collect();
        let i = sent.iter().position(|&a| a == page_start).unwrap();
        assert_eq!(sent[i + 1], page_start, "{page_start}: the same chunk again, at once");
        assert_eq!(sent.iter().filter(|&&a| a == page_start).count(), 2, "{page_start}: once more, no other");
        assert_eq!(sent.len(), clean.sent(cmd::SET_MACROS).len() + 1);
        assert_eq!(s.macros, clean.macros, "{page_start}: the page is whole");
    }
}

// ------------------------------------------------------------------ per-key

#[test]
fn no_key_of_the_layout_sits_on_a_dead_per_key_slot() {
    // Firmware 769 maps 29 per-key slots to no key (LED 20, which nothing
    // else lights; slot 127 is the last to set it). Those slots keep the
    // colour bytes read there (black on a flashed board): that must darken
    // no key of the model.
    const DEAD: [u8; 29] = [
        13, 14, 15, 84, 86, 96, 99, 100, 101, 102, 103, 107, 111, 112, 113, 114, 115, 116, 117, 118, 119, 120, 121,
        122, 123, 124, 125, 126, 127,
    ];
    let l = layout();
    let on_dead: Vec<(u8, u8)> = l.keys().iter().filter(|k| DEAD.contains(&k.aa)).map(|k| (k.led, k.aa)).collect();
    assert_eq!(on_dead, [], "keys (LED, slot) on a dead slot");
    // And every one of them goes out black, carrying its index.
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    let all: Vec<(u8, Rgb)> = l.keys().iter().map(|k| (k.led, [0x10, 0x20, 0x30])).collect();
    k.write_per_key(all).unwrap();
    let s = sim.state();
    for slot in DEAD {
        assert_eq!(&s.per_key[usize::from(slot) * 4..usize::from(slot) * 4 + 4], &[slot, 0, 0, 0]);
    }
}

#[test]
fn per_key_colours_land_on_their_aa_slots() {
    let sim = Sim::ak980();
    // Slots that are no key of the layout (99, the knob's 13) and an
    // `AA 55` tail like the NUT87's: the whole table is written, those
    // with their index in front and the colour bytes read there.
    perkey::set(&mut sim.state().per_key, 99, [9, 9, 9]);
    perkey::set(&mut sim.state().per_key, 13, [7, 7, 7]);
    sim.state().per_key[510..].copy_from_slice(&[0xAA, 0x55]);
    // Keys that held colours before take the ones given (black if none).
    perkey::set(&mut sim.state().per_key, 34, [5, 5, 5]);
    let mut k = ready(&sim);
    k.write_per_key([(ENTER, [0xFF, 0, 0]), (ESC, [0, 0xFF, 0])]).unwrap();
    let s = sim.state();
    assert_eq!(&s.per_key[76 * 4..76 * 4 + 4], &[76, 0xFF, 0, 0], "Enter is slot 76 ...");
    assert_eq!(&s.per_key[85 * 4..85 * 4 + 4], &[85, 0, 0, 0], "... never 85 (Fn)");
    assert_eq!(&s.per_key[..4], &[0, 0, 0xFF, 0], "Esc is slot 0");
    assert_eq!(&s.per_key[34 * 4..34 * 4 + 4], &[34, 0, 0, 0], "W, not given: black");
    assert_eq!(&s.per_key[99 * 4..99 * 4 + 4], &[99, 9, 9, 9]);
    assert_eq!(&s.per_key[13 * 4..13 * 4 + 4], &[13, 7, 7, 7]);
    assert_eq!(&s.per_key[504..], &[126, 0, 0, 0, 127, 0, 0xAA, 0x55], "bytes 510–511 survive");
    assert!(perkey::is_well_formed(&s.per_key));
    let writes = s.sent(cmd::SET_PER_KEY);
    assert_eq!(writes.len(), 10);
    assert_eq!(&writes[9][1..9], &[0xAA, 0x24, 0x08, 0xF8, 0x01, 0x00, 0x01, 0x00]);
    drop(s);
    // Read back by LED.
    let back = k.read_per_key().unwrap();
    assert_eq!(back.iter().find(|(l, _)| *l == ENTER).unwrap().1, [0xFF, 0, 0]);
    assert!(matches!(k.write_per_key([(0, [1, 1, 1])]), Err(AaError::UnknownLed(0))));
}

#[test]
fn per_key_mode_keeps_the_rest_of_the_effect() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    k.apply_per_key([(W, [0, 0, 0xFF])], 2).unwrap();
    let s = sim.state();
    assert_eq!(s.effect, [128, 0x00, 0x80, 0xFF, 0xFF, 0, 0, 0, 0, 2, 3, 0, 0, 0, 0xAA, 0x55]);
    assert_eq!(perkey::get(&s.per_key, 34), [0, 0, 0xFF], "W is slot 34");
    // The table went first, then the effect (its write makes the keyboard
    // show the table).
    let order: Vec<u8> = s.packets.iter().map(|p| p[2]).filter(|c| [0x23, 0x24].contains(c)).collect();
    assert_eq!(order.first(), Some(&0x24));
    assert_eq!(order.last(), Some(&0x23));
    drop(s);
    // Again: per-key mode reads back as 0, so the effect goes every time.
    k.apply_per_key([(W, [0, 0xFF, 0])], 2).unwrap();
    assert_eq!(sim.state().sent(cmd::SET_EFFECT).len(), 2);
    assert_eq!(perkey::get(&sim.state().per_key, 34), [0, 0xFF, 0]);
    assert!(sim.state().custom_color);
}

#[test]
fn unchanged_tables_are_not_written() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    // W's own factory entry: nothing to write.
    k.apply_keymap(Layer::Base, [(W, KeyAction::key(0x1A))]).unwrap();
    assert!(sim.state().sent(cmd::SET_KEYMAP).is_empty());
    // Every key black: the factory table (all 00) gets its indices once,
    // and then holds that table.
    k.write_per_key([]).unwrap();
    assert_eq!(sim.state().sent(cmd::SET_PER_KEY).len(), 10);
    assert_eq!(sim.state().per_key, perkey::blank());
    k.write_per_key([]).unwrap();
    assert_eq!(sim.state().sent(cmd::SET_PER_KEY).len(), 10);
}

#[test]
fn slots_without_a_key_keep_what_the_keyboard_holds() {
    // Another tool left a colour on slot 120 (no key) and `AA 55` in the
    // last two bytes; a write that stopped part-way left slot 111 erased.
    let sim = Sim::ak980();
    {
        let mut s = sim.state();
        s.per_key = perkey::blank().to_vec();
        perkey::set(&mut s.per_key, 120, [0x12, 0x34, 0x56]);
        s.per_key[508..].copy_from_slice(&[127, 0, 0xAA, 0x55]);
        s.per_key[111 * 4..111 * 4 + 4].copy_from_slice(&[0xFF; 4]);
    }
    let mut k = ready(&sim);
    let backup = k.snapshot().unwrap().clone();
    k.write_per_key([(ENTER, [0xFF, 0, 0])]).unwrap();
    {
        let s = sim.state();
        assert_eq!(perkey::shown(&s.per_key, ENTER_AA), [0xFF, 0, 0]);
        assert_eq!(&s.per_key[120 * 4..120 * 4 + 4], &[120, 0x12, 0x34, 0x56]);
        assert_eq!(&s.per_key[508..], &[127, 0, 0xAA, 0x55]);
        assert_eq!(&s.per_key[111 * 4..111 * 4 + 4], &[111, 0, 0, 0], "erased flash holds nothing: black");
    }
    // The same colours again: the keyboard holds that table, nothing sent.
    let n = sim.state().sent(cmd::SET_PER_KEY).len();
    k.write_per_key([(ENTER, [0xFF, 0, 0])]).unwrap();
    assert_eq!(sim.state().sent(cmd::SET_PER_KEY).len(), n);
    // A restore puts the keys' colours back and keeps the rest too.
    let r = k.restore(&backup, None).unwrap();
    assert_eq!(r.written, ["per-key table"]);
    let s = sim.state();
    assert_eq!(perkey::shown(&s.per_key, ENTER_AA), [0, 0, 0]);
    assert_eq!(&s.per_key[120 * 4..120 * 4 + 4], &[120, 0x12, 0x34, 0x56]);
    assert_eq!(&s.per_key[508..], &[127, 0, 0xAA, 0x55]);
    drop(s);
    assert!(k.restore(&backup, None).unwrap().written.is_empty(), "nothing left to restore");
}

#[test]
fn a_failed_full_read_closes_the_gate() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    sim.state().faults.silent_info = true;
    assert!(matches!(k.read_all(), Err(AaError::Timeout { cmd: 0x10 })));
    assert!(!k.is_sane());
    assert!(matches!(k.apply_effect(&red_breath()), Err(AaError::NotSane(_))));
}

// ------------------------------------------------------------------ keymap

#[test]
fn keymap_changes_touch_only_the_slots_asked_for() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    let before = sim.state().keymap.clone();
    let shortcut = KeyAction::Key { mods: mods::LEFT_CTRL, code: 0x06 };
    k.apply_keymap(Layer::Base, [(A, shortcut), (ENTER, KeyAction::Disabled), (ESC, KeyAction::Default)]).unwrap();
    let after = sim.state().keymap.clone();
    assert_eq!(slot(&after, 49), [0x02, 0x01, 0x06, 0x00], "A is slot 49");
    assert_eq!(slot(&after, ENTER_AA), [0x02, 0x00, 0x00, 0x00]);
    assert_eq!(slot(&after, 0), [0x02, 0x00, 0x29, 0x00], "Esc was at its factory function already");
    for s in (0..128u8).filter(|s| ![49, ENTER_AA].contains(s)) {
        assert_eq!(slot(&after, s), slot(&before, s), "slot {s}");
    }
    assert_eq!(slot(&after, 13), [0x03, 0xE9, 0, 0], "the knob");
    // Read back as actions, by LED.
    let map = k.read_keymap(Layer::Base).unwrap();
    let of = |led| map.iter().find(|(l, _)| *l == led).unwrap().1;
    assert_eq!(of(A), Binding::Action(shortcut));
    assert_eq!(of(ENTER), Binding::Action(KeyAction::Disabled));
    assert_eq!(of(W), Binding::Action(KeyAction::key(0x1A)));
    assert_eq!(of(FN), Binding::Raw([0x02, 0x00, 0xAF, 0x00]), "the Fn key's own entry");
}

#[test]
fn default_gives_a_key_its_factory_function_back() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    k.apply_keymap(Layer::Base, [(ESC, KeyAction::key(0x3A))]).unwrap();
    // Written as 00 00 00 00, read back as the factory Esc: that is success.
    k.apply_keymap(Layer::Base, [(ESC, KeyAction::Default)]).unwrap();
    let s = sim.state();
    let first_chunks: Vec<&Vec<u8>> = s.sent(cmd::SET_KEYMAP).into_iter().filter(|p| p[4..6] == [0, 0]).collect();
    assert_eq!(&first_chunks.last().unwrap()[9..13], &[0, 0, 0, 0], "sent as the factory function");
    assert_eq!(slot(&s.keymap, 0), [0x02, 0x00, 0x29, 0x00], "the keyboard fills in its own");
    drop(s);
    assert_eq!(slot(&k.snapshot().unwrap().keymap.0, 0), [0x02, 0x00, 0x29, 0x00]);
    assert!(k.is_sane());
}

#[test]
fn default_never_brings_back_a_factory_firmware_function() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    // Fn+Space is factory reset from the factory; the user put Space there.
    k.apply_keymap(Layer::Fn, [(SPACE, KeyAction::key(0x2C))]).unwrap();
    let n = writes(&sim);
    let err = k.apply_keymap(Layer::Fn, [(SPACE, KeyAction::Default)]).unwrap_err();
    assert!(matches!(err, AaError::Unsupported(why) if why.contains("factory function")), "{err}");
    assert_eq!(writes(&sim), n);
    assert_eq!(slot(&sim.state().fn_keymap, SPACE_AA), [0x02, 0x00, 0x2C, 0x00]);
    // Where the key still is its factory function, Default changes nothing.
    k.apply_keymap(Layer::Fn, [(BACKSPACE, KeyAction::Default)]).unwrap();
    assert_eq!(writes(&sim), n);
}

#[test]
fn the_fn_layer_keeps_its_firmware_functions() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    let before = sim.state().fn_keymap.clone();
    k.apply_keymap(Layer::Fn, [(W, KeyAction::Consumer(0xE9)), (A, KeyAction::Wheel { up: true })]).unwrap();
    let s = sim.state();
    assert_eq!(slot(&s.fn_keymap, 34), [0x03, 0xE9, 0, 0]);
    assert_eq!(slot(&s.fn_keymap, SPACE_AA), [0x0D, 0, 0, 1], "factory reset stays on Space, where it was");
    assert_eq!(func_ids(slot(&s.fn_keymap, 92)), [7]);
    assert_eq!(&s.fn_keymap[510..], &before[510..]);
    assert_eq!(s.sent(cmd::SET_FN_KEYMAP).len(), 10);
    assert!(s.sent(cmd::SET_KEYMAP).is_empty(), "the base layer is untouched");
    drop(s);
    let map = k.read_default_fn().unwrap();
    let space = map.iter().find(|(l, _)| *l == SPACE).unwrap().1;
    assert_eq!(space, Binding::Raw([page::FUNC, 0, 0, 1]));
}

#[test]
fn what_the_keyboard_cannot_do_is_refused_before_sending() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    let n = sim.state().packets.len();
    let refused = [
        (FN, KeyAction::key(0x04)),
        (A, KeyAction::Mouse(MouseButton::DoubleClick)),
        (A, KeyAction::Macro { slot: 0, play: MacroPlay::WhileHeld }),
        (A, KeyAction::Key { mods: mods::LEFT_CTRL | mods::LEFT_ALT, code: 0 }),
    ];
    assert!(matches!(k.apply_keymap(Layer::Base, [refused[1]]), Err(AaError::Unsupported(_))));
    assert!(matches!(k.apply_keymap(Layer::Base, [refused[2]]), Err(AaError::Unsupported(_))));
    assert!(matches!(k.apply_keymap(Layer::Fn, [refused[3]]), Err(AaError::Unsupported(_))));
    assert!(matches!(k.apply_keymap(Layer::Base, [(0, KeyAction::Default)]), Err(AaError::UnknownLed(0))));
    assert!(matches!(k.apply_keymap(Layer::Base, [(A, KeyAction::key(0xAF))]), Err(AaError::Invalid(_))));
    assert_eq!(sim.state().packets.len(), n, "nothing sent");
    // The Fn key: a fresh read, then refused (not written).
    assert!(matches!(k.apply_keymap(Layer::Base, [refused[0]]), Err(AaError::Unsupported(_))));
    assert!(sim.state().sent(cmd::SET_KEYMAP).is_empty());
    // The knob has no LED, so it cannot even be named.
    assert!(layout().led(13).is_none());
}

#[test]
fn a_keymap_the_keyboard_did_not_keep_is_an_error() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    k.set_settle(Duration::from_millis(1));
    std::thread::sleep(Duration::from_millis(2));
    k.settle = Duration::from_secs(60);
    sim.state().faults.ignore_writes = Some(cmd::SET_KEYMAP);
    let n = sim.state().packets.len();
    let r = k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))]);
    assert!(matches!(r, Err(AaError::Readback { what: "keymap" })));
    // Read back, then read again whole: the device information went out
    // after the write.
    let after: Vec<u8> = sim.state().packets[n..].iter().map(|p| p[2]).collect();
    let last_write = after.iter().rposition(|&c| c == cmd::SET_KEYMAP).unwrap();
    assert!(after[last_write..].contains(&cmd::DEVICE_INFO), "{after:02X?}");
    // The next write waits the settle time again.
    assert!(k.settling().is_some_and(|d| d > Duration::from_secs(50)));
}

/// The 512-byte table the keyboard was last sent with write `c`, as sent
/// (before the firmware fills anything in).
fn written_table(sim: &Sim, c: u8) -> Vec<u8> {
    let mut t = vec![0u8; keymap::LEN];
    for p in sim.state().sent(c) {
        let (len, addr) = (usize::from(p[3]), usize::from(u16::from_le_bytes([p[4], p[5]])));
        t[addr..addr + len].copy_from_slice(&p[9..9 + len]);
    }
    t
}

#[test]
fn an_untried_firmware_gets_the_factory_entry_itself_on_the_base_layer() {
    // That `00 00 00 00` comes back as the factory entry was seen on 769
    // and the MK87 only. On another firmware the base layer gets the
    // model's own usage written out: A is `02 00 04 00`.
    let (sim, mut k) = other_board(0x8802, 0x0129, 0);
    k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))]).unwrap();
    k.apply_keymap(Layer::Base, [(A, KeyAction::Default)]).unwrap();
    assert_eq!(slot(&written_table(&sim, cmd::SET_KEYMAP), 49), [2, 0, 4, 0]);
    assert_eq!(slot(&sim.state().keymap, 49), [2, 0, 4, 0]);
    // Its own factory entry already: nothing to write.
    let n = sim.state().sent(cmd::SET_KEYMAP).len();
    k.apply_keymap(Layer::Base, [(A, KeyAction::Default)]).unwrap();
    assert_eq!(sim.state().sent(cmd::SET_KEYMAP).len(), n);
    // Erased flash a stopped write left: the key's usage written out; the
    // Fn key and the knob (no usage of their own in the model) keep the
    // zeros the firmware fills in.
    {
        let mut s = sim.state();
        for erased in [49u8, FN_AA, 13] {
            keymap::set_entry(&mut s.keymap, erased, keymap::ERASED);
        }
    }
    k.read_all().unwrap();
    k.apply_keymap(Layer::Base, [(ENTER, KeyAction::key(0x05))]).unwrap();
    let w = written_table(&sim, cmd::SET_KEYMAP);
    assert_eq!((slot(&w, 49), slot(&w, FN_AA), slot(&w, 13)), ([2, 0, 4, 0], [0; 4], [0; 4]));
    assert!(k.is_sane(), "{:?}", k.sanity_reasons());
    // A restore whose backup holds `00 00 00 00` for a key: written out too.
    let mut backup = k.snapshot().unwrap().clone();
    keymap::set_entry(&mut backup.keymap.0, 49, [0; 4]);
    k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x06))]).unwrap();
    k.restore(&backup, None).unwrap();
    assert_eq!(slot(&written_table(&sim, cmd::SET_KEYMAP), 49), [2, 0, 4, 0]);
    // The Fn layer keeps `00 00 00 00` (its factory entries are the
    // keyboard's own).
    k.apply_keymap(Layer::Fn, [(W, KeyAction::Consumer(0xE9))]).unwrap();
    k.apply_keymap(Layer::Fn, [(W, KeyAction::Default)]).unwrap();
    assert_eq!(slot(&written_table(&sim, cmd::SET_FN_KEYMAP), 34), [0; 4]);

    // Firmware 769 as before: `00 00 00 00`, filled in by the firmware.
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))]).unwrap();
    k.apply_keymap(Layer::Base, [(A, KeyAction::Default)]).unwrap();
    assert_eq!(slot(&written_table(&sim, cmd::SET_KEYMAP), 49), [0; 4]);
    assert_eq!(slot(&sim.state().keymap, 49), [2, 0, 4, 0]);
}

#[test]
fn advanced_keys_set_up_in_ajazz_software_stay_and_block_nothing() {
    // SOCD on W and S, MT on A, TGL on D (the V2 PRO's advanced keys, 8802
    // notes §3.8), MT in the Fn layer, and every other advanced page on
    // slots without a key, in the factory Fn layer too.
    const S: u8 = 57;
    let sim = Sim::ak980();
    let set = [
        (34u8, [page::SOCD, 50, 0, 0]),
        (50, [page::SOCD, 34, 0, 0]),
        (49, [page::MT, 1, 4, 0]),
        (51, [page::TGL, 3, 0, 0]),
    ];
    let fn_mt = [page::MT, 2, 5, 0];
    {
        let mut s = sim.state();
        for (aa, e) in set {
            keymap::set_entry(&mut s.keymap, aa, e);
        }
        keymap::set_entry(&mut s.fn_keymap, 49, fn_mt);
        for (i, &p) in keymap::ADVANCED.iter().enumerate() {
            keymap::set_entry(&mut s.keymap, 112 + i as u8, [p, 1, 0, 0]);
            keymap::set_entry(&mut s.fn_keymap, 112 + i as u8, [p, 2, 0, 0]);
            keymap::set_entry(&mut s.default_fn, 112 + i as u8, [p, 2, 0, 0]);
        }
    }
    // The gate passes (it refused every write before).
    let mut k = ready(&sim);
    let backup = k.snapshot().unwrap().clone();
    // They read as entries the app can neither show nor write.
    let base = k.read_keymap(Layer::Base).unwrap();
    for (led, aa) in [(W, 34u8), (A, 49), (S, 50)] {
        let e = keymap::entry(&sim.state().keymap, aa);
        assert_eq!(base.iter().find(|(l, _)| *l == led).unwrap().1, keymap::Binding::Raw(e));
    }
    // Writes to other keys, in both layers, keep them as they were.
    k.apply_keymap(Layer::Base, [(ENTER, KeyAction::key(0x05))]).unwrap();
    k.apply_keymap(Layer::Fn, [(ENTER, KeyAction::Consumer(0xE9))]).unwrap();
    k.apply_per_key([(W, [0xFF, 0, 0])], 5).unwrap();
    k.write_macros(&[a_macro()]).unwrap();
    {
        let s = sim.state();
        for (aa, e) in set {
            assert_eq!(slot(&s.keymap, aa), e, "slot {aa}");
        }
        assert_eq!(slot(&s.fn_keymap, 49), fn_mt);
        assert_eq!(slot(&s.keymap, ENTER_AA), [2, 0, 5, 0]);
    }
    // None is moved, changed or brought onto another key.
    let fresh = sim.state().keymap.clone();
    for e in [set[0].1, fn_mt] {
        let mut t = fresh.clone();
        keymap::set_entry(&mut t, ENTER_AA, e);
        assert!(matches!(
            guard::guard_keymap(&fresh, &t, None),
            Err(Blocked::NewEntry { slot: ENTER_AA, page }) if page == e[0]
        ));
    }
    // A backup of the board passes the gate, and restores.
    assert_eq!(check_sanity(&backup, Sim::usb()), Ok(()));
    let r = k.restore(&backup, None).unwrap();
    assert!(r.kept.is_empty(), "{:?}", r.kept);
    let s = sim.state();
    assert_eq!((&s.keymap, &s.fn_keymap), (&backup.keymap.0, &backup.fn_keymap.0));
}

// ------------------------------------------------------------------ macros

fn a_macro() -> Vec<MacroStep> {
    vec![MacroStep::new(StepKind::KeyDown, 0x04, 10), MacroStep::new(StepKind::KeyUp, 0x04, 0)]
}

#[test]
fn the_a_macro() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    k.write_macros(&[a_macro()]).unwrap();
    let s = sim.state();
    assert_eq!(&s.macros[..4], &[0x90, 0x01, 0x00, 0x00], "pointer 400");
    assert_eq!(&s.macros[400..412], &[0x04, 0x00, 0x00, 0x00, 0x0A, 0x00, 0x04, 0xB0, 0x00, 0x00, 0x04, 0x30]);
    // One image from address 0, each byte once: the table and the block,
    // 412 bytes in 8 chunks, LAST on the final one only.
    let writes = s.sent(cmd::SET_MACROS);
    assert_eq!(writes.len(), 8);
    let addrs: Vec<u16> = writes.iter().map(|w| u16::from_le_bytes([w[4], w[5]])).collect();
    assert_eq!(addrs, [0, 56, 112, 168, 224, 280, 336, 392]);
    assert_eq!(&writes[0][9..13], &[0x90, 0x01, 0x00, 0x00], "the table first");
    assert_eq!(&writes[7][1..9], &[0xAA, 0x25, 20, 0x88, 0x01, 0, 1, 0]);
    assert!(writes[..7].iter().all(|w| w[7] == 0));
    drop(s);
    let back = k.read_macros().unwrap();
    assert_eq!(macros::to_steps(&back[0]).unwrap(), a_macro());
    assert!(back[1..].iter().all(Vec::is_empty));
    let snap = k.snapshot().unwrap();
    assert_eq!(snap.macro_blocks.len(), 1);
    assert_eq!(check_sanity(snap, Sim::usb()), Ok(()));
    // A full read finds it too.
    let snap = k.read_all().unwrap();
    assert_eq!(snap.macro_blocks[0].addr, 400);
    assert_eq!(snap.macros()[0].len(), 2);
}

#[test]
fn fresh_reads_of_keys_and_macros_update_the_snapshot() {
    // Changed in another program (AJAZZ's web tool) after the full read.
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    let elsewhere = {
        let mut st = sim.state();
        keymap::set_entry(&mut st.keymap, 20, [page::KEYBOARD, 0, 0x06, 0]);
        st.keymap.clone()
    };
    let img = macros::encode(&[macros::from_steps(&a_macro()).unwrap()], macros::CAPACITY).unwrap();
    {
        let mut st = sim.state();
        st.macros[..img.table.len()].copy_from_slice(&img.table);
        let at = usize::from(macros::BLOCKS_AT);
        st.macros[at..at + img.blocks.len()].copy_from_slice(&img.blocks);
    }
    assert_ne!(k.snapshot().unwrap().keymap.0, elsewhere);
    k.read_keymap(Layer::Base).unwrap();
    assert_eq!(k.snapshot().unwrap().keymap.0, elsewhere, "the snapshot shows the keyboard as it is now");
    assert!(k.snapshot().unwrap().macros()[0].is_empty());
    k.read_macros().unwrap();
    assert_eq!(k.snapshot().unwrap().macros()[0], macros::from_steps(&a_macro()).unwrap());
}

#[test]
fn macro_entries_the_steps_cannot_express_go_back_byte_for_byte() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    // A wheel turn (button 255, as AJAZZ writes it) and a 2 ms pause: no
    // app step holds either.
    let wheel = vec![
        AaMacroEntry { delay_ms: 2, code: 0xFF, flag: macros::flag::MOUSE_DOWN },
        AaMacroEntry { delay_ms: 0, code: 0xFF, flag: macros::flag::MOUSE_UP },
    ];
    assert!(macros::to_steps(&wheel).is_none());
    let a = macros::from_steps(&a_macro()).unwrap();
    k.write_macro_entries(&[a.clone(), Vec::new(), wheel.clone()]).unwrap();
    let back = k.read_macros().unwrap();
    assert_eq!(back[0], a);
    assert!(back[1].is_empty());
    assert_eq!(back[2], wheel);
    assert_eq!(k.snapshot().unwrap().macros()[2], wheel);
}

#[test]
fn a_macro_write_that_stops_part_way_is_repaired_by_the_next_one() {
    // The table comes first in the one image a write sends: one that stops
    // after its first chunk leaves pointers to erased flash. Beta.2 read
    // that as "outside the macro memory" and kept the keyboard read-only
    // for good (Fn+Space does not touch macros; only AJAZZ's tool could
    // help). Now such a slot reads as empty, writes stay allowed, and the
    // next macro save writes the whole image and repairs the table.
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    let long: Vec<MacroStep> = (0..40)
        .map(|i| MacroStep::new(if i % 2 == 0 { StepKind::KeyDown } else { StepKind::KeyUp }, 0x05, 10))
        .collect();
    let n = sim.state().packets.len();
    sim.state().faults.fail_write = Some(n + 2);
    let err = k.write_macros(&[a_macro(), long.clone()]).unwrap_err();
    assert!(err.needs_reopen(), "{err}");
    assert!(!k.is_sane());
    // What the keyboard holds now: the first chunk (the table's start),
    // the rest of the page erased.
    {
        let s = sim.state();
        assert_eq!(&s.macros[..4], &400u32.to_le_bytes());
        assert_eq!(&s.macros[4..8], &412u32.to_le_bytes());
        assert!(s.macros[400..420].iter().all(|&b| b == 0xFF), "the blocks were never written");
    }
    // The channel is opened again (a new driver) and the keyboard read.
    sim.state().faults.fail_write = None;
    let mut k = ready(&sim);
    let snap = k.snapshot().unwrap().clone();
    assert_eq!(broken_macros(&snap), [(0, 400), (1, 412)]);
    assert!(snap.macros().iter().all(Vec::is_empty), "both slots read as empty");
    assert!(k.read_macros().unwrap().iter().all(Vec::is_empty));
    // A backup taken now holds them as empty, and passes the gate.
    assert_eq!(check_sanity(&snap, Sim::usb()), Ok(()));
    // The next save repairs the table.
    k.write_macros(&[long]).unwrap();
    let back = k.read_all().unwrap();
    assert!(broken_macros(&back).is_empty());
    assert_eq!(back.macros()[0].len(), 40);
    assert!(back.macros()[1].is_empty());
    assert_eq!(&sim.state().macros[4..8], &[0; 4], "slot 1 names no block any more");
}

#[test]
fn macros_fill_all_three_pages_of_macro_memory() {
    // After a HID reset the macro pages hold 00, which no write can turn
    // into anything else unless the page is erased first: every page needs
    // a chunk on its first byte.
    let sim = Sim::ak980();
    sim.state().macros.fill(0);
    let mut k = ready(&sim);
    assert_eq!(k.macro_capacity(), 2672);
    let step = MacroStep::new(StepKind::KeyDown, 0x04, 10);
    k.write_macros(&[vec![step; 300], vec![step; 300], vec![step; 60]]).unwrap();
    let s = sim.state();
    let starts: Vec<u16> = s.sent(cmd::SET_MACROS).iter().map(|w| u16::from_le_bytes([w[4], w[5]])).collect();
    assert!(starts.contains(&1024) && starts.contains(&2048), "{starts:?}");
    let ends: Vec<usize> = s
        .sent(cmd::SET_MACROS)
        .iter()
        .map(|w| usize::from(u16::from_le_bytes([w[4], w[5]])) + usize::from(w[3]))
        .collect();
    assert!(ends.iter().all(|&e| e <= macros::AREA_LEN));
    assert!(s.dropped.is_empty());
    drop(s);
    let back = k.read_macros().unwrap();
    assert_eq!((back[0].len(), back[1].len(), back[2].len()), (300, 300, 60));
    assert!(k.is_sane());
}

#[test]
fn macro_capacity_edges() {
    // Firmware 769 reports 3072 bytes: 2672 after the table.
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    let step = MacroStep::new(StepKind::KeyDown, 0x04, 10);
    k.write_macros(&[vec![step; 667]]).unwrap();
    let n = sim.state().packets.len();
    let too_big = k.write_macros(&[vec![step; 668]]).unwrap_err();
    assert!(matches!(too_big, AaError::TooLarge { macros: 1, entries: 668, bytes: 2676, limit: 2672 }), "{too_big}");
    assert!(too_big.to_string().contains("2676 bytes"));
    assert!(matches!(k.write_macros(&vec![vec![step]; 100]), Err(AaError::TooLarge { macros: 100, .. })));
    assert_eq!(sim.state().packets.len(), n);
    // A keyboard reporting less gets the WebHID driver's 512.
    let small = Sim::ak980();
    small.state().info[2..4].copy_from_slice(&0u16.to_le_bytes());
    let mut k2 = ready(&small);
    assert_eq!(k2.macro_capacity(), 512);
    assert!(matches!(k2.write_macros(&[vec![step; 128]]), Err(AaError::TooLarge { limit: 512, .. })));
    // Clearing every macro: the empty table only.
    k.write_macros(&[]).unwrap();
    assert!(sim.state().macros[..400].iter().all(|&b| b == 0));
    assert_eq!(sim.state().packets.len(), n + 8 + 8, "8 table chunks written, 8 read back");
}

/// The simulated keyboard answering as another "AA" board, `pid` on
/// `version`, byte 1 of its device information `flag` (769's 3072 bytes of
/// macro memory reported), and a driver for it past the gate.
fn other_board(pid: u16, version: u16, flag: u8) -> (Sim, AaKeyboard<SimPort>) {
    let sim = Sim::ak980();
    {
        let mut s = sim.state();
        s.info[1] = flag;
        s.info[6..8].copy_from_slice(&pid.to_le_bytes());
        s.info[8..10].copy_from_slice(&version.to_le_bytes());
    }
    let mut k = AaKeyboard::new(sim.command(), layout(), UsbIdentity { pid, release: version, ..Sim::usb() });
    k.set_settle(Duration::ZERO);
    k.read_all().unwrap();
    assert!(k.is_sane(), "{:?}", k.sanity_reasons());
    (sim, k)
}

/// Where each `25` write chunk sent so far ends.
fn macro_write_ends(sim: &Sim) -> Vec<usize> {
    sim.state()
        .sent(cmd::SET_MACROS)
        .iter()
        .map(|w| usize::from(u16::from_le_bytes([w[4], w[5]])) + usize::from(w[3]))
        .collect()
}

#[test]
fn another_board_gets_more_than_912_bytes_of_macros_only_when_it_vouches_for_them() {
    let step = MacroStep::new(StepKind::KeyDown, 0x04, 10);
    // The AK980 V2 PRO (8802, 1.29) reporting 3072 bytes with byte 1 = 0:
    // AJAZZ's WebHID driver writes 512 bytes of blocks there, so does this
    // one (the app's macro page counts the same 512).
    let (sim, mut k) = other_board(0x8802, 0x0129, 0);
    assert_eq!(k.macro_capacity(), 512);
    let n = sim.state().packets.len();
    assert!(matches!(k.write_macros(&[vec![step; 128]]), Err(AaError::TooLarge { limit: 512, .. })));
    assert_eq!(sim.state().packets.len(), n, "nothing sent");
    k.write_macros(&[vec![step; 127]]).unwrap();
    assert_eq!(macro_write_ends(&sim).iter().max(), Some(&912));
    // A block past 912 (left by a tool that took the 3072 bytes at their
    // word) is past this keyboard's macro memory: not read, and no macro is
    // written, or the first save would wipe it.
    {
        let mut s = sim.state();
        s.macros[4..8].copy_from_slice(&1000u32.to_le_bytes());
        s.macros[1000..1008].copy_from_slice(&[2, 0, 0, 0, 10, 0, 4, 0xB0]);
    }
    let snap = k.read_all().unwrap();
    assert!(k.is_sane() && k.lacks(Section::Macros));
    let odd = check_reasons(&snap, k.usb);
    assert!(odd.iter().any(|r| r.to_string().contains("macro slot 1 at address 1000")), "{odd:?}");
    assert!(snap.macro_blocks.iter().all(|b| b.slot != 1), "not read");
    let reads: Vec<u16> = sim.state().sent(cmd::MACROS).iter().map(|p| u16::from_le_bytes([p[4], p[5]])).collect();
    assert!(reads.iter().all(|&a| a < 912), "{reads:?}");
    // Byte 1 = 1: the 3072 bytes reported, as AJAZZ's driver has it.
    let (sim, mut k) = other_board(0x8802, 0x0129, 1);
    assert_eq!(k.macro_capacity(), 2672);
    k.write_macros(&[vec![step; 300], vec![step; 300]]).unwrap();
    assert!(macro_write_ends(&sim).iter().any(|&e| e > 2048));
    assert!(k.read_macros().unwrap()[1].len() == 300 && k.is_sane());
    // Firmware 769 keeps its 2672 with byte 1 = 0 (it says 0); a patched
    // 769 (3.02, the #154 tester's) is not the firmware that was read.
    assert_eq!(other_board(0x8039, 0x0301, 0).1.macro_capacity(), 2672);
    assert_eq!(other_board(0x8039, 0x0302, 0).1.macro_capacity(), 512);
    assert_eq!(other_board(0x8039, 0x0302, 1).1.macro_capacity(), 2672);
    // A smaller size it vouches for counts too.
    let (sim, mut k) = other_board(0x8802, 0x0129, 1);
    sim.state().info[2..4].copy_from_slice(&600u16.to_le_bytes());
    k.read_all().unwrap();
    assert_eq!(k.macro_capacity(), 200);
    assert!(matches!(k.write_macros(&[vec![step; 50]]), Err(AaError::TooLarge { limit: 200, .. })));
    k.write_macros(&[vec![step; 49]]).unwrap();
    assert_eq!(macro_write_ends(&sim).iter().max(), Some(&600));
}

#[test]
fn the_macro_memory_is_the_one_the_gate_saw() {
    // The full read found a keyboard that does not vouch for its 3072
    // bytes; a later poll of the device information says it does. The
    // gate checked the stored macros against 912 bytes: writes keep to
    // them until the next full read.
    let step = MacroStep::new(StepKind::KeyDown, 0x04, 10);
    let (sim, mut k) = other_board(0x8802, 0x0129, 0);
    sim.state().info[1] = 1;
    assert_eq!(k.device_info().unwrap().macro_space_flag, 1);
    assert_eq!(k.macro_capacity(), 512);
    assert!(matches!(k.write_macros(&[vec![step; 200]]), Err(AaError::TooLarge { limit: 512, .. })));
    k.read_all().unwrap();
    assert_eq!(k.macro_capacity(), 2672, "the next full read");
    // And the other way round: vouched for at the full read, not later.
    sim.state().info[1] = 0;
    k.device_info().unwrap();
    assert_eq!(k.macro_capacity(), 2672);
    k.write_macros(&[vec![step; 200]]).unwrap();
    assert!(k.is_sane());
}

#[test]
fn a_macro_image_past_the_macro_memory_is_never_sent() {
    // Belt and braces: the encoder keeps to the capacity already; an image
    // that does not is refused before anything goes out.
    let (sim, mut k) = other_board(0x8802, 0x0129, 0);
    let entry = AaMacroEntry { delay_ms: 10, code: 4, flag: macros::flag::KEY_DOWN };
    let img = macros::encode(&[vec![entry; 200]], 2672).unwrap();
    assert_eq!(img.bytes().len(), 1204);
    let r = k.put_macros(&img);
    assert!(matches!(r, Err(AaError::Invalid(CodecError::Range { value: 1204, max: 912, .. }))), "{r:?}");
    assert!(sim.state().sent(cmd::SET_MACROS).is_empty());
    assert!(k.is_sane());
}

#[test]
fn a_forbidden_sequence_in_a_later_chunk_stops_the_write_before_the_first() {
    // A macro made in another program, kept byte for byte: two entries
    // that read as the chip type 2 ISP sequence, in chunk 8 of the image.
    // Before, chunks 0–7 went out (the first erases the table's page) and
    // the write stopped half-way.
    let isp = [0xAA, 0x42, 0x89, 0x5A, 0xFF, 0x75, 0x62, 0xCC];
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    let before = sim.state().macros.clone();
    let foreign = vec![
        AaMacroEntry::from_bytes([isp[0], isp[1], isp[2], isp[3]]),
        AaMacroEntry::from_bytes([isp[4], isp[5], isp[6], isp[7]]),
    ];
    let r = k.write_macro_entries(&[foreign]);
    assert!(matches!(r, Err(AaError::Blocked(Blocked::Forbidden { .. }))), "{r:?}");
    assert!(sim.state().sent(cmd::SET_MACROS).is_empty(), "not even the first chunk");
    assert_eq!(sim.state().macros, before);
    assert!(k.is_sane(), "nothing was written: the gate stays open");

    // Two firmware functions side by side in the keymap (slots no key
    // reaches, in chunk 8), kept as read: a change elsewhere is refused
    // whole, nothing sent.
    let sim = Sim::ak980();
    keymap::set_entry(&mut sim.state().keymap, 120, [isp[0], isp[1], isp[2], isp[3]]);
    keymap::set_entry(&mut sim.state().keymap, 121, [isp[4], isp[5], isp[6], isp[7]]);
    let mut k = ready(&sim);
    let before = sim.state().keymap.clone();
    let r = k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))]);
    assert!(matches!(r, Err(AaError::Blocked(Blocked::Forbidden { .. }))), "{r:?}");
    assert!(sim.state().sent(cmd::SET_KEYMAP).is_empty());
    assert_eq!(sim.state().keymap, before);
    assert!(k.is_sane());
}

// ------------------------------------------------------------------ clock

fn clock_time() -> ClockTime {
    ClockTime { year: 2026, month: 10, day: 19, hour: 11, minute: 24, second: 34, weekday: 1 }
}

#[test]
fn the_clock_matches_the_capture() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    k.set_clock(&clock_time()).unwrap();
    let s = sim.state();
    let w = s.sent(cmd::CLOCK);
    assert_eq!(
        &w[0][1..19],
        &[0xAA, 0x34, 0x18, 0x00, 0x00, 0x00, 0x01, 0x00, 0x5A, 0x01, 0x5A, 0x1A, 0x0A, 0x13, 0x0B, 0x18, 0x22, 0x01]
    );
    assert_eq!(s.clock.as_deref().map(|c| c.len()), Some(24));
    drop(s);
    // Nothing reads the clock back: a reset reported meanwhile means it
    // did not count.
    let n = sim.state().packets.len();
    sim.state().faults.reset_before = Some(n + 1);
    assert!(matches!(k.set_clock(&clock_time()), Err(AaError::NotSane(why)) if why[0].contains("reset")));
}

// ------------------------------------------------------------------ live lighting

#[test]
fn live_frames_show_in_any_mode_and_write_nothing() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    // The factory effect (static) stays as it is: no switch, no note.
    let n = sim.state().packets.len();
    k.realtime_frame([(ENTER, [1, 2, 3]), (0, [9, 9, 9])]).unwrap();
    let s = sim.state();
    assert!(s.packets[n..].iter().all(|p| p[2] == cmd::REALTIME), "the effect is neither read nor written");
    assert_eq!(s.effect, FACTORY_EFFECT);
    let (frame, visible) = s.frames.last().unwrap().clone();
    assert!(visible);
    assert_eq!(frame.len(), 97 * 4, "every key of the layout, in layout order");
    assert_eq!(&frame[..4], &[0, 0, 0, 0], "Esc first, black");
    assert!(frame.chunks(4).any(|e| e == [ENTER_AA, 1, 2, 3]));
    assert!(!frame.chunks(4).any(|e| e[0] == FN_AA && e[1..] != [0, 0, 0]));
    let chunks = s.sent(cmd::REALTIME);
    assert_eq!(chunks.len(), 7);
    assert_eq!(&chunks[0][1..9], &[0xAA, 0x32, 0x38, 0x00, 0x00, 0x00, 0x00, 0x00]);
    assert_eq!(&chunks[6][1..9], &[0xAA, 0x32, 0x34, 0x50, 0x01, 0x00, 0x01, 0x00], "52 bytes at 336, LAST");
    drop(s);
    // The keys show the frame; the effect again once frames stop.
    let shown = k.read_live_colors().unwrap();
    assert_eq!(shown.iter().find(|(l, _)| *l == ENTER).unwrap().1, [1, 2, 3]);
    assert_eq!(shown.iter().find(|(l, _)| *l == ESC).unwrap().1, [0, 0, 0]);
    sim.state().frame_hold = Duration::ZERO;
    let shown = k.read_live_colors().unwrap();
    assert_eq!(shown.iter().find(|(l, _)| *l == ENTER).unwrap().1, [0x00, 0x80, 0xFF]);
    assert_eq!(writes(&sim), 7, "only the frame went");
}

#[test]
fn live_frames_need_no_sanity_gate_but_this_keyboard() {
    // A keyboard the gate keeps read-only (a base layer the driver does not
    // know) still shows frames: they store nothing.
    let sim = Sim::ak980();
    sim.state().strange_keys();
    let mut k = keyboard(&sim);
    k.read_all().unwrap();
    assert!(!k.is_sane());
    k.realtime_frame([(ENTER, [1, 2, 3])]).unwrap();
    assert_eq!(sim.state().sent(cmd::REALTIME).len(), 7);
    // Without an answered device information a frame asks nothing (a
    // silent keyboard is not asked three times per frame) and goes
    // nowhere; one that names another USB device gets no frame either.
    let sim = Sim::ak980().with_faults(Faults { silent_info: true, ..Faults::default() });
    let mut k = keyboard(&sim);
    for _ in 0..5 {
        assert!(matches!(k.realtime_frame([]), Err(AaError::NotSane(why)) if why[0].contains("went unanswered")));
    }
    assert!(sim.state().packets.is_empty(), "nothing sent");
    let other = Sim::ak980();
    let mut k = AaKeyboard::new(other.command(), layout(), UsbIdentity { release: 0x0302, ..Sim::usb() });
    k.set_settle(Duration::ZERO);
    k.device_info().unwrap();
    assert!(matches!(k.realtime_frame([]), Err(AaError::NotSane(why)) if why[0].contains("not this USB device")));
    assert!(other.state().sent(cmd::REALTIME).is_empty());
}

// ------------------------------------------------------------------ the write-drop window

#[test]
fn nothing_is_written_while_the_keyboard_may_drop_it() {
    // Just switched on: the power-on animation drops writes (and echoes
    // them). The driver waits its settle time before the first write.
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    sim.state().power_on(Duration::from_millis(60));
    k.set_settle(Duration::from_millis(120));
    // Frames are refused meanwhile, nothing sent.
    assert!(matches!(k.realtime_frame([]), Err(AaError::Settling { .. })));
    assert!(sim.state().sent(cmd::REALTIME).is_empty());
    let t = Instant::now();
    k.apply_effect(&red_breath()).unwrap();
    assert!(t.elapsed() >= Duration::from_millis(100), "the write waited");
    assert!(sim.state().dropped.is_empty());
    assert_eq!(sim.state().effect[0], 7);
    k.realtime_frame([]).unwrap();
}

#[test]
fn a_write_the_keyboard_dropped_closes_the_gate_and_reads_it_again() {
    // Too short a settle time: the write is dropped, the echo comes all
    // the same. The read-back tells; the keyboard is read again at once.
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    sim.state().power_on(Duration::from_millis(400));
    k.set_settle(Duration::from_millis(100));
    let before = sim.state().keymap.clone();
    let n = sim.state().packets.len();
    let r = k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))]);
    assert!(matches!(r, Err(AaError::Readback { what: "keymap" })), "{r:?}");
    assert_eq!(sim.state().dropped.len(), 10);
    assert_eq!(sim.state().keymap, before, "nothing changed");
    // The device information went out again after the write: a full read.
    let after: Vec<u8> = sim.state().packets[n..].iter().map(|p| p[2]).collect();
    let last_write = after.iter().rposition(|&c| c == cmd::SET_KEYMAP).unwrap();
    assert!(after[last_write..].contains(&cmd::DEVICE_INFO), "{after:02X?}");
    // Read again (sane: nothing changed), and the next write waits.
    assert!(k.is_sane(), "{:?}", k.sanity_reasons());
    assert_eq!(k.snapshot().unwrap().keymap.0, before);
    assert!(k.settling().is_some(), "the settle time starts again");
}

#[test]
fn a_power_on_animation_that_ends_mid_write_is_caught_by_the_read_back() {
    // The first chunk (the one that erases the page) is dropped, the rest
    // land: programmed over the old table, they mix old and new. The
    // read-back tells; the gate closes and the keyboard is read again.
    let sim = Sim::ak980();
    {
        let mut s = sim.state();
        s.per_key = perkey::blank().to_vec();
        for slot in 0..128u8 {
            perkey::set(&mut s.per_key, slot, [0x0F, 0xF0, 0x33]);
        }
    }
    let mut k = ready(&sim);
    k.set_settle(Duration::from_millis(1));
    std::thread::sleep(Duration::from_millis(2));
    k.settle = Duration::from_secs(60);
    let n = sim.state().packets.len();
    // The fresh read (10 chunks), then the first write chunk dropped.
    sim.state().faults.drop_writes_until = Some(n + 11);
    let r = k.write_per_key([(ENTER, [0xFF, 0xFF, 0xFF])]);
    assert!(matches!(r, Err(AaError::Readback { what: "per-key table" })), "{r:?}");
    assert_eq!(sim.state().dropped, [cmd::SET_PER_KEY]);
    // Old AND new, neither: Enter (slot 76, chunk 6) shows 0F F0 33.
    assert_eq!(perkey::get(&sim.state().per_key, ENTER_AA), [0x0F, 0xF0, 0x33]);
    assert_eq!(perkey::get(&sim.state().per_key, 0), [0x0F, 0xF0, 0x33], "chunk 0 not written");
    assert!(k.settling().is_some());
    let after: Vec<u8> = sim.state().packets[n..].iter().map(|p| p[2]).collect();
    assert!(after.ends_with(&[cmd::MACROS]) && after.contains(&cmd::DEVICE_INFO), "read again: {after:02X?}");
    // The next write, with the keyboard settled, lands whole.
    sim.state().faults.drop_writes_until = None;
    k.set_settle(Duration::ZERO);
    k.read_all().unwrap();
    k.write_per_key([(ENTER, [0xFF, 0xFF, 0xFF])]).unwrap();
    assert_eq!(perkey::get(&sim.state().per_key, ENTER_AA), [0xFF, 0xFF, 0xFF]);
    assert_eq!(perkey::get(&sim.state().per_key, 0), [0, 0, 0]);
}

#[test]
fn a_reset_during_the_settle_time_stops_the_write_before_its_first_chunk() {
    // The reset notice comes while the driver waits for the keyboard to
    // settle: nothing asked it, so only a look at what is queued finds it,
    // before the first chunk (the one that erases the page) goes.
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    k.set_settle(Duration::from_millis(150));
    let resetter = sim.clone();
    let t = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(40));
        resetter.state().notice_reset();
    });
    let r = k.apply_effect(&red_breath());
    t.join().unwrap();
    assert!(matches!(&r, Err(AaError::NotSane(why)) if why[0].contains("reset")), "{r:?}");
    assert!(sim.state().sent(cmd::SET_EFFECT).is_empty(), "nothing written");
    assert_eq!(k.resets_reported(), 1);
    assert!(k.settling().is_some(), "the blink: the settle time starts again");
}

#[test]
fn a_read_back_that_gets_no_answer_closes_the_gate_like_a_mismatch() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    k.set_settle(Duration::from_millis(1));
    std::thread::sleep(Duration::from_millis(2));
    k.settle = Duration::from_secs(60);
    // The effect write is echoed; nothing answers after it (the read-back,
    // and the read again).
    let n = sim.state().packets.len();
    sim.state().faults.mute_from = Some(n + 2);
    let r = k.apply_effect(&red_breath());
    assert!(matches!(r, Err(AaError::Timeout { cmd: 0x13 })), "{r:?}");
    assert!(!k.is_sane(), "the gate closed");
    assert!(k.settling().is_some_and(|d| d > Duration::from_secs(50)), "the settle time starts again");
    assert_eq!(k.current_effect(), None, "the write is not vouched for");
    // Once the keyboard answers again, a read opens the gate, and what it
    // holds is read, not assumed.
    sim.state().faults.mute_from = None;
    k.read_all().unwrap();
    assert!(k.is_sane());
    let e = k.read_effect().unwrap();
    assert_eq!(e.effect.mode, 7);
    assert!(!e.color_known, "read back as the quirk, and not remembered");
    // The same for the other tables.
    k.set_settle(Duration::ZERO);
    k.settle = Duration::from_secs(60);
    for what in ["per-key table", "keymap", "macros"] {
        let n = sim.state().packets.len();
        let writes = match what {
            "per-key table" => 10 + 10,
            "keymap" => 10 + 10,
            _ => 8,
        };
        sim.state().faults.mute_from = Some(n + writes + 1);
        let r = match what {
            "per-key table" => k.write_per_key([(ENTER, [9, 9, 9])]),
            "keymap" => k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))]),
            _ => k.write_macros(&[a_macro()]),
        };
        assert!(matches!(r, Err(AaError::Timeout { .. })), "{what}: {r:?}");
        assert!(!k.is_sane(), "{what}");
        sim.state().faults.mute_from = None;
        k.set_settle(Duration::ZERO);
        k.read_all().unwrap();
        k.settle = Duration::from_secs(60);
    }
}

#[test]
fn an_interrupted_keymap_write_is_repaired_to_the_factory_entries() {
    // A keymap write that stops after its first chunk leaves the rest of
    // the page erased: FF FF FF FF on the Fn key, the knob and the Fn
    // layer's firmware functions too, which no ordinary write may touch.
    // Written 00 00 00 00 they get their factory entries back.
    for layer in [Layer::Base, Layer::Fn] {
        let sim = Sim::ak980();
        let mut k = ready(&sim);
        let n = sim.state().packets.len();
        // The fresh read (10 chunks), the first write chunk, then a stall.
        sim.state().faults.fail_write = Some(n + 12);
        let r = k.apply_keymap(layer, [(W, KeyAction::key(0x05))]);
        assert!(r.unwrap_err().needs_reopen());
        let erased_slots = |s: &SimState| {
            let t = if layer == Layer::Base { &s.keymap } else { &s.fn_keymap };
            (0..128u8).filter(|&i| keymap::entry(t, i) == keymap::ERASED).collect::<Vec<u8>>()
        };
        let erased = erased_slots(&sim.state());
        assert!(erased.contains(&FN_AA) && erased.contains(&14) && erased.contains(&SPACE_AA), "{erased:?}");
        // Opened again: the gate passes (an erased entry is a known page).
        sim.state().faults.fail_write = None;
        let mut k = ready(&sim);
        // Any write of the layer repairs every erased slot.
        // The knob's factory entry (volume) is one the app does not know.
        k.apply_keymap(layer, [(A, KeyAction::key(0x06))]).unwrap();
        let s = sim.state();
        assert!(erased_slots(&s).is_empty(), "{layer:?}");
        let (t, factory) =
            if layer == Layer::Base { (&s.keymap, &s.factory_keymap) } else { (&s.fn_keymap, &s.default_fn) };
        for slot in [FN_AA, 13, 14, 15, SPACE_AA, 127] {
            assert_eq!(keymap::entry(t, slot), keymap::entry(factory, slot), "{layer:?} slot {slot}");
        }
        assert_eq!(keymap::entry(t, 49), [keymap::page::KEYBOARD, 0, 0x06, 0], "A as asked");
        drop(s);
        // "Default" on the Fn layer's Space (factory reset) is allowed only
        // while the slot is erased.
        if layer == Layer::Fn {
            assert!(matches!(k.apply_keymap(Layer::Fn, [(SPACE, KeyAction::key(0x2C))]), Ok(())));
            assert!(k.apply_keymap(Layer::Fn, [(SPACE, KeyAction::Default)]).is_err());
        }
    }

    // A restore repairs them as well, the Fn key and the knob included.
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    let backup = k.snapshot().unwrap().clone();
    let n = sim.state().packets.len();
    sim.state().faults.fail_write = Some(n + 12);
    let _ = k.apply_keymap(Layer::Fn, [(W, KeyAction::key(0x05))]);
    sim.state().faults.fail_write = None;
    let mut k = ready(&sim);
    let r = k.restore(&backup, None).unwrap();
    assert_eq!(r.written, ["Fn layer"]);
    assert!(r.kept.is_empty(), "{:?}", r.kept);
    assert_eq!(sim.state().fn_keymap, backup.fn_keymap.0);
}

#[test]
fn after_a_reset_frames_and_writes_wait_out_the_blink() {
    let sim = Sim::ak980().with_faults(Faults { reset_blink: Some(Duration::from_millis(80)), ..Faults::default() });
    let mut k = ready(&sim);
    k.set_settle(Duration::from_millis(100));
    std::thread::sleep(Duration::from_millis(110));
    let n = sim.state().packets.len();
    sim.state().faults.reset_before = Some(n + 1);
    k.read_effect().unwrap();
    assert_eq!(k.resets_reported(), 1);
    // The keyboard blinks: frames are refused, not sent into it.
    assert!(matches!(k.realtime_frame([(ENTER, [1, 2, 3])]), Err(AaError::Settling { .. })));
    assert!(sim.state().sent(cmd::REALTIME).is_empty());
    std::thread::sleep(Duration::from_millis(110));
    k.realtime_frame([(ENTER, [1, 2, 3])]).unwrap();
    assert!(sim.state().frames.last().unwrap().1, "shown");
    // A reset during a frame: the rest of it waits too.
    let n = sim.state().packets.len();
    sim.state().faults.reset_before = Some(n + 2);
    assert!(matches!(k.realtime_frame([]), Err(AaError::Settling { .. })));
    assert_eq!(sim.state().packets.len(), n + 2);
    // Writes: the gate is closed until a read; read at once, the write
    // still waits for the blink to end, so nothing is dropped.
    assert!(matches!(k.apply_effect(&red_breath()), Err(AaError::NotSane(why)) if why[0].contains("reset")));
    k.read_all().unwrap();
    let t = Instant::now();
    k.apply_effect(&red_breath()).unwrap();
    assert!(t.elapsed() >= Duration::from_millis(50), "waited for the blink");
    assert!(sim.state().dropped.is_empty());
    assert_eq!(sim.state().effect[0], 7);
}

// ------------------------------------------------------------------ screen

fn upload(sim: &Sim, k: &mut AaKeyboard<SimPort>) -> Result<AaScreenReport> {
    k.upload_screen(&mut sim.display(), &ScreenAnimation::still(test_pattern()), |_, _| {}, &AtomicBool::new(false))
}

#[test]
fn a_still_image_is_sixteen_packets() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    let mut display = sim.display();
    let mut seen = Vec::new();
    let r = k
        .upload_screen(
            &mut display,
            &ScreenAnimation::still(test_pattern()),
            |d, t| seen.push((d, t)),
            &AtomicBool::new(false),
        )
        .unwrap();
    assert_eq!((r.packets, r.packet_times.len(), r.stale_acks), (16, 16, 0));
    assert_eq!(seen.last(), Some(&(16, 16)));
    let s = sim.state();
    assert_eq!(s.screen.len(), 16);
    assert_eq!(&s.screen[0][..10], &[0xAA, 0x50, 0, 0, 16, 0, 0x50, 0x06, 1, 0]);
    assert!(s.screen.iter().all(|p| p.len() == 4104));
    assert_eq!(&s.screen[15][2..4], &[15, 0]);
}

#[test]
fn one_hundred_forty_frames() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    let anim = ScreenAnimation::new(vec![(Frame::filled(rgb565(0, 0, 255)), 50); 140]).unwrap();
    let r = k.upload_screen(&mut sim.display(), &anim, |_, _| {}, &AtomicBool::new(false)).unwrap();
    assert_eq!(r.packets, 2215);
    let s = sim.state();
    assert_eq!(s.screen.len(), 2215);
    assert_eq!(&s.screen[0][8..11], &[140, 50, 50]);
    assert_eq!(s.screen[0][8 + 140], 0, "no delay for the last frame");
}

#[test]
fn screen_answers_are_counted_one_per_packet_sent() {
    // The simulator refuses a packet written while an answer is unread, so
    // each of these uploads only finishes if no answer is taken for the
    // wrong packet.
    let late = Sim::ak980().with_faults(Faults { late_ack: Some(3), ..Faults::default() });
    let r = upload(&late, &mut ready(&late)).unwrap();
    assert_eq!(r.packets, 16);
    let s = late.state();
    assert_eq!(s.screen.len(), 17, "packet 2 went out twice");
    assert_eq!(s.screen[2], s.screen[3]);
    drop(s);

    let double = Sim::ak980().with_faults(Faults { double_ack: Some(2), ..Faults::default() });
    let r = upload(&double, &mut ready(&double)).unwrap();
    assert_eq!((r.packets, r.stale_acks), (16, 1));
    assert_eq!(double.state().screen.len(), 16);

    let lost = Sim::ak980().with_faults(Faults { drop_ack: Some(5), ..Faults::default() });
    upload(&lost, &mut ready(&lost)).unwrap();
    assert_eq!(lost.state().screen.len(), 17);
}

#[test]
fn after_a_cancelled_upload_the_command_channel_waits() {
    let sim = Sim::ak980();
    sim.state().upload_quiet = Duration::from_millis(20);
    let mut k = ready(&sim);
    k.set_upload_cooldown(Duration::from_millis(60));
    let cancel = AtomicBool::new(false);
    let still = ScreenAnimation::still(test_pattern());
    let r = k.upload_screen(
        &mut sim.display(),
        &still,
        |done, _| {
            if done == 3 {
                cancel.store(true, Ordering::Relaxed);
            }
        },
        &cancel,
    );
    assert!(matches!(r, Err(AaError::Cancelled { done: 3, total: 16 })));
    let n = sim.state().packets.len();
    assert!(matches!(k.read_effect(), Err(AaError::UploadInterrupted { .. })));
    assert!(matches!(k.apply_effect(&red_breath()), Err(AaError::UploadInterrupted { .. })));
    assert!(matches!(k.device_info(), Err(AaError::UploadInterrupted { .. })));
    assert_eq!(sim.state().packets.len(), n, "nothing on the command channel");
    // After the cooldown: one device-information request, then the rest.
    std::thread::sleep(Duration::from_millis(80));
    k.read_effect().unwrap();
    let s = sim.state();
    assert_eq!((s.packets[n][2], s.packets[n + 1][2]), (cmd::DEVICE_INFO, cmd::EFFECT));
}

#[test]
fn an_upload_that_stops_answering_silences_the_command_channel() {
    let sim = Sim::ak980().with_faults(Faults { mute_display_from: Some(5), ..Faults::default() });
    sim.state().upload_quiet = Duration::from_millis(20);
    let mut k = ready(&sim);
    k.set_upload_cooldown(Duration::from_millis(60));
    assert!(matches!(upload(&sim, &mut k), Err(AaError::Timeout { cmd: 0x50 })));
    assert_eq!(sim.state().screen.len(), 4 + ATTEMPTS);
    let n = sim.state().packets.len();
    assert!(matches!(k.set_clock(&clock_time()), Err(AaError::UploadInterrupted { .. })));
    assert!(matches!(upload(&sim, &mut k), Err(AaError::UploadInterrupted { .. })), "nor a new upload yet");
    assert_eq!(sim.state().packets.len(), n);
    std::thread::sleep(Duration::from_millis(80));
    k.set_clock(&clock_time()).unwrap();
}

#[test]
fn screen_limits() {
    let sim = Sim::ak980();
    sim.state().tft_frames = 24; // the keyboard takes 24 frames
    let mut k = ready(&sim);
    let anim = ScreenAnimation::new(vec![(Frame::filled(0), 50); 25]).unwrap();
    let r = k.upload_screen(&mut sim.display(), &anim, |_, _| {}, &AtomicBool::new(false));
    assert!(matches!(r, Err(AaError::Invalid(CodecError::Range { max: 24, .. }))));
    // Cancelled before the first packet: nothing sent, nothing to wait for.
    let still = ScreenAnimation::still(test_pattern());
    let r = k.upload_screen(&mut sim.display(), &still, |_, _| {}, &AtomicBool::new(true));
    assert!(matches!(r, Err(AaError::Cancelled { done: 0, total: 16 })));
    assert!(sim.state().screen.is_empty());
    k.read_effect().unwrap();

    let sim = Sim::ak980();
    sim.state().info[28] = 255; // no screen
    let mut k = ready(&sim);
    let r = k.upload_screen(&mut sim.display(), &still, |_, _| {}, &AtomicBool::new(false));
    assert!(matches!(r, Err(AaError::Unsupported(_))));

    // An untried firmware that reports no frame limit: a still picture
    // only, never an animation past a limit nobody knows.
    let (sim, mut k) = other_board(0x8802, 0x0129, 0);
    sim.state().tft_frames = 0;
    assert_eq!(k.device_info().unwrap().tft_max_frames, 0);
    let two = ScreenAnimation::new(vec![(Frame::filled(0), 50); 2]).unwrap();
    let r = k.upload_screen(&mut sim.display(), &two, |_, _| {}, &AtomicBool::new(false));
    assert!(matches!(r, Err(AaError::Invalid(CodecError::Range { max: 1, .. }))), "{r:?}");
    assert!(sim.state().screen.is_empty(), "nothing sent");
    k.upload_screen(&mut sim.display(), &still, |_, _| {}, &AtomicBool::new(false)).unwrap();
    // Firmware 769 without one keeps the 140 it always had.
    let sim = Sim::ak980();
    sim.state().tft_frames = 0;
    let mut k = ready(&sim);
    let thirty = ScreenAnimation::new(vec![(Frame::filled(0), 50); 30]).unwrap();
    k.upload_screen(&mut sim.display(), &thirty, |_, _| {}, &AtomicBool::new(false)).unwrap();
}

// ------------------------------------------------------------------ backup

#[test]
fn a_backup_restores_what_was_changed() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    let backup = k.snapshot().unwrap().clone();
    let original = sim.state().clone();

    k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))]).unwrap();
    k.apply_keymap(Layer::Fn, [(W, KeyAction::Consumer(0xE9))]).unwrap();
    k.apply_effect(&red_breath()).unwrap();
    k.write_per_key([(ENTER, [0xFF, 0, 0])]).unwrap();
    k.write_macros(&[a_macro()]).unwrap();

    let r = k.restore(&backup, None).unwrap();
    assert!(r.kept.is_empty());
    assert!(!r.effect_mode_guessed);
    assert_eq!(r.written, ["base layer", "Fn layer", "per-key table", "effect", "macros"]);
    let s = sim.state();
    assert_eq!(s.keymap, original.keymap);
    assert_eq!(s.fn_keymap, original.fn_keymap);
    // The factory table (all 00) shows every key dark: it goes back as
    // every key black, each entry with its index.
    assert!(original.per_key.iter().all(|&b| b == 0));
    assert_eq!(s.per_key, perkey::blank());
    assert_eq!(&s.macros[..400], &original.macros[..400]);
    assert_eq!(s.effect[..12], original.effect[..12]);
    assert_eq!(s.effect[14..], [0xAA, 0x55], "written the WebHID driver's way");
    assert!(s.sent(0x21).is_empty(), "a restore leaves the keyboard's own options alone");
    drop(s);
    // Restoring again changes nothing.
    assert!(k.restore(&backup, None).unwrap().written.is_empty());
}

#[test]
fn a_restore_keeps_firmware_functions_the_keyboard_no_longer_has() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    let backup = k.snapshot().unwrap().clone();
    let original = sim.state().keymap.clone();
    // The user changed the base layer, and put ordinary keys on Fn+Space
    // (factory reset) and Fn+↑ (brightness up).
    k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))]).unwrap();
    k.apply_keymap(Layer::Fn, [(SPACE, KeyAction::key(0x2C)), (UP, KeyAction::Consumer(0xE9))]).unwrap();
    let r = k.restore(&backup, None).unwrap();
    assert_eq!(r.written, ["base layer"], "the base layer is restored all the same");
    assert_eq!(sim.state().keymap, original);
    let kept: Vec<(Layer, u8, Option<u8>)> = r.kept.iter().map(|s| (s.layer, s.slot, s.led)).collect();
    assert_eq!(kept, [(Layer::Fn, SPACE_AA, Some(SPACE)), (Layer::Fn, 90, Some(UP))]);
    assert_eq!(r.kept[0].backup, [0x0D, 0, 0, 1]);
    assert!(r.kept[0].reason.contains("firmware function 1"), "{}", r.kept[0].reason);
    assert_eq!(slot(&sim.state().fn_keymap, SPACE_AA), [0x02, 0x00, 0x2C, 0x00]);
}

#[test]
fn a_restore_keeps_entries_the_encoder_would_refuse() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    let mut backup = k.snapshot().unwrap().clone();
    // Macro 200 in play mode 7: page 6, but nothing this driver writes.
    keymap::set_entry(&mut backup.keymap.0, 49, [0x06, 200, 7, 0]);
    let r = k.restore(&backup, None).unwrap();
    assert_eq!(r.kept.iter().map(|s| (s.layer, s.slot)).collect::<Vec<_>>(), [(Layer::Base, 49)]);
    assert!(r.written.is_empty());
    assert_eq!(slot(&sim.state().keymap, 49), [0x02, 0x00, 0x04, 0x00]);
}

#[test]
fn a_restore_reports_the_fn_key_knob_and_tail_it_keeps() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    let original = sim.state().clone();
    let mut backup = k.snapshot().unwrap().clone();
    let other = [0x02, 0x00, 0x05, 0x00];
    for (fn_layer, s) in [(false, FN_AA), (false, 13), (true, 126)] {
        let table = if fn_layer { &mut backup.fn_keymap.0 } else { &mut backup.keymap.0 };
        assert_ne!(slot(table, s), other);
        keymap::set_entry(table, s, other);
    }
    let r = k.restore(&backup, None).unwrap();
    assert!(r.written.is_empty(), "nothing else differs");
    let kept: Vec<(Layer, u8, [u8; 4])> = r.kept.iter().map(|s| (s.layer, s.slot, s.backup)).collect();
    assert_eq!(kept, [(Layer::Base, FN_AA, other), (Layer::Base, 13, other), (Layer::Fn, 126, other)]);
    assert_eq!(r.kept[0].led, Some(FN));
    assert!(r.kept[0].reason.contains("Fn key"), "{}", r.kept[0].reason);
    assert!(r.kept[1].reason.contains("knob"), "{}", r.kept[1].reason);
    assert!(r.kept[2].reason.contains("126"), "{}", r.kept[2].reason);
    let s = sim.state();
    assert_eq!((&s.keymap, &s.fn_keymap), (&original.keymap, &original.fn_keymap));
}

#[test]
fn a_restore_that_fails_part_way_says_what_it_wrote() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    let backup = k.snapshot().unwrap().clone();
    k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))]).unwrap();
    k.apply_keymap(Layer::Fn, [(W, KeyAction::Consumer(0xE9))]).unwrap();
    k.apply_effect(&red_breath()).unwrap();
    sim.state().faults.ignore_writes = Some(cmd::SET_EFFECT);
    let err = k.restore(&backup, None).unwrap_err();
    let AaError::RestoreIncomplete { section, report, error } = &err else { panic!("{err:?}") };
    assert_eq!((*section, report.written.as_slice()), ("effect", &["base layer", "Fn layer"][..]));
    assert!(matches!(**error, AaError::Readback { what: "effect" }));
    assert!(!err.needs_reopen());
    assert!(err.to_string().contains("already written: base layer, Fn layer"), "{err}");
    assert_eq!(sim.state().keymap, backup.keymap.0, "the base layer is back");

    // A stalled first write: nothing written, and the channel must go.
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    let backup = k.snapshot().unwrap().clone();
    let n = sim.state().packets.len();
    k.restore(&backup, None).unwrap();
    let reads = sim.state().packets.len() - n;
    k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))]).unwrap();
    let n = sim.state().packets.len();
    sim.state().faults.fail_write = Some(n + reads + 1);
    let err = k.restore(&backup, None).unwrap_err();
    assert!(
        matches!(&err, AaError::RestoreIncomplete { section: "base layer", report, .. } if report.written.is_empty()),
        "{err:?}"
    );
    assert!(err.needs_reopen(), "{err}");
}

#[test]
fn a_per_key_backup_without_its_colour_gets_the_neutral_one() {
    // Per-key colours and mode set with AJAZZ's tool: the colour reads back
    // as the quirk, and the mode as 0, which off would read too.
    let sim = Sim::ak980();
    {
        let mut s = sim.state();
        s.set_effect_by_another_tool([128, 0xFF, 0x69, 0xB4, 0xFF, 0, 0, 0, 0, 3, 3, 0, 0, 0, 0xAA, 0x55]);
        s.per_key = perkey::blank().to_vec();
        perkey::set(&mut s.per_key, ENTER_AA, [0xFF, 0, 0]);
    }
    let mut k = ready(&sim);
    let backup = k.snapshot().unwrap().clone();
    assert_eq!((backup.effect_color, backup.effect_mode), (None, None));
    assert!(!backup.effect_mode_known());
    // Reading the same now: left alone.
    assert!(k.restore(&backup, None).unwrap().written.is_empty());
    k.apply_effect(&red_breath()).unwrap();
    let r = k.restore(&backup, None).unwrap();
    assert_eq!(r.written, ["effect"]);
    // The backup's table lights a key: per-key mode, never off.
    assert!(r.effect_mode_guessed);
    let s = sim.state().effect;
    assert_eq!((s[..4].to_vec(), s[8], s[9]), (vec![128, 0xFF, 0xFF, 0xFF], 0, 3), "per-key mode, white, level 3");

    // A backup whose table lights nothing goes back as off (the same look).
    let sim = Sim::ak980();
    sim.state().set_effect_by_another_tool([0, 0, 0, 0, 0xFF, 0, 0, 0, 0, 3, 3, 0, 0, 0, 0xAA, 0x55]);
    let mut k = ready(&sim);
    let backup = k.snapshot().unwrap().clone();
    k.apply_effect(&red_breath()).unwrap();
    let r = k.restore(&backup, None).unwrap();
    assert!(r.effect_mode_guessed);
    assert_eq!(sim.state().effect[0], 0);
}

#[test]
fn a_backup_keeps_the_mode_written_not_off() {
    // Per-key colours saved from Keymotion: the backup taken after says
    // 128, though the keyboard reads 0, and a restore writes 128 back.
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    k.apply_per_key([(ENTER, [0xFF, 0, 0])], 4).unwrap();
    let backup = k.read_all().unwrap();
    assert_eq!((backup.effect.0[0], backup.effect_mode), (0, Some(128)));
    let json = serde_json::to_string(&backup).unwrap();
    assert!(json.contains("\"effect_mode\":128"), "{json}");
    k.apply_effect(&red_breath()).unwrap();
    let r = k.restore(&backup, None).unwrap();
    assert!(!r.effect_mode_guessed);
    assert_eq!(r.written, ["effect"]);
    assert_eq!(sim.state().effect[..4], [128, 0x00, 0x80, 0xFF][..], "per-key, the colour it had");
    assert_eq!(sim.state().effect[9], 4);
}

#[test]
fn a_restore_that_cannot_finish_writes_nothing() {
    // 100 one-step macros stored with AJAZZ's hub: inside the keyboard's
    // memory, so the gate takes them, but one more than this driver ever
    // writes (99, as the WebHID driver).
    let sim = Sim::ak980();
    {
        let mut s = sim.state();
        for i in 0..100usize {
            let at = 400 + i * 8;
            s.macros[i * 4..i * 4 + 4].copy_from_slice(&(at as u32).to_le_bytes());
            s.macros[at..at + 8].copy_from_slice(&[2, 0, 0, 0, 10, 0, 4, 0xB0]);
        }
    }
    let mut k = ready(&sim);
    let backup = k.snapshot().unwrap().clone();
    assert_eq!(backup.macros().iter().filter(|m| !m.is_empty()).count(), 100);
    // Kept as they are, they are no reason to fail.
    k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))]).unwrap();
    assert_eq!(k.restore(&backup, None).unwrap().written, ["base layer"]);
    // Changed, they cannot be written back: nothing is, the keymap included.
    k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))]).unwrap();
    k.write_macros(&[]).unwrap();
    let n = writes(&sim);
    let err = k.restore(&backup, None).unwrap_err();
    assert!(matches!(err, AaError::TooLarge { macros: 100, .. }), "{err}");
    assert_eq!(writes(&sim), n, "planned before anything was sent");
}

#[test]
fn a_backup_without_its_colour_asks_for_it_before_writing() {
    let sim = Sim::ak980();
    sim.state().set_effect_by_another_tool(pink_static());
    let mut k = ready(&sim);
    let backup = k.snapshot().unwrap().clone();
    assert_eq!(backup.effect_color, None);
    k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))]).unwrap();
    k.apply_effect(&red_breath()).unwrap();
    let n = writes(&sim);
    assert!(matches!(k.restore(&backup, None), Err(AaError::ColorUnknown)));
    assert_eq!(writes(&sim), n, "nothing written, the keymap included");
    let r = k.restore(&backup, Some(PINK)).unwrap();
    assert_eq!(r.written, ["base layer", "effect"]);
    assert_eq!(sim.state().effect, pink_static());
    // Mode and levels already match: the effect is left alone.
    assert!(k.restore(&backup, None).unwrap().written.is_empty());
}

#[test]
fn a_backup_from_another_keyboard_or_broken_is_refused() {
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    let mut other = k.snapshot().unwrap().clone();
    other.info.0[14] = 0x2C;
    other.device = DeviceInfo::parse(&other.info.0).unwrap().into();
    assert!(matches!(k.restore(&other, None), Err(AaError::NotSane(_))));
    let mut broken = k.snapshot().unwrap().clone();
    broken.per_key.0.pop();
    assert!(matches!(k.restore(&broken, None), Err(AaError::NotSane(_))));
    assert_eq!(writes(&sim), 0);
}

#[test]
fn backups_are_json_with_hex_strings() {
    let sim = Sim::ak980();
    let snap = keyboard(&sim).read_all().unwrap();
    let json = serde_json::to_string(&snap).unwrap();
    assert!(json.contains("\"info\":\"4000000c450c398001"), "{}", &json[..80]);
    assert!(json.contains("\"effect_color\":{\"color\":[0,128,255],\"color_mode\":0}"), "{json}");
    let back: AaSnapshot = serde_json::from_str(&json).unwrap();
    assert_eq!(back, snap);
    assert!(serde_json::from_str::<AaSnapshot>(&json.replace("\"info\":\"40", "\"info\":\"4")).is_err());
    assert!(serde_json::from_str::<AaSnapshot>(&json.replace("\"info\":\"40", "\"info\":\"zz")).is_err());
    // A backup without the colour and mode fields (beta.1) reads as
    // "unknown".
    let old = json
        .replace(",\"effect_color\":{\"color\":[0,128,255],\"color_mode\":0}", "")
        .replace(",\"effect_mode\":null", "");
    assert!(!old.contains("effect_mode"));
    let old: AaSnapshot = serde_json::from_str(&old).unwrap();
    assert_eq!((old.effect_color, old.effect_mode), (None, None));
}

// ------------------------------------------------------------------ the simulator's own checks

#[test]
#[should_panic(expected = "guard refuses")]
fn the_simulator_catches_a_packet_past_the_guard() {
    let sim = Sim::ak980();
    let mut port = sim.command();
    let mut factory_reset = [0u8; 65];
    factory_reset[1..4].copy_from_slice(&[0xAA, 0x0F, 0xFF]);
    let _ = port.write(&factory_reset);
}

#[test]
#[should_panic(expected = "table guard refuses")]
fn the_simulator_catches_a_new_firmware_function() {
    let sim = Sim::ak980();
    let mut port = sim.command();
    let mut table = sim.state().keymap.clone();
    keymap::set_entry(&mut table, 49, [0x0D, 0, 0, 1]);
    for ch in frame::chunks(512, 0, true) {
        let w = frame::wire(&frame::request(cmd::SET_KEYMAP, &ch, 0, &table[ch.offset..]));
        let _ = port.write(&w);
    }
}

#[test]
fn the_simulator_ands_a_page_that_was_not_erased() {
    // AJAZZ's WebHID driver's 56-byte chunks never start one on 1024: the
    // second page is programmed over what it held. After a HID reset that
    // is 00, and 00 AND anything stays 00.
    let sim = Sim::ak980();
    sim.state().macros.fill(0);
    let mut port = sim.command();
    let image: Vec<u8> = (0..1200).map(|i| (i % 251) as u8 | 1).collect();
    for ch in frame::chunks(image.len(), 0, true) {
        let w = frame::wire(&frame::request(cmd::SET_MACROS, &ch, 0, &image[ch.offset..]));
        port.write(&w).unwrap();
    }
    let s = sim.state();
    assert_eq!(&s.macros[..1008], &image[..1008], "the first page was erased");
    assert!(s.macros[1024..1200].iter().all(|&b| b == 0), "the second was not");
    drop(s);
    // The same image cut on the page boundary lands whole.
    let sim = Sim::ak980();
    sim.state().macros.fill(0);
    let mut port = sim.command();
    for ch in frame::paged_chunks(image.len()) {
        let w = frame::wire(&frame::request(cmd::SET_MACROS, &ch, 0, &image[ch.offset..]));
        port.write(&w).unwrap();
    }
    assert_eq!(&sim.state().macros[..1200], &image[..]);
}

#[test]
#[should_panic(expected = "written again from address 0 with no read between")]
fn the_simulator_catches_beta_1s_macro_order_with_a_short_block() {
    // An empty table, the one-chunk block, the table again, the block's
    // chunk again: every chunk continues a write from 0, but the table goes
    // out twice.
    let sim = Sim::ak980();
    let mut port = sim.command();
    let mut send = |addr: u16, data: &[u8]| {
        let ch = frame::Chunk { offset: 0, addr, len: data.len() as u8, last: false };
        port.write(&frame::wire(&frame::request(cmd::SET_MACROS, &ch, 0, data))).unwrap();
    };
    let block = [4, 0, 0, 0, 10, 0, 4, 0xB0, 0, 0, 4, 0x30];
    for at in (0..400).step_by(56) {
        send(at as u16, &[0u8; 56][..(400 - at).min(56)]);
    }
    send(400, &block);
    let mut table = [0u8; 56];
    table[..4].copy_from_slice(&400u32.to_le_bytes());
    send(0, &table);
}

#[test]
#[should_panic(expected = "does not continue a table write")]
fn the_simulator_catches_a_patch_in_the_middle_of_a_page() {
    // What beta.1 did with macros: the table again after the blocks, then
    // the last block chunk again.
    let sim = Sim::ak980();
    let mut port = sim.command();
    let ch = frame::Chunk { offset: 0, addr: 400, len: 12, last: true };
    let w = frame::wire(&frame::request(cmd::SET_MACROS, &ch, 0, &[4, 0, 0, 0, 10, 0, 4, 0xB0, 0, 0, 4, 0x30]));
    let _ = port.write(&w);
}

#[test]
fn the_simulator_reads_like_firmware_769() {
    let sim = Sim::ak980();
    let mut s = sim.state();
    // The device information: a fixed flash block, four bytes filled in.
    s.battery = 77;
    let i = DeviceInfo::parse(&s.info_read()).unwrap();
    assert_eq!((i.battery_level, i.charge_status, i.tft_max_frames, i.version), (77, 2, 146, 0x0301));
    // Modes 0, 20, 21, 128 read 0; an unknown mode written is ignored.
    for (m, read) in [(0u8, 0u8), (1, 1), (19, 19), (20, 0), (21, 0), (128, 0)] {
        s.set_effect_by_another_tool([m, 1, 2, 3, 0xFF, 0, 0, 0, 0, 5, 3, 0, 0, 0, 0xAA, 0x55]);
        let e = s.effect_read();
        assert_eq!((e[0], &e[1..4], e[8]), (read, &[0xFF, 0xFF, 0xFF][..], 1), "{m}");
    }
    s.set_effect_by_another_tool([99, 1, 2, 3, 0xFF, 0, 0, 0, 0, 5, 3, 0, 0, 0, 0xAA, 0x55]);
    assert_eq!(s.effect[0], 128, "the last valid one stays");
}

#[test]
#[should_panic(expected = "before the previous answer was read")]
fn the_simulator_catches_a_screen_packet_sent_too_early() {
    let sim = Sim::ak980();
    let mut port = sim.display();
    let blob = kb_protocol::aa::screen::blob(&ScreenAnimation::still(test_pattern()), screen::ByteOrder::LowFirst);
    for i in 0..2 {
        let mut w = vec![0u8; screen::WIRE_LEN];
        w[1..].copy_from_slice(&screen::packet(&blob, i, 16));
        let _ = port.write(&w);
    }
}

// ------------------------------------------------------------------ the AK980 V2 PRO

/// The AK980 V2 PRO's layout, from its own model file.
fn v2_pro_layout() -> AaLayout {
    AaLayout::from_model(Sim::v2_pro_model()).unwrap()
}

/// A driver on the simulated AK980 V2 PRO, with its USB ids, that passed
/// the sanity gate.
fn v2_pro_ready(sim: &Sim) -> AaKeyboard<SimPort> {
    let mut k = AaKeyboard::new(sim.command(), v2_pro_layout(), Sim::v2_pro_usb());
    k.set_settle(Duration::ZERO);
    k.read_all().unwrap();
    assert!(k.is_sane(), "{:?}", k.sanity_reasons());
    k
}

#[test]
fn the_v2_pro_reads_like_the_ak980_pro_with_its_own_ids() {
    // The same keys on the same slots: every LED here means what it means
    // on the AK980 PRO.
    assert_eq!(v2_pro_layout().keys(), layout().keys());
    assert_eq!(v2_pro_layout().fn_slot(), Some(FN_AA));
    let sim = Sim::ak980_v2_pro();
    let mut k = AaKeyboard::new(sim.command(), v2_pro_layout(), Sim::v2_pro_usb());
    k.set_settle(Duration::ZERO);
    let i = k.device_info().unwrap();
    assert_eq!((i.vid, i.pid, i.version, i.product), (0x0C45, 0x8802, 0x0129, super::sim::V2_PRO_PRODUCT));
    let snap = k.read_all().unwrap();
    assert!(k.is_sane(), "{:?}", k.sanity_reasons());
    assert_eq!((snap.device.pid, snap.device.version, snap.device.product), (0x8802, 0x0129, 14));
    // The macro memory it reports, and byte 1, which says whether to trust
    // it, kept as read.
    assert_eq!((snap.device.macro_space_size, snap.info.0[1]), (3072, 0));
    // The reads the WebHID driver makes on connect, and nothing else.
    let cmds: std::collections::BTreeSet<u8> = sim.state().packets.iter().map(|p| p[2]).collect();
    assert_eq!(cmds.into_iter().collect::<Vec<_>>(), [0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x1C]);
    assert_eq!(writes(&sim), 0);
    assert_eq!(check_sanity(&snap, Sim::v2_pro_usb()), Ok(()));
    // Under firmware 769's ids it would not be this keyboard: the gate
    // stays closed.
    let why: Vec<String> = check_reasons(&snap, Sim::usb()).iter().map(ToString::to_string).collect();
    assert!(why.iter().any(|r| r == "product id 8802, but the USB device is 8039"), "{why:?}");
    assert!(why.iter().any(|r| r == "firmware version 0129, but the USB device reports 0301"), "{why:?}");
}

#[test]
fn the_v2_pro_takes_the_ak980_pros_writes_on_the_same_paths() {
    let sim = Sim::ak980_v2_pro();
    let mut k = v2_pro_ready(&sim);

    // An effect.
    k.apply_effect(&red_breath()).unwrap();
    assert_eq!(sim.state().effect, [7, 0xFF, 0x20, 0x00, 0xFF, 0, 0, 0, 0, 4, 1, 1, 0, 0, 0xAA, 0x55]);
    assert_eq!(k.effect_settings().unwrap(), (EffectSettings { speed: 1, ..red_breath() }, true));

    // Per-key colours, by LED, on the slots AJAZZ's V2 PRO key list gives.
    k.apply_per_key([(ENTER, [0xFF, 0, 0]), (ESC, [0, 0xFF, 0]), (W, [0, 0, 0xFF])], 3).unwrap();
    {
        let s = sim.state();
        assert_eq!(perkey::get(&s.per_key, ENTER_AA), [0xFF, 0, 0]);
        assert_eq!(perkey::get(&s.per_key, 0), [0, 0xFF, 0], "Esc");
        assert_eq!(perkey::get(&s.per_key, 34), [0, 0, 0xFF], "W");
        assert_eq!((s.effect[0], s.effect[9]), (effect::MODE_PER_KEY, 3));
    }
    let shown = k.read_per_key().unwrap();
    assert_eq!(shown.iter().find(|(l, _)| *l == ENTER).unwrap().1, [0xFF, 0, 0]);

    // A keymap change: A sends B, no other slot moves.
    let before = sim.state().keymap.clone();
    k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))]).unwrap();
    let after = sim.state().keymap.clone();
    assert_eq!(slot(&after, 49), [0x02, 0x00, 0x05, 0x00], "A is slot 49");
    for s in (0..128u8).filter(|&s| s != 49) {
        assert_eq!(slot(&after, s), slot(&before, s), "slot {s}");
    }
    let map = k.read_keymap(Layer::Base).unwrap();
    assert_eq!(map.iter().find(|(l, _)| *l == A).unwrap().1, Binding::Action(KeyAction::key(0x05)));

    // A macro.
    k.write_macros(&[a_macro()]).unwrap();
    assert_eq!(&sim.state().macros[..4], &[0x90, 0x01, 0x00, 0x00], "pointer 400");
    let back = k.read_macros().unwrap();
    assert_eq!(macros::to_steps(&back[0]).unwrap(), a_macro());

    // The clock, a live frame and a still image.
    k.set_clock(&clock_time()).unwrap();
    assert_eq!(sim.state().clock.as_deref().map(<[u8]>::len), Some(24));
    k.realtime_frame([(ENTER, [1, 2, 3])]).unwrap();
    assert!(sim.state().frames.last().unwrap().0.chunks(4).any(|e| e == [ENTER_AA, 1, 2, 3]));
    assert_eq!(upload(&sim, &mut k).unwrap().packets, 16);

    // Every write read back as sent, and a full read agrees.
    assert!(k.is_sane(), "{:?}", k.sanity_reasons());
    let snap = k.read_all().unwrap();
    assert!(k.is_sane(), "{:?}", k.sanity_reasons());
    assert_eq!(slot(&snap.keymap.0, 49), [0x02, 0x00, 0x05, 0x00]);
    assert_eq!(snap.macro_blocks.len(), 1);
    assert_eq!(snap.device.pid, 0x8802);
}

#[test]
fn a_v2_pro_backup_restores_and_another_keyboards_is_refused() {
    let sim = Sim::ak980_v2_pro();
    let mut k = v2_pro_ready(&sim);
    let backup = k.snapshot().unwrap().clone();
    let original = sim.state().clone();
    k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))]).unwrap();
    k.apply_effect(&red_breath()).unwrap();
    k.write_per_key([(ENTER, [0xFF, 0, 0])]).unwrap();
    k.write_macros(&[a_macro()]).unwrap();
    k.restore(&backup, None).unwrap();
    {
        let s = sim.state();
        assert_eq!(s.keymap, original.keymap);
        assert_eq!(s.effect[..12], original.effect[..12]);
        assert_eq!(perkey::get(&s.per_key, ENTER_AA), [0, 0, 0]);
        assert_eq!(&s.macros[..400], &original.macros[..400]);
    }
    // An AK980 PRO's backup (firmware 769's ids) is not this keyboard's.
    let ak980 = ready(&Sim::ak980()).snapshot().unwrap().clone();
    let n = writes(&sim);
    assert!(matches!(k.restore(&ak980, None), Err(AaError::NotSane(_))));
    assert_eq!(writes(&sim), n, "nothing written");
}

// ------------------------------------------------------------------ the AK980 V2 PRO and the write safety rules

/// Where each `25` write chunk sent to `sim` so far ends.
fn v2_pro_macro_ends(sim: &Sim) -> Vec<usize> {
    sim.state()
        .sent(cmd::SET_MACROS)
        .iter()
        .map(|w| usize::from(u16::from_le_bytes([w[4], w[5]])) + usize::from(w[3]))
        .collect()
}

#[test]
fn the_v2_pro_keeps_to_912_bytes_of_macros_unless_it_vouches_for_more() {
    let step = MacroStep::new(StepKind::KeyDown, 0x04, 10);
    // As simulated: 3072 bytes reported, byte 1 = 0. AJAZZ's WebHID driver
    // writes 512 bytes of blocks to this board, and so does this one.
    let sim = Sim::ak980_v2_pro();
    let mut k = v2_pro_ready(&sim);
    let info = *k.info().unwrap();
    assert_eq!((info.macro_space_flag, info.macro_space_size), (0, 3072));
    assert_eq!((macros::area(&info), macros::capacity(&info), k.macro_capacity()), (912, 512, 512));
    let n = sim.state().packets.len();
    assert!(matches!(k.write_macros(&[vec![step; 128]]), Err(AaError::TooLarge { limit: 512, .. })));
    assert_eq!(sim.state().packets.len(), n, "nothing sent");
    k.write_macros(&[vec![step; 127]]).unwrap();
    assert_eq!(v2_pro_macro_ends(&sim).iter().max(), Some(&912));
    assert_eq!(k.read_macros().unwrap()[0].len(), 127);
    // A block past 912, left by a tool that took the 3072 bytes at their
    // word: past this keyboard's macro memory, so no macro is written.
    {
        let mut s = sim.state();
        s.macros[4..8].copy_from_slice(&1000u32.to_le_bytes());
        s.macros[1000..1008].copy_from_slice(&[2, 0, 0, 0, 10, 0, 4, 0xB0]);
    }
    let snap = k.read_all().unwrap();
    assert!(k.is_sane() && k.lacks(Section::Macros));
    let odd = check_reasons(&snap, k.usb);
    assert!(odd.iter().any(|r| r.to_string().contains("macro slot 1 at address 1000")), "{odd:?}");
    let n = writes(&sim);
    assert!(matches!(k.write_macros(&[a_macro()]), Err(AaError::Unsupported(_))));
    assert_eq!(writes(&sim), n, "nothing written");
    k.apply_effect(&red_breath()).unwrap();

    // Byte 1 = 1: the board vouches for its 3072 bytes, as AJAZZ's driver
    // has it, and the blocks may reach the third page.
    let sim = Sim::ak980_v2_pro();
    sim.state().info[1] = 1;
    let mut k = v2_pro_ready(&sim);
    assert_eq!(k.macro_capacity(), 2672);
    k.write_macros(&[vec![step; 300], vec![step; 300]]).unwrap();
    assert!(v2_pro_macro_ends(&sim).iter().any(|&e| e > 2048));
    assert_eq!(k.read_macros().unwrap()[1].len(), 300);
    assert!(k.is_sane(), "{:?}", k.sanity_reasons());
}

#[test]
fn a_v2_pro_per_key_write_keeps_the_flag_in_its_last_bytes() {
    // `AA 55` in bytes 510–511, as a 0x88xx sibling (the NUT87) keeps it;
    // whether the V2 PRO does is not known.
    let sim = Sim::ak980_v2_pro();
    sim.state().per_key[508..].copy_from_slice(&[127, 0, 0xAA, 0x55]);
    let mut k = v2_pro_ready(&sim);
    let backup = k.snapshot().unwrap().clone();
    k.apply_per_key([(ENTER, [0xFF, 0, 0]), (ESC, [0, 0xFF, 0])], 5).unwrap();
    {
        let s = sim.state();
        assert_eq!(perkey::get(&s.per_key, ENTER_AA), [0xFF, 0, 0]);
        assert_eq!(perkey::get(&s.per_key, 0), [0, 0xFF, 0]);
        assert_eq!(&s.per_key[508..], &[127, 0, 0xAA, 0x55], "bytes 510–511 survive");
        assert!(perkey::is_well_formed(&s.per_key));
    }
    // And a restore of the backup keeps them too.
    k.restore(&backup, None).unwrap();
    let s = sim.state();
    assert_eq!(perkey::get(&s.per_key, ENTER_AA), [0, 0, 0]);
    assert_eq!(&s.per_key[508..], &[127, 0, 0xAA, 0x55]);
}

#[test]
fn an_advanced_key_on_the_v2_pro_blocks_nothing_and_stays() {
    // MT on A and SOCD on W, set up in AJAZZ's software (the V2 PRO's
    // advanced keys, 8802 notes §3.8).
    let mt = [page::MT, 1, 4, 0];
    let socd = [page::SOCD, 50, 0, 0];
    let sim = Sim::ak980_v2_pro();
    {
        let mut s = sim.state();
        keymap::set_entry(&mut s.keymap, 49, mt);
        keymap::set_entry(&mut s.keymap, 34, socd);
    }
    // The gate passes (it refused every write before).
    let mut k = v2_pro_ready(&sim);
    let base = k.read_keymap(Layer::Base).unwrap();
    assert_eq!(base.iter().find(|(l, _)| *l == A).unwrap().1, Binding::Raw(mt));
    // A keymap write to another key keeps both where they are.
    k.apply_keymap(Layer::Base, [(ENTER, KeyAction::key(0x05))]).unwrap();
    {
        let s = sim.state();
        assert_eq!(slot(&s.keymap, ENTER_AA), [0x02, 0x00, 0x05, 0x00]);
        assert_eq!((slot(&s.keymap, 49), slot(&s.keymap, 34)), (mt, socd));
    }
    // Every other write goes too, and a full read still passes.
    k.apply_effect(&red_breath()).unwrap();
    k.write_macros(&[a_macro()]).unwrap();
    k.read_all().unwrap();
    assert!(k.is_sane(), "{:?}", k.sanity_reasons());
    assert_eq!(slot(&sim.state().keymap, 49), mt);
}

#[test]
fn reading_an_unknown_keyboards_identity_sends_the_device_information_request_only() {
    let sim = Sim::ak980_v2_pro();
    let mut port = sim.command();
    let info = read_identity(&mut port).unwrap();
    assert_eq!((info.pid, info.version, info.product), (0x8802, 0x0129, 14));
    let s = sim.state();
    assert_eq!(s.packets.len(), 1, "one request");
    assert_eq!(&s.packets[0][1..3], &[0xAA, cmd::DEVICE_INFO]);
}

#[test]
fn a_keyboard_that_does_not_answer_gives_no_identity() {
    let sim = Sim::ak980().with_faults(Faults { silent_info: true, ..Faults::default() });
    let mut port = sim.command();
    assert!(matches!(read_identity(&mut port), Err(AaError::Timeout { .. })));
}

// ------------------------------------------ keyboards without some of the sections

/// A driver on a keyboard known from its maker's list only.
fn listed(sim: &Sim, id: &str, usb: UsbIdentity) -> AaKeyboard<SimPort> {
    let mut k = AaKeyboard::new(sim.command(), AaLayout::from_model(Sim::listed_model(id)).unwrap(), usb);
    k.set_settle(Duration::ZERO);
    k
}

fn he80(sim: &Sim) -> AaKeyboard<SimPort> {
    listed(sim, "board-epomaker-he80-aa", Sim::he80_usb())
}

#[test]
fn a_keyboard_without_the_factory_fn_layer_is_driven_all_but_its_fn_layer() {
    // An Epomaker HE80 (issue #374): `1C` never answers, everything else does.
    let sim = Sim::he80();
    let mut k = he80(&sim);
    let snap = k.read_all().unwrap();
    assert!(k.is_sane(), "{:?}", k.sanity_reasons());
    assert_eq!((snap.keymap.0.len(), snap.fn_keymap.0.len(), snap.default_fn.0.len()), (512, 512, 0));
    // What it says of itself, as its owner read it.
    let i = snap.device_info().unwrap();
    assert_eq!((i.manufacturer, i.product, i.work_mode, i.battery_level), (358, 4100, 15, 16));
    assert!(k.lacks(Section::FnLayer) && !k.lacks(Section::Lights) && !k.lacks(Section::Macros));
    // Asked as often as anything unanswered, once more after the device
    // information answered, then left alone.
    let asked: Vec<u8> = sim.state().packets.iter().map(|p| p[2]).collect();
    let first = asked.iter().position(|&c| c == cmd::DEFAULT_FN).unwrap();
    let mut want = vec![cmd::DEFAULT_FN; ATTEMPTS];
    want.push(cmd::DEVICE_INFO);
    want.extend([cmd::DEFAULT_FN; ATTEMPTS]);
    want.push(cmd::EFFECT);
    assert_eq!(asked[first..first + want.len()], want);

    // Lights, the base layer and macros are written and read back.
    k.apply_effect(&red_breath()).unwrap();
    k.apply_per_key([(ENTER, [1, 2, 3])], 5).unwrap();
    k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))]).unwrap();
    k.apply_keymap(Layer::Base, [(A, KeyAction::Default)]).unwrap();
    k.write_macros(&[vec![MacroStep::new(StepKind::KeyDown, 4, 10), MacroStep::new(StepKind::KeyUp, 4, 10)]]).unwrap();
    assert!(k.is_sane(), "{:?}", k.sanity_reasons());
    // The Fn layer is not: nothing says which of its keys reset the keyboard.
    let n = writes(&sim);
    let refused = k.apply_keymap(Layer::Fn, [(A, KeyAction::key(0x05))]);
    assert!(matches!(refused, Err(AaError::Unsupported(_))), "{refused:?}");
    assert_eq!(writes(&sim), n);
    assert!(sim.state().sent(cmd::SET_FN_KEYMAP).is_empty());
}

#[test]
fn a_backup_without_the_fn_layer_puts_the_rest_back() {
    let sim = Sim::he80();
    let mut k = he80(&sim);
    let backup = k.read_all().unwrap();
    // The same through the file: an empty section stays empty.
    let backup: AaSnapshot = serde_json::from_str(&serde_json::to_string(&backup).unwrap()).unwrap();
    assert_eq!(check_sanity(&backup, Sim::he80_usb()), Ok(()));
    k.apply_effect(&red_breath()).unwrap();
    k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))]).unwrap();
    let color = EffectColor { color: [9, 9, 9], color_mode: 0 };
    let r = k.restore(&backup, Some(color)).unwrap();
    assert_eq!(r.lacking, [Section::FnLayer]);
    assert!(r.written.contains(&"base layer") && r.written.contains(&"effect"), "{:?}", r.written);
    assert!(!r.written.contains(&"Fn layer"));
    assert!(sim.state().sent(cmd::SET_FN_KEYMAP).is_empty());
    assert_eq!(sim.state().keymap, backup.keymap.0);
}

#[test]
fn a_section_that_answers_late_is_not_missing() {
    let sim = Sim::he80();
    sim.state().faults.unanswered.clear();
    sim.state().faults.slow_start = Some((cmd::DEFAULT_FN, ATTEMPTS));
    let mut k = he80(&sim);
    let snap = k.read_all().unwrap();
    assert!(k.is_sane() && !k.lacks(Section::FnLayer));
    assert_eq!(snap.default_fn.0.len(), keymap::LEN);
}

#[test]
fn a_backup_missing_only_the_factory_fn_layer_still_holds_the_user_s() {
    // Taken while `1C` was silent; the keyboard answers it now.
    let sim = Sim::he80();
    let mut k = he80(&sim);
    let backup = k.read_all().unwrap();
    assert!(backup.lacks(Section::FnLayer));
    sim.state().faults.unanswered.clear();
    k.read_all().unwrap();
    k.apply_keymap(Layer::Fn, [(A, KeyAction::key(0x05))]).unwrap();
    let r = k.restore(&backup, None).unwrap();
    assert_eq!((r.written.as_slice(), r.lacking.as_slice()), (&["Fn layer"][..], &[][..]));
    assert_eq!(sim.state().fn_keymap, backup.fn_keymap.0);
}

#[test]
fn a_keyboard_without_macros_takes_everything_else() {
    // The KD2 (0C45:80AF): its maker's driver has no macro page.
    let usb = UsbIdentity { pid: 0x80AF, release: 0x0100, ..Sim::usb() };
    let id = "board-kd2-aa";
    let sim = Sim::listed(id, usb);
    sim.state().faults.unanswered = vec![(cmd::MACROS, 0)];
    let mut k = listed(&sim, id, usb);
    let backup = k.read_all().unwrap();
    assert!(k.is_sane(), "{:?}", k.sanity_reasons());
    assert!(k.lacks(Section::Macros) && !k.lacks(Section::FnLayer) && !k.lacks(Section::Lights));
    k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))]).unwrap();
    let steps = vec![MacroStep::new(StepKind::KeyDown, 4, 10), MacroStep::new(StepKind::KeyUp, 4, 10)];
    let n = writes(&sim);
    assert!(matches!(k.write_macros(&[steps]), Err(AaError::Unsupported(_))));
    assert_eq!(writes(&sim), n);
    let r = k.restore(&backup, None).unwrap();
    assert_eq!((r.written.as_slice(), r.lacking.as_slice()), (&["base layer"][..], &[Section::Macros][..]));
}

#[test]
fn a_keyboard_that_goes_silent_is_not_one_without_a_section() {
    // Silent from its first `1C` on: the read fails, as before.
    let sim = Sim::he80();
    let mut k = he80(&sim);
    k.read_all().unwrap();
    let before = sim.state().packets.iter().position(|p| p[2] == cmd::DEFAULT_FN).unwrap();
    let sim = Sim::he80();
    sim.state().faults.mute_from = Some(before + 1);
    let mut k = he80(&sim);
    assert!(matches!(k.read_all(), Err(AaError::Timeout { cmd: cmd::DEFAULT_FN })));
    assert!(!k.is_sane());
    // A section that breaks off part-way is no missing one either.
    let sim = Sim::he80();
    sim.state().faults.unanswered = vec![(cmd::DEFAULT_FN, 56)];
    let mut k = he80(&sim);
    assert!(matches!(k.read_all(), Err(AaError::Timeout { cmd: cmd::DEFAULT_FN })));
    assert!(!k.is_sane());
}

#[test]
fn a_keyboard_known_to_have_every_section_must_answer_for_each() {
    for c in [cmd::FN_KEYMAP, cmd::DEFAULT_FN, cmd::EFFECT, cmd::PER_KEY, cmd::MACROS] {
        let sim = Sim::ak980();
        sim.state().faults.unanswered = vec![(c, 0)];
        let mut k = keyboard(&sim);
        assert!(matches!(k.read_all(), Err(AaError::Timeout { cmd }) if cmd == c), "{c:02X}");
        assert!(!k.is_sane());
    }
    // The makers' list says the HE80 has lights and macros: it must answer.
    for c in [cmd::EFFECT, cmd::PER_KEY, cmd::MACROS, cmd::KEYMAP, cmd::OPTIONS] {
        let sim = Sim::he80();
        sim.state().faults.unanswered.push((c, 0));
        let mut k = he80(&sim);
        assert!(k.read_all().is_err(), "{c:02X}");
        assert!(!k.is_sane());
    }
}

#[test]
fn without_a_fn_layer_its_factory_state_is_not_asked_for() {
    let sim = Sim::he80();
    sim.state().faults.unanswered = vec![(cmd::FN_KEYMAP, 0)];
    let mut k = he80(&sim);
    k.read_all().unwrap();
    assert!(k.is_sane() && k.lacks(Section::FnLayer));
    assert!(sim.state().sent(cmd::DEFAULT_FN).is_empty());
}

#[test]
fn a_keyboard_sold_without_lights_still_takes_keys() {
    // The AK820 MAX without lights (0C45:80B9): its maker's driver never
    // asks for the effect or the per-key table.
    let usb = UsbIdentity { pid: 0x80B9, release: 0x0111, ..Sim::usb() };
    let id = "board-ak820-max-lightles-aa";
    let sim = Sim::listed(id, usb);
    sim.state().faults.unanswered = vec![(cmd::EFFECT, 0), (cmd::PER_KEY, 0), (cmd::DEFAULT_FN, 0)];
    let mut k = listed(&sim, id, usb);
    let backup = k.read_all().unwrap();
    assert!(k.is_sane(), "{:?}", k.sanity_reasons());
    assert!(k.lacks(Section::Lights) && !k.lacks(Section::Macros));
    k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))]).unwrap();
    let n = writes(&sim);
    assert!(matches!(k.apply_effect(&red_breath()), Err(AaError::Unsupported(_))));
    assert!(matches!(k.write_per_key([(ENTER, [1, 2, 3])]), Err(AaError::Unsupported(_))));
    assert!(matches!(k.apply_per_key([(ENTER, [1, 2, 3])], 5), Err(AaError::Unsupported(_))));
    assert_eq!(writes(&sim), n);
    // A restore needs no effect colour: there is no effect.
    let r = k.restore(&backup, None).unwrap();
    assert_eq!(
        (r.written.as_slice(), r.lacking.as_slice()),
        (&["base layer"][..], &[Section::FnLayer, Section::Lights][..])
    );
}

/// The effect block Keymotion 1.4.2 sent, to every "AA" keyboard alike. Not
/// to be changed with the driver: it is what the driver is held to.
fn effect_of_1_4_2(s: &EffectSettings) -> [u8; effect::LEN] {
    const LEVELS: [u8; 6] = [1, 1, 2, 3, 4, 5];
    let level = |app: u8| LEVELS[usize::from(app)];
    let [r, g, b] = s.color;
    let (brightness, speed) = (level(s.brightness), level(s.speed));
    [s.mode, r, g, b, 0xFF, 0, 0, 0, u8::from(s.rainbow), brightness, speed, s.direction, 0, 0, 0xAA, 0x55]
}

/// Every effect the app offers, every level, both directions, with and
/// without a colour of its own.
fn effects_of_the_app() -> Vec<EffectSettings> {
    let of = |mode: u8, brightness: u8, speed: u8| EffectSettings {
        mode,
        color: [0x12, 0x34, 0x56],
        rainbow: mode % 2 == 0,
        brightness,
        speed,
        direction: u8::from(mode % 3 == 0),
    };
    let modes = (0..=19).map(|m| of(m, m % 6, 5 - m % 6));
    let levels = (0..=5).flat_map(|b| [of(1, b, 3), of(11, 4, b)]);
    modes.chain(levels).collect()
}

/// Every USB id of the "AA" keyboards with lights.
fn lit_keyboards() -> Vec<(&'static Model, &'static ModeSpec)> {
    kb_devices::catalogue()
        .unwrap()
        .iter()
        .flat_map(|m| m.modes.iter().map(move |q| (m, q)))
        .filter(|(m, q)| q.kind == ConnectionKind::Usb && m.protocol_of(q) == Protocol::AjazzAa)
        .filter(|(_, q)| q.capabilities.contains(&Capability::Lighting))
        .collect()
}

/// What makes a change to one keyboard's lights safe for the others: the
/// bytes every keyboard gets, against those of 1.4.2.
#[test]
fn a_keyboard_without_rules_of_its_own_gets_the_bytes_of_1_4_2() {
    // The checksum of what 1.4.2 sent, so that the function above can't
    // follow a change either (FNV-1a).
    let mut sum = 0x811C_9DC5_u32;
    for byte in effects_of_the_app().iter().flat_map(effect_of_1_4_2) {
        sum = (sum ^ u32::from(byte)).wrapping_mul(0x0100_0193);
    }
    assert_eq!(sum, 0x136C_C803);

    let mut plain = 0;
    for (m, q) in lit_keyboards() {
        if q.one_color || q.level_max.is_some() || !q.no_effects.is_empty() {
            continue;
        }
        plain += 1;
        let at = format!("{} {:04X}:{:04X}", m.id, q.vid, q.pid);
        let usb = UsbIdentity { vid: q.vid, pid: q.pid, release: 0x0100 };
        let sim = Sim::listed(&m.id, usb);
        let mut k = listed(&sim, &m.id, usb);
        k.read_all().unwrap();
        assert!(k.is_sane(), "{at}: {:?}", k.sanity_reasons());
        for s in effects_of_the_app() {
            k.apply_effect(&s).unwrap_or_else(|e| panic!("{at}: {s:?}: {e}"));
            assert_eq!(sim.state().effect, effect_of_1_4_2(&s), "{at}: {s:?}");
        }
        if q.capabilities.contains(&Capability::PerKeyRgb) {
            for brightness in 0..=5 {
                k.apply_per_key([(m.geometry.as_ref().unwrap().keys[0].led, [1, 2, 3])], brightness).unwrap();
                let e = sim.state().effect;
                assert_eq!((e[0], e[9]), (128, [1, 1, 2, 3, 4, 5][usize::from(brightness)]), "{at}");
            }
        }
    }
    // 803 of the 1,152 USB ids; the other 349 are the next test's.
    assert!(plain > 780, "{plain}");
}

/// The rest: the same bytes, but for what the maker's driver says.
#[test]
fn a_keyboard_with_rules_of_its_own_gets_those_bytes_and_no_others() {
    let mut seen = (0, 0);
    for (m, q) in lit_keyboards() {
        let lights = AaLayout::from_model(m).unwrap().lights(q.vid, q.pid);
        if !q.one_color && q.level_max.is_none() && q.no_effects.is_empty() {
            assert_eq!(lights.top, 5);
            continue;
        }
        seen.0 += 1;
        let at = format!("{} {:04X}:{:04X}", m.id, q.vid, q.pid);
        let usb = UsbIdentity { vid: q.vid, pid: q.pid, release: 0x0100 };
        let sim = Sim::listed(&m.id, usb);
        let mut k = listed(&sim, &m.id, usb);
        k.read_all().unwrap();
        assert!(k.is_sane(), "{at}: {:?}", k.sanity_reasons());
        for s in effects_of_the_app() {
            let held = sim.state().effect;
            let n = writes(&sim);
            if q.no_effects.contains(&s.mode) {
                assert!(matches!(k.apply_effect(&s), Err(AaError::Unsupported(_))), "{at}: {s:?}");
                assert_eq!(writes(&sim), n, "{at}: nothing sent");
                assert_eq!(sim.state().effect, held, "{at}");
                seen.1 += 1;
                continue;
            }
            let mut want = effect_of_1_4_2(&s);
            for byte in [9, 10] {
                want[byte] = if want[byte] == 5 { lights.top } else { want[byte] };
            }
            if q.one_color {
                want[1..4].copy_from_slice(&[0xFF; 3]);
                want[8] = 1;
            }
            k.apply_effect(&s).unwrap_or_else(|e| panic!("{at}: {s:?}: {e}"));
            assert_eq!(sim.state().effect, want, "{at}: {s:?}");
            // And read back, it is what the app saved.
            let back = k.current_effect().unwrap().settings();
            assert_eq!((back.mode, back.direction), (s.mode, s.direction), "{at}");
            if lights.top >= 5 {
                assert_eq!((back.brightness, back.speed), (s.brightness.max(1), s.speed.max(1)), "{at}");
            }
        }
        let first = m.geometry.as_ref().unwrap().keys[0].led;
        let r = k.apply_per_key([(first, [1, 2, 3])], 5);
        if q.capabilities.contains(&Capability::PerKeyRgb) {
            r.unwrap();
            let e = sim.state().effect;
            assert_eq!((e[0], e[9]), (128, lights.top), "{at}");
        } else {
            assert!(matches!(r, Err(AaError::Unsupported(_))), "{at}: {r:?}");
        }
    }
    assert!(seen.0 >= 348 && seen.1 > 40, "{seen:?}");
}

/// 1.4.2 and back, on an MK87 (0C45:8047, six levels) and on a keyboard with
/// five: what is there is recognised and shown, nothing is rewritten by
/// itself, and a restore puts back the byte the backup holds.
#[test]
fn a_level_saved_by_another_version_is_shown_and_comes_back() {
    let app = |level: u8| EffectSettings { brightness: level, speed: level, ..red_breath() };
    for (id, pid, top) in [("board-ajazz-keyboard-aa-8047", 0x8047, 6), ("board-epomaker-he80-aa", 0x8092, 5)] {
        let usb = UsbIdentity { pid, release: 0x0100, ..Sim::usb() };
        let sim = Sim::listed(id, usb);
        // As 1.4.2 left it, its 5 a 5.
        sim.state().set_effect_by_another_tool(effect_of_1_4_2(&app(5)));
        let mut k = listed(&sim, id, usb);
        k.read_all().unwrap();
        let (n, read) = (writes(&sim), k.current_effect().unwrap());
        assert_eq!((read.settings().brightness, read.settings().speed), (5, 5), "{id}: shown as the 5 it was");
        let known = k.recognised(AaEffect::from_settings(&app(5)).unwrap(), &read.effect).expect("the app's own");
        assert_eq!((known.brightness, known.color), (5, red_breath().color), "{id}");
        assert_eq!(writes(&sim), n, "{id}: looking writes nothing");
        let mut old = k.snapshot().unwrap().clone();
        old.effect_color = Some(PINK.into());

        // The next save is the keyboard's highest, and reads as 5 again.
        k.apply_effect(&app(5)).unwrap();
        assert_eq!(sim.state().effect[9..=10], [top, top], "{id}");
        assert_eq!(k.current_effect().unwrap().settings().brightness, 5, "{id}");
        let new = k.snapshot().unwrap().clone();

        // The old backup gives the old byte back, the new one the new.
        let r = k.restore(&old, None).unwrap();
        assert_eq!(sim.state().effect[9..=10], [5, 5], "{id}: {:?}", r.written);
        k.restore(&new, None).unwrap();
        assert_eq!(sim.state().effect[9..=10], [top, top], "{id}");

        // A 6 another program left on a keyboard with five levels is shown
        // as 5, and never sent.
        let mut six = effect_of_1_4_2(&app(5));
        (six[9], six[10]) = (6, 6);
        sim.state().set_effect_by_another_tool(six);
        let mut k = listed(&sim, id, usb);
        let mut backup = k.read_all().unwrap();
        assert!(k.is_sane(), "{id}: {:?}", k.sanity_reasons());
        assert_eq!(k.current_effect().unwrap().settings().brightness, 5, "{id}");
        backup.effect_color = Some(PINK.into());
        k.apply_effect(&app(2)).unwrap();
        k.restore(&backup, None).unwrap();
        assert_eq!(sim.state().effect[9..=10], [top, top], "{id}");
    }
}

fn effect_writes(sim: &Sim) -> usize {
    sim.state().packets.iter().filter(|p| p[2] == cmd::SET_EFFECT).count()
}

/// What a maker's driver writes, one of its keyboards may still not keep.
#[test]
fn a_keyboard_without_the_sixth_level_gets_the_fifth_from_then_on() {
    let id = "board-ajazz-keyboard-aa-8047";
    let usb = UsbIdentity { pid: 0x8047, release: 0x0100, ..Sim::usb() };
    let full = EffectSettings { brightness: 5, speed: 5, ..red_breath() };
    for fault in [SixthLevel::Ignored, SixthLevel::Kept(0xFF), SixthLevel::Kept(5), SixthLevel::Kept(0)] {
        let sim = Sim::listed(id, usb);
        sim.state().faults.sixth = Some(fault);
        let mut k = listed(&sim, id, usb);
        k.read_all().unwrap();
        k.apply_effect(&full).unwrap_or_else(|e| panic!("{fault:?}: {e}"));
        assert_eq!(sim.state().effect[9..=10], [5, 5], "{fault:?}");
        assert_eq!(effect_writes(&sim), 2, "{fault:?}");
        assert!(k.is_sane() && k.sixth().refused && !k.below_top(), "{fault:?}");
        let held = k.current_effect().unwrap();
        assert_eq!((held.settings(), held.color_known), (full, true), "{fault:?}");
        // Once: an effect, a design and the next connection know it.
        k.apply_effect(&EffectSettings { brightness: 2, ..full }).unwrap();
        k.apply_per_key([(ENTER, [1, 2, 3])], 5).unwrap();
        assert_eq!((effect_writes(&sim), sim.state().effect[9]), (4, 5), "{fault:?}");
        let known = k.sixth();
        let mut k = listed(&sim, id, usb);
        k.set_sixth(known);
        k.read_all().unwrap();
        assert!(!k.below_top(), "{fault:?}");
        k.apply_effect(&full).unwrap();
        assert_eq!(effect_writes(&sim), 5, "{fault:?}");
        // A backup from a keyboard that kept one goes back as far as it can.
        let mut six = k.snapshot().unwrap().clone();
        (six.effect.0[9], six.effect.0[10]) = (6, 6);
        six.effect_color = Some(PINK.into());
        k.restore(&six, None).unwrap();
        assert_eq!(sim.state().effect[9..=10], [5, 5], "{fault:?}");
    }
    // A keyboard that takes no write at all is an error as before, and says
    // nothing about the level.
    let sim = Sim::listed(id, usb);
    sim.state().faults.ignore_writes = Some(cmd::SET_EFFECT);
    let mut k = listed(&sim, id, usb);
    k.read_all().unwrap();
    assert_eq!(k.writes_sent(), 0, "reading sends nothing that changes it");
    assert!(matches!(k.apply_effect(&full), Err(AaError::Readback { what: "effect" })));
    assert!(!k.sixth().refused && k.writes_sent() > 0);
    // One that keeps it is told once.
    let sim = Sim::listed(id, usb);
    let mut k = listed(&sim, id, usb);
    k.read_all().unwrap();
    k.apply_effect(&full).unwrap();
    assert_eq!((effect_writes(&sim), k.sixth().refused), (1, false));
}

/// A light key pressed, or the maker's program saving, between the write and
/// its read-back: the fifth goes, and the next save tries the sixth again.
#[test]
fn only_a_level_that_came_back_otherwise_counts_as_refused() {
    let id = "board-ajazz-keyboard-aa-8047";
    let usb = UsbIdentity { pid: 0x8047, release: 0x0100, ..Sim::usb() };
    let full = EffectSettings { brightness: 5, speed: 2, ..red_breath() };
    let now = effect_of_1_4_2(&full);
    let with = |at: usize, byte: u8| {
        let mut e = now;
        e[at] = byte;
        e
    };
    // Another effect, another speed (not the sixth here), and another
    // direction where the effect has one.
    let wave = (1..20).find(|&m| effect::info(m).is_some_and(|fx| fx.has(caps::DIRECTION2))).unwrap();
    for (mode, at, byte) in [(full.mode, 0, 2), (full.mode, 10, 4), (wave, 11, now[11] ^ 1)] {
        let full = EffectSettings { mode, ..full };
        let mut other = with(at, byte);
        if at != 0 {
            other[0] = mode;
        }
        let sim = Sim::listed(id, usb);
        sim.state().faults.effect_meanwhile = Some(other);
        let mut k = listed(&sim, id, usb);
        k.read_all().unwrap();
        k.apply_effect(&full).unwrap();
        let held = sim.state().effect;
        assert_eq!((held[0], held[9]), (full.mode, 5), "{other:?}");
        assert!(k.is_sane() && !k.sixth().refused && k.below_top(), "{other:?}");
        k.apply_effect(&full).unwrap();
        assert_eq!((effect_writes(&sim), sim.state().effect[9]), (3, 6), "{other:?}");
    }
}

/// A sixth level answered with other data, or not at all: the keyboard is
/// read again and gets the fifth. The error says nothing for good.
#[test]
fn a_sixth_level_that_ends_in_an_error_is_followed_by_the_fifth() {
    let id = "board-ajazz-keyboard-aa-8047";
    let usb = UsbIdentity { pid: 0x8047, release: 0x0100, ..Sim::usb() };
    let full = EffectSettings { brightness: 5, speed: 5, ..red_breath() };
    for (fault, tries) in [(SixthLevel::Answered(5), 1), (SixthLevel::Silent, ATTEMPTS)] {
        let sim = Sim::listed(id, usb);
        sim.state().faults.sixth = Some(fault);
        let mut k = listed(&sim, id, usb);
        k.read_all().unwrap();
        k.apply_effect(&full).unwrap_or_else(|e| panic!("{fault:?}: {e}"));
        assert_eq!(sim.state().effect[9..=10], [5, 5], "{fault:?}");
        assert_eq!(effect_writes(&sim), tries + 1, "{fault:?}");
        assert!(k.is_sane() && !k.sixth().refused && !k.below_top(), "{fault:?}");
        let held = k.current_effect().unwrap();
        assert_eq!((held.settings(), held.color_known), (full, true), "{fault:?}");
        // Not again on this connection, once more on the next.
        k.apply_effect(&full).unwrap();
        assert_eq!(effect_writes(&sim), tries + 2, "{fault:?}");
        let known = k.sixth();
        sim.state().faults.sixth = None;
        let mut k = listed(&sim, id, usb);
        k.set_sixth(known);
        k.read_all().unwrap();
        k.apply_effect(&full).unwrap();
        assert_eq!(sim.state().effect[9..=10], [6, 6], "{fault:?}");
    }

    // One lost answer to the read-back is asked for again: no fifth goes.
    // None at all from then on: an error as before, and nothing more sent.
    let sim = Sim::listed(id, usb);
    let mut k = listed(&sim, id, usb);
    k.read_all().unwrap();
    let n = sim.state().packets.len();
    sim.state().faults.drop_reply = Some(n + 2);
    k.apply_effect(&full).unwrap();
    assert_eq!((effect_writes(&sim), sim.state().effect[9]), (1, 6));
    let n = sim.state().packets.len();
    sim.state().faults.mute_from = Some(n + 2);
    assert!(matches!(k.apply_effect(&full), Err(AaError::Timeout { cmd: cmd::EFFECT })));
    assert_eq!(effect_writes(&sim), 2);
    assert!(!k.is_sane() && !k.sixth().refused);
}

/// Somebody whose light is at the 5 of 1.4.2 can save it again: nothing else
/// about it has changed.
#[test]
fn a_light_below_the_keyboards_highest_says_so() {
    let id = "board-ajazz-keyboard-aa-8047";
    let usb = UsbIdentity { pid: 0x8047, release: 0x0100, ..Sim::usb() };
    let at = |mode: u8, brightness: u8, speed: u8| EffectSettings { mode, brightness, speed, ..red_breath() };
    for (id, pid, held, below) in [
        (id, 0x8047, at(7, 5, 3), true),
        (id, 0x8047, at(7, 2, 5), true),
        (id, 0x8047, at(7, 4, 4), false),
        // Static has no speed to see, off has neither.
        (id, 0x8047, at(1, 3, 5), false),
        (id, 0x8047, at(128, 5, 3), true),
        (id, 0x8047, at(128, 3, 5), false),
        ("board-epomaker-he80-aa", 0x8092, at(7, 5, 5), false),
    ] {
        let usb = UsbIdentity { pid, ..usb };
        let sim = Sim::listed(id, usb);
        sim.state().set_effect_by_another_tool(effect_of_1_4_2(&held));
        let mut k = listed(&sim, id, usb);
        k.read_all().unwrap();
        assert_eq!(k.below_top(), below, "{id} {held:?}");
        if below && held.mode == 7 {
            k.apply_effect(&held).unwrap();
            assert!(!k.below_top(), "{held:?}");
        }
    }
}

/// The makers' programs write a sixth level in colours the keyboard doesn't
/// tell: it is the app's only when the app wrote it.
#[test]
fn a_sixth_level_from_another_program_is_not_taken_for_the_apps() {
    let id = "board-ajazz-keyboard-aa-8047";
    let usb = UsbIdentity { pid: 0x8047, release: 0x0100, ..Sim::usb() };
    let sim = Sim::listed(id, usb);
    let saved = EffectSettings { brightness: 5, speed: 5, ..red_breath() };
    let app = AaEffect::from_settings(&saved).unwrap();
    // The app saved red at 5 on 1.4.2; then the maker's program blue at 6.
    let mut blue = effect_of_1_4_2(&EffectSettings { color: [0, 0, 0xFF], ..saved });
    (blue[9], blue[10]) = (6, 6);
    sim.state().set_effect_by_another_tool(blue);
    let mut k = listed(&sim, id, usb);
    let backup = k.read_all().unwrap();
    let read = k.current_effect().unwrap();
    assert!(!read.color_known);
    assert_eq!(k.recognised(app, &read.effect), None);
    k.apply_effect(&EffectSettings { mode: 2, brightness: 3, ..saved }).unwrap();
    assert!(matches!(k.restore(&backup, None), Err(AaError::ColorUnknown)), "the user is asked");

    // Saved from here, it is the app's again, on the next connection too.
    k.apply_effect(&saved).unwrap();
    let known = k.sixth();
    let mut k = listed(&sim, id, usb);
    k.set_sixth(known);
    k.read_all().unwrap();
    let read = k.current_effect().unwrap().effect;
    assert_eq!(k.recognised(app, &read).map(|e| (e.brightness, e.color)), Some((6, saved.color)));
    let other = AaEffect { color: [0, 0xFF, 0], ..app };
    assert_eq!(k.recognised(other, &read), None, "the record is about another light by now");
}

/// A backup from 1.4.2 may hold an effect the keyboard doesn't have.
#[test]
fn a_restore_leaves_out_an_effect_the_keyboard_does_not_have() {
    // An EWEADN X87 of the one-colour kind: no Breath (7), no colours key by
    // key (128).
    let id = "board-eweadn-x87-aa";
    let usb = UsbIdentity { pid: 0x8001, release: 0x0100, ..Sim::usb() };
    let sim = Sim::listed(id, usb);
    let mut k = listed(&sim, id, usb);
    k.read_all().unwrap();
    k.apply_effect(&EffectSettings { mode: 1, ..red_breath() }).unwrap();
    let held = sim.state().effect;
    let now = k.snapshot().unwrap().clone();
    // Named by the backup, or only told by its lit per-key table.
    for (raw, known, lit) in [(7, None, false), (0, Some(effect::MODE_PER_KEY), true), (0, None, true)] {
        let mut backup = now.clone();
        backup.effect.0[0] = raw;
        backup.effect_mode = known;
        if lit {
            perkey::set(&mut backup.per_key.0, ENTER_AA, [1, 2, 3]);
        }
        let n = writes(&sim);
        let r = k.restore(&backup, None).unwrap();
        let left = if raw == 7 { 7 } else { effect::MODE_PER_KEY };
        assert_eq!((r.effect_left, r.written.len()), (Some(left), 0), "{raw} {known:?}");
        assert_eq!(writes(&sim), n, "{raw} {known:?}: nothing sent");
        assert_eq!(sim.state().effect, held);
    }
}

#[test]
fn levels_stop_where_the_keyboards_maker_stops() {
    // An X87Pro (0C45:80A1): its maker's driver writes 1 to 4. The same name
    // on 0C45:8802 takes 5.
    let id = "board-x87pro-aa";
    for (pid, most) in [(0x80A1, 4), (0x8802, 5)] {
        let usb = UsbIdentity { pid, release: 0x0100, ..Sim::usb() };
        let sim = Sim::listed(id, usb);
        let mut k = listed(&sim, id, usb);
        k.read_all().unwrap();
        assert!(k.is_sane(), "{:?}", k.sanity_reasons());
        let full = EffectSettings { brightness: 5, speed: 5, ..red_breath() };
        k.apply_effect(&full).unwrap();
        let held = k.current_effect().unwrap();
        assert_eq!((held.effect.brightness, held.effect.speed), (most, most), "{pid:04X}");
        assert!(held.color_known, "read back as written");
        k.apply_effect(&EffectSettings { brightness: 3, speed: 2, ..full }).unwrap();
        assert_eq!(sim.state().effect[9..=10], [3, 2]);
        k.apply_per_key([(ENTER, [1, 2, 3])], 5).unwrap();
        assert_eq!(sim.state().effect[9], most);
        // What the app remembers as 5 is what this keyboard holds as 4.
        let app = AaEffect::from_settings(&full).unwrap();
        assert_eq!(k.as_written(app).brightness, most);
    }
}

#[test]
fn lights_of_one_color_get_no_color_of_the_app_s() {
    // An NK87-BL (0C45:8016): its maker's driver offers no colour and sends
    // back the white it read. An EWEADN X87 is sold in both kinds.
    for (id, pid, one) in [
        ("board-nk87-bl-aa", 0x8016, true),
        ("board-eweadn-x87-aa", 0x8001, true),
        ("board-eweadn-x87-aa", 0x80B2, false),
    ] {
        let usb = UsbIdentity { pid, release: 0x0100, ..Sim::usb() };
        let sim = Sim::listed(id, usb);
        let mut k = listed(&sim, id, usb);
        k.read_all().unwrap();
        // An effect all three have; Breathing is not on the X87.
        let blue =
            EffectSettings { mode: 9, color: [0, 0, 0xFF], rainbow: false, brightness: 4, speed: 2, ..red_breath() };
        k.apply_effect(&blue).unwrap();
        let sent = sim.state().effect;
        assert_eq!((sent[0], sent[9], sent[10]), (blue.mode, 4, 2), "{id} {pid:04X}");
        let color: &[u8] = if one { &[0xFF, 0xFF, 0xFF] } else { &[0, 0, 0xFF] };
        assert_eq!((&sent[1..4], sent[8]), (color, u8::from(one)), "{id} {pid:04X}");

        // A backup that doesn't know its colour goes back all the same, and
        // one the keyboard holds already is not written again.
        let mut backup = k.snapshot().unwrap().clone();
        backup.effect_color = None;
        k.apply_effect(&EffectSettings { brightness: 1, ..blue }).unwrap();
        let back = k.restore(&backup, None);
        assert_eq!(back.is_ok(), one, "{id} {pid:04X}: {back:?}");
        if one {
            assert_eq!(sim.state().effect, sent);
            assert!(!k.restore(&backup, None).unwrap().written.contains(&"effect"));
        }
    }
}

#[test]
fn the_app_s_effect_is_recognised_as_saved_and_as_written() {
    let usb = UsbIdentity { pid: 0x80A1, release: 0x0100, ..Sim::usb() };
    let k = listed(&Sim::listed("board-x87pro-aa", usb), "board-x87pro-aa", usb);
    let app = AaEffect::from_settings(&EffectSettings { brightness: 5, speed: 5, ..red_breath() }).unwrap();
    let read = |level| AaEffect { brightness: level, speed: level, ..app }.with_color(effect::READBACK_QUIRK);
    // 1.4.2 wrote the 5 as it is; the keyboard, or a backup, still holds it.
    for level in [5, 4] {
        let known = k.recognised(app, &read(level)).expect("the app's");
        assert_eq!((known.brightness, known.color_part()), (level, app.color_part()));
    }
    assert_eq!(k.recognised(app, &read(3)), None);
}

#[test]
fn a_brand_s_own_vendor_id_is_the_keyboard_s() {
    // An AIM MAG68 (38A6:2760): the device information may name the USB
    // device's vendor or SONiX, nothing else.
    let usb = UsbIdentity { vid: 0x38A6, pid: 0x2760, release: 0x0100 };
    let id = "board-aim-mag68-aa";
    for (named, sane) in [(0x38A6u16, true), (0x0C45, true), (0x05AC, false)] {
        let sim = Sim::listed(id, usb);
        sim.state().info[4..6].copy_from_slice(&named.to_le_bytes());
        let mut k = listed(&sim, id, usb);
        k.read_all().unwrap();
        assert_eq!(k.is_sane(), sane, "{named:04X}: {:?}", k.sanity_reasons());
        assert_eq!(k.realtime_frame([(ENTER, [1, 2, 3])]).is_ok(), sane, "{named:04X}");
        if !sane {
            assert_eq!(k.sanity_reasons(), ["vendor id 05AC, but the USB device is 38A6"]);
        }
    }
    // SONiX's own ids name SONiX only.
    assert!(!Sim::usb().names_vendor(0x38A6));
}

/// A keyboard of the makers' list that is `f`, and a simulated one.
fn first_listed(f: impl Fn(&Model) -> bool) -> (Sim, &'static Model, UsbIdentity) {
    let aa = |m: &&Model| m.protocol == Protocol::AjazzAa && !m.modes[0].one_color && f(m);
    let m = kb_devices::catalogue().unwrap().iter().find(aa).unwrap();
    let usb = UsbIdentity { vid: m.modes[0].vid, pid: m.modes[0].pid, release: 0x0100 };
    (Sim::listed(&m.id, usb), m, usb)
}

/// An Epomaker HE80 that is off says 25, a number its maker lists for other
/// keyboards (issue #374). So could any other: one picked from drawings, one
/// with a model file.
#[test]
fn off_is_saved_on_a_keyboard_that_reports_it_with_another_number() {
    let he80 = (Sim::he80(), Sim::listed_model("board-epomaker-he80-aa"), Sim::he80_usb());
    let picked = first_listed(|m| m.by_choice && !m.modes[0].more_effects.contains(&25));
    let v2 = (Sim::ak980_v2_pro(), Sim::v2_pro_model(), Sim::v2_pro_usb());
    for (sim, model, usb) in [he80, picked, v2, (Sim::ak980(), Sim::model(), Sim::usb())] {
        let id = &model.id;
        sim.state().off_reads = 25;
        let mut k = on(&sim, model, usb);
        let off = EffectSettings { mode: 0, brightness: 4, speed: 3, direction: 0, ..red_breath() };
        k.apply_effect(&off).unwrap();
        let read = sim.state().effect_read();
        assert_eq!(read[..12], [25, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 1, 4, 3, 0], "{id}: what it reports");
        assert!(k.is_sane(), "{id}: {:?}", k.sanity_reasons());
        let now = k.current_effect().unwrap();
        assert_eq!((now.effect.mode, now.effect.color, now.mode_known, now.color_known), (0, off.color, true, true));
        // The next connection finds it off, which is all it can tell.
        let mut k = on(&sim, model, usb);
        let backup = k.snapshot().unwrap().clone();
        let now = k.current_effect().unwrap();
        assert_eq!((now.effect.mode, now.mode_known, now.color_known), (0, true, false), "{id}");
        assert!(!k.below_top());
        assert_eq!(k.off_number(), Some(25));
        let app = AaEffect::from_settings(&off).unwrap();
        assert_eq!(k.recognised(app, &backup.effect().unwrap()), Some(app), "{id}: the app's record says the same");

        // The backup has what the keyboard said, and goes back as off. So
        // does one of 1.4.2, which had sent a 25 itself and so knew "its"
        // colour (report 105).
        assert_eq!((backup.effect.0[0], backup.effect_mode), (25, None));
        let n = writes(&sim);
        assert!(k.restore(&backup, None).unwrap().written.is_empty() && writes(&sim) == n, "{id}: off already");
        let older = AaSnapshot { effect_color: Some(PINK.into()), ..backup.clone() };
        for backup in [&backup, &older] {
            k.apply_effect(&red_breath()).unwrap();
            let r = k.restore(backup, None).unwrap();
            assert_eq!((r.written.as_slice(), r.effect_left), (&["effect"][..], None), "{id}");
            assert!(r.effect_off, "{id}: and it says so");
            assert_eq!(sim.state().effect[0], 0, "{id}");
        }
        assert!(sim.state().sent(cmd::SET_EFFECT).iter().all(|p| p[9] != 25), "{id}: never sent");

        // Its number for off is that after nothing else: a light that went
        // out by itself was not saved.
        for mode in [2, 20, 128] {
            k.apply_effect(&EffectSettings { mode, ..off }).unwrap();
            sim.state().faults.effect_reads = Some(25);
            assert!(k.apply_effect(&EffectSettings { mode, speed: 4, ..off }).is_err(), "{id} {mode}");
            sim.state().faults.effect_reads = None;
            k.read_all().unwrap();
        }
    }
}

/// An AK980 V2 PRO reports colours key by key as 20 (reports 43 and 44), so a
/// backup that says 0 is of a light that was off, whatever its table holds.
/// Any other keyboard that gave such a number says so itself.
#[test]
fn a_backup_of_a_light_that_was_off_brings_no_painted_keys_back() {
    let v2 = (Sim::ak980_v2_pro_133(), Sim::v2_pro_model(), Sim::v2_pro_133_usb());
    let enter = |m: &Model| m.geometry.as_ref().is_some_and(|g| g.keys.iter().any(|k| k.led == ENTER));
    let (other, model, usb) = first_listed(|m| m.listed() && m.modes[0].more_effects.is_empty() && enter(m));
    other.state().per_key_reads = 20;
    for (sim, model, usb) in [v2, (other, model, usb)] {
        let id = &model.id;
        let mut k = on(&sim, model, usb);
        k.apply_per_key([(ENTER, [1, 2, 3])], 4).unwrap();
        assert_eq!(sim.state().effect_read()[0], 20, "{id}");
        assert!(k.current_effect().unwrap().effect.shows_per_key());
        // Switched off with its own keys.
        sim.state().effect[0] = 0;
        let backup = k.read_all().unwrap();
        assert_eq!((backup.effect.0[0], backup.effect_mode), (0, Some(0)), "{id}");
        // As 1.4.2 kept it: it couldn't tell, or took its own record's word.
        let older = AaSnapshot { effect_mode: None, ..backup.clone() };
        let noted = AaSnapshot { effect_mode: Some(128), ..backup.clone() };
        for backup in [&backup, &older, &noted] {
            k.apply_effect(&red_breath()).unwrap();
            let r = k.restore(backup, None).unwrap();
            assert!(!r.effect_mode_guessed && r.written.contains(&"effect"), "{id}: {r:?}");
            assert_eq!(sim.state().effect[0], 0, "{id}: off, not its painted keys");
        }
    }
    // Firmware 769 reports them as 0 too, and nobody saw what the V2 PRO's
    // 1.29 does: there the table decides, as before. So it does where 1.33
    // gave a 0 for them after all.
    let other_way = Sim::ak980_v2_pro_133();
    other_way.state().per_key_reads = 0;
    for (sim, model, usb) in [
        (Sim::ak980(), Sim::model(), Sim::usb()),
        (Sim::ak980_v2_pro(), Sim::v2_pro_model(), Sim::v2_pro_usb()),
        (other_way, Sim::v2_pro_model(), Sim::v2_pro_133_usb()),
    ] {
        let mut k = on(&sim, model, usb);
        k.apply_per_key([(ENTER, [1, 2, 3])], 4).unwrap();
        let now = k.read_all().unwrap();
        assert_eq!((now.effect.0[0], now.effect_mode), (0, Some(128)), "{}", model.id);
        for effect_mode in [None, Some(128)] {
            let backup = AaSnapshot { effect_mode, ..now.clone() };
            k.apply_effect(&red_breath()).unwrap();
            assert_eq!(k.restore(&backup, None).unwrap().effect_mode_guessed, effect_mode.is_none());
            assert_eq!(sim.state().effect[0], 128, "{}", model.id);
        }
    }
}

/// An HE80 whose maker's list nobody has: off reads as 25, which could be an
/// effect. Its owner says that the light is right, and from then on that
/// answer counts, and it alone. No write goes by it.
#[test]
fn what_its_owner_saw_counts_and_no_write_goes_by_it() {
    let mut model = Sim::listed_model("board-epomaker-he80-aa").clone();
    model.modes.iter_mut().for_each(|m| m.effects_known = false);
    let sim = Sim::he80();
    sim.state().lights.effects_known = false;
    let off = EffectSettings { mode: 0, ..red_breath() };
    let mut k = on(&sim, &model, Sim::he80_usb());
    k.apply_effect(&red_breath()).unwrap();
    assert!(k.odd_light().is_none() && k.light_is_right().is_err());

    // A save that was dropped, one that became another light of the family,
    // and a keyboard that was reset are no question.
    sim.state().faults.ignore_writes = Some(cmd::SET_EFFECT);
    assert!(k.apply_effect(&EffectSettings { brightness: 1, ..red_breath() }).is_err());
    assert!(k.odd_light().is_none(), "levels as before: dropped");
    sim.state().faults.ignore_writes = None;
    k.read_all().unwrap();
    sim.state().faults.effect_reads = Some(3);
    assert!(k.apply_effect(&red_breath()).is_err() && k.odd_light().is_none(), "another effect");
    sim.state().faults.effect_reads = None;
    k.read_all().unwrap();

    // Nor is off over painted keys that was dropped (it answers as before), or
    // a save that got no answer at all.
    k.apply_per_key([(ENTER, [1, 2, 3])], 4).unwrap();
    sim.state().faults.ignore_writes = Some(cmd::SET_EFFECT);
    assert!(k.apply_effect(&EffectSettings { brightness: 1, ..off }).is_err() && k.odd_light().is_none());
    sim.state().faults.ignore_writes = None;
    k.read_all().unwrap();
    sim.state().faults.garble_echo = true;
    assert!(k.apply_effect(&off).is_err() && k.odd_light().is_none(), "not acknowledged");
    sim.state().faults.garble_echo = false;
    k.read_all().unwrap();
    k.apply_effect(&red_breath()).unwrap();

    assert!(matches!(k.apply_effect(&off), Err(AaError::Readback { what: "effect" })));
    let told: Vec<String> = k.odd_light().unwrap().iter().map(ToString::to_string).collect();
    assert_eq!(told, ["Mode 0 reads as 25"]);
    // "No": an error as before, and the next save asks again.
    k.light_is_wrong();
    assert!(k.light_is_right().is_err() && k.light_answers().is_empty());
    assert!(k.apply_effect(&off).is_err());
    let n = writes(&sim);
    k.light_is_right().unwrap();
    assert_eq!(writes(&sim), n, "nothing is sent for an answer");
    assert_eq!(k.current_effect().unwrap().effect.mode, 0, "the light is off, as written");
    k.apply_effect(&off).unwrap();
    // 25 after another light is still an error.
    sim.state().faults.effect_reads = Some(25);
    assert!(k.apply_effect(&red_breath()).is_err());
    sim.state().faults.effect_reads = None;

    // Kept for the next connection. A backup that says 25 leaves the light
    // alone: what it meant there nobody saw.
    let kept = k.light_answers().to_vec();
    let mut k = on(&sim, &model, Sim::he80_usb());
    k.set_light_answers(kept);
    k.apply_effect(&off).unwrap();
    let backup = k.read_all().unwrap();
    assert_eq!(backup.effect.0[0], 25);
    k.apply_effect(&red_breath()).unwrap();
    let n = writes(&sim);
    let r = k.restore(&backup, Some(PINK)).unwrap();
    assert_eq!((r.effect_left, r.effect_unsure, writes(&sim)), (Some(25), true, n));
}

/// A level its owner found right ("brightness 5 reads as 3") says nothing
/// where the keyboard was at 3 already: a dropped save looks the same. It
/// counts where the answer moved, and where the same light went again. In a
/// backup nobody knows what that 3 was.
#[test]
fn a_level_its_owner_saw_counts_only_where_the_answer_moved() {
    let sim = Sim::ak980();
    sim.state().brightness_reads = Some((5, 3));
    let at = |brightness| EffectSettings { brightness, ..red_breath() };
    let mut k = on(&sim, Sim::model(), Sim::usb());
    k.apply_effect(&at(4)).unwrap();
    assert!(!k.by_owners_word());
    assert!(k.apply_effect(&at(5)).is_err() && k.odd_light().is_some());
    k.light_is_right().unwrap();
    assert!(k.by_owners_word(), "no proof that it reads back");
    k.apply_effect(&at(5)).unwrap();
    assert!(k.by_owners_word(), "nor is the same again");
    k.apply_effect(&at(4)).unwrap();
    assert!(!k.by_owners_word());
    k.apply_effect(&at(5)).unwrap();
    let backup = k.read_all().unwrap();
    assert_eq!(backup.effect.0[9], 3);

    // At 3 and dropped: no save. Its owner is asked, and sees it.
    k.apply_effect(&at(3)).unwrap();
    sim.state().faults.ignore_writes = Some(cmd::SET_EFFECT);
    assert!(matches!(k.apply_effect(&at(5)), Err(AaError::Readback { what: "effect" })));
    assert!(k.odd_light().is_some() && !k.by_owners_word());
    k.light_is_wrong();
    sim.state().faults.ignore_writes = None;
    k.read_all().unwrap();

    k.apply_effect(&at(4)).unwrap();
    let n = writes(&sim);
    let r = k.restore(&backup, Some(PINK)).unwrap();
    assert_eq!((r.effect_left, r.effect_unsure, writes(&sim)), (Some(red_breath().mode), true, n));
}

/// Keyboards that answered otherwise than firmware 769, as their owners'
/// reports or other projects measured them. A new one goes in here first.
fn quirky() -> Vec<(&'static str, Sim, &'static Model, UsbIdentity)> {
    let (mk87, model, usb) = Sim::mk87();
    let marks = Sim::ak980();
    marks.state().marks_tables = true;
    vec![
        ("AK980 PRO, 3.01", Sim::ak980(), Sim::model(), Sim::usb()),
        ("AK980 V2 PRO, 1.29", Sim::ak980_v2_pro(), Sim::v2_pro_model(), Sim::v2_pro_usb()),
        ("AK980 V2 PRO, 1.33", Sim::ak980_v2_pro_133(), Sim::v2_pro_model(), Sim::v2_pro_133_usb()),
        ("Epomaker HE80", Sim::he80(), Sim::listed_model("board-epomaker-he80-aa"), Sim::he80_usb()),
        ("AJAZZ MK87", mk87, model, usb),
        ("tables marked as on an NUT87", marks, Sim::model(), Sim::usb()),
    ]
}

/// A save, and the commands it may send.
type Save = (&'static str, fn(&mut AaKeyboard<SimPort>) -> Result<()>, &'static [u8]);

const SAVES: [Save; 8] = [
    ("off", |k| k.apply_effect(&EffectSettings { mode: 0, ..red_breath() }), &[cmd::SET_EFFECT]),
    ("an effect", |k| k.apply_effect(&red_breath()), &[cmd::SET_EFFECT]),
    (
        "a still light at its brightest",
        |k| k.apply_effect(&EffectSettings { mode: 1, brightness: 5, speed: 5, ..red_breath() }),
        &[cmd::SET_EFFECT],
    ),
    (
        "painted keys",
        |k| k.apply_per_key([(ENTER, [255, 255, 255]), (ESC, [1, 2, 3])], 4),
        &[cmd::SET_PER_KEY, cmd::SET_EFFECT],
    ),
    ("a key", |k| k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))]), &[cmd::SET_KEYMAP]),
    ("a key's default", |k| k.apply_keymap(Layer::Base, [(A, KeyAction::Default)]), &[cmd::SET_KEYMAP]),
    (
        "a macro",
        |k| k.write_macros(&[vec![MacroStep::new(StepKind::KeyDown, 4, 10), MacroStep::new(StepKind::KeyUp, 4, 10)]]),
        &[cmd::SET_MACROS],
    ),
    ("no macro", |k| k.write_macros(&[]), &[cmd::SET_MACROS]),
];

/// Each quirk, each save, the app started again, a backup and its restore:
/// what the keyboard took is no error, what it did not take is one, nothing
/// else is written, and no oddity of the light closes the keys.
#[test]
fn every_quirk_goes_with_every_save_a_restart_and_a_backup() {
    for (name, sim, model, usb) in quirky() {
        let a = AaLayout::from_model(model).unwrap().aa(A).unwrap();
        on(&sim, model, usb).apply_effect(&EffectSettings { mode: 3, brightness: 2, ..red_breath() }).unwrap();
        for (what, save, commands) in SAVES {
            let at = format!("{name}: {what}");
            let mut k = on(&sim, model, usb);
            sim.state().packets.clear();
            save(&mut k).unwrap_or_else(|e| panic!("{at}: {e}"));
            let sent: Vec<u8> = sim.state().packets.iter().map(|p| p[2]).collect();
            assert!(sent.iter().all(|c| !guard::WRITES.contains(c) || commands.contains(c)), "{at}: {sent:02X?}");

            // Started again, it reads the same, and all of it is open.
            let mut k = on(&sim, model, usb);
            let saved = k.snapshot().unwrap().clone();
            let light = sim.state().effect;
            let key = slot(&sim.state().keymap, a);
            // Another light and another key, and the backup back.
            k.apply_effect(&EffectSettings { mode: 5, brightness: 3, ..red_breath() }).unwrap();
            k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x1D))]).unwrap();
            let r = k.restore(&saved, Some(PINK)).unwrap_or_else(|e| panic!("{at}: {e}"));
            // Of the tables only what is no key stays (an NUT87's mark).
            assert!(r.effect_left.is_none() && r.kept.iter().all(|k| k.led.is_none()), "{at}: {r:?}");
            let now = sim.state().effect;
            let painted = |m: u8| effect::PER_KEY_MODES.contains(&m);
            // A 0 says "off or painted" on some: there the table decides.
            let same = now[0] == light[0] || painted(now[0]) && painted(light[0]);
            assert!(same || r.effect_mode_guessed, "{at}: {light:02X?} {now:02X?}");
            assert_eq!(slot(&sim.state().keymap, a), key, "{at}");
        }
        // A save the keyboard did not take is still told.
        for (what, save, commands) in &SAVES[..5] {
            let mut k = on(&sim, model, usb);
            k.apply_effect(&EffectSettings { mode: 3, brightness: 2, ..red_breath() }).unwrap();
            k.apply_keymap(Layer::Base, [(A, KeyAction::Default)]).unwrap();
            sim.state().faults.ignore_writes = commands.last().copied();
            assert!(save(&mut k).is_err(), "{name}: {what} was not taken");
            sim.state().faults.ignore_writes = None;
        }
    }
}

/// Off and painted keys both read as 0. Off over painted keys that the
/// keyboard dropped answers as before to the byte: that is no save.
#[test]
fn off_that_was_dropped_over_painted_keys_is_told() {
    let sim = Sim::ak980();
    let paint = |k: &mut AaKeyboard<SimPort>| k.apply_per_key([(ENTER, [1, 2, 3])], 5).unwrap();
    let off = EffectSettings { mode: 0, brightness: 2, ..red_breath() };
    // By this driver, and by another program before it was connected.
    for restarted in [false, true] {
        let mut k = on(&sim, Sim::model(), Sim::usb());
        k.apply_effect(&red_breath()).unwrap();
        paint(&mut k);
        if restarted {
            k = on(&sim, Sim::model(), Sim::usb());
        }
        sim.state().faults.ignore_writes = Some(cmd::SET_EFFECT);
        assert!(matches!(k.apply_effect(&off), Err(AaError::Readback { what: "effect" })), "{restarted}");
        assert_eq!(sim.state().effect[0], 128, "still lit");
        sim.state().faults.ignore_writes = None;
        k.read_all().unwrap();
        k.apply_effect(&off).unwrap();
        // Off over off says nothing wrong.
        k.apply_effect(&EffectSettings { brightness: 3, ..off }).unwrap();
        k.apply_effect(&EffectSettings { brightness: 3, ..off }).unwrap();
    }
}

/// What an Off goes over is read right before it: keys painted in another
/// program since the last read, and the save dropped, is no save.
#[test]
fn what_goes_off_is_read_first() {
    let sim = Sim::ak980();
    let mut k = on(&sim, Sim::model(), Sim::usb());
    k.apply_effect(&red_breath()).unwrap();
    sim.state().set_effect_by_another_tool([128, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0, 0, 5, 3, 0, 0, 0, 0xAA, 0x55]);
    sim.state().faults.ignore_writes = Some(cmd::SET_EFFECT);
    let off = EffectSettings { mode: 0, brightness: 2, ..red_breath() };
    assert!(matches!(k.apply_effect(&off), Err(AaError::Readback { what: "effect" })));
    assert_eq!(sim.state().effect[0], 128, "still lit");
}

/// Keys painted in another program after this one had saved off read as 0
/// too, with other levels: nobody here knows that light, so a backup of it
/// says so, and goes back as the design its table holds.
#[test]
fn keys_painted_elsewhere_after_off_are_not_taken_for_it() {
    let sim = Sim::ak980();
    let mut k = on(&sim, Sim::model(), Sim::usb());
    k.apply_effect(&EffectSettings { mode: 0, ..red_breath() }).unwrap();
    assert_eq!(k.read_all().unwrap().effect_mode, Some(0), "known while it is ours");
    let mut painted = perkey::blank();
    perkey::set(&mut painted, ENTER_AA, [1, 2, 3]);
    {
        let mut s = sim.state();
        s.per_key = painted.to_vec();
        s.set_effect_by_another_tool([128, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0, 0, 5, 3, 0, 0, 0, 0xAA, 0x55]);
    }
    let backup = k.read_all().unwrap();
    assert_eq!((backup.effect.0[0], backup.effect_mode), (0, None), "off or painted: nobody knows");
    k.apply_effect(&red_breath()).unwrap();
    assert!(k.restore(&backup, None).unwrap().effect_mode_guessed);
    assert_eq!(sim.state().effect[0], 128, "the design is back");
}

/// A light at level 0, which another program left, reads as 255 on an MK87:
/// a backup of it goes back as the lowest level, not the highest.
#[test]
fn a_level_of_0_read_as_255_goes_back_as_the_lowest() {
    let (sim, model, usb) = Sim::mk87();
    sim.state().effect[9] = 0;
    let mut k = on(&sim, model, usb);
    let backup = k.snapshot().unwrap().clone();
    assert_eq!(backup.effect.0[9], 255);
    k.apply_effect(&red_breath()).unwrap();
    k.restore(&backup, Some(PINK)).unwrap();
    let now = sim.state().effect;
    assert_eq!((now[0], now[9]), (FACTORY_EFFECT[0], 1));
}

/// A macro that isn't where macros are closes the macros alone, and none is
/// written over.
#[test]
fn a_macro_out_of_place_closes_the_macros_alone() {
    let sim = Sim::ak980();
    sim.state().macros[..4].copy_from_slice(&0x0000_F000u32.to_le_bytes());
    let mut k = keyboard(&sim);
    let backup = k.read_all().unwrap();
    assert!(k.is_sane(), "{:?}", k.sanity_reasons());
    assert!(k.lacks(Section::Macros) && !k.lacks(Section::FnLayer));
    assert!(matches!(k.write_macros(&[]), Err(AaError::Unsupported(_))));
    k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))]).unwrap();
    k.apply_effect(&red_breath()).unwrap();
    let r = k.restore(&backup, Some(PINK)).unwrap();
    assert_eq!(r.lacking, [Section::Macros]);
    assert!(sim.state().sent(cmd::SET_MACROS).is_empty());
}

/// A keymap is saved when every key reads back as sent. A slot that is no key
/// may say what it likes, only not erased: that is a write that stopped.
#[test]
fn a_keymap_counts_by_its_keys() {
    let (key, other) = ([2u8, 0, 5, 0], [2u8, 0, 6, 0]);
    let fresh = vec![0u8; keymap::LEN];
    let mut table = fresh.clone();
    keymap::set_entry(&mut table, 7, key);
    let matches = |change: &dyn Fn(&mut Vec<u8>)| {
        let mut back = table.clone();
        change(&mut back);
        keymap_matches(&fresh, &table, &back, &fresh, |s| s < 100)
    };
    assert!(matches(&|_| {}));
    assert!(!matches(&|b| keymap::set_entry(b, 8, other)) && matches(&|b| keymap::set_entry(b, 127, other)));
    assert!(!matches(&|b| keymap::set_entry(b, 7, other)) && !matches(&|b| keymap::set_entry(b, 7, [0; 4])));
    for slot in [7, 8, 127] {
        assert!(!matches(&|b| keymap::set_entry(b, slot, keymap::ERASED)), "{slot}");
    }
}

/// A colour may come back a step or two off, and no more.
#[test]
fn a_painted_key_may_be_two_steps_off() {
    let mut table = perkey::blank();
    perkey::set(&mut table, 7, [255, 10, 0]);
    let matches = |slot: u8, rgb: Rgb| {
        let mut back = table;
        perkey::set(&mut back, slot, rgb);
        colors_match(&table, &back, |s| s < 100)
    };
    assert!(matches(7, [253, 12, 2]) && matches(100, [9, 9, 9]));
    assert!(!matches(7, [252, 10, 0]) && !matches(8, [0, 3, 0]));
    assert!(!colors_match(&table, &table[..8], |_| true));
}

/// The log tells a strange answer from another, and nobody's keys.
#[test]
fn a_log_line_says_what_read_back_otherwise() {
    let off = [0, 1, 2, 3, 0xFF, 0, 0, 0, 0, 5, 3, 0, 0, 0, 0xAA, 0x55];
    let read = [25, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0, 1, 5, 3, 0, 0, 0, 0, 0];
    assert_eq!(
        difference("effect", &off, &read),
        "wrote 00 01 02 03 FF 00 00 00 00 05 03 00 00 00 AA 55 / \
         read 19 FF FF FF 00 00 00 00 01 05 03 00 00 00 00 00"
    );
    let zeros = vec![0u8; keymap::LEN];
    let mut keys = zeros.clone();
    keymap::set_entry(&mut keys, 7, [2, 0, 0x29, 0]);
    assert_eq!(difference("keymap", &keys, &zeros), "1 slots differ (wrote / read): 7: page 02 / zeros");
    let (dark, mut lit) = (perkey::blank(), perkey::blank());
    for slot in 0..20 {
        perkey::set(&mut lit, slot, [255, 1, 2]);
    }
    let said = difference("per-key table", &lit, &dark);
    assert!(said.starts_with("20 slots differ (wrote / read): 0: 00 FF 01 02 / 00 00 00 00, 1: "), "{said}");
    assert!(said.contains(", 7: ") && !said.contains(", 8: "), "eight at most: {said}");
    let said = difference("macros", &[1, 2, 0x29, 4], &[1, 2, 0, 0]);
    assert_eq!(said, "4 bytes written, 4 read, 2 differ, the first at Some(2)");
}

/// 254 is on four keyboards' lists and not in ours: a backup that holds it
/// leaves the light as it is, and says so.
#[test]
fn a_number_nobody_vouches_for_is_not_written_back() {
    let sim = Sim::he80();
    let mut k = on(&sim, Sim::listed_model("board-epomaker-he80-aa"), Sim::he80_usb());
    sim.state().faults.effect_reads = Some(254);
    let backup = k.read_all().unwrap();
    assert!(k.is_sane(), "{:?}", k.sanity_reasons());
    sim.state().faults.effect_reads = None;
    k.apply_effect(&red_breath()).unwrap();
    let n = writes(&sim);
    let r = k.restore(&backup, None).unwrap();
    assert_eq!((r.effect_left, writes(&sim)), (Some(254), n));
}

/// Where its maker lists 25, it is an effect, and nothing says off but 0.
#[test]
fn a_number_a_maker_lists_is_an_effect_and_not_off() {
    let (sim, model, usb) = first_listed(|m| m.listed() && m.modes[0].more_effects == [23, 24, 25]);
    let mut k = on(&sim, model, usb);
    k.apply_effect(&red_breath()).unwrap();
    sim.state().faults.effect_reads = Some(25);
    assert!(k.apply_effect(&EffectSettings { mode: 0, ..red_breath() }).is_err());
    k.read_all().unwrap();
    let now = k.current_effect().unwrap();
    assert_eq!((now.effect.mode, now.mode_known, k.off_number()), (25, true, None));

    // For every keyboard of the family: none is left out, and what its maker
    // lists is its own.
    let (mut off_25, mut own_25) = (0, 0);
    for m in kb_devices::catalogue().unwrap() {
        let Ok(layout) = AaLayout::from_model(m) else { continue };
        for q in m.modes.iter().filter(|q| q.kind == ConnectionKind::Usb && m.protocol_of(q) == Protocol::AjazzAa) {
            assert!(q.effects_known, "{} {:04X}", m.id, q.pid);
            let lights = layout.lights(q.vid, q.pid);
            for n in 0..=255 {
                let off = !effect::is_valid_mode(n) && n < 254 && !q.more_effects.contains(&n);
                assert_eq!(lights.is_off(n), off, "{} {n}", m.id);
                assert!(!off || !lights.has(n) && !lights.offers(n), "{} {n}", m.id);
            }
            *if lights.is_off(25) { &mut off_25 } else { &mut own_25 } += 1;
        }
    }
    assert!(off_25 > 700 && own_25 > 150, "{off_25} {own_25}");
}

#[test]
fn a_number_only_the_keyboard_gives_does_not_close_it_and_goes_back_as_off() {
    let sim = Sim::he80();
    {
        let mut s = sim.state();
        s.extra_effects = true;
        s.effect[0] = 24;
        s.palette_color = [1, 2, 3];
        s.effect[8] = 0;
    }
    let mut k = he80(&sim);
    let backup = k.read_all().unwrap();
    assert!(k.is_sane(), "{:?}", k.sanity_reasons());
    assert_eq!(backup.effect().unwrap().mode, 24);
    k.apply_effect(&red_breath()).unwrap();
    let r = k.restore(&backup, None).unwrap();
    assert!(r.written.contains(&"effect"), "{:?}", r.written);
    // As its maker's driver has it: what isn't on its list is no light.
    assert_eq!(sim.state().effect[0], 0);
    // The app doesn't ask for it either.
    let n = writes(&sim);
    assert!(matches!(k.apply_effect(&EffectSettings { mode: 24, ..red_breath() }), Err(AaError::Unsupported(_))));
    assert_eq!(writes(&sim), n);
}

#[test]
fn a_maker_s_extra_effects_go_to_the_keyboards_it_lists_them_for() {
    // An AJAZZ SK98 has its own eight; three others the 23 to 25 of most.
    let other = |p: fn(&Model) -> bool| {
        let all = kb_devices::catalogue().unwrap();
        all.iter().find(|m| p(m) && m.modes[0].more_effects == [23, 24, 25]).unwrap()
    };
    let plain = other(|m| !m.magnetic && m.modes[0].level_max.is_none());
    let six = other(|m| m.modes[0].level_max == Some(6));
    for (id, mine, not_mine) in
        [("board-ajazz-sk98-aa", 26..=33, 23), (plain.id.as_str(), 23..=25, 26), (six.id.as_str(), 23..=25, 33)]
    {
        let mode = &Sim::listed_model(id).modes[0];
        let usb = UsbIdentity { vid: mode.vid, pid: mode.pid, release: 0x0100 };
        let sim = Sim::listed(id, usb);
        let mut k = listed(&sim, id, usb);
        k.read_all().unwrap();
        assert!(k.is_sane(), "{id}: {:?}", k.sanity_reasons());
        let top = mode.level_max.unwrap_or(5);
        for m in mine {
            let e = EffectSettings { mode: m, brightness: 5, speed: 4, direction: 1, ..red_breath() };
            k.apply_effect(&e).unwrap();
            let held = sim.state().effect;
            assert_eq!((held[0], held[9], held[10], held[11]), (m, top, 4, 1), "{id}");
            // Saved here, it is in the next backup and comes back.
            let backup = k.snapshot().unwrap().clone();
            k.apply_effect(&EffectSettings { mode: 2, ..e }).unwrap();
            k.restore(&backup, None).unwrap();
            assert_eq!(sim.state().effect, held, "{id}");
        }
        let n = writes(&sim);
        for m in [not_mine, 22, 34, 254] {
            assert!(k.apply_effect(&EffectSettings { mode: m, ..red_breath() }).is_err(), "{id} {m}");
        }
        assert_eq!(writes(&sim), n, "{id}: nothing sent");
    }
}

// ------------------------------------------------------------------ options

const SLOW: OptionsPick = OptionsPick { sleep: Some(1), response: Some(5) };

/// Plan and write, as the app does; what the keyboard held, if anything
/// was to write.
fn set(k: &mut AaKeyboard<SimPort>, pick: OptionsPick) -> Result<Option<Options>> {
    let Some(change) = k.plan_options(pick)? else { return Ok(None) };
    let mut went = false;
    k.write_options(&change, || went = true)?;
    assert!(went);
    Ok(Some(Options::decode(&change.old)?))
}

/// A driver on `sim`, one of the makers' list or the V2 PRO.
fn on(sim: &Sim, model: &kb_devices::Model, usb: UsbIdentity) -> AaKeyboard<SimPort> {
    let mut k = AaKeyboard::new(sim.command(), AaLayout::from_model(model).unwrap(), usb);
    k.set_settle(Duration::ZERO);
    k.read_all().unwrap();
    assert!(k.is_sane(), "{:?}", k.sanity_reasons());
    k
}

#[test]
fn of_the_options_only_two_bytes_are_written_and_read_back() {
    let sim = Sim::ak980();
    // The report rate, as the V2 PRO's owner has it.
    sim.state().options[5] = 6;
    let mut k = ready(&sim);
    assert_eq!(k.read_options().unwrap(), Options { sleep: 5, response: 2 });
    let before = sim.state().options;
    let packets = sim.state().packets.len();
    assert_eq!(set(&mut k, SLOW).unwrap(), Some(Options { sleep: 5, response: 2 }), "what it held");
    let mut want = before;
    want[3..5].copy_from_slice(&[1, 5]);
    {
        let s = sim.state();
        let commands: Vec<u8> = s.packets[packets..].iter().map(|p| p[2]).collect();
        assert_eq!(commands, [0x11, 0x11, 0x21, 0x11], "planned; read right before, one write, read back");
        let sent = &s.packets[packets + 2];
        assert_eq!(sent[1..9], [0xAA, 0x21, 56, 0, 0, 0, 1, 0]);
        assert_eq!(sent[9..], want);
        assert_eq!(s.options, want);
    }
    assert_eq!(k.snapshot().unwrap().options.0, want);
    // Nothing to change: nothing written.
    assert_eq!(set(&mut k, SLOW).unwrap(), None);
    assert_eq!(sim.state().sent(0x21).len(), 1);
    // Back as it was, to the byte.
    set(&mut k, OptionsPick { sleep: Some(5), response: Some(2) }).unwrap();
    assert_eq!(sim.state().options, before);
}

#[test]
fn a_block_nobody_knows_is_never_written() {
    let block = |set: &[(usize, u8)]| {
        let mut b = [0u8; 56];
        b[3..5].copy_from_slice(&[5, 2]);
        set.iter().for_each(|&(at, v)| b[at] = v);
        b
    };
    let blocks = [
        [0xFF; 56],
        [0; 56],
        block(&[(1, 1)]),
        block(&[(8, 0x1E), (9, 0x1E)]),
        block(&[(17, 1)]),
        block(&[(55, 1)]),
        block(&[(3, 31)]),
        block(&[(4, 0)]),
        block(&[(5, 7)]),
    ];
    for b in blocks {
        let sim = Sim::ak980();
        let mut k = ready(&sim);
        // Changed in another program since the full read.
        sim.state().options = b;
        assert!(matches!(set(&mut k, SLOW), Err(AaError::Blocked(_))), "{b:02X?}");
        assert!(matches!(k.read_options(), Err(AaError::Blocked(_))), "{b:02X?}");
        assert_eq!(writes(&sim), 0, "{b:02X?}");
        assert_eq!(sim.state().options, b);
    }
    // Nor values the maker's driver does not offer.
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    for o in
        [(31, 2), (5, 0), (5, 6)].map(|(sleep, response)| OptionsPick { sleep: Some(sleep), response: Some(response) })
    {
        assert!(matches!(set(&mut k, o), Err(AaError::Blocked(_))), "{o:?}");
    }
    assert_eq!(writes(&sim), 0);
}

#[test]
fn options_are_left_alone_where_they_are_not_offered() {
    // Magnetic switches; an id AJAZZ's web driver offers no settings on.
    let he80 = Sim::he80();
    let v2_pro = Sim::ak980_v2_pro();
    for (sim, model, usb) in [
        (&he80, Sim::listed_model("board-epomaker-he80-aa"), Sim::he80_usb()),
        (&v2_pro, Sim::v2_pro_model(), Sim::v2_pro_usb()),
    ] {
        let mut k = on(sim, model, usb);
        let packets = sim.state().packets.len();
        assert!(matches!(set(&mut k, SLOW), Err(AaError::Unsupported(_))), "{}", model.id);
        assert!(matches!(k.read_options(), Err(AaError::Unsupported(_))), "{}", model.id);
        assert_eq!(sim.state().packets.len(), packets, "{}: nothing asked", model.id);
    }
    // Nor before a full read.
    let sim = Sim::ak980();
    assert!(matches!(set(&mut keyboard(&sim), SLOW), Err(AaError::NotSane(_))));
    assert!(sim.state().packets.is_empty());
}

#[test]
fn options_the_keyboard_did_not_keep_are_an_error() {
    // Echoed and not done.
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    let before = sim.state().options;
    sim.state().faults.ignore_writes = Some(cmd::SET_OPTIONS);
    let r = set(&mut k, SLOW);
    assert!(matches!(r, Err(AaError::Readback { what: "keyboard settings" })), "{r:?}");
    assert_eq!(sim.state().options, before);
    assert_eq!(sim.state().sent(0x21).len(), 1, "not tried again by itself");
    // Read otherwise than it is: refused before anything goes.
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    sim.state().faults.corrupt = Some(cmd::OPTIONS);
    assert!(set(&mut k, SLOW).is_err());
    assert_eq!(writes(&sim), 0);
    // Echoed otherwise than sent.
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    sim.state().faults.garble_echo = true;
    assert!(set(&mut k, SLOW).is_err());
    assert!(!k.is_sane(), "an unfinished write closes the gate");
}

#[test]
fn options_wait_a_little_after_a_keymap_write() {
    let change = |k: &mut AaKeyboard<SimPort>| k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))]).unwrap();
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    sim.state().faults.options_after_keys = Some(Duration::from_millis(80));
    k.set_settle(Duration::from_millis(100));
    change(&mut k);
    set(&mut k, SLOW).unwrap();
    assert_eq!(sim.state().options[3..5], [1, 5]);
    // One that comes too soon all the same does not go unnoticed.
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    sim.state().faults.options_after_keys = Some(Duration::from_secs(60));
    change(&mut k);
    assert!(matches!(set(&mut k, SLOW), Err(AaError::Readback { .. })));
}

#[test]
fn options_changed_while_the_keyboard_settles_are_not_undone() {
    // AJAZZ's page writes its own choice while the driver waits: what was
    // planned before is not written, and a write planned then keeps it.
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    let change = k.plan_options(OptionsPick { sleep: Some(1), response: None }).unwrap().unwrap();
    k.set_settle(Duration::from_millis(900));
    let other = sim.clone();
    let page = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(20));
        other.state().options[4] = 4;
    });
    let r = k.write_options(&change, || panic!("nothing goes"));
    assert!(matches!(r, Err(AaError::Unsupported(_))));
    page.join().unwrap();
    assert_eq!(writes(&sim), 0);
    assert!(k.is_sane());
    set(&mut k, OptionsPick { sleep: Some(1), response: None }).unwrap();
    assert_eq!(sim.state().options[3..5], [1, 4]);
}

#[test]
fn a_reset_during_an_options_write_is_an_error_and_nothing_goes_again() {
    // Seen with the echo, or instead of it.
    for lost in [false, true] {
        let sim = Sim::ak980();
        let mut k = ready(&sim);
        let change = k.plan_options(SLOW).unwrap().unwrap();
        let write = sim.state().packets.len() + 2;
        sim.state().faults.reset_before = Some(write);
        sim.state().faults.drop_reply = lost.then_some(write);
        assert!(matches!(k.write_options(&change, || ()), Err(AaError::NotSane(_))), "{lost}");
        assert_eq!(sim.state().sent(0x21).len(), 1, "{lost}");
        assert!(!k.is_sane());
    }
}

#[test]
fn options_are_the_aa_modes_own() {
    // The AK980 PRO's "04 xx" mode has settings, on an id its "AA" firmware
    // was listed on too, where AJAZZ's web driver offers none.
    let l = layout();
    assert!(l.options(0x0C45, 0x8039) && !l.options(0x0C45, 0x8009));
}

/// The cable out in the middle: an error that asks for a new channel, and a
/// block that is never taken for a whole one.
#[test]
fn an_options_write_cut_off_leaves_nothing_to_build_on() {
    for through in [0, 3, 28, 55] {
        let sim = Sim::ak980();
        let mut k = ready(&sim);
        sim.state().faults.cut_options = Some(through);
        let e = set(&mut k, SLOW).unwrap_err();
        assert!(e.needs_reopen(), "{through}: {e:?}");
        sim.state().gone = false;
        let mut k = ready(&sim);
        assert!(matches!(set(&mut k, SLOW), Err(AaError::Blocked(_))), "{through}");
        assert!(k.read_options().is_err(), "{through}");
        assert_eq!(sim.state().sent(0x21).len(), 1, "{through}");
    }
    // Cut off before its answer: it is through, and nothing goes back.
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    sim.state().faults.cut_options = Some(56);
    assert!(set(&mut k, SLOW).unwrap_err().needs_reopen());
    sim.state().gone = false;
    assert_eq!(ready(&sim).read_options().unwrap(), Options { sleep: 1, response: 5 });
}

#[test]
fn what_a_cut_off_options_write_replaced_goes_back() {
    for through in [0, 3, 28, 52, 55, 56] {
        let sim = Sim::ak980();
        let before = sim.state().options;
        let mut k = ready(&sim);
        let change = k.plan_options(SLOW).unwrap().unwrap();
        // Before anything went there is nothing to put back.
        assert!(matches!(k.put_options_back(&change), Err(AaError::Blocked(_))), "{through}");
        sim.state().faults.cut_options = Some(through);
        k.write_options(&change, || ()).unwrap_err();
        sim.state().gone = false;
        let mut k = ready(&sim);
        if through > 52 {
            // Through, or nothing erased left to tell by.
            assert!(matches!(k.put_options_back(&change), Err(AaError::Blocked(_))), "{through}");
            assert_eq!(sim.state().sent(0x21).len(), 1);
            continue;
        }
        // The cable out once more, in the middle of that.
        sim.state().faults.cut_options = Some(8);
        assert!(k.put_options_back(&change).unwrap_err().needs_reopen(), "{through}");
        sim.state().gone = false;
        let mut k = ready(&sim);
        k.put_options_back(&change).unwrap();
        assert_eq!(sim.state().options, before, "{through}: to the byte");
        assert!(k.is_sane());
        assert!(k.put_options_back(&change).is_err(), "once");
        set(&mut k, SLOW).unwrap();
    }
}

// ------------------------------------------ what magnetic switches are set to

/// A key, a macro, and both back: the saves nqble read `17` around on a real
/// Epomaker HE80 (1.16, discussion 437), and found it the same each time.
fn saves_as_measured(k: &mut AaKeyboard<SimPort>) {
    k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))]).unwrap();
    k.write_macros(&[vec![MacroStep::new(StepKind::KeyDown, 4, 10), MacroStep::new(StepKind::KeyUp, 4, 10)]]).unwrap();
    k.write_macros(&[]).unwrap();
    k.apply_keymap(Layer::Base, [(A, KeyAction::Default)]).unwrap();
}

/// How often `17` went out.
fn magnetic_asked(sim: &Sim) -> usize {
    sim.state().sent(cmd::MAGNETIC).len()
}

/// The packets of one look at the table.
const TABLE: usize = 19;

#[test]
fn magnetic_settings_are_kept_in_the_backup_and_never_written() {
    let sim = Sim::he80();
    let mut k = he80(&sim);
    let backup = k.read_all().unwrap();
    // Insert as its owner read it, and a slot that is no key.
    let entry = |s: usize| backup.magnetic.0[s * magnetic::ENTRY..(s + 1) * magnetic::ENTRY].to_vec();
    assert_eq!(backup.magnetic.0.len(), magnetic::LEN);
    assert_eq!((entry(103), entry(127)), (vec![0, 0, 0x0A, 0, 0x0A, 0, 0x0A, 0], vec![0, 0, 0x78, 0, 0, 0, 0, 0]));
    assert_eq!(backup.magnetic.0.chunks(8).filter(|e| e[2] == 0x0A).count(), 82, "its keys");
    assert_eq!(magnetic_asked(&sim), TABLE, "1,024 bytes, once");
    // The same through the file.
    let text = serde_json::to_string(&backup).unwrap();
    assert_eq!(serde_json::from_str::<AaSnapshot>(&text).unwrap(), backup);

    // Around the first save of each table, and never again on this channel.
    for _ in 0..3 {
        saves_as_measured(&mut k);
        assert_eq!(magnetic_asked(&sim), TABLE + 2 * 2 * TABLE);
    }
    let same = MagneticWatch { state: MagneticState::Given, compared: vec!["base layer", "macros"], changed: vec![] };
    assert_eq!(k.magnetic_watch(), &same);

    // Set otherwise in the maker's own page since: a restore leaves that.
    sim.state().magnetic.as_mut().unwrap()[103 * magnetic::ENTRY + 2] = 0x78;
    let other = sim.state().magnetic.clone().unwrap();
    k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))]).unwrap();
    k.restore(&backup, Some(PINK)).unwrap();
    assert_eq!(sim.state().magnetic.as_ref().unwrap(), &other);
    assert_eq!(k.read_all().unwrap().magnetic.0, other);
    // On the next connection, before its first save: no change by that.
    let mut k = he80(&sim);
    k.read_all().unwrap();
    sim.state().magnetic.as_mut().unwrap()[2] = 0x14;
    saves_as_measured(&mut k);
    assert_eq!(k.magnetic_watch(), &same);
    assert!(sim.state().packets.iter().all(|p| ![0x27, 0x28].contains(&p[2])));
}

#[test]
fn a_keyboard_without_magnetic_switches_is_not_asked_and_its_backup_says_nothing() {
    // The simulator panics when it is asked.
    let sim = Sim::ak980();
    let mut k = ready(&sim);
    saves_as_measured(&mut k);
    assert_eq!(k.magnetic_watch(), &MagneticWatch::default());
    let snap = k.snapshot().unwrap();
    assert!(snap.magnetic.is_empty());
    // A file as 1.4.2 wrote it, without the field.
    let text = serde_json::to_string(snap).unwrap();
    assert!(!text.contains("magnetic"));
    assert_eq!(&serde_json::from_str::<AaSnapshot>(&text).unwrap(), snap);
}

#[test]
fn magnetic_settings_not_given_close_nothing_and_cost_one_try() {
    use MagneticState::{Blank, Silent};
    type Keyboard = fn(&mut SimState);
    // Silent, broken off part-way (a table of 126 entries, say), too slow for
    // the whole table though not for a packet, sent back as it was asked for
    // (firmware 769 does that with what it doesn't know), and erased.
    let keyboards: [(&str, Keyboard, usize, MagneticState); 5] = [
        ("silent", |s| s.faults.unanswered.push((cmd::MAGNETIC, 0)), 1, Silent),
        ("short", |s| s.faults.unanswered.push((cmd::MAGNETIC, 1008)), TABLE, Silent),
        ("slow", |s| s.faults.slow = Some((cmd::MAGNETIC, Duration::from_millis(120))), 9, Silent),
        ("an echo", |s| s.magnetic.as_mut().unwrap().fill(0), TABLE, Blank),
        ("erased", |s| s.magnetic.as_mut().unwrap().fill(0xFF), TABLE, Blank),
    ];
    for (name, set, asked, state) in keyboards {
        let sim = Sim::he80();
        set(&mut sim.state());
        let mut k = he80(&sim);
        let since = Instant::now();
        let snap = k.read_all().unwrap();
        assert!(since.elapsed() < Duration::from_secs(3), "{name}: {:?}", since.elapsed());
        assert!(k.is_sane(), "{name}: {:?}", k.sanity_reasons());
        assert!(snap.magnetic.is_empty(), "{name}");
        saves_as_measured(&mut k);
        k.restore(&snap, Some(PINK)).unwrap();
        k.read_all().unwrap();
        assert!(k.is_sane(), "{name}: {:?}", k.sanity_reasons());
        let n = magnetic_asked(&sim);
        assert!(n == asked || name == "slow" && (1..=asked).contains(&n), "{name}: asked {n} times");
        assert_eq!(k.magnetic_watch(), &MagneticWatch { state, ..Default::default() }, "{name}");
        // On the next connection it gets another try.
        {
            let mut s = sim.state();
            s.faults = Faults { unanswered: vec![(cmd::DEFAULT_FN, 0)], ..Faults::default() };
            s.magnetic = Sim::he80().state().magnetic.clone();
        }
        assert_eq!(he80(&sim).read_all().unwrap().magnetic.0.len(), magnetic::LEN, "{name}");
    }
}

#[test]
fn magnetic_settings_that_change_with_a_save_are_told_and_the_save_stands() {
    type Save = fn(&mut AaKeyboard<SimPort>) -> Result<()>;
    let saves: [(&str, u8, Save); 3] = [
        ("base layer", cmd::SET_KEYMAP, |k| k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))])),
        ("Fn layer", cmd::SET_FN_KEYMAP, |k| k.apply_keymap(Layer::Fn, [(A, KeyAction::key(0x05))])),
        ("macros", cmd::SET_MACROS, |k| k.write_macros(&[])),
    ];
    for (what, c, save) in saves {
        for (slip, slots) in [(Some(49), vec![49]), (None, (0..128).collect::<Vec<u8>>())] {
            let sim = Sim::he80();
            sim.state().faults = Faults { magnetic_slip: Some((c, slip)), ..Faults::default() };
            let mut k = he80(&sim);
            k.read_all().unwrap();
            save(&mut k).unwrap();
            let told =
                MagneticWatch { state: MagneticState::Given, compared: vec![what], changed: vec![(what, slots)] };
            assert_eq!(k.magnetic_watch(), &told);
            assert!(k.is_sane(), "{:?}", k.sanity_reasons());
        }
    }
}

#[test]
fn a_dead_channel_or_a_reset_among_the_magnetic_settings_is_what_it_is_anywhere() {
    let clean = Sim::he80();
    let mut k = he80(&clean);
    k.read_all().unwrap();
    let read = clean.state().packets.len();
    k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))]).unwrap();
    let saved = clean.state().packets.len();
    let he80_with = |faults: fn(usize, &mut Faults), at| {
        let sim = Sim::he80();
        faults(at, &mut sim.state().faults);
        (he80(&sim), sim)
    };
    // In the second look after a save: that save went through.
    let (mut k, sim) = he80_with(|at, f| f.fail_write = Some(at), saved);
    k.read_all().unwrap();
    k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))]).unwrap();
    assert_eq!(slot(&sim.state().keymap, 49), [2, 0, 5, 0]);
    assert!(k.magnetic_watch().compared.is_empty());
    // In the one before it: nothing was written yet, and nothing is.
    let (mut k, sim) = he80_with(|at, f| f.fail_write = Some(at), read + 11);
    k.read_all().unwrap();
    assert!(k.apply_keymap(Layer::Base, [(A, KeyAction::key(0x05))]).unwrap_err().needs_reopen());
    assert_eq!((writes(&sim), magnetic_asked(&sim)), (0, TABLE));
    // A reset closes the gate until everything is read again.
    let (mut k, _sim) = he80_with(|at, f| f.reset_before = Some(at), read - 1);
    k.read_all().unwrap();
    assert!(!k.is_sane() && k.reset_while_reading());
    assert_eq!(k.read_all().unwrap().magnetic.0.len(), magnetic::LEN);
    assert!(k.is_sane(), "{:?}", k.sanity_reasons());
}

#[test]
fn a_keyboard_that_stops_at_its_magnetic_settings_opens_without_them() {
    let clean = Sim::he80();
    he80(&clean).read_all().unwrap();
    let read = clean.state().packets.len();
    // The cable's end goes at the first packet of the table, at its last, or
    // right after it; or nothing is answered any more, from the first or
    // right after the whole table.
    for (goes, at) in [(true, TABLE), (true, 1), (true, 0), (false, TABLE), (false, 0)] {
        let sim = Sim::he80();
        match goes {
            true => sim.state().faults.fail_write = Some(read - at),
            false => sim.state().faults.mute_from = Some(read - at),
        }
        let mut k = he80(&sim);
        assert_eq!(k.read_all().unwrap_err().needs_reopen(), goes, "{goes} {at}");
        assert_eq!(k.magnetic_watch().state, MagneticState::LeftOut, "{goes} {at}");
        // Plugged in again, by a driver that was told.
        sim.state().faults = Faults { unanswered: vec![(cmd::DEFAULT_FN, 0)], ..Faults::default() };
        let asked = magnetic_asked(&sim);
        let mut k = he80(&sim);
        k.leave_magnetic_out();
        assert!(k.read_all().unwrap().magnetic.is_empty());
        assert!(k.is_sane(), "{:?}", k.sanity_reasons());
        saves_as_measured(&mut k);
        assert_eq!(magnetic_asked(&sim), asked, "{goes} {at}: not asked again");
    }
    // One that is silent from before that is another matter.
    let sim = Sim::he80();
    sim.state().faults.mute_from = Some(3);
    let mut k = he80(&sim);
    k.read_all().unwrap_err();
    assert_eq!(k.magnetic_watch().state, MagneticState::NotAsked);
}
