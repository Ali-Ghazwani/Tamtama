//! ElevenLabs (Scribe v2 Realtime) streaming Speech-to-Text adapter.
//!
//! Protocol specifics (elevenlabs.io/docs, API reference "Realtime"):
//! - URL: wss://api.elevenlabs.io/v1/speech-to-text/realtime?model_id=scribe_v2_realtime&audio_format=pcm_16000&commit_strategy=manual&include_language_detection=true[&language_code=..][&keyterms=..]*
//! - Auth: `xi-api-key: <key>` request header. No start message.
//! - Audio: TEXT `{"message_type":"input_audio_chunk","audio_base_64":..,"commit":false,"sample_rate":16000}`,
//!   0.1-1 s per message.
//! - Finish: the same message with empty audio and `"commit":true`; the
//!   server answers `committed_transcript`, then (language detection on) a
//!   delayed `committed_transcript_with_timestamps` carrying `language_code`.
//! - Errors: `{"message_type":"auth_error"|"quota_exceeded"|..,"error":".."}`.
//!   `commit_throttled` (the server ignored a commit) and
//!   `insufficient_audio_activity` (no speech heard) never fail a take; at
//!   the finish they stand in for the closing commit (see `NOT_FATAL`).
//! - Arabic or English is sent as `language_code` with the other one as
//!   `secondary_languages` (repeated parameter, as the official SDKs send it).
//! - Manual commit still commits on its own after ~36 s of audio, so a take
//!   can hold several committed segments; each one ends in one space.

use std::pin::Pin;
use std::time::Duration;

use serde::Deserialize;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

use super::{StreamAudioSpec, StreamingSttBackend, SttStreamConfig, TranscriptEvent, WsStream};

pub const ELEVENLABS_WS_ENDPOINT: &str = "wss://api.elevenlabs.io/v1/speech-to-text/realtime";
pub const ELEVENLABS_DEFAULT_MODEL: &str = "scribe_v2_realtime";

/// Realtime keyterm limits: up to 50 terms of at most 20 characters each.
const MAX_KEYTERMS: usize = 50;
const MAX_KEYTERM_CHARS: usize = 20;

pub struct ElevenLabsBackend;

/// The vocabulary terms ElevenLabs gets as `keyterms`, in list order. A term
/// longer than the realtime limit is skipped rather than cut, since a cut
/// term is a different word.
pub fn elevenlabs_keyterms(vocabulary: &[String]) -> Vec<&str> {
    vocabulary
        .iter()
        .map(|t| t.trim())
        .filter(|t| !t.is_empty() && t.chars().count() <= MAX_KEYTERM_CHARS)
        .take(MAX_KEYTERMS)
        .collect()
}

pub fn elevenlabs_ws_url(cfg: &SttStreamConfig) -> String {
    let base = if cfg.base_url.trim().is_empty() {
        ELEVENLABS_WS_ENDPOINT.to_string()
    } else {
        let ws_base = super::ws_base_url(&cfg.base_url);
        if ws_base.ends_with("/speech-to-text/realtime") {
            ws_base
        } else if ws_base.ends_with("/v1") {
            format!("{ws_base}/speech-to-text/realtime")
        } else {
            format!("{ws_base}/v1/speech-to-text/realtime")
        }
    };
    let model = match cfg.model.trim() {
        "" => ELEVENLABS_DEFAULT_MODEL,
        m => m,
    };
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    query
        .append_pair("model_id", model)
        .append_pair("audio_format", "pcm_16000")
        .append_pair("commit_strategy", "manual")
        .append_pair("include_language_detection", "true");
    if let Some(lang) = cfg.explicit_language() {
        query.append_pair("language_code", lang);
        if let Some(other) = secondary_language(lang) {
            query.append_pair("secondary_languages", other);
        }
    }
    for term in elevenlabs_keyterms(&cfg.vocabulary) {
        query.append_pair("keyterms", term);
    }
    format!("{base}?{}", query.finish())
}

/// The other language of an Arabic and English pair: the docs say listing
/// the languages that may be present makes identification more reliable.
fn secondary_language(lang: &str) -> Option<&'static str> {
    match crate::ai::normalise_language(lang).as_str() {
        "ar" => Some("en"),
        "en" => Some("ar"),
        _ => None,
    }
}

/// Per-take state: the finish is the take's last commit, and the take ends
/// once that commit and every pending timestamps message have arrived.
#[derive(Debug, Default)]
pub struct ElevenLabsState {
    pub finishing: bool,
    pub committed_after_finish: u32,
    pub pending_timestamps: u32,
}

#[derive(Debug, Deserialize)]
struct ElevenLabsFrame {
    #[serde(default)]
    message_type: Option<String>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    language_code: Option<String>,
    #[serde(default)]
    error: Option<String>,
}

const ERROR_TYPES: &[&str] = &[
    "error",
    "auth_error",
    "quota_exceeded",
    "commit_throttled",
    "unaccepted_terms",
    "rate_limited",
    "queue_overflow",
    "resource_exhausted",
    "session_time_limit_exceeded",
    "input_error",
    "invalid_request",
    "chunk_size_exceeded",
    "insufficient_audio_activity",
    "transcriber_error",
];

/// Errors that do not end the session: an ignored commit, and a note that
/// the audio held no speech (silence is a normal part of dictation). At the
/// finish they stand in for the closing commit, which then never comes.
const NOT_FATAL: &[&str] = &["commit_throttled", "insufficient_audio_activity"];

pub fn parse_elevenlabs_frame(
    text: &str,
    state: &mut ElevenLabsState,
) -> Result<Vec<TranscriptEvent>, String> {
    let frame: ElevenLabsFrame =
        serde_json::from_str(text).map_err(|e| format!("Failed to parse ElevenLabs frame: {e}"))?;
    let kind = frame.message_type.as_deref().unwrap_or("");
    let mut events = Vec::new();
    match kind {
        "partial_transcript" => events.push(TranscriptEvent::Partial {
            text: frame.text.unwrap_or_default(),
        }),
        "committed_transcript" => {
            let segment = frame.text.unwrap_or_default();
            let segment = segment.trim();
            if !segment.is_empty() {
                events.push(TranscriptEvent::Final {
                    text: format!("{segment} "),
                    language: None,
                });
            }
            events.push(TranscriptEvent::Partial {
                text: String::new(),
            });
            state.pending_timestamps += 1;
            if state.finishing {
                state.committed_after_finish += 1;
            }
        }
        "committed_transcript_with_timestamps" => {
            state.pending_timestamps = state.pending_timestamps.saturating_sub(1);
            let language = frame
                .language_code
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty());
            if language.is_some() {
                events.push(TranscriptEvent::Final {
                    text: String::new(),
                    language,
                });
            }
        }
        _ if NOT_FATAL.contains(&kind) => {
            crate::log::warn(&format!("elevenlabs: {kind}"));
            if state.finishing {
                state.committed_after_finish += 1;
            }
        }
        _ if ERROR_TYPES.contains(&kind) || frame.error.is_some() => {
            let detail = crate::log::bounded_provider_detail(
                frame.error.as_deref().unwrap_or("unknown error"),
            );
            let kind = if kind.is_empty() { "error" } else { kind };
            return Ok(vec![TranscriptEvent::ProtocolError(format!(
                "Streaming error from ElevenLabs ({kind}): {detail}"
            ))]);
        }
        // session_started, committed_transcript_entities, edited_transcript,
        // warning: nothing for the transcript.
        _ => {}
    }
    if state.finishing && state.committed_after_finish > 0 && state.pending_timestamps == 0 {
        events.push(TranscriptEvent::Finished);
    }
    Ok(events)
}

fn audio_message(pcm: &[u8], commit: bool) -> Message {
    use base64::{engine::general_purpose, Engine as _};
    Message::Text(
        serde_json::json!({
            "message_type": "input_audio_chunk",
            "audio_base_64": general_purpose::STANDARD.encode(pcm),
            "commit": commit,
            "sample_rate": 16000,
        })
        .to_string()
        .into(),
    )
}

impl StreamingSttBackend for ElevenLabsBackend {
    fn id(&self) -> &'static str {
        "elevenlabs"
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
        Box::pin(async move {
            let url_str = elevenlabs_ws_url(cfg);
            // The query holds the user's vocabulary, so it stays out of the error.
            let mut request = url_str.as_str().into_client_request().map_err(|e| {
                crate::ai::truncate_on_char_boundary(&format!("Invalid ElevenLabs URL: {e}"), 200)
            })?;
            request.headers_mut().insert(
                "xi-api-key",
                cfg.api_key
                    .trim()
                    .parse()
                    .map_err(|e| format!("Invalid ElevenLabs auth header: {e}"))?,
            );
            let connect_future = tokio_tungstenite::connect_async_with_config(
                request,
                Some(super::ws_config()),
                false,
            );
            match tokio::time::timeout(Duration::from_secs(10), connect_future).await {
                Ok(Ok((stream, _))) => Ok(stream),
                Ok(Err(e)) => Err(crate::ai::truncate_on_char_boundary(
                    &format!(
                        "ElevenLabs WebSocket connection error: {}",
                        super::connect_error_text(&e)
                    ),
                    200,
                )),
                Err(_) => Err("Failed to connect to ElevenLabs WebSocket within 10s.".to_string()),
            }
        })
    }

    fn start_messages(&self, _cfg: &SttStreamConfig) -> Vec<Message> {
        Vec::new()
    }

    fn wrap_audio(&self, pcm: Vec<u8>) -> Message {
        audio_message(&pcm, false)
    }

    fn parse_inbound(&self, text: &str) -> Result<Vec<TranscriptEvent>, String> {
        parse_elevenlabs_frame(text, &mut ElevenLabsState::default())
    }

    fn finish_sequence(&self) -> Vec<Message> {
        vec![audio_message(&[], true)]
    }

    /// Audio flows for the whole take (silence included), well inside the
    /// server's 15 s idle limit; an injected keepalive chunk would be audio.
    fn keepalive(&self) -> Option<Message> {
        None
    }

    fn create_session_state(&self) -> Option<Box<dyn std::any::Any + Send>> {
        Some(Box::new(ElevenLabsState::default()))
    }

    fn parse_inbound_with_state(
        &self,
        text: &str,
        state: &mut Option<Box<dyn std::any::Any + Send>>,
    ) -> Result<Vec<TranscriptEvent>, String> {
        match state
            .as_mut()
            .and_then(|s| s.downcast_mut::<ElevenLabsState>())
        {
            Some(state) => parse_elevenlabs_frame(text, state),
            None => self.parse_inbound(text),
        }
    }

    fn audio_frame_bounds_ms(&self) -> Option<(u32, u32)> {
        Some((100, 1000))
    }

    fn finish_sequence_for(
        &self,
        _audio_frames_sent: u64,
        state: &mut Option<Box<dyn std::any::Any + Send>>,
    ) -> Vec<Message> {
        if let Some(state) = state
            .as_mut()
            .and_then(|s| s.downcast_mut::<ElevenLabsState>())
        {
            state.finishing = true;
        }
        self.finish_sequence()
    }
}

#[cfg(test)]
mod tests;
