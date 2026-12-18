//! Shared voice types: results, status, the transcribe arguments and their size caps.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceResult {
    /// What the provider heard, verbatim.
    pub transcript: String,
    /// The processed form for modes 2-4. None for as-is.
    pub processed: Option<String>,
    pub language: Option<String>,
    pub mode: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceStatus {
    pub ready: bool,
    pub reason: Option<String>,
    pub stt_key_set: bool,
    pub text_key_set: bool,
    /// False when Windows refused the push-to-talk shortcut, usually because
    /// another application already owns the combination.
    pub hotkey_ok: bool,
    /// The default shortcut that was taken at startup, when the app moved to
    /// the next free default on its own (F-68); `None` otherwise.
    pub hotkey_replaced_from: Option<String>,
    /// The configured push-to-talk shortcut, read with the fields above.
    pub hotkey: String,
    /// Feature C: false when the command shortcut is set and not bound.
    pub command_hotkey_ok: bool,
    /// Backend truth about the STT provider (F7-01). The widget routes a take
    /// (streaming vs sync) off THIS, never off its own possibly-empty config
    /// store: a boot-time IPC miss used to leave the store without
    /// `ai.sttProvider`, skipping streaming AND both soniox sync-guards in
    /// one move, so the take hit the sync command and failed with the
    /// streaming-only refusal.
    pub stt_provider: String,
    pub stt_streaming: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscribeArgs {
    pub audio: String, // base64 encoded
    pub mime: String,
    pub segment: String,
    pub mode: String,
    /// Feature A: the take's app style, resolved when it started.
    #[serde(default)]
    pub style: Option<String>,
}

/// Generous upper bound on one recording's decoded audio, not a tight fit to
/// the widget's own 5-minute watchdog. A 5-minute take is at most ~9.6 MB as
/// 16kHz/16-bit mono WAV (the format anything that needs conversion is sent
/// as) -- this leaves comfortable headroom for that while still bounding an
/// upload that bypassed the frontend's own limit entirely.
pub(super) const MAX_AUDIO_BYTES: usize = 25 * 1024 * 1024;

impl TranscribeArgs {
    pub(super) fn audio_bytes(&self) -> Result<Vec<u8>, String> {
        // Decoded size is ~3/4 of the base64 length. Bound the string itself so
        // an oversized IPC payload cannot allocate the decoded buffer first
        // (same class of cap as the response-body limits in ai.rs).
        let max_b64 = MAX_AUDIO_BYTES.div_ceil(3) * 4;
        if self.audio.len() > max_b64 {
            return Err(format!(
                "Recording is too large (over {} MB).",
                MAX_AUDIO_BYTES / (1024 * 1024)
            ));
        }

        use base64::{engine::general_purpose, Engine as _};
        let bytes = general_purpose::STANDARD
            .decode(&self.audio)
            .map_err(|e| format!("Invalid base64 audio: {e}"))?;
        if bytes.len() > MAX_AUDIO_BYTES {
            return Err(format!(
                "Recording is too large ({:.1} MB, limit {} MB).",
                bytes.len() as f64 / (1024.0 * 1024.0),
                MAX_AUDIO_BYTES / (1024 * 1024)
            ));
        }
        Ok(bytes)
    }
}

/// F19: the mode and segment strings were the one unbounded IPC input left —
/// fully materialized before any allowlist ran. Real values are single
/// words; anything past these caps is hostile, not a mode.
pub fn validate_take_labels(mode: &str, segment: &str) -> Result<(), String> {
    if mode.len() > 32 {
        return Err("Unknown dictation mode.".into());
    }
    if segment.len() > 16 {
        return Err("Unknown output language.".into());
    }
    Ok(())
}

// A generous upper bound on one dictation-derived transcript, not a tight fit
// to normal speech length. Continuous speech at 150 wpm for over an hour is
// under 50,000 characters; this leaves comfortable headroom while still
// bounding an invoke with an unbounded text payload from carrying that
// string into memory and into the configured LLM provider's request body,
// unlike transcribe's explicit MAX_AUDIO_BYTES cap on the audio path.
// (FA-14: the dead `process_text` command was removed — the typed
// injection route and the clipboard cap share this constant instead.)
pub(crate) const MAX_PROCESS_TEXT_CHARS: usize = 500_000;
