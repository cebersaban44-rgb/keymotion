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
    // A keyboard named by its command family alone is also what it became
    // when a list described it.
    let became = |k: &SeenKeyboard| {
        t.models.iter().any(|m| kb_devices::family::became(&m.trim().to_ascii_lowercase(), &k.model))
    };
    seen.iter().any(|k| {
        (any_of(&t.models, &k.model) || became(k))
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
///
/// Test versions are ordered like any other: `1.5.0-beta.1` comes after
/// `1.4.0` and before `1.5.0`, so `>=1.4.0` reaches the testers of 1.5.0
/// and `1.4.0-beta.1` still isn't `>=1.4.0`. (The semver crate's own
/// `matches` takes a test version only when a comparator names its x.y.z
/// with a test tag, which would leave testers out of every message aimed
/// at a version.)
pub fn app_matches(range: &str, version: &str) -> bool {
    let Ok(version) = semver::Version::parse(version) else { return false };
    let version = semver::Version { build: semver::BuildMetadata::EMPTY, ..version };
    parse_range(range).is_some_and(|r| r.comparators.iter().all(|c| comparator_matches(c, &version)))
}

/// `range` as this app reads it, or `None` (tools/inbox/sign.mjs `appRange`
/// takes the same, tools/inbox/app-ranges.json lists both ways).
pub fn parse_range(range: &str) -> Option<semver::VersionReq> {
    semver::VersionReq::parse(range).or_else(|_| semver::VersionReq::parse(&npm_range(range))).ok()
}

/// The first version of `major.minor.patch`, before any test version of it
/// (`1.5.0-0`).
fn first_of(major: u64, minor: u64, patch: u64) -> semver::Version {
    semver::Version {
        pre: semver::Prerelease::new("0").expect("a plain tag"),
        ..semver::Version::new(major, minor, patch)
    }
}

/// Whether `v` (no build part) is within one comparator, by plain version
/// order, each operator meaning what the semver crate documents (`~1.4.2`
/// is `>=1.4.2, <1.5.0`, `^1.4.2` is `>=1.4.2, <2.0.0`). An end the
/// operator sets, not a version written out, also leaves out the next
/// series' test versions (`^1.4.2` doesn't reach `2.0.0-beta.1`, `<1.5.0`
/// does reach `1.5.0-beta.1`); a series named in part (`1.4`, `1.*`) holds
/// its own test versions.
fn comparator_matches(c: &semver::Comparator, v: &semver::Version) -> bool {
    use semver::Op;
    let up = |n: u64| n.saturating_add(1);
    // `1.4.2-beta.1` as written.
    let full = c
        .minor
        .zip(c.patch)
        .map(|(minor, patch)| semver::Version { pre: c.pre.clone(), ..semver::Version::new(c.major, minor, patch) });
    // A series: where it starts (1.4 → 1.4.0-0) and where the next one does (1.5.0-0).
    let start = first_of(c.major, c.minor.unwrap_or(0), 0);
    let next = match c.minor {
        Some(minor) => first_of(c.major, up(minor), 0),
        None => first_of(up(c.major), 0, 0),
    };
    let series = || *v >= start && *v < next;
    match (c.op, &full) {
        (Op::Exact | Op::Wildcard, Some(f)) => v == f,
        (Op::Exact | Op::Wildcard, None) => series(),
        (Op::Greater, Some(f)) => v > f,
        (Op::Greater, None) => *v >= next,
        (Op::GreaterEq, Some(f)) => v >= f,
        (Op::GreaterEq, None) => *v >= start,
        (Op::Less, Some(f)) => v < f,
        (Op::Less, None) => *v < start,
        (Op::LessEq, Some(f)) => v <= f,
        (Op::LessEq, None) => *v < next,
        // ~1.4.2: >=1.4.2, <1.5.0; ~1.4 and ~1: the series.
        (Op::Tilde, Some(f)) => v >= f && *v < first_of(f.major, up(f.minor), 0),
        (Op::Tilde, None) => series(),
        // ^1.4.2: <2.0.0; ^0.4.2: <0.5.0; ^0.0.2: <0.0.3.
        (Op::Caret, Some(f)) => {
            let end = match (f.major, f.minor) {
                (0, 0) => first_of(0, 0, up(f.patch)),
                (0, minor) => first_of(0, up(minor), 0),
                (major, _) => first_of(up(major), 0, 0),
            };
            v >= f && *v < end
        }
        // ^1.4: >=1.4.0-0, <2.0.0-0; ^0.4 and ^1: the series.
        (Op::Caret, None) if c.major > 0 && c.minor.is_some() => *v >= start && *v < first_of(up(c.major), 0, 0),
        (Op::Caret, None) => series(),
        // An operator a later semver crate adds: nothing this app can judge.
        _ => false,
    }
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
    fn a_keyboard_named_by_its_family_is_also_what_it_became() {
        let pc = Pc { keyboards: vec![keyboard("board-aula-s75pro", "", Some("1.09"))], requested: vec![] };
        let target = |model: &str, firmware: &str| Target {
            models: s(&["another", model]),
            firmware: s(&[firmware]),
            ..Target::default()
        };
        assert!(matches(&target(" family-0C45-800A-aula-s75pro", "1.09"), &pc.here()));
        assert!(!matches(&target("family-0c45-800a-aula-s75pro", "1.10"), &pc.here()), "together with the firmware");
        assert!(!matches(&target("family-0c45-800a-aula-f75max", "1.09"), &pc.here()));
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
    fn test_versions_are_ordered_like_any_other() {
        // A tester of 1.5.0 is on a version after 1.4.0.
        assert!(app_matches(">=1.4.0", "1.5.0-beta.1"));
        assert!(app_matches(">=1.4.0, <2.0.0", "1.5.0-beta.1"));
        assert!(app_matches(">=1.4.0 <2.0.0", "1.5.0-rc.2"));
        assert!(app_matches(">1.4.0", "1.4.1-beta.1"));
        assert!(app_matches("*", "1.5.0-beta.1"), "everyone");
        // ...and before 1.5.0 itself.
        assert!(!app_matches(">=1.5.0", "1.5.0-beta.1"));
        assert!(!app_matches(">=1.4.0", "1.4.0-beta.1"));
        assert!(app_matches("<1.5.0", "1.5.0-beta.1"));
        assert!(app_matches(">=1.5.0-beta.1", "1.5.0-beta.2"));
        assert!(!app_matches(">=1.5.0-beta.2", "1.5.0-beta.1"));
        assert!(app_matches(">=1.5.0-beta.1", "1.5.0"));
        assert!(app_matches("=1.5.0-beta.1", "1.5.0-beta.1") && !app_matches("=1.5.0-beta.1", "1.5.0"));
        // ^ and ~ by their usual ends; the next series' test versions are past them.
        assert!(app_matches("^1.4.0", "1.9.0-beta.1"));
        assert!(!app_matches("^1.4.0", "2.0.0-beta.1"));
        assert!(!app_matches("^1.4.0", "1.4.0-beta.1"));
        assert!(app_matches("~1.4.0", "1.4.3-beta.1"));
        assert!(!app_matches("~1.4.0", "1.5.0-beta.1"));
        assert!(app_matches("^0.4.2", "0.4.9-rc.1") && !app_matches("^0.4.2", "0.5.0-rc.1"));
        assert!(app_matches("^0.0.2", "0.0.2") && !app_matches("^0.0.2", "0.0.3-beta.1"));
        // A series named in part holds its own test versions, not the next one's.
        assert!(app_matches("1.*", "1.5.0-beta.1"));
        assert!(app_matches("1.5.*", "1.5.0-beta.1"));
        assert!(app_matches("=1.5", "1.5.2-beta.1"));
        assert!(app_matches("~1.5", "1.5.0-beta.1") && !app_matches("~1.5", "1.6.0-beta.1"));
        assert!(app_matches(">=1.5", "1.5.0-beta.1") && app_matches("<1.5", "1.4.9"));
        assert!(!app_matches("<1.5", "1.5.0-beta.1"));
        assert!(app_matches("<=1.5", "1.5.9-beta.1") && !app_matches("<=1.5", "1.6.0-beta.1"));
        assert!(app_matches(">1.4", "1.5.0-beta.1") && !app_matches(">1.4", "1.4.9"));
        assert!(app_matches("^1.4", "1.4.0-beta.1") && !app_matches("^1.4", "2.0.0-beta.1"));
        // A build part changes nothing.
        assert!(app_matches(">=1.4.0", "1.5.0-beta.1+42") && !app_matches(">=1.4.0", "1.4.0-beta.1+42"));
        assert!(app_matches("=1.4.0", "1.4.0+7"));
    }

    /// The ranges sign.mjs signs are the ranges this app reads, and the other
    /// way round (tools/inbox/sign.test.mjs reads the same list).
    #[test]
    fn the_ranges_this_app_reads_are_those_the_signing_tool_takes() {
        let cases: serde_json::Value =
            serde_json::from_str(include_str!("../../../../tools/inbox/app-ranges.json")).expect("JSON");
        let list = |k: &str| -> Vec<String> {
            cases[k].as_array().expect(k).iter().map(|v| v.as_str().expect("a text").to_string()).collect()
        };
        let (read, refused) = (list("read"), list("refused"));
        assert!(read.len() > 10 && refused.len() > 10);
        // doc.rs trims the range before it gets here.
        for r in read {
            assert!(parse_range(r.trim()).is_some(), "reads {r:?}");
        }
        for r in refused {
            assert!(parse_range(r.trim()).is_none(), "refuses {r:?}");
            assert!(!app_matches(r.trim(), "1.4.0"), "{r:?} matches nothing");
        }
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
