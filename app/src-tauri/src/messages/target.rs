//! Who sees a message, decided on this PC (§2 "Hedefleme", §5.2): the
//! Worker gives everyone the same list and never learns who has which
//! keyboard. Every field of a target must match; any one value of a field
//! is enough; an empty field is everyone.

use super::doc::Target;
use serde::{Deserialize, Serialize};

/// A keyboard Keymotion saw on this PC (any day, kept in messages.json).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeenKeyboard {
    /// The model id (`ajazz-ak980-pro`).
    pub model: String,
    /// The brand (`KeyboardInfo::vendor`).
    pub brand: String,
    /// The firmware as people read it, when the keyboard reports it.
    #[serde(default)]
    pub firmware: Option<String>,
}

/// A keyboard whose details this PC sent with "Tell me when my keyboard is
/// supported" ticked, remembered here: the Worker keeps reports 180 days,
/// the request outlives that.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Requested {
    /// The name the user gave it in the report.
    #[serde(default)]
    pub name: Option<String>,
    /// catch.rs `fingerprint` (what Windows reports about it).
    #[serde(default)]
    pub fingerprint: Option<String>,
    pub at_ms: f64,
}

/// What a target is matched against.
#[derive(Debug, Clone, Copy)]
pub struct Here<'a> {
    /// The app's version (`1.4.0`).
    pub version: &'a str,
    /// The UI's language (`tr`).
    pub lang: &'a str,
    /// `store` or `github`.
    pub channel: &'a str,
    pub keyboards: &'a [SeenKeyboard],
    pub requested: &'a [Requested],
}

fn same(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

fn any_of(values: &[String], value: &str) -> bool {
    values.is_empty() || values.iter().any(|v| same(v, value))
}

/// Whether the message with target `t` is for this PC.
pub fn matches(t: &Target, here: &Here) -> bool {
    keyboard_matches(t, here.keyboards)
        && t.app.as_deref().is_none_or(|range| app_matches(range, here.version))
        && any_of(&t.languages, here.lang)
        && any_of(&t.channel, here.channel)
        && requested_matches(&t.requested, here.requested)
}

/// `models`, `brands` and `firmware` together: one keyboard seen here
/// matches all three (an AK980 PRO on 1.06, not an AK980 PRO on 1.07 and
/// another keyboard on 1.06).
fn keyboard_matches(t: &Target, seen: &[SeenKeyboard]) -> bool {
    if t.models.is_empty() && t.brands.is_empty() && t.firmware.is_empty() {
        return true;
    }
    seen.iter().any(|k| {
        any_of(&t.models, &k.model)
            && any_of(&t.brands, &k.brand)
            && (t.firmware.is_empty() || k.firmware.as_deref().is_some_and(|f| any_of(&t.firmware, f)))
    })
}

/// A requested keyboard is named by its fingerprint (whole, or its first
/// 10 characters as reports and usage data show it) or by the name sent
/// with the report.
fn requested_matches(values: &[String], requested: &[Requested]) -> bool {
    if values.is_empty() {
        return true;
    }
    requested.iter().any(|r| {
        values.iter().any(|v| {
            let v = v.trim();
            r.name.as_deref().is_some_and(|n| same(n, v))
                || r.fingerprint.as_deref().is_some_and(|f| {
                    same(f, v) || (v.len() >= 10 && f.get(..v.len()).is_some_and(|p| p.eq_ignore_ascii_case(v)))
                })
        })
    })
}

/// Whether `version` is in the semver range `range` (`>=1.4.0`,
/// `>=1.4.0, <2.0.0`; npm's `>=1.4.0 <2.0.0` reads too). A range this app
/// can't read matches nothing: the message is not shown.
pub fn app_matches(range: &str, version: &str) -> bool {
    let Ok(version) = semver::Version::parse(version) else { return false };
    let req = semver::VersionReq::parse(range).or_else(|_| semver::VersionReq::parse(&npm_range(range)));
    req.is_ok_and(|r| r.matches(&version))
}

/// npm's space-separated comparators as the semver crate's comma-separated
/// ones: `>=1.4.0 <2.0.0` → `>=1.4.0, <2.0.0` (`>= 1.4.0` stays one).
fn npm_range(range: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut pending = String::new();
    for word in range.split([' ', ',']).filter(|w| !w.is_empty()) {
        pending.push_str(word);
        // A bare operator belongs to the next word.
        if !word.chars().all(|c| "<>=~^".contains(c)) {
            parts.push(std::mem::take(&mut pending));
        }
    }
    if !pending.is_empty() {
        parts.push(pending);
    }
    parts.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    fn keyboard(model: &str, brand: &str, firmware: Option<&str>) -> SeenKeyboard {
        SeenKeyboard { model: model.into(), brand: brand.into(), firmware: firmware.map(Into::into) }
    }

    struct Pc {
        keyboards: Vec<SeenKeyboard>,
        requested: Vec<Requested>,
    }

    impl Pc {
        fn new() -> Self {
            Pc {
                keyboards: vec![
                    keyboard("ajazz-ak980-pro", "AJAZZ", Some("1.06")),
                    keyboard("ajazz-ak820-max", "AJAZZ", None),
                ],
                requested: vec![Requested {
                    name: Some("SONiX AK820 PRO".into()),
                    fingerprint: Some("3fa9c1d2e4b5a69788".into()),
                    at_ms: 1.0,
                }],
            }
        }

        fn here(&self) -> Here<'_> {
            Here {
                version: "1.4.0",
                lang: "tr",
                channel: "github",
                keyboards: &self.keyboards,
                requested: &self.requested,
            }
        }
    }

    fn for_pc(t: Target) -> bool {
        matches(&t, &Pc::new().here())
    }

    #[test]
    fn an_empty_target_is_everyone() {
        assert!(for_pc(Target::default()));
        let nobody = Pc { keyboards: vec![], requested: vec![] };
        assert!(matches(&Target::default(), &nobody.here()));
    }

    #[test]
    fn models_brands_and_firmware_match_keyboards_seen_here() {
        assert!(for_pc(Target { models: s(&["ajazz-ak980-pro"]), ..Target::default() }));
        assert!(for_pc(Target { models: s(&["other", "AJAZZ-AK820-MAX"]), ..Target::default() }), "any one, any case");
        assert!(!for_pc(Target { models: s(&["ajazz-ak980-v2-pro"]), ..Target::default() }));
        assert!(for_pc(Target { brands: s(&["ajazz"]), ..Target::default() }));
        assert!(!for_pc(Target { brands: s(&["SONiX"]), ..Target::default() }));
        assert!(for_pc(Target { firmware: s(&["1.06"]), ..Target::default() }));
        assert!(!for_pc(Target { firmware: s(&["1.07"]), ..Target::default() }));
        // Together, on one keyboard.
        assert!(for_pc(Target { models: s(&["ajazz-ak980-pro"]), firmware: s(&["1.06"]), ..Target::default() }));
        assert!(
            !for_pc(Target { models: s(&["ajazz-ak820-max"]), firmware: s(&["1.06"]), ..Target::default() }),
            "the AK820 MAX reports no firmware; the 1.06 is the AK980 PRO's"
        );
        assert!(!for_pc(Target { models: s(&["ajazz-ak980-pro"]), brands: s(&["SONiX"]), ..Target::default() }));
        let nobody = Pc { keyboards: vec![], requested: vec![] };
        assert!(!matches(&Target { brands: s(&["AJAZZ"]), ..Target::default() }, &nobody.here()), "no keyboard seen");
    }

    #[test]
    fn the_app_version_is_matched_against_a_range() {
        assert!(app_matches(">=1.4.0", "1.4.0"));
        assert!(app_matches(">=1.4.0", "1.10.2"));
        assert!(!app_matches(">=1.4.0", "1.3.1"));
        assert!(!app_matches(">=1.4.0", "1.4.0-beta.1"), "a test version comes before its release");
        assert!(app_matches(">=1.4.0, <2.0.0", "1.9.0"));
        assert!(!app_matches(">=1.4.0, <2.0.0", "2.0.0"));
        assert!(app_matches(">=1.4.0 <2.0.0", "1.9.0"), "npm's way");
        assert!(!app_matches(">=1.4.0 <2.0.0", "2.1.0"));
        assert!(app_matches(">= 1.4.0", "1.4.1"));
        assert!(app_matches("1.4.0", "1.4.5"), "a bare version is ^1.4.0");
        assert!(app_matches("<1.4.0", "1.3.1"));
        assert!(!app_matches("1.4 || 1.5", "1.4.0"), "a range this app can't read matches nothing");
        assert!(!app_matches("soon", "1.4.0"));
        assert!(!app_matches(">=1.4.0", "not a version"));
        assert!(for_pc(Target { app: Some(">=1.4.0".into()), ..Target::default() }));
        assert!(!for_pc(Target { app: Some(">=1.5.0".into()), ..Target::default() }));
    }

    #[test]
    fn languages_and_channel_match_this_copy() {
        assert!(for_pc(Target { languages: s(&["tr"]), ..Target::default() }));
        assert!(for_pc(Target { languages: s(&["en", "TR"]), ..Target::default() }));
        assert!(!for_pc(Target { languages: s(&["ru", "zh-CN"]), ..Target::default() }));
        assert!(for_pc(Target { channel: s(&["github"]), ..Target::default() }));
        assert!(!for_pc(Target { channel: s(&["store"]), ..Target::default() }));
        let pc = Pc::new();
        let store = Here { channel: "store", lang: "zh-CN", ..pc.here() };
        assert!(matches(&Target { channel: s(&["store"]), languages: s(&["zh-cn"]), ..Target::default() }, &store));
    }

    #[test]
    fn requested_matches_keyboards_this_pc_asked_about() {
        assert!(for_pc(Target { requested: s(&["3fa9c1d2e4b5a69788"]), ..Target::default() }), "the fingerprint");
        assert!(for_pc(Target { requested: s(&["3FA9C1D2E4"]), ..Target::default() }), "its first 10 characters");
        assert!(!for_pc(Target { requested: s(&["3fa9c"]), ..Target::default() }), "too short to be one");
        assert!(for_pc(Target { requested: s(&["sonix ak820 pro"]), ..Target::default() }), "the name sent");
        assert!(!for_pc(Target { requested: s(&["AK820"]), ..Target::default() }));
        let nobody = Pc { keyboards: vec![], requested: vec![] };
        assert!(!matches(&Target { requested: s(&["SONiX AK820 PRO"]), ..Target::default() }, &nobody.here()));
    }

    #[test]
    fn every_field_must_match() {
        let all = Target {
            models: s(&["ajazz-ak980-pro"]),
            brands: s(&["AJAZZ"]),
            firmware: s(&["1.06"]),
            app: Some(">=1.4.0".into()),
            languages: s(&["tr", "en"]),
            channel: s(&["github"]),
            requested: s(&["SONiX AK820 PRO"]),
        };
        assert!(for_pc(all.clone()));
        for t in [
            Target { models: s(&["x"]), ..all.clone() },
            Target { brands: s(&["x"]), ..all.clone() },
            Target { firmware: s(&["9.99"]), ..all.clone() },
            Target { app: Some(">=9.0.0".into()), ..all.clone() },
            Target { languages: s(&["ru"]), ..all.clone() },
            Target { channel: s(&["store"]), ..all.clone() },
            Target { requested: s(&["x"]), ..all.clone() },
        ] {
            assert!(!for_pc(t.clone()), "{t:?}");
        }
    }
}
