//! Every keyboard of the makers' list (kb-devices `boards.json`) is still
//! the one `boards.lock` says: found on the cable by its ids, name and
//! channels, under the same record id, with the same keys and features.
//!
//! A keyboard's id is what its owner's records, profiles and opened
//! test-guide steps are kept under. One that changes loses them; one that
//! moves to another keyboard puts one keyboard's settings on the other.

use kb_core::{classify_chosen, mode_capabilities, DetectedKeyboard};
use kb_devices::choices::Pick;
use kb_devices::{catalogue, Capability, ConnectionKind, ModeSpec, Model, Protocol};
use kb_transport::hid::{Bus, HidInterface};
use std::collections::BTreeMap;

const LOCK: &str = include_str!("../../kb-devices/boards.lock");

// The channels of the two families (`kb_core::shape`).
const FF13: &str = "06 13 ff 09 01 a1 01 09 02 15 00 26 ff 00 75 08 95 40 81 02 09 03 15 00 26 ff 00 75 08 95 40 \
                    91 02 0a 00 ff 15 00 26 ff 00 75 08 95 40 b1 02 c0";
const FF68: &str = "06 68 ff 09 61 a1 01 09 62 15 00 26 ff 00 75 08 95 40 81 02 09 63 15 00 26 ff 00 75 08 96 00 \
                    10 91 02 c0";
const AA_FF68: &str = "06 68 ff 09 61 a1 01 09 62 15 00 26 ff 00 75 08 95 40 81 02 09 63 15 00 26 ff 00 75 08 95 \
                       40 91 02 c0";
const AA_FF67: &str = "06 67 ff 09 61 a1 01 09 64 15 00 26 ff 00 75 08 95 40 81 02 09 63 15 00 26 ff 00 75 08 96 \
                       08 10 91 02 09 62 15 00 26 ff 00 75 08 95 40 b1 02 c0";

fn hex(s: &str) -> Vec<u8> {
    s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
}

/// `m` on the cable, as it is known by its ids, its name and its channels.
fn plugged_in(m: &'static Model, mode: &'static ModeSpec) -> DetectedKeyboard {
    let aa = m.protocol_of(mode) == Protocol::AjazzAa;
    // A model file may name a part of the product string only.
    let product = mode.product_is.first().or(mode.product_contains.as_ref()).cloned();
    let channels = if aa { [(0xFF68, 0x0061), (0xFF67, 0x0061)] } else { [(0xFF13, 0x0001), (0xFF68, 0x0061)] };
    let interfaces: Vec<HidInterface> = [(0x0001, 0x0006)]
        .into_iter()
        .chain(channels)
        .map(|(usage_page, usage)| HidInterface {
            vid: mode.vid,
            pid: mode.pid,
            release: 0x0100,
            usage_page,
            usage,
            interface_number: -1,
            bus: Bus::Usb,
            manufacturer: None,
            product: product.clone().filter(|p| !p.is_empty()),
            product_stored: false,
            serial: None,
            path: format!("{usage_page:04x}"),
        })
        .collect();
    let picked = Pick { model: m, vid: mode.vid, pid: mode.pid };
    let picked = if m.by_choice { vec![picked] } else { Vec::new() };
    let found = classify_chosen(&interfaces, &[], &picked, false, |i| {
        Some(hex(match (i.usage_page, aa) {
            (0xFF13, false) => FF13,
            (0xFF68, false) => FF68,
            (0xFF68, true) => AA_FF68,
            (0xFF67, true) => AA_FF67,
            _ => return None,
        }))
    });
    assert_eq!(found.keyboards.len(), 1, "{}: found as {:?}", m.id, found.unknown);
    found.keyboards.into_iter().next().unwrap()
}

/// FNV-1a over each key's usage, indices and place, as tools/board-lock.mjs.
fn checksum(m: &Model) -> String {
    let twentieths = |v: f32| (v * 20.0).round() as u16;
    let mut h: u32 = 0x811c_9dc5;
    for k in &m.geometry.as_ref().expect("a drawing").keys {
        let numbers = [u16::from(k.hid), u16::from(k.led), u16::from(k.aa.expect("an \"AA\" index"))];
        let place = [k.x, k.y, k.w, k.h].map(twentieths);
        for b in numbers.into_iter().chain(place).flat_map(u16::to_le_bytes) {
            h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
        }
    }
    format!("{h:08x}")
}

fn line(m: &'static Model, mode: &'static ModeSpec) -> String {
    let k = plugged_in(m, mode);
    let mut has: Vec<String> = Vec::new();
    for c in &k.mode.capabilities {
        has.push(match (c, &k.model.screen) {
            (Capability::Lighting, _) => "lighting".into(),
            (Capability::PerKeyRgb, _) => "per-key-rgb".into(),
            (Capability::Keymap, _) => "keymap".into(),
            (Capability::Macros, _) => "macros".into(),
            (Capability::Clock, _) => "clock".into(),
            (Capability::Screen, Some(s)) => {
                format!("screen {}x{}x{}", s.width, s.height, s.max_frames.unwrap_or_default())
            }
            (Capability::Options, _) => match k.mode.settings.expect("what they are").sleep {
                Some([a, b, c]) => format!("settings {a}/{b}/{c}"),
                None => "settings".into(),
            },
            other => panic!("{}: {other:?} is not in the file's words", m.id),
        });
    }
    has.extend(k.mode.one_color.then(|| "one-color".to_string()));
    has.extend(k.mode.level_max.map(|l| format!("level-max-{l}")));
    for (word, ids) in [("no-effects", &k.mode.no_effects), ("more-effects", &k.mode.more_effects)] {
        let ids: Vec<String> = ids.iter().map(u8::to_string).collect();
        has.extend((!ids.is_empty()).then(|| format!("{word}-{}", ids.join(","))));
    }
    let flags = [(k.model.has_knob, "knob"), (k.model.magnetic, "magnetic"), (k.model.by_choice, "choice")];
    has.extend(flags.iter().filter(|(on, _)| *on).map(|(_, name)| (*name).to_string()));
    let family = if k.protocol() == Protocol::AjazzAa { "aa" } else { "ff13" };
    let keys = format!("{}/{}", k.model.key_count, checksum(k.model));
    let name = serde_json::to_string(&k.mode.product_is[0]).unwrap();
    [k.record_id(), family.into(), format!("{:04X}:{:04X}", k.mode.vid, k.mode.pid), keys, has.join(" "), name]
        .join("\t")
}

/// What a line is about: the keyboard as it says who it is, and for those
/// only their owner can tell, which one.
fn who(line: &str) -> String {
    let part: Vec<&str> = line.split('\t').collect();
    let id = if part[4].ends_with("choice") { part[0] } else { "" };
    let name = part[5].to_lowercase();
    [part[1], part[2], name.as_str(), id].join("\t")
}

#[test]
fn every_listed_keyboard_keeps_its_name_its_records_and_its_features() {
    let locked: Vec<&str> = LOCK.lines().filter(|l| !l.is_empty() && !l.starts_with('#')).collect();
    let listed = catalogue().unwrap().iter().filter(|m| m.listed() || m.by_choice);
    let now: BTreeMap<String, String> =
        listed.flat_map(|m| m.modes.iter().map(move |mode| line(m, mode))).map(|l| (who(&l), l)).collect();
    let mut said = Vec::new();
    for was in &locked {
        match now.get(&who(was)) {
            Some(l) if l == was => {}
            Some(l) => said.push(format!("changed\n  - {was}\n  + {l}")),
            None => said.push(format!("gone\n  - {was}")),
        }
    }
    let known: Vec<String> = locked.iter().map(|l| who(l)).collect();
    said.extend(now.iter().filter(|(k, _)| !known.contains(k)).map(|(_, l)| format!("new\n  + {l}")));
    assert!(
        said.is_empty(),
        "{} keyboards differ from boards.lock. New ones: run node tools/board-lock.mjs. An id that changed, moved or \
         went loses its owner's settings: put it back. A feature or key changed on purpose: node tools/board-lock.mjs \
         --accept ID, and say why in the pull request.\n{}",
        said.len(),
        said.iter().take(40).cloned().collect::<Vec<_>>().join("\n")
    );
    assert!(locked.len() >= 1190, "{}", locked.len());
}

/// The keyboards with a file of their own, by their record ids.
#[test]
fn the_model_files_keep_their_record_ids() {
    let mut records: Vec<String> = kb_devices::described()
        .iter()
        .flat_map(|m| m.modes.iter().map(move |q| (m, m.protocol_of(q))))
        .map(|(m, p)| match p {
            Protocol::SonixFf13 => m.id.clone(),
            Protocol::AjazzAa => format!("{}.aa", m.id),
            Protocol::ShinetekFf02 => format!("{}.st", m.id),
            Protocol::ShinetekFf01 => format!("{}.st1", m.id),
            Protocol::SparkLink => format!("{}.spark", m.id),
        })
        .collect();
    records.sort();
    records.dedup();
    assert_eq!(
        records,
        [
            "ajazz-ak108-v2.st",
            "ajazz-ak820-max.st",
            "ajazz-ak820-pro",
            "ajazz-ak820-v2.spark",
            "ajazz-ak820.st1",
            "ajazz-ak980-max.spark",
            "ajazz-ak980-pro",
            "ajazz-ak980-pro.aa",
            "ajazz-ak980-v2-pro.aa",
            "aula-ea75-max",
            "aula-f108-pro",
            "aula-f75-max",
        ]
    );
}

/// What follows from a keyboard's command family alone, on the cable, for
/// every keyboard there is: the end of its record id, and of the features its
/// model has, whether its own settings and its battery are driven.
#[test]
fn every_keyboard_answers_as_its_family_does() {
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for m in catalogue().unwrap() {
        for mode in m.modes_of(ConnectionKind::Usb) {
            let family = m.protocol_of(mode).as_str();
            let (suffix, settings, battery) = match family {
                "sonix-ff13" => ("", true, false),
                "ajazz-aa" => (".aa", true, true),
                "shinetek-ff02" => (".st", false, true),
                "shinetek-ff01" => (".st1", false, false),
                "sparklink" => (".spark", false, false),
                other => panic!("say here what a keyboard of the {other} family answers"),
            };
            let driven = |c: &Capability| match c {
                Capability::Options => settings,
                Capability::Battery => battery,
                _ => true,
            };
            let driven: Vec<_> = mode.capabilities.iter().copied().filter(driven).collect();
            assert_eq!(mode_capabilities(m, mode), driven, "{}", m.id);
            let k = plugged_in(m, mode);
            assert_eq!((k.record_id(), k.protocol().as_str()), (format!("{}{suffix}", m.id), family));
            *seen.entry(family).or_default() += 1;
        }
    }
    assert_eq!((seen.remove("shinetek-ff02"), seen.remove("shinetek-ff01")), (Some(2), Some(1)));
    assert_eq!(seen.remove("sparklink"), Some(2));
    assert!(seen.len() == 2 && seen.values().all(|&n| n > 50), "{seen:?}");
}
