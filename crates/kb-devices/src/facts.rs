//! What is known about each command family without asking the keyboard: one
//! record a family ([`Protocol::facts`]).
//!
//! The app asks for the fact it needs ("does the battery level come over
//! the cable?"), never which family it is talking to. A family added to
//! [`Protocol`] is a record to fill in, all of it; a place that asked "is it
//! AA?" instead would take the new one for an "04 xx" keyboard, and nothing
//! would say so. What a family is asked for on its own terms (its packets,
//! its driver, its channels' layout) stays a `match` where it is done.

use crate::Protocol;
use std::time::Duration;

/// One family's record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Facts {
    /// The name model files, records and the app's pages use.
    pub name: &'static str,
    /// What its keyboards' record ids end with: nothing for "04 xx", so that
    /// records from before families existed still match. Each family has its
    /// own, as key actions and the screen's history are not the same thing
    /// in two of them.
    pub record_suffix: &'static str,
    /// Keymotion can change the keyboard's own settings (sleep, key
    /// response), where its maker's program offers them
    /// ([`crate::ModeSpec::settings`]): the "04 xx" settings page `04 17`,
    /// two bytes of the "AA" options block `21`.
    pub own_settings: bool,
    /// The keyboard says what its own settings are ("AA"); else what was last
    /// written from here is all there is to know of them.
    pub reports_settings: bool,
    /// The battery level is read on the cable too ("AA": device information
    /// `10`), else only over Bluetooth. On the cable such a keyboard's
    /// battery is its own report only, never an older Bluetooth reading.
    pub battery_on_cable: bool,
    /// It answers what it is and how it stands (firmware, charging, its
    /// screen). Nothing is asked of a keyboard that has nothing to say.
    pub reports_itself: bool,
    /// Opening it reads all it holds, so one whose channel failed is not
    /// opened again at every turn of the app's own work.
    pub read_when_opened: bool,
    /// Keymotion keeps backups of what the keyboard holds and can put one
    /// back.
    pub backups: bool,
    /// Before keys or macros are written, a modifier key held all along is
    /// asked about: a macro still playing on the keyboard would go on for
    /// good (M5, 2026-12-12). "AA" stops one on every command.
    pub asks_about_held_keys: bool,
    /// How long after a live stream the keyboard must be left alone before
    /// it shows its own effect and takes macros again. "04 xx" goes back only
    /// after a few seconds without any command, and a colour read (`04 F5`)
    /// counts as one: read four times a second, the last live frame stayed
    /// on the keys. Measured 2026-12-04 on firmware 1.06: back 4.2 to 5.2 s
    /// after the last frame when nothing was sent, still the last frame
    /// after 23 s of reads. The macro session is the only one that does not
    /// start with `04 18`, and in that state the keyboard takes no macro
    /// pages (M4, 2026-12-12: the save failed with a byte sum of 0 while the
    /// agent light streamed). "AA": not measured, no wait.
    pub rest_after_live: Option<Duration>,
    /// The page says that the saved lighting comes back only some seconds
    /// after a preview ("AA": about 5). "04 xx" takes as long
    /// ([`Self::rest_after_live`]); its page doesn't say so.
    pub says_light_lingers: bool,
    /// The colours it reads back leave red open between two values: what the
    /// app last saved, and the lights the firmware sets itself, tell which.
    pub red_read_back_is_open: bool,
    /// Setting the clock turns the screen to its clock page ("04 xx",
    /// measured, Oturum B5 K4; the clock runs on the battery and nothing is
    /// written for good). "AA": not known.
    pub clock_turns_the_screen: bool,
    /// The first upload to the screen may replace the clock page for good
    /// (only a full reset brings it back; plan K-13). "04 xx" uploads
    /// replace the picture page.
    pub upload_replaces_clock: bool,
    /// An upload to the screen can be stopped halfway.
    pub upload_stops: bool,
    /// AJAZZ's old driver for the AK980 PRO knows its firmware: it can put
    /// the factory animation back, and a copy of that is in it.
    pub known_to_old_driver: bool,
}

const SONIX_FF13: Facts = Facts {
    name: "sonix-ff13",
    record_suffix: "",
    own_settings: true,
    reports_settings: false,
    battery_on_cable: false,
    reports_itself: false,
    read_when_opened: false,
    backups: false,
    asks_about_held_keys: true,
    rest_after_live: Some(Duration::from_secs(6)),
    says_light_lingers: false,
    red_read_back_is_open: true,
    clock_turns_the_screen: true,
    upload_replaces_clock: false,
    upload_stops: false,
    known_to_old_driver: true,
};

/// From the protocol research (docs site: developers/protocol); what no
/// owner's keyboard has shown is left at the careful answer.
const AJAZZ_AA: Facts = Facts {
    name: "ajazz-aa",
    record_suffix: ".aa",
    own_settings: true,
    reports_settings: true,
    battery_on_cable: true,
    reports_itself: true,
    read_when_opened: true,
    backups: true,
    asks_about_held_keys: false,
    rest_after_live: None,
    says_light_lingers: true,
    red_read_back_is_open: false,
    clock_turns_the_screen: false,
    upload_replaces_clock: true,
    upload_stops: true,
    known_to_old_driver: false,
};

impl Protocol {
    /// Every family Keymotion speaks.
    pub const ALL: [Protocol; 2] = [Self::SonixFf13, Self::AjazzAa];

    /// What is known about it.
    pub const fn facts(self) -> &'static Facts {
        match self {
            Self::SonixFf13 => &SONIX_FF13,
            Self::AjazzAa => &AJAZZ_AA,
        }
    }

    /// The name model files use.
    pub fn as_str(self) -> &'static str {
        self.facts().name
    }

    /// The record id of a model's keyboards in this family: what the app
    /// keys their records by (keymap, macros, what is on the screen).
    pub fn record_id(self, model_id: &str) -> String {
        format!("{model_id}{}", self.facts().record_suffix)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// Two families never share a name or a record: what is kept for a
    /// keyboard of one would be written to the other's.
    #[test]
    fn each_family_has_a_name_and_records_of_its_own() {
        let names: BTreeSet<_> = Protocol::ALL.iter().map(|p| p.as_str()).collect();
        let suffixes: BTreeSet<_> = Protocol::ALL.iter().map(|p| p.facts().record_suffix).collect();
        assert_eq!((names.len(), suffixes.len()), (Protocol::ALL.len(), Protocol::ALL.len()));
        for p in Protocol::ALL {
            let suffix = p.facts().record_suffix;
            assert!(p == Protocol::SonixFf13 || (suffix.starts_with('.') && suffix.len() > 1), "{suffix:?}");
            // As model files, the catalogue and the app's files write it.
            let said: Protocol = serde_json::from_value(serde_json::json!(p.as_str())).unwrap();
            assert_eq!(said, p);
        }
        // No model's id ends like another family's record.
        for m in crate::catalogue().unwrap() {
            assert!(!m.id.contains('.'), "{}", m.id);
        }
    }
}
