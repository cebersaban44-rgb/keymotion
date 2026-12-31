//! Which keyboards of AJAZZ's "AA" family are sold with a 2.4 GHz receiver.
//!
//! A keyboard of the family names its maker and model by number in its
//! device information, and the maker's web driver names each receiver's
//! settings after the same two numbers. A keyboard whose numbers are in that
//! list (`receivers.json`, numbers only) is wireless, so it has a battery. One
//! that is not may still be: nothing is said about it.
//!
//! Checked against keyboards their owners read: the AK980 PRO (1, 51), the
//! AK820 (1, 44) and the MK87 (1, 18) are in it. The AK980 V2 PRO should say
//! (1, 14), which nobody has read yet; its model file says it has a battery.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

/// Whether the maker's web driver knows a receiver for keyboard `product` of
/// `manufacturer`.
pub fn known(manufacturer: u16, product: u16) -> bool {
    static LIST: OnceLock<HashSet<(u16, u16)>> = OnceLock::new();
    LIST.get_or_init(|| {
        let list: HashMap<String, Vec<u16>> =
            serde_json::from_str(include_str!("../receivers.json")).expect("receivers.json");
        list.iter()
            .flat_map(|(m, products)| {
                let m: u16 = m.parse().expect("a maker's number");
                products.iter().map(move |&p| (m, p))
            })
            .collect()
    })
    .contains(&(manufacturer, product))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_keyboards_owners_read_are_in_it() {
        // AK980 PRO, AK820, MK87.
        for product in [51, 44, 18] {
            assert!(super::known(1, product), "{product}");
        }
        // Numbers left at zero say nothing.
        assert!(!super::known(0, 0) && !super::known(1, 0xFFFF) && !super::known(0xFFFF, 51));
    }
}
