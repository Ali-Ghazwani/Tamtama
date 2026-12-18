//! Deepgram streaming Speech-to-Text adapter.
//!
//! Protocol specifics:
//! - URL: wss://api.deepgram.com/v1/listen?encoding=linear16&sample_rate=16000&channels=1&interim_results=true&smart_format=true&model=...&endpointing=...
//! - Auth: `Authorization: Token <key>` request header.
//! - Audio: BINARY frames, pcm_s16le 16 kHz mono.
//! - Control: TEXT `{"type":"Finalize"}` for finish; TEXT `{"type":"KeepAlive"}` for keepalive.
//! - Events: `is_final:true` -> `Final` (trimmed phrase plus one space, so segments do not run together), `is_final:false` -> `Partial`, `speech_final:true` / `UtteranceEnd` -> `SegmentEnd`, `{"type":"Completed"}` -> `Finished`, `{"type":"Error"}` -> `ProtocolError`.

use std::pin::Pin;
use std::time::Duration;

use serde::Deserialize;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

use super::{
    EndpointProfile, StreamAudioSpec, StreamingSttBackend, SttStreamConfig, TranscriptEvent,
    WsStream,
};

pub struct DeepgramBackend;

#[derive(Debug, Clone, Deserialize)]
pub struct DeepgramAlternative {
    #[serde(default)]
    pub transcript: String,
    #[allow(dead_code)]
    pub confidence: Option<f64>,
    #[serde(default)]
    pub languages: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DeepgramChannel {
    #[serde(default)]
    pub alternatives: Vec<DeepgramAlternative>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DeepgramResponse {
    #[serde(rename = "type")]
    pub msg_type: Option<String>,
    pub channel: Option<DeepgramChannel>,
    #[serde(default)]
    pub is_final: Option<bool>,
    #[serde(default)]
    pub speech_final: Option<bool>,
    pub message: Option<String>,
    pub description: Option<String>,
    pub error: Option<String>,
}

/// Deepgram advises 20-50 keyterms and refuses the connection past 500
/// keyterm tokens ("Keyterm limit exceeded"), which would break dictation.
/// Its tokenizer is not published, so the budget is counted in bytes: a token
/// is at least one byte, and one more is charged per term.
const MAX_KEYTERMS: usize = 50;
const MAX_KEYTERM_BYTES: usize = 450;

/// The leading vocabulary terms Deepgram gets as `keyterm`, in list order, so
/// the user ranks them by putting the important ones first. Keyterm prompting
/// exists on nova-3 only; every other model gets none.
pub fn deepgram_keyterms<'a>(model: &str, vocabulary: &'a [String]) -> Vec<&'a str> {
    if !model.trim().to_ascii_lowercase().starts_with("nova-3") {
        return Vec::new();
    }
    let mut terms = Vec::new();
    let mut bytes = 0usize;
    for term in vocabulary {
        bytes += term.len() + 1;
        if terms.len() == MAX_KEYTERMS || bytes > MAX_KEYTERM_BYTES {
            break;
        }
        terms.push(term.as_str());
    }
    terms
}

/// V1: shown when a Deepgram take starts with the spoken language on Auto.
pub const DEEPGRAM_NEEDS_LANGUAGE: &str =
    "Deepgram cannot detect the spoken language while streaming. Pick Arabic or English under Settings → Voice & AI → Spoken language.";

pub fn deepgram_ws_url(cfg: &SttStreamConfig) -> String {
    let model = if cfg.model.trim().is_empty() {
        "nova-3"
    } else {
        cfg.model.trim()
    };
    let endpoint_ms = match cfg.endpoint_profile {
        EndpointProfile::Live => 300,
        EndpointProfile::Dictation => 500,
    };

    let base_ws = if cfg.base_url.trim().is_empty() {
        "wss://api.deepgram.com/v1/listen".to_string()
    } else {
        let ws_base = super::ws_base_url(&cfg.base_url);
        if ws_base.ends_with("/listen") {
            ws_base
        } else if ws_base.ends_with("/v1") {
            format!("{ws_base}/listen")
        } else {
            format!("{ws_base}/v1/listen")
        }
    };

    let encoded_model: String = url::form_urlencoded::byte_serialize(model.as_bytes()).collect();
    // F16-14: utterance_end_ms was sent without vad_events=true, so Deepgram
    // never emitted UtteranceEnd — field-verified inert. Dropped rather than
    // enabled: segmentation is driven by speech_final/endpointing, and turning
    // on VAD events would change live behavior for no benefit.
    // mip_opt_out: the user's audio stays out of Deepgram's Model Improvement
    // Program (its docs: opting out may change the price).
    let mut url = format!(
        "{base_ws}?encoding=linear16&sample_rate=16000&channels=1&interim_results=true&smart_format=true&model={encoded_model}&endpointing={endpoint_ms}&mip_opt_out=true"
    );
    // F19: Deepgram streaming has no language detection (`detect_language`
    // is pre-recorded only) and nova-3's `language=multi` covers ten
    // languages that do NOT include Arabic -- so an explicit spoken
    // language is appended verbatim and 'auto' keeps the documented
    // default. The settings page warns about exactly this gap.
    if let Some(lang) = cfg.explicit_language() {
        let encoded_lang: String = url::form_urlencoded::byte_serialize(lang.as_bytes()).collect();
        url.push_str(&format!("&language={encoded_lang}"));
    }
    for term in deepgram_keyterms(model, &cfg.vocabulary) {
        let encoded_term: String = url::form_urlencoded::byte_serialize(term.as_bytes()).collect();
        url.push_str(&format!("&keyterm={encoded_term}"));
    }
    url
}

pub fn parse_deepgram_frame(text: &str) -> Result<Vec<TranscriptEvent>, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("Failed to parse Deepgram frame: {e}"))?;
    // DG-3: the type comes first. UtteranceEnd and SpeechStarted carry
    // `channel` as an array of channel numbers, which the Results shape below
    // cannot read.
    match value.get("type").and_then(|t| t.as_str()) {
        Some(t) if t.eq_ignore_ascii_case("UtteranceEnd") => {
            return Ok(vec![TranscriptEvent::SegmentEnd]);
        }
        Some(t) if t.eq_ignore_ascii_case("SpeechStarted") => return Ok(Vec::new()),
        _ => {}
    }
    let resp: DeepgramResponse = serde_json::from_value(value)
        .map_err(|e| format!("Failed to parse Deepgram frame: {e}"))?;

    if let Some(err) = resp.error {
        return Ok(vec![TranscriptEvent::ProtocolError(format!(
            "Streaming error from Deepgram: {err}"
        ))]);
    }

    if let Some(msg_type) = resp.msg_type.as_deref() {
        if msg_type.eq_ignore_ascii_case("Error") {
            let msg = resp
                .message
                .or(resp.description)
                .unwrap_or_else(|| "Unknown error".to_string());
            return Ok(vec![TranscriptEvent::ProtocolError(format!(
                "Streaming error from Deepgram: {msg}"
            ))]);
        }
        if msg_type.eq_ignore_ascii_case("Completed") {
            return Ok(vec![TranscriptEvent::Finished]);
        }
    }

    let mut events = Vec::new();
    let is_final = resp.is_final.unwrap_or(false);
    let speech_final = resp.speech_final.unwrap_or(false);

    if let Some(channel) = resp.channel {
        if let Some(alt) = channel.alternatives.first() {
            let transcript = alt.transcript.clone();
            let lang = alt.languages.first().cloned();

            if is_final {
                // Deepgram finalizes a take in whole-phrase segments with no
                // space at either end, and the assembler appends finals
                // verbatim (Soniox tokens carry their own spaces). Each
                // segment therefore ends in one space, or the words at every
                // pause run together; the finish text is trimmed afterwards.
                let segment = transcript.trim();
                if !segment.is_empty() {
                    events.push(TranscriptEvent::Final {
                        text: format!("{segment} "),
                        language: lang,
                    });
                }
                if speech_final {
                    events.push(TranscriptEvent::SegmentEnd);
                }
                events.push(TranscriptEvent::Partial {
                    text: String::new(),
                });
            } else if !transcript.is_empty() {
                events.push(TranscriptEvent::Partial { text: transcript });
            }
        }
    }

    Ok(events)
}

impl StreamingSttBackend for DeepgramBackend {
    fn id(&self) -> &'static str {
        "deepgram"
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
            // V1: streaming Deepgram cannot detect the language, so without an
            // explicit one the model would transcribe Arabic speech as English.
            if cfg.explicit_language().is_none() {
                return Err(DEEPGRAM_NEEDS_LANGUAGE.to_string());
            }
            let url_str = deepgram_ws_url(cfg);
            // HSA-006: tungstenite's Display and the configured URL are both
            // unbounded; every connect error carries the sync path's 200-byte cap.
            let mut request = url_str.as_str().into_client_request().map_err(|e| {
                crate::ai::truncate_on_char_boundary(&format!("Invalid Deepgram URL: {e}"), 200)
            })?;

            let auth_header = format!("Token {}", cfg.api_key.trim());
            request.headers_mut().insert(
                "Authorization",
                auth_header
                    .parse()
                    .map_err(|e| format!("Invalid Deepgram auth header: {e}"))?,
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
                    &format!(
                        "Deepgram WebSocket connection error: {}",
                        super::connect_error_text(&e)
                    ),
                    200,
                )),
                Err(_) => Err("Failed to connect to Deepgram WebSocket within 10s.".to_string()),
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
        parse_deepgram_frame(text)
    }

    fn finish_sequence(&self) -> Vec<Message> {
        // FA-09: Deepgram's streaming reference — Finalize flushes what is
        // buffered, CloseStream ends the audio stream so the server delivers
        // its remaining finals before closing. Finalize alone left the tail
        // of the take waiting on the drain deadline.
        vec![
            Message::Text(r#"{"type":"Finalize"}"#.to_string().into()),
            Message::Text(r#"{"type":"CloseStream"}"#.to_string().into()),
        ]
    }

    fn keepalive(&self) -> Option<Message> {
        Some(Message::Text(r#"{"type":"KeepAlive"}"#.to_string().into()))
    }
}

#[cfg(test)]
mod tests;
