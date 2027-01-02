//! Catching keyboards (plan Konu 3): what the app knows about a keyboard it
//! can't drive or hasn't tried yet, for the three cards (A unknown, B new
//! firmware, C untested model), the "seen" signal of usage data, and why a
//! feature can't be used (Konu 11, the "reason" code).
//!
//! Everything here comes from what Windows reports about a keyboard (ids,
//! names, collections, report descriptors) and from the model files;
//! nothing is sent to a keyboard. The one exception, an "AA"-shaped
//! keyboard's identity, is read only when the user asks for it
//! (device.rs `read_identity`).

use crate::dto::{Connection, Feature, FeatureState, IdentityInfo, KeyboardInfo, ReadOnlyReason, TrialInfo};
use crate::trial::{self, Standing};
use kb_core::UnknownKeyboard;
use kb_devices::recognition::Recognition;
use kb_devices::{ModeSpec, Model};
use kb_features::{FeatureId, Reason, REGISTRY};
use kb_transport::hid::Bus;
use sha2::{Digest, Sha256};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn bus_name(bus: Bus) -> &'static str {
    match bus {
        Bus::Usb => "usb",
        Bus::Bluetooth => "bluetooth",
        Bus::Other => "other",
    }
}

/// The fingerprint of a keyboard no model file drives (Konu 3, yakalama
/// §6.4): SHA-256 of its ids, firmware, names, connection, collections and
/// its vendor collections' report descriptors. The same model on the same
/// firmware gives the same value on every computer; nothing in it belongs
/// to one person or one keyboard (no serial number, no device path).
/// `descriptors`: one per collection, in order (`None`: not readable).
pub fn fingerprint(k: &UnknownKeyboard, descriptors: &[Option<Vec<u8>>]) -> String {
    let mut text = format!(
        "v2|{:04X}|{:04X}|{:04X}|{}|{}|{}|",
        k.vid,
        k.pid,
        k.release,
        k.product.as_deref().unwrap_or("").trim(),
        k.manufacturer.as_deref().unwrap_or("").trim(),
        bus_name(k.bus),
    );
    // Windows lists the collections in an order of its own on each computer.
    let mut parts: Vec<String> = k
        .collections
        .iter()
        .enumerate()
        .map(|(i, &(page, usage, interface))| {
            let mut part = format!("{page:04X},{usage:04X},{interface}");
            if page >= 0xFF00 {
                if let Some(Some(d)) = descriptors.get(i) {
                    part.push(',');
                    part.push_str(&hex(&Sha256::digest(d)));
                }
            }
            part
        })
        .collect();
    parts.sort_unstable();
    text.push_str(&parts.join(";"));
    hex(&Sha256::digest(text.as_bytes()))
}

/// The fingerprint of a keyboard a model file drives: its model, firmware
/// and command family (the lock and the guide's results go by the first
/// two, trial.rs `key`).
pub fn known_fingerprint(model_id: &str, firmware: Option<u16>, family: &str) -> String {
    hex(&Sha256::digest(format!("v1|{}|{family}", trial::key(model_id, firmware)).as_bytes()))
}

/// Whether an unknown keyboard's command collection has the "AA" layout:
/// the only kind whose identity may be read, on the user's request.
pub fn aa_shaped(k: &UnknownKeyboard, descriptors: &[Option<Vec<u8>>]) -> bool {
    k.collections
        .iter()
        .zip(descriptors)
        .any(|(&(page, _, _), d)| page == 0xFF68 && d.as_deref().is_some_and(kb_core::shape::is_aa_command_shape))
}

/// The path of that collection.
pub fn aa_command_path<'k>(k: &'k UnknownKeyboard, descriptors: &[Option<Vec<u8>>]) -> Option<&'k str> {
    k.collections
        .iter()
        .zip(descriptors)
        .zip(&k.paths)
        .find(|((&(page, _, _), d), _)| page == 0xFF68 && d.as_deref().is_some_and(kb_core::shape::is_aa_command_shape))
        .map(|(_, p)| p.as_str())
}

/// "AJAZZ" or one of its keyboards' names in the product or maker string.
pub fn named_ajazz(k: &UnknownKeyboard) -> bool {
    [&k.product, &k.manufacturer].into_iter().flatten().any(|s| {
        let s = s.to_ascii_lowercase();
        kb_core::detect::AJAZZ_NAMES.iter().any(|n| s.contains(n))
    })
}

/// A name in a usage value: letters, digits, dots and dashes, spaces as `_`.
fn short_name(s: &str) -> String {
    s.trim()
        .chars()
        .filter_map(|c| match c {
            c if c.is_ascii_alphanumeric() || c == '.' || c == '-' => Some(c),
            ' ' | '_' => Some('_'),
            _ => None,
        })
        .collect()
}

/// The "seen" value of a keyboard (Konu 3.2), at most 80 characters:
/// `<kind>/<VID>:<PID>/<firmware>/<connection>/<fingerprint 10>/<y|n: in
/// AJAZZ's list>/<name>`. The name is cut to fit.
#[allow(clippy::too_many_arguments)]
pub fn seen_value(
    kind: &str,
    vid: u16,
    pid: u16,
    firmware: &str,
    connection: &str,
    fingerprint: &str,
    in_ajazz_list: bool,
    name: Option<&str>,
) -> String {
    let head = format!(
        "{kind}/{vid:04X}:{pid:04X}/{}/{connection}/{}/{}/",
        short_name(firmware),
        &fingerprint[..fingerprint.len().min(10)],
        if in_ajazz_list { "y" } else { "n" }
    );
    let room = 80usize.saturating_sub(head.len());
    let name: String = short_name(name.unwrap_or("-")).chars().take(room).collect();
    format!("{head}{}", if name.is_empty() { "-" } else { &name })
}

/// What the device information says, for the card and the report.
pub fn identity_info(i: &kb_core::aa::DeviceInfo, table: &Recognition) -> IdentityInfo {
    IdentityInfo {
        model_code: i.product,
        maker_code: i.manufacturer,
        vid: i.vid,
        pid: i.pid,
        firmware: kb_devices::firmware_text(i.version),
        screen: i.has_screen(),
        frame_limit: i.tft_max_frames,
        firmware_status: i.firmware_status,
        ajazz_name: table.code(i.product).map(str::to_string),
        maker: table.maker(i.manufacturer).map(str::to_string),
    }
}

/// The identity, for the support request.
pub fn identity_lines(i: &IdentityInfo) -> String {
    format!(
        "Identity (read with the user's go-ahead, command 10 only): model code {} ({}), maker code {} ({}), \
         ids {:04X}:{:04X}, firmware {}, screen {}, frame limit {}, firmware status {}\n",
        i.model_code,
        i.ajazz_name.as_deref().unwrap_or("not in AJAZZ's list"),
        i.maker_code,
        i.maker.as_deref().unwrap_or("not AJAZZ"),
        i.vid,
        i.pid,
        i.firmware,
        if i.screen { "yes" } else { "no" },
        i.frame_limit,
        i.firmware_status,
    )
}

// ---------------------------------------------------------- known keyboards

/// The trial of a keyboard on the cable: where it stands and which ways of
/// writing are open. `None` for a tried one (nothing to show), unless
/// something is still its owner's to try ([`trial::OWN`]).
pub fn trial_info(
    model: &Model,
    mode: &ModeSpec,
    firmware: Option<u16>,
    trials: &trial::Trials,
    trying: Option<kb_features::UnlockStep>,
    screen: [u8; 2],
) -> Option<TrialInfo> {
    let key = trial::key(&model.id, firmware);
    let kept = trials.keyboards.get(&key);
    let tried = trial::Tried { model, mode, firmware, kept, screen };
    let standing = tried.standing();
    if standing == Standing::Verified && !trial::OWN.iter().any(|&s| tried.by_guide(s)) {
        return None;
    }
    let shown = |step: &kb_features::UnlockStep| standing == Standing::Untested || trial::OWN.contains(step);
    Some(TrialInfo {
        standing,
        open: tried.open().into_iter().collect(),
        proven: tried.settled().into_iter().collect(),
        used: tried.used().into_iter().collect(),
        failed: kept.map(|k| k.failed.keys().copied().collect()).unwrap_or_default(),
        trying: trying.filter(shown),
        done: None,
        errored: None,
        settings: None,
        fingerprint: known_fingerprint(&model.id, firmware, model.protocol_of(mode).as_str()),
        key,
    })
}

/// Each feature's state on `info`'s keyboard: usable (`None`) or why not.
/// The first reason that holds, in this order: the keyboard can't do it,
/// not over this connection, paused by the signed notice list, the
/// keyboard reads only, locked until tried. One that reads only because it
/// left the full read unfinished didn't answer; any other has answered, and
/// the trouble is ours to look at: an error.
pub fn feature_states(info: &KeyboardInfo, paused: impl Fn(FeatureId) -> bool) -> Vec<FeatureState> {
    let offered = |f: Feature| info.features.contains(&f);
    let elsewhere = |f: Feature| info.modes.iter().any(|m| m.features.contains(&f));
    let read_only = info.aa_status.as_ref().and_then(|s| s.read_only.as_ref()).map(|why| match why {
        ReadOnlyReason::NotSane { read_failed: true, .. } => Reason::NoResponse,
        _ => Reason::Error,
    });
    let open = |step| info.trial.as_ref().is_none_or(|t| t.open.contains(&step) || t.trying == Some(step));
    let kind = match info.connection {
        Connection::Usb => kb_devices::ConnectionKind::Usb,
        Connection::Dongle => kb_devices::ConnectionKind::Dongle,
        Connection::Bluetooth => kb_devices::ConnectionKind::Bluetooth,
    };
    // Behind the 2.4 GHz receiver, a keyboard that doesn't answer takes
    // nothing (receiver.rs); nor does one on its cable that is stuck.
    let silent =
        info.stalled || info.connection == Connection::Dongle && info.link != Some(crate::dto::ReceiverLink::Answering);
    let state = |id: FeatureId| -> Option<Reason> {
        let spec = REGISTRY.iter().find(|s| s.id == id)?;
        if let Some(cap) = spec.needs {
            let f = Feature::from(cap);
            if !offered(f) {
                return Some(if elsewhere(f) { Reason::Connection } else { Reason::Unsupported });
            }
            // The capability is there, but the app offers this feature over
            // another connection only (the receiver's lighting is its
            // effects, never the live lights).
            if !spec.connections.contains(&kind) {
                return Some(Reason::Connection);
            }
        } else if info.connection != Connection::Usb && spec.writes_anything() {
            return Some(Reason::Connection);
        }
        // A backup puts the key tables back: never on a keyboard whose keys
        // are not written (trial.rs `offered`).
        if id == FeatureId::BackupRestore && !offered(Feature::Keymap) {
            return Some(Reason::Unsupported);
        }
        // Live lights and the mirror work key by key: without the key layout
        // (a keyboard known only by its command family) there is nothing to
        // draw on.
        let live = spec.writes.contains(&kb_features::Write::Live);
        if live && !info.facts.live_lights {
            return Some(Reason::Unsupported);
        }
        let by_key = id == FeatureId::Mirror || live;
        if by_key && info.connection == Connection::Usb && info.geometry.is_none() {
            return Some(Reason::Unsupported);
        }
        // The live cards are drawn for the AK980 PRO's screen.
        if id == FeatureId::ScreenLive && !info.screen.as_ref().is_some_and(card_size) {
            return Some(Reason::Unsupported);
        }
        if !spec.writes_anything() {
            return None;
        }
        if silent {
            return Some(Reason::NoResponse);
        }
        // A restore writes what the others write.
        let part = |s: &kb_features::FeatureSpec| s.guide_step.is_some_and(|g| crate::device::RESTORES.contains(&g));
        let parts = spec.guide_step == Some(kb_features::UnlockStep::Restore);
        if paused(id) || (parts && REGISTRY.iter().any(|s| part(s) && paused(s.id))) {
            return Some(Reason::Paused);
        }
        if read_only.is_some() {
            return read_only;
        }
        let locked = match spec.guide_step {
            Some(step) => !open(step),
            // Profiles and the like: usable while any part they write is.
            None => !spec.via.iter().filter_map(|v| REGISTRY.iter().find(|s| s.id == *v)?.guide_step).any(open),
        };
        locked.then_some(Reason::Untested)
    };
    REGISTRY.iter().map(|s| FeatureState { id: s.id, reason: state(s.id) }).collect()
}

/// Whether the live cards are drawn for a screen of this size.
pub fn card_size(screen: &crate::dto::ScreenInfo) -> bool {
    (screen.width, screen.height) == (240, 135)
}

/// Whether a live card can go to `info`'s keyboard as it stands: it has the
/// screen they are drawn for, and that way of writing is open.
pub fn takes_cards(info: &KeyboardInfo) -> bool {
    let shut = |s: &FeatureState| {
        s.id == FeatureId::ScreenLive && matches!(s.reason, Some(Reason::Unsupported | Reason::Untested))
    };
    info.features.contains(&Feature::Screen)
        && info.screen.as_ref().is_some_and(card_size)
        && !info.feature_states.iter().any(shut)
}

/// The keyboard part of a usage value: `<model>/<firmware>/<connection>`.
pub fn keyboard_label(info: &KeyboardInfo) -> String {
    let connection = match info.connection {
        Connection::Usb => "usb",
        Connection::Dongle => "dongle",
        Connection::Bluetooth => "bluetooth",
    };
    format!("{}/{}/{connection}", info.model_id, info.firmware.as_deref().map(short_name).unwrap_or_else(|| "-".into()))
}

/// The feature map of usage data for `info` (`feature-map`).
pub fn feature_map(info: &KeyboardInfo) -> Vec<(FeatureId, String)> {
    let label = keyboard_label(info);
    // A guide step open only while it is tried is not the keyboard's state:
    // the map is worked out again without it.
    let settled = match info.trial.as_ref().filter(|t| t.trying.is_some()) {
        Some(_) => {
            let mut without = info.clone();
            if let Some(t) = without.trial.as_mut() {
                t.trying = None;
            }
            let paused = |id| info.feature_states.iter().any(|s| s.id == id && s.reason == Some(Reason::Paused));
            feature_states(&without, paused)
        }
        None => info.feature_states.clone(),
    };
    settled.iter().map(|s| (s.id, format!("{label}:{}", s.reason.map_or("on", Reason::as_str)))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unknown() -> UnknownKeyboard {
        UnknownKeyboard {
            vid: 0x0C45,
            pid: 0x8047,
            bus: Bus::Usb,
            release: 0x0119,
            manufacturer: Some("SONiX".into()),
            product: Some("AJAZZ KEYBOARD".into()),
            collections: vec![(0x0001, 0x0006, -1), (0xFF68, 0x0061, -1), (0xFF67, 0x0061, -1)],
            paths: vec!["a".into(), "b".into(), "c".into()],
            receiver: false,
            speaks: None,
            family: false,
            waiting: None,
        }
    }

    const AA_FF68: &str =
        "06 68 FF 09 61 A1 01 09 62 15 00 26 FF 00 75 08 95 40 81 02 09 63 15 00 26 FF 00 75 08 95 40 91 02 C0";

    fn bytes(s: &str) -> Vec<u8> {
        s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
    }

    #[test]
    fn the_fingerprint_follows_the_model_and_firmware_not_the_unit() {
        let k = unknown();
        let d = vec![None, Some(bytes(AA_FF68)), None];
        let a = fingerprint(&k, &d);
        assert_eq!(a.len(), 64);
        // Another computer: other paths, same fingerprint.
        let other = UnknownKeyboard { paths: vec!["x".into(), "y".into(), "z".into()], ..unknown() };
        assert_eq!(fingerprint(&other, &d), a);
        // Listed in another order, as Windows does on another computer.
        let turned = UnknownKeyboard { collections: k.collections.iter().rev().copied().collect(), ..unknown() };
        assert_eq!(fingerprint(&turned, &d.iter().rev().cloned().collect::<Vec<_>>()), a);
        // Another firmware: another fingerprint.
        assert_ne!(fingerprint(&UnknownKeyboard { release: 0x0120, ..unknown() }, &d), a);
        // The vendor collection's layout counts.
        assert_ne!(fingerprint(&k, &[None, None, None]), a);
    }

    #[test]
    fn only_an_aa_shaped_command_collection_may_be_asked() {
        let k = unknown();
        assert!(aa_shaped(&k, &[None, Some(bytes(AA_FF68)), None]));
        assert_eq!(aa_command_path(&k, &[None, Some(bytes(AA_FF68)), None]), Some("b"));
        assert!(!aa_shaped(&k, &[None, None, None]), "unread: not asked");
        assert!(!aa_shaped(&k, &[Some(bytes(AA_FF68)), None, None]), "the keyboard collection is never one");
    }

    #[test]
    fn a_seen_value_fits_the_workers_rule() {
        let v = seen_value("unknown", 0x0C45, 0x8047, "1.19", "usb", &"ab".repeat(32), true, Some("AJAZZ KEYBOARD"));
        assert_eq!(v, "unknown/0C45:8047/1.19/usb/ababababab/y/AJAZZ_KEYBOARD");
        let long = seen_value(
            "new-firmware",
            0x0C45,
            0x8009,
            "1.07",
            "usb",
            "0123456789abcdef",
            false,
            Some(&"Ä very long name ".repeat(9)),
        );
        assert!(long.len() <= 80, "{long}");
        assert!(crate::usage::tally::short_value(&long).is_some(), "{long}");
        assert!(seen_value("unknown", 1, 2, "-", "usb", "f", false, Some("€€")).ends_with("/n/-"));
    }

    #[test]
    fn names_tell_ajazz_keyboards() {
        assert!(named_ajazz(&unknown()));
        let ak650 = UnknownKeyboard {
            vid: 0x05AC,
            pid: 0x024F,
            product: Some("AK650".into()),
            manufacturer: None,
            ..unknown()
        };
        assert!(named_ajazz(&ak650));
        let other = UnknownKeyboard {
            product: Some("2.4G Wireless Receiver".into()),
            manufacturer: Some("SONiX".into()),
            ..unknown()
        };
        assert!(!named_ajazz(&other));
    }
}
