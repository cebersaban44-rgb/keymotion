//! Whether usage data may be sent (plan: Konu 1.3 and 1.5).
//!
//! - In the EU/EEA, Switzerland and the UK (by the Windows region setting)
//!   the first start asks, with two equal buttons; nothing is counted or
//!   sent before "Yes".
//! - Elsewhere it is on by default, but only after the one-time card that
//!   says so (with "Turn off") has been shown.
//! - Settings › About has one switch; turning it off stops counting and
//!   sending at once.
//! - When more is counted than the question and the card said, their wording
//!   changes ([`WORDING`]) and both come once more. Until the new one was
//!   agreed to, only what the earlier one covered is counted
//!   ([`Consent::covers_all`]); "No" to the new one keeps it that way.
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

/// The wording of the question and the card. Below 2: 1.4.0's, "which
/// features are used and which errors come up". 2 (1.4.3): also updates,
/// notifications, whether a keyboard answers as expected and how the app
/// runs. Raise it with the words in the UI
/// (`usage.ask.body1`, `usage.card.body`) and say in `tally.rs` what the
/// earlier ones don't cover.
pub const WORDING: u32 = 2;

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
    /// The wording last answered "Yes" to, the one of the card last shown,
    /// and the one last answered "No" to by someone who had said yes to an
    /// earlier one. 0 in files from before they were numbered.
    pub yes_wording: u32,
    pub card_wording: u32,
    pub no_wording: u32,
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

    /// Everything counted now was agreed to, not only what an earlier
    /// wording named. The card is no yes where the question is asked.
    pub fn covers_all(&self, region: Option<&str>) -> bool {
        self.allowed(region) && (self.yes_wording >= WORDING || (!asks_first(region) && self.card_wording >= WORDING))
    }

    /// The user's answer, or the switch in Settings (its line says what is
    /// counted now).
    pub fn choose(&mut self, choice: Choice, now_ms: f64) {
        self.choice = choice;
        self.changed_ms = Some(now_ms);
        if choice == Choice::On {
            self.yes_wording = WORDING;
        }
    }

    /// The card was shown.
    pub fn saw_card(&mut self) {
        self.card_shown = true;
        self.card_wording = WORDING;
    }

    /// "No" to the new wording: the earlier agreement stays, and nobody asks
    /// again.
    pub fn keep_as_it_was(&mut self) {
        self.no_wording = WORDING;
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
        let asks = asks_first(region);
        match self.choice {
            Choice::Off => Prompt::None,
            Choice::Unasked if asks => Prompt::Ask,
            Choice::Unasked if !self.card_shown => Prompt::Card,
            // On, by an earlier wording.
            _ if self.covers_all(region) || self.no_wording >= WORDING => Prompt::None,
            _ if asks => Prompt::AskAgain,
            _ => Prompt::CardAgain,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "UsagePrompt")]
pub enum Prompt {
    /// Ask with two equal buttons.
    Ask,
    /// The same, to someone who said yes to an earlier wording: "No" keeps
    /// that.
    AskAgain,
    /// Say it is on, with "Turn off".
    Card,
    /// The same, to someone who saw an earlier wording: it says what is new.
    CardAgain,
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
        let mut shown = fresh.clone();
        shown.saw_card();
        assert!(shown.allowed(Some("TR")));
        assert_eq!(shown.prompt(Some("TR")), Prompt::None);
        assert!(!shown.allowed(Some("PL")), "the card does not count as a yes in the EU");
        let off = Consent { choice: Choice::Off, card_shown: true, ..Consent::default() };
        assert!(!off.allowed(Some("TR")));
        let mut on = Consent::default();
        on.choose(Choice::On, 1.0);
        assert!(on.allowed(Some("PL")) && on.covers_all(Some("PL")));
        assert_eq!(on.prompt(Some("PL")), Prompt::None);
    }

    /// `usage.json` as 1.4.2 writes it.
    fn from_1_4_2(text: &str) -> Consent {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn a_yes_to_the_earlier_wording_is_asked_once_more_and_no_keeps_it() {
        let yes = from_1_4_2(r#"{"choice":"on","cardShown":false,"changedMs":1.0}"#);
        assert!(yes.allowed(Some("PL")) && !yes.covers_all(Some("PL")), "goes on with what it covered");
        assert_eq!(yes.prompt(Some("PL")), Prompt::AskAgain);
        let mut more = yes.clone();
        more.choose(Choice::On, 2.0);
        assert!(more.covers_all(Some("PL")));
        assert_eq!(more.prompt(Some("PL")), Prompt::None);
        let mut no = yes.clone();
        no.keep_as_it_was();
        assert!(no.allowed(Some("PL")) && !no.covers_all(Some("PL")));
        assert_eq!((no.choice, no.prompt(Some("PL"))), (Choice::On, Prompt::None), "asked once");
        // Off and on again in Settings, whose line says all of it.
        no.choose(Choice::Off, 3.0);
        assert!(!no.allowed(Some("PL")) && !no.covers_all(Some("PL")));
        no.choose(Choice::On, 4.0);
        assert!(no.covers_all(Some("PL")));
        // A no to the first question stays a no: nobody asks again.
        let off = from_1_4_2(r#"{"choice":"off","cardShown":false,"changedMs":1.0}"#);
        assert_eq!(off.prompt(Some("PL")), Prompt::None);
        assert_eq!(off.prompt(Some("TR")), Prompt::None);
    }

    #[test]
    fn elsewhere_the_card_comes_once_more() {
        for text in [r#"{"choice":"unasked","cardShown":true}"#, r#"{"choice":"on","cardShown":true}"#] {
            let mut c = from_1_4_2(text);
            assert!(c.allowed(Some("TR")) && !c.covers_all(Some("TR")), "{text}");
            assert_eq!(c.prompt(Some("TR")), Prompt::CardAgain, "{text}");
            c.saw_card();
            assert!(c.covers_all(Some("TR")), "{text}");
            assert_eq!(c.prompt(Some("TR")), Prompt::None, "{text}");
            assert!(!c.covers_all(Some("PL")), "the card is no yes there: {text}");
        }
    }

    #[test]
    fn the_file_reads_in_1_4_2() {
        /// `Consent` of 1.4.2.
        #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase", default)]
        struct Old {
            choice: Choice,
            card_shown: bool,
            changed_ms: Option<f64>,
        }
        let mut c = Consent::default();
        c.saw_card();
        c.choose(Choice::On, 5.0);
        let old: Old = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(old, Old { choice: Choice::On, card_shown: true, changed_ms: Some(5.0) });
        let back: Consent = serde_json::from_str(&serde_json::to_string(&old).unwrap()).unwrap();
        assert!(back.allowed(Some("PL")) && !back.covers_all(Some("PL")), "written by 1.4.2: asked again");
    }
}
