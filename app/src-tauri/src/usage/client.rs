//! Talking to Keymotion's Worker (services/keymotion-api) with Windows' own
//! HTTP client: the system's proxy and certificates, nothing cached, and a
//! `Keymotion/<version>` user agent (the Worker answers nothing else).

use std::sync::OnceLock;
use std::time::Duration;

const STAGING: &str = "https://keymotion-api-staging.keymotion.workers.dev";
const PRODUCTION: &str = "https://keymotion-api.keymotion.workers.dev";

/// The Worker's address: the real one for release builds, staging for
/// development builds and the keyboard simulator; `KEYMOTION_API`
/// overrides both (tests, a local `wrangler dev`).
pub fn base_url() -> String {
    if let Ok(url) = std::env::var("KEYMOTION_API") {
        if url.starts_with("https://") || url.starts_with("http://127.0.0.1") || url.starts_with("http://localhost") {
            return url.trim_end_matches('/').to_string();
        }
    }
    default_base(tauri::is_dev(), crate::simulated()).into()
}

/// Staging under `tauri dev` and with the keyboard simulator: the
/// end-to-end checks run a `tauri build --debug --features sim` copy, which
/// carries its UI inside and so isn't `is_dev`, and must never reach the
/// real Worker (a report, a survey answer).
fn default_base(dev: bool, simulated: bool) -> &'static str {
    if dev || simulated {
        STAGING
    } else {
        PRODUCTION
    }
}

pub fn user_agent() -> String {
    format!("Keymotion/{} (Windows)", env!("CARGO_PKG_VERSION"))
}

/// A reply: its status and body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    pub body: String,
}

/// POST `json` to `path` (`/v1/...`). Blocking; an error is a failure to
/// reach the Worker at all (offline, blocked), not an error status.
pub fn post_json(path: &str, json: &str) -> Result<Reply, String> {
    sys::request(&format!("{}{path}", base_url()), Some(json), MAX_REPLY)
}

/// GET `path`.
pub fn get(path: &str) -> Result<Reply, String> {
    get_up_to(path, MAX_REPLY)
}

/// GET `path`, taking a reply of up to `max` bytes ([`TOO_LARGE`] beyond).
pub fn get_up_to(path: &str, max: usize) -> Result<Reply, String> {
    sys::request(&format!("{}{path}", base_url()), None, max)
}

/// How long one request may take before it is given up.
const TIMEOUT: Duration = Duration::from_secs(20);
/// Set once by a process that can't wait that long ([`give_up_after`]).
static SHORTER: OnceLock<Duration> = OnceLock::new();

/// Give up every request of this process after `limit`: the look at sign-in
/// has a few seconds, and asks again instead (look.rs).
pub fn give_up_after(limit: Duration) {
    let _ = SHORTER.set(limit);
}

fn timeout() -> Duration {
    SHORTER.get().copied().unwrap_or(TIMEOUT)
}

/// The most a reply may be, unless the caller says more ([`get_up_to`]: the
/// inbox's message list).
const MAX_REPLY: usize = 256 * 1024;

/// The error for a reply larger than its caller takes (logged as a warning:
/// a document we publish that no app can read is our mistake).
pub const TOO_LARGE: &str = "reply too large";

#[cfg(windows)]
mod sys {
    use super::Reply;
    use windows::core::HSTRING;
    use windows::Foundation::Uri;
    use windows::Storage::Streams::UnicodeEncoding;
    use windows::Web::Http::Filters::{HttpBaseProtocolFilter, HttpCacheReadBehavior};
    use windows::Web::Http::{HttpClient, HttpStringContent};

    fn short(e: windows::core::Error) -> String {
        let m = e.message();
        let m = m.trim();
        if m.is_empty() {
            format!("0x{:08X}", e.code().0)
        } else {
            m.chars().take(160).collect()
        }
    }

    pub fn request(url: &str, json: Option<&str>, max: usize) -> Result<Reply, String> {
        let filter = HttpBaseProtocolFilter::new().map_err(short)?;
        filter.SetAllowUI(false).map_err(short)?;
        filter.CacheControl().and_then(|c| c.SetReadBehavior(HttpCacheReadBehavior::NoCache)).map_err(short)?;
        let client = HttpClient::Create(&filter).map_err(short)?;
        client
            .DefaultRequestHeaders()
            .and_then(|h| h.UserAgent())
            .and_then(|ua| ua.TryParseAdd(&HSTRING::from(super::user_agent())))
            .map_err(short)?;
        let uri = Uri::CreateUri(&HSTRING::from(url)).map_err(short)?;
        let op = match json {
            Some(body) => {
                let content = HttpStringContent::CreateFromStringWithEncodingAndMediaType(
                    &HSTRING::from(body),
                    UnicodeEncoding::Utf8,
                    &HSTRING::from("application/json"),
                )
                .map_err(short)?;
                client.PostAsync(&uri, &content).map_err(short)?
            }
            None => client.GetAsync(&uri).map_err(short)?,
        };
        // Windows waits a long time on a network that drops packets: the
        // request is cancelled after a time, so no window waits on it.
        let (done, ended) = std::sync::mpsc::channel::<()>();
        let fired = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (timer, flag) = (op.clone(), fired.clone());
        std::thread::spawn(move || {
            if ended.recv_timeout(super::timeout()) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                flag.store(true, std::sync::atomic::Ordering::SeqCst);
                let _ = timer.Cancel();
            }
        });
        let response = op.join();
        let _ = done.send(());
        let response = response.map_err(|e| {
            if fired.load(std::sync::atomic::Ordering::SeqCst) {
                "timed out".to_string()
            } else {
                short(e)
            }
        })?;
        let status = response.StatusCode().map_err(short)?.0 as u16;
        let body = response.Content().and_then(|c| c.ReadAsStringAsync()).map_err(short)?.join().map_err(short)?;
        let body = body.to_string_lossy();
        if body.len() > max {
            tracing::warn!(url, bytes = body.len(), max, "reply refused: larger than this app takes");
            return Err(super::TOO_LARGE.into());
        }
        Ok(Reply { status, body })
    }
}

#[cfg(not(windows))]
mod sys {
    use super::Reply;
    pub fn request(_url: &str, _json: Option<&str>, _max: usize) -> Result<Reply, String> {
        Err("no HTTP client on this system".into())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_user_agent_is_what_the_worker_expects() {
        let ua = super::user_agent();
        let version = ua.strip_prefix("Keymotion/").unwrap().split(' ').next().unwrap();
        assert_eq!(version.split('.').count(), 3, "{ua}");
        assert!(version.split('.').all(|n| n.chars().next().is_some_and(|c| c.is_ascii_digit())));
    }

    #[test]
    fn only_a_release_copy_without_the_simulator_reaches_the_real_worker() {
        use super::{default_base, PRODUCTION, STAGING};
        assert_eq!(default_base(false, false), PRODUCTION);
        assert_eq!(default_base(true, false), STAGING, "tauri dev");
        assert_eq!(default_base(false, true), STAGING, "the end-to-end checks' simulator build");
        assert_eq!(default_base(true, true), STAGING);
    }
}
