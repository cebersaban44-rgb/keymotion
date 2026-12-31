//! The keyboard's own name, out of what one of its connections is called.
//!
//! A maker names a keyboard's connections one by one: "KG991W USB keyboard"
//! on the cable, "KG991W wireless receiver", "KG991W BT1" over Bluetooth;
//! "T88-USB" and "T88-2.4G". Without the words for the connection they are
//! one name.

use crate::catalogue;
use std::collections::HashMap;
use std::sync::OnceLock;

/// Words that say how a keyboard is connected, or only that it is one.
const PLAIN: &[&str] = &[
    "usb",
    "wired",
    "wireless",
    "dongle",
    "receiver",
    "2.4",
    "ghz",
    "2.4g",
    "2.4ghz",
    "1k",
    "8k",
    "keyboard",
    "gaming",
    "mechanical",
];

const BETWEEN: [char; 4] = [' ', '-', '_', ':'];

/// `name` without the words for a connection ("AULA F75 V2 Dongle" is "AULA
/// F75 V2"). `None` when what is left names no keyboard: nearly every name of
/// one has a number in it ("2.4G Dongle", "HS USB Dongle" and "Gaming
/// Keyboard" have none).
pub fn keyboard_words(name: &str) -> Option<String> {
    let kept: String = name
        .split_inclusive(BETWEEN)
        .filter(|part| {
            let word = part.trim_end_matches(BETWEEN);
            !PLAIN.iter().any(|plain| word.eq_ignore_ascii_case(plain))
        })
        .collect();
    let kept = kept.trim_matches(BETWEEN);
    let telling = letters(kept).len() >= 4 && kept.contains(|c: char| c.is_ascii_digit());
    telling.then(|| kept.to_owned())
}

/// Letters and digits only, in lower case: makers don't agree with
/// themselves on the rest ("AK820 MAX", "AK820MAX").
fn letters(name: &str) -> String {
    name.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect()
}

/// The keyboard a 2.4 GHz receiver belongs to, when the receiver's name says
/// one the catalogue knows: that keyboard's name, for a sentence about it.
/// Most receivers say only "2.4G Dongle".
pub fn keyboard_of_receiver(receiver: &str) -> Option<&'static str> {
    static NAMES: OnceLock<HashMap<String, String>> = OnceLock::new();
    let names = NAMES.get_or_init(|| {
        let mut names = HashMap::new();
        for m in catalogue().unwrap_or_default().iter().filter(|m| !m.by_choice) {
            if let Some(name) = keyboard_words(&m.name) {
                names.entry(letters(&name)).or_insert(name);
            }
        }
        names
    });
    names.get(&letters(&keyboard_words(receiver)?)).map(String::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_for_a_connection_are_left_out() {
        for (name, words) in [
            ("KG991W USB keyboard", Some("KG991W")),
            ("KG991W wireless receiver", Some("KG991W")),
            ("AULA F75 V2 Dongle", Some("AULA F75 V2")),
            ("T88-USB", None),
            ("BOOM68Pro-2.4G", Some("BOOM68Pro")),
            ("Womier-L75 Receiver", Some("Womier-L75")),
            ("NK68 Pro 2.4G ANSI", Some("NK68 Pro ANSI")),
            ("2.4GHz: Fantech OP ATOM PRO106D", Some("Fantech OP ATOM PRO106D")),
            ("AK820", Some("AK820")),
        ] {
            assert_eq!(keyboard_words(name).as_deref(), words, "{name}");
        }
        // Names of receivers that name no keyboard, from the makers' web
        // drivers and owners' reports.
        for name in [
            "2.4G Dongle",
            "2.4G Wireless Receiver",
            "HS USB Dongle",
            "2.4Ghz KB Dongle",
            "8K Wireless Dongle",
            "Wireless 2.4G Keyboard",
            "2.4 GHz Receiver",
            "AJAZZ 2.4G 8K",
            "LB Receiver",
            "",
        ] {
            assert_eq!(keyboard_words(name), None, "{name}");
        }
    }

    #[test]
    fn a_receivers_name_can_say_whose_it_is() {
        for (receiver, keyboard) in [
            // Owners' reports 32 and 85.
            ("AJAZZ AK820 MAX 2.4G", Some("AJAZZ AK820 MAX")),
            ("AJAZZ AK820MAX", Some("AJAZZ AK820 MAX")),
            // The makers' web drivers.
            ("AJAZZ AK980 PRO 2.4G", Some("AJAZZ AK980 PRO")),
            ("AULA F75 Max Dongle", Some("AULA F75 Max")),
            ("AULA F75 V2 Dongle", Some("AULA F75 V2")),
            ("Womier-L80 2.4G", Some("Womier-L80")),
            // Reports 51 and 66, and a keyboard on no list.
            ("2.4G Dongle", None),
            ("HS USB Dongle", None),
            ("Nobody's NB75 Dongle", None),
        ] {
            assert_eq!(keyboard_of_receiver(receiver), keyboard, "{receiver}");
        }
    }
}
