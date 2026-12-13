//! The signed document everyone downloads (plan Konu 2.5a, C2): kill
//! switches that pause one feature's writes on some keyboards, and the
//! lowest version still supported. It can only turn things off: nothing in
//! it can turn a write on.
//!
//! The document is signed offline (tools/inbox/sign.mjs, ECDSA P-256); the
//! app checks the signature with the public key below, through Windows' own
//! cryptography, keeps the newest valid document in its folder, and never
//! takes one older than the one it has. Fetched a little after start and
//! every 12 hours, whatever the usage data switch says: the request carries
//! nothing about the user, and the app filters the document itself.

use kb_features::FeatureId;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::RwLock;

/// tools/inbox/sign.mjs `pubkey` (SPKI, base64).
const PUBLIC_KEY: &str = "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAELZxveQD8k9NTZaMdejbnIn3u0elwZqMidrrd1lXRKB+tLFoXybktOMzsQAgWjN/WTDVC5e6z9qr8z+wuF9z5Hw==";
const FILE: &str = "inbox.json";

/// One pause: a feature's writes, on some models and firmware, until a time.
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

/// Check `body` against `sig` with `public_key` and read it.
fn verify_with(public_key: &str, body: &str, sig: &str) -> Result<Doc, String> {
    check_signature(public_key, body, sig)?;
    let doc: Doc = serde_json::from_str(body).map_err(|e| e.to_string())?;
    if doc.v != 1 || parse_time(&doc.issued).is_none() {
        return Err("unknown document".into());
    }
    Ok(doc)
}

/// Take a document fetched from the Worker: kept if the signature holds
/// and it isn't older than the one already kept.
pub fn accept(dir: Option<&Path>, body: &str, sig: &str) -> Result<bool, String> {
    let doc = verify_with(PUBLIC_KEY, body, sig)?;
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
    p.feature == feature.as_str()
        && (p.models.is_empty() || p.models.iter().any(|m| m == model))
        && (p.firmware.is_empty() || p.firmware.iter().any(|f| f == firmware))
        && p.until.as_deref().is_none_or(|u| parse_time(u).is_some_and(|u| now < u))
}

/// Whether the document pauses `feature`'s writes on this keyboard now.
pub fn paused(feature: FeatureId, model: &str, firmware: &str) -> bool {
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

/// Fetch the document 20 seconds after start, then every 12 hours.
pub fn spawn_fetch(dir: Option<PathBuf>) {
    let spawned = std::thread::Builder::new().name("inbox".into()).spawn(move || {
        if let Some(d) = &dir {
            load(d);
            crate::recognition::load(d);
        }
        std::thread::sleep(std::time::Duration::from_secs(20));
        loop {
            crate::recognition::fetch(dir.as_deref());
            match crate::usage::client::get("/v1/inbox") {
                Ok(r) if r.status == 200 => match serde_json::from_str::<Signed>(&r.body) {
                    Ok(s) => {
                        if let Err(e) = accept(dir.as_deref(), &s.body, &s.sig) {
                            tracing::warn!("inbox document refused: {e}");
                        }
                    }
                    Err(e) => tracing::warn!("inbox document unreadable: {e}"),
                },
                Ok(r) => tracing::debug!(status = r.status, "inbox: no document"),
                Err(e) => tracing::debug!("inbox: not fetched ({e})"),
            }
            std::thread::sleep(std::time::Duration::from_secs(12 * 3600));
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

    // A throwaway key made only for these tests (not the real one).
    const TEST_KEY: &str = "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEaUv5LTD17+mRUwuAKlY1RcK2rIJbyC65r7uwGkjvBBWQVj09td8oOYQ7zb5w1RyfRmSboV2tHplSA0CL2T+7kQ==";
    const TEST_BODY: &str = r#"{"v":1,"issued":"2026-12-13T02:00:00Z","minVersion":"1.4.0","pause":[{"feature":"screen.picture","models":["ajazz-ak980-pro"],"firmware":["1.06"],"until":"2099-01-01T00:00:00Z"}]}"#;
    const TEST_SIG: &str = "dlEiS6TJ3OcEz5ai3je2ArXkhaXuoUsROtjlJRr4uJeG6gJQRSboI3GmhlGy7PAvYielZZmu9JewFlo2mq/zkA==";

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
}
