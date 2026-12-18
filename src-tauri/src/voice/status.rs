//! The voice status: which keys and models are ready.

use super::types::VoiceStatus;
use tauri::State;

pub fn status_of(cfg: &crate::config::Config) -> VoiceStatus {
    let stt_key_set = crate::config::has_credentials(&cfg.ai, crate::config::KeySlot::Stt);
    let text_key_set = crate::config::has_credentials(&cfg.ai, crate::config::KeySlot::Text);
    // Only providers without a default host need an explicit base URL (Cohere
    // falls back to api.cohere.com). Reporting "no endpoint" for a Cohere
    // install with an empty base URL claimed the app was not ready when
    // transcribe() would have worked fine.
    let stt_needs_base_url =
        crate::ai::Provider::of(&cfg.ai.stt_provider).requires_explicit_base_url();
    let reason = if cfg.ai.stt_base_url.trim().is_empty() && stt_needs_base_url {
        Some("No speech endpoint is configured.".to_string())
    } else if !stt_key_set {
        Some("Add your speech API key to start dictating.".to_string())
    } else if cfg.ai.stt_model.trim().is_empty() {
        // A-038: an empty model used to save clean and detonate mid-dictation;
        // refusing before the mic opens is the same contract as every other
        // missing credential.
        Some("No Speech-to-Text model selected. Pick a model in Settings → Voice & AI.".to_string())
    } else {
        crate::stt_stream::missing_language_reason(&cfg.ai.stt_provider, &cfg.voice.default_lang)
            .map(str::to_string)
    };
    VoiceStatus {
        ready: reason.is_none(),
        reason,
        stt_key_set,
        text_key_set,
        // F19: the dead `onboarded` field is gone from the schema and this
        // payload — no reader ever consumed it.
        // status_of is a pure function of the config; the live binding state is
        // filled in by the voice_status command, which can reach Core.
        hotkey_ok: true,
        hotkey_replaced_from: None,
        hotkey: cfg.voice.hotkey.clone(),
        command_hotkey_ok: true,
        stt_provider: cfg.ai.stt_provider.clone(),
        stt_streaming: crate::stt_stream::streaming_backend(&cfg.ai.stt_provider).is_some(),
    }
}

#[tauri::command]
pub fn voice_status(core: State<'_, crate::Core>) -> VoiceStatus {
    let mut status = status_of(&core.config.get());
    status.hotkey_ok = core.hotkey_ok.load(std::sync::atomic::Ordering::Relaxed);
    status.command_hotkey_ok = core
        .command_hotkey_ok
        .load(std::sync::atomic::Ordering::Relaxed);
    status.hotkey_replaced_from = core
        .hotkey_replaced_from
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    status
}
