//! Speechmatics real-time Speech-to-Text adapter.
//!
//! Protocol specifics (docs.speechmatics.com, real-time API reference):
//! - URL: wss://eu.rt.speechmatics.com/v2/ (also us.rt, global.rt); the
//!   language is set in `StartRecognition`, not the path.
//! - Auth: `Authorization: Bearer <key>` request header.
//! - `connect` sends `StartRecognition` and waits for `RecognitionStarted`,
//!   so no audio reaches the server before the session exists.
//! - Arabic is sent as the bilingual pack `ar_en` (Arabic and English in the
//!   same stream); the Enhanced real-time model detects no language, so Auto
//!   is refused.
//! - Audio: BINARY pcm_s16le (`AddAudio`); the server acks `AudioAdded`.
//! - `AddPartialTranscript` / `AddTranscript`: `metadata.transcript` is the
//!   segment text; each final segment ends in one space. The documented
//!   `alternatives[].language` is always the requested pack (`ar_en`), not a
//!   per-word language, so it only confirms the pack.
//! - Finish: `{"message":"EndOfStream","last_seq_no":N}` with N the number of
//!   audio messages sent, answered by `EndOfTranscript`.
//! - Errors: `{"message":"Error","type":"..","reason":".."}`, then a close.

use std::pin::Pin;
use std::time::Duration;

use futures_util::StreamExt;
use serde::Deserialize;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

use super::{StreamAudioSpec, StreamingSttBackend, SttStreamConfig, TranscriptEvent, WsStream};

pub const SPEECHMATICS_WS_ENDPOINT: &str = "wss://eu.rt.speechmatics.com/v2";
pub const SPEECHMATICS_DEFAULT_MODEL: &str = "enhanced";

/// The docs allow 20,000 entries but warn that large lists delay the start
/// by up to 15 s; dictation vocabularies are far smaller.
const MAX_VOCAB: usize = 1000;

/// The handshake and `RecognitionStarted` share one deadline, so a take
/// never waits on two timeouts back to back. `RecognitionStarted` can lag the
/// handshake while a vocabulary loads.
const CONNECT_DEADLINE: Duration = Duration::from_secs(15);

/// Shown when a Speechmatics take starts with the spoken language on Auto.
pub const SPEECHMATICS_NEEDS_LANGUAGE: &str =
    "Speechmatics' Enhanced real-time model cannot detect the spoken language. Pick Arabic (Arabic and English together) or English under Settings → Voice & AI → Spoken language.";

pub struct SpeechmaticsBackend;

/// The language pack for the configured spoken language: Arabic becomes the
/// bilingual `ar_en` pack, anything else its primary subtag.
pub fn speechmatics_language(cfg: &SttStreamConfig) -> Option<String> {
    let lang = cfg.explicit_language()?.to_ascii_lowercase();
    let primary = lang.split(['-', '_']).next().unwrap_or(&lang).to_string();
    Some(match primary.as_str() {
        "ar" | "ara" | "arabic" => "ar_en".to_string(),
        _ => primary,
    })
}

pub fn speechmatics_ws_url(cfg: &SttStreamConfig) -> String {
    let base = if cfg.base_url.trim().is_empty() {
        SPEECHMATICS_WS_ENDPOINT.to_string()
    } else {
        let ws_base = super::ws_base_url(&cfg.base_url);
        if ws_base.ends_with("/v2") {
            ws_base
        } else {
            format!("{ws_base}/v2")
        }
    };
    format!("{base}/")
}

pub fn start_recognition(cfg: &SttStreamConfig, language: &str) -> serde_json::Value {
    let model = match cfg.model.trim() {
        "" => SPEECHMATICS_DEFAULT_MODEL,
        m => m,
    };
    let mut transcription = serde_json::json!({
        "language": language,
        "model": model,
        "enable_partials": true,
        "max_delay": f64::from(cfg.endpoint_profile.max_delay_ms()) / 1000.0,
    });
    let vocab: Vec<&str> = cfg
        .vocabulary
        .iter()
        .map(|t| t.trim())
        .filter(|t| !t.is_empty())
        .take(MAX_VOCAB)
        .collect();
    if !vocab.is_empty() {
        transcription["additional_vocab"] = serde_json::json!(vocab);
    }
    serde_json::json!({
        "message": "StartRecognition",
        "audio_format": {"type": "raw", "encoding": "pcm_s16le", "sample_rate": 16000},
        "transcription_config": transcription,
    })
}

#[derive(Debug, Deserialize)]
struct SpeechmaticsAlternative {
    #[serde(default)]
    language: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SpeechmaticsResult {
    #[serde(default)]
    alternatives: Vec<SpeechmaticsAlternative>,
}

#[derive(Debug, Deserialize)]
struct SpeechmaticsMetadata {
    #[serde(default)]
    transcript: String,
}

#[derive(Debug, Deserialize)]
struct SpeechmaticsFrame {
    message: String,
    #[serde(default)]
    metadata: Option<SpeechmaticsMetadata>,
    #[serde(default)]
    results: Vec<SpeechmaticsResult>,
    #[serde(rename = "type", default)]
    kind: Option<String>,
    #[serde(default)]
    reason: Option<String>,
}

fn error_text(kind: Option<String>, reason: Option<String>) -> String {
    format!(
        "Streaming error from Speechmatics ({}): {}",
        crate::log::bounded_provider_detail(kind.as_deref().unwrap_or("unknown_error")),
        crate::log::bounded_provider_detail(reason.as_deref().unwrap_or("no reason given"))
    )
}

pub fn parse_speechmatics_frame(text: &str) -> Result<Vec<TranscriptEvent>, String> {
    let frame: SpeechmaticsFrame = serde_json::from_str(text)
        .map_err(|e| format!("Failed to parse Speechmatics frame: {e}"))?;
    let transcript = frame.metadata.map(|m| m.transcript).unwrap_or_default();
    match frame.message.as_str() {
        "AddPartialTranscript" => Ok(vec![TranscriptEvent::Partial {
            text: transcript.trim().to_string(),
        }]),
        "AddTranscript" => {
            let mut events = Vec::new();
            let segment = transcript.trim();
            if !segment.is_empty() {
                let language = frame
                    .results
                    .iter()
                    .flat_map(|r| r.alternatives.iter())
                    .find_map(|a| a.language.clone())
                    .filter(|l| !l.trim().is_empty());
                events.push(TranscriptEvent::Final {
                    text: format!("{segment} "),
                    language,
                });
            }
            events.push(TranscriptEvent::Partial {
                text: String::new(),
            });
            Ok(events)
        }
        "EndOfTranscript" => Ok(vec![TranscriptEvent::Finished]),
        "Error" => Ok(vec![TranscriptEvent::ProtocolError(error_text(
            frame.kind,
            frame.reason,
        ))]),
        // RecognitionStarted, AudioAdded, EndOfUtterance, Info, Warning.
        _ => Ok(Vec::new()),
    }
}

/// Sends `StartRecognition` and reads until `RecognitionStarted`; an `Error`
/// or a close before it fails the connect with its reason.
async fn start_session(ws: &mut WsStream, start: serde_json::Value) -> Result<(), String> {
    super::send_bounded(ws, Message::Text(start.to_string().into()))
        .await
        .map_err(|e| format!("Failed to start the Speechmatics session: {e}"))?;
    loop {
        let msg = match ws.next().await {
            Some(Ok(msg)) => msg,
            Some(Err(e)) => {
                return Err(crate::ai::truncate_on_char_boundary(
                    &format!("Speechmatics WebSocket error before recognition started: {e}"),
                    200,
                ))
            }
            None => {
                return Err("Speechmatics closed the connection before recognition started.".into())
            }
        };
        let text = match msg {
            Message::Text(text) => text,
            Message::Close(frame) => {
                let detail = frame
                    .map(|f| format!(" ({}: {})", u16::from(f.code), f.reason))
                    .unwrap_or_default();
                return Err(crate::ai::truncate_on_char_boundary(
                    &format!(
                        "Speechmatics closed the connection before recognition started{detail}."
                    ),
                    200,
                ));
            }
            _ => continue,
        };
        let frame: SpeechmaticsFrame = serde_json::from_str(&text)
            .map_err(|e| format!("Failed to parse Speechmatics frame: {e}"))?;
        match frame.message.as_str() {
            "RecognitionStarted" => return Ok(()),
            "Error" => {
                return Err(crate::ai::truncate_on_char_boundary(
                    &error_text(frame.kind, frame.reason),
                    200,
                ))
            }
            _ => continue,
        }
    }
}

impl StreamingSttBackend for SpeechmaticsBackend {
    fn id(&self) -> &'static str {
        "speechmatics"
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
            let Some(language) = speechmatics_language(cfg) else {
                return Err(SPEECHMATICS_NEEDS_LANGUAGE.to_string());
            };
            let deadline = tokio::time::Instant::now() + CONNECT_DEADLINE;
            let url_str = speechmatics_ws_url(cfg);
            let mut request = url_str.as_str().into_client_request().map_err(|e| {
                crate::ai::truncate_on_char_boundary(&format!("Invalid Speechmatics URL: {e}"), 200)
            })?;
            request.headers_mut().insert(
                "Authorization",
                format!("Bearer {}", cfg.api_key.trim())
                    .parse()
                    .map_err(|e| format!("Invalid Speechmatics auth header: {e}"))?,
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
                            "Speechmatics WebSocket connection error: {}",
                            super::connect_error_text(&e)
                        ),
                        200,
                    ))
                }
                Err(_) => {
                    return Err(
                        "Failed to connect to Speechmatics WebSocket within 15s.".to_string()
                    )
                }
            };
            let start = start_recognition(cfg, &language);
            match tokio::time::timeout_at(deadline, start_session(&mut stream, start)).await {
                Ok(Ok(())) => Ok(stream),
                Ok(Err(e)) => {
                    let _ =
                        tokio::time::timeout(super::CANCEL_GRACE_TIMEOUT, stream.close(None)).await;
                    Err(e)
                }
                Err(_) => Err("Speechmatics did not start recognition within 15s.".to_string()),
            }
        })
    }

    /// `StartRecognition` already went out inside `connect`.
    fn start_messages(&self, _cfg: &SttStreamConfig) -> Vec<Message> {
        Vec::new()
    }

    fn wrap_audio(&self, pcm: Vec<u8>) -> Message {
        Message::Binary(pcm.into())
    }

    fn parse_inbound(&self, text: &str) -> Result<Vec<TranscriptEvent>, String> {
        parse_speechmatics_frame(text)
    }

    fn finish_sequence(&self) -> Vec<Message> {
        self.finish_sequence_for(0, &mut None)
    }

    /// Audio flows for the whole take, far inside the 3-minute no-audio limit.
    fn keepalive(&self) -> Option<Message> {
        None
    }

    fn finish_sequence_for(
        &self,
        audio_frames_sent: u64,
        _state: &mut Option<Box<dyn std::any::Any + Send>>,
    ) -> Vec<Message> {
        vec![Message::Text(
            serde_json::json!({"message": "EndOfStream", "last_seq_no": audio_frames_sent})
                .to_string()
                .into(),
        )]
    }
}

#[cfg(test)]
mod tests;
