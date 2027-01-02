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

/// Which keyboards a family's commands may go to, besides that the channel
/// has the family's layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsbIds {
    /// Any: many brands sell its boards, under ids of their own.
    Any,
    /// These alone: others of the same maker take the same channel for
    /// commands of their own.
    Only(&'static [(u16, u16)]),
    /// Every keyboard of this USB vendor, and these.
    Vendor(u16, &'static [(u16, u16)]),
}

impl UsbIds {
    pub fn has(self, vid: u16, pid: u16) -> bool {
        match self {
            Self::Any => true,
            Self::Only(ids) => ids.contains(&(vid, pid)),
            Self::Vendor(vendor, ids) => vid == vendor || ids.contains(&(vid, pid)),
        }
    }
}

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
    /// The keyboards its commands may go to.
    pub usb_ids: UsbIds,
    /// Keymotion can write to its keyboards. Not until the family's own way
    /// of writing is in, and the guide that opens it: nothing goes to them,
    /// not even a live frame.
    pub writable: bool,
    /// Keymotion can change the keyboard's own settings (sleep, key
    /// response), where its maker's program offers them
    /// ([`crate::ModeSpec::settings`]): the "04 xx" settings page `04 17`,
    /// two bytes of the "AA" options block `21`.
    pub own_settings: bool,
    /// The keyboard says what its own settings are ("AA"); else what was last
    /// written from here is all there is to know of them.
    pub reports_settings: bool,
    /// The lowest brightness and speed of its lights, on the app's scale
    /// (0 to 5). "AA": 1 in every maker's record of a keyboard; the app's 0
    /// always went out as 1.
    pub lowest_level: u8,
    /// The battery level is read on the cable too ("AA": device information
    /// `10`), else only over Bluetooth. On the cable such a keyboard's
    /// battery is its own report only, never an older Bluetooth reading.
    pub battery_on_cable: bool,
    /// It answers what it is and how it stands (firmware, charging, its
    /// screen). Nothing is asked of a keyboard that has nothing to say.
    pub reports_itself: bool,
    /// Opening it reads all it holds, and that tells whether it may be
    /// written to. One whose channel failed is not opened again at every
    /// turn of the app's own work.
    pub read_when_opened: bool,
    /// The keyboard is the record of its keys and macros: what it holds is
    /// read after each save. Else the record is what the app sent. Only once
    /// the app reads that family's keys into its record: a save would be
    /// recorded nowhere before.
    pub keys_read_back: bool,
    /// A macro is stored on the key that plays it, on each of them anew, and
    /// there is no list of them on the keyboard: a save of keys writes macros
    /// too, and one of macros writes keys.
    pub macros_on_keys: bool,
    /// How long a save, or a step of the guide, may take where that is longer
    /// than elsewhere: SparkLink's are read whole before and after, and each
    /// packet is read back; an "04 xx" one may wait twice for live light to
    /// end ([`Self::rest_after_live`]).
    pub saves_take: Option<Duration>,
    /// Keymotion keeps backups of what the keyboard holds and can put one
    /// back.
    pub backups: bool,
    /// Before keys or macros are written, a modifier key held all along is
    /// asked about: a macro still playing on the keyboard would go on for
    /// good (M5, 2026-12-12). "AA" stops one on every command.
    pub asks_about_held_keys: bool,
    /// How long after a live stream the keyboard must be left alone before
    /// it shows its own effect and takes keys and macros again. "04 xx" goes
    /// back only after a few seconds without any command, and a colour read (`04 F5`)
    /// counts as one: read four times a second, the last live frame stayed
    /// on the keys. Measured 2026-12-04 on firmware 1.06: back 4.2 to 5.2 s
    /// after the last frame when nothing was sent, still the last frame
    /// after 23 s of reads. In that state it echoes the pages of a macro save
    /// and takes none of them: the byte sum at the end is 0 (M4, 2026-12-12;
    /// measured 2026-12-13: 0 up to 3 s after the last frame, half the pages
    /// at 4.5 s, all of them at 6 s; a colour read or the clock in between
    /// doesn't end it). Keys are the same, although their session starts with
    /// `04 18` and the macros' doesn't (an owner's report, 121; measured
    /// 2027-01-01: 0 at 0, 700 and 3000 ms, all of it at 6000 ms). Of the
    /// settings page (`04 17`) nothing is measured; it waits too. "AA": not measured, no wait.
    pub rest_after_live: Option<Duration>,
    /// It shows live frames at all. Else its light is an effect, and music,
    /// gauges, games and reminders don't show on its keys. SparkLink's would:
    /// no maker's program shows how a stream ends, they keep the last colours
    /// (K0), and putting their own light back would be a write each time.
    pub live_lights: bool,
    /// A light of a few seconds (an alert, a reminder, an agent's signal)
    /// may open a live stream of its own. Not where a stream ends with a
    /// write the keyboard may keep in its memory: there only lights that stay
    /// open one (a preview, music, the gauges, a game, the focus timer), and
    /// the brief ones show on top while one runs. So does a per-app
    /// profile's, which comes and goes with the window in front.
    pub brief_lights: bool,
    /// The colours its keys show now can be read from it.
    pub colors_read_back: bool,
    /// Its effects take a colour by its number out of a few fixed ones, or out
    /// of a palette: a screen's colour is not turned into the LEDs' for them.
    pub colors_by_number: bool,
    /// The keyboard corrects every colour for its LEDs itself, those of single
    /// keys too: a screen's colour goes as it is.
    pub corrects_colors: bool,
    /// Its effects have numbers of their own, which are known once it is open
    /// (`KeyboardInfo.ownEffects`): none of the app's list is its.
    pub own_effects: bool,
    /// The keyboard answers a save, or what it holds is read back after it.
    /// Else the app can only say that it was sent.
    pub confirms_saves: bool,
    /// The firmware version is what it tells when it is opened. The one its USB
    /// descriptor gives is another number, which an update need not change.
    pub tells_firmware: bool,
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
    /// What one owner saw work opens it for others with a like keyboard
    /// ([`crate::proofs`]). Not where nobody of the project has a keyboard of
    /// the family and what a save replaces can't always be read first: there
    /// everybody tries their own, after reading what may go wrong.
    pub results_carry: bool,
    /// AJAZZ's old driver for the AK980 PRO knows its firmware: it can put
    /// the factory animation back, and a copy of that is in it.
    pub known_to_old_driver: bool,
    /// AJAZZ's own page for its keyboards of this family: where somebody who
    /// doesn't want to try Keymotion on one can set its light and keys. Its
    /// list of web drivers (a-jazz.com/en/h-col-160.html) leads there.
    pub makers_page: Option<&'static str>,
}

const SONIX_FF13: Facts = Facts {
    name: "sonix-ff13",
    record_suffix: "",
    usb_ids: UsbIds::Any,
    writable: true,
    own_settings: true,
    reports_settings: false,
    lowest_level: 0,
    battery_on_cable: false,
    reports_itself: false,
    read_when_opened: false,
    keys_read_back: false,
    macros_on_keys: false,
    saves_take: Some(Duration::from_secs(45)),
    backups: false,
    asks_about_held_keys: true,
    rest_after_live: Some(Duration::from_secs(6)),
    live_lights: true,
    brief_lights: true,
    colors_read_back: true,
    colors_by_number: false,
    corrects_colors: false,
    own_effects: false,
    confirms_saves: true,
    tells_firmware: false,
    says_light_lingers: false,
    red_read_back_is_open: true,
    clock_turns_the_screen: true,
    upload_replaces_clock: false,
    upload_stops: false,
    results_carry: true,
    known_to_old_driver: true,
    makers_page: None,
};

/// From the protocol research (docs site: developers/protocol); what no
/// owner's keyboard has shown is left at the careful answer.
const AJAZZ_AA: Facts = Facts {
    name: "ajazz-aa",
    record_suffix: ".aa",
    usb_ids: UsbIds::Any,
    writable: true,
    own_settings: true,
    reports_settings: true,
    lowest_level: 1,
    battery_on_cable: true,
    reports_itself: true,
    read_when_opened: true,
    keys_read_back: true,
    macros_on_keys: false,
    saves_take: None,
    backups: true,
    asks_about_held_keys: false,
    rest_after_live: None,
    live_lights: true,
    brief_lights: true,
    colors_read_back: true,
    colors_by_number: false,
    corrects_colors: false,
    own_effects: false,
    confirms_saves: true,
    tells_firmware: false,
    says_light_lingers: true,
    red_read_back_is_open: false,
    clock_turns_the_screen: false,
    upload_replaces_clock: true,
    upload_stops: true,
    results_carry: true,
    known_to_old_driver: false,
    makers_page: None,
};

/// Shinetek's (SEMICO's) `FF02` boards, by the exact product: the same
/// channel is there on others of the maker, one of which has a reset of its
/// own under another header. No owner's keyboard has answered yet, so what
/// is not known is at the careful answer.
const SHINETEK_FF02: Facts = Facts {
    name: "shinetek-ff02",
    record_suffix: ".st",
    usb_ids: UsbIds::Only(&[AK820_MAX, AK108_V2]),
    // Each way of writing opens in its owner's guide, on that computer alone
    // (`results_carry`).
    writable: true,
    own_settings: false,
    reports_settings: false,
    // Brightness and speed 1 to 5 in both boards' programs.
    lowest_level: 1,
    battery_on_cable: true,
    reports_itself: true,
    read_when_opened: false,
    keys_read_back: false,
    macros_on_keys: true,
    saves_take: None,
    backups: false,
    asks_about_held_keys: true,
    rest_after_live: None,
    live_lights: true,
    brief_lights: false,
    colors_read_back: false,
    colors_by_number: true,
    corrects_colors: false,
    own_effects: true,
    confirms_saves: false,
    tells_firmware: false,
    says_light_lingers: false,
    red_read_back_is_open: false,
    clock_turns_the_screen: false,
    upload_replaces_clock: false,
    upload_stops: false,
    results_carry: false,
    known_to_old_driver: false,
    makers_page: Some("https://ajazz.shinetek-ic.net/"),
};

/// Its older board: nothing can be read from it but its USB strings.
const SHINETEK_FF01: Facts = Facts {
    name: "shinetek-ff01",
    record_suffix: ".st1",
    usb_ids: UsbIds::Only(&[AK820_FF01]),
    live_lights: false,
    battery_on_cable: false,
    reports_itself: false,
    // Its key table: at the worst 22 packets that take just under two seconds
    // each, and that four times over (kb_core::shinetek `write_table`).
    saves_take: Some(Duration::from_secs(200)),
    ..SHINETEK_FF02
};

/// SparkLink's boards: one USB vendor id for many brands, and the keyboard
/// says itself what it is.
const SPARK_LINK: Facts = Facts {
    name: "sparklink",
    record_suffix: ".spark",
    usb_ids: UsbIds::Vendor(0x1CA6, &[(0x1CA4, 0x0601)]),
    // Its own word, and not that of the facts below.
    writable: true,
    // 0 to 100 on the keyboard, 0 among them.
    lowest_level: 0,
    battery_on_cable: false,
    read_when_opened: true,
    saves_take: Some(Duration::from_secs(90)),
    backups: true,
    makers_page: Some("https://hj.sparklinkplayjoy.com/v2/device"),
    live_lights: false,
    colors_read_back: true,
    colors_by_number: true,
    corrects_colors: true,
    own_effects: true,
    confirms_saves: true,
    tells_firmware: true,
    keys_read_back: true,
    // 16 places of their own, and keys that play one.
    macros_on_keys: false,
    ..SHINETEK_FF02
};

/// The Shinetek keyboards, by AJAZZ's names (its web pages for each).
pub const AK820_MAX: (u16, u16) = (0x1A2C, 0xA036);
pub const AK108_V2: (u16, u16) = (0x1A2C, 0xA143);
pub const AK820_FF01: (u16, u16) = (0x1A2C, 0x6E81);

impl Protocol {
    /// Every family Keymotion speaks or knows. By hand: a test holds it
    /// against the names a model file may use.
    pub const ALL: [Protocol; 5] =
        [Self::SonixFf13, Self::AjazzAa, Self::ShinetekFf02, Self::ShinetekFf01, Self::SparkLink];

    /// What is known about it.
    pub const fn facts(self) -> &'static Facts {
        match self {
            Self::SonixFf13 => &SONIX_FF13,
            Self::AjazzAa => &AJAZZ_AA,
            Self::ShinetekFf02 => &SHINETEK_FF02,
            Self::ShinetekFf01 => &SHINETEK_FF01,
            Self::SparkLink => &SPARK_LINK,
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

/// The model a record id is about, whatever the family
/// ([`Protocol::record_id`] backwards).
pub fn model_of_record(record: &str) -> &str {
    let suffixes = Protocol::ALL.iter().map(|p| p.facts().record_suffix).filter(|s| !s.is_empty());
    suffixes.filter_map(|s| record.strip_suffix(s)).next().unwrap_or(record)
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
            assert_eq!(model_of_record(&p.record_id("ajazz-ak980-pro")), "ajazz-ak980-pro");
        }
        // None is left out of the list, or the tests that go through it
        // would skip it: what a model file may say names them all.
        let unknown = serde_json::from_value::<Protocol>(serde_json::json!("none of them")).unwrap_err().to_string();
        let known: BTreeSet<&str> = unknown.split('`').skip(3).step_by(2).collect();
        assert_eq!(known, names, "{unknown}");
        // After SparkLink's live colours the last ones stay on the keys.
        assert!(!Protocol::SparkLink.facts().live_lights && Protocol::AjazzAa.facts().live_lights);
        // No model's id ends like another family's record.
        for m in crate::catalogue().unwrap() {
            assert!(!m.id.contains('.'), "{}", m.id);
        }
    }

    /// Which families are written to, by name: one built on another's facts
    /// must not get it from there. Of those nobody of the project has a
    /// keyboard of, exactly these five are.
    #[test]
    fn what_may_be_written_to_is_said_by_name() {
        let open: Vec<_> = Protocol::ALL.into_iter().filter(|p| p.facts().writable).collect();
        assert_eq!(open, Protocol::ALL);
        // A family's ids can be a maker's whole range (SparkLink's are): what
        // is driven is what has a model file.
        let mut ids = BTreeSet::new();
        for m in crate::catalogue().unwrap() {
            let guided = m.modes.iter().filter(|mode| !m.protocol_of(mode).facts().results_carry);
            ids.extend(guided.map(|mode| (mode.vid, mode.pid)));
        }
        let named = [(0x1A2C, 0xA036), (0x1A2C, 0xA143), (0x1A2C, 0x6E81), (0x1CA6, 0x090E), (0x1CA6, 0x5405)];
        assert_eq!(ids, named.into());
    }
}
