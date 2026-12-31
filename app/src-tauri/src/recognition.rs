//! "What AJAZZ says" between releases (plan Konu 3.5, C3): a newer copy of
//! the recognition table (kb_devices::recognition), signed offline with
//! Keymotion's key (tools/inbox/sign.mjs `sign --name recognition`) and
//! served by the Worker at `/v1/recognition`. Laid over the table built
//! into this version; recognition only, so a copy can never open a write.
//! Fetched with the notice list (remote.rs), kept in the app's folder, and
//! never replaced by an older copy. It must say it is the recognition table
//! (`"kind": "recognition"`) and hold none of the notice list's fields
//! (remote.rs `check_kind`): the notice list is signed with the same key.

use kb_devices::recognition::Recognition;
use serde::Deserialize;
use std::path::Path;
use std::sync::RwLock;

const FILE: &str = "recognition.json";

/// The signed document: the table's fields, a version and when it was made.
/// Its kind is checked first (remote.rs `check_kind`); a field this version
/// doesn't know is left out, so a newer copy still reads here.
#[derive(Debug, Clone, Deserialize)]
struct Doc {
    v: u8,
    issued: String,
    #[serde(flatten)]
    table: Recognition,
}

/// The newer copy taken, and when it was issued.
static NEWER: RwLock<Option<(jiff::Timestamp, Recognition)>> = RwLock::new(None);

fn read(body: &str) -> Result<(jiff::Timestamp, Recognition), String> {
    crate::remote::check_kind(body, crate::remote::KIND_RECOGNITION)?;
    let doc: Doc = serde_json::from_str(body).map_err(|e| e.to_string())?;
    let issued = doc.issued.parse::<jiff::Timestamp>().map_err(|e| e.to_string())?;
    if doc.v != 1 {
        return Err("unknown document".into());
    }
    Ok((issued, doc.table))
}

/// Take a copy whose signature holds, that is the recognition table and
/// that isn't older than the one kept. Whether it was taken; refused, the
/// one kept stays.
fn take(
    dir: Option<&Path>,
    body: &str,
    sig: &str,
    check: impl Fn(&str, &str) -> Result<(), String>,
) -> Result<bool, String> {
    check(body, sig)?;
    let (issued, table) = read(body)?;
    let mut newer = NEWER.write().map_err(|e| e.to_string())?;
    if newer.as_ref().is_some_and(|(at, _)| *at >= issued) {
        return Ok(false);
    }
    if let Some(d) = dir {
        let text = serde_json::to_string(&crate::remote::SignedText { body: body.into(), sig: sig.into() })
            .expect("plain data");
        if let Err(e) = std::fs::write(d.join(FILE), text) {
            tracing::warn!("recognition table not saved: {e}");
        }
    }
    tracing::info!(%issued, keyboards = table.usb.len(), "recognition: newer table taken");
    *newer = Some((issued, table));
    Ok(true)
}

/// The copy kept from an earlier run (checked again).
pub fn load(dir: &Path) {
    let Ok(text) = std::fs::read_to_string(dir.join(FILE)) else { return };
    let Ok(s) = serde_json::from_str::<crate::remote::SignedText>(&text) else { return };
    if let Err(e) = take(None, &s.body, &s.sig, crate::remote::signed_by_keymotion) {
        tracing::warn!("recognition table kept on disk refused: {e}");
    }
}

/// Ask the Worker for a newer copy (remote.rs runs this with the notice
/// list). A 404 is no copy yet. Whether it failed in a way worth trying
/// again soon: offline, or the Worker failed (5xx).
pub fn fetch(dir: Option<&Path>) -> bool {
    match crate::usage::client::get("/v1/recognition") {
        Ok(r) if r.status == 200 => match serde_json::from_str::<crate::remote::SignedText>(&r.body) {
            Ok(s) => {
                if let Err(e) = take(dir, &s.body, &s.sig, crate::remote::signed_by_keymotion) {
                    tracing::warn!("recognition table refused: {e}");
                }
            }
            Err(e) => tracing::warn!("recognition table unreadable: {e}"),
        },
        Ok(r) => {
            tracing::debug!(status = r.status, "recognition: no newer table");
            return r.status >= 500;
        }
        Err(e) => {
            tracing::debug!("recognition: not fetched ({e})");
            return true;
        }
    }
    false
}

/// The table to use now: the built-in one, with the newer copy over it.
pub fn current() -> Recognition {
    let base = Recognition::embedded();
    match NEWER.read().ok().as_deref() {
        Some(Some((_, newer))) => base.merged(newer),
        _ => base.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signed_copy_is_read_and_an_older_one_refused() {
        let body = r#"{"v":1,"kind":"recognition","issued":"2026-12-13T10:00:00Z","usb":[{"vid":3141,"pid":34952,"name":"AK999","family":"aa"}],"codes":[{"code":200,"name":"AK999"}]}"#;
        let ok = |_: &str, _: &str| Ok(());
        assert!(take(None, body, "sig", ok).unwrap());
        let t = current();
        assert_eq!(t.usb(0x0C45, 0x8888, Some("x")).map(|e| e.name.as_str()), Some("AK999"));
        assert_eq!(t.code(200), Some("AK999"));
        assert_eq!(t.code(18), Some("MK87"), "the built-in table stays under it");
        let older = body.replace("2026-12-13T10", "2026-12-12T10");
        assert!(!take(None, &older, "sig", ok).unwrap(), "older: not taken");
        let bad = |_: &str, _: &str| Err("signature does not match".to_string());
        assert!(take(None, &body.replace("10:00", "11:00"), "sig", bad).is_err());
        assert!(take(None, r#"{"v":2,"kind":"recognition","issued":"2026-12-14T00:00:00Z"}"#, "sig", ok).is_err());
        // Newer and signed, but the notice list, a copy that names no kind,
        // or one holding the notice list's fields: refused, and the copy
        // taken stays.
        for refused in [
            r#"{"v":1,"kind":"inbox","issued":"2026-12-14T00:00:00Z","minVersion":null,"pause":[]}"#,
            r#"{"v":1,"issued":"2026-12-14T00:00:00Z","usb":[]}"#,
            r#"{"v":1,"kind":"recognition","issued":"2026-12-14T00:00:00Z","usb":[],"pause":[]}"#,
            r#"{"v":1,"kind":"recognition","issued":"2026-12-14T00:00:00Z","minVersion":"1.4.0"}"#,
        ] {
            assert!(take(None, refused, "sig", ok).is_err(), "{refused}");
        }
        assert_eq!(current().code(200), Some("AK999"), "the copy taken stays");
        // A field a later version adds is left out: the copy is taken.
        let later = r#"{"v":1,"kind":"recognition","issued":"2026-12-15T00:00:00Z","receivers":[1],"codes":[{"code":201,"name":"AK998"}]}"#;
        assert!(take(None, later, "sig", ok).unwrap());
        assert_eq!(current().code(201), Some("AK998"));
        // Leave nothing behind for other tests.
        *NEWER.write().unwrap() = None;
    }
}
