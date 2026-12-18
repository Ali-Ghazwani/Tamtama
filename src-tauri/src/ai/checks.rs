//! Key and capability checks: what each provider's reply means.

use super::errors::is_billing_error;
use super::errors::network_error;
use super::errors::NO_CREDIT_NEEDLE;

/// R-14: what a failed connection check means for the user. The panel paints
/// `Unverified` orange (saving stays allowed) and the rest red.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckKind {
    /// The provider refused the key (401/403).
    Rejected,
    /// The key works, but the account has no credit (402, quota 429).
    NoCredit,
    /// Nothing could be checked: timeout, rate limit, 408, 5xx.
    Unverified,
    /// The endpoint cannot work as configured: no route, a redirect, 405.
    Failed,
}

/// A failed connection check: its kind and the message the panel shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckError {
    pub kind: CheckKind,
    pub message: String,
}

impl CheckError {
    pub fn new(kind: CheckKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for CheckError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// Reads as its message, like the `String` errors it replaced.
impl std::ops::Deref for CheckError {
    type Target = str;
    fn deref(&self) -> &str {
        &self.message
    }
}

/// R-14: the kind of a non-success status from any check.
pub fn status_check_kind(status: u16, body: &str) -> CheckKind {
    if is_billing_error(status, body) {
        return CheckKind::NoCredit;
    }
    match status {
        401 | 403 => CheckKind::Rejected,
        408 | 429 | 500..=599 => CheckKind::Unverified,
        _ => CheckKind::Failed,
    }
}

/// No answer (timeout, unreachable host) checked nothing.
pub(super) fn network_check_error(e: reqwest::Error) -> CheckError {
    CheckError::new(CheckKind::Unverified, network_error(e))
}

/// F-42: the upload probe's verdict for any status but 404. A 401 or 403 is a
/// rejected key and a 5xx means nothing could be checked; both used to pass,
/// so "Test connection" reported success for a key the provider refused
/// whenever its /models listing was public.
///
/// X-7: a 402, or a 429 that names a quota or spending cap, is no credit: the
/// key works, but no take will.
///
/// R-14: the real upload refuses redirects, so a 3xx (and a 405) here means
/// no take could upload; a plain 429 or a 408 checked nothing.
pub fn stt_probe_verdict(status: u16, body: &str) -> Result<(), CheckError> {
    match status {
        _ if is_billing_error(status, body) => Err(CheckError::new(
            CheckKind::NoCredit,
            format!("HTTP {status} ({NO_CREDIT_NEEDLE})"),
        )),
        401 | 403 => Err(CheckError::new(
            CheckKind::Rejected,
            format!("HTTP {status} (the API key was rejected)"),
        )),
        300..=399 => Err(CheckError::new(
            CheckKind::Failed,
            format!("HTTP {status} (the upload route redirects; uploads would fail)"),
        )),
        405 => Err(CheckError::new(
            CheckKind::Failed,
            "HTTP 405 (the upload route does not accept uploads)",
        )),
        408 | 429 | 500..=599 => Err(CheckError::new(
            CheckKind::Unverified,
            format!("HTTP {status} (the provider could not check the key)"),
        )),
        _ => Ok(()),
    }
}

/// R-14: OpenRouter's `GET /key`. A base without that route (a proxy, an
/// older gateway) could not be checked, which is not a failure.
pub fn openrouter_key_verdict(status: u16, body: &str) -> Result<(), CheckError> {
    match status {
        200..=299 => Ok(()),
        401 | 403 => Err(CheckError::new(
            CheckKind::Rejected,
            format!("HTTP {status} (the API key was rejected)"),
        )),
        404 => Err(CheckError::new(
            CheckKind::Unverified,
            "HTTP 404 (the provider could not check the key)",
        )),
        _ => Err(CheckError::new(
            status_check_kind(status, body),
            if is_billing_error(status, body) {
                format!("HTTP {status} ({NO_CREDIT_NEEDLE})")
            } else {
                format!("HTTP {status} (the provider could not check the key)")
            },
        )),
    }
}

/// Only a 401 is a rejected key. Any other status passes: a self-hosted or
/// proxied Deepgram base may not serve `/auth/token` at all, and failing the
/// test on its 404 would repeat the false "does not support audio
/// transcription" this check replaced.
pub(super) fn deepgram_key_verdict(status: reqwest::StatusCode) -> Result<(), CheckError> {
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err(CheckError::new(
            CheckKind::Rejected,
            "Deepgram rejected the API key (HTTP 401). Check the key in Settings → Voice & AI.",
        ));
    }
    Ok(())
}

/// Where such a provider's key is checked: a cheap authenticated REST read
/// next to its WebSocket host. The provider's official real-time hosts map to
/// the official REST host of the same region; any other host (a proxy, a
/// local test server) is asked itself. The key therefore goes only to the
/// host it is bound to or to that provider's own REST host.
pub(crate) fn stream_key_check_url(provider: &str, stream_base: &str) -> Option<String> {
    let provider = provider.trim().to_ascii_lowercase();
    let (default_base, path) = match provider.as_str() {
        "elevenlabs" => ("wss://api.elevenlabs.io", "/v1/models"),
        "assemblyai" => ("wss://streaming.assemblyai.com", "/v2/transcript?limit=1"),
        "speechmatics" => ("wss://eu.rt.speechmatics.com", "/v2/jobs?limit=1"),
        _ => return None,
    };
    let base = match stream_base.trim() {
        "" => default_base.to_string(),
        b => crate::stt_stream::ws_base_url(b),
    };
    let url = url::Url::parse(&base).ok()?;
    let host = url.host_str()?.to_ascii_lowercase();
    let official = match (provider.as_str(), host.as_str()) {
        ("assemblyai", "streaming.assemblyai.com" | "streaming.us.assemblyai.com") => {
            Some("api.assemblyai.com")
        }
        ("assemblyai", "streaming.eu.assemblyai.com") => Some("api.eu.assemblyai.com"),
        ("speechmatics", "eu.rt.speechmatics.com" | "global.rt.speechmatics.com") => {
            Some("eu1.asr.api.speechmatics.com")
        }
        ("speechmatics", "us.rt.speechmatics.com") => Some("us1.asr.api.speechmatics.com"),
        ("speechmatics", "au.rt.speechmatics.com") => Some("au1.asr.api.speechmatics.com"),
        _ => None,
    };
    // A provider's own REST host is always asked over TLS; only another host
    // (a local test server) keeps a plain `ws://` as `http://`.
    let scheme = if official.is_none() && url.scheme() == "ws" {
        "http"
    } else {
        "https"
    };
    let authority = match (official, url.port()) {
        (Some(official), _) => official.to_string(),
        (None, Some(port)) => format!("{}:{port}", url.host_str()?),
        (None, None) => url.host_str()?.to_string(),
    };
    Some(format!("{scheme}://{authority}{path}"))
}

/// A rejected key is a 401 (and a 403 where the provider uses it for a bad
/// key); a 5xx means nothing was checked. ElevenLabs answers a valid key
/// scoped without the models permission with 403, or with 401 and
/// `missing_permissions` in the body; both pass, since the key is real. Any
/// other status passes, as for Deepgram: a proxy may not serve the check route.
pub(crate) fn stream_key_verdict(
    provider: &str,
    status: u16,
    body: &str,
) -> Result<(), CheckError> {
    let label = match provider.trim().to_ascii_lowercase().as_str() {
        "elevenlabs" => "ElevenLabs",
        "assemblyai" => "AssemblyAI",
        "speechmatics" => "Speechmatics",
        _ => "The provider",
    };
    let elevenlabs = provider.trim().eq_ignore_ascii_case("elevenlabs");
    let forbidden_is_rejection = !elevenlabs;
    match status {
        401 if elevenlabs && body.contains("missing_permissions") => Ok(()),
        401 => Err(CheckError::new(
            CheckKind::Rejected,
            format!(
                "{label} rejected the API key (HTTP 401). Check the key in Settings → Voice & AI."
            ),
        )),
        403 if forbidden_is_rejection => Err(CheckError::new(
            CheckKind::Rejected,
            format!(
                "{label} rejected the API key (HTTP 403). Check the key in Settings → Voice & AI."
            ),
        )),
        500..=599 => Err(CheckError::new(
            CheckKind::Unverified,
            format!("HTTP {status} ({label} could not check the key)"),
        )),
        _ => Ok(()),
    }
}
