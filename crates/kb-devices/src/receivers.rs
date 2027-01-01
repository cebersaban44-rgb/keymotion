//! Which keyboards of AJAZZ's "AA" family have a battery.
//!
//! Every keyboard of the family fills the battery's byte in its device
//! information, one without a battery too, so the byte alone says nothing.
//! What does is the makers' web drivers, which describe each keyboard on its
//! cable and, apart from it, each 2.4 GHz receiver. `receivers.json` holds
//! what they say, names and numbers only:
//!
//! - `cable_only`: the listed keyboards they know on a cable and nowhere
//!   else. The keyboard's own name says so ("TH108 Wired"), or: no receiver
//!   has its name or picture, each one of the same maker with such keys and
//!   switches belongs to another keyboard, and the Fn functions offered for
//!   it, where the driver has a list, hold no Bluetooth channel and no
//!   battery check. A name that says nothing ("USB Device") is never here.
//! - `receivers`: a receiver's settings are named after the maker and model
//!   number its keyboard gives in the device information. A keyboard with
//!   such a pair is taken for wireless; one without may still be.
//!
//! The keyboard's own record comes first ([`Model::wireless`]), as two
//! keyboards can give the same numbers: the Epomaker HE80, which has only a
//! cable, gives 358 and 4100 (issue #374), and LANGTU's driver has a receiver
//! under these for its BOOM68 Pro.
//!
//! Checked against keyboards their owners read: the AK980 PRO (1, 51), the
//! AK980 V2 PRO (1, 14), the AK820 (1, 44), the MK87 (1, 18) and the AK820 Pro
//! (1, 17) are in `receivers`.

use crate::{Capability, ConnectionKind, Model};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    receivers: HashMap<u16, HashSet<u16>>,
    cable_only: HashSet<String>,
}

fn list() -> &'static List {
    static LIST: OnceLock<List> = OnceLock::new();
    LIST.get_or_init(|| serde_json::from_str(include_str!("../receivers.json")).expect("receivers.json"))
}

/// Whether the makers' web drivers know a receiver for keyboard `product` of
/// `manufacturer`.
pub fn known(manufacturer: u16, product: u16) -> bool {
    list().receivers.get(&manufacturer).is_some_and(|products| products.contains(&product))
}

impl Model {
    /// What is on record of this very keyboard: wireless where its model file
    /// has another connection than the cable or a battery, not wireless where
    /// its makers know only a cable. `None`: nothing, the numbers it gives
    /// may say it ([`known`]).
    pub fn wireless(&self) -> Option<bool> {
        let on_file =
            self.modes.iter().any(|m| m.kind != ConnectionKind::Usb || m.capabilities.contains(&Capability::Battery));
        if on_file {
            return Some(true);
        }
        list().cable_only.contains(&self.id).then_some(false)
    }
}

#[cfg(test)]
mod tests {
    use super::{known, list};
    use crate::{catalogue, Model, Protocol};

    fn model(id: &str) -> &'static Model {
        catalogue().unwrap().iter().find(|m| m.id == id).unwrap_or_else(|| panic!("{id}"))
    }

    #[test]
    fn the_keyboards_owners_read_are_in_it() {
        // AK980 PRO, AK980 V2 PRO, AK820, MK87, AK820 Pro.
        for product in [51, 14, 44, 18, 17] {
            assert!(known(1, product), "{product}");
        }
        // Numbers left at zero say nothing.
        assert!(!known(0, 0) && !known(1, 0xFFFF) && !known(0xFFFF, 51));
    }

    #[test]
    fn what_is_on_record_of_a_keyboard_is_its_own() {
        assert!(list().cable_only.len() > 180);
        for id in &list().cable_only {
            let m = model(id);
            assert_eq!((m.protocol, m.listed(), m.wireless()), (Protocol::AjazzAa, true, Some(false)), "{id}");
        }
        // The HE80 gives the numbers of a receiver, and has only its cable.
        assert!(known(358, 4100));
        assert_eq!(model("board-epomaker-he80-aa").wireless(), Some(false));
        // Sold with a cable and without one: the name tells which.
        assert_eq!(model("board-th108-wired-aa").wireless(), Some(false));
        // Nothing but its numbers: the AK820 Pro's name is "AJAZZ KEYBOARD".
        assert_eq!(model("board-ajazz-keyboard-aa-8019").wireless(), None);
        for m in catalogue().unwrap().iter().filter(|m| m.by_choice) {
            assert_eq!(m.wireless(), None, "{}: its name says nothing", m.id);
        }
        for id in ["ajazz-ak980-pro", "ajazz-ak980-v2-pro"] {
            assert_eq!(model(id).wireless(), Some(true), "{id}");
        }
    }
}
