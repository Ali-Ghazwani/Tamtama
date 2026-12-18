//! Soniox streaming Speech-to-Text adapter.
//!
//! Protocol specifics:
//! - URL: wss://stt-rt.soniox.com/transcribe-websocket
//! - Auth: `Authorization: Bearer <key>` on the upgrade request, never a
//!   subprotocol next to it (SX-01: from 2027-01-15 Soniox refuses a key sent
//!   only as `api_key` in the start message).
//! - Handshake: First TEXT message containing model, audio format, and endpoint detection params.
//! - Audio: BINARY frames, pcm_s16le 16 kHz mono.
//! - Control: TEXT `{"type":"finalize"}` then empty TEXT `""` for finish; TEXT `{"type":"keepalive"}` for keepalive.
//! - Protocol markers: `<end>` and `<fin>` tokens.

use std::pin::Pin;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

use super::{
    EndpointProfile, StreamAudioSpec, StreamingSttBackend, SttStreamConfig, TranscriptEvent,
    WsStream,
};

pub const SONIOX_WS_ENDPOINT: &str = "wss://stt-rt.soniox.com/transcribe-websocket";

/// Soniox appends this literal token (is_final: true) at the end of every
/// finalized segment when endpoint detection is on. It is protocol
/// metadata, not speech — the assembler must never let it reach the
/// transcript or the live partial view.
pub const END_TOKEN: &str = "<end>";

/// Per-segment end-of-finalization marker on the raw WebSocket: emitted at
/// the end of every finalized segment (distinct from `<end>`, the
/// end-of-session marker). Confirmed against the official Soniox
/// docs/examples — clients must filter both out of displayed transcripts
/// (field F10-01: `<fin>` leaked into a pasted transcript).
pub const FIN_TOKEN: &str = "<fin>";

/// Protocol metadata tokens that must never reach a transcript or the live
/// partial view.
pub fn is_protocol_marker(text: &str) -> bool {
    text == END_TOKEN || text == FIN_TOKEN
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SonioxHandshake<'a> {
    pub model: &'a str,
    pub audio_format: &'a str,
    pub num_channels: u16,
    pub sample_rate: u32,
    pub enable_language_identification: bool,
    pub language_hints: Vec<&'a str>,
    pub enable_endpoint_detection: bool,
    pub endpoint_latency_adjustment_level: u8,
    pub endpoint_sensitivity: f64,
    pub max_endpoint_delay_ms: u32,
    /// Soniox context: the user's vocabulary as `terms`, plus a domain hint.
    /// Omitted entirely when the vocabulary is empty.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<SonioxContext<'a>>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SonioxContext<'a> {
    pub general: Vec<SonioxContextEntry<'a>>,
    pub terms: &'a [String],
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SonioxContextEntry<'a> {
    pub key: &'a str,
    pub value: &'a str,
}

impl<'a> SonioxContext<'a> {
    /// `None` for an empty vocabulary: no terms, no context at all.
    pub fn from_vocabulary(terms: &'a [String]) -> Option<Self> {
        if terms.is_empty() {
            return None;
        }
        Some(Self {
            general: vec![SonioxContextEntry {
                key: "domain",
                value: "Software development and AI",
            }],
            terms,
        })
    }
}

impl<'a> SonioxHandshake<'a> {
    pub fn with_profile(model: &'a str, profile: EndpointProfile) -> Self {
        Self {
            model,
            audio_format: "pcm_s16le",
            num_channels: 1,
            sample_rate: 16000,
            enable_language_identification: true,
            language_hints: vec!["ar", "en"],
            enable_endpoint_detection: true,
            endpoint_latency_adjustment_level: profile.latency_level(),
            endpoint_sensitivity: profile.sensitivity(),
            max_endpoint_delay_ms: profile.max_delay_ms(),
            context: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct SonioxToken {
    pub text: String,
    #[allow(dead_code)]
    pub start_ms: Option<u64>,
    #[allow(dead_code)]
    pub end_ms: Option<u64>,
    #[allow(dead_code)]
    pub confidence: Option<f64>,
    #[serde(default)]
    pub is_final: bool,
    pub language: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SonioxResponse {
    #[serde(default)]
    pub tokens: Vec<SonioxToken>,
    pub finished: Option<bool>,
    pub error_code: Option<i32>,
    pub error_type: Option<String>,
    pub error_message: Option<String>,
    pub request_id: Option<String>,
}

/// X-7: what a Soniox error type means for the user, from Soniox's
/// documented error types; None for the others.
fn soniox_error_cause(error_type: &str) -> Option<String> {
    Some(match error_type {
        "unauthenticated" => "Soniox rejected the API key".to_string(),
        "organization_balance_exhausted"
        | "organization_monthly_budget_exhausted"
        | "project_monthly_budget_exhausted" => {
            format!("Soniox: {}", crate::ai::NO_CREDIT_NEEDLE)
        }
        "invalid_request" => {
            "Soniox refused the request (a long technical terms list can cause this)".to_string()
        }
        "model_not_available" => "The Soniox model is not available".to_string(),
        "limit_exceeded" | "max_concurrent_connections_reached" => {
            "Soniox usage limit reached".to_string()
        }
        _ => return None,
    })
}

pub fn parse_soniox_frame(text: &str) -> Result<Vec<TranscriptEvent>, String> {
    let resp: SonioxResponse =
        serde_json::from_str(text).map_err(|e| format!("Failed to parse Soniox frame: {e}"))?;

    if resp.error_code.is_some() || resp.error_type.is_some() {
        let err_type = resp
            .error_type
            .unwrap_or_else(|| "unknown_error".to_string());
        let cause = soniox_error_cause(&err_type)
            .unwrap_or_else(|| "Streaming error from Soniox".to_string());
        let mut message = format!("{cause} ({err_type})");
        // The provider's own words, bounded so the request ID still fits the
        // 200-byte cap the stream loop applies.
        let detail = resp
            .error_message
            .map(|m| crate::log::bounded_provider_detail(&m))
            .unwrap_or_default();
        if !detail.is_empty() {
            message.push_str(": ");
            message.push_str(&crate::ai::truncate_on_char_boundary(&detail, 80));
        }
        message.push('.');
        if let Some(id) = resp.request_id.filter(|id| !id.trim().is_empty()) {
            message.push_str(&format!(
                " Request ID: {}.",
                crate::ai::truncate_on_char_boundary(&crate::log::bounded_provider_detail(&id), 40)
            ));
        }
        return Ok(vec![TranscriptEvent::ProtocolError(message)]);
    }

    let finished = resp.finished.unwrap_or(false);
    let mut events = Vec::new();
    let mut finals_text = String::new();
    let mut finals_lang: Option<String> = None;
    let mut non_finals_text = String::new();
    let mut has_non_finals = false;

    for token in resp.tokens {
        if is_protocol_marker(&token.text) {
            events.push(TranscriptEvent::SegmentEnd);
            continue;
        }
        if token.is_final {
            if finals_lang.is_none() && token.language.is_some() {
                finals_lang = token.language;
            }
            finals_text.push_str(&token.text);
        } else {
            has_non_finals = true;
            non_finals_text.push_str(&token.text);
        }
    }

    let had_finals = !finals_text.is_empty();
    if had_finals {
        events.push(TranscriptEvent::Final {
            text: finals_text,
            language: finals_lang,
        });
    }

    if has_non_finals {
        events.push(TranscriptEvent::Partial {
            text: non_finals_text,
        });
    } else if had_finals
        || events
            .iter()
            .any(|e| matches!(e, TranscriptEvent::SegmentEnd))
    {
        events.push(TranscriptEvent::Partial {
            text: String::new(),
        });
    }

    if finished {
        events.push(TranscriptEvent::Finished);
    }

    Ok(events)
}

pub struct SonioxBackend;

/// F16-29/FA-10: the effective WebSocket endpoint for a take — the
/// configured base URL (self-host/proxy) when set, the fixed cloud endpoint
/// otherwise — with the same http(s)→ws(s) upgrades openai_rt applies.
/// A-024 (field 2026-09-23): the settings preset stores Soniox's REST host
/// (`api.soniox.com[/v1]`, correct for the models listing) — but the
/// streaming WebSocket lives on a different host, so honoring that base
/// verbatim built `wss://api.soniox.com/v1` and every take died with 404.
/// The stock REST host is recognized and mapped to the documented cloud
/// endpoint, a regional one to its region's endpoint; anything else (a
/// proxy, a self-host) is honored as-is.
fn soniox_connect_url(base_url: &str) -> String {
    let base = if base_url.trim().is_empty() {
        SONIOX_WS_ENDPOINT.to_string()
    } else {
        base_url.trim().to_string()
    };
    if let Ok(parsed) = url::Url::parse(&base) {
        let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
        let bare_path = matches!(parsed.path(), "" | "/");
        // SX-03: the REST host of a region (or its streaming host with no
        // path) streams to that region's documented socket.
        if let Some(region) = soniox_region(&host, "api") {
            return soniox_socket(region);
        }
        if bare_path {
            if let Some(region) = soniox_region(&host, "stt-rt") {
                return soniox_socket(region);
            }
        }
    }
    super::ws_base_url(&base)
}

/// SX-03: Soniox's data-residency regions besides the default (US) one
/// (soniox.com/docs/data-residency, 2026-10-16).
const SONIOX_REGIONS: &[&str] = &["eu", "jp", "in"];

/// `Some(None)` for `{prefix}.soniox.com`, `Some(Some(region))` for
/// `{prefix}.{region}.soniox.com`, None for any other host.
fn soniox_region(host: &str, prefix: &str) -> Option<Option<&'static str>> {
    let rest = host.strip_prefix(prefix)?.strip_suffix("soniox.com")?;
    if rest == "." {
        return Some(None);
    }
    SONIOX_REGIONS
        .iter()
        .find(|region| rest.strip_prefix('.').and_then(|r| r.strip_suffix('.')) == Some(**region))
        .map(|region| Some(*region))
}

fn soniox_socket(region: Option<&str>) -> String {
    match region {
        None => SONIOX_WS_ENDPOINT.to_string(),
        Some(region) => format!("wss://stt-rt.{region}.soniox.com/transcribe-websocket"),
    }
}

impl SonioxBackend {
    fn connect_impl<'a>(
        &'a self,
        cfg: &'a SttStreamConfig,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<WsStream, String>> + Send + 'a>> {
        Box::pin(async move {
            let url_str = soniox_connect_url(&cfg.base_url);
            // F19: mask userinfo credentials before the URL reaches an error
            // string (UI + log). HSA-006: every arm also carries the 200-byte
            // cap — tungstenite's Display and the URL itself are unbounded.
            let shown_url = crate::ai::redact_url_for_display(&url_str);
            let mut request = url_str.as_str().into_client_request().map_err(|e| {
                crate::ai::truncate_on_char_boundary(
                    &format!("Invalid Soniox WebSocket URL {shown_url}: {e}"),
                    200,
                )
            })?;
            request.headers_mut().insert(
                "Authorization",
                format!("Bearer {}", cfg.api_key.trim())
                    .parse()
                    .map_err(|e| format!("Invalid Soniox auth header: {e}"))?,
            );
            let connect_future = tokio_tungstenite::connect_async_with_config(
                request,
                Some(super::ws_config()),
                false,
            );
            let connect_res = tokio::time::timeout(Duration::from_secs(10), connect_future).await;
            match connect_res {
                Ok(Ok((stream, _))) => Ok(stream),
                Ok(Err(e)) => Err(crate::ai::truncate_on_char_boundary(
                    &format!("Soniox WebSocket connection error at {shown_url}: {}", super::connect_error_text(&e)),
                    200,
                )),
                Err(_) => Err(crate::ai::truncate_on_char_boundary(
                    &format!(
                        "Failed to connect to the Soniox WebSocket within 10s (endpoint: {shown_url})."
                    ),
                    200,
                )),
            }
        })
    }
}

impl StreamingSttBackend for SonioxBackend {
    fn id(&self) -> &'static str {
        "soniox"
    }

    fn audio_spec(&self) -> StreamAudioSpec {
        StreamAudioSpec {
            rate: 16000,
            channels: 1,
        }
    }

    fn connect<'a>(
        &'a self,
        cfg: &'a SttStreamConfig,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<WsStream, String>> + Send + 'a>> {
        self.connect_impl(cfg)
    }

    fn start_messages(&self, cfg: &SttStreamConfig) -> Vec<Message> {
        let mut handshake = SonioxHandshake::with_profile(&cfg.model, cfg.endpoint_profile);
        // A-052 parity: the spoken-language selection must reach the provider.
        // An explicit choice steers identification to that one language — the
        // bilingual hints let per-token identification attribute accented
        // English to Arabic and contaminate the transcript (field
        // 2026-09-26); auto keeps the bilingual hints.
        handshake.language_hints = match cfg.explicit_language() {
            Some(lang) => vec![lang],
            None => vec!["ar", "en"],
        };
        handshake.context = SonioxContext::from_vocabulary(&cfg.vocabulary);
        match serde_json::to_string(&handshake) {
            Ok(j) => vec![Message::Text(j.into())],
            Err(e) => {
                crate::log::warn(&format!("Failed to serialize Soniox handshake: {e}"));
                Vec::new()
            }
        }
    }

    fn wrap_audio(&self, pcm: Vec<u8>) -> Message {
        Message::Binary(pcm.into())
    }

    fn parse_inbound(&self, text: &str) -> Result<Vec<TranscriptEvent>, String> {
        parse_soniox_frame(text)
    }

    fn finish_sequence(&self) -> Vec<Message> {
        vec![
            Message::Text(r#"{"type":"finalize"}"#.to_string().into()),
            Message::Text(String::new().into()),
        ]
    }

    fn keepalive(&self) -> Option<Message> {
        Some(Message::Text(r#"{"type":"keepalive"}"#.to_string().into()))
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod vocabulary_tests {
    use super::*;

    fn cfg(vocabulary: Vec<String>) -> SttStreamConfig {
        SttStreamConfig {
            provider: "soniox".into(),
            api_key: zeroize::Zeroizing::new("k".into()),
            model: "stt-rt-v5".into(),
            endpoint_profile: EndpointProfile::Dictation,
            base_url: String::new(),
            language: "auto".into(),
            vocabulary,
        }
    }

    fn handshake(vocabulary: Vec<String>) -> serde_json::Value {
        match SonioxBackend.start_messages(&cfg(vocabulary)).first() {
            Some(Message::Text(t)) => serde_json::from_str(t).expect("json"),
            _ => panic!("handshake must be a text frame"),
        }
    }

    #[test]
    fn vocabulary_reaches_soniox_as_context_terms() {
        let json = handshake(vec!["HTML".into(), "API".into()]);
        assert_eq!(
            json["context"],
            serde_json::json!({
                "general": [{ "key": "domain", "value": "Software development and AI" }],
                "terms": ["HTML", "API"],
            })
        );
    }

    #[test]
    fn the_shipped_default_list_sends_no_context() {
        // Decision 2026-10-10: the vocabulary starts empty, so a fresh
        // install sends (and pays for) no context.
        let json = handshake(crate::config::Config::default().voice.stt_vocabulary);
        assert!(json.get("context").is_none(), "got {json}");
    }

    #[test]
    fn an_empty_vocabulary_sends_no_context() {
        let json = handshake(Vec::new());
        assert!(json.get("context").is_none(), "got {json}");
    }
}
