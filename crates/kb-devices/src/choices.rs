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

/// `probe` as a collection of `m`, which the user said their keyboard is.
/// Like a match by name, it says nothing about the channels' layout: the
/// caller checks it before the keyboard is driven.
pub fn match_chosen<'m>(m: &'m Model, probe: &InterfaceProbe<'_>) -> Option<InterfaceMatch<'m>> {
    if probe.bus != Bus::Usb || !matches(m, probe.vid, probe.pid, probe.product) {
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

/// Up to three keys (HID usages) of `m` that tell it from `others`: first
/// the ones most of them lack.
pub fn telling_keys(m: &Model, others: &[&Model]) -> Vec<u8> {
    let has = |m: &Model, hid: u8| m.geometry.as_ref().is_some_and(|g| g.keys.iter().any(|k| k.hid == hid));
    let mut keys: Vec<(usize, u8)> = ASK
        .iter()
        .filter(|&&hid| has(m, hid))
        .map(|&hid| (others.iter().filter(|o| o.id != m.id && !has(o, hid)).count(), hid))
        .collect();
    keys.sort_by_key(|&(lacking, _)| std::cmp::Reverse(lacking));
    keys.into_iter().take(3).map(|(_, hid)| hid).collect()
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
                for page in [mode.command_usage_page.unwrap(), 0x0001] {
                    let probe = probe(mode.vid, mode.pid, page, product);
                    assert!(match_interfaces(models, &probe).iter().all(|f| !f.model.by_choice), "{}", m.id);
                    // Picked, it is this one.
                    let picked = match_chosen(m, &probe).unwrap_or_else(|| panic!("{}: {product:?}", m.id));
                    assert_eq!(picked.model.id, m.id);
                    assert_eq!(picked.role == InterfaceRole::Command, page != 0x0001);
                }
                assert!(match_chosen(m, &probe(mode.vid, mode.pid, 0xFF13, Some("Another keyboard"))).is_none());
            }
        }
    }

    /// The bootloader keeps SONiX's ids and drops the name.
    #[test]
    fn a_sonix_board_without_a_name_is_nobodys_to_pick() {
        for m in catalogue().unwrap().iter().filter(|m| m.by_choice) {
            for mode in m.modes.iter().filter(|q| q.vid == SONIX_VID) {
                assert!(match_chosen(m, &probe(SONIX_VID, mode.pid, 0xFF13, None)).is_none(), "{}", m.id);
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
    }
}
