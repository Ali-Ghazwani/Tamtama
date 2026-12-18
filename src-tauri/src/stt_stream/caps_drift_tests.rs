//! `src/shared/provider-caps.json` tells Settings which shared settings each speech
//! provider uses, so Settings can hide a row or add a note. This test checks
//! every entry against what the app really sends: a cap that claims a setting
//! is used must change the request, and one that says it is not must leave the
//! request unchanged.

use super::*;
use zeroize::Zeroizing;

const CAPS: &str = include_str!("../../../src/shared/provider-caps.json");

fn caps() -> serde_json::Map<String, serde_json::Value> {
    let parsed: serde_json::Value = serde_json::from_str(CAPS).expect("provider-caps.json parses");
    parsed["stt"].as_object().expect("an stt object").clone()
}

fn cfg(
    provider: &str,
    model: &str,
    profile: EndpointProfile,
    vocabulary: &[&str],
) -> SttStreamConfig {
    SttStreamConfig {
        provider: provider.into(),
        api_key: Zeroizing::new("k".into()),
        model: model.into(),
        endpoint_profile: profile,
        base_url: String::new(),
        language: "ar".into(),
        vocabulary: vocabulary.iter().map(|s| s.to_string()).collect(),
    }
}

/// Everything a streaming take sends before the audio: the connection URL
/// (where the provider takes its settings in the query) and the start
/// messages.
fn sent(backend: &dyn StreamingSttBackend, cfg: &SttStreamConfig) -> String {
    let url = match backend.id() {
        "deepgram" => deepgram::deepgram_ws_url(cfg),
        "elevenlabs" => elevenlabs::elevenlabs_ws_url(cfg),
        "assemblyai" => assemblyai::assemblyai_ws_url(cfg),
        "speechmatics" => speechmatics::speechmatics_ws_url(cfg),
        // Soniox and OpenAI Realtime build their URL from the base URL only.
        _ => String::new(),
    };
    // Speechmatics sends StartRecognition inside `connect`, not as a start
    // message.
    let in_connect = match backend.id() {
        "speechmatics" => speechmatics::start_recognition(cfg, "ar").to_string(),
        _ => String::new(),
    };
    let messages: Vec<String> = backend
        .start_messages(cfg)
        .into_iter()
        .map(|m| m.to_text().map(str::to_string).unwrap_or_default())
        .collect();
    format!("{url}\n{in_connect}\n{}", messages.join("\n"))
}

#[test]
fn the_streaming_switch_matches_the_streaming_registry() {
    for (id, cap) in caps() {
        // R-46: the Live streaming switch is gone; no entry may bring it back.
        assert!(cap.get("streamingToggle").is_none(), "{id}");
        if streaming_backend(&id).is_some() {
            assert_eq!(
                cap["twoPass"].as_bool(),
                Some(false),
                "{id}: two-pass is upload only"
            );
        }
    }
}

#[test]
fn the_endpoint_profile_cap_matches_the_request() {
    for (id, cap) in caps() {
        let Some(backend) = streaming_backend(&id) else {
            assert_eq!(
                cap["endpointProfile"].as_bool(),
                Some(false),
                "{id}: upload"
            );
            continue;
        };
        let model = cap["vocabularyModels"].as_str().unwrap_or("");
        let dictation = sent(backend, &cfg(&id, model, EndpointProfile::Dictation, &[]));
        let live = sent(backend, &cfg(&id, model, EndpointProfile::Live, &[]));
        assert_eq!(
            cap["endpointProfile"].as_bool(),
            Some(dictation != live),
            "{id}: the cap and the request disagree"
        );
    }
}

#[test]
fn the_upload_vocabulary_cap_matches_the_request() {
    for (id, cap) in caps() {
        if streaming_backend(&id).is_some() {
            continue;
        }
        let model = cap["vocabularyModels"].as_str().unwrap_or("m");
        let without = crate::ai::stt_form_fields(&id, model, None, &[]);
        let with = crate::ai::stt_form_fields(&id, model, None, &["Xyzzy".to_string()]);
        assert_eq!(cap["vocabulary"].is_string(), without != with, "{id}");
    }
}

#[test]
fn the_streaming_vocabulary_cap_matches_the_request() {
    for (id, cap) in caps() {
        let Some(backend) = streaming_backend(&id) else {
            continue;
        };
        let model = cap["vocabularyModels"].as_str().unwrap_or("");
        let changes = |model: &str| {
            let without = sent(backend, &cfg(&id, model, EndpointProfile::Dictation, &[]));
            let with = sent(
                backend,
                &cfg(&id, model, EndpointProfile::Dictation, &["Xyzzy"]),
            );
            without != with
        };
        assert_eq!(cap["vocabulary"].is_string(), changes(model), "{id}");
        if !model.is_empty() {
            assert!(
                !changes("other-model"),
                "{id}: only {model} takes the vocabulary"
            );
            // P-08: an empty model field means the default model, which
            // Settings treats as one that takes the vocabulary.
            assert!(changes(""), "{id}: the default model takes the vocabulary");
        }
    }
}
