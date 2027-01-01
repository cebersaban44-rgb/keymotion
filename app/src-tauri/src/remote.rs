//! The signed document everyone downloads (plan Konu 2.5a, C2): kill
//! switches that pause one feature's writes on some keyboards, and the
//! lowest version still supported. It can only turn things off: nothing in
//! it can turn a write on.
//!
//! The document is signed offline (tools/inbox/sign.mjs, ECDSA P-256); the
//! app checks the signature with the public key below, through Windows' own
//! cryptography, keeps the newest valid document in its folder, and never
//! takes one older than the one it has. Fetched a little after start and
//! every 12 hours (sooner again after a failure, as the message list),
//! whatever the usage data switch says: the request carries nothing about
//! the user, and the app filters the document itself.
//!
//! The recognition table (recognition.rs) and the message list (messages/)
//! are signed with the same key, so every signed document says which one it
//! is (`"kind"`, written by sign.mjs from `--name`): one of another kind, of
//! none, or holding another kind's fields is refused like a bad signature. A
//! recognition table or a message list taken for this document would read
//! as one with no pause, and lift every pause.

use kb_features::FeatureId;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::RwLock;

/// tools/inbox/sign.mjs `pubkey` (SPKI, base64).
pub(crate) const PUBLIC_KEY: &str = "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAELZxveQD8k9NTZaMdejbnIn3u0elwZqMidrrd1lXRKB+tLFoXybktOMzsQAgWjN/WTDVC5e6z9qr8z+wuF9z5Hw==";
const FILE: &str = "inbox.json";
const FIRST_FETCH_AFTER: std::time::Duration = std::time::Duration::from_secs(20);
const FETCH_EVERY: std::time::Duration = std::time::Duration::from_secs(12 * 3600);

/// The `kind` of the notice list, of the recognition table and of the
/// message list.
pub(crate) const KIND_INBOX: &str = "inbox";
pub(crate) const KIND_RECOGNITION: &str = "recognition";
pub(crate) const KIND_MESSAGES: &str = "messages";
/// The top-level fields only one kind holds (sign.mjs `FIELDS`): a document
/// holding another kind's is refused.
const KIND_FIELDS: [(&str, &[&str]); 3] = [
    (KIND_INBOX, &["pause", "minVersion"]),
    (KIND_RECOGNITION, &["usb", "codes", "makers"]),
    (KIND_MESSAGES, &["messages"]),
];

/// One pause: a feature's writes, on some models and firmware, until a time.
/// A field this version doesn't know is left out rather than refused: each
/// one could only narrow the pause, so without it the pause covers more,
/// never less, and the document's other pauses still hold.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pause {
    pub feature: String,
    /// Model ids; empty is every model.
    #[serde(default)]
    pub models: Vec<String>,
    /// Firmware as people read it (`1.06`); empty is every firmware.
    #[serde(default)]
    pub firmware: Vec<String>,
    /// RFC 3339; none is until a later document lifts it.
    #[serde(default)]
    pub until: Option<String>,
}

/// The notice list, once [`check_kind`] found it is one. A field it doesn't
/// name (`kind`, or one a later version adds) is left out, so a newer
/// document still reads here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Doc {
    pub v: u8,
    /// RFC 3339: a document older than the one kept is refused.
    pub issued: String,
    #[serde(default)]
    pub min_version: Option<String>,
    #[serde(default)]
    pub pause: Vec<Pause>,
}

/// The document as stored: its text exactly as signed, and the signature.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Signed {
    body: String,
    sig: String,
}

static CURRENT: RwLock<Option<Doc>> = RwLock::new(None);

fn parse_time(s: &str) -> Option<jiff::Timestamp> {
    s.parse::<jiff::Timestamp>().ok()
}

/// Whether `sig` is `public_key`'s signature of `body`.
pub(crate) fn check_signature(public_key: &str, body: &str, sig: &str) -> Result<(), String> {
    use base64::engine::general_purpose::STANDARD;
    use base64::Engine as _;
    let key = STANDARD.decode(public_key).map_err(|e| e.to_string())?;
    let sig = STANDARD.decode(sig).map_err(|_| "signature not base64".to_string())?;
    if !sys::verify(&key, body.as_bytes(), &sig)? {
        return Err("signature does not match".into());
    }
    Ok(())
}

/// Whether `sig` is Keymotion's signature of `body` (every document the
/// Worker serves for the app to act on is signed with the same key).
pub(crate) fn signed_by_keymotion(body: &str, sig: &str) -> Result<(), String> {
    check_signature(PUBLIC_KEY, body, sig)
}

/// The document as the Worker serves it, and as it is kept: its text
/// exactly as signed, and the signature.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct SignedText {
    pub body: String,
    pub sig: String,
}

/// Whether a signed document is of kind `want`: it says so (sign.mjs writes
/// `"kind"` from `--name`) and holds none of another kind's fields.
/// Checked before anything else is read from it. Other fields are the
/// reader's, which leaves out what it doesn't know.
pub(crate) fn check_kind(body: &str, want: &str) -> Result<(), String> {
    use serde_json::Value;
    let head: serde_json::Map<String, Value> = serde_json::from_str(body).map_err(|e| e.to_string())?;
    match head.get("kind") {
        Some(Value::String(k)) if k == want => {}
        None | Some(Value::Null) => return Err(format!("a document that names no kind, not \"{want}\"")),
        Some(k) => return Err(format!("a document of kind {k}, not \"{want}\"")),
    }
    let foreign = KIND_FIELDS.iter().filter(|(kind, _)| *kind != want).flat_map(|(_, fields)| fields.iter());
    match foreign.into_iter().find(|f| head.contains_key(**f)) {
        Some(f) => Err(format!("a \"{want}\" document holding \"{f}\", a field of another kind")),
        None => Ok(()),
    }
}

/// Read a signed notice list (the signature already checked).
fn read(body: &str) -> Result<Doc, String> {
    check_kind(body, KIND_INBOX)?;
    let doc: Doc = serde_json::from_str(body).map_err(|e| e.to_string())?;
    if doc.v != 1 || parse_time(&doc.issued).is_none() {
        return Err("unknown document".into());
    }
    Ok(doc)
}

/// Check `body` against `sig` with `public_key` and read it.
fn verify_with(public_key: &str, body: &str, sig: &str) -> Result<Doc, String> {
    check_signature(public_key, body, sig)?;
    read(body)
}

/// Take a document fetched from the Worker: kept if the signature holds,
/// it is the notice list, and it isn't older than the one already kept.
/// Refused, the one kept stays (and every pause in it).
pub fn accept(dir: Option<&Path>, body: &str, sig: &str) -> Result<bool, String> {
    accept_with(PUBLIC_KEY, dir, body, sig)
}

fn accept_with(public_key: &str, dir: Option<&Path>, body: &str, sig: &str) -> Result<bool, String> {
    let doc = verify_with(public_key, body, sig)?;
    let mut current = CURRENT.write().map_err(|e| e.to_string())?;
    let newer = current.as_ref().is_none_or(|c| parse_time(&doc.issued) > parse_time(&c.issued));
    if !newer {
        return Ok(false);
    }
    if let Some(d) = dir {
        let text = serde_json::to_string(&Signed { body: body.into(), sig: sig.into() }).expect("plain data");
        if let Err(e) = std::fs::write(d.join(FILE), text) {
            tracing::warn!("inbox document not saved: {e}");
        }
    }
    tracing::info!(issued = %doc.issued, pauses = doc.pause.len(), min_version = ?doc.min_version, "inbox: document taken");
    *current = Some(doc);
    Ok(true)
}

/// The document kept from an earlier run (checked again).
pub fn load(dir: &Path) {
    let Ok(text) = std::fs::read_to_string(dir.join(FILE)) else { return };
    let Ok(s) = serde_json::from_str::<Signed>(&text) else { return };
    match verify_with(PUBLIC_KEY, &s.body, &s.sig) {
        Ok(doc) => {
            if let Ok(mut c) = CURRENT.write() {
                *c = Some(doc);
            }
        }
        Err(e) => tracing::warn!("inbox document kept on disk refused: {e}"),
    }
}

fn matches(p: &Pause, feature: FeatureId, model: &str, firmware: &str, now: jiff::Timestamp) -> bool {
    // A pause for a keyboard known by its command family alone holds for
    // what the keyboard became when a list described it.
    let names = |m: &String| m == model || kb_devices::family::became(m, model);
    p.feature == feature.as_str()
        && (p.models.is_empty() || p.models.iter().any(names))
        && (p.firmware.is_empty() || p.firmware.iter().any(|f| f == firmware))
        && p.until.as_deref().is_none_or(|u| parse_time(u).is_some_and(|u| now < u))
}

#[cfg(test)]
thread_local! {
    /// A feature a test pauses on every keyboard: the document itself is
    /// shared by all tests.
    pub(crate) static PAUSED: std::cell::Cell<Option<FeatureId>> = const { std::cell::Cell::new(None) };
}

/// Whether the document pauses `feature`'s writes on this keyboard now.
pub fn paused(feature: FeatureId, model: &str, firmware: &str) -> bool {
    #[cfg(test)]
    if PAUSED.get() == Some(feature) {
        return true;
    }
    let now = jiff::Timestamp::now();
    CURRENT
        .read()
        .ok()
        .and_then(|c| c.as_ref().map(|d| d.pause.iter().any(|p| matches(p, feature, model, firmware, now))))
        .unwrap_or(false)
}

/// The lowest version still supported, when this one is older.
pub fn update_needed(version: &str) -> Option<String> {
    let min = CURRENT.read().ok()?.as_ref()?.min_version.clone()?;
    let (have, need) = (semver::Version::parse(version).ok()?, semver::Version::parse(&min).ok()?);
    (have < need).then_some(min)
}

/// Fetch the document once. Whether it failed in a way worth trying again
/// soon: offline, or the Worker failed (5xx).
fn fetch(dir: Option<&Path>) -> bool {
    match crate::usage::client::get("/v1/inbox") {
        Ok(r) if r.status == 200 => {
            match serde_json::from_str::<Signed>(&r.body) {
                Ok(s) => {
                    if let Err(e) = accept(dir, &s.body, &s.sig) {
                        tracing::warn!("inbox document refused: {e}");
                    }
                }
                Err(e) => tracing::warn!("inbox document unreadable: {e}"),
            }
            false
        }
        Ok(r) => {
            tracing::debug!(status = r.status, "inbox: no document");
            r.status >= 500
        }
        Err(e) => {
            tracing::debug!("inbox: not fetched ({e})");
            true
        }
    }
}

/// Fetch the document and the recognition table [`FIRST_FETCH_AFTER`] the
/// start, then every [`FETCH_EVERY`], sooner again after a failure: a pause
/// or "no longer supported" must not wait half a day for a network that came
/// a minute late. `fetched` runs after each try.
pub fn spawn_fetch(dir: Option<PathBuf>, fetched: impl Fn() + Send + 'static) {
    let spawned = std::thread::Builder::new().name("inbox".into()).spawn(move || {
        if let Some(d) = &dir {
            load(d);
            crate::recognition::load(d);
        }
        std::thread::sleep(FIRST_FETCH_AFTER);
        let mut retry = crate::messages::Retry::default();
        loop {
            let table_failed = crate::recognition::fetch(dir.as_deref());
            let failed = fetch(dir.as_deref()) || table_failed;
            fetched();
            std::thread::sleep(retry.after(failed, FETCH_EVERY));
        }
    });
    if let Err(e) = spawned {
        tracing::warn!("inbox thread not started: {e}");
    }
}

#[cfg(windows)]
mod sys {
    use windows::Security::Cryptography::Core::{
        AsymmetricAlgorithmNames, AsymmetricKeyAlgorithmProvider, CryptographicEngine, CryptographicPublicKeyBlobType,
    };
    use windows::Security::Cryptography::CryptographicBuffer;

    /// ECDSA P-256 with SHA-256; `sig` is r‖s (64 bytes), `key` SPKI DER.
    pub fn verify(key: &[u8], data: &[u8], sig: &[u8]) -> Result<bool, String> {
        let e = |e: windows::core::Error| e.message().to_string();
        let name = AsymmetricAlgorithmNames::EcdsaP256Sha256().map_err(e)?;
        let provider = AsymmetricKeyAlgorithmProvider::OpenAlgorithm(&name).map_err(e)?;
        let key = provider
            .ImportPublicKeyWithBlobType(
                &CryptographicBuffer::CreateFromByteArray(key).map_err(e)?,
                CryptographicPublicKeyBlobType::X509SubjectPublicKeyInfo,
            )
            .map_err(e)?;
        let data = CryptographicBuffer::CreateFromByteArray(data).map_err(e)?;
        let sig = CryptographicBuffer::CreateFromByteArray(sig).map_err(e)?;
        Ok(CryptographicEngine::VerifySignature(&key, &data, &sig).unwrap_or(false))
    }
}

#[cfg(not(windows))]
mod sys {
    pub fn verify(_key: &[u8], _data: &[u8], _sig: &[u8]) -> Result<bool, String> {
        Err("no signature check on this system".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A throwaway key made only for these tests (not the real one), and
    // documents signed with it.
    const TEST_KEY: &str = "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEKvlauZ4SpftkK+ocWmk7P9bzQxWrhMRqsrHljw2sXjHzu6ZSA8fXiwCamV4QHT1R+F9yX/fmjm5M9cee9Gc+XQ==";
    const TEST_BODY: &str = r#"{"v":1,"kind":"inbox","issued":"2026-12-13T02:00:00Z","minVersion":"1.4.0","pause":[{"feature":"screen.picture","models":["ajazz-ak980-pro"],"firmware":["1.06"],"until":"2099-01-01T00:00:00Z"}]}"#;
    const TEST_SIG: &str = "ILITLSl/FJ43c8/bC/R5xUs32u66GN94ubQ+16ghnW445F+MBc224UWkXEvdVANzU6kGvHE32STl7GY61xfrQA==";
    /// A pause on a keyboard no other test uses (the document is global).
    const PAUSE_BODY: &str = r#"{"v":1,"kind":"inbox","issued":"2026-12-13T03:00:00Z","minVersion":null,"pause":[{"feature":"screen.picture","models":["test-only-keyboard"]}]}"#;
    const PAUSE_SIG: &str = "FtBjuhiRDw2NpDYbsswMoTUDY0qX1wnMZckCPx0pGnkBGImZsH0zCd5UyvC4+xlVrDw0cAzmfVNgEjzvNGwRXQ==";
    /// The recognition table, signed with the same key and newer.
    const RECOGNITION_BODY: &str = r#"{"v":1,"kind":"recognition","issued":"2026-12-13T04:00:00Z","usb":[{"vid":3141,"pid":34952,"name":"AK999","family":"aa"}],"codes":[]}"#;
    const RECOGNITION_SIG: &str =
        "pY4iqMpXKqBxGPT68+Hf4Gj2LZsBPyBPNnLgfwfHBliOIMQTC/7hbBcUdAFFKBKfSP9Yewi0J0V4damMlPEyfg==";
    /// A document as signed before kinds: no pause, newer.
    const KINDLESS_BODY: &str = r#"{"v":1,"issued":"2026-12-13T05:00:00Z","pause":[]}"#;
    const KINDLESS_SIG: &str =
        "I7fBMUDwX0D5EEMBwyY/5vzGhExr7nv1zDLwSXwLlr1JK8ffW1T4ayIBfedajbpmKdMn+QrjiXi27u8QZHLZdQ==";

    #[test]
    fn a_signed_document_reads_and_a_changed_one_does_not() {
        let doc = verify_with(TEST_KEY, TEST_BODY, TEST_SIG).expect("valid");
        assert_eq!(doc.min_version.as_deref(), Some("1.4.0"));
        assert_eq!(doc.pause[0].feature, "screen.picture");
        let changed = TEST_BODY.replace("screen.picture", "screen.live");
        assert!(verify_with(TEST_KEY, &changed, TEST_SIG).is_err(), "one changed word breaks it");
        assert!(verify_with(PUBLIC_KEY, TEST_BODY, TEST_SIG).is_err(), "another key's signature is refused");
        assert!(verify_with(TEST_KEY, TEST_BODY, "not base64!").is_err());
    }

    #[test]
    fn only_a_document_of_the_inbox_kind_is_read_as_the_notice_list() {
        // Signed with the right key, but another kind, or none.
        let e = verify_with(TEST_KEY, RECOGNITION_BODY, RECOGNITION_SIG).unwrap_err();
        assert!(e.contains("\"recognition\""), "{e}");
        let e = verify_with(TEST_KEY, KINDLESS_BODY, KINDLESS_SIG).unwrap_err();
        assert!(e.contains("names no kind"), "{e}");
        // The same checks without a signature.
        for body in [
            r#"{"v":1,"kind":"Inbox","issued":"2026-12-13T02:00:00Z"}"#,
            r#"{"v":1,"kind":null,"issued":"2026-12-13T02:00:00Z"}"#,
            r#"{"v":1,"kind":["inbox"],"issued":"2026-12-13T02:00:00Z"}"#,
            // Its own kind, but holding the recognition table's fields.
            r#"{"v":1,"kind":"inbox","issued":"2026-12-13T02:00:00Z","usb":[]}"#,
            r#"{"v":1,"kind":"inbox","issued":"2026-12-13T02:00:00Z","pause":[],"codes":[]}"#,
            r#"{"v":1,"kind":"inbox","issued":"2026-12-13T02:00:00Z","makers":null}"#,
            // ... or the message list's.
            r#"{"v":1,"kind":"inbox","issued":"2026-12-13T02:00:00Z","messages":[]}"#,
            r#"{"v":1,"kind":"messages","issued":"2026-12-13T02:00:00Z","messages":[]}"#,
            r#"{"v":2,"kind":"inbox","issued":"2026-12-13T02:00:00Z"}"#,
        ] {
            assert!(read(body).is_err(), "{body}");
        }
        // A field a later version adds is left out: the rest still holds.
        let doc = read(
            r#"{"v":1,"kind":"inbox","issued":"2026-12-13T02:00:00Z","message":"hi","pause":[{"feature":"keymap"}]}"#,
        )
        .expect("an unknown field");
        assert_eq!(doc.pause[0].feature, "keymap");
        let doc =
            read(r#"{"v":1,"kind":"inbox","issued":"2026-12-13T02:00:00Z"}"#).expect("the least a notice list holds");
        assert!(doc.pause.is_empty() && doc.min_version.is_none());
        // A pause's own fields: one this version doesn't know is left out.
        let doc =
            read(r#"{"v":1,"kind":"inbox","issued":"2026-12-13T02:00:00Z","pause":[{"feature":"keymap","later":1}]}"#)
                .expect("an unknown pause field");
        assert_eq!(doc.pause[0].feature, "keymap");
    }

    #[test]
    fn a_refused_document_keeps_the_last_one_and_its_pauses() {
        let paused_here = || paused(FeatureId::ScreenPicture, "test-only-keyboard", "1.06");
        assert!(accept_with(TEST_KEY, None, PAUSE_BODY, PAUSE_SIG).unwrap());
        assert!(paused_here());
        // Newer, signed with the same key, and with no pause: refused, and
        // the pause stays.
        assert!(accept_with(TEST_KEY, None, RECOGNITION_BODY, RECOGNITION_SIG).is_err());
        assert!(accept_with(TEST_KEY, None, KINDLESS_BODY, KINDLESS_SIG).is_err());
        assert!(paused_here(), "no pause lifted");
        assert_eq!(CURRENT.read().unwrap().as_ref().map(|d| d.issued.as_str()), Some("2026-12-13T03:00:00Z"));
        // Leave nothing behind for other tests.
        *CURRENT.write().unwrap() = None;
    }

    /// By hand: `cargo test -p keymotion live_staging_inbox -- --ignored`.
    /// The staging Worker's document, checked with the real public key.
    #[test]
    #[ignore = "talks to the staging Worker over the internet"]
    fn live_staging_inbox() {
        let r = crate::usage::client::get("/v1/inbox").expect("reached the Worker");
        assert_eq!(r.status, 200, "{}", r.body);
        let s: Signed = serde_json::from_str(&r.body).unwrap();
        let doc = verify_with(PUBLIC_KEY, &s.body, &s.sig).expect("signed with the real key");
        assert_eq!(doc.v, 1);
    }

    #[test]
    fn a_pause_matches_its_feature_model_firmware_and_time() {
        let doc: Doc = serde_json::from_str(TEST_BODY).unwrap();
        let p = &doc.pause[0];
        let now = jiff::Timestamp::now();
        assert!(matches(p, FeatureId::ScreenPicture, "ajazz-ak980-pro", "1.06", now));
        assert!(!matches(p, FeatureId::ScreenLive, "ajazz-ak980-pro", "1.06", now), "another feature");
        assert!(!matches(p, FeatureId::ScreenPicture, "ajazz-ak980-v2-pro", "1.06", now), "another model");
        assert!(!matches(p, FeatureId::ScreenPicture, "ajazz-ak980-pro", "1.07", now), "another firmware");
        let later = "2100-01-01T00:00:00Z".parse().unwrap();
        assert!(!matches(p, FeatureId::ScreenPicture, "ajazz-ak980-pro", "1.06", later), "over");
        let every = Pause { feature: "keymap".into(), models: vec![], firmware: vec![], until: None };
        assert!(matches(&every, FeatureId::Keymap, "any", "9.99", now));
    }

    #[test]
    fn a_pause_holds_when_the_keyboard_gets_a_name_of_its_own() {
        let now = jiff::Timestamp::now();
        let on = |id: &str| Pause {
            feature: "lighting.effect".into(),
            models: vec![id.into()],
            firmware: vec!["1.09".into()],
            until: None,
        };
        let held = |p: &Pause, model: &str, firmware: &str| matches(p, FeatureId::LightingEffect, model, firmware, now);
        // The AULA S75 Pro, by its command family alone until 1.4.1.
        let old = on("family-0c45-800a-aula-s75pro");
        assert!(held(&old, "family-0c45-800a-aula-s75pro", "1.09"));
        assert!(held(&old, "board-aula-s75pro", "1.09"));
        assert!(!held(&old, "board-aula-s75pro", "1.10"), "another firmware");
        assert!(!held(&old, "board-aula-s75pro-aa", "1.09") && !held(&old, "aula-f75-max", "1.09"));
        // One name for several: each of them is held.
        let several = on("family-05ac-024f-gaming-keyboard");
        let picks = kb_devices::choices::of(0x05AC, 0x024F, Some("Gaming Keyboard"), |page| page == 0xFF13);
        assert!(picks.len() > 1 && picks.iter().all(|m| held(&several, &m.id, "1.09")));
        // The new name says nothing about a keyboard still on the old one.
        assert!(!held(&on("board-aula-s75pro"), "family-0c45-800a-aula-s75pro", "1.09"));
    }
}
