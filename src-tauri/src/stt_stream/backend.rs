//! The `StreamingSttBackend` trait and backend selection.

use super::assemblyai;
use super::deepgram;
use super::elevenlabs;
use super::openai_rt;
use super::soniox;
use super::speechmatics;
use super::types::StreamAudioSpec;
use super::types::SttStreamConfig;
use super::types::TranscriptEvent;
use super::types::WsStream;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message;

/// Pluggable backend trait for streaming Speech-to-Text providers.
pub trait StreamingSttBackend: Send + Sync {
    fn id(&self) -> &'static str;
    fn audio_spec(&self) -> StreamAudioSpec;
    fn connect<'a>(
        &'a self,
        cfg: &'a SttStreamConfig,
    ) -> Pin<Box<dyn Future<Output = Result<WsStream, String>> + Send + 'a>>;
    fn start_messages(&self, cfg: &SttStreamConfig) -> Vec<Message>;
    fn wrap_audio(&self, pcm: Vec<u8>) -> Message;
    fn parse_inbound(&self, text: &str) -> Result<Vec<TranscriptEvent>, String>;
    fn finish_sequence(&self) -> Vec<Message>;
    fn keepalive(&self) -> Option<Message>;

    /// R-16: a backend that sends nothing until the commit at the end
    /// (OpenAI Realtime) has no transcript traffic to feed the read-idle
    /// watchdog, so an inbound Pong counts as remote proof of life there.
    /// Default: only transcript-bearing traffic does (F16-04, FA-07).
    fn pong_proves_liveness(&self) -> bool {
        false
    }

    /// FA-05: an ordinary provider error event may be a rejection of the
    /// session shape rather than a dead take. If the backend knows a
    /// documented alternative shape, it returns the re-send message here --
    /// exactly once per take -- and the live loop keeps the take alive
    /// instead of discarding it. Default: no recovery exists.
    fn recovery_message(&self, _error: &str) -> Option<Message> {
        let _ = _error;
        None
    }

    /// FS-104: provider adapters with cross-frame state (OpenAI-RT's delta
    /// accumulator) own it per session, created by the loop before the first
    /// frame, instead of a process-global Mutex shared by every take.
    /// Backends without state return None and parse through
    /// `parse_inbound`.
    fn create_session_state(&self) -> Option<Box<dyn std::any::Any + Send>> {
        None
    }

    /// FS-104: the loop's parse entry. The default delegates to the
    /// stateless `parse_inbound`; stateful backends downcast the slot they
    /// created and thread their per-session state through it.
    fn parse_inbound_with_state(
        &self,
        text: &str,
        _state: &mut Option<Box<dyn std::any::Any + Send>>,
    ) -> Result<Vec<TranscriptEvent>, String> {
        self.parse_inbound(text)
    }

    /// The `(min, max)` length in milliseconds the provider accepts for one
    /// audio message. The loop then merges short chunks, splits long ones
    /// (the pre-roll is up to 2 s) and pads the last one with silence.
    /// Default: chunks are sent as they arrive.
    fn audio_frame_bounds_ms(&self) -> Option<(u32, u32)> {
        None
    }

    /// For a provider that closes the session when audio arrives faster than
    /// real time: how far ahead of the wall clock the sent audio may run
    /// before the loop waits. Default: no pacing.
    fn audio_pacing_lead(&self) -> Option<Duration> {
        None
    }

    /// The finish sequence, given how many audio messages the provider
    /// accepted and the backend's session state. Default: `finish_sequence`.
    fn finish_sequence_for(
        &self,
        audio_frames_sent: u64,
        _state: &mut Option<Box<dyn std::any::Any + Send>>,
    ) -> Vec<Message> {
        let _ = audio_frames_sent;
        self.finish_sequence()
    }
}

/// Provider registry lookup for streaming STT backends.
/// Why a take cannot start: the provider cannot detect the spoken language
/// while streaming and the language is left at Auto. Checked by the
/// readiness gate, so the refusal comes before the mic opens.
pub fn missing_language_reason(provider: &str, language: &str) -> Option<&'static str> {
    let language = language.trim();
    if !(language.is_empty() || language.eq_ignore_ascii_case("auto")) {
        return None;
    }
    match provider.trim().to_ascii_lowercase().as_str() {
        "deepgram" => Some(deepgram::DEEPGRAM_NEEDS_LANGUAGE),
        "speechmatics" => Some(speechmatics::SPEECHMATICS_NEEDS_LANGUAGE),
        _ => None,
    }
}

pub fn streaming_backend(provider: &str) -> Option<&'static (dyn StreamingSttBackend + 'static)> {
    match provider.trim().to_ascii_lowercase().as_str() {
        "soniox" => Some(&soniox::SonioxBackend),
        "deepgram" => Some(&deepgram::DeepgramBackend),
        "openai-realtime" => Some(&openai_rt::OPENAI_REALTIME_BACKEND),
        "elevenlabs" => Some(&elevenlabs::ElevenLabsBackend),
        "assemblyai" => Some(&assemblyai::AssemblyAiBackend),
        "speechmatics" => Some(&speechmatics::SpeechmaticsBackend),
        _ => None,
    }
}
