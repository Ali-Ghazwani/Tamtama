//! Probing a speech-to-text endpoint for the capability it needs.

use crate::ai::CheckError;
use crate::config::Config;

/// What proves, beyond a models listing, that an STT provider will take audio.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum SttCapabilityCheck {
    /// POST to the upload route; a 404 means the host has no transcription.
    UploadRoute,
    /// Deepgram's models listing is public, so the key is checked on its own.
    DeepgramKey,
    /// No models listing at all: the documented models are offered and the
    /// key is checked on the provider's own REST route.
    StreamKey,
    /// Streaming-only provider with no REST route to probe: the live
    /// WebSocket on first dictation is the real check.
    ModelsListingOnly,
}

/// Streaming-only providers have no OpenAI-style upload route, so probing it
/// 404s by design. Keyed on the same registry `transcribe` routes by, so a new
/// streaming backend is covered without touching the connection test.
pub(super) fn stt_capability_check(provider: &str) -> SttCapabilityCheck {
    if crate::stt_stream::streaming_backend(provider).is_none() {
        SttCapabilityCheck::UploadRoute
    } else if provider.trim().eq_ignore_ascii_case("deepgram") {
        SttCapabilityCheck::DeepgramKey
    } else if crate::ai::fixed_stream_models(provider).is_some() {
        SttCapabilityCheck::StreamKey
    } else {
        SttCapabilityCheck::ModelsListingOnly
    }
}

/// Outcome of a models listing that succeeded; `capability` says whether the
/// provider's own check passed too.
pub(super) struct SttEndpointCheck {
    pub(super) models: Vec<String>,
    /// False when the provider has no listing of its speech models (Cohere):
    /// the model name is then not judged.
    pub(super) models_listed: bool,
    pub(super) list_latency_ms: u64,
    pub(super) capability: Result<(), CheckError>,
}

/// The STT half of both connection tests: list the models, then run the
/// provider's capability check. `Err` is a failed models listing.
pub(super) async fn check_stt_endpoint(
    client: &crate::ai::AiClient,
    cfg: &Config,
) -> Result<SttEndpointCheck, CheckError> {
    let ai = &cfg.ai;
    let started = std::time::Instant::now();
    if let Some(models) = crate::ai::fixed_stream_models(&ai.stt_provider) {
        let capability = client
            .verify_stream_key(&ai.stt_provider, &ai.stt_base_url, &ai.stt_api_key)
            .await;
        return Ok(SttEndpointCheck {
            models: models.iter().map(|m| m.to_string()).collect(),
            models_listed: true,
            list_latency_ms: started.elapsed().as_millis() as u64,
            capability,
        });
    }
    // X-8: Cohere's models listing does not cover its transcription models;
    // the upload probe alone checks the route and the key.
    if crate::ai::Provider::of(&ai.stt_provider) == crate::ai::Provider::Cohere {
        let capability = client
            .probe_stt_capability(&ai.stt_provider, &ai.stt_base_url, &ai.stt_api_key)
            .await;
        return Ok(SttEndpointCheck {
            models: Vec::new(),
            models_listed: false,
            list_latency_ms: started.elapsed().as_millis() as u64,
            capability,
        });
    }
    let models_base = crate::ai::models_base_for(&ai.stt_provider, &ai.stt_base_url);
    let models = client
        .list_models_checked(
            &models_base,
            &ai.stt_api_key,
            crate::ai::stt_models_query(&ai.stt_provider),
        )
        .await?;
    let list_latency_ms = started.elapsed().as_millis() as u64;
    let capability = match stt_capability_check(&ai.stt_provider) {
        SttCapabilityCheck::UploadRoute => {
            client
                .probe_stt_capability(&ai.stt_provider, &ai.stt_base_url, &ai.stt_api_key)
                .await
        }
        SttCapabilityCheck::DeepgramKey => {
            client
                .verify_deepgram_key(&ai.stt_base_url, &ai.stt_api_key)
                .await
        }
        // Answered before the models listing above.
        SttCapabilityCheck::StreamKey | SttCapabilityCheck::ModelsListingOnly => Ok(()),
    };
    Ok(SttEndpointCheck {
        models,
        models_listed: true,
        list_latency_ms,
        capability,
    })
}

/// True when ONE probe result can safely stand in for both connection slots.
/// Provider identity is part of the answer, not just URL and key: the same
/// host serves different route families per provider, so an STT models
/// listing proves nothing about a chat-completions route when the two slots
/// name different providers.
///
/// X-8: only a general STT listing can stand in: OpenRouter's is narrowed to
/// speech models and Cohere's is skipped.
pub(super) fn connection_slots_share_probe(cfg: &Config) -> bool {
    crate::ai::stt_models_query(&cfg.ai.stt_provider).is_none()
        && crate::ai::Provider::of(&cfg.ai.stt_provider) != crate::ai::Provider::Cohere
        && cfg.ai.stt_provider == cfg.ai.text_provider
        && cfg.ai.stt_base_url.trim() == cfg.ai.text_base_url.trim()
        && cfg.ai.stt_api_key.trim() == cfg.ai.text_api_key.trim()
}
