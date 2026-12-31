//! Keyboards without a model file that speak a command family we know.
//!
//! Many brands sell boards of the "04 xx" family under their own names, with
//! the command channel of the AK980 PRO byte for byte. What does not depend
//! on where the keys are works without a model file: the built-in lighting
//! effects, and the clock of a board with a screen. Such a keyboard gets a
//! model of its own, made from what it says about itself, so that its
//! records and unlocks never mix with another keyboard's. Nobody has tried
//! it: every way of writing starts locked (`Model::tested`).
//!
//! Key colours, assignments, macros and pictures need the key layout or the
//! screen's size, and stay with model files.

use crate::{Capability, ConnectionKind, ModeSpec, Model, Protocol};
use std::sync::{Mutex, PoisonError};

/// How the ids of these models start.
pub const ID_PREFIX: &str = "family-";

/// Most models made in one run of the app. They live until it ends, and
/// nobody plugs in this many kinds of keyboard; past it, a new one is left
/// with the unknown keyboards.
const MAX_MODELS: usize = 32;
/// Longest part of an id that comes from the name.
const MAX_SLUG: usize = 40;

/// Boards that use the family's command channel for other commands: on
/// `0C45:7044` sit keyboards of another maker's platform, with its own
/// meaning for `04` (21 of them in that platform's driver, read 2026-12-27).
/// Nothing of ours is ever sent to them.
const OTHER_COMMANDS: &[(u16, u16)] = &[(0x0C45, 0x7044)];

/// What a board on the cable says about itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Board<'a> {
    pub protocol: Protocol,
    pub vid: u16,
    pub pid: u16,
    /// Its product string. A board without a name gets no model: it may be
    /// in its bootloader.
    pub product: &'a str,
    /// It has the family's screen channel, so a screen with a clock.
    pub screen: bool,
}

/// The model of `board`, the same one each time. `None` for a family not
/// driven this way yet, a board known to speak other commands, a name
/// without a letter or digit, or too many.
pub fn model(board: Board<'_>) -> Option<&'static Model> {
    static MODELS: Mutex<Vec<&'static Model>> = Mutex::new(Vec::new());
    if board.protocol != Protocol::SonixFf13 || OTHER_COMMANDS.contains(&(board.vid, board.pid)) {
        return None;
    }
    let made = make(board)?;
    let mut models = MODELS.lock().unwrap_or_else(PoisonError::into_inner);
    let same = |m: &&'static Model| m.id == made.id && m.name == made.name && clock(m) == clock(&made);
    if let Some(m) = models.iter().copied().find(same) {
        return Some(m);
    }
    if models.len() >= MAX_MODELS {
        return None;
    }
    let m: &'static Model = Box::leak(Box::new(made));
    models.push(m);
    Some(m)
}

/// The command family whose keyboards `model_id` names, if it is one of
/// these ids. Records outlive the run that made the model.
pub fn protocol_of(model_id: &str) -> Option<Protocol> {
    let rest = model_id.strip_prefix(ID_PREFIX)?;
    let mut parts = rest.splitn(3, '-');
    let hex = |s: Option<&str>| s.is_some_and(|s| s.len() == 4 && s.bytes().all(|b| b.is_ascii_hexdigit()));
    let ids = hex(parts.next()) && hex(parts.next());
    let slug = parts.next().is_some_and(|s| !s.is_empty() && s.len() <= MAX_SLUG && slug(s) == s);
    (ids && slug).then_some(Protocol::SonixFf13)
}

fn clock(m: &Model) -> bool {
    m.modes.iter().any(|mode| mode.capabilities.contains(&Capability::Clock))
}

fn make(board: Board<'_>) -> Option<Model> {
    let name = board.product.trim();
    let slug = slug(name);
    if slug.is_empty() {
        return None;
    }
    let mut capabilities = vec![Capability::Lighting];
    if board.screen {
        capabilities.push(Capability::Clock);
    }
    Some(Model {
        id: format!("{ID_PREFIX}{:04x}-{:04x}-{slug}", board.vid, board.pid),
        name: name.to_owned(),
        vendor: String::new(),
        protocol: board.protocol,
        layout: String::new(),
        key_count: 0,
        has_knob: false,
        has_side_light: false,
        screen: None,
        modes: vec![ModeSpec {
            kind: ConnectionKind::Usb,
            protocol: None,
            vid: board.vid,
            pid: board.pid,
            product_contains: None,
            product_is: vec![name.to_owned()],
            command_usage_page: Some(0xFF13),
            // Its screen's size is not known: the channel is not used.
            display_usage_page: None,
            ble_name_prefix: None,
            capabilities,
            verified: false,
            verified_firmware: Vec::new(),
            verified_features: Vec::new(),
        }],
        geometry: None,
        indicators: Vec::new(),
        by_choice: false,
        magnetic: false,
    })
}

/// `name` as an id: lower-case letters and digits, one dash for the rest.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if out.len() >= MAX_SLUG {
            break;
        }
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board(product: &str) -> Board<'_> {
        Board { protocol: Protocol::SonixFf13, vid: 0x0C45, pid: 0x800A, product, screen: true }
    }

    #[test]
    fn a_board_gets_a_model_of_its_own() {
        let f75 = model(board("AULA F75Max")).unwrap();
        assert_eq!((f75.id.as_str(), f75.name.as_str()), ("family-0c45-800a-aula-f75max", "AULA F75Max"));
        // The same keyboard is the same model, not a new one each look.
        assert!(std::ptr::eq(f75, model(board("AULA F75Max")).unwrap()));
        // Another name on the same ids is another keyboard: what one's owner
        // tried opens nothing on the other's.
        let s75 = model(board("AULA-S75Pro")).unwrap();
        assert_ne!(f75.id, s75.id);
        let other_ids = model(Board { vid: 0x0DB0, pid: 0xEA47, ..board("AULA F75Max") }).unwrap();
        assert_ne!(f75.id, other_ids.id);
    }

    #[test]
    fn nobody_has_tried_it_and_only_what_needs_no_layout_is_offered() {
        for (screen, offered) in
            [(true, vec![Capability::Lighting, Capability::Clock]), (false, vec![Capability::Lighting])]
        {
            let m = model(Board { screen, ..board("X87") }).unwrap();
            assert!(!m.tested());
            assert!(m.geometry.is_none() && m.screen.is_none());
            let mode = &m.modes[0];
            assert_eq!(mode.capabilities, offered);
            assert!(!mode.verified && mode.verified_firmware.is_empty() && mode.verified_features.is_empty());
            assert_eq!((mode.command_usage_page, mode.display_usage_page), (Some(0xFF13), None));
        }
    }

    #[test]
    fn a_board_with_other_commands_on_the_channel_gets_no_model() {
        assert!(model(Board { pid: 0x7044, ..board("Elite Pro") }).is_none());
        // Nor may the keyboards known by name bring one in.
        for m in crate::catalogue().unwrap() {
            for mode in &m.modes {
                assert!(!OTHER_COMMANDS.contains(&(mode.vid, mode.pid)), "{}", m.id);
            }
        }
    }

    #[test]
    fn no_name_no_model() {
        for name in ["", "  ", "---", "键盘"] {
            assert!(model(board(name)).is_none(), "{name:?}");
        }
        assert!(model(Board { protocol: Protocol::AjazzAa, ..board("AK820MAX") }).is_none(), "not driven this way yet");
    }

    #[test]
    fn its_records_are_known_after_a_restart() {
        for name in ["AULA F75Max", "KG991W USB keyboard", "AJAZZ  AK820 / MAX (2)", &"x".repeat(200)] {
            let m = make(board(name)).unwrap();
            assert_eq!(protocol_of(&m.id), Some(Protocol::SonixFf13), "{}", m.id);
            assert!(m.id.len() <= ID_PREFIX.len() + 10 + MAX_SLUG);
        }
        for id in [
            "ajazz-ak980-pro",
            "family-",
            "family-0c45-800a",
            "family-0c45-800a-",
            "family-zzzz-800a-x",
            "family-0c45-800a-../x",
        ] {
            assert_eq!(protocol_of(id), None, "{id}");
        }
    }
}
