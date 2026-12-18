//! AssemblyAI Universal Streaming (v3) Speech-to-Text adapter.
//!
//! Protocol specifics (assemblyai.com/docs, Streaming API reference):
//! - URL: wss://streaming.assemblyai.com/v3/ws?speech_model=universal-3-6-pro&sample_rate=16000&encoding=pcm_s16le[&language_detection=true][&language_codes=["ar"]][&keyterms_prompt=[..]]
//!   (lists are JSON arrays, as the official SDK sends them).
//! - Auth: `Authorization: <key>` request header, no `Bearer`.
//! - The server opens with `Begin`; `connect` waits for it, so audio never
//!   races the session start.
//! - Audio: BINARY pcm_s16le, 50-1000 ms per message. The service throttles
//!   audio sent faster than real time and may close the session (3007), so
//!   the queued opening audio is paced.
//! - `Turn`: each message replaces the turn in progress; `end_of_turn` marks
//!   the final one (`universal-3-6-pro` formats it already). The Universal
//!   Streaming models get `format_turns=true` and send an unformatted
//!   end-of-turn first, then the formatted copy of the same turn.
//! - Arabic or English is steered with both codes (`["ar","en"]`), which the
//!   docs describe as "code-switches, but heavily biased to the languages you
//!   list"; only the 3.x Pro models take `language_codes`.
//! - Finish: TEXT `{"type":"Terminate"}`, answered by `Termination`.
//! - Errors: `{"type":"Error","error_code":N,"error":".."}` before the close.

use std::pin::Pin;
use std::time::Duration;

use futures_util::StreamExt;
use serde::Deserialize;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

use super::{StreamAudioSpec, StreamingSttBackend, SttStreamConfig, TranscriptEvent, WsStream};

pub const ASSEMBLYAI_WS_ENDPOINT: &str = "wss://streaming.assemblyai.com/v3/ws";
pub const ASSEMBLYAI_DEFAULT_MODEL: &str = "universal-3-6-pro";

/// Keyterm limits: up to 100 terms of at most 50 characters each.
const MAX_KEYTERMS: usize = 100;
const MAX_KEYTERM_CHARS: usize = 50;

/// How far the opening audio (pre-roll plus the connect window) may run
/// ahead of real time. The docs both throttle bursts (~1.25x) and list
/// "faster than real time" as a close reason without a threshold; 2 s lets
/// a normal take's opening through unpaced.
const PACING_LEAD: Duration = Duration::from_secs(2);

/// The handshake and `Begin` share one deadline, so a take never waits on
/// the two timeouts back to back.
const CONNECT_DEADLINE: Duration = Duration::from_secs(10);

pub struct AssemblyAiBackend;

pub fn assemblyai_keyterms(vocabulary: &[String]) -> Vec<&str> {
    vocabulary
        .iter()
        .map(|t| t.trim())
        .filter(|t| !t.is_empty() && t.chars().count() <= MAX_KEYTERM_CHARS)
        .take(MAX_KEYTERMS)
        .collect()
}

fn model_of(cfg: &SttStreamConfig) -> &str {
    match cfg.model.trim() {
        "" => ASSEMBLYAI_DEFAULT_MODEL,
        m => m,
    }
}

pub fn assemblyai_ws_url(cfg: &SttStreamConfig) -> String {
    let base = if cfg.base_url.trim().is_empty() {
        ASSEMBLYAI_WS_ENDPOINT.to_string()
    } else {
        let ws_base = super::ws_base_url(&cfg.base_url);
        if ws_base.ends_with("/v3/ws") {
            ws_base
        } else if ws_base.ends_with("/v3") {
            format!("{ws_base}/ws")
        } else {
            format!("{ws_base}/v3/ws")
        }
    };
    let model = model_of(cfg);
    let universal_streaming = model.starts_with("universal-streaming");
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    query
        .append_pair("speech_model", model)
        .append_pair("sample_rate", "16000")
        .append_pair("encoding", "pcm_s16le");
    // The English-only model has no language detection.
    if model != "universal-streaming-english" {
        query.append_pair("language_detection", "true");
    }
    if universal_streaming {
        // Without it these models return lowercase text with no punctuation.
        query.append_pair("format_turns", "true");
    } else if let Some(lang) = cfg.explicit_language() {
        query.append_pair("language_codes", &language_codes(lang).to_string());
    }
    let terms = assemblyai_keyterms(&cfg.vocabulary);
    if !terms.is_empty() {
        query.append_pair("keyterms_prompt", &serde_json::json!(terms).to_string());
    }
    format!("{base}?{}", query.finish())
}

/// The languages a 3.x Pro session is steered to: Arabic and English each
/// keep the other one, so the mixed speech the app is for stays verbatim.
fn language_codes(lang: &str) -> serde_json::Value {
    match crate::ai::normalise_language(lang).as_str() {
        "ar" => serde_json::json!(["ar", "en"]),
        "en" => serde_json::json!(["en", "ar"]),
        _ => serde_json::json!([lang]),
    }
}

/// Per-take state: the last turn already delivered as final, so a repeated
/// end-of-turn message for it is not appended twice, and an unformatted
/// end-of-turn waiting for its formatted copy.
#[derive(Debug, Default)]
pub struct AssemblyAiState {
    pub last_final_turn: Option<u64>,
    pub unformatted: Option<PendingTurn>,
}

/// An end-of-turn without formatting. Its formatted copy replaces it; when
/// none comes before the next turn or the session end, it is delivered as is.
#[derive(Debug)]
pub struct PendingTurn {
    order: Option<u64>,
    text: String,
    language: Option<String>,
}

fn deliver_turn(state: &mut AssemblyAiState, turn: PendingTurn) -> Vec<TranscriptEvent> {
    if let (Some(order), Some(last)) = (turn.order, state.last_final_turn) {
        if order <= last {
            return Vec::new();
        }
    }
    let segment = turn.text.trim();
    // A2: an empty end-of-turn delivers nothing: the words on screen stay and
    // the turn stays open, so a non-empty copy of it still counts.
    if segment.is_empty() {
        return Vec::new();
    }
    if turn.order.is_some() {
        state.last_final_turn = turn.order;
    }
    vec![
        TranscriptEvent::Final {
            text: format!("{segment} "),
            language: turn.language,
        },
        TranscriptEvent::Partial {
            text: String::new(),
        },
    ]
}

#[derive(Debug, Deserialize)]
struct AssemblyAiFrame {
    #[serde(rename = "type", default)]
    kind: Option<String>,
    #[serde(default)]
    transcript: Option<String>,
    #[serde(default)]
    end_of_turn: Option<bool>,
    #[serde(default)]
    turn_is_formatted: Option<bool>,
    #[serde(default)]
    turn_order: Option<u64>,
    #[serde(default)]
    language_code: Option<String>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    error_code: Option<i64>,
    #[serde(default)]
    configuration: Option<serde_json::Value>,
}

fn error_text(code: Option<i64>, detail: Option<String>) -> String {
    let detail = crate::log::bounded_provider_detail(detail.as_deref().unwrap_or("unknown error"));
    match code {
        Some(code) => format!("Streaming error from AssemblyAI ({code}): {detail}"),
        None => format!("Streaming error from AssemblyAI: {detail}"),
    }
}

fn protocol_error(code: Option<i64>, detail: Option<String>) -> TranscriptEvent {
    TranscriptEvent::ProtocolError(error_text(code, detail))
}

pub fn parse_assemblyai_frame(
    text: &str,
    state: &mut AssemblyAiState,
) -> Result<Vec<TranscriptEvent>, String> {
    let frame: AssemblyAiFrame =
        serde_json::from_str(text).map_err(|e| format!("Failed to parse AssemblyAI frame: {e}"))?;
    match frame.kind.as_deref() {
        Some("Turn") => {
            let mut events = Vec::new();
            // A message for another turn means the waiting one gets no
            // formatted copy.
            let same_turn = frame.turn_order.is_some()
                && state.unformatted.as_ref().map(|p| p.order) == Some(frame.turn_order);
            if !same_turn {
                if let Some(pending) = state.unformatted.take() {
                    events.extend(deliver_turn(state, pending));
                }
            }
            let transcript = frame.transcript.unwrap_or_default();
            if !frame.end_of_turn.unwrap_or(false) {
                events.push(TranscriptEvent::Partial { text: transcript });
                return Ok(events);
            }
            let turn = PendingTurn {
                order: frame.turn_order,
                text: transcript,
                language: frame
                    .language_code
                    .map(|l| l.trim().to_string())
                    .filter(|l| !l.is_empty()),
            };
            if frame.turn_is_formatted == Some(false) {
                if !turn.text.trim().is_empty() {
                    events.push(TranscriptEvent::Partial {
                        text: turn.text.clone(),
                    });
                }
                state.unformatted = Some(turn);
                return Ok(events);
            }
            // P-05: an empty formatted copy leaves the unformatted words of
            // the same turn standing (any other pending turn was delivered
            // above).
            let turn = match state.unformatted.take() {
                Some(pending) if turn.text.trim().is_empty() => pending,
                _ => turn,
            };
            events.extend(deliver_turn(state, turn));
            Ok(events)
        }
        Some("Termination") => {
            let mut events = match state.unformatted.take() {
                Some(pending) => deliver_turn(state, pending),
                None => Vec::new(),
            };
            events.push(TranscriptEvent::Finished);
            Ok(events)
        }
        Some("Error") => Ok(vec![protocol_error(frame.error_code, frame.error)]),
        _ if frame.error.is_some() => Ok(vec![protocol_error(frame.error_code, frame.error)]),
        // Begin, SpeechStarted, Heartbeat: nothing for the transcript.
        _ => Ok(Vec::new()),
    }
}

/// Reads frames until `Begin`. An `Error` frame or a close before it is the
/// connect failure; the model the server applied is checked against the one
/// asked for, since unknown parameters are ignored rather than refused.
async fn await_begin(ws: &mut WsStream, requested_model: &str) -> Result<(), String> {
    loop {
        let msg = match ws.next().await {
            Some(Ok(msg)) => msg,
            Some(Err(e)) => {
                return Err(crate::ai::truncate_on_char_boundary(
                    &format!("AssemblyAI WebSocket error before the session began: {e}"),
                    200,
                ))
            }
            None => return Err("AssemblyAI closed the connection before the session began.".into()),
        };
        let text = match msg {
            Message::Text(text) => text,
            Message::Close(frame) => {
                let detail = frame
                    .map(|f| format!(" ({}: {})", u16::from(f.code), f.reason))
                    .unwrap_or_default();
                return Err(crate::ai::truncate_on_char_boundary(
                    &format!("AssemblyAI closed the connection before the session began{detail}."),
                    200,
                ));
            }
            _ => continue,
        };
        let frame: AssemblyAiFrame = serde_json::from_str(&text)
            .map_err(|e| format!("Failed to parse AssemblyAI frame: {e}"))?;
        match frame.kind.as_deref() {
            Some("Begin") => {
                let applied = frame
                    .configuration
                    .as_ref()
                    .and_then(|c| c.get("model").or_else(|| c.get("speech_model")))
                    .and_then(|m| m.as_str())
                    .map(str::to_string);
                if let Some(applied) = applied {
                    if applied != requested_model {
                        crate::log::warn(&format!(
                            "assemblyai: the session runs {applied}, not the requested {requested_model}"
                        ));
                    }
                }
                return Ok(());
            }
            Some("Error") => {
                return Err(crate::ai::truncate_on_char_boundary(
                    &error_text(frame.error_code, frame.error),
                    200,
                ));
            }
            _ => continue,
        }
    }
}

impl StreamingSttBackend for AssemblyAiBackend {
    fn id(&self) -> &'static str {
        "assemblyai"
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
            let deadline = tokio::time::Instant::now() + CONNECT_DEADLINE;
            let url_str = assemblyai_ws_url(cfg);
            // The query holds the user's vocabulary, so it stays out of the error.
            let mut request = url_str.as_str().into_client_request().map_err(|e| {
                crate::ai::truncate_on_char_boundary(&format!("Invalid AssemblyAI URL: {e}"), 200)
            })?;
            request.headers_mut().insert(
                "Authorization",
                cfg.api_key
                    .trim()
                    .parse()
                    .map_err(|e| format!("Invalid AssemblyAI auth header: {e}"))?,
            );
            let connect_future = tokio_tungstenite::connect_async_with_config(
                request,
                Some(super::ws_config()),
                false,
            );
            let mut stream = match tokio::time::timeout_at(deadline, connect_future).await {
                Ok(Ok((stream, _))) => stream,
                Ok(Err(e)) => {
                    return Err(crate::ai::truncate_on_char_boundary(
                        &format!(
                            "AssemblyAI WebSocket connection error: {}",
                            super::connect_error_text(&e)
                        ),
                        200,
                    ))
                }
                Err(_) => {
                    return Err("Failed to connect to AssemblyAI WebSocket within 10s.".to_string())
                }
            };
            match tokio::time::timeout_at(deadline, await_begin(&mut stream, model_of(cfg))).await {
                Ok(Ok(())) => Ok(stream),
                Ok(Err(e)) => Err(e),
                Err(_) => Err("AssemblyAI did not start the session within 10s.".to_string()),
            }
        })
    }

    fn start_messages(&self, _cfg: &SttStreamConfig) -> Vec<Message> {
        Vec::new()
    }

    fn wrap_audio(&self, pcm: Vec<u8>) -> Message {
        Message::Binary(pcm.into())
    }

    fn parse_inbound(&self, text: &str) -> Result<Vec<TranscriptEvent>, String> {
        parse_assemblyai_frame(text, &mut AssemblyAiState::default())
    }

    /// A1: ForceEndpoint first ends the open turn, so its words come back as
    /// a final before Terminate closes the session (AssemblyAI's documented
    /// way to end a stream).
    fn finish_sequence(&self) -> Vec<Message> {
        vec![
            Message::Text(r#"{"type":"ForceEndpoint"}"#.to_string().into()),
            Message::Text(r#"{"type":"Terminate"}"#.to_string().into()),
        ]
    }

    /// No `inactivity_timeout` is set, so the session needs no keepalive;
    /// audio flows for the whole take.
    fn keepalive(&self) -> Option<Message> {
        None
    }

    fn create_session_state(&self) -> Option<Box<dyn std::any::Any + Send>> {
        Some(Box::new(AssemblyAiState::default()))
    }

    fn parse_inbound_with_state(
        &self,
        text: &str,
        state: &mut Option<Box<dyn std::any::Any + Send>>,
    ) -> Result<Vec<TranscriptEvent>, String> {
        match state
            .as_mut()
            .and_then(|s| s.downcast_mut::<AssemblyAiState>())
        {
            Some(state) => parse_assemblyai_frame(text, state),
            None => self.parse_inbound(text),
        }
    }

    fn audio_frame_bounds_ms(&self) -> Option<(u32, u32)> {
        Some((50, 1000))
    }

    fn audio_pacing_lead(&self) -> Option<Duration> {
        Some(PACING_LEAD)
    }
}

#[cfg(test)]
mod tests;
