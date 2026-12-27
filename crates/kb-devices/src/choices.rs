//! Keyboards only their owner can tell.
//!
//! Some keyboards of our families name themselves with words that say
//! nothing ("Gaming Keyboard", "USB DEVICE") or with nothing at all, and some
//! share both name and ids with a keyboard that has other keys. The makers'
//! drivers describe them like the others (`boards.json`, `choice`), but no
//! such description is ever matched to a keyboard by itself
//! ([`Model::by_choice`]): the wrong one would light and assign the wrong
//! keys. The user picks theirs from the drawings, presses a few keys that
//! tell it from the rest, and only then it is that model, still locked like
//! every keyboard nobody tried ([`Model::tested`]).

use crate::{catalogue, interface_match, Bus, ConnectionKind, InterfaceMatch, InterfaceProbe, Model};

/// SONiX's own USB vendor id: one of its boards without a name may be in
/// its bootloader, and is nobody's to pick.
const SONIX_VID: u16 = 0x0C45;

/// A product string as choices compare and keep it: no outer spaces, no
/// case, empty for a keyboard without a name.
pub fn product_key(product: Option<&str>) -> String {
    product.unwrap_or_default().trim().to_lowercase()
}

/// The keyboards the one at `vid`:`pid` naming itself `product` may be:
/// those whose command channel is on a usage page it has. In the list's
/// order.
pub fn of(vid: u16, pid: u16, product: Option<&str>, has_page: impl Fn(u16) -> bool) -> Vec<&'static Model> {
    let Ok(models) = catalogue() else { return Vec::new() };
    models
        .iter()
        .filter(|m| {
            matches(m, vid, pid, product) && m.modes.iter().any(|q| q.command_usage_page.is_some_and(&has_page))
        })
        .collect()
}

/// The model of an id [`of`] lists.
pub fn model(id: &str) -> Option<&'static Model> {
    catalogue().ok()?.iter().find(|m| m.by_choice && m.id == id)
}

/// Whether `m` is a choice for a keyboard with these ids and this name.
pub fn matches(m: &Model, vid: u16, pid: u16, product: Option<&str>) -> bool {
    let name = product_key(product);
    m.by_choice
        && !(vid == SONIX_VID && name.is_empty())
        && m.modes
            .iter()
            .any(|q| (q.vid, q.pid) == (vid, pid) && q.product_is.iter().any(|p| product_key(Some(p)) == name))
}

/// What the user said: the keyboard with these ids is a `model`.
#[derive(Debug, Clone, Copy)]
pub struct Pick {
    pub model: &'static Model,
    pub vid: u16,
    pub pid: u16,
}

/// `probe` as a collection of the keyboard the user picked. Like a match by
/// name, it says nothing about the channels' layout: the caller checks it
/// before the keyboard is driven. A pick says nothing about the model's
/// other ids: the keyboard there may be another one.
pub fn match_chosen(pick: Pick, probe: &InterfaceProbe<'_>) -> Option<InterfaceMatch<'static>> {
    let m = pick.model;
    let ids = (pick.vid, pick.pid) == (probe.vid, probe.pid);
    if !ids || probe.bus != Bus::Usb || !matches(m, probe.vid, probe.pid, probe.product) {
        return None;
    }
    let mode = m.modes.iter().find(|q| q.kind == ConnectionKind::Usb && (q.vid, q.pid) == (probe.vid, probe.pid))?;
    Some(interface_match(m, mode, probe))
}

/// Keys worth asking about, the most telling first: the ends of the number
/// pad, the block above the arrows, the function row, then the keys small
/// keyboards leave out. None closes a window, moves the focus or presses a
/// button.
const ASK: &[u8] =
    &[0x58, 0x5B, 0x57, 0x49, 0x4D, 0x4A, 0x4E, 0x4B, 0x4C, 0x43, 0x3D, 0x64, 0xE4, 0x52, 0x4F, 0x35, 0x31, 0x2D, 0x1D];

fn has(m: &Model, hid: u8) -> bool {
    m.geometry.as_ref().is_some_and(|g| g.keys.iter().any(|k| k.hid == hid))
}

/// Up to `most` of [`ASK`] that `m` has (`owned`) or lacks, each the one
/// that rules out most of `left`, which keeps those not told apart.
fn sorting_keys(m: &Model, left: &mut Vec<&Model>, owned: bool, most: usize) -> Vec<u8> {
    let mut keys = Vec::new();
    while keys.len() < most {
        let ruled_out = |hid: u8| left.iter().filter(|o| has(o, hid) != owned).count();
        let best = ASK
            .iter()
            .copied()
            .filter(|&hid| has(m, hid) == owned && !keys.contains(&hid) && ruled_out(hid) > 0)
            // `max_by_key` keeps the last of equals: ours is the first.
            .rev()
            .max_by_key(|&hid| ruled_out(hid));
        let Some(hid) = best else { break };
        left.retain(|o| has(o, hid) == owned);
        keys.push(hid);
    }
    keys
}

/// Up to three keys (HID usages) of `m` to press: first those that tell it
/// from `others`, then the ones worth asking about anyway.
pub fn telling_keys(m: &Model, others: &[&Model]) -> Vec<u8> {
    let mut left: Vec<&Model> = others.iter().copied().filter(|o| o.id != m.id).collect();
    let mut keys = sorting_keys(m, &mut left, true, 3);
    for &hid in ASK {
        if keys.len() < 3 && has(m, hid) && !keys.contains(&hid) {
            keys.push(hid);
        }
    }
    keys
}

/// What bigger keyboards have: the number pad, the function row, the keys
/// above the arrows, the arrows.
const BIGGER: [u8; 4] = [0x58, 0x43, 0x4E, 0x52];

/// Up to two keys `m` lacks: pressing its keys says nothing about a
/// keyboard that has all of them and more. First those of the `others` its
/// own keys do not rule out, then what a bigger keyboard would have.
pub fn missing_keys(m: &Model, others: &[&Model]) -> Vec<u8> {
    let mut left: Vec<&Model> = others.iter().copied().filter(|o| o.id != m.id).collect();
    sorting_keys(m, &mut left, true, 3);
    let mut keys = sorting_keys(m, &mut left, false, 2);
    for hid in BIGGER {
        if keys.len() < 2 && !has(m, hid) && !keys.contains(&hid) {
            keys.push(hid);
        }
    }
    keys
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{match_interfaces, InterfaceRole};

    fn probe(vid: u16, pid: u16, usage_page: u16, product: Option<&str>) -> InterfaceProbe<'_> {
        InterfaceProbe { vid, pid, usage_page, product, bus: Bus::Usb }
    }

    fn names(vid: u16, pid: u16, product: Option<&str>) -> Vec<&'static str> {
        of(vid, pid, product, |page| page == 0xFF13).iter().map(|m| m.name.as_str()).collect()
    }

    /// Three Womier keyboards that all say "Gaming Keyboard" on one id.
    #[test]
    fn keyboards_with_one_name_are_offered_together() {
        let mut found = names(0x05AC, 0x024F, Some(" gaming keyboard "));
        found.sort_unstable();
        assert_eq!(found, ["Womier M90", "Womier SK80 PRO", "Womier WK60"]);
        assert!(names(0x05AC, 0x024F, Some("Gaming Keyboard X")).is_empty(), "the whole name");
        assert!(names(0x05AC, 0x0250, Some("Gaming Keyboard")).is_empty(), "the same ids");
        // Of the other family, none has these channels.
        assert!(of(0x05AC, 0x024F, Some("Gaming Keyboard"), |_| false).is_empty());
    }

    #[test]
    fn no_choice_is_ever_made_by_itself() {
        let models = catalogue().unwrap();
        let choices: Vec<&Model> = models.iter().filter(|m| m.by_choice).collect();
        assert!(choices.len() > 100, "{}", choices.len());
        for m in choices {
            assert!(m.id.starts_with("choice-") && !m.tested() && m.geometry.is_some(), "{}", m.id);
            for mode in &m.modes {
                let product = mode.product_is.first().map(String::as_str);
                let pick = Pick { model: m, vid: mode.vid, pid: mode.pid };
                for page in [mode.command_usage_page.unwrap(), 0x0001] {
                    let probe = probe(mode.vid, mode.pid, page, product);
                    assert!(match_interfaces(models, &probe).iter().all(|f| !f.model.by_choice), "{}", m.id);
                    // Picked, it is this one.
                    let picked = match_chosen(pick, &probe).unwrap_or_else(|| panic!("{}: {product:?}", m.id));
                    assert_eq!(picked.model.id, m.id);
                    assert_eq!(picked.role == InterfaceRole::Command, page != 0x0001);
                }
                assert!(match_chosen(pick, &probe(mode.vid, mode.pid, 0xFF13, Some("Another keyboard"))).is_none());
                let elsewhere = Pick { pid: mode.pid ^ 1, ..pick };
                assert!(match_chosen(elsewhere, &probe(mode.vid, mode.pid, 0xFF13, product)).is_none(), "{}", m.id);
            }
        }
    }

    /// The bootloader keeps SONiX's ids and drops the name.
    #[test]
    fn a_sonix_board_without_a_name_is_nobodys_to_pick() {
        for m in catalogue().unwrap().iter().filter(|m| m.by_choice) {
            for mode in m.modes.iter().filter(|q| q.vid == SONIX_VID) {
                let pick = Pick { model: m, vid: SONIX_VID, pid: mode.pid };
                assert!(match_chosen(pick, &probe(SONIX_VID, mode.pid, 0xFF13, None)).is_none(), "{}", m.id);
            }
        }
        assert_eq!(names(0x05AC, 0x024F, None).len(), 2, "the AC100 MAX, with a screen and without");
    }

    #[test]
    fn the_keys_asked_for_tell_the_keyboards_apart() {
        let all = of(0x05AC, 0x024F, Some("Gaming Keyboard"), |page| page == 0xFF13);
        for m in &all {
            let ask = telling_keys(m, &all);
            assert_eq!(ask.len(), 3, "{}", m.id);
            let keys = &m.geometry.as_ref().unwrap().keys;
            assert!(ask.iter().all(|hid| keys.iter().any(|k| k.hid == *hid)), "{}: a key it has", m.id);
        }
        let m90 = all.iter().find(|m| m.name == "Womier M90").unwrap();
        assert_eq!(telling_keys(m90, &all), [0x58, 0x5B, 0x57], "the number pad only it has");
        // The WK60 has no key the others lack: they have keys it lacks.
        let wk60 = all.iter().find(|m| m.name == "Womier WK60").unwrap();
        let lacks = missing_keys(wk60, &all);
        assert!(!lacks.is_empty() && lacks.iter().all(|&hid| !has(wk60, hid)), "{lacks:02X?}");
    }

    /// The answers leave one keyboard, or keyboards whose keys are the same
    /// but for a few the user sees in the drawing.
    #[test]
    fn the_answers_leave_no_keyboard_with_other_keys() {
        for m in catalogue().unwrap().iter().filter(|m| m.by_choice) {
            for mode in &m.modes {
                let product = mode.product_is.first().map(String::as_str);
                let all = of(mode.vid, mode.pid, product, |page| Some(page) == mode.command_usage_page);
                let (ask, lacks) = (telling_keys(m, &all), missing_keys(m, &all));
                assert!(ask.iter().all(|&h| has(m, h)) && lacks.iter().all(|&h| !has(m, h)), "{}", m.id);
                assert!(ask.len() == 3 && lacks.len() <= 2, "{}", m.id);
                let left = |o: &&&Model| ask.iter().all(|&h| has(o, h)) && !lacks.iter().any(|&h| has(o, h));
                for o in all.iter().filter(left) {
                    let count = |m: &Model| m.geometry.as_ref().unwrap().keys.len();
                    assert!(count(o).abs_diff(count(m)) <= 2, "{} or {}", m.id, o.id);
                }
            }
        }
    }
}
