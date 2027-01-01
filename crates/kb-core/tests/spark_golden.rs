//! The SparkLink packets against lists somebody else made: taken from the
//! maker's page and programs without looking at this project's encoders
//! (`golden/sparklink-*.json`). All 64 bytes are compared.
//!
//! Where the lists and this code differ, on purpose: **`03 03`, one key's
//! code, is in their reads.** The maker's program asks it; another project
//! saw a keyboard fall off USB after a run of them. It is never sent here:
//! `03 01` tells the same a row at a time.

use kb_core::spark::{Known, Read};
use kb_protocol::spark::guard::{guard, guard_write, Blocked, Told};
use kb_protocol::spark::info::{DeviceInfo, Features, Version};
use kb_protocol::spark::keymap::Code;
use kb_protocol::spark::light::{Base, Effect, Lamp, Palette, Swatch, LAMPS_PER_PART};
use kb_protocol::spark::macros::{MacroHead, MacroStep, STEPS_PER_PART};
use kb_protocol::spark::{frame, global, System, Write, CELLS};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashSet;

const READS: &str = include_str!("golden/sparklink-reads.json");
const EFFECTS: &str = include_str!("golden/sparklink-effects.json");
const COLOURS: &str = include_str!("golden/sparklink-colours-live.json");
const KEYS: &str = include_str!("golden/sparklink-keys-macros.json");
const TARGETS: &str = include_str!("golden/sparklink-key-targets.json");

fn list(file: &str, name: &str) -> Vec<Value> {
    let v: Value = serde_json::from_str(file).unwrap();
    assert_eq!(v["frame"]["length"], 64);
    let list = v[name].as_array().unwrap().clone();
    assert!(!list.is_empty());
    list
}

fn bytes(hex: &Value) -> Vec<u8> {
    let s = hex.as_str().unwrap();
    let b: Vec<u8> = (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect();
    assert_eq!(b.len(), 64);
    b
}

fn number(v: &Value) -> u8 {
    u8::try_from(v.as_u64().unwrap()).unwrap()
}

/// What Windows is given: the report ID in front.
fn on_windows(packet: &[u8]) -> Vec<u8> {
    [&[0][..], packet].concat()
}

/// A keyboard that has said what it is, on this protocol.
fn keyboard(protocol: [u8; 4]) -> Known {
    let mut info = frame::wire(&[1, 2, 1])[1..].to_vec();
    frame::blank_serial(&mut info);
    let mut known = Known::keyboard(Version(protocol), &DeviceInfo::parse(&info).unwrap()).unwrap();
    // What the SU66 Max answered.
    for (read, answer) in [
        (Read::ProfileCount, &[2, 3, 0, 4][..]),
        (Read::Areas, &[2, 8, 0, 2, 0, 20, 6, 15, 1, 5, 1, 38]),
        (Read::MacroSpace, &[2, 14, 0, 16, 0xC0, 3]),
    ] {
        known.hears(read, &frame::wire(answer)[1..]).unwrap();
    }
    known
}

fn passes(packet: &[u8]) -> Result<Read, Blocked> {
    guard(keyboard([1, 3, 0, 0]), &on_windows(packet))
}

/// Whether the guard for changes lets it go to a keyboard with 20 effects
/// for its keys and 5 for its strip.
fn may_go(packet: &[u8], told: &[Told]) -> bool {
    guard_write(keyboard([1, 3, 0, 0]), &on_windows(packet), told).is_ok()
}

/// The question a listed read is, by its name there.
fn question(id: &str) -> Option<Read> {
    let part = |p: &str| id.split_once(p).and_then(|(_, n)| n.get(..1)).and_then(|n| n.parse::<u8>().ok()).unwrap();
    Some(match id {
        "protocol" => Read::Protocol,
        "info" => Read::Info,
        "feature" => Read::Features,
        "profiles" => Read::ProfileCount,
        "profile-now" => Read::Profile,
        "system-now" => Read::System,
        "light-areas" => Read::Areas,
        "two-lamps" => Read::DoubleLamps,
        "space-lamps" => Read::SpaceLamps,
        "light-sleep" => Read::LightSleep,
        "macro-space" => Read::MacroSpace,
        "light-effect" => Read::Effect { area: 0 },
        "light-palette" => Read::Palette { area: 0 },
        "light-correction" => Read::Correction { area: 0 },
        "special-key-1-0" => Read::Advanced { row: 1, col: 0 },
        "macro-0-mode" => Read::MacroHead { slot: 0 },
        "macro-15-mode" => Read::MacroHead { slot: 15 },
        "macro-0-part0" => Read::MacroSteps { slot: 0, part: 0 },
        "macro-15-part2" => Read::MacroSteps { slot: 15, part: 2 },
        _ if id.starts_with("key-places-") => Read::Places { row: part("row") },
        _ if id.starts_with("factory-keys-") => {
            Read::FactoryKeys { system: System::from_byte(part("os")).unwrap(), layer: part("layer"), row: part("row") }
        }
        _ if id.starts_with("keys-layer") => Read::Keys { layer: part("layer"), row: part("-row") },
        _ if id.starts_with("colours-part") => Read::Lamps { area: 0, part: part("part") },
        _ => return None,
    })
}

#[test]
fn every_listed_read_is_one_of_our_questions_except_one() {
    let mut left_out = Vec::new();
    for read in list(READS, "reads") {
        let (id, packet) = (read["id"].as_str().unwrap(), bytes(&read["hex"]));
        match question(id) {
            Some(q) => {
                assert_eq!(q.wire()[..], on_windows(&packet), "{id}");
                assert_eq!(passes(&packet), Ok(q), "{id}");
            }
            None => {
                assert!(matches!(passes(&packet), Err(Blocked::Never { group: 3, command: 3, .. })), "{id}");
                left_out.push(id.to_string());
            }
        }
    }
    assert_eq!(left_out, ["key-0-3-1"]);
}

#[test]
fn what_must_not_pass_does_not() {
    let all = [list(READS, "must_not_pass"), list(EFFECTS, "must_not_pass"), list(KEYS, "keys_must_not_pass")].concat();
    for bad in all {
        let packet = bytes(&bad["hex"]);
        assert!(passes(&packet).is_err() && !may_go(&packet, &[]), "{}", bad["why"]);
    }
}

/// The answers of a real keyboard of the platform (an SU66 Max).
#[test]
fn a_real_keyboards_answers_make_sense() {
    let mut seen = 0;
    for read in list(READS, "reads") {
        let Some(answer) = read.get("su66_answer").map(bytes) else { continue };
        let q = question(read["id"].as_str().unwrap()).unwrap();
        assert!(frame::echoes(&q.bytes(), &answer), "{q:?}");
        assert!(!frame::refuses(&q.bytes(), &answer), "{q:?}");
        seen += 1;
        match q {
            Read::Protocol => assert_eq!(Version::parse(&answer), Ok(Version([1, 3, 0, 0]))),
            Read::Features => {
                let f = Features::parse(&answer).unwrap();
                assert!(f.magnetic() && f.lights() && !f.knob() && !f.screen() && !f.wireless());
            }
            Read::ProfileCount => assert_eq!(global::profile_count(&answer), Ok(4)),
            Read::Profile => assert_eq!(global::profile(&answer), Ok(0)),
            Read::System => assert_eq!(global::system(&answer), Ok(System::Windows)),
            Read::Areas => {
                let areas = global::areas(&answer).unwrap();
                let told: Vec<_> = areas.iter().map(|a| (a.index, a.effects, a.rows, a.cols)).collect();
                assert_eq!(told, [(0, 20, 6, 15), (1, 5, 1, 38)]);
            }
            Read::DoubleLamps => assert_eq!(global::double_lamps(&answer), Ok(true)),
            Read::SpaceLamps => assert_eq!(global::space_lamps(&answer), Ok(3)),
            Read::LightSleep => assert_eq!(global::light_sleep(&answer), Ok(5)),
            Read::MacroSpace => assert_eq!(global::MacroSpace::parse(&answer), Ok(global::MacroSpace::UNASKED)),
            Read::MacroHead { .. } => assert_eq!(MacroHead::parse(&answer), Ok(MacroHead::default())),
            _ => {}
        }
    }
    assert_eq!(seen, 13);
}

fn base(v: &Value) -> Base {
    Base {
        on: number(&v["open"]),
        effect: number(&v["mode"]),
        brightness: number(&v["brightness"]),
        speed: number(&v["speed"]),
        direction: number(&v["direction"]),
        colour: number(&v["colour"]),
    }
}

/// No write passes as a question.
fn closed(packet: &[u8]) {
    assert!(matches!(passes(packet), Err(Blocked::NotListed { .. })), "{:02X?}", &packet[..8]);
}

#[test]
fn effects_are_the_makers_packets() {
    for e in list(EFFECTS, "effects") {
        let packet = bytes(&e["hex"]);
        closed(&packet);
        let (area, base) = (number(&e["in"]["area"]), base(&e["in"]));
        let effect = Effect::chosen(base).unwrap();
        let wire = Write::Effect { area, effect }.wire().unwrap();
        // One lamp to a key, and as many effects as it said.
        let has = base.on < 2 && base.effect < [20, 5][usize::from(area)];
        assert_eq!(may_go(&packet, &[]), has, "{}", e["what"]);
        assert_eq!(wire[..], on_windows(&packet), "{}", e["what"]);
    }
    // What the page can't send can't be chosen here.
    for bad in list(EFFECTS, "must_not_pass") {
        let as_read = Effect::as_read(&bytes(&bad["hex"])).unwrap();
        assert!(Effect::chosen(as_read.base()).is_err(), "{}", bad["why"]);
    }
}

#[test]
fn every_effect_of_the_grid_is_the_makers() {
    let v: Value = serde_json::from_str(EFFECTS).unwrap();
    let (mut sum, mut count) = (Sha256::new(), 0);
    for effect in 0..=20 {
        for brightness in [0, 50, 100] {
            for speed in [0, 50, 100] {
                for direction in [0, 1] {
                    for colour in 0..=7 {
                        let base = Base { on: 1, effect, brightness, speed, direction, colour };
                        let effect = Effect::chosen(base).unwrap();
                        sum.update(&Write::Effect { area: 0, effect }.wire().unwrap()[1..]);
                        count += 1;
                    }
                }
            }
        }
    }
    let hex: String = sum.finalize().iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!((count, hex.as_str()), (3024, v["grid"]["sha256"].as_str().unwrap()));
    assert_eq!(v["grid"]["count"], count);
}

#[test]
fn the_palette_is_the_makers_packet() {
    let mut page = 0;
    for p in list(EFFECTS, "palette") {
        let mut palette = Palette::default();
        for (swatch, c) in palette.0.iter_mut().zip(p["in"]["colours_rgbh"].as_array().unwrap()) {
            *swatch = Swatch { rgb: [number(&c[0]), number(&c[1]), number(&c[2])], h: number(&c[3]) };
        }
        let packet = bytes(&p["hex"]);
        closed(&packet);
        assert_eq!(Write::Palette { area: 0, palette }.wire().unwrap()[..], on_windows(&packet));
        // With a fourth byte only as the keyboard reported it.
        assert_eq!(may_go(&packet, &[]), palette.0.iter().all(|s| s.h == 0));
        assert!(may_go(&packet, &[Told::Palette(palette)]));
        // A changed colour goes out as the page sends it: without one.
        if p.get("what").is_some_and(|w| w == "as AJAZZ's page sends it") {
            let rgb = palette.0[7].rgb;
            let mut read = palette;
            read.0.iter_mut().for_each(|s| s.h = 200);
            read.0[7].rgb = [1, 2, 3];
            assert_eq!(read.with(7, rgb), Ok(palette));
            page += 1;
        }
    }
    assert_eq!(page, 1);
}

#[test]
fn painted_keys_are_the_makers_packets_and_live_ones_have_none() {
    for kept in list(COLOURS, "kept") {
        assert_eq!(kept["picture"], "own-colours");
        let cells: Vec<Lamp> = (0..9 * LAMPS_PER_PART)
            .map(|i| {
                if i >= CELLS {
                    return Lamp::default();
                }
                let mark = if i % 7 == 0 { Lamp::PAINTED } else { 0 };
                Lamp { rgb: [i as u8, 255 - i as u8, ((37 * i + 11) % 256) as u8], mark }
            })
            .collect();
        let packets = kept["packets"].as_array().unwrap();
        assert_eq!(packets.len(), 9);
        for (part, (lamps, packet)) in cells.chunks_exact(LAMPS_PER_PART).zip(packets).enumerate() {
            let packet = bytes(packet);
            closed(&packet);
            assert!(may_go(&packet, &[]), "part {part}");
            let write = Write::Lamps { area: 0, part: part as u8, lamps: lamps.try_into().unwrap() };
            assert_eq!(write.wire().unwrap()[..], on_windows(&packet), "part {part}");
        }
    }
    for live in list(COLOURS, "live") {
        for packet in live["packets"].as_array().unwrap() {
            assert!(matches!(passes(&bytes(packet)), Err(Blocked::Never { group: 5, command: 5, .. })));
        }
    }
}

#[test]
fn one_key_is_the_makers_packet() {
    for k in list(KEYS, "keys") {
        let i = &k["in"];
        let code = Code(u16::try_from(i["code"].as_u64().unwrap()).unwrap());
        let write = Write::Key { layer: number(&i["layer"]), row: number(&i["row"]), col: number(&i["column"]), code };
        let packet = bytes(&k["hex"]);
        closed(&packet);
        // On the base layer, and what the app places.
        assert_eq!(may_go(&packet, &[]), i["layer"] == 0 && code.placeable(), "{}", k["what"]);
        assert_eq!(write.wire().unwrap()[..], on_windows(&packet), "{}", k["what"]);
        // F13 is there for the shape of the packet; the page doesn't offer it.
        assert_eq!(code.placeable(), k["what"] != "F13", "{}", k["what"]);
    }
    // What a key must never become.
    for bad in list(KEYS, "keys_must_not_pass") {
        let b = bytes(&bad["hex"]);
        assert!(!Code(u16::from_le_bytes([b[5], b[6]])).placeable());
    }
}

/// A write of `code` to the key all the targets are for.
fn target(code: u16) -> Vec<u8> {
    Write::Key { layer: 0, row: 3, col: 1, code: Code(code) }.wire().unwrap().to_vec()
}

fn code(v: &Value) -> u16 {
    u16::from_str_radix(v.as_str().unwrap(), 16).unwrap()
}

/// All 200 codes the maker's page offers, one by one, and the 1,560
/// shortcuts: which the app can place, which it can't, which never pass.
#[test]
fn a_key_becomes_only_what_the_makers_page_offers() {
    let known = keyboard([1, 3, 0, 0]);
    let mut placed: HashSet<u16> = HashSet::new();
    let mut keys = Vec::new();
    let targets = list(TARGETS, "targets");
    assert_eq!(targets.len(), 200);
    for t in &targets {
        let (c, what) = (code(&t["code"]), &t["name"]);
        assert_eq!(target(c), on_windows(&bytes(&t["hex"])), "{what}");
        let (can, never) = match t["group"].as_str().unwrap() {
            "key" => {
                keys.push(c);
                (true, false)
            }
            "media" | "macro" => (true, false),
            // Nothing and "as below"; the layer keys are Fn.
            "special" => (c < 0xF000, c >= 0xF000),
            // The five buttons and the wheel. The app has no action for a
            // pointer that a key moves, nor for "let go of the button".
            "mouse" => (matches!(c, 0x4100 | 0x4200 | 0x4300 | 0x4400 | 0x4500 | 0x4A01 | 0x4B01), false),
            // The keyboard's own functions stay on the keys that have them:
            // the factory reset among them, which the page offers.
            "control" | "light" | "wireless" => (false, true),
            other => panic!("a group nobody looked at: {other}"),
        };
        assert_eq!(Code(c).placeable(), can, "{what}");
        assert_eq!(guard_write(known, &target(c), &[]).is_ok(), can, "{what}");
        assert_eq!(Code(c).is_own(), never, "{what}");
        assert_eq!(guard_write(known, &target(c), &[Told::Code(Code(c))]).is_ok(), !never, "{what}, back");
        if can {
            placed.insert(c);
        }
    }
    keys.sort_unstable();

    let v: Value = serde_json::from_str(TARGETS).unwrap();
    let (mut sum, mut count) = (Sha256::new(), 0);
    for mods in 1..=15u16 {
        for &key in &keys {
            let c = 0x1000 | mods << 8 | key;
            sum.update(&target(c)[1..]);
            count += 1;
            // A shortcut of modifier keys alone is none of the app's.
            assert_eq!(Code(c).placeable(), key < 0xE0, "{c:04X}");
            if key < 0xE0 {
                placed.insert(c);
            }
        }
    }
    let hex: String = sum.finalize().iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!((count, hex.as_str()), (1560, v["shortcuts"]["sha256"].as_str().unwrap()));

    // And the other way round: of all 65,536 codes nothing else.
    let can: HashSet<u16> = (0..=u16::MAX).filter(|&c| Code(c).placeable()).collect();
    assert_eq!(can, placed);
    // F13 to F24 stay closed until somebody has seen one.
    assert!((0x68..=0x73).all(|f| guard_write(known, &target(f), &[]).is_err()));
}

/// The factory reset, the calibration, "forget pairings" and Fn: nobody can
/// send them, not even for the way back.
#[test]
fn what_a_key_must_never_become() {
    let known = keyboard([1, 3, 0, 0]);
    for bad in list(TARGETS, "must_not_pass") {
        let packet = on_windows(&bytes(&bad["hex"]));
        assert!(guard_write(known, &packet, &[]).is_err(), "{}", bad["why"]);
    }
    for c in [0xF200, 0xF203, 0xF406, 0xF100, 0xF101, 0xF102, 0xF103] {
        for told in [&[][..], &[Told::Code(Code(c))]] {
            assert!(guard_write(known, &target(c), told).is_err(), "{c:04X}");
        }
    }
    // A layer key takes four packets in the page: none of them passes.
    let layer_key = &list(TARGETS, "special_rules")[0];
    for (i, packet) in layer_key["packets"].as_array().unwrap().iter().enumerate() {
        assert!(guard_write(known, &on_windows(&bytes(packet)), &[]).is_err(), "packet {i}");
    }
}

#[test]
fn macros_are_the_makers_packets() {
    for m in list(KEYS, "macros") {
        let i = &m["in"];
        let steps: Vec<MacroStep> = match i["steps"].as_array() {
            Some(steps) => steps
                .iter()
                .map(|s| MacroStep {
                    down: s[0] == "press",
                    delay_ms: u16::try_from(s[1].as_u64().unwrap()).unwrap(),
                    code: u16::try_from(s[2].as_u64().unwrap()).unwrap(),
                })
                .collect(),
            None => {
                let count: u16 = i["steps_rule"].as_str().unwrap().split(' ').next().unwrap().parse().unwrap();
                (0..count)
                    .map(|n| MacroStep { down: n % 2 == 0, delay_ms: 10 * n + 1, code: 4 + (n / 2) % 26 })
                    .collect()
            }
        };
        let slot = number(&i["macro"]);
        let head = MacroHead {
            valid: 1,
            steps: steps.len() as u16,
            repeat: u16::try_from(i["repeat"].as_u64().unwrap()).unwrap(),
            play: number(&i["mode"]),
        };
        let mut ours = vec![Write::MacroHead { slot, head }];
        ours.extend(steps.chunks(STEPS_PER_PART).enumerate().map(|(part, steps)| Write::MacroSteps {
            slot,
            part: part as u8,
            steps: steps.to_vec(),
        }));
        let theirs: Vec<Vec<u8>> = m["packets"].as_array().unwrap().iter().map(bytes).collect();
        assert_eq!(ours.len(), theirs.len(), "{}", m["note"]);
        assert_eq!(usize::from(head.parts().unwrap()) + 1, theirs.len());
        assert_eq!(head == MacroHead::EMPTY, steps.is_empty());
        for (write, packet) in ours.iter().zip(&theirs) {
            closed(packet);
            // The steps are keys; of the ways to play, three can be chosen,
            // and so can no macro at all.
            let can = !matches!(write, Write::MacroHead { .. }) || head.can_be_chosen() || head.is_empty();
            assert_eq!(may_go(packet, &[]), can, "{}", m["note"]);
            assert_eq!(write.wire().unwrap()[..], on_windows(packet), "{}", m["note"]);
        }
    }
}
