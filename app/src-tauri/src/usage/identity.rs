//! The device number and the inbox key (plan: Konu 2, identity).
//!
//! - The device number is a one-way HMAC-SHA256 of Windows' own install id
//!   (`MachineGuid`, made once when Windows is installed), or, where that
//!   cannot be read, of a random seed kept in the app's folder.
//! - The inbox key is random, made on this PC for this Windows user and
//!   kept sealed with Windows' data protection (DPAPI). It is not derived
//!   from the install id, which other programs can read.
//!
//! - The **device number** `KM-XXXX-XXXX` is shown to the user (Settings ›
//!   About, at the top of every report) and goes with events and reports.
//!   The same on this PC whether Keymotion came from GitHub or the Store,
//!   after uninstalling and reinstalling, after updates; only reinstalling
//!   Windows changes it. It names the PC, not the person.
//! - The **inbox key** is never shown. A report carries its SHA-256, and only
//!   the key itself reads the replies or deletes the reports, so neither a
//!   device number seen in a screenshot nor the install id lets anyone else
//!   in. Another Windows user on the same PC has a key of their own.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use sha2::{Digest, Sha256};
use std::path::Path;

const DEVICE_LABEL: &[u8] = b"keymotion device number v1";
const INBOX_LABEL: &[u8] = b"keymotion inbox key v1";
const SEED_FILE: &str = "device-seed";
const INBOX_KEY_FILE: &str = "inbox-key";
const INBOX_ENTROPY: &[u8] = b"keymotion inbox key";

/// Crockford's base32 alphabet: no I, L, O or U, so the number reads aloud
/// and copies by hand without mix-ups.
const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Where the secret came from (diagnostics).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Windows' install id.
    Windows,
    /// The random seed in the app's folder.
    Seed,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Identity {
    /// `KM-XXXX-XXXX`.
    pub number: String,
    /// 43 characters, base64url; never shown, never logged.
    pub inbox_key: String,
    pub source: Source,
}

impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Identity").field("number", &self.number).field("source", &self.source).finish_non_exhaustive()
    }
}

impl Identity {
    pub fn from_secret(secret: &[u8], source: Source) -> Self {
        let number = device_number(&hmac_sha256(DEVICE_LABEL, secret));
        let inbox_key = URL_SAFE_NO_PAD.encode(hmac_sha256(INBOX_LABEL, secret));
        Identity { number, inbox_key, source }
    }

    /// SHA-256 of the inbox key, hex: what reports carry.
    pub fn inbox_hash(&self) -> String {
        Sha256::digest(self.inbox_key.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// This PC's identity: the number from Windows' install id (else from the
/// seed in `config_dir`), the inbox key from this user's sealed random key.
pub fn load(config_dir: &Path) -> Identity {
    let mut id = match machine_guid() {
        Some(guid) => Identity::from_secret(guid.trim().to_ascii_lowercase().as_bytes(), Source::Windows),
        None => Identity::from_secret(&seed(config_dir), Source::Seed),
    };
    id.inbox_key = inbox_key(config_dir);
    id
}

/// This PC's identity as it was kept, nothing made or written; `None` when
/// a part of it is missing or can't be opened. Without the kept inbox key
/// there is no reply to read anyway (the look at sign-in, look.rs).
pub fn kept(config_dir: &Path) -> Option<Identity> {
    let mut id = match machine_guid() {
        Some(guid) => Identity::from_secret(guid.trim().to_ascii_lowercase().as_bytes(), Source::Windows),
        None => Identity::from_secret(&kept_seed(config_dir)?, Source::Seed),
    };
    id.inbox_key = kept_inbox_key(config_dir)?;
    Some(id)
}

/// The identity where the app has no folder to keep anything in: nothing two
/// computers share. Without Windows' install id it lasts for this run.
pub fn without_folder() -> Identity {
    let mut id = match machine_guid() {
        Some(guid) => Identity::from_secret(guid.trim().to_ascii_lowercase().as_bytes(), Source::Windows),
        None => Identity::from_secret(&random32(), Source::Seed),
    };
    id.inbox_key = URL_SAFE_NO_PAD.encode(random32());
    id
}

fn random32() -> Vec<u8> {
    let mut bytes = vec![0u8; 32];
    if getrandom::fill(&mut bytes).is_err() {
        // No randomness from the system: the time is still unique enough.
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
        bytes = Sha256::digest(t.to_le_bytes()).to_vec();
    }
    bytes
}

/// The inbox key: read and unsealed, or made and sealed for this user. A
/// key that can't be kept still works for this run (replies to this run's
/// reports then can't be read after a restart).
fn inbox_key(config_dir: &Path) -> String {
    let path = config_dir.join(INBOX_KEY_FILE);
    if let Some(key) = kept_inbox_key(config_dir) {
        return key;
    }
    let key = random32();
    let sealed = if kb_winsys::secret::AVAILABLE {
        kb_winsys::secret::protect(&key, INBOX_ENTROPY).ok()
    } else {
        Some(key.clone())
    };
    let _ = std::fs::create_dir_all(config_dir);
    match sealed.map(|s| std::fs::write(&path, s)) {
        Some(Ok(())) => {}
        Some(Err(e)) => tracing::warn!("inbox key not saved: {e}"),
        None => tracing::warn!("inbox key not sealed"),
    }
    URL_SAFE_NO_PAD.encode(key)
}

/// The inbox key kept for this user; `None` when there is none, or Windows
/// can't open it.
fn kept_inbox_key(config_dir: &Path) -> Option<String> {
    let sealed = std::fs::read(config_dir.join(INBOX_KEY_FILE)).ok()?;
    let opened = if kb_winsys::secret::AVAILABLE {
        kb_winsys::secret::unprotect(&sealed, INBOX_ENTROPY).ok()
    } else {
        Some(sealed)
    };
    let key = opened.filter(|k| k.len() == 32);
    if key.is_none() {
        tracing::warn!("the kept inbox key could not be opened");
    }
    key.map(|k| URL_SAFE_NO_PAD.encode(k))
}

fn machine_guid() -> Option<String> {
    use kb_winsys::registry::{text, Root};
    text(Root::Machine, r"SOFTWARE\Microsoft\Cryptography", "MachineGuid").filter(|g| g.trim().len() >= 32)
}

fn kept_seed(config_dir: &Path) -> Option<Vec<u8>> {
    let text = std::fs::read_to_string(config_dir.join(SEED_FILE)).ok()?;
    URL_SAFE_NO_PAD.decode(text.trim()).ok().filter(|bytes| bytes.len() == 32)
}

/// The random seed, read or made. A seed that cannot be saved still gives
/// a number for this run (it then changes at the next start).
fn seed(config_dir: &Path) -> Vec<u8> {
    let path = config_dir.join(SEED_FILE);
    if let Some(bytes) = kept_seed(config_dir) {
        return bytes;
    }
    let bytes = random32();
    let _ = std::fs::create_dir_all(config_dir);
    if let Err(e) = std::fs::write(&path, URL_SAFE_NO_PAD.encode(&bytes)) {
        tracing::warn!("device seed not saved: {e}");
    }
    bytes
}

/// `KM-` and the first 40 bits in Crockford base32, in two groups of four.
fn device_number(digest: &[u8; 32]) -> String {
    let bits = digest[..5].iter().fold(0u64, |acc, b| acc << 8 | u64::from(*b));
    let chars: String = (0..8).rev().map(|i| CROCKFORD[((bits >> (i * 5)) & 31) as usize] as char).collect();
    format!("KM-{}-{}", &chars[..4], &chars[4..])
}

/// HMAC-SHA256 (RFC 2104) with a key shorter than the block.
fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut k = [0u8; BLOCK];
    if key.len() > BLOCK {
        k[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    inner.update(k.map(|b| b ^ 0x36));
    inner.update(message);
    let mut outer = Sha256::new();
    outer.update(k.map(|b| b ^ 0x5c));
    outer.update(inner.finalize());
    let mut out = [0u8; 32];
    out.copy_from_slice(&outer.finalize());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn hmac_matches_rfc_4231() {
        // Test case 2.
        assert_eq!(
            hex(&hmac_sha256(b"Jefe", b"what do ya want for nothing?")),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        // Test case 6: a key longer than the block.
        assert_eq!(
            hex(&hmac_sha256(&[0xaa; 131], b"Test Using Larger Than Block-Size Key - Hash Key First")),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
    }

    #[test]
    fn without_a_folder_no_two_runs_share_an_inbox() {
        let (a, b) = (without_folder(), without_folder());
        assert_ne!(a.inbox_key, b.inbox_key);
        assert_eq!(a.number == b.number, a.source == Source::Windows);
    }

    #[test]
    fn the_number_is_stable_readable_and_unlike_the_inbox_key() {
        let a = Identity::from_secret(b"7c9e6679-7425-40de-944b-e07fc1f90ae7", Source::Windows);
        let b = Identity::from_secret(b"7c9e6679-7425-40de-944b-e07fc1f90ae7", Source::Seed);
        assert_eq!(a.number, b.number, "the same secret, the same number");
        assert_eq!(a.inbox_key, b.inbox_key);
        let re = |s: &str| {
            s.len() == 12
                && s.starts_with("KM-")
                && s.as_bytes()[7] == b'-'
                && s[3..].chars().filter(|c| *c != '-').all(|c| CROCKFORD.contains(&(c as u8)))
        };
        assert!(re(&a.number), "{}", a.number);
        assert_eq!(a.inbox_key.len(), 43);
        assert!(!a.inbox_key.contains(&a.number[3..7]) || a.inbox_key != a.number);
        let other = Identity::from_secret(b"another pc", Source::Windows);
        assert_ne!(a.number, other.number);
        assert_eq!(a.inbox_hash().len(), 64);
        assert!(!format!("{a:?}").contains(&a.inbox_key), "the key never reaches a log");
    }

    #[test]
    fn crockford_groups_take_the_first_forty_bits() {
        let mut d = [0u8; 32];
        assert_eq!(device_number(&d), "KM-0000-0000");
        d[..5].copy_from_slice(&[0xff; 5]);
        assert_eq!(device_number(&d), "KM-ZZZZ-ZZZZ");
        d[..5].copy_from_slice(&[0x00, 0x00, 0x00, 0x00, 0x21]);
        assert_eq!(device_number(&d), "KM-0000-0011");
    }

    #[test]
    fn the_inbox_key_is_random_sealed_and_kept() {
        let dir = std::env::temp_dir().join(format!("km-inbox-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(kept(&dir).is_none() && !dir.exists(), "only read: no key is made");
        let first = inbox_key(&dir);
        assert_eq!(first.len(), 43);
        assert_eq!(inbox_key(&dir), first, "kept");
        let on_disk = std::fs::read(dir.join(INBOX_KEY_FILE)).unwrap();
        assert!(!String::from_utf8_lossy(&on_disk).contains(&first), "sealed, not stored as is");
        let id = load(&dir);
        assert_eq!(id.inbox_key, first);
        assert!(kept(&dir) == Some(id.clone()));
        assert_ne!(id.inbox_key, Identity::from_secret(b"x", Source::Seed).inbox_key);
        // Another user's, or damaged: left as it is.
        std::fs::write(dir.join(INBOX_KEY_FILE), b"not ours").unwrap();
        assert!(kept(&dir).is_none());
        assert_eq!(std::fs::read(dir.join(INBOX_KEY_FILE)).unwrap(), b"not ours");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_seed_is_kept_and_reused() {
        let dir = std::env::temp_dir().join(format!("km-seed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let first = seed(&dir);
        assert_eq!(first.len(), 32);
        assert_eq!(seed(&dir), first);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
