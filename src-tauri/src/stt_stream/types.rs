//! Shared stream types: audio spec, transcript events, config and endpointing profile.

use serde::Serialize;
use zeroize::Zeroizing;

/// Audio specification expected by a provider's streaming WebSocket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamAudioSpec {
    pub rate: u32,
    pub channels: u16,
}

/// Normalized transcript events produced by provider streaming adapters.
#[derive(Debug, Clone, PartialEq)]
pub enum TranscriptEvent {
    /// Append final text to finals buffer.
    Final {
        text: String,
        language: Option<String>,
    },
    /// Replace current non-final hypothesis.
    Partial { text: String },
    /// Segment boundary / punctuation / utterance completed signal.
    SegmentEnd,
    /// Provider signalled stream completion.
    Finished,
    /// Provider reported a protocol or execution error.
    ProtocolError(String),
}

#[derive(Clone)]
pub struct SttStreamConfig {
    pub provider: String,
    /// F19: Zeroized on drop. The protocol itself still copies the key into
    /// a header buffer, so this shortens the key's
    /// plaintext window rather than eliminating it.
    pub api_key: Zeroizing<String>,
    pub model: String,
    pub endpoint_profile: EndpointProfile,
    pub base_url: String,
    /// F19: the configured spoken language ('auto', empty, or a BCP-47
    /// code). Consult through `explicit_language`.
    pub language: String,
    /// Terms the provider should expect (`voice.sttVocabulary`, normalized).
    pub vocabulary: Vec<String>,
}

/// F-40: never print the key (see `config::redacted_key`).
impl std::fmt::Debug for SttStreamConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SttStreamConfig")
            .field("provider", &self.provider)
            .field("api_key", &crate::config::redacted_key(&self.api_key))
            .field("model", &self.model)
            .field("endpoint_profile", &self.endpoint_profile)
            .field("base_url", &self.base_url)
            .field("language", &self.language)
            .field("vocabulary", &self.vocabulary)
            .finish()
    }
}

impl SttStreamConfig {
    /// F19: the explicit spoken language, or `None` when the user left the
    /// choice at auto. Backends that cannot auto-detect at all (Deepgram
    /// streaming) and backends with a nullable hint (OpenAI-RT
    /// `input_language`) both key off this.
    pub fn explicit_language(&self) -> Option<&str> {
        let lang = self.language.trim();
        if lang.is_empty() || lang.eq_ignore_ascii_case("auto") {
            None
        } else {
            Some(lang)
        }
    }
}

pub type WsStream =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Endpoint-detection profiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum EndpointProfile {
    /// Default / pause-heavy dictation (PTT). latency 0, sensitivity 0, 2 s cap.
    Dictation,
    /// Lower-latency live captions / turn-taking. latency 2, sensitivity 0.3, 1.5 s cap.
    Live,
}

impl EndpointProfile {
    pub fn from_config(value: &str) -> Self {
        if value.eq_ignore_ascii_case("live") {
            Self::Live
        } else {
            Self::Dictation
        }
    }

    pub fn latency_level(self) -> u8 {
        match self {
            Self::Dictation => 0,
            Self::Live => 2,
        }
    }

    pub fn sensitivity(self) -> f64 {
        match self {
            Self::Dictation => 0.0,
            Self::Live => 0.3,
        }
    }

    pub fn max_delay_ms(self) -> u32 {
        match self {
            Self::Dictation => 2000,
            Self::Live => 1500,
        }
    }
}
