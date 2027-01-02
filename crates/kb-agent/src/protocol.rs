//! Protocol v1: newline-delimited JSON over the pipe, one object per line,
//! at most [`MAX_LINE_BYTES`] per line.
//!
//! ```text
//! → {"v":1,"id":"1","source":"cli","cmd":"hello","args":{"client":"keymotion-cli","version":"1.2.0","protocol":{"min":1,"max":1}}}
//! ← {"v":1,"id":"1","ok":true,"data":{"app":"keymotion","version":"1.2.0","channel":"store","protocol":1}}
//! → {"v":1,"id":"2","source":"claude-code:3f9a","cmd":"signal","args":{"name":"done"}}
//! ← {"v":1,"id":"2","ok":false,"error":{"code":"agent_access_off","message":"…","hint":"…"}}
//! ```
//!
//! The first request on a connection is `hello`; the server refuses others
//! before it. Readers ignore fields they do not know, so later versions
//! can add fields without breaking older ones; `cmd` + `args` leave room
//! for new commands (focus, profile, card, scene).
//!
//! Versions: `hello` and its answer always travel as `v: 1`
//! ([`HELLO_VERSION`]), whatever versions the two sides speak; the client
//! lists the versions it speaks and the server picks the highest both
//! know. Every later message on the connection carries that version. The
//! hello exchange and the refusal envelope (`ok: false` with `error.code`
//! and `error.message`) are frozen: no later version may change them, so
//! any two builds can always agree or say why not.

use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use crate::error::{AgentError, ErrorCode};
use crate::image::{self, ImageInfo};
use crate::keys::KeySpec;
use crate::values::{
    check_settings_key, check_text, is_request_id, signal_duration_ms, Color, Effect, SignalId, SignalName, SourceName,
    MAX_CARD_LINES, MAX_CARD_TEXT_CHARS, MAX_CARD_TITLE_CHARS, MAX_SIGNAL_DURATION,
};

/// The newest protocol version this build speaks.
pub const PROTOCOL_VERSION: u32 = SUPPORTED_PROTOCOLS.max;
/// The protocol versions this build can speak.
pub const SUPPORTED_PROTOCOLS: ProtocolRange = ProtocolRange { min: 1, max: 1 };
/// The `v` of `hello` and of its answer, in every version. Frozen.
pub const HELLO_VERSION: u32 = 1;
/// The longest line either side accepts, in bytes, without the newline.
pub const MAX_LINE_BYTES: usize = 64 * 1024;

/// The most log entries `log` returns, and the default.
pub const MAX_LOG_LIMIT: u32 = 200;
pub const DEFAULT_LOG_LIMIT: u32 = 20;

// ------------------------------------------------------------- envelopes

/// A request as it travels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub v: u32,
    pub id: String,
    #[serde(default = "default_source")]
    pub source: String,
    pub cmd: String,
    #[serde(default, deserialize_with = "object_or_null")]
    pub args: Map<String, Value>,
}

fn default_source() -> String {
    crate::values::DEFAULT_SOURCE.to_string()
}

/// `args` may be missing or `null`; both mean no arguments.
fn object_or_null<'de, D: Deserializer<'de>>(d: D) -> Result<Map<String, Value>, D::Error> {
    Ok(Option::<Map<String, Value>>::deserialize(d)?.unwrap_or_default())
}

/// A line the server could not take, with the request id when it could be
/// read (empty otherwise), so the answer can still name the request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub id: String,
    pub error: AgentError,
}

impl Request {
    /// A request for `command` in the connection's `protocol` version (the
    /// one `hello` agreed on). A `hello` always travels as
    /// [`HELLO_VERSION`].
    pub fn new(protocol: u32, id: impl Into<String>, source: &SourceName, command: &Command) -> Self {
        Self {
            v: if matches!(command, Command::Hello(_)) { HELLO_VERSION } else { protocol },
            id: id.into(),
            source: source.as_str().to_string(),
            cmd: command.name().to_string(),
            args: command.args(),
        }
    }

    /// The line to send, without the newline. `too_large` when longer
    /// than [`MAX_LINE_BYTES`].
    pub fn to_line(&self) -> Result<String, AgentError> {
        let line = serde_json::to_string(self)
            .map_err(|e| AgentError::new(ErrorCode::Internal, format!("Could not write the request: {e}")))?;
        if line.len() > MAX_LINE_BYTES {
            return Err(AgentError::new(
                ErrorCode::TooLarge,
                format!("The request is longer than {MAX_LINE_BYTES} bytes."),
            ));
        }
        Ok(line)
    }

    /// Read and check one line (the server side): size, JSON, request id,
    /// source name. The source comes back normalized. Whether `v` fits the
    /// connection is the [`Session`]'s check.
    pub fn decode(line: &str) -> Result<Request, Refusal> {
        let refuse = |id: &str, code: ErrorCode, message: String| Refusal {
            id: id.to_string(),
            error: AgentError::new(code, message),
        };
        if line.len() > MAX_LINE_BYTES {
            return Err(refuse("", ErrorCode::TooLarge, format!("The request is longer than {MAX_LINE_BYTES} bytes.")));
        }
        let value: Value = serde_json::from_str(line)
            .map_err(|e| refuse("", ErrorCode::BadRequest, format!("The request is not JSON: {e}")))?;
        let Value::Object(object) = &value else {
            return Err(refuse("", ErrorCode::BadRequest, "The request is not a JSON object.".to_string()));
        };
        let id = match object.get("id") {
            Some(Value::String(id)) if is_request_id(id) => id.as_str(),
            _ => return Err(refuse("", ErrorCode::BadRequest, "The request has no valid id.".to_string())),
        };
        let id = id.to_string();
        let mut request: Request = serde_json::from_value(value)
            .map_err(|e| refuse(&id, ErrorCode::BadRequest, format!("The request is malformed: {e}")))?;
        let source = SourceName::parse(&request.source).map_err(|error| Refusal { id: id.clone(), error })?;
        request.source = source.as_str().to_string();
        Ok(request)
    }

    /// The source, checked.
    pub fn source_name(&self) -> Result<SourceName, AgentError> {
        SourceName::parse(&self.source)
    }

    /// The typed command. `unknown_command` for a command this build does
    /// not know; `bad_request` when the arguments have the wrong types.
    pub fn command(&self) -> Result<Command, AgentError> {
        Command::from_parts(&self.cmd, &self.args)
    }
}

/// An answer as it travels: `data` when `ok`, `error` otherwise.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Response {
    pub v: u32,
    pub id: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorBody>,
}

/// An error as it travels. `code` stays a string so a newer app's codes
/// still reach the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorBody {
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_after_ms: Option<u64>,
}

impl From<AgentError> for ErrorBody {
    fn from(e: AgentError) -> Self {
        Self { code: e.code.as_str().to_string(), message: e.message, hint: e.hint, retry_after_ms: e.retry_after_ms }
    }
}

impl ErrorBody {
    /// As an [`AgentError`]. A code this build does not know becomes
    /// `internal`, with the code kept in the message.
    pub fn into_agent_error(self) -> AgentError {
        let (code, message) = match ErrorCode::from_code(&self.code) {
            Some(code) => (code, self.message),
            None => (ErrorCode::Internal, format!("{} ({})", self.message, self.code)),
        };
        AgentError { code, message, hint: self.hint, retry_after_ms: self.retry_after_ms }
    }
}

impl Response {
    /// A success with `data` (an object; `null` becomes `{}`).
    pub fn ok(id: impl Into<String>, data: impl Serialize) -> Self {
        let id = id.into();
        match serde_json::to_value(data) {
            Ok(Value::Null) => Self::ok_value(id, Value::Object(Map::new())),
            Ok(value) => Self::ok_value(id, value),
            Err(e) => Self::error(id, AgentError::new(ErrorCode::Internal, format!("Could not write the answer: {e}"))),
        }
    }

    fn ok_value(id: String, data: Value) -> Self {
        Self { v: PROTOCOL_VERSION, id, ok: true, data: Some(data), error: None }
    }

    pub fn error(id: impl Into<String>, error: AgentError) -> Self {
        Self { v: PROTOCOL_VERSION, id: id.into(), ok: false, data: None, error: Some(error.into()) }
    }

    /// From a handler's result.
    pub fn from_result(id: impl Into<String>, result: Result<Value, AgentError>) -> Self {
        match result {
            Ok(data) => Self::ok(id, data),
            Err(e) => Self::error(id, e),
        }
    }

    /// The same answer in protocol version `v` (the connection's; answers
    /// are made in [`PROTOCOL_VERSION`]).
    pub fn with_version(mut self, v: u32) -> Self {
        self.v = v;
        self
    }

    /// The line to send, without the newline. Never fails: an answer too
    /// long for the protocol becomes a `too_large` error.
    pub fn to_line(&self) -> String {
        match serde_json::to_string(self) {
            Ok(line) if line.len() <= MAX_LINE_BYTES => line,
            Ok(_) => Self::error(
                self.id.clone(),
                AgentError::new(ErrorCode::TooLarge, format!("The answer is longer than {MAX_LINE_BYTES} bytes.")),
            )
            .with_version(self.v)
            .to_line(),
            Err(e) => Self::error(
                self.id.clone(),
                AgentError::new(ErrorCode::Internal, format!("Could not write the answer: {e}")),
            )
            .with_version(self.v)
            .to_line(),
        }
    }

    /// Read one answer line (the client side). A success must carry
    /// `expected_v`, the version of the request ([`HELLO_VERSION`] for
    /// `hello`); a refusal is read in any version, since its envelope is
    /// frozen.
    pub fn decode(line: &str, expected_v: u32) -> Result<Response, AgentError> {
        if line.len() > MAX_LINE_BYTES {
            return Err(AgentError::new(ErrorCode::BadResponse, "Keymotion's answer is too long."));
        }
        let response: Response = serde_json::from_str(line)
            .map_err(|e| AgentError::new(ErrorCode::BadResponse, format!("Keymotion's answer is malformed: {e}")))?;
        if response.ok && response.v != expected_v {
            return Err(AgentError::new(
                ErrorCode::ProtocolMismatch,
                format!("Keymotion answered in protocol {}, the request used {expected_v}.", response.v),
            ));
        }
        Ok(response)
    }

    /// The data, or the error.
    pub fn into_result(self) -> Result<Value, AgentError> {
        match (self.ok, self.data, self.error) {
            (true, data, _) => Ok(data.unwrap_or_else(|| Value::Object(Map::new()))),
            (false, _, Some(error)) => Err(error.into_agent_error()),
            (false, _, None) => Err(AgentError::new(ErrorCode::BadResponse, "Keymotion refused without saying why.")),
        }
    }
}

// ----------------------------------------------------------------- hello

/// A range of protocol versions, both ends included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtocolRange {
    pub min: u32,
    pub max: u32,
}

/// The highest version both sides speak.
pub fn negotiate(client: ProtocolRange, server: ProtocolRange) -> Result<u32, AgentError> {
    let low = client.min.max(server.min);
    let high = client.max.min(server.max);
    if client.min <= client.max && low <= high {
        return Ok(high);
    }
    let error = AgentError::new(
        ErrorCode::ProtocolMismatch,
        format!(
            "keymotion-cli speaks protocol {}–{}, Keymotion speaks {}–{}.",
            client.min, client.max, server.min, server.max
        ),
    );
    Err(if client.max < server.min {
        error.with_hint("This keymotion-cli is older than Keymotion. Use the one installed with Keymotion.")
    } else {
        error.with_hint("Keymotion is older than this keymotion-cli. Update Keymotion.")
    })
}

/// `hello`: who the client is and which protocol versions it speaks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelloArgs {
    /// The client program, e.g. `keymotion-cli`.
    #[serde(default)]
    pub client: String,
    /// Its version, e.g. `1.2.0`.
    pub version: String,
    pub protocol: ProtocolRange,
}

/// Which copy of Keymotion answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    /// Installed from GitHub (NSIS).
    Github,
    /// Installed from the Microsoft Store.
    Store,
    /// A development build.
    Dev,
    /// A channel a newer app knows and this build does not.
    #[serde(other)]
    Other,
}

/// The answer to `hello`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelloData {
    /// Always `keymotion`.
    pub app: String,
    pub version: String,
    pub channel: Channel,
    /// The protocol version this connection uses from now on.
    pub protocol: u32,
}

/// The app's side of `hello`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerInfo {
    pub version: String,
    pub channel: Channel,
}

/// The client on a connection, after its `hello`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer {
    pub client: String,
    pub version: String,
    pub protocol: u32,
}

/// Answer `hello`: agree on a protocol version from the server's
/// `protocols` (normally [`SUPPORTED_PROTOCOLS`]).
pub fn answer_hello(
    args: &HelloArgs,
    server: &ServerInfo,
    protocols: ProtocolRange,
) -> Result<(HelloData, Peer), AgentError> {
    let protocol = negotiate(args.protocol, protocols)?;
    let data =
        HelloData { app: "keymotion".to_string(), version: server.version.clone(), channel: server.channel, protocol };
    let peer = Peer { client: args.client.clone(), version: args.version.clone(), protocol };
    Ok((data, peer))
}

// -------------------------------------------------------------- commands

/// `status`: no arguments yet.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusArgs {}

/// `keys`: no arguments yet.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeysArgs {}

/// `signal <name>`: a ready-made signal, optionally restyled. As typed;
/// [`SignalArgs::validate`] checks it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SignalArgs {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keys: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effect: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub times: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub for_ms: Option<u64>,
}

/// A checked `signal`. `None` fields keep the look the user chose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signal {
    pub name: SignalName,
    pub id: Option<SignalId>,
    pub keys: Option<KeySpec>,
    pub color: Option<Color>,
    pub effect: Option<Effect>,
    pub duration: Option<Duration>,
}

impl SignalArgs {
    pub fn validate(&self) -> Result<Signal, AgentError> {
        let name = SignalName::parse(&self.name)?;
        let id = self.id.as_deref().map(SignalId::parse).transpose()?;
        let keys = self.keys.as_deref().map(KeySpec::parse).transpose()?;
        let color = self.color.as_deref().map(Color::parse).transpose()?;
        let restyled = self.direction.is_some() || self.speed.is_some() || self.times.is_some();
        if self.effect.is_none() && restyled {
            return Err(AgentError::new(ErrorCode::BadArgument, "Direction, speed and times need an effect."));
        }
        let effect = match &self.effect {
            Some(effect) => Some(Effect::from_parts(Some(effect), self.direction.as_deref(), self.speed, self.times)?),
            None => None,
        };
        let duration = lifetime(self.times, self.for_ms)?;
        Ok(Signal { name, id, keys, color, effect, duration })
    }
}

/// `light`: a light of the agent's own design. As typed;
/// [`LightArgs::validate`] checks it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LightArgs {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Default: the whole keyboard.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keys: Option<String>,
    pub color: String,
    /// Default: solid.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effect: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub times: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub for_ms: Option<u64>,
}

/// A checked `light`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Light {
    pub id: Option<SignalId>,
    pub keys: KeySpec,
    pub color: Color,
    pub effect: Effect,
    /// `None`: until `effect.times()` cycles ran, or the app's default.
    pub duration: Option<Duration>,
}

impl LightArgs {
    pub fn validate(&self) -> Result<Light, AgentError> {
        let id = self.id.as_deref().map(SignalId::parse).transpose()?;
        let keys = self.keys.as_deref().map(KeySpec::parse).transpose()?.unwrap_or_default();
        if self.color.trim().is_empty() {
            return Err(AgentError::new(ErrorCode::BadArgument, "A light needs a color.")
                .with_hint("Add a color, e.g. --color amber or --color #FF8000."));
        }
        let color = Color::parse(&self.color)?;
        let effect = Effect::from_parts(self.effect.as_deref(), self.direction.as_deref(), self.speed, self.times)?;
        let duration = lifetime(self.times, self.for_ms)?;
        Ok(Light { id, keys, color, effect, duration })
    }
}

/// A cycle count or a duration, not both.
fn lifetime(times: Option<u32>, for_ms: Option<u64>) -> Result<Option<Duration>, AgentError> {
    match (times, for_ms) {
        (Some(_), Some(_)) => {
            Err(AgentError::new(ErrorCode::BadArgument, "Give either times or a duration, not both."))
        }
        (_, Some(ms)) => Ok(Some(signal_duration_ms(ms)?)),
        _ => Ok(None),
    }
}

/// `clear`: remove the request source's signals.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClearArgs {
    /// One signal; without it, every signal of the request's source.
    /// Another source's signals are never touched.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

impl ClearArgs {
    /// The id to clear; `None` clears all of the source's signals.
    pub fn validate(&self) -> Result<Option<SignalId>, AgentError> {
        self.id.as_deref().map(SignalId::parse).transpose()
    }
}

/// `log`: the last agent requests.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LogArgs {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

impl LogArgs {
    /// How many entries, 1 to [`MAX_LOG_LIMIT`]; [`DEFAULT_LOG_LIMIT`]
    /// when not given.
    pub fn validate(&self) -> Result<u32, AgentError> {
        match self.limit {
            None => Ok(DEFAULT_LOG_LIMIT),
            Some(n) if (1..=MAX_LOG_LIMIT).contains(&n) => Ok(n),
            Some(n) => Err(AgentError::new(
                ErrorCode::BadValue,
                format!("Limit {n} is out of range; use 1 to {MAX_LOG_LIMIT}."),
            )),
        }
    }
}

/// `settings get [key]`: the settings that concern agents, read-only.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SettingsGetArgs {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

impl SettingsGetArgs {
    /// The key, normalized; `None` for all of them.
    pub fn validate(&self) -> Result<Option<String>, AgentError> {
        self.key.as_deref().map(check_settings_key).transpose()
    }
}

/// The most settings one `settings_set` may change.
pub const MAX_SETTINGS_PER_SET: usize = 32;
/// The longest text value `settings_set` takes, in characters.
pub const MAX_SETTING_TEXT_CHARS: usize = 64;

/// `settings set key=value …`: change look and behaviour settings (colors,
/// effects, durations, thresholds, night hours, progress keys). The app
/// decides which keys an agent may change; access, permissions and limits
/// are the user's alone. As typed; [`SettingsSetArgs::validate`] checks
/// the form, the app checks each value.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SettingsSetArgs {
    /// Key → new value: a string, a number or `true`/`false`.
    pub values: Map<String, Value>,
}

impl SettingsSetArgs {
    /// The keys (normalized, see [`check_settings_key`]) with their values,
    /// in the order given. At least one, at most [`MAX_SETTINGS_PER_SET`],
    /// each key once; values are strings (at most
    /// [`MAX_SETTING_TEXT_CHARS`], no control characters), numbers or
    /// booleans.
    pub fn validate(&self) -> Result<Vec<(String, Value)>, AgentError> {
        if self.values.is_empty() {
            return Err(AgentError::new(ErrorCode::BadArgument, "Give at least one setting to change.")
                .with_hint("e.g. signals.done.color=green"));
        }
        if self.values.len() > MAX_SETTINGS_PER_SET {
            return Err(AgentError::new(
                ErrorCode::BadArgument,
                format!("At most {MAX_SETTINGS_PER_SET} settings can change at once."),
            ));
        }
        let mut out: Vec<(String, Value)> = Vec::with_capacity(self.values.len());
        for (key, value) in &self.values {
            let key = check_settings_key(key)?;
            if out.iter().any(|(k, _)| *k == key) {
                return Err(AgentError::new(ErrorCode::BadArgument, format!("'{key}' is given twice.")));
            }
            match value {
                Value::Bool(_) | Value::Number(_) => {}
                Value::String(s) => {
                    if s.chars().count() > MAX_SETTING_TEXT_CHARS || s.chars().any(char::is_control) {
                        return Err(AgentError::new(
                            ErrorCode::BadValue,
                            format!("The value of '{key}' is not a short line of text."),
                        ));
                    }
                }
                _ => {
                    return Err(AgentError::new(
                        ErrorCode::BadValue,
                        format!("The value of '{key}' must be text, a number, true or false."),
                    ))
                }
            }
            out.push((key, value.clone()));
        }
        Ok(out)
    }
}

/// A progress bar's label: at most this many characters, one line.
pub const MAX_PROGRESS_LABEL_CHARS: usize = 40;

/// `progress <percent>`: a progress bar on a row of keys (the F row or the
/// number row by the user's choice, or keys the agent names). As typed;
/// [`ProgressArgs::validate`] checks it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProgressArgs {
    /// 0 to 100.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub percent: Option<f64>,
    /// What is progressing, for the app's page (not shown on the keys).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Default: the row the user chose.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keys: Option<String>,
    /// Default: the user's color.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// How long the bar stays after this update; default the app's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub for_ms: Option<u64>,
}

// `percent` is checked to be finite, so equality is total in practice.
impl Eq for ProgressArgs {}

/// A checked `progress`.
#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    /// 0 to 100.
    pub percent: f64,
    pub label: Option<String>,
    pub id: Option<SignalId>,
    pub keys: Option<KeySpec>,
    pub color: Option<Color>,
    pub duration: Option<Duration>,
}

impl ProgressArgs {
    pub fn validate(&self) -> Result<Progress, AgentError> {
        let percent = match self.percent {
            None => {
                return Err(AgentError::new(ErrorCode::BadArgument, "A progress bar needs a percent.")
                    .with_hint("Give a number from 0 to 100."))
            }
            Some(p) if p.is_finite() && (0.0..=100.0).contains(&p) => p,
            Some(p) => {
                return Err(AgentError::new(ErrorCode::BadValue, format!("{p} is not a percent; use 0 to 100.")))
            }
        };
        let label = match self.label.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(label) => {
                check_text(label, MAX_PROGRESS_LABEL_CHARS, 1)?;
                Some(label.to_string())
            }
        };
        let id = self.id.as_deref().map(SignalId::parse).transpose()?;
        let keys = self.keys.as_deref().map(KeySpec::parse).transpose()?;
        let color = self.color.as_deref().map(Color::parse).transpose()?;
        let duration = self.for_ms.map(signal_duration_ms).transpose()?;
        Ok(Progress { percent, label, id, keys, color, duration })
    }
}

/// What a coding agent's hook said, in words of its own that do not depend
/// on the agent: `keymotion-cli hook claude-code|codex` reads the agent's
/// event and sends one of these; the app turns it into lights by the user's
/// settings (the looks, A usage limit, B session numbers, H helper agents).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HookEvent {
    /// A session started: it gets its number (B), nothing lights.
    SessionStart,
    /// The user sent a prompt: the session's earlier lights go (`busy`).
    Busy,
    /// The agent waits for the user (an approval, a question).
    Attention,
    /// The user answered, or the agent moved on: the session's question
    /// goes when nothing else is waiting ([`HookArgs::calls`]).
    Answered,
    /// The turn finished.
    Done,
    /// The turn failed.
    Error,
    /// The turn stopped at a usage limit (rate limit, billing, the service
    /// overloaded): behaviour A, told apart from an error.
    UsageLimit,
    /// A helper agent (subagent) or a task of the session finished:
    /// behaviour H.
    Helper,
    /// The session ended: its question and its number go; what it ended
    /// with (done, an error) stays its time.
    SessionEnd,
    /// The user stopped the turn: the session's question and its "working"
    /// light go; what came before (done, an error) stays.
    Interrupted,
}

impl HookEvent {
    pub const ALL: [HookEvent; 10] = [
        Self::SessionStart,
        Self::Busy,
        Self::Attention,
        Self::Answered,
        Self::Done,
        Self::Error,
        Self::UsageLimit,
        Self::Helper,
        Self::SessionEnd,
        Self::Interrupted,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SessionStart => "session_start",
            Self::Busy => "busy",
            Self::Attention => "attention",
            Self::Answered => "answered",
            Self::Done => "done",
            Self::Error => "error",
            Self::UsageLimit => "usage_limit",
            Self::Helper => "helper",
            Self::SessionEnd => "session_end",
            Self::Interrupted => "interrupted",
        }
    }

    pub fn parse(input: &str) -> Result<Self, AgentError> {
        let s = input.trim();
        Self::ALL.into_iter().find(|e| e.as_str().eq_ignore_ascii_case(s)).ok_or_else(|| {
            AgentError::new(ErrorCode::BadValue, format!("'{}' is not a hook event.", crate::values::shown(input)))
        })
    }

    /// Whether it may light something.
    pub const fn lights(self) -> bool {
        matches!(self, Self::Attention | Self::Done | Self::Error | Self::UsageLimit | Self::Helper)
    }

    /// Whether it is worth starting Keymotion for, when it is not running:
    /// what the user should learn even if the app was closed. Not a helper
    /// agent's end (H, off unless the user turned it on), nor an answer, a
    /// new prompt or a session's start or end.
    pub const fn starts_app(self) -> bool {
        matches!(self, Self::Attention | Self::Done | Self::Error | Self::UsageLimit)
    }
}

/// A session's label, for the app's page: the project folder's name.
pub const MAX_HOOK_LABEL_CHARS: usize = 40;
/// The most tool calls one hook request names.
pub const MAX_HOOK_CALLS: usize = 4;
/// A tool call's key: a short hash keymotion-cli makes of the call (never
/// the call itself).
pub const MAX_HOOK_CALL_LEN: usize = 32;

/// `hook`: a coding agent's hook event ([`HookEvent`]). As typed;
/// [`HookArgs::validate`] checks it. The request's source is the session
/// (`claude-code:3f9a0c1d`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HookArgs {
    pub event: String,
    /// The coding agent: `claude-code`, `codex`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// The session's project folder name, for the page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// For `attention`: the tool calls that wait; for `answered`: the calls
    /// that were answered. Empty: for `answered`, every question of the
    /// session; for `attention`, a question with no call of its own.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<String>,
    /// For `done`: the session still has work running in the background
    /// and goes on when that ends.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub working: bool,
}

/// A checked `hook`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hook {
    pub event: HookEvent,
    pub agent: Option<SourceName>,
    pub label: Option<String>,
    pub calls: Vec<String>,
    pub working: bool,
}

impl HookArgs {
    pub fn validate(&self) -> Result<Hook, AgentError> {
        let event = HookEvent::parse(&self.event)?;
        let agent = self.agent.as_deref().map(SourceName::parse).transpose()?;
        let label = match self.label.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(label) => {
                check_text(label, MAX_HOOK_LABEL_CHARS, 1)?;
                Some(label.to_string())
            }
        };
        if self.calls.len() > MAX_HOOK_CALLS {
            return Err(AgentError::new(
                ErrorCode::BadArgument,
                format!("A hook names at most {MAX_HOOK_CALLS} tool calls."),
            ));
        }
        for call in &self.calls {
            let ok = !call.is_empty()
                && call.len() <= MAX_HOOK_CALL_LEN
                && call.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
            if !ok {
                return Err(AgentError::new(
                    ErrorCode::BadValue,
                    format!("'{}' is not a tool call key.", crate::values::shown(call)),
                ));
            }
        }
        Ok(Hook { event, agent, label, calls: self.calls.clone(), working: self.working })
    }
}

// ------------------------------------------------- focus, profile, card

/// The longest focus block an agent may start, in minutes (the timer's own
/// limit for a block).
pub const MAX_FOCUS_MINUTES: u64 = 180;

/// What `focus` does to the focus timer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusAction {
    /// Start a series (with the user's sequence, or one block of `--for`),
    /// or go on after a pause.
    Start,
    Pause,
    /// End the current block now.
    Skip,
    Stop,
    /// Read where it stands.
    Status,
}

impl FocusAction {
    pub const ALL: [FocusAction; 5] = [Self::Start, Self::Pause, Self::Skip, Self::Stop, Self::Status];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Pause => "pause",
            Self::Skip => "skip",
            Self::Stop => "stop",
            Self::Status => "status",
        }
    }

    pub fn parse(input: &str) -> Result<Self, AgentError> {
        let s = input.trim();
        Self::ALL.into_iter().find(|a| a.as_str().eq_ignore_ascii_case(s)).ok_or_else(|| {
            AgentError::new(
                ErrorCode::BadValue,
                format!("'{}' is not a focus timer action.", crate::values::shown(input)),
            )
            .with_hint("Use start, pause, skip, stop or status.")
        })
    }

    /// It changes the timer: the user's focus permission is needed.
    pub const fn changes(self) -> bool {
        !matches!(self, Self::Status)
    }
}

/// `focus <action>`: the focus timer. As typed; [`FocusArgs::validate`]
/// checks it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FocusArgs {
    pub action: String,
    /// `start` only: one focus block this long instead of the user's
    /// sequence, without changing their settings. Whole minutes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub for_ms: Option<u64>,
}

/// A checked `focus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Focus {
    pub action: FocusAction,
    /// A one-off block, in minutes (1 to [`MAX_FOCUS_MINUTES`]).
    pub minutes: Option<u16>,
}

impl FocusArgs {
    pub fn validate(&self) -> Result<Focus, AgentError> {
        let action = FocusAction::parse(&self.action)?;
        let minutes = match self.for_ms {
            None => None,
            Some(_) if action != FocusAction::Start => {
                return Err(AgentError::new(ErrorCode::BadArgument, "Only focus start takes a duration."))
            }
            Some(ms) if ms == 0 || ms % 60_000 != 0 || ms > MAX_FOCUS_MINUTES * 60_000 => {
                return Err(AgentError::new(
                    ErrorCode::BadDuration,
                    format!("The focus timer counts whole minutes: give 1m to {MAX_FOCUS_MINUTES}m."),
                )
                .with_hint("e.g. --for 50m or --for 1h"))
            }
            Some(ms) => Some((ms / 60_000) as u16),
        };
        Ok(Focus { action, minutes })
    }
}

/// What `profile` does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileAction {
    /// The user's profiles.
    List,
    /// A profile's lighting on the keys for a while, in working memory only.
    Show,
    /// A profile's lighting written to the keyboard (never its key mapping,
    /// macros or screen).
    Apply,
}

impl ProfileAction {
    pub const ALL: [ProfileAction; 3] = [Self::List, Self::Show, Self::Apply];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Show => "show",
            Self::Apply => "apply",
        }
    }

    pub fn parse(input: &str) -> Result<Self, AgentError> {
        let s = input.trim();
        Self::ALL.into_iter().find(|a| a.as_str().eq_ignore_ascii_case(s)).ok_or_else(|| {
            AgentError::new(ErrorCode::BadValue, format!("'{}' is not a profile action.", crate::values::shown(input)))
                .with_hint("Use list, show or apply.")
        })
    }
}

/// A profile's name as the user gave it: at most this many characters.
pub const MAX_PROFILE_NAME_CHARS: usize = 40;

/// `profile list|show|apply`. As typed; [`ProfileArgs::validate`] checks
/// it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfileArgs {
    pub action: String,
    /// `show` and `apply`: the profile, by its name (any case) or its id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// `show`: how long its lighting stays.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub for_ms: Option<u64>,
    /// `apply`: the agent knows it writes the keyboard's memory.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub write_flash: bool,
}

/// A checked `profile`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub action: ProfileAction,
    pub name: Option<String>,
    pub duration: Option<Duration>,
    pub write_flash: bool,
}

impl ProfileArgs {
    pub fn validate(&self) -> Result<Profile, AgentError> {
        let action = ProfileAction::parse(&self.action)?;
        let name = match self.name.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(name) => {
                check_text(name, MAX_PROFILE_NAME_CHARS, 1)?;
                Some(name.to_string())
            }
        };
        match (action, &name) {
            (ProfileAction::List, Some(_)) => {
                return Err(AgentError::new(ErrorCode::BadArgument, "profile list takes no name."))
            }
            (ProfileAction::Show | ProfileAction::Apply, None) => {
                return Err(AgentError::new(ErrorCode::BadArgument, "Name the profile.")
                    .with_hint("keymotion-cli profile list shows them."))
            }
            _ => {}
        }
        if self.for_ms.is_some() && action != ProfileAction::Show {
            return Err(AgentError::new(ErrorCode::BadArgument, "Only profile show takes a duration."));
        }
        if self.write_flash && action != ProfileAction::Apply {
            return Err(AgentError::new(ErrorCode::BadArgument, "Only profile apply writes the keyboard's memory."));
        }
        let duration = self.for_ms.map(signal_duration_ms).transpose()?;
        Ok(Profile { action, name, duration, write_flash: self.write_flash })
    }
}

/// A screen card stays this long unless told otherwise…
pub const DEFAULT_CARD_MS: u64 = 5 * 60_000;
/// …and at least this long: each card is a write of the screen's memory.
pub const MIN_CARD_MS: u64 = 30_000;
/// The longest `card --wait`.
pub const MAX_CARD_WAIT_MS: u64 = 60_000;

/// `card`: a card on the keyboard's screen, with text, a picture, or both.
/// As typed; [`CardArgs::validate`] checks it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CardArgs {
    /// At most 60 characters on at most 2 lines.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// At most 24 characters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// A PNG, JPEG, GIF or WebP picture, base64 ([`crate::image`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// The card's accent colour.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// How long it stays before the user's own picture comes back.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub for_ms: Option<u64>,
    /// The agent knows it writes the screen's memory.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub write_flash: bool,
    /// Wait this long for the card to reach the screen before answering.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wait_ms: Option<u64>,
}

/// A checked `card`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub text: Option<String>,
    pub title: Option<String>,
    /// The picture's bytes and what its header says.
    pub image: Option<(Vec<u8>, ImageInfo)>,
    pub color: Option<Color>,
    pub duration: Duration,
    pub write_flash: bool,
    pub wait: Option<Duration>,
}

impl CardArgs {
    pub fn validate(&self) -> Result<Card, AgentError> {
        let line = |v: &Option<String>| v.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
        let text = line(&self.text);
        if let Some(t) = &text {
            check_text(t, MAX_CARD_TEXT_CHARS, MAX_CARD_LINES)?;
        }
        let title = line(&self.title);
        if let Some(t) = &title {
            check_text(t, MAX_CARD_TITLE_CHARS, 1)?;
        }
        let image = self.image.as_deref().map(image::decode).transpose()?;
        if text.is_none() && image.is_none() {
            return Err(AgentError::new(ErrorCode::BadArgument, "A card needs text or a picture.")
                .with_hint("e.g. keymotion-cli card \"Build passed\" --write-flash"));
        }
        let color = self.color.as_deref().map(Color::parse).transpose()?;
        let ms = self.for_ms.unwrap_or(DEFAULT_CARD_MS);
        let max = MAX_SIGNAL_DURATION.as_millis() as u64;
        if !(MIN_CARD_MS..=max).contains(&ms) {
            return Err(AgentError::new(
                ErrorCode::BadDuration,
                "A card stays from 30s to 2h: each card is a write of the screen's memory.",
            ));
        }
        let wait = match self.wait_ms {
            Some(ms) if ms > MAX_CARD_WAIT_MS => {
                return Err(AgentError::new(ErrorCode::BadDuration, "Wait at most 60s for a card."))
            }
            Some(ms) => Some(Duration::from_millis(ms)),
            None => None,
        };
        Ok(Card { text, title, image, color, duration: Duration::from_millis(ms), write_flash: self.write_flash, wait })
    }
}

// ------------------------------------------- scenes, patterns, spelling

/// The most steps a scene has.
pub const MAX_SCENE_STEPS: usize = 64;
/// A step lasts at least this long…
pub const MIN_STEP_MS: u64 = 50;
/// …at most this long…
pub const MAX_STEP_MS: u64 = 60_000;
/// …and this long when the scene does not say.
pub const DEFAULT_STEP_MS: u64 = 500;
/// One run of a scene ends within this.
pub const MAX_SCENE_MS: u64 = 10 * 60_000;
/// A scene runs at most this many times.
pub const MAX_SCENE_REPEAT: u32 = 100;
/// A saved pattern's name: up to this many of `a-z 0-9 - _`.
pub const MAX_PATTERN_NAME_LEN: usize = 32;
/// The longest word `spell` writes.
pub const MAX_SPELL_CHARS: usize = 32;
/// `spell` writes its word at most this many times.
pub const MAX_SPELL_TIMES: u32 = 10;

/// One step of a scene: keys in a colour, with an effect, from `at_ms` for
/// `for_ms`. As typed; checked with the scene.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SceneStepArgs {
    /// Default: the whole keyboard.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keys: Option<String>,
    /// A colour, or `off` (dark: the keys show nothing under it either).
    pub color: String,
    /// Default: solid.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effect: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed: Option<u32>,
    /// When it starts, from the scene's start; default: when the step
    /// before it ends.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at_ms: Option<u64>,
    /// How long it stays; default [`DEFAULT_STEP_MS`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub for_ms: Option<u64>,
}

/// A checked step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneStep {
    pub keys: KeySpec,
    pub color: Color,
    pub effect: Effect,
    /// Start and length, in ms from the scene's start.
    pub at_ms: u64,
    pub for_ms: u64,
}

/// `scene`: a timed animation of the agent's own, played on the keys and,
/// with `save`, kept under a name to play again (`pattern play`). As
/// typed; [`SceneArgs::validate`] checks it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SceneArgs {
    pub steps: Vec<SceneStepArgs>,
    /// How many times it runs (default 1); 0: again and again until
    /// `for_ms`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repeat: Option<u32>,
    /// How long it plays at most; with `repeat: 0`, how long it loops.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub for_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Keep it as the agent's pattern of this name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub save: Option<String>,
    /// Play it now (default); `false` with `save` only keeps it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub play: Option<bool>,
}

/// A checked scene.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scene {
    pub steps: Vec<SceneStep>,
    /// One run, in ms: when its last step ends.
    pub length_ms: u64,
    /// Runs; 0 loops until `duration`.
    pub repeat: u32,
    /// How long it plays in all (at most two hours).
    pub duration: Duration,
    pub id: Option<SignalId>,
    pub save: Option<String>,
    pub play: bool,
}

/// A pattern's name, checked and in lower case.
pub fn pattern_name(input: &str) -> Result<String, AgentError> {
    let s = input.trim().to_ascii_lowercase();
    let ok = !s.is_empty()
        && s.len() <= MAX_PATTERN_NAME_LEN
        && s.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric())
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
    if ok {
        Ok(s)
    } else {
        Err(AgentError::new(ErrorCode::BadValue, format!("'{}' is not a pattern name.", crate::values::shown(input)))
            .with_hint(format!("Use up to {MAX_PATTERN_NAME_LEN} of a-z, 0-9, - and _, e.g. deploy-done.")))
    }
}

/// `off` (or `black`) as a colour: the keys dark.
fn step_color(input: &str) -> Result<Color, AgentError> {
    match input.trim().to_ascii_lowercase().as_str() {
        "off" | "black" | "none" => Ok(Color::rgb(0, 0, 0)),
        _ if input.trim().is_empty() => Err(AgentError::new(ErrorCode::BadArgument, "A scene's step needs a color.")
            .with_hint("e.g. \"color\": \"green\", or \"off\" for dark keys.")),
        _ => Color::parse(input),
    }
}

impl SceneArgs {
    pub fn validate(&self) -> Result<Scene, AgentError> {
        if self.steps.is_empty() {
            return Err(AgentError::new(ErrorCode::BadArgument, "A scene needs at least one step."));
        }
        if self.steps.len() > MAX_SCENE_STEPS {
            return Err(AgentError::new(
                ErrorCode::BadArgument,
                format!("A scene has at most {MAX_SCENE_STEPS} steps; this one has {}.", self.steps.len()),
            ));
        }
        let mut steps = Vec::with_capacity(self.steps.len());
        let mut next = 0u64;
        for (n, a) in self.steps.iter().enumerate() {
            let at = |e: AgentError| AgentError { message: format!("Step {}: {}", n + 1, e.message), ..e };
            let keys = a.keys.as_deref().map(KeySpec::parse).transpose().map_err(at)?.unwrap_or_default();
            let color = step_color(&a.color).map_err(at)?;
            let effect = Effect::from_parts(a.effect.as_deref(), a.direction.as_deref(), a.speed, None).map_err(at)?;
            let for_ms = a.for_ms.unwrap_or(DEFAULT_STEP_MS);
            if !(MIN_STEP_MS..=MAX_STEP_MS).contains(&for_ms) {
                return Err(at(AgentError::new(
                    ErrorCode::BadDuration,
                    format!("a step lasts {MIN_STEP_MS}ms to {}s.", MAX_STEP_MS / 1000),
                )));
            }
            let at_ms = a.at_ms.unwrap_or(next);
            if at_ms > MAX_SCENE_MS || at_ms + for_ms > MAX_SCENE_MS {
                return Err(at(AgentError::new(
                    ErrorCode::BadDuration,
                    format!("one run of a scene ends within {} minutes.", MAX_SCENE_MS / 60_000),
                )));
            }
            next = at_ms + for_ms;
            steps.push(SceneStep { keys, color, effect, at_ms, for_ms });
        }
        let length_ms = steps.iter().map(|s| s.at_ms + s.for_ms).max().unwrap_or(0);
        let repeat = self.repeat.unwrap_or(1);
        if repeat > MAX_SCENE_REPEAT {
            return Err(AgentError::new(
                ErrorCode::BadValue,
                format!("A scene runs at most {MAX_SCENE_REPEAT} times; 0 loops it for its duration."),
            ));
        }
        let max = MAX_SIGNAL_DURATION.as_millis() as u64;
        let total = match (repeat, self.for_ms) {
            (0, None) => {
                return Err(AgentError::new(ErrorCode::BadArgument, "A scene that loops (repeat 0) needs a duration.")
                    .with_hint("e.g. --for 2m"))
            }
            // Runs that end sooner end it sooner: no light is held after
            // its last step.
            (0, Some(ms)) => signal_duration_ms(ms)?.as_millis() as u64,
            (n, Some(ms)) => (signal_duration_ms(ms)?.as_millis() as u64).min(length_ms * u64::from(n)),
            (n, None) => (length_ms * u64::from(n)).min(max),
        };
        let id = self.id.as_deref().map(SignalId::parse).transpose()?;
        let save = self.save.as_deref().map(pattern_name).transpose()?;
        let play = self.play.unwrap_or(true);
        if !play && save.is_none() {
            return Err(AgentError::new(ErrorCode::BadArgument, "A scene that is not played must be saved."));
        }
        Ok(Scene { steps, length_ms, repeat, duration: Duration::from_millis(total), id, save, play })
    }

    /// The scene as it is kept under a name: its steps as checked (keys,
    /// colours and effects in their plain form, every start and length
    /// written out) and how it runs, without what this one call asked
    /// (`id`, `save`, `play`). Its size has a bound: 64 short steps.
    pub fn to_pattern(&self) -> Result<SceneArgs, AgentError> {
        let scene = self.validate()?;
        let steps = scene.steps.iter().map(SceneStep::to_args).collect();
        Ok(SceneArgs { steps, repeat: self.repeat, for_ms: self.for_ms, ..SceneArgs::default() })
    }
}

impl SceneStep {
    /// The step as typed, in its plain form.
    pub fn to_args(&self) -> SceneStepArgs {
        let kind = self.effect.kind();
        let moves = kind != crate::values::EffectKind::Solid;
        SceneStepArgs {
            keys: Some(self.keys.to_string()),
            color: self.color.hex(),
            effect: moves.then(|| kind.as_str().to_string()),
            direction: self.effect.direction().map(|d| d.as_str().to_string()),
            speed: moves.then(|| self.effect.speed()),
            at_ms: Some(self.at_ms),
            for_ms: Some(self.for_ms),
        }
    }
}

/// What `pattern` does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternAction {
    /// The agent's patterns.
    List,
    /// Play one by its name.
    Play,
    /// Forget one.
    Delete,
}

impl PatternAction {
    pub const ALL: [PatternAction; 3] = [Self::List, Self::Play, Self::Delete];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Play => "play",
            Self::Delete => "delete",
        }
    }

    pub fn parse(input: &str) -> Result<Self, AgentError> {
        let s = input.trim();
        Self::ALL.into_iter().find(|a| a.as_str().eq_ignore_ascii_case(s)).ok_or_else(|| {
            AgentError::new(ErrorCode::BadValue, format!("'{}' is not a pattern action.", crate::values::shown(input)))
                .with_hint("Use list, play or delete.")
        })
    }
}

/// `pattern list|play|delete`: the scenes an agent saved. As typed;
/// [`PatternArgs::validate`] checks it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PatternArgs {
    pub action: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// `play`: instead of the saved number of runs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repeat: Option<u32>,
    /// `play`: instead of the saved duration.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub for_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

/// A checked `pattern`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern {
    pub action: PatternAction,
    pub name: Option<String>,
    pub repeat: Option<u32>,
    pub for_ms: Option<u64>,
    pub id: Option<SignalId>,
}

impl PatternArgs {
    pub fn validate(&self) -> Result<Pattern, AgentError> {
        let action = PatternAction::parse(&self.action)?;
        let name = self.name.as_deref().map(pattern_name).transpose()?;
        match (action, &name) {
            (PatternAction::List, Some(_)) => {
                return Err(AgentError::new(ErrorCode::BadArgument, "pattern list takes no name."))
            }
            (PatternAction::Play | PatternAction::Delete, None) => {
                return Err(AgentError::new(ErrorCode::BadArgument, "Name the pattern.")
                    .with_hint("keymotion-cli pattern list shows yours."))
            }
            _ => {}
        }
        let played = self.repeat.is_some() || self.for_ms.is_some() || self.id.is_some();
        if played && action != PatternAction::Play {
            return Err(AgentError::new(ErrorCode::BadArgument, "Only pattern play takes --repeat, --for and --id."));
        }
        let id = self.id.as_deref().map(SignalId::parse).transpose()?;
        Ok(Pattern { action, name, repeat: self.repeat, for_ms: self.for_ms, id })
    }
}

/// `spell <word>`: the word written on the keyboard, one key after
/// another. As typed; [`SpellArgs::validate`] checks it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpellArgs {
    pub text: String,
    /// Default: white.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// 1 (slow) to 5 (fast); default 3.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed: Option<u32>,
    /// How many times the word is written (default 1).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub times: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

/// A checked `spell`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spell {
    pub text: String,
    pub color: Color,
    pub speed: u32,
    pub times: u32,
    pub id: Option<SignalId>,
}

impl SpellArgs {
    pub fn validate(&self) -> Result<Spell, AgentError> {
        let text = self.text.trim();
        if text.is_empty() {
            return Err(AgentError::new(ErrorCode::BadArgument, "Give a word to spell, e.g. spell \"DONE\"."));
        }
        if text.contains('\n') {
            return Err(AgentError::new(ErrorCode::TextTooLong, "A word to spell is one line."));
        }
        // Emoji, joiners and marks are fine: what has no key is skipped.
        if let Some(c) = text.chars().find(|c| c.is_control()) {
            return Err(AgentError::new(
                ErrorCode::BadText,
                format!("The text has a control character (U+{:04X}).", u32::from(c)),
            ));
        }
        let shown = crate::letters::clusters(text).len();
        if shown > MAX_SPELL_CHARS {
            return Err(AgentError::new(
                ErrorCode::TextTooLong,
                format!("The text has {shown} characters; at most {MAX_SPELL_CHARS} are spelled."),
            ));
        }
        let color = self.color.as_deref().map(Color::parse).transpose()?.unwrap_or(Color::rgb(255, 255, 255));
        let speed = self.speed.unwrap_or(3);
        if !(1..=5).contains(&speed) {
            return Err(AgentError::new(ErrorCode::BadValue, format!("Speed {speed} is out of range; use 1 to 5.")));
        }
        let times = self.times.unwrap_or(1);
        if !(1..=MAX_SPELL_TIMES).contains(&times) {
            return Err(AgentError::new(
                ErrorCode::BadValue,
                format!("A word is written 1 to {MAX_SPELL_TIMES} times."),
            ));
        }
        let id = self.id.as_deref().map(SignalId::parse).transpose()?;
        Ok(Spell { text: text.to_string(), color, speed, times, id })
    }
}

// ----------------------------------------------- reminders and meetings

/// The longest title of a reminder, as the Reminders page has it.
pub const MAX_REMINDER_TITLE_CHARS: usize = 40;
/// An agent's reminder comes this soon at the earliest, and this late at
/// the latest: 1 minute to 7 days.
pub const MIN_REMINDER_MS: u64 = 60_000;
pub const MAX_REMINDER_MS: u64 = 7 * 24 * 60 * 60_000;
/// The longest id of a reminder.
pub const MAX_REMINDER_ID_LEN: usize = 32;

/// `remind <action>`: the reminders agents set. As typed;
/// [`RemindArgs::validate`] checks it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RemindArgs {
    /// `add`, `list` or `cancel`.
    pub action: String,
    /// `add`: what to remind the user of.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// `add`: this long from now, or `at` a time of the user's clock
    /// (`15:30`, `2027-01-31 15:30`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// `cancel`: which one, from `add` or `list`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

/// When an agent's reminder comes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemindWhen {
    In(Duration),
    /// A time of the user's clock, in minutes after midnight: today, or on
    /// a date (year, month, day). Whether there is such a day is the app's
    /// to say.
    At {
        date: Option<(i16, i8, i8)>,
        minute: u16,
    },
}

/// A checked `remind`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Remind {
    Add { title: String, when: RemindWhen },
    List,
    Cancel { id: String },
}

impl RemindArgs {
    pub fn validate(&self) -> Result<Remind, AgentError> {
        let wrong = |message: &str| AgentError::new(ErrorCode::BadArgument, message);
        let timed = self.title.is_some() || self.in_ms.is_some() || self.at.is_some();
        let extra = |does: &str| Err(wrong(&format!("remind {does} was given something it does not take.")));
        match self.action.trim().to_ascii_lowercase().as_str() {
            "list" if timed || self.id.is_some() => extra("list"),
            "list" => Ok(Remind::List),
            "cancel" if timed => extra("cancel"),
            "cancel" => {
                let id = self.id.as_deref().map(str::trim).unwrap_or_default();
                let plain = !id.is_empty()
                    && id.len() <= MAX_REMINDER_ID_LEN
                    && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
                if !plain {
                    return Err(AgentError::new(ErrorCode::BadId, "That is not a reminder's id.")
                        .with_hint("keymotion-cli remind list shows the ids."));
                }
                Ok(Remind::Cancel { id: id.to_string() })
            }
            "add" if self.id.is_some() => extra("add"),
            "add" => {
                let title = self.title.as_deref().map(str::trim).unwrap_or_default();
                check_text(title, MAX_REMINDER_TITLE_CHARS, 1)?;
                let when = match (self.in_ms, self.at.as_deref()) {
                    (Some(_), Some(_)) => return Err(wrong("Give --in or --at, not both.")),
                    (None, None) => {
                        return Err(wrong("When? Give --in or --at.")
                            .with_hint("e.g. --in 20m, --at 15:30 or --at \"2027-01-31 15:30\""))
                    }
                    (Some(ms), None) if !(MIN_REMINDER_MS..=MAX_REMINDER_MS).contains(&ms) => {
                        return Err(AgentError::new(
                            ErrorCode::BadDuration,
                            "A reminder comes 1 minute to 7 days (168h) from now.",
                        ))
                    }
                    (Some(ms), None) => RemindWhen::In(Duration::from_millis(ms)),
                    (None, Some(at)) => clock_time(at)?,
                };
                Ok(Remind::Add { title: title.to_string(), when })
            }
            _ => Err(AgentError::new(
                ErrorCode::BadValue,
                format!("'{}' is not something remind does.", crate::values::shown(&self.action)),
            )
            .with_hint("Use add, list or cancel.")),
        }
    }
}

/// `15:30` or `2027-01-31 15:30` (a `T` between them too).
fn clock_time(input: &str) -> Result<RemindWhen, AgentError> {
    fn number<T: std::str::FromStr>(text: &str, digits: std::ops::RangeInclusive<usize>) -> Option<T> {
        let plain = digits.contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit());
        plain.then(|| text.parse().ok()).flatten()
    }
    fn read(text: &str) -> Option<RemindWhen> {
        let (date, clock) = match text.split_once([' ', 'T']) {
            Some((date, clock)) => (Some(date), clock.trim_start()),
            None => (None, text),
        };
        let (h, m) = clock.split_once(':')?;
        let (h, m) = (number::<u16>(h, 1..=2)?, number::<u16>(m, 2..=2)?);
        if h > 23 || m > 59 {
            return None;
        }
        let date = match date {
            None => None,
            Some(date) => {
                let mut parts = date.split('-');
                let day = (
                    number::<i16>(parts.next()?, 4..=4)?,
                    number::<i8>(parts.next()?, 2..=2)?,
                    number::<i8>(parts.next()?, 2..=2)?,
                );
                if parts.next().is_some() {
                    return None;
                }
                Some(day)
            }
        };
        Some(RemindWhen::At { date, minute: h * 60 + m })
    }
    read(input.trim()).ok_or_else(|| {
        AgentError::new(ErrorCode::BadValue, format!("'{}' is not a time.", crate::values::shown(input)))
            .with_hint("The user's clock, 24 hours: 15:30 for today, or \"2027-01-31 15:30\".")
    })
}

/// `calendar`: when the user's meetings are in the next 24 hours.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarArgs {}

// ----------------------------------------------- keys and macros

/// Changes in one proposal: the user sees every one of them before they
/// open it.
pub const MAX_KEY_CHANGES: usize = 24;
/// Macros among them: what each presses stands above the button that opens the
/// proposal.
pub const MAX_KEY_MACROS: usize = 4;
/// Presses in one macro of a proposal.
pub const MAX_MACRO_PRESSES: usize = 20;
/// The longest name of a macro in a proposal: the only words of the agent's
/// that the user is shown.
pub const MAX_MACRO_NAME_CHARS: usize = 24;
/// The longest `does` and `macro`, as typed.
const MAX_DOES_CHARS: usize = 64;
const MAX_MACRO_CHARS: usize = 400;

/// One key of a proposal. What `does` and `macro` can say is the app's to
/// know: it has the list of keys.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct KeyChangeArgs {
    /// The key's id, from `keys`.
    pub key: String,
    /// `fn` for what it does together with Fn.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layer: Option<String>,
    /// `ctrl+shift+m`, `mute`, `mouse-left`, `nothing`, `default`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub does: Option<String>,
    /// Or what it presses one after another: `ctrl+k, ctrl+c`.
    #[serde(rename = "macro", skip_serializing_if = "Option::is_none")]
    pub macro_: Option<String>,
    /// What the macro is called.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// `keymap <action>`: what the keys do, and changes the user may save. As
/// typed; [`KeymapArgs::validate`] checks it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeymapArgs {
    /// `list`, `propose`, `request` or `withdraw`.
    pub action: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<KeyChangeArgs>,
    /// `request` and `withdraw`: which proposal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

/// What a key should do, as typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyDoes {
    One(String),
    Macro { name: String, presses: String },
}

/// A checked change of one key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyChange {
    pub key: String,
    /// What it does together with Fn.
    pub fn_layer: bool,
    pub does: KeyDoes,
}

/// A checked `keymap`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeymapAsk {
    List,
    Propose(Vec<KeyChange>),
    Request { id: String },
    Withdraw { id: String },
}

impl KeyChangeArgs {
    fn validate(&self) -> Result<KeyChange, AgentError> {
        let bad = |why: String| AgentError::new(ErrorCode::BadValue, why);
        let key = self.key.trim().to_ascii_lowercase();
        let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'-';
        if key.is_empty() || key.len() > crate::keys::MAX_KEY_ID_LEN || !key.bytes().all(plain) {
            return Err(AgentError::new(
                ErrorCode::BadKeys,
                format!("'{}' is not a key's id.", crate::values::shown(&self.key)),
            )
            .with_hint("keymotion-cli keys lists them: f9, kp-plus, caps."));
        }
        let fn_layer = match self.layer.as_deref().map(str::trim) {
            None | Some("") => false,
            Some(l) if l.eq_ignore_ascii_case("main") => false,
            Some(l) if l.eq_ignore_ascii_case("fn") => true,
            Some(_) => return Err(bad(format!("{key}: the layer is main or fn."))),
        };
        let text = |what: &str, text: &str, most: usize| {
            let text = text.trim().to_ascii_lowercase();
            match text.chars().count() {
                0 => Err(bad(format!("{key}: {what} is empty."))),
                n if n > most => Err(AgentError::new(
                    ErrorCode::TextTooLong,
                    format!("{key}: {what} has more than {most} characters."),
                )),
                _ => Ok(text),
            }
        };
        let does = match (&self.does, &self.macro_) {
            (Some(does), None) if self.name.is_none() => KeyDoes::One(text("does", does, MAX_DOES_CHARS)?),
            (Some(_), None) => return Err(bad(format!("{key}: only a macro has a name."))),
            (None, Some(presses)) => {
                let name = self.name.as_deref().map(str::trim).unwrap_or_default();
                if name.is_empty() {
                    return Err(bad(format!("{key}: give the macro a name, in the user's language.")));
                }
                check_text(name, MAX_MACRO_NAME_CHARS, 1)?;
                KeyDoes::Macro { name: name.to_string(), presses: text("macro", presses, MAX_MACRO_CHARS)? }
            }
            _ => return Err(bad(format!("{key}: say what it does, with \"does\" or with \"macro\" and \"name\"."))),
        };
        Ok(KeyChange { key, fn_layer, does })
    }
}

impl KeymapArgs {
    pub fn validate(&self) -> Result<KeymapAsk, AgentError> {
        let wrong = |message: &str| AgentError::new(ErrorCode::BadArgument, message);
        let id = || {
            let id = self.id.as_deref().map(str::trim).unwrap_or_default();
            let plain = !id.is_empty() && id.len() <= 32 && id.bytes().all(|b| b.is_ascii_alphanumeric());
            plain.then(|| id.to_string()).ok_or_else(|| {
                AgentError::new(ErrorCode::BadId, "That is not a proposal's id.")
                    .with_hint("keymap propose gives it: \"request\" in its answer.")
            })
        };
        let action = self.action.trim().to_ascii_lowercase();
        let extra = match action.as_str() {
            "propose" => self.id.is_some(),
            "request" | "withdraw" => !self.changes.is_empty(),
            _ => self.id.is_some() || !self.changes.is_empty(),
        };
        if extra {
            return Err(wrong("That is not for this keymap command."));
        }
        match action.as_str() {
            "list" => Ok(KeymapAsk::List),
            "request" => Ok(KeymapAsk::Request { id: id()? }),
            "withdraw" => Ok(KeymapAsk::Withdraw { id: id()? }),
            "propose" => {
                if self.changes.is_empty() {
                    return Err(wrong("There is no change in the proposal."));
                }
                if self.changes.len() > MAX_KEY_CHANGES {
                    return Err(AgentError::new(
                        ErrorCode::TooLarge,
                        format!("A proposal has at most {MAX_KEY_CHANGES} keys, so that the user can look at each."),
                    ));
                }
                let changes = self.changes.iter().map(KeyChangeArgs::validate).collect::<Result<Vec<_>, _>>()?;
                if changes.iter().filter(|c| matches!(c.does, KeyDoes::Macro { .. })).count() > MAX_KEY_MACROS {
                    return Err(AgentError::new(
                        ErrorCode::TooLarge,
                        format!("A proposal has at most {MAX_KEY_MACROS} macros, so that the user can read them."),
                    ));
                }
                for (i, c) in changes.iter().enumerate() {
                    if changes[..i].iter().any(|b| b.key == c.key && b.fn_layer == c.fn_layer) {
                        return Err(AgentError::new(ErrorCode::BadValue, format!("{} is there twice.", c.key)));
                    }
                }
                Ok(KeymapAsk::Propose(changes))
            }
            _ => Err(AgentError::new(
                ErrorCode::BadValue,
                format!("'{}' is not something keymap does.", crate::values::shown(&self.action)),
            )
            .with_hint("Use list, propose, request or withdraw.")),
        }
    }
}

/// Every command of protocol v1, with its arguments as typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Hello(HelloArgs),
    Status(StatusArgs),
    Keys(KeysArgs),
    Signal(SignalArgs),
    Light(LightArgs),
    Clear(ClearArgs),
    Log(LogArgs),
    SettingsGet(SettingsGetArgs),
    SettingsSet(SettingsSetArgs),
    Progress(ProgressArgs),
    Hook(HookArgs),
    Focus(FocusArgs),
    Profile(ProfileArgs),
    Card(CardArgs),
    Scene(SceneArgs),
    Pattern(PatternArgs),
    Spell(SpellArgs),
    Remind(RemindArgs),
    Calendar(CalendarArgs),
    Keymap(KeymapArgs),
}

impl Command {
    /// Every command name of this build.
    pub const NAMES: [&'static str; 20] = [
        "hello",
        "status",
        "keys",
        "signal",
        "light",
        "clear",
        "log",
        "settings_get",
        "settings_set",
        "progress",
        "hook",
        "focus",
        "profile",
        "card",
        "scene",
        "pattern",
        "spell",
        "remind",
        "calendar",
        "keymap",
    ];

    /// The `cmd` string.
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Hello(_) => "hello",
            Self::Status(_) => "status",
            Self::Keys(_) => "keys",
            Self::Signal(_) => "signal",
            Self::Light(_) => "light",
            Self::Clear(_) => "clear",
            Self::Log(_) => "log",
            Self::SettingsGet(_) => "settings_get",
            Self::SettingsSet(_) => "settings_set",
            Self::Progress(_) => "progress",
            Self::Hook(_) => "hook",
            Self::Focus(_) => "focus",
            Self::Profile(_) => "profile",
            Self::Card(_) => "card",
            Self::Scene(_) => "scene",
            Self::Pattern(_) => "pattern",
            Self::Spell(_) => "spell",
            Self::Remind(_) => "remind",
            Self::Calendar(_) => "calendar",
            Self::Keymap(_) => "keymap",
        }
    }

    /// The `args` object.
    pub fn args(&self) -> Map<String, Value> {
        let value = match self {
            Self::Hello(a) => serde_json::to_value(a),
            Self::Status(a) => serde_json::to_value(a),
            Self::Keys(a) => serde_json::to_value(a),
            Self::Signal(a) => serde_json::to_value(a),
            Self::Light(a) => serde_json::to_value(a),
            Self::Clear(a) => serde_json::to_value(a),
            Self::Log(a) => serde_json::to_value(a),
            Self::SettingsGet(a) => serde_json::to_value(a),
            Self::SettingsSet(a) => serde_json::to_value(a),
            Self::Progress(a) => serde_json::to_value(a),
            Self::Hook(a) => serde_json::to_value(a),
            Self::Focus(a) => serde_json::to_value(a),
            Self::Profile(a) => serde_json::to_value(a),
            Self::Card(a) => serde_json::to_value(a),
            Self::Scene(a) => serde_json::to_value(a),
            Self::Pattern(a) => serde_json::to_value(a),
            Self::Spell(a) => serde_json::to_value(a),
            Self::Remind(a) => serde_json::to_value(a),
            Self::Calendar(a) => serde_json::to_value(a),
            Self::Keymap(a) => serde_json::to_value(a),
        };
        // Plain structs of strings and numbers always serialize to objects.
        match value {
            Ok(Value::Object(map)) => map,
            _ => Map::new(),
        }
    }

    /// From `cmd` and `args`.
    pub fn from_parts(cmd: &str, args: &Map<String, Value>) -> Result<Self, AgentError> {
        fn typed<T: serde::de::DeserializeOwned>(cmd: &str, args: &Map<String, Value>) -> Result<T, AgentError> {
            serde_json::from_value(Value::Object(args.clone())).map_err(|e| {
                AgentError::new(ErrorCode::BadRequest, format!("The arguments of '{cmd}' are malformed: {e}"))
            })
        }
        Ok(match cmd {
            "hello" => Self::Hello(typed(cmd, args)?),
            "status" => Self::Status(typed(cmd, args)?),
            "keys" => Self::Keys(typed(cmd, args)?),
            "signal" => Self::Signal(typed(cmd, args)?),
            "light" => Self::Light(typed(cmd, args)?),
            "clear" => Self::Clear(typed(cmd, args)?),
            "log" => Self::Log(typed(cmd, args)?),
            "settings_get" => Self::SettingsGet(typed(cmd, args)?),
            "settings_set" => Self::SettingsSet(typed(cmd, args)?),
            "progress" => Self::Progress(typed(cmd, args)?),
            "hook" => Self::Hook(typed(cmd, args)?),
            "focus" => Self::Focus(typed(cmd, args)?),
            "profile" => Self::Profile(typed(cmd, args)?),
            "card" => Self::Card(typed(cmd, args)?),
            "scene" => Self::Scene(typed(cmd, args)?),
            "pattern" => Self::Pattern(typed(cmd, args)?),
            "spell" => Self::Spell(typed(cmd, args)?),
            "remind" => Self::Remind(typed(cmd, args)?),
            "calendar" => Self::Calendar(typed(cmd, args)?),
            "keymap" => Self::Keymap(typed(cmd, args)?),
            _ => {
                return Err(AgentError::new(
                    ErrorCode::UnknownCommand,
                    format!("This Keymotion does not know the command '{}'.", crate::values::shown(cmd)),
                )
                .with_hint("Update Keymotion."))
            }
        })
    }
}

// --------------------------------------------------------------- serving

/// A request the app is asked to carry out, after `hello`.
#[derive(Debug, Clone, Copy)]
pub struct Call<'a> {
    pub peer: &'a Peer,
    pub source: &'a SourceName,
    pub id: &'a str,
}

/// One connection's state on the server side: the line-by-line protocol
/// without the pipe, so it can be tested anywhere.
#[derive(Debug, Clone)]
pub struct Session {
    info: Arc<ServerInfo>,
    /// The versions this server speaks.
    protocols: ProtocolRange,
    peer: Option<Peer>,
}

impl Session {
    pub fn new(info: Arc<ServerInfo>) -> Self {
        Self { info, protocols: SUPPORTED_PROTOCOLS, peer: None }
    }

    /// A session of a build that speaks `protocols`, to test how versions
    /// meet.
    #[cfg(test)]
    fn speaking(mut self, protocols: ProtocolRange) -> Self {
        self.protocols = protocols;
        self
    }

    /// The client, once it said `hello`.
    pub fn peer(&self) -> Option<&Peer> {
        self.peer.as_ref()
    }

    /// The version of this connection's messages: [`HELLO_VERSION`] until
    /// `hello`, then the one it agreed on.
    pub fn version(&self) -> u32 {
        self.peer.as_ref().map_or(HELLO_VERSION, |peer| peer.protocol)
    }

    /// Answer one line. `hello` (always `v: 1`) is answered here; any other
    /// command goes to `handler`, but only after `hello` and only in the
    /// version it agreed on. The answer echoes the request id and carries
    /// the request's version.
    pub fn handle_line(
        &mut self,
        line: &str,
        handler: impl FnOnce(Call<'_>, Command) -> Result<Value, AgentError>,
    ) -> String {
        let request = match Request::decode(line) {
            Ok(request) => request,
            Err(refusal) => return Response::error(refusal.id, refusal.error).with_version(self.version()).to_line(),
        };
        let id = request.id.as_str();
        if request.cmd == "hello" {
            return self.hello(&request).with_version(HELLO_VERSION).to_line();
        }
        let Some(peer) = &self.peer else {
            let e = AgentError::new(ErrorCode::BadRequest, "The first request on a connection must be hello.");
            return Response::error(id, e).with_version(HELLO_VERSION).to_line();
        };
        let response = if request.v != peer.protocol {
            Response::error(
                id,
                AgentError::new(
                    ErrorCode::ProtocolMismatch,
                    format!("This connection agreed on protocol {}, the request uses {}.", peer.protocol, request.v),
                ),
            )
        } else {
            match (request.command(), request.source_name()) {
                (Err(e), _) | (_, Err(e)) => Response::error(id, e),
                (Ok(command), Ok(source)) => {
                    Response::from_result(id, handler(Call { peer, source: &source, id }, command))
                }
            }
        };
        response.with_version(peer.protocol).to_line()
    }

    fn hello(&mut self, request: &Request) -> Response {
        let id = request.id.as_str();
        if request.v != HELLO_VERSION {
            let e = AgentError::new(
                ErrorCode::ProtocolMismatch,
                format!("hello travels as v {HELLO_VERSION}, this one as v {}.", request.v),
            );
            return Response::error(id, e);
        }
        let args = match request.command() {
            Ok(Command::Hello(args)) => args,
            Ok(_) => {
                return Response::error(id, AgentError::new(ErrorCode::Internal, "hello was read as another command."))
            }
            Err(e) => return Response::error(id, e),
        };
        match answer_hello(&args, &self.info, self.protocols) {
            Ok((data, peer)) => {
                self.peer = Some(peer);
                Response::ok(id, data)
            }
            Err(e) => Response::error(id, e),
        }
    }
}

/// The answer to a line that was too long to read; the server closes the
/// connection after it.
pub fn too_long_line() -> String {
    Response::error(
        "",
        AgentError::new(ErrorCode::TooLarge, format!("The request is longer than {MAX_LINE_BYTES} bytes.")),
    )
    .with_version(HELLO_VERSION)
    .to_line()
}

/// The answer to a line that is not UTF-8 text; the server closes the
/// connection after it.
pub fn not_text_line() -> String {
    Response::error("", AgentError::new(ErrorCode::BadRequest, "The request is not UTF-8 text."))
        .with_version(HELLO_VERSION)
        .to_line()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn source() -> SourceName {
        SourceName::parse("claude-code:3f9a").unwrap()
    }

    fn hello_args() -> HelloArgs {
        HelloArgs { client: "keymotion-cli".into(), version: "1.2.0".into(), protocol: SUPPORTED_PROTOCOLS }
    }

    fn info() -> Arc<ServerInfo> {
        Arc::new(ServerInfo { version: "1.2.0".into(), channel: Channel::Store })
    }

    #[test]
    fn requests_round_trip() {
        let commands = [
            Command::Hello(hello_args()),
            Command::Status(StatusArgs {}),
            Command::Keys(KeysArgs {}),
            Command::Signal(SignalArgs { name: "done".into(), for_ms: Some(120_000), ..Default::default() }),
            Command::Light(LightArgs {
                keys: Some("f1-f12".into()),
                color: "amber".into(),
                effect: Some("wave".into()),
                direction: Some("left".into()),
                speed: Some(4),
                times: Some(2),
                id: Some("build".into()),
                ..Default::default()
            }),
            Command::Clear(ClearArgs { id: Some("build".into()) }),
            Command::Clear(ClearArgs::default()),
            Command::Log(LogArgs { limit: Some(5) }),
            Command::SettingsGet(SettingsGetArgs { key: None }),
            Command::SettingsSet(SettingsSetArgs {
                values: [("signals.done.color".to_string(), json!("green")), ("night.on".to_string(), json!(true))]
                    .into_iter()
                    .collect(),
            }),
            Command::Progress(ProgressArgs {
                percent: Some(42.5),
                label: Some("Tests".into()),
                keys: Some("numbers".into()),
                ..Default::default()
            }),
            Command::Hook(HookArgs {
                event: "attention".into(),
                agent: Some("claude-code".into()),
                label: Some("klavye".into()),
                calls: vec!["3f9a0c1d2b4e5f60".into()],
                working: false,
            }),
            Command::Hook(HookArgs { event: "done".into(), working: true, ..Default::default() }),
            Command::Hook(HookArgs { event: "answered".into(), ..Default::default() }),
            Command::Focus(FocusArgs { action: "start".into(), for_ms: Some(50 * 60_000) }),
            Command::Focus(FocusArgs { action: "status".into(), for_ms: None }),
            Command::Profile(ProfileArgs { action: "list".into(), ..Default::default() }),
            Command::Profile(ProfileArgs {
                action: "apply".into(),
                name: Some("Gaming".into()),
                write_flash: true,
                ..Default::default()
            }),
            Command::Card(CardArgs {
                text: Some("Build passed".into()),
                title: Some("CI".into()),
                image: Some(crate::image::encode(&crate::image::samples::png(240, 135, false))),
                color: Some("green".into()),
                for_ms: Some(60_000),
                write_flash: true,
                wait_ms: Some(10_000),
            }),
            Command::Scene(SceneArgs {
                steps: vec![
                    SceneStepArgs {
                        keys: Some("f1".into()),
                        color: "red".into(),
                        for_ms: Some(300),
                        ..Default::default()
                    },
                    SceneStepArgs {
                        keys: Some("f2".into()),
                        color: "off".into(),
                        effect: Some("pulse".into()),
                        at_ms: Some(100),
                        ..Default::default()
                    },
                ],
                repeat: Some(2),
                save: Some("deploy".into()),
                ..Default::default()
            }),
            Command::Pattern(PatternArgs { action: "play".into(), name: Some("deploy".into()), ..Default::default() }),
            Command::Spell(SpellArgs { text: "OK".into(), speed: Some(4), times: Some(2), ..Default::default() }),
            Command::Remind(RemindArgs {
                action: "add".into(),
                title: Some("Dağıtıma bak".into()),
                in_ms: Some(20 * 60_000),
                ..Default::default()
            }),
            Command::Remind(RemindArgs { action: "cancel".into(), id: Some("a19f0c".into()), ..Default::default() }),
            Command::Calendar(CalendarArgs {}),
            Command::Keymap(KeymapArgs { action: "list".into(), ..Default::default() }),
            Command::Keymap(KeymapArgs { action: "request".into(), id: Some("k1".into()), ..Default::default() }),
            Command::Keymap(KeymapArgs {
                action: "propose".into(),
                changes: vec![
                    KeyChangeArgs { key: "kp-plus".into(), does: Some("mute".into()), ..Default::default() },
                    KeyChangeArgs {
                        key: "f9".into(),
                        layer: Some("fn".into()),
                        macro_: Some("ctrl+k, ctrl+c".into()),
                        name: Some("Yorum satırı".into()),
                        ..Default::default()
                    },
                ],
                id: None,
            }),
        ];
        for (i, command) in commands.iter().enumerate() {
            let request = Request::new(1, i.to_string(), &source(), command);
            let line = request.to_line().unwrap();
            assert!(!line.contains('\n'));
            let back = Request::decode(&line).unwrap();
            assert_eq!(back, request);
            assert_eq!(&back.command().unwrap(), command);
            assert!(Command::NAMES.contains(&command.name()));
        }
    }

    #[test]
    fn a_proposal_is_short_enough_to_look_at() {
        let one =
            |key: &str, does: &str| KeyChangeArgs { key: key.into(), does: Some(does.into()), ..Default::default() };
        let ask = |changes: Vec<KeyChangeArgs>| KeymapArgs { action: "propose".into(), changes, id: None }.validate();
        let code = |change: KeyChangeArgs| ask(vec![change]).unwrap_err().code;
        assert_eq!(
            ask(vec![one(" F9 ", " Ctrl+M ")]),
            Ok(KeymapAsk::Propose(vec![KeyChange {
                key: "f9".into(),
                fn_layer: false,
                does: KeyDoes::One("ctrl+m".into())
            }]))
        );
        let played = KeyChangeArgs {
            key: "kp1".into(),
            layer: Some("FN".into()),
            macro_: Some("Ctrl+K, Ctrl+C".into()),
            name: Some(" Yorum satırı ".into()),
            does: None,
        };
        assert_eq!(
            ask(vec![played.clone()]),
            Ok(KeymapAsk::Propose(vec![KeyChange {
                key: "kp1".into(),
                fn_layer: true,
                does: KeyDoes::Macro { name: "Yorum satırı".into(), presses: "ctrl+k, ctrl+c".into() }
            }]))
        );
        let long = "x".repeat(40);
        for bad in ["", "a b", "f9;", "ş", long.as_str()] {
            assert_eq!(code(one(bad, "mute")), ErrorCode::BadKeys, "{bad:?}");
        }
        assert_eq!(code(KeyChangeArgs { layer: Some("2".into()), ..one("f9", "mute") }), ErrorCode::BadValue);
        assert_eq!(code(one("f9", " ")), ErrorCode::BadValue);
        assert_eq!(code(one("f9", &"a".repeat(65))), ErrorCode::TextTooLong);
        assert_eq!(code(KeyChangeArgs { does: None, ..one("f9", "") }), ErrorCode::BadValue);
        assert_eq!(code(KeyChangeArgs { name: Some("x".into()), ..one("f9", "mute") }), ErrorCode::BadValue);
        assert_eq!(code(KeyChangeArgs { does: Some("mute".into()), ..played.clone() }), ErrorCode::BadValue);
        // Its name is the one text of the agent's that the user reads there.
        assert_eq!(code(KeyChangeArgs { name: None, ..played.clone() }), ErrorCode::BadValue);
        assert_eq!(code(KeyChangeArgs { name: Some("x".repeat(25)), ..played.clone() }), ErrorCode::TextTooLong);
        for hidden in ["a\u{202e}b", "a\u{200b}b", "a\u{e0041}"] {
            let change = KeyChangeArgs { name: Some(hidden.into()), ..played.clone() };
            assert_eq!(code(change), ErrorCode::BadText, "{hidden:?}");
        }
        let many: Vec<_> = (1..=MAX_KEY_CHANGES).map(|n| one(&format!("k{n}"), "mute")).collect();
        assert!(ask(many.clone()).is_ok());
        assert_eq!(ask([many, vec![one("x", "mute")]].concat()).unwrap_err().code, ErrorCode::TooLarge);
        let macros = |n: usize| (1..=n).map(|n| KeyChangeArgs { key: format!("k{n}"), ..played.clone() }).collect();
        assert!(ask(macros(MAX_KEY_MACROS)).is_ok());
        assert_eq!(ask(macros(MAX_KEY_MACROS + 1)).unwrap_err().code, ErrorCode::TooLarge);
        assert_eq!(ask(vec![]).unwrap_err().code, ErrorCode::BadArgument);
        assert_eq!(ask(vec![one("f9", "mute"), one("F9", "stop")]).unwrap_err().code, ErrorCode::BadValue, "twice");
        let on_fn = KeyChangeArgs { layer: Some("fn".into()), ..one("f9", "stop") };
        assert!(ask(vec![one("f9", "mute"), on_fn]).is_ok(), "the same key with Fn is another");
        // A mistyped field is said, not left out.
        let typo = json!({"action": "propose", "changes": [{"key": "f9", "do": "mute"}]});
        let request = Request {
            cmd: "keymap".into(),
            args: typo.as_object().unwrap().clone(),
            ..Request::new(1, "1", &source(), &Command::Calendar(CalendarArgs {}))
        };
        assert_eq!(request.command().unwrap_err().code, ErrorCode::BadRequest);

        let other = |action: &str, id: Option<&str>| {
            KeymapArgs { action: action.into(), id: id.map(str::to_string), ..Default::default() }.validate()
        };
        assert_eq!(other("list", None), Ok(KeymapAsk::List));
        assert_eq!(other("request", Some("k1")), Ok(KeymapAsk::Request { id: "k1".into() }));
        assert_eq!(other("withdraw", Some("k1")), Ok(KeymapAsk::Withdraw { id: "k1".into() }));
        assert_eq!(other("request", None).unwrap_err().code, ErrorCode::BadId);
        assert_eq!(other("list", Some("k1")).unwrap_err().code, ErrorCode::BadArgument);
        assert_eq!(other("save", None).unwrap_err().code, ErrorCode::BadValue);
    }

    #[test]
    fn a_reminder_has_a_title_that_shows_and_one_time() {
        let add = |title: &str, in_ms, at: Option<&str>| {
            RemindArgs {
                action: "add".into(),
                title: Some(title.into()),
                in_ms,
                at: at.map(str::to_string),
                ..Default::default()
            }
            .validate()
        };
        let when = |at: &str| match add("x", None, Some(at)) {
            Ok(Remind::Add { when, .. }) => Ok(when),
            Ok(other) => panic!("{other:?}"),
            Err(e) => Err(e.code),
        };
        let m = 60_000;
        assert_eq!(
            add("  Dağıtıma bak ", Some(20 * m), None).unwrap(),
            Remind::Add { title: "Dağıtıma bak".into(), when: RemindWhen::In(Duration::from_secs(20 * 60)) }
        );
        assert_eq!(when("15:30"), Ok(RemindWhen::At { date: None, minute: 15 * 60 + 30 }));
        assert_eq!(when(" 7:05 "), Ok(RemindWhen::At { date: None, minute: 7 * 60 + 5 }));
        for at in ["2027-01-31 15:30", "2027-01-31T15:30"] {
            assert_eq!(when(at), Ok(RemindWhen::At { date: Some((2027, 1, 31)), minute: 15 * 60 + 30 }), "{at}");
        }
        for bad in
            ["", "15", "24:00", "15:60", "15:3", "3pm", "31-01-2027 15:30", "2027-1-31 15:30", "+1:30", "tomorrow"]
        {
            assert_eq!(when(bad), Err(ErrorCode::BadValue), "{bad:?}");
        }
        assert!(add("x", Some(m), None).is_ok() && add("x", Some(7 * 24 * 60 * m), None).is_ok());
        for ms in [0, m - 1, 7 * 24 * 60 * m + 1, u64::MAX] {
            assert_eq!(add("x", Some(ms), None).unwrap_err().code, ErrorCode::BadDuration, "{ms}");
        }
        assert_eq!(add("x", None, None).unwrap_err().code, ErrorCode::BadArgument);
        assert_eq!(add("x", Some(m), Some("15:30")).unwrap_err().code, ErrorCode::BadArgument);
        // The title goes in a Windows notification with Keymotion's name on it.
        assert!(add(&"ğ".repeat(40), Some(m), None).is_ok());
        assert_eq!(add(&"x".repeat(41), Some(m), None).unwrap_err().code, ErrorCode::TextTooLong);
        for bad in ["", "  ", "a\u{1b}[2J", "a\u{202e}b", "a\u{200b}b", "a\u{2028}b", "a\u{3164}", "a\u{e0041}"] {
            assert_eq!(add(bad, Some(m), None).unwrap_err().code, ErrorCode::BadText, "{bad:?}");
        }
        assert_eq!(add("a\nb", Some(m), None).unwrap_err().code, ErrorCode::TextTooLong, "one line");
        let args = |action: &str, id: Option<&str>, title: Option<&str>| {
            RemindArgs {
                action: action.into(),
                id: id.map(str::to_string),
                title: title.map(str::to_string),
                ..Default::default()
            }
            .validate()
        };
        assert_eq!(args("LIST", None, None), Ok(Remind::List));
        assert_eq!(args("cancel", Some(" a19f0c "), None), Ok(Remind::Cancel { id: "a19f0c".into() }));
        for (action, id, title) in
            [("list", Some("a1"), None), ("cancel", Some("a1"), Some("x")), ("list", None, Some("x"))]
        {
            assert_eq!(args(action, id, title).unwrap_err().code, ErrorCode::BadArgument, "{action}");
        }
        for id in [None, Some(""), Some("a b"), Some("../x")] {
            assert_eq!(args("cancel", id, None).unwrap_err().code, ErrorCode::BadId, "{id:?}");
        }
        assert_eq!(args("edit", None, None).unwrap_err().code, ErrorCode::BadValue);
    }

    #[test]
    fn the_wire_form_is_as_documented() {
        let request =
            Request::new(1, "7", &source(), &Command::Signal(SignalArgs { name: "done".into(), ..Default::default() }));
        assert_eq!(
            serde_json::to_value(&request).unwrap(),
            json!({"v":1,"id":"7","source":"claude-code:3f9a","cmd":"signal","args":{"name":"done"}})
        );
        let ok = Response::ok("7", json!({"shown": true}));
        assert_eq!(ok.to_line(), r#"{"v":1,"id":"7","ok":true,"data":{"shown":true}}"#);
        let err = Response::error(
            "8",
            AgentError::new(ErrorCode::RateLimited, "Too many requests.")
                .with_hint("Wait.")
                .with_retry_after(Duration::from_millis(250)),
        );
        assert_eq!(
            err.to_line(),
            r#"{"v":1,"id":"8","ok":false,"error":{"code":"rate_limited","message":"Too many requests.","hint":"Wait.","retry_after_ms":250}}"#
        );
        let bare = Response::error("9", AgentError::new(ErrorCode::NoKeyboard, "No keyboard."));
        assert_eq!(
            bare.to_line(),
            r#"{"v":1,"id":"9","ok":false,"error":{"code":"no_keyboard","message":"No keyboard."}}"#
        );
    }

    #[test]
    fn responses_round_trip() {
        let ok = Response::ok("1", json!({"a": [1, 2]}));
        assert_eq!(Response::decode(&ok.to_line(), 1).unwrap().into_result().unwrap(), json!({"a": [1, 2]}));
        assert_eq!(Response::decode(&Response::ok("1", ()).to_line(), 1).unwrap().into_result().unwrap(), json!({}));
        let err = Response::error("2", AgentError::new(ErrorCode::NeedsUsb, "Connect the cable.").with_hint("USB."));
        let e = Response::decode(&err.to_line(), 1).unwrap().into_result().unwrap_err();
        assert_eq!(e.code, ErrorCode::NeedsUsb);
        assert_eq!(e.exit_code(), 69);
        assert_eq!(e.hint.as_deref(), Some("USB."));
    }

    #[test]
    fn readers_ignore_unknown_fields() {
        let line = r#"{"v":1,"id":"3","source":"cli","cmd":"light","trace":"x","args":{"color":"red","glow":true,"keys":"esc"}}"#;
        let request = Request::decode(line).unwrap();
        let Command::Light(args) = request.command().unwrap() else { panic!() };
        assert_eq!(args.validate().unwrap().color, Color::rgb(0xFF, 0, 0));

        let answer = r#"{"v":1,"id":"3","ok":true,"data":{"app":"keymotion","version":"9.0.0","channel":"beta","protocol":1,"new":1},"extra":[]}"#;
        let data = Response::decode(answer, 1).unwrap().into_result().unwrap();
        let hello: HelloData = serde_json::from_value(data).unwrap();
        assert_eq!(hello.channel, Channel::Other, "a channel this build does not know");

        let refusal =
            r#"{"v":1,"id":"4","ok":false,"error":{"code":"new_code","message":"Something new.","detail":1}}"#;
        let e = Response::decode(refusal, 1).unwrap().into_result().unwrap_err();
        assert_eq!(e.code, ErrorCode::Internal);
        assert!(e.message.contains("new_code"));
    }

    #[test]
    fn missing_and_null_args_mean_none() {
        for line in [r#"{"v":1,"id":"1","cmd":"status"}"#, r#"{"v":1,"id":"1","cmd":"status","args":null}"#] {
            let request = Request::decode(line).unwrap();
            assert_eq!(request.source, "cli");
            assert_eq!(request.command().unwrap(), Command::Status(StatusArgs {}));
        }
    }

    #[test]
    fn bad_envelopes_are_refused_with_the_right_code() {
        let code = |line: &str| Request::decode(line).unwrap_err();
        assert_eq!(code("not json").error.code, ErrorCode::BadRequest);
        assert_eq!(code("[1]").error.code, ErrorCode::BadRequest);
        assert_eq!(code(r#"{"v":1,"cmd":"status"}"#).error.code, ErrorCode::BadRequest);
        assert_eq!(code(r#"{"v":1,"id":"a b","cmd":"status"}"#).error.code, ErrorCode::BadRequest);
        assert_eq!(code(r#"{"v":1,"id":7,"cmd":"status"}"#).error.code, ErrorCode::BadRequest);
        // Whether the version fits is the session's question; a missing one
        // is malformed.
        assert_eq!(Request::decode(r#"{"v":2,"id":"5","cmd":"status"}"#).unwrap().v, 2);
        assert_eq!(code(r#"{"id":"5","cmd":"status"}"#).error.code, ErrorCode::BadRequest);
        let no_cmd = code(r#"{"v":1,"id":"6"}"#);
        assert_eq!((no_cmd.id.as_str(), no_cmd.error.code), ("6", ErrorCode::BadRequest));
        assert_eq!(code(r#"{"v":1,"id":"6","cmd":"status","args":[1]}"#).error.code, ErrorCode::BadRequest);
        assert_eq!(code(r#"{"v":1,"id":"6","source":"a b","cmd":"status"}"#).error.code, ErrorCode::BadSource);
        let wrong_type = Request::decode(r#"{"v":1,"id":"6","cmd":"log","args":{"limit":"ten"}}"#).unwrap();
        assert_eq!(wrong_type.command().unwrap_err().code, ErrorCode::BadRequest);
        let unknown = Request::decode(r#"{"v":1,"id":"6","cmd":"teleport"}"#).unwrap();
        assert_eq!(unknown.command().unwrap_err().code, ErrorCode::UnknownCommand);
        assert_eq!(unknown.command().unwrap_err().exit_code(), 76);
    }

    #[test]
    fn lines_stop_at_64_kib() {
        let pad = |len: usize| {
            let head = r#"{"v":1,"id":"1","cmd":"status","args":{"pad":""#;
            let tail = r#""}}"#;
            format!("{head}{}{tail}", "x".repeat(len - head.len() - tail.len()))
        };
        assert!(Request::decode(&pad(MAX_LINE_BYTES)).is_ok());
        let refusal = Request::decode(&pad(MAX_LINE_BYTES + 1)).unwrap_err();
        assert_eq!(refusal.error.code, ErrorCode::TooLarge);

        let huge = Command::Light(LightArgs { color: "x".repeat(MAX_LINE_BYTES), ..Default::default() });
        assert_eq!(Request::new(1, "1", &source(), &huge).to_line().unwrap_err().code, ErrorCode::TooLarge);

        let big_answer = Response::ok("2", json!({ "pad": "x".repeat(MAX_LINE_BYTES) }));
        let line = big_answer.to_line();
        assert!(line.len() <= MAX_LINE_BYTES);
        let e = Response::decode(&line, 1).unwrap().into_result().unwrap_err();
        assert_eq!(e.code, ErrorCode::TooLarge);
        assert_eq!(Response::decode(&"x".repeat(MAX_LINE_BYTES + 1), 1).unwrap_err().code, ErrorCode::BadResponse);

        let refusal = Response::decode(&too_long_line(), 1).unwrap().into_result().unwrap_err();
        assert_eq!(refusal.code, ErrorCode::TooLarge);
        let refusal = Response::decode(&not_text_line(), 1).unwrap().into_result().unwrap_err();
        assert_eq!(refusal.code, ErrorCode::BadRequest);
    }

    #[test]
    fn protocol_negotiation() {
        let r = |min, max| ProtocolRange { min, max };
        assert_eq!(negotiate(r(1, 1), r(1, 1)).unwrap(), 1);
        assert_eq!(negotiate(r(1, 3), r(2, 5)).unwrap(), 3);
        let old_cli = negotiate(r(1, 1), r(2, 3)).unwrap_err();
        assert_eq!(old_cli.code, ErrorCode::ProtocolMismatch);
        assert_eq!(old_cli.exit_code(), 76);
        assert!(old_cli.hint.unwrap().contains("older than Keymotion"));
        let old_app = negotiate(r(2, 3), r(1, 1)).unwrap_err();
        assert!(old_app.hint.unwrap().contains("Update Keymotion"));
        assert!(negotiate(r(3, 1), r(1, 5)).is_err(), "an empty range");
    }

    #[test]
    fn signal_args_are_checked() {
        let ok = SignalArgs {
            name: "attention".into(),
            keys: Some("all".into()),
            color: Some("#ff8000".into()),
            effect: Some("flash".into()),
            times: Some(3),
            ..Default::default()
        }
        .validate()
        .unwrap();
        assert_eq!(ok.name, SignalName::Attention);
        assert_eq!(ok.effect.unwrap().times(), Some(3));
        assert_eq!(ok.duration, None);

        let plain = SignalArgs { name: "done".into(), ..Default::default() }.validate().unwrap();
        assert_eq!((plain.color, plain.effect, plain.keys), (None, None, None));

        let code = |a: SignalArgs| a.validate().unwrap_err().code;
        assert_eq!(code(SignalArgs::default()), ErrorCode::BadSignal);
        assert_eq!(
            code(SignalArgs { name: "done".into(), speed: Some(2), ..Default::default() }),
            ErrorCode::BadArgument
        );
        assert_eq!(
            code(SignalArgs {
                name: "done".into(),
                effect: Some("blink".into()),
                times: Some(2),
                for_ms: Some(1000),
                ..Default::default()
            }),
            ErrorCode::BadArgument
        );
        assert_eq!(
            code(SignalArgs { name: "done".into(), for_ms: Some(3 * 3_600_000), ..Default::default() }),
            ErrorCode::BadDuration
        );
        assert_eq!(
            code(SignalArgs { name: "done".into(), color: Some("teal".into()), ..Default::default() }),
            ErrorCode::BadColor
        );
        assert_eq!(
            code(SignalArgs { name: "done".into(), keys: Some("f1-".into()), ..Default::default() }),
            ErrorCode::BadKeys
        );
        assert_eq!(
            code(SignalArgs { name: "done".into(), id: Some("a b".into()), ..Default::default() }),
            ErrorCode::BadId
        );
    }

    #[test]
    fn light_args_are_checked() {
        let light = LightArgs { color: "red".into(), for_ms: Some(30_000), ..Default::default() }.validate().unwrap();
        assert!(light.keys.is_all());
        assert_eq!(light.effect, Effect::solid());
        assert_eq!(light.duration, Some(Duration::from_secs(30)));
        let code = |a: LightArgs| a.validate().unwrap_err().code;
        assert_eq!(code(LightArgs::default()), ErrorCode::BadArgument);
        assert_eq!(code(LightArgs { color: "red".into(), times: Some(2), ..Default::default() }), ErrorCode::BadEffect);
        assert_eq!(
            code(LightArgs { color: "red".into(), effect: Some("blink".into()), speed: Some(9), ..Default::default() }),
            ErrorCode::BadValue
        );
    }

    #[test]
    fn small_commands_are_checked() {
        assert_eq!(ClearArgs::default().validate().unwrap(), None);
        assert_eq!(ClearArgs { id: Some("Build".into()) }.validate().unwrap().unwrap().as_str(), "build");
        assert_eq!(LogArgs::default().validate().unwrap(), DEFAULT_LOG_LIMIT);
        assert_eq!(LogArgs { limit: Some(MAX_LOG_LIMIT) }.validate().unwrap(), MAX_LOG_LIMIT);
        assert_eq!(LogArgs { limit: Some(0) }.validate().unwrap_err().code, ErrorCode::BadValue);
        assert_eq!(LogArgs { limit: Some(MAX_LOG_LIMIT + 1) }.validate().unwrap_err().code, ErrorCode::BadValue);
        assert_eq!(
            SettingsGetArgs { key: Some("agents.screen".into()) }.validate().unwrap().as_deref(),
            Some("agents.screen")
        );
        assert_eq!(SettingsGetArgs { key: Some("../x".into()) }.validate().unwrap_err().code, ErrorCode::BadValue);
    }

    #[test]
    fn settings_set_takes_short_scalar_values_once_each() {
        let args = |pairs: &[(&str, Value)]| SettingsSetArgs {
            values: pairs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(),
        };
        let ok =
            args(&[("Signals.Done.Color", json!("#00ff00")), ("away.after", json!("5m")), ("night.on", json!(false))])
                .validate()
                .unwrap();
        assert_eq!(
            ok,
            vec![
                ("signals.done.color".to_string(), json!("#00ff00")),
                ("away.after".to_string(), json!("5m")),
                ("night.on".to_string(), json!(false)),
            ]
        );
        assert!(args(&[("progress.speed", json!(3))]).validate().is_ok());

        let code = |a: SettingsSetArgs| a.validate().unwrap_err().code;
        assert_eq!(code(SettingsSetArgs::default()), ErrorCode::BadArgument);
        assert_eq!(code(args(&[("a.b", json!([1]))])), ErrorCode::BadValue);
        assert_eq!(code(args(&[("a.b", json!({"x": 1}))])), ErrorCode::BadValue);
        assert_eq!(code(args(&[("a.b", Value::Null)])), ErrorCode::BadValue);
        assert_eq!(code(args(&[("a.b", json!("x".repeat(MAX_SETTING_TEXT_CHARS + 1)))])), ErrorCode::BadValue);
        assert_eq!(code(args(&[("a.b", json!("line\nbreak"))])), ErrorCode::BadValue);
        assert_eq!(code(args(&[("../x", json!(1))])), ErrorCode::BadValue);
        // Two spellings of one key.
        assert_eq!(code(args(&[("night.on", json!(true)), ("Night.On", json!(false))])), ErrorCode::BadArgument);
        let many: Vec<(String, Value)> = (0..=MAX_SETTINGS_PER_SET).map(|i| (format!("k{i}"), json!(i))).collect();
        assert_eq!(code(SettingsSetArgs { values: many.into_iter().collect() }), ErrorCode::BadArgument);
    }

    #[test]
    fn progress_args_are_checked() {
        let p = ProgressArgs {
            percent: Some(100.0),
            label: Some("  Build  ".into()),
            keys: Some("f1-f12".into()),
            color: Some("cyan".into()),
            id: Some("Build".into()),
            for_ms: Some(60_000),
        }
        .validate()
        .unwrap();
        assert_eq!(p.percent, 100.0);
        assert_eq!(p.label.as_deref(), Some("Build"));
        assert_eq!(p.id.unwrap().as_str(), "build");
        assert_eq!(p.keys.unwrap().to_string(), "f1-f12");
        assert_eq!(p.duration, Some(Duration::from_secs(60)));
        let bare = ProgressArgs { percent: Some(0.0), label: Some(" ".into()), ..Default::default() };
        let bare = bare.validate().unwrap();
        assert_eq!((bare.label, bare.keys, bare.color, bare.duration), (None, None, None, None));

        let code = |a: ProgressArgs| a.validate().unwrap_err().code;
        assert_eq!(code(ProgressArgs::default()), ErrorCode::BadArgument);
        for bad in [-0.5, 100.01, f64::NAN, f64::INFINITY] {
            assert_eq!(code(ProgressArgs { percent: Some(bad), ..Default::default() }), ErrorCode::BadValue, "{bad}");
        }
        let long = "x".repeat(MAX_PROGRESS_LABEL_CHARS + 1);
        assert_eq!(
            code(ProgressArgs { percent: Some(5.0), label: Some(long), ..Default::default() }),
            ErrorCode::TextTooLong
        );
        assert_eq!(
            code(ProgressArgs { percent: Some(5.0), label: Some("two\nlines".into()), ..Default::default() }),
            ErrorCode::TextTooLong
        );
        assert_eq!(
            code(ProgressArgs { percent: Some(5.0), color: Some("teal".into()), ..Default::default() }),
            ErrorCode::BadColor
        );
        assert_eq!(
            code(ProgressArgs { percent: Some(5.0), for_ms: Some(0), ..Default::default() }),
            ErrorCode::BadDuration
        );
        // A newer client's extra fields are ignored; a percent of the wrong
        // type is malformed.
        let args: Map<String, Value> = serde_json::from_str(r#"{"percent":50,"steps":3}"#).unwrap();
        assert!(matches!(Command::from_parts("progress", &args), Ok(Command::Progress(_))));
        let args: Map<String, Value> = serde_json::from_str(r#"{"percent":"half"}"#).unwrap();
        assert_eq!(Command::from_parts("progress", &args).unwrap_err().code, ErrorCode::BadRequest);
    }

    #[test]
    fn hook_args_are_checked() {
        for event in HookEvent::ALL {
            assert_eq!(HookEvent::parse(event.as_str()).unwrap(), event);
        }
        let lit: Vec<&str> = HookEvent::ALL.iter().filter(|e| e.lights()).map(|e| e.as_str()).collect();
        assert_eq!(lit, ["attention", "done", "error", "usage_limit", "helper"]);
        let starting: Vec<&str> = HookEvent::ALL.iter().filter(|e| e.starts_app()).map(|e| e.as_str()).collect();
        assert_eq!(starting, ["attention", "done", "error", "usage_limit"]);
        let hook = HookArgs {
            event: "Attention".into(),
            agent: Some("Codex".into()),
            label: Some("  my project  ".into()),
            calls: vec!["ab12".into(), "c-3".into()],
            working: false,
        }
        .validate()
        .unwrap();
        assert_eq!(hook.event, HookEvent::Attention);
        assert_eq!(hook.agent.unwrap().as_str(), "codex");
        assert_eq!(hook.label.as_deref(), Some("my project"));
        let bare = HookArgs { event: "done".into(), label: Some(" ".into()), ..Default::default() }.validate().unwrap();
        assert_eq!((bare.agent, bare.label, bare.calls.len()), (None, None, 0));
        // Said only when it is so: a Keymotion that doesn't know the field
        // gets what it always got.
        let json =
            |working| serde_json::to_string(&HookArgs { event: "done".into(), working, ..Default::default() }).unwrap();
        assert_eq!((json(false).as_str(), json(true).contains("working")), (r#"{"event":"done"}"#, true));

        let code = |a: HookArgs| a.validate().unwrap_err().code;
        assert_eq!(code(HookArgs::default()), ErrorCode::BadValue);
        assert_eq!(code(HookArgs { event: "stop".into(), ..Default::default() }), ErrorCode::BadValue);
        let long = "x".repeat(MAX_HOOK_LABEL_CHARS + 1);
        assert_eq!(
            code(HookArgs { event: "done".into(), label: Some(long), ..Default::default() }),
            ErrorCode::TextTooLong
        );
        assert_eq!(
            code(HookArgs { event: "done".into(), label: Some("a\u{1b}[2J".into()), ..Default::default() }),
            ErrorCode::BadText
        );
        assert_eq!(
            code(HookArgs { event: "done".into(), agent: Some("a b".into()), ..Default::default() }),
            ErrorCode::BadSource
        );
        for bad in ["", "AB12", "a b", "a/b", &"a".repeat(MAX_HOOK_CALL_LEN + 1)] {
            let args = HookArgs { event: "answered".into(), calls: vec![bad.to_string()], ..Default::default() };
            assert_eq!(code(args), ErrorCode::BadValue, "{bad:?}");
        }
        let many =
            HookArgs { event: "answered".into(), calls: vec!["a".into(); MAX_HOOK_CALLS + 1], ..Default::default() };
        assert_eq!(code(many), ErrorCode::BadArgument);
        // An app of this version reads what a newer CLI adds.
        let args: Map<String, Value> = serde_json::from_str(r#"{"event":"done","tool":"Bash"}"#).unwrap();
        assert!(matches!(Command::from_parts("hook", &args), Ok(Command::Hook(_))));
    }

    #[test]
    fn focus_args_are_checked() {
        let focus = |action: &str, for_ms: Option<u64>| FocusArgs { action: action.into(), for_ms }.validate();
        assert_eq!(focus("START", None).unwrap(), Focus { action: FocusAction::Start, minutes: None });
        assert_eq!(focus("start", Some(50 * 60_000)).unwrap().minutes, Some(50));
        assert_eq!(focus("start", Some(180 * 60_000)).unwrap().minutes, Some(180));
        for ms in [0, 30_000, 90_000, 181 * 60_000] {
            assert_eq!(focus("start", Some(ms)).unwrap_err().code, ErrorCode::BadDuration, "{ms}");
        }
        assert_eq!(focus("pause", Some(60_000)).unwrap_err().code, ErrorCode::BadArgument);
        assert_eq!(focus("snooze", None).unwrap_err().code, ErrorCode::BadValue);
        assert!(!FocusAction::Status.changes() && FocusAction::Stop.changes());
    }

    #[test]
    fn profile_args_are_checked() {
        let p = |action: &str, name: Option<&str>, for_ms: Option<u64>, write_flash: bool| {
            ProfileArgs { action: action.into(), name: name.map(str::to_string), for_ms, write_flash }.validate()
        };
        assert_eq!(p("list", None, None, false).unwrap().action, ProfileAction::List);
        let show = p("show", Some("  Gaming "), Some(30_000), false).unwrap();
        assert_eq!((show.name.as_deref(), show.duration), (Some("Gaming"), Some(Duration::from_secs(30))));
        assert!(p("apply", Some("Gaming"), None, true).unwrap().write_flash);
        assert_eq!(p("list", Some("x"), None, false).unwrap_err().code, ErrorCode::BadArgument);
        assert_eq!(p("show", None, None, false).unwrap_err().code, ErrorCode::BadArgument);
        assert_eq!(p("apply", Some(" "), None, true).unwrap_err().code, ErrorCode::BadArgument);
        assert_eq!(p("apply", Some("x"), Some(1000), true).unwrap_err().code, ErrorCode::BadArgument);
        assert_eq!(p("show", Some("x"), None, true).unwrap_err().code, ErrorCode::BadArgument);
        assert_eq!(p("show", Some(&"x".repeat(41)), None, false).unwrap_err().code, ErrorCode::TextTooLong);
        assert_eq!(p("show", Some("x"), Some(3 * 60 * 60_000), false).unwrap_err().code, ErrorCode::BadDuration);
        assert_eq!(p("delete", Some("x"), None, false).unwrap_err().code, ErrorCode::BadValue);
    }

    #[test]
    fn card_args_are_checked() {
        let text = |t: &str| CardArgs { text: Some(t.into()), ..Default::default() };
        let card = text("Build passed").validate().unwrap();
        assert_eq!((card.duration, card.write_flash, card.wait), (Duration::from_millis(DEFAULT_CARD_MS), false, None));
        assert_eq!(text("two\nlines").validate().unwrap().text.as_deref(), Some("two\nlines"));
        assert_eq!(text("a\nb\nc").validate().unwrap_err().code, ErrorCode::TextTooLong);
        assert_eq!(text(&"x".repeat(61)).validate().unwrap_err().code, ErrorCode::TextTooLong);
        assert_eq!(text("\u{1b}[31m").validate().unwrap_err().code, ErrorCode::BadText);
        assert_eq!(text("  ").validate().unwrap_err().code, ErrorCode::BadArgument, "nothing to show");
        let titled = CardArgs { title: Some("Only a title".into()), ..Default::default() };
        assert_eq!(titled.validate().unwrap_err().code, ErrorCode::BadArgument);
        let long_title = CardArgs { title: Some("x".repeat(25)), ..text("ok") };
        assert_eq!(long_title.validate().unwrap_err().code, ErrorCode::TextTooLong);

        let png = crate::image::samples::png(240, 135, false);
        let pictured = CardArgs { image: Some(crate::image::encode(&png)), ..Default::default() };
        let (bytes, info) = pictured.validate().unwrap().image.unwrap();
        assert_eq!((bytes, info.width), (png, 240));
        let junk = CardArgs { image: Some(crate::image::encode(b"not a picture")), ..Default::default() };
        assert_eq!(junk.validate().unwrap_err().code, ErrorCode::BadValue);

        for (ms, ok) in [(29_999, false), (30_000, true), (2 * 60 * 60_000, true), (2 * 60 * 60_000 + 1, false)] {
            assert_eq!(CardArgs { for_ms: Some(ms), ..text("x") }.validate().is_ok(), ok, "{ms}");
        }
        assert!(CardArgs { wait_ms: Some(60_000), ..text("x") }.validate().is_ok());
        assert_eq!(
            CardArgs { wait_ms: Some(60_001), ..text("x") }.validate().unwrap_err().code,
            ErrorCode::BadDuration
        );
        assert_eq!(
            CardArgs { color: Some("teal-ish".into()), ..text("x") }.validate().unwrap_err().code,
            ErrorCode::BadColor
        );
    }

    fn step(keys: &str, color: &str, at: Option<u64>, ms: Option<u64>) -> SceneStepArgs {
        SceneStepArgs { keys: Some(keys.into()), color: color.into(), at_ms: at, for_ms: ms, ..Default::default() }
    }

    #[test]
    fn scenes_are_checked_and_timed() {
        // Steps follow each other unless they say when they start.
        let s = SceneArgs {
            steps: vec![
                step("f1", "red", None, Some(300)),
                step("f2", "green", None, None),
                step("all", "off", Some(100), Some(50)),
            ],
            ..Default::default()
        }
        .validate()
        .unwrap();
        let starts: Vec<(u64, u64)> = s.steps.iter().map(|x| (x.at_ms, x.for_ms)).collect();
        assert_eq!(starts, [(0, 300), (300, DEFAULT_STEP_MS), (100, 50)]);
        assert_eq!((s.length_ms, s.repeat, s.duration), (800, 1, Duration::from_millis(800)));
        assert_eq!(s.steps[2].color, Color::rgb(0, 0, 0), "off is dark");
        assert!(s.play && s.save.is_none());
        // Repeats, a loop for a time, saving.
        let twice =
            SceneArgs { steps: vec![step("esc", "blue", None, Some(1000))], repeat: Some(3), ..Default::default() };
        assert_eq!(twice.validate().unwrap().duration, Duration::from_secs(3));
        let looped = SceneArgs { repeat: Some(0), for_ms: Some(120_000), ..twice.clone() };
        assert_eq!(looped.validate().unwrap().duration, Duration::from_secs(120));
        let saved = SceneArgs { save: Some(" Deploy-Done ".into()), play: Some(false), ..twice.clone() };
        let v = saved.validate().unwrap();
        assert_eq!((v.save.as_deref(), v.play), (Some("deploy-done"), false));
        // Kept in its plain form, every value written out.
        let kept = saved.to_pattern().unwrap();
        assert_eq!(
            kept,
            SceneArgs {
                steps: vec![SceneStepArgs {
                    keys: Some("esc".into()),
                    color: "#0000ff".into(),
                    at_ms: Some(0),
                    for_ms: Some(1000),
                    ..Default::default()
                }],
                repeat: Some(3),
                ..Default::default()
            }
        );
        assert_eq!(kept.validate().unwrap().steps, saved.validate().unwrap().steps, "it plays the same");
        let wave = SceneArgs {
            steps: vec![SceneStepArgs {
                effect: Some("Wave".into()),
                speed: Some(4),
                ..step("f1-f4", "off", None, None)
            }],
            ..Default::default()
        };
        let w = &wave.to_pattern().unwrap().steps[0];
        assert_eq!(
            (w.keys.as_deref(), w.color.as_str(), w.effect.as_deref(), w.direction.as_deref(), w.speed),
            (Some("f1-f4"), "#000000", Some("wave"), Some("right"), Some(4))
        );
        // --for longer than the runs: the light ends with its last step.
        let long_for = SceneArgs { for_ms: Some(600_000), ..twice.clone() };
        assert_eq!(long_for.validate().unwrap().duration, Duration::from_secs(3));
        let short_for = SceneArgs { for_ms: Some(1_500), ..twice.clone() };
        assert_eq!(short_for.validate().unwrap().duration, Duration::from_millis(1_500));
        // A start past the end cannot overflow.
        let far = SceneArgs { steps: vec![step("f1", "red", Some(u64::MAX - 10), Some(60_000))], ..Default::default() };
        assert_eq!(far.validate().unwrap_err().code, ErrorCode::BadDuration);
        // Two hours at most, however it runs.
        let long = SceneArgs {
            steps: vec![step("f1", "red", Some(540_000), Some(60_000))],
            repeat: Some(100),
            ..Default::default()
        };
        assert_eq!(long.validate().unwrap().duration, MAX_SIGNAL_DURATION);
        let too_long = SceneArgs { for_ms: Some(MAX_SIGNAL_DURATION.as_millis() as u64 + 1), ..twice.clone() };
        assert_eq!(too_long.validate().unwrap_err().code, ErrorCode::BadDuration);

        let code = |a: SceneArgs| a.validate().unwrap_err().code;
        assert_eq!(code(SceneArgs::default()), ErrorCode::BadArgument);
        assert_eq!(
            code(SceneArgs { steps: vec![step("f1", "red", None, None); 65], ..Default::default() }),
            ErrorCode::BadArgument
        );
        assert_eq!(
            code(SceneArgs { steps: vec![step("f1", "", None, None)], ..Default::default() }),
            ErrorCode::BadArgument
        );
        assert_eq!(
            code(SceneArgs { steps: vec![step("f1", "red", None, Some(49))], ..Default::default() }),
            ErrorCode::BadDuration
        );
        assert_eq!(
            code(SceneArgs { steps: vec![step("f1", "red", Some(MAX_SCENE_MS), Some(50))], ..Default::default() }),
            ErrorCode::BadDuration
        );
        assert_eq!(
            code(SceneArgs { steps: vec![step("f1,!", "red", None, None)], ..Default::default() }),
            ErrorCode::BadKeys
        );
        assert_eq!(code(SceneArgs { repeat: Some(0), ..twice.clone() }), ErrorCode::BadArgument, "a loop needs a time");
        assert_eq!(code(SceneArgs { repeat: Some(101), ..twice.clone() }), ErrorCode::BadValue);
        assert_eq!(code(SceneArgs { play: Some(false), ..twice.clone() }), ErrorCode::BadArgument);
        assert_eq!(code(SceneArgs { save: Some("no spaces".into()), ..twice.clone() }), ErrorCode::BadValue);
        let e = SceneArgs {
            steps: vec![step("f1", "red", None, None), step("f2", "nope", None, None)],
            ..Default::default()
        }
        .validate()
        .unwrap_err();
        assert!(e.message.starts_with("Step 2:"), "{}", e.message);
        // A blink inside a step still never passes three flashes a second.
        let fast = SceneArgs {
            steps: vec![SceneStepArgs {
                effect: Some("blink".into()),
                speed: Some(5),
                ..step("f1", "red", None, None)
            }],
            ..Default::default()
        };
        assert!(fast.validate().unwrap().steps[0].effect.flashes_per_second() <= 3.0);
    }

    #[test]
    fn patterns_and_spelling_are_checked() {
        let p = |action: &str, name: Option<&str>| PatternArgs {
            action: action.into(),
            name: name.map(str::to_string),
            ..Default::default()
        };
        assert_eq!(p("list", None).validate().unwrap().action, PatternAction::List);
        assert_eq!(p("PLAY", Some("Deploy")).validate().unwrap().name.as_deref(), Some("deploy"));
        assert_eq!(p("play", None).validate().unwrap_err().code, ErrorCode::BadArgument);
        assert_eq!(p("list", Some("x")).validate().unwrap_err().code, ErrorCode::BadArgument);
        assert_eq!(p("rename", Some("x")).validate().unwrap_err().code, ErrorCode::BadValue);
        assert_eq!(
            PatternArgs { repeat: Some(2), ..p("delete", Some("x")) }.validate().unwrap_err().code,
            ErrorCode::BadArgument
        );
        assert_eq!(pattern_name("-x").unwrap_err().code, ErrorCode::BadValue);
        assert_eq!(pattern_name(&"a".repeat(33)).unwrap_err().code, ErrorCode::BadValue);

        let spell = |text: &str| SpellArgs { text: text.into(), ..Default::default() };
        let s = spell(" OK ").validate().unwrap();
        assert_eq!((s.text.as_str(), s.speed, s.times, s.color), ("OK", 3, 1, Color::rgb(255, 255, 255)));
        assert_eq!(spell("").validate().unwrap_err().code, ErrorCode::BadArgument);
        assert_eq!(spell(&"A".repeat(33)).validate().unwrap_err().code, ErrorCode::TextTooLong);
        assert_eq!(spell("A\nB").validate().unwrap_err().code, ErrorCode::TextTooLong);
        // Emoji with joiners and marks are taken (skipped when spelled); a
        // control character is not.
        assert!(spell("OK \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}").validate().is_ok());
        assert!(spell("Gu\u{0308}l").validate().is_ok());
        assert_eq!(spell("O\u{7}K").validate().unwrap_err().code, ErrorCode::BadText);
        // 32 characters as a reader counts them, marks and all.
        assert!(spell(&"u\u{0308}".repeat(32)).validate().is_ok());
        assert_eq!(SpellArgs { speed: Some(6), ..spell("OK") }.validate().unwrap_err().code, ErrorCode::BadValue);
        assert_eq!(SpellArgs { times: Some(11), ..spell("OK") }.validate().unwrap_err().code, ErrorCode::BadValue);
    }

    fn call(session: &mut Session, line: &str) -> Response {
        let answer = session.handle_line(line, |call, command| {
            Ok(json!({"cmd": command.name(), "source": call.source.as_str(), "client": call.peer.client}))
        });
        Response::decode(&answer, 1).unwrap()
    }

    #[test]
    fn a_session_starts_with_hello() {
        let mut session = Session::new(info());
        let status = r#"{"v":1,"id":"s1","source":"Tests","cmd":"status"}"#;
        let early = call(&mut session, status);
        assert_eq!(early.id, "s1");
        assert_eq!(early.into_result().unwrap_err().code, ErrorCode::BadRequest);
        assert!(session.peer().is_none());

        let hello = Request::new(1, "h", &source(), &Command::Hello(hello_args())).to_line().unwrap();
        let answer = call(&mut session, &hello);
        assert_eq!(answer.id, "h");
        let data: HelloData = serde_json::from_value(answer.into_result().unwrap()).unwrap();
        assert_eq!(
            data,
            HelloData { app: "keymotion".into(), version: "1.2.0".into(), channel: Channel::Store, protocol: 1 }
        );
        assert_eq!(session.peer().unwrap().version, "1.2.0");

        let answer = call(&mut session, status);
        assert_eq!(answer.id, "s1");
        assert_eq!(
            answer.into_result().unwrap(),
            json!({"cmd": "status", "source": "tests", "client": "keymotion-cli"})
        );
    }

    #[test]
    fn a_session_refuses_an_unknown_protocol_and_keeps_going_after_errors() {
        let mut session = Session::new(info());
        let future = HelloArgs { protocol: ProtocolRange { min: 2, max: 4 }, ..hello_args() };
        let line = Request::new(1, "h", &source(), &Command::Hello(future)).to_line().unwrap();
        let e = call(&mut session, &line).into_result().unwrap_err();
        assert_eq!(e.code, ErrorCode::ProtocolMismatch);
        assert!(session.peer().is_none());

        let line = Request::new(1, "h2", &source(), &Command::Hello(hello_args())).to_line().unwrap();
        assert!(call(&mut session, &line).ok);
        assert_eq!(call(&mut session, "{").into_result().unwrap_err().code, ErrorCode::BadRequest);
        let answer = call(&mut session, r#"{"v":1,"id":"x","cmd":"teleport"}"#);
        assert_eq!(answer.id, "x");
        assert_eq!(answer.into_result().unwrap_err().code, ErrorCode::UnknownCommand);
        let failing = session.handle_line(r#"{"v":1,"id":"f","cmd":"keys"}"#, |_, _| {
            Err(AgentError::new(ErrorCode::NoKeyboard, "No keyboard is connected."))
        });
        assert_eq!(Response::decode(&failing, 1).unwrap().into_result().unwrap_err().code, ErrorCode::NoKeyboard);
    }

    #[test]
    fn newer_builds_meet_older_ones_at_the_highest_common_version() {
        let future_hello = r#"{"v":1,"id":"h","cmd":"hello","args":{"client":"keymotion-cli","version":"9.0.0","protocol":{"min":1,"max":2}}}"#;

        // A future keymotion-cli speaking 1 and 2 says hello as v1, like every
        // build, and today's app agrees on 1.
        let mut app = Session::new(info());
        let answer = call(&mut app, future_hello);
        assert_eq!(answer.v, HELLO_VERSION);
        let data: HelloData = serde_json::from_value(answer.into_result().unwrap()).unwrap();
        assert_eq!(data.protocol, 1);
        // From then on the connection speaks 1: a v2 message is refused, a v1
        // one answered as v1.
        let refused = call(&mut app, r#"{"v":2,"id":"a","cmd":"status"}"#);
        assert_eq!(refused.into_result().unwrap_err().code, ErrorCode::ProtocolMismatch);
        let answered = call(&mut app, r#"{"v":1,"id":"b","cmd":"status"}"#);
        assert_eq!((answered.v, answered.ok), (1, true));

        // A future app speaking 1 and 2 with today's client: 1 again.
        let mut future_app = Session::new(info()).speaking(ProtocolRange { min: 1, max: 2 });
        let hello = Request::new(1, "h", &source(), &Command::Hello(hello_args())).to_line().unwrap();
        let data: HelloData = serde_json::from_value(call(&mut future_app, &hello).into_result().unwrap()).unwrap();
        assert_eq!(data.protocol, 1);
        let status = Request::new(data.protocol, "s", &source(), &Command::Status(StatusArgs {})).to_line().unwrap();
        let answered = call(&mut future_app, &status);
        assert_eq!((answered.v, answered.ok), (1, true));

        // Two future builds agree on 2; later messages carry it, hello stays v1.
        let mut both = Session::new(info()).speaking(ProtocolRange { min: 1, max: 2 });
        let answer = call(&mut both, future_hello);
        assert_eq!(answer.v, HELLO_VERSION);
        let data: HelloData = serde_json::from_value(answer.into_result().unwrap()).unwrap();
        assert_eq!(data.protocol, 2);
        let status = Request::new(2, "s", &source(), &Command::Status(StatusArgs {}));
        assert_eq!(status.v, 2);
        let line = both.handle_line(&status.to_line().unwrap(), |_, _| Ok(json!({})));
        let answered = Response::decode(&line, 2).unwrap();
        assert_eq!((answered.v, answered.ok), (2, true));
        assert_eq!(Response::decode(&line, 1).unwrap_err().code, ErrorCode::ProtocolMismatch);
        assert_eq!(Request::new(2, "h", &source(), &Command::Hello(hello_args())).v, HELLO_VERSION);

        // hello itself never leaves v1.
        let v2_hello = future_hello.replacen(r#""v":1"#, r#""v":2"#, 1);
        let refused = call(&mut Session::new(info()), &v2_hello);
        assert_eq!(refused.into_result().unwrap_err().code, ErrorCode::ProtocolMismatch);
        // A refusal reads in any version: its envelope is frozen.
        let refusal = Response::error("r", AgentError::new(ErrorCode::NoKeyboard, "x")).with_version(7).to_line();
        assert_eq!(Response::decode(&refusal, 1).unwrap().into_result().unwrap_err().code, ErrorCode::NoKeyboard);
    }
}
