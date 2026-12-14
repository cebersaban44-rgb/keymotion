//! Whether usage data may be sent (plan: Konu 1.3 and 1.5).
//!
//! - In the EU/EEA, Switzerland and the UK (by the Windows region setting)
//!   the first start asks, with two equal buttons; nothing is counted or
//!   sent before "Yes".
//! - Elsewhere it is on by default, but only after the one-time card that
//!   says so (with "Turn off") has been shown.
//! - Settings › About has one switch; turning it off stops counting and
//!   sending at once.
//!
//! Reports are separate: each one is sent by pressing "Send", so they do
//! not depend on this switch (Konu 2.3).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Countries whose users are asked first: the EU (with its outermost
/// regions and Åland, which Windows lists on their own), the rest of the
/// EEA (Iceland, Liechtenstein, Norway), Switzerland, the United Kingdom
/// and the Crown dependencies and Gibraltar. The Worker keeps the same list.
const ASK_FIRST: [&str; 45] = [
    "AT", "BE", "BG", "HR", "CY", "CZ", "DK", "EE", "FI", "FR", "DE", "GR", "HU", "IE", "IT", "LV", "LT", "LU", "MT",
    "NL", "PL", "PT", "RO", "SK", "SI", "ES", "SE", // EU
    "RE", "GP", "MQ", "GF", "YT", "MF", "AX", "IC", "EA", // EU regions with their own code
    "IS", "LI", "NO", // EEA
    "CH", "GB", "GI", "GG", "JE", "IM",
];

/// The user's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "UsageChoice")]
pub enum Choice {
    /// Not answered (and, outside the asking countries, the card not yet shown).
    #[default]
    Unasked,
    On,
    Off,
}

/// What is saved (`usage.json`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Consent {
    pub choice: Choice,
    /// Outside the asking countries: the one-time card was shown.
    pub card_shown: bool,
    /// When the choice was last made (ms since 1970), for "Changed on …".
    pub changed_ms: Option<f64>,
}

/// Codes that name no country: `ZZ` ("unknown region" in Windows and
/// Unicode's region list) and `XX` (what services send when they can't
/// tell).
const NO_COUNTRY: [&str; 2] = ["ZZ", "XX"];

/// The region as a country's two letters (upper case), or none when it
/// names no country: empty, [`NO_COUNTRY`], or not two letters.
fn country(region: Option<&str>) -> Option<String> {
    let r = region?.trim().to_ascii_uppercase();
    let letters = r.len() == 2 && r.bytes().all(|b| b.is_ascii_alphabetic());
    (letters && !NO_COUNTRY.contains(&r.as_str())).then_some(r)
}

/// Whether this region asks before anything is counted. An unknown region
/// (none, or a code that names no country) asks too: asking when it was not
/// needed costs one click; not asking when it was needed is the mistake that
/// matters.
pub fn asks_first(region: Option<&str>) -> bool {
    country(region).is_none_or(|r| ASK_FIRST.contains(&r.as_str()))
}

impl Consent {
    /// Counting and sending are on.
    pub fn allowed(&self, region: Option<&str>) -> bool {
        match self.choice {
            Choice::On => true,
            Choice::Off => false,
            Choice::Unasked => !asks_first(region) && self.card_shown,
        }
    }

    /// How consent was given, for the Worker: `yes` (asked and answered) or
    /// `card` (on after the one-time card).
    pub fn basis(&self) -> &'static str {
        if self.choice == Choice::On {
            "yes"
        } else {
            "card"
        }
    }

    /// What the UI shows at start: the question, the card, or nothing.
    pub fn prompt(&self, region: Option<&str>) -> Prompt {
        match (self.choice, asks_first(region), self.card_shown) {
            (Choice::Unasked, true, _) => Prompt::Ask,
            (Choice::Unasked, false, false) => Prompt::Card,
            _ => Prompt::None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "UsagePrompt")]
pub enum Prompt {
    /// Ask with two equal buttons.
    Ask,
    /// Say it is on, with "Turn off".
    Card,
    None,
}

/// The Windows region setting as two letters (`PL`, `TR`), if Windows says.
pub fn windows_region() -> Option<String> {
    #[cfg(windows)]
    {
        let code = windows::Globalization::GeographicRegion::new().and_then(|r| r.CodeTwoLetter()).ok()?;
        country(Some(code.to_string_lossy().as_str()))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_eu_and_its_neighbours_are_asked_first() {
        for r in ["PL", "de", "IE", "NO", "CH", "GB", "RE", "AX", "JE"] {
            assert!(asks_first(Some(r)), "{r}");
        }
        for r in ["TR", "US", "RU", "CN", "UA"] {
            assert!(!asks_first(Some(r)), "{r}");
        }
        assert!(asks_first(None), "an unknown region is asked");
        assert_eq!(ASK_FIRST.len(), 45);
    }

    #[test]
    fn a_code_that_names_no_country_is_asked_first() {
        for r in ["ZZ", "zz", "XX", "", "  ", "T", "TUR", "1A", "001"] {
            assert!(asks_first(Some(r)), "{r:?}");
            assert_eq!(Consent::default().prompt(Some(r)), Prompt::Ask, "{r:?}");
            let shown = Consent { card_shown: true, ..Consent::default() };
            assert!(!shown.allowed(Some(r)), "the card is no yes there: {r:?}");
        }
        assert!(!asks_first(Some(" tr ")), "a real country, however written");
        assert_eq!(country(Some(" pl ")).as_deref(), Some("PL"));
    }

    #[test]
    fn nothing_is_counted_before_the_answer_or_the_card() {
        let fresh = Consent::default();
        assert!(!fresh.allowed(Some("PL")));
        assert_eq!(fresh.prompt(Some("PL")), Prompt::Ask);
        assert!(!fresh.allowed(Some("TR")), "outside the EU only after the card");
        assert_eq!(fresh.prompt(Some("TR")), Prompt::Card);
        let shown = Consent { card_shown: true, ..fresh.clone() };
        assert!(shown.allowed(Some("TR")));
        assert_eq!(shown.prompt(Some("TR")), Prompt::None);
        assert!(!shown.allowed(Some("PL")), "the card does not count as a yes in the EU");
        let off = Consent { choice: Choice::Off, card_shown: true, changed_ms: None };
        assert!(!off.allowed(Some("TR")));
        let on = Consent { choice: Choice::On, ..Consent::default() };
        assert!(on.allowed(Some("PL")));
        assert_eq!(on.prompt(Some("PL")), Prompt::None);
    }
}
