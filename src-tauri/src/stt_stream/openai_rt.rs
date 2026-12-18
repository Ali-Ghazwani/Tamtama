use std::any::Any;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::json;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;

use super::{StreamAudioSpec, StreamingSttBackend, SttStreamConfig, TranscriptEvent, WsStream};

pub const DEFAULT_OPENAI_RT_MODEL: &str = "gpt-live-transcribe";
pub const DEFAULT_OPENAI_RT_URL: &str = "wss://api.openai.com/v1/realtime";

pub struct OpenAiRealtimeBackend;

impl OpenAiRealtimeBackend {
    pub const fn new() -> Self {
        Self
    }
}

/// FS-104: the cross-frame delta accumulator is per session now, owned by
/// the loop task -- the old process-global Mutex on the backend static was
/// shared by every take and silently skipped all state updates once
/// poisoned. `last_completed` (FS-103) dedups redelivered completed frames:
/// the assembler appends Finals, so a replay of the same (item, text) would
/// double the transcript.
#[derive(Default)]
pub struct OpenAiRtSessionState {
    delta_accum: Option<(String, String)>,
    last_completed: Option<(String, String)>,
}

/// The session shape shipped at start (verified against OpenAI's
/// realtime-transcription guide, 2026-09-20): a nested transcription
/// session with turn detection disabled — the client decides utterance
/// boundaries, not server-side VAD. F19: `language` rides the
/// transcription object only when the user picked an explicit spoken
/// language — the session's `input_language` is nullable BCP-47 and
/// absent/null means the model auto-detects.
/// The most `keywords` gpt-live-transcribe takes.
/// ORT-1: the user's terms as gpt-live-transcribe `keywords`. Only that model
/// documents the field; a term with `<`, `>` or a line break is dropped (the
/// reference refuses them).
fn openai_rt_keywords<'a>(model: &str, vocabulary: &'a [String]) -> Vec<&'a str> {
    if !model
        .trim()
        .to_ascii_lowercase()
        .starts_with("gpt-live-transcribe")
    {
        return Vec::new();
    }
    crate::ai::openai_keywords(vocabulary)
}

fn nested_session_update(
    model: &str,
    language: Option<&str>,
    vocabulary: &[String],
) -> serde_json::Value {
    // gpt-live-transcribe takes the PLURAL languages array and rejects the
    // singular field when both are sent ("Don't send both", realtime
    // transcription guide). An absent array means the model auto-detects.
    let mut transcription = match language {
        Some(lang) => json!({ "model": model, "languages": [lang] }),
        None => json!({ "model": model }),
    };
    let keywords = openai_rt_keywords(model, vocabulary);
    if !keywords.is_empty() {
        transcription["keywords"] = json!(keywords);
    }
    json!({
        "type": "session.update",
        "session": {
            "type": "transcription",
            "audio": {
                "input": {
                    "format": { "type": "audio/pcm", "rate": 24000 },
                    "transcription": transcription,
                    "turn_detection": serde_json::Value::Null
                }
            }
        }
    })
}

pub static OPENAI_REALTIME_BACKEND: OpenAiRealtimeBackend = OpenAiRealtimeBackend::new();

impl StreamingSttBackend for OpenAiRealtimeBackend {
    fn id(&self) -> &'static str {
        "openai-realtime"
    }

    fn audio_spec(&self) -> StreamAudioSpec {
        StreamAudioSpec {
            rate: 24000,
            channels: 1,
        }
    }

    fn connect<'a>(
        &'a self,
        cfg: &'a SttStreamConfig,
    ) -> Pin<Box<dyn Future<Output = Result<WsStream, String>> + Send + 'a>> {
        Box::pin(async move {
            let base = if cfg.base_url.trim().is_empty() {
                DEFAULT_OPENAI_RT_URL
            } else {
                cfg.base_url.trim()
            };

            let url_str = format!("{}?intent=transcription", super::ws_base_url(base));

            let mut req = url_str.as_str().into_client_request().map_err(|e| {
                crate::ai::truncate_on_char_boundary(
                    &format!("Invalid OpenAI Realtime WebSocket request: {e}"),
                    200,
                )
            })?;

            let auth_header = HeaderValue::from_str(&format!("Bearer {}", cfg.api_key.trim()))
                .map_err(|e| format!("Invalid Authorization header for OpenAI Realtime: {e}"))?;
            req.headers_mut().insert("Authorization", auth_header);
            // H4: GA dropped the `OpenAI-Beta: realtime=v1` header (OpenAI's
            // beta-to-GA migration list); the session shape below is GA.

            let connect_future =
                tokio_tungstenite::connect_async_with_config(req, Some(super::ws_config()), false);
            let connect_res = tokio::time::timeout(Duration::from_secs(10), connect_future).await;
            // F19: userinfo credentials in the configured endpoint must not
            // ride into error strings shown in the UI or written to the log.
            // HSA-006: all three arms also carry the 200-byte cap —
            // tungstenite's Display and the URL itself are unbounded.
            let shown_url = crate::ai::redact_url_for_display(&url_str);
            match connect_res {
                Ok(Ok((ws, _response))) => Ok(ws),
                Ok(Err(e)) => Err(crate::ai::truncate_on_char_boundary(
                    &format!(
                        "Failed to connect to OpenAI Realtime at {shown_url}: {}",
                        super::connect_error_text(&e)
                    ),
                    200,
                )),
                Err(_) => Err(crate::ai::truncate_on_char_boundary(
                    &format!("Failed to connect to OpenAI Realtime at {shown_url} within 10s."),
                    200,
                )),
            }
        })
    }

    fn start_messages(&self, cfg: &SttStreamConfig) -> Vec<Message> {
        let model = if cfg.model.trim().is_empty() {
            DEFAULT_OPENAI_RT_MODEL
        } else {
            cfg.model.trim()
        };

        vec![Message::Text(
            nested_session_update(model, cfg.explicit_language(), &cfg.vocabulary)
                .to_string()
                .into(),
        )]
    }

    fn wrap_audio(&self, pcm: Vec<u8>) -> Message {
        let b64 = STANDARD.encode(&pcm);
        let msg = json!({
            "type": "input_audio_buffer.append",
            "audio": b64
        });
        Message::Text(msg.to_string().into())
    }

    fn parse_inbound(&self, text: &str) -> Result<Vec<TranscriptEvent>, String> {
        parse_openai_realtime_frame(text)
    }

    fn create_session_state(&self) -> Option<Box<dyn Any + Send>> {
        Some(Box::new(OpenAiRtSessionState::default()))
    }

    fn parse_inbound_with_state(
        &self,
        text: &str,
        state: &mut Option<Box<dyn Any + Send>>,
    ) -> Result<Vec<TranscriptEvent>, String> {
        // The loop always creates the slot through `create_session_state`,
        // so the downcast cannot fail; a missing slot (direct calls) parses
        // with a fresh local state.
        let mut fresh = OpenAiRtSessionState::default();
        let st = match state {
            Some(boxed) => boxed
                .downcast_mut::<OpenAiRtSessionState>()
                .expect("the session state is created by this backend"),
            None => &mut fresh,
        };
        parse_openai_realtime_frame_with_state(text, st)
    }

    fn finish_sequence(&self) -> Vec<Message> {
        let msg = json!({
            "type": "input_audio_buffer.commit"
        });
        vec![Message::Text(msg.to_string().into())]
    }

    fn keepalive(&self) -> Option<Message> {
        Some(Message::Ping(Vec::new().into()))
    }

    // R-16: no transcript arrives before the commit; the Pong answering
    // the keepalive is the only sign the remote is still there.
    fn pong_proves_liveness(&self) -> bool {
        true
    }
}

pub fn parse_openai_realtime_frame(text: &str) -> Result<Vec<TranscriptEvent>, String> {
    let mut state = OpenAiRtSessionState::default();
    parse_openai_realtime_frame_with_state(text, &mut state)
}

pub fn parse_openai_realtime_frame_with_state(
    text: &str,
    state: &mut OpenAiRtSessionState,
) -> Result<Vec<TranscriptEvent>, String> {
    let value: serde_json::Value = serde_json::from_str(text)
        .map_err(|e| format!("Failed to parse OpenAI Realtime JSON: {e}"))?;

    let event_type = value.get("type").and_then(|v| v.as_str()).unwrap_or("");
    let mut events = Vec::new();

    match event_type {
        "conversation.item.input_audio_transcription.delta" => {
            let item_id = value.get("item_id").and_then(|v| v.as_str()).unwrap_or("");
            if let Some(delta) = value.get("delta").and_then(|v| v.as_str()) {
                if !delta.is_empty() {
                    let mut text_to_emit = delta.to_string();
                    match state.delta_accum.as_mut() {
                        Some((curr_id, curr_text)) if curr_id == item_id => {
                            curr_text.push_str(delta);
                            text_to_emit = curr_text.clone();
                        }
                        _ => {
                            state.delta_accum = Some((item_id.to_string(), delta.to_string()));
                        }
                    }
                    events.push(TranscriptEvent::Partial { text: text_to_emit });
                }
            }
        }
        "conversation.item.input_audio_transcription.completed" => {
            let item_id = value.get("item_id").and_then(|v| v.as_str()).unwrap_or("");
            state.delta_accum = None;
            if let Some(transcript) = value.get("transcript").and_then(|v| v.as_str()) {
                if !transcript.is_empty() {
                    let replayed =
                        state
                            .last_completed
                            .as_ref()
                            .is_some_and(|(prev_id, prev_text)| {
                                prev_id == item_id && prev_text == transcript
                            });
                    if replayed {
                        // FS-103: the assembler appends Finals, so the
                        // second delivery of the same (item, text) would
                        // double the transcript. Fully redundant: emit
                        // nothing.
                        return Ok(Vec::new());
                    }
                    state.last_completed = Some((item_id.to_string(), transcript.to_string()));
                    events.push(TranscriptEvent::Final {
                        text: transcript.to_string(),
                        language: None,
                    });
                }
            }
            events.push(TranscriptEvent::Partial {
                text: String::new(),
            });
            events.push(TranscriptEvent::SegmentEnd);
            events.push(TranscriptEvent::Finished);
        }
        "conversation.item.input_audio_transcription.failed" => {
            state.delta_accum = None;
            let err = value
                .get("error")
                .and_then(|e| e.get("message"))
                .and_then(|m| m.as_str())
                .unwrap_or("OpenAI Realtime transcription failed");
            events.push(TranscriptEvent::ProtocolError(err.to_string()));
        }
        "error" => {
            state.delta_accum = None;
            let err = value
                .get("error")
                .and_then(|e| e.get("message"))
                .and_then(|m| m.as_str())
                .unwrap_or("OpenAI Realtime error");
            events.push(TranscriptEvent::ProtocolError(err.to_string()));
        }
        _ => {
            // Ignored session/buffer management events
        }
    }

    Ok(events)
}

#[cfg(test)]
mod tests;
