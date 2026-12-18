//! Model listing: parsing ids and the model-list endpoints.

/// Collects model IDs from a provider's list-models JSON.
///
/// OpenAI-compatible hosts (`GET …/models`) return `{ "data": [{ "id": "…" }] }`.
/// Soniox (`GET https://api.soniox.com/v1/models`) returns `{ "models": [{ "id": "…" }] }`.
/// Deepgram (`GET https://api.deepgram.com/v1/models`) returns `{ "models": [{ "name": "…" }] }` or `{ "results": […] }`.
/// The live Deepgram API (checked 2026-10-10) answers
/// `{ "stt": [{ "name": "general", "canonical_name": "nova-3-general", "architecture": "nova-3" }], "tts": […] }`:
/// `name` is only the variant there, so the ids are `canonical_name` plus the
/// family alias (`nova-3`) Deepgram accepts for it. `tts` voices are not models
/// this app can use and are left out.
pub(crate) fn parse_model_ids(body: &serde_json::Value) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    if let Some(stt) = body.get("stt").and_then(|v| v.as_array()) {
        for m in stt {
            let field = |name: &str| m.get(name).and_then(|v| v.as_str()).unwrap_or("");
            let canonical = field("canonical_name");
            let family = field("architecture");
            let is_family_alias = !family.is_empty()
                && canonical
                    .strip_prefix(family)
                    .is_some_and(|rest| rest.starts_with('-'));
            let alias = if is_family_alias { family } else { "" };
            for id in [alias, canonical] {
                if !id.is_empty() && !ids.iter().any(|existing| existing == id) {
                    ids.push(id.to_string());
                }
            }
        }
    }
    for key in ["data", "models", "results"] {
        let Some(arr) = body.get(key).and_then(|v| v.as_array()) else {
            continue;
        };
        for m in arr {
            if let Some(s) = m.as_str() {
                if !s.is_empty() && !ids.iter().any(|existing| existing == s) {
                    ids.push(s.to_string());
                }
                continue;
            }
            for id_field in ["id", "name", "canonical_name", "model_id"] {
                if let Some(id) = m.get(id_field).and_then(|v| v.as_str()) {
                    if !id.is_empty() && !ids.iter().any(|existing| existing == id) {
                        ids.push(id.to_string());
                        break;
                    }
                }
            }
        }
    }
    ids
}

/// Documented Soniox aliases (https://soniox.com/docs/stt/models, 2026-09-17):
/// `stt-rt-v4` → `stt-rt-v5`, `stt-async-v4` → `stt-async-v5`. The GET /v1/models
/// example still lists the v4 ids; treating them as equivalent stops a false
/// "model not found" on the current real-time preset.
pub(super) fn soniox_canonical_model(id: &str) -> &str {
    match id {
        "stt-rt-v4" => "stt-rt-v5",
        "stt-async-v4" => "stt-async-v5",
        other => other,
    }
}

/// Whether `configured` appears in the provider's model listing.
///
/// Exact match for every provider. Soniox also matches across the documented
/// v4/v5 aliases so a catalog that still advertises `stt-rt-v4` accepts the
/// shipped preset `stt-rt-v5`.
pub(crate) fn model_id_is_listed(configured: &str, listed: &[String], provider: &str) -> bool {
    if configured.is_empty() || listed.is_empty() {
        return false;
    }
    if listed.iter().any(|m| m == configured) {
        return true;
    }
    if provider.eq_ignore_ascii_case("soniox") {
        let want = soniox_canonical_model(configured);
        listed.iter().any(|m| soniox_canonical_model(m) == want)
    } else {
        false
    }
}

/// The documented models of the streaming providers that publish no models
/// listing (ElevenLabs lists TTS and STT together, AssemblyAI and Speechmatics
/// none); the connection test offers these instead.
pub(crate) fn fixed_stream_models(provider: &str) -> Option<&'static [&'static str]> {
    match provider.trim().to_ascii_lowercase().as_str() {
        "elevenlabs" => Some(&["scribe_v2_realtime"]),
        "assemblyai" => Some(&[
            "universal-3-6-pro",
            "universal-3-5-pro",
            "universal-streaming-multilingual",
            "universal-streaming-english",
        ]),
        "speechmatics" => Some(&["enhanced", "standard"]),
        _ => None,
    }
}

/// X-8: the query that narrows a speech provider's models listing to its
/// speech models. OpenRouter's `/models` returns only text models unless it
/// is asked for `output_modalities=transcription`.
pub(crate) fn stt_models_query(provider: &str) -> Option<&'static str> {
    provider
        .trim()
        .eq_ignore_ascii_case("openrouter")
        .then_some("output_modalities=transcription")
}

/// The base a provider's models listing is fetched from.
///
/// OpenAI Realtime is configured with its WebSocket endpoint
/// (`wss://api.openai.com/v1/realtime`), which reqwest cannot send a GET to;
/// its models live on the REST base next to it. Every other provider lists
/// models under the base it is configured with.
pub(crate) fn models_base_for(provider: &str, base: &str) -> String {
    if !provider.trim().eq_ignore_ascii_case("openai-realtime") {
        return base.to_string();
    }
    let base = base.trim().trim_end_matches('/');
    let rest_base = if let Some(rest) = base.strip_prefix("wss://") {
        format!("https://{rest}")
    } else if let Some(rest) = base.strip_prefix("ws://") {
        format!("http://{rest}")
    } else {
        base.to_string()
    };
    match rest_base.strip_suffix("/realtime") {
        Some(parent) => parent.to_string(),
        None => rest_base,
    }
}
