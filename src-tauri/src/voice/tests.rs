#[test]
fn a_cancel_marks_earlier_takes_cancelled_and_later_ones_not_m9() {
    let started = cancel_epoch();
    assert!(!cancelled_since(started), "nothing cancelled yet");
    cancel_transcription();
    assert!(
        cancelled_since(started),
        "a take that began before the cancel is dropped"
    );
    let later = cancel_epoch();
    assert!(
        !cancelled_since(later),
        "a take that begins after the cancel is unaffected"
    );
    cancel_transcription();
    cancel_transcription();
    assert!(
        cancelled_since(later),
        "any number of cancels keeps it dropped"
    );
}

use super::*;
use crate::ai::Transcript;
use crate::config::defaults;

#[test]
fn a_streaming_only_provider_is_ready_with_no_streaming_switch_r46() {
    // A-037 refused a streaming-only provider whose Live streaming switch was
    // off. R-46 removed the switch, so there is nothing left to refuse.
    let mut cfg = defaults();
    cfg.ai.stt_provider = "soniox".into();
    cfg.ai.stt_api_key = zeroize::Zeroizing::new("k".to_string());
    cfg.ai.stt_model = "stt-rt-v5".into();
    assert!(status_of(&cfg).ready, "{:?}", status_of(&cfg).reason);

    let mut sync_cfg = defaults();
    sync_cfg.ai.stt_provider = "groq".into();
    sync_cfg.ai.stt_api_key = zeroize::Zeroizing::new("k".to_string());
    sync_cfg.ai.stt_model = "whisper-large-v3-turbo".into();
    assert!(status_of(&sync_cfg).ready);
}

#[test]
fn an_empty_model_refuses_before_the_mic_opens_a_038() {
    let mut cfg = defaults();
    // A fresh install names a model, so empty it here: the field was cleared.
    cfg.ai.stt_model.clear();
    cfg.ai.stt_provider = "groq".into();
    cfg.ai.stt_api_key = zeroize::Zeroizing::new("k".to_string());
    let status = status_of(&cfg);
    assert!(
        !status.ready,
        "no model means the take would fail mid-dictation"
    );
    assert!(status
        .reason
        .unwrap()
        .contains("No Speech-to-Text model selected"));

    cfg.ai.stt_model = "whisper-large-v3-turbo".into();
    assert!(status_of(&cfg).ready);
}

#[test]
fn audio_bytes_accepts_a_normal_recording() {
    use base64::{engine::general_purpose, Engine as _};
    let raw = vec![0u8; 1024];
    let args = TranscribeArgs {
        audio: general_purpose::STANDARD.encode(&raw),
        mime: "audio/wav".into(),
        segment: String::new(),
        mode: "raw".into(),
        style: None,
    };
    assert_eq!(args.audio_bytes().unwrap(), raw);
}

#[test]
fn audio_bytes_rejects_a_payload_past_the_cap() {
    use base64::{engine::general_purpose, Engine as _};
    let raw = vec![0u8; MAX_AUDIO_BYTES + 1];
    let args = TranscribeArgs {
        audio: general_purpose::STANDARD.encode(&raw),
        mime: "audio/wav".into(),
        segment: String::new(),
        mode: "raw".into(),
        style: None,
    };
    let err = args.audio_bytes().unwrap_err();
    assert!(err.contains("too large"), "got: {err}");
}

#[test]
fn audio_bytes_rejects_oversized_string_without_decoding() {
    let args = TranscribeArgs {
        audio: "!".repeat(60_000_000),
        mime: "audio/wav".into(),
        segment: String::new(),
        mode: "raw".into(),
        style: None,
    };
    let err = args.audio_bytes().unwrap_err();
    assert!(err.contains("too large"), "got: {err}");
    assert!(
        !err.contains("Invalid base64"),
        "must reject before decode: {err}"
    );
}

#[test]
fn voice_is_not_ready_without_a_key() {
    let status = status_of(&defaults());
    assert!(!status.ready);
    assert!(status.reason.unwrap().contains("key"));
}

#[test]
fn voice_is_ready_with_key() {
    let mut cfg = defaults();
    cfg.ai.stt_api_key = String::from("gsk_test").into();
    cfg.ai.stt_model = "whisper-large-v3-turbo".into();
    let status = status_of(&cfg);
    assert!(status.ready);
    assert!(status.reason.is_none());
}

#[test]
fn a_provider_that_cannot_detect_the_language_is_not_ready_on_auto() {
    for provider in ["deepgram", "speechmatics"] {
        let mut cfg = defaults();
        cfg.ai.stt_provider = provider.into();
        cfg.ai.stt_api_key = String::from("key").into();
        cfg.ai.stt_model = "m".into();
        cfg.ai.stt_base_url = "wss://example.test".into();
        cfg.voice.default_lang = "auto".into();
        let status = status_of(&cfg);
        assert!(!status.ready, "{provider}");
        assert!(
            status
                .reason
                .as_deref()
                .unwrap_or("")
                .contains("cannot detect"),
            "{provider}: {:?}",
            status.reason
        );
        cfg.voice.default_lang = "ar".into();
        assert!(status_of(&cfg).ready, "{provider} with Arabic");
    }
    let mut cfg = defaults();
    cfg.ai.stt_provider = "assemblyai".into();
    cfg.ai.stt_api_key = String::from("key").into();
    cfg.ai.stt_model = "universal-3-6-pro".into();
    cfg.ai.stt_base_url = "wss://streaming.assemblyai.com/v3/ws".into();
    cfg.voice.default_lang = "auto".into();
    assert!(status_of(&cfg).ready, "AssemblyAI detects the language");
}

#[test]
fn voice_status_carries_backend_provider_truth() {
    // F7-01: the widget routes streaming-vs-sync off these fields, never
    // off its own config store (a boot-time IPC miss used to empty it and
    // route a soniox take into the sync command).
    let mut cfg = defaults();
    cfg.ai.stt_api_key = String::from("k").into();
    assert_eq!(status_of(&cfg).stt_provider, "groq");
    assert!(!status_of(&cfg).stt_streaming);

    cfg.ai.stt_provider = "soniox".into();
    let status = status_of(&cfg);
    assert_eq!(status.stt_provider, "soniox");
    assert!(status.stt_streaming);
    // Case-insensitive, matching transcribe's defense-in-depth check.
    cfg.ai.stt_provider = "Soniox".into();
    assert!(status_of(&cfg).stt_streaming);

    // Serialized camelCase, because the JS side reads sttStreaming.
    let json = serde_json::to_value(status_of(&cfg)).expect("serializes");
    assert!(json.get("sttProvider").is_some());
    assert!(json.get("sttStreaming").is_some());
}

#[test]
fn cohere_is_ready_with_an_empty_base_url() {
    // Cohere has a real default host (transcription_url falls back to
    // api.cohere.com), so an empty base URL must not report "no endpoint"
    // while transcribe() would work.
    let mut cfg = defaults();
    cfg.ai.stt_provider = "cohere".into();
    cfg.ai.stt_base_url = String::new();
    cfg.ai.stt_api_key = String::from("k").into();
    cfg.ai.stt_model = "cohere-transcribe-arabic-07-2026".into();
    let status = status_of(&cfg);
    assert!(status.ready, "reason was: {:?}", status.reason);
    // Without a key the message is about the key, not the endpoint.
    cfg.ai.stt_api_key = String::new().into();
    let status = status_of(&cfg);
    assert!(!status.ready);
    assert!(status.reason.unwrap().contains("API key"));
}

#[test]
fn streaming_only_providers_skip_the_upload_route_probe() {
    // Deepgram, Soniox and OpenAI Realtime have no /audio/transcriptions
    // route; probing it reported a working provider as a 404 failure.
    assert_eq!(
        stt_capability_check("deepgram"),
        SttCapabilityCheck::DeepgramKey
    );
    assert_eq!(
        stt_capability_check(" Deepgram "),
        SttCapabilityCheck::DeepgramKey
    );
    assert_eq!(
        stt_capability_check("soniox"),
        SttCapabilityCheck::ModelsListingOnly
    );
    assert_eq!(
        stt_capability_check("openai-realtime"),
        SttCapabilityCheck::ModelsListingOnly
    );
    for keyed in ["elevenlabs", "assemblyai", "speechmatics"] {
        assert_eq!(stt_capability_check(keyed), SttCapabilityCheck::StreamKey);
    }
    for upload_provider in ["openai-compatible", "cohere", "groq", ""] {
        assert_eq!(
            stt_capability_check(upload_provider),
            SttCapabilityCheck::UploadRoute,
            "{upload_provider:?} transcribes over the upload route"
        );
    }
}

/// Answers one HTTP request per `(status, body)` entry, in order, and
/// returns the request line of each.
fn scripted_http_server(
    replies: Vec<(&'static str, &'static str)>,
) -> (String, std::thread::JoinHandle<Vec<String>>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        let mut request_lines = Vec::new();
        for (status, body) in replies {
            let Some(mut stream) = crate::ai::accept_within_5s(&listener) else {
                break;
            };
            let mut request = Vec::new();
            let mut buf = [0u8; 1024];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = stream.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                request.extend_from_slice(&buf[..n]);
            }
            let text = String::from_utf8_lossy(&request).into_owned();
            request_lines.push(text.lines().next().unwrap_or("").to_string());
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).unwrap();
        }
        request_lines
    });
    (base, handle)
}

fn stt_test_config(provider: &str, base: &str) -> Config {
    let mut cfg = defaults();
    cfg.ai.stt_provider = provider.into();
    cfg.ai.stt_base_url = base.into();
    cfg.ai.stt_api_key = zeroize::Zeroizing::new("k".to_string());
    cfg
}

const DEEPGRAM_MODELS: &str =
    r#"{"stt":[{"name":"general","canonical_name":"nova-3-general","architecture":"nova-3"}]}"#;

#[tokio::test]
async fn deepgram_connection_test_checks_the_key_not_the_upload_route() {
    let (base, server) = scripted_http_server(vec![("200 OK", DEEPGRAM_MODELS), ("200 OK", "{}")]);
    let client = crate::ai::AiClient::new().unwrap();
    let check = check_stt_endpoint(&client, &stt_test_config("deepgram", &base))
        .await
        .unwrap();
    assert_eq!(check.capability, Ok(()));
    assert_eq!(check.models, vec!["nova-3", "nova-3-general"]);
    assert_eq!(
        server.join().unwrap(),
        vec!["GET /v1/models HTTP/1.1", "GET /v1/auth/token HTTP/1.1"]
    );
}

#[tokio::test]
async fn deepgram_connection_test_fails_on_a_rejected_key_but_keeps_the_models() {
    let (base, server) = scripted_http_server(vec![
        ("200 OK", DEEPGRAM_MODELS),
        ("401 Unauthorized", "{}"),
    ]);
    let client = crate::ai::AiClient::new().unwrap();
    let check = check_stt_endpoint(&client, &stt_test_config("deepgram", &base))
        .await
        .unwrap();
    server.join().unwrap();
    let err = check.capability.unwrap_err();
    assert!(err.contains("rejected the API key"), "got: {err}");
    assert_eq!(check.models, vec!["nova-3", "nova-3-general"]);
}

/// ElevenLabs, AssemblyAI and Speechmatics have no models listing: the test
/// offers the documented models and checks the key with one request, with
/// the provider's own header.
#[tokio::test]
async fn keyed_streaming_providers_check_the_key_and_offer_their_models() {
    for (provider, status, request_line, header, ok) in [
        (
            "elevenlabs",
            "200 OK",
            "get /v1/models http/1.1",
            "xi-api-key: k",
            true,
        ),
        (
            "elevenlabs",
            "403 Forbidden",
            "get /v1/models http/1.1",
            "xi-api-key: k",
            true,
        ),
        (
            "elevenlabs",
            "401 Unauthorized",
            "get /v1/models http/1.1",
            "xi-api-key: k",
            false,
        ),
        (
            "assemblyai",
            "200 OK",
            "get /v2/transcript?limit=1 http/1.1",
            "authorization: k",
            true,
        ),
        (
            "assemblyai",
            "401 Unauthorized",
            "get /v2/transcript?limit=1 http/1.1",
            "authorization: k",
            false,
        ),
        (
            "speechmatics",
            "200 OK",
            "get /v2/jobs?limit=1 http/1.1",
            "authorization: bearer k",
            true,
        ),
        (
            "speechmatics",
            "403 Forbidden",
            "get /v2/jobs?limit=1 http/1.1",
            "authorization: bearer k",
            false,
        ),
        (
            "speechmatics",
            "503 Service Unavailable",
            "get /v2/jobs?limit=1 http/1.1",
            "authorization: bearer k",
            false,
        ),
    ] {
        let (base, server) = one_request_server(status);
        let ws_base = base.replacen("http://", "ws://", 1);
        let client = crate::ai::AiClient::new().unwrap();
        let check = check_stt_endpoint(&client, &stt_test_config(provider, &ws_base))
            .await
            .unwrap();
        let request = server.join().unwrap();
        assert!(
            request.starts_with(&format!("{request_line}\r\n")),
            "{provider}: {request}"
        );
        assert!(
            request.contains(&format!("\r\n{header}\r\n")),
            "{provider}: {request}"
        );
        assert_eq!(
            check.capability.is_ok(),
            ok,
            "{provider} {status}: {:?}",
            check.capability
        );
        assert!(
            !check.models.is_empty(),
            "{provider} offers its documented models"
        );
    }
}

/// Answers one request with `status` and returns the whole request, lowered.
fn one_request_server(status: &'static str) -> (String, std::thread::JoinHandle<String>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        let Some(mut stream) = crate::ai::accept_within_5s(&listener) else {
            return String::new();
        };
        let mut request = Vec::new();
        let mut buf = [0u8; 1024];
        while !request.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = stream.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            request.extend_from_slice(&buf[..n]);
        }
        let response =
            format!("HTTP/1.1 {status}\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}");
        stream.write_all(response.as_bytes()).unwrap();
        String::from_utf8_lossy(&request).to_ascii_lowercase()
    });
    (base, handle)
}

#[tokio::test]
async fn soniox_connection_test_stops_at_the_models_listing() {
    let (base, server) =
        scripted_http_server(vec![("200 OK", r#"{"models":[{"id":"stt-rt-v5"}]}"#)]);
    let client = crate::ai::AiClient::new().unwrap();
    let check = check_stt_endpoint(&client, &stt_test_config("soniox", &base))
        .await
        .unwrap();
    assert_eq!(check.capability, Ok(()));
    assert_eq!(check.models, vec!["stt-rt-v5"]);
    assert_eq!(server.join().unwrap(), vec!["GET /v1/models HTTP/1.1"]);
}

#[tokio::test]
async fn upload_provider_connection_test_still_probes_the_upload_route() {
    let (base, server) = scripted_http_server(vec![
        ("200 OK", r#"{"data":[{"id":"whisper-1"}]}"#),
        ("404 Not Found", "{}"),
    ]);
    let client = crate::ai::AiClient::new().unwrap();
    let check = check_stt_endpoint(&client, &stt_test_config("groq", &base))
        .await
        .unwrap();
    let err = check.capability.unwrap_err();
    assert!(
        err.contains("does not support audio transcription"),
        "got: {err}"
    );
    assert_eq!(
        server.join().unwrap(),
        vec![
            "GET /v1/models HTTP/1.1",
            "POST /v1/audio/transcriptions HTTP/1.1"
        ]
    );
}

#[tokio::test]
async fn a_failed_models_listing_fails_the_stt_connection_test() {
    let (base, server) = scripted_http_server(vec![("500 Internal Server Error", "{}")]);
    let client = crate::ai::AiClient::new().unwrap();
    let err = check_stt_endpoint(&client, &stt_test_config("deepgram", &base))
        .await
        .err()
        .unwrap();
    server.join().unwrap();
    assert!(err.contains("HTTP 500"), "{err}");
    assert!(err.contains("127.0.0.1"), "{err}");
}

/// G-12: the models listing names the provider's reason, and no credit is
/// said as such, like every other request.
#[tokio::test]
async fn a_models_listing_without_credit_says_so_g_12() {
    let (base, server) = scripted_http_server(vec![(
        "402 Payment Required",
        r#"{"error":{"message":"Insufficient credits"}}"#,
    )]);
    let client = crate::ai::AiClient::new().unwrap();
    let err = check_stt_endpoint(&client, &stt_test_config("openrouter", &base))
        .await
        .err()
        .unwrap();
    server.join().unwrap();
    assert!(err.contains(crate::ai::NO_CREDIT_NEEDLE), "{err}");
    assert!(err.contains("Insufficient credits"), "{err}");
}

/// X-7: "Test connection" fails when the upload probe answers "no credit"
/// (a plain 429 still passes: the key and route are fine).
#[tokio::test]
async fn the_connection_test_fails_on_no_credit_x_7() {
    let (base, server) = scripted_http_server(vec![
        ("200 OK", r#"{"data":[{"id":"whisper-large-v3-turbo"}]}"#),
        (
            "429 Too Many Requests",
            r#"{"error":{"code":"insufficient_quota","message":"quota"}}"#,
        ),
    ]);
    let client = crate::ai::AiClient::new().unwrap();
    let check = check_stt_endpoint(&client, &stt_test_config("groq", &base))
        .await
        .unwrap();
    server.join().unwrap();
    let err = check.capability.unwrap_err();
    assert!(err.contains(crate::ai::NO_CREDIT_NEEDLE), "{err}");
}

#[test]
fn a_rewrite_without_credit_gets_its_own_notice_x_7() {
    let err = crate::ai::error_message("Text processing", "api.groq.com", "", 402);
    assert_eq!(
        PipelineNotice::transform_failure(&err),
        PipelineNotice::TransformNoCredit
    );
}

#[test]
fn connection_probe_dedup_requires_matching_providers() {
    let mut cfg = Config::default();
    assert!(connection_slots_share_probe(&cfg));
    cfg.ai.text_provider = "openai".into();
    assert!(
        !connection_slots_share_probe(&cfg),
        "same URL+key with different providers must be probed separately"
    );
    cfg.ai.text_provider = cfg.ai.stt_provider.clone();
    cfg.ai.text_base_url = "https://other.example/v1".into();
    assert!(!connection_slots_share_probe(&cfg));
}

#[test]
fn transform_failures_never_log_provider_error_detail() {
    // The provider error string embeds a slice of the response body; a
    // provider that echoes its input would carry dictated text into the
    // rolling log. The stage is logged, never the detail.
    let voice = super::MODULE_SOURCE;
    let voice_prod = voice.split("#[cfg(test)]").next().unwrap_or(voice);
    assert!(
        !voice_prod.contains("delivering verbatim: {e}"),
        "sync pipeline must not interpolate the provider error into the log"
    );
    let stream = crate::stt_stream::MODULE_SOURCE;
    let stream_prod = stream.split("#[cfg(test)]").next().unwrap_or(stream);
    assert!(
        !stream_prod.contains("stream translation failed: {e}"),
        "streaming pipeline must not interpolate the provider error into the log"
    );
    assert!(
        !stream_prod.contains("stream transform failed: {e}"),
        "streaming pipeline must not interpolate the provider error into the log"
    );
}

#[test]
fn sync_translation_requires_a_detected_language() {
    // F16-11 added the empty-detected refusal to the STREAMING decision
    // only (stt_stream/mod.rs pins it). The sync decision passed
    // detected = "" straight through (Cohere's json format never reports
    // a language), should_translate("", "en"/"ar") is true, and every
    // as-is take paid a spurious same-language LLM pass — the rewrite,
    // not the transcript, got delivered. The sync arm must refuse an
    // empty detected language exactly like the streaming arm.
    let voice = super::MODULE_SOURCE;
    let prod = voice.split("#[cfg(test)]").next().unwrap_or(voice);
    let detected_at = prod
        .find("let detected = transcript.language")
        .expect("the detected-language binding");
    let call_at = prod
        .find("should_translate(detected, target)")
        .expect("the sync translation decision call site");
    assert!(detected_at < call_at, "binding precedes the decision");
    let between = &prod[detected_at..call_at];
    assert!(
        between.contains("is_empty()") || between.contains("is_none()"),
        "the sync translation decision must gate on a detected language being present"
    );
}

#[test]
fn connection_test_serializes_latency_fields() {
    let sample = ConnectionTest {
        ok: true,
        message: "ok".into(),
        stt_ok: true,
        text_ok: true,
        stt_model_known: None,
        text_model_known: None,
        stt_models: vec![],
        text_models: vec![],
        models: vec![],
        stt_latency: Some(42),
        text_latency: Some(100),
        stt_state: None,
        text_state: None,
        error_code: None,
    };
    let json = serde_json::to_value(&sample).expect("serialize");
    assert_eq!(json.get("sttLatency").and_then(|v| v.as_u64()), Some(42));
    assert_eq!(json.get("textLatency").and_then(|v| v.as_u64()), Some(100));
}

#[test]
fn connection_test_serializes_model_known_and_split_models() {
    let sample = ConnectionTest {
        ok: true,
        message: "ok".into(),
        stt_ok: true,
        text_ok: true,
        stt_model_known: Some(true),
        text_model_known: Some(false),
        stt_models: vec!["whisper-large-v3-turbo".into()],
        text_models: vec!["openai/gpt-oss-120b".into()],
        models: vec![
            "whisper-large-v3-turbo".into(),
            "openai/gpt-oss-120b".into(),
        ],
        stt_latency: None,
        text_latency: None,
        stt_state: None,
        text_state: None,
        error_code: None,
    };
    let json = serde_json::to_value(&sample).expect("serialize");
    assert_eq!(
        json.get("sttModelKnown").and_then(|v| v.as_bool()),
        Some(true)
    );
    assert_eq!(
        json.get("textModelKnown").and_then(|v| v.as_bool()),
        Some(false)
    );
    assert_eq!(
        json.get("sttModels")
            .and_then(|v| v.as_array())
            .map(|a| a.len()),
        Some(1)
    );
    assert_eq!(
        json.get("textModels")
            .and_then(|v| v.as_array())
            .map(|a| a.len()),
        Some(1)
    );
}

#[test]
fn cohere_and_openai_transcription_urls_are_derived() {
    let cohere_prov = crate::ai::Provider::Cohere;
    assert_eq!(
        cohere_prov.transcription_url("https://api.cohere.com"),
        "https://api.cohere.com/v2/audio/transcriptions"
    );
    let openai_prov = crate::ai::Provider::OpenAiCompatible;
    assert_eq!(
        openai_prov.transcription_url("https://api.groq.com/openai/v1"),
        "https://api.groq.com/openai/v1/audio/transcriptions"
    );
}

#[test]
fn transcribe_reaches_the_translation_branch() {
    // Test 8.5, mandatory: correct logic is worthless if nothing invokes
    // it. This guards the wiring inside transcribe -- that it consults the
    // language comparison and actually calls the translation path -- not
    // merely that the branch exists. Inverting the condition (!should_translate)
    // or deleting the translate call both fail this test.
    let src = super::MODULE_SOURCE;
    let start = src
        .find("pub async fn run_transcription_pipeline")
        .expect("run_transcription_pipeline fn present");
    let end = src
        .find("Ok(PipelineOutcome { result, notice })")
        .expect("pipeline terminator");
    let body = &src[start..end];

    assert!(
        body.contains("should_translate("),
        "transcribe must consult the language comparison (should_translate)"
    );
    assert!(
        !body.contains("!should_translate"),
        "transcribe must translate when languages DIFFER, never the inverse"
    );
    assert!(
        body.contains(".translate("),
        "transcribe must reach the text-model translation path"
    );
}

// Decision 2026-10-12: no confidence gate and no phrase list remain.
#[test]
fn the_pipeline_filters_no_words() {
    let src = super::MODULE_SOURCE;
    let prod = src.split("#[cfg(test)]").next().unwrap();
    for gone in [
        "fn is_low_confidence",
        "fn is_known_hallucination",
        "KNOWN_HALLUCINATIONS",
    ] {
        assert!(!prod.contains(gone), "{gone} must not come back");
    }
}

#[test]
fn transcribe_rejects_soniox_on_the_sync_path() {
    // The frontend already blocks the sync route for a streaming-only
    // provider; this is the defense in depth. Without it a direct
    // invoke('transcribe') with provider=soniox would POST to
    // /v1/audio/transcriptions, a route that does not exist (F5-07).
    let src = super::MODULE_SOURCE;
    let fn_src = src
        .split("pub async fn transcribe(")
        .nth(1)
        .expect("transcribe exists")
        .split("fn emit_transcription_completed")
        .next()
        .expect("bounded by the helper");
    assert!(
        fn_src.contains("streaming_backend"),
        "sync transcribe must hard-reject streaming providers"
    );
}

#[test]
fn the_single_emit_site_appends_the_recent_before_emitting_hsa_009() {
    // HSA-009: persistence lives in Rust at the ONE emit site, so a forged
    // `transcription-completed` event from any webview can no longer reach
    // config.json through the control panel's old saveConfig({recents})
    // listener. The append must run BEFORE the emit: the panel refetches
    // on the event, and a refetch racing a later append would miss the take.
    let src = super::MODULE_SOURCE;
    let prod = src.split("#[cfg(test)]").next().unwrap_or("");
    let body = prod
        .split("fn emit_transcription_completed")
        .nth(1)
        .expect("emit_transcription_completed exists")
        .split("\n}")
        .next()
        .unwrap_or("");
    let append_at = body.find("save_recent(").expect("the emit site saves");
    let emit_at = body.find("app.emit(").expect("the emit site emits");
    assert!(
        append_at < emit_at,
        "the recent must be persisted before the event fires"
    );
}

#[test]
fn recent_item_from_prefers_processed_text_and_mints_a_unique_id_hsa_009() {
    let result = VoiceResult {
        transcript: "  raw words  ".into(),
        processed: Some("  polished words  ".into()),
        language: Some("en".into()),
        mode: "rewrite".into(),
    };
    let item = recent_item_from(&result);
    assert_eq!(
        item.text, "polished words",
        "processed form wins when present"
    );
    assert_eq!(
        item.transcript, "raw words",
        "the verbatim transcript is kept trimmed"
    );
    assert_eq!(item.mode, "rewrite");
    assert!(
        time::OffsetDateTime::parse(
            item.timestamp.as_str(),
            &time::format_description::well_known::Rfc3339
        )
        .is_ok(),
        "the stored timestamp is RFC 3339 so JS can format it per locale: {}",
        item.timestamp
    );
    assert!(!item.id.is_empty(), "entries need an id for the DOM key");
    let second = recent_item_from(&VoiceResult {
        transcript: "next".into(),
        processed: None,
        language: None,
        mode: String::new(),
    });
    assert_ne!(item.id, second.id);
    assert_eq!(
        second.text, "next",
        "no processed form falls back to the transcript"
    );
    assert_eq!(second.mode, "raw", "an empty mode lands on the default");
}

#[test]
fn pick_better_pass_prefers_higher_logprob_exceeding_margin() {
    // Pass 2 significantly higher than Pass 1 (e.g. -0.2 vs -0.8 with 0.15 margin) -> Pass 2
    assert_eq!(
        pick_better_pass(Some(-0.8), Some(-0.2), 0.15),
        ChosenPass::Pass2
    );
    // Pass 1 higher than Pass 2 -> Pass 1
    assert_eq!(
        pick_better_pass(Some(-0.2), Some(-1.5), 0.15),
        ChosenPass::Pass1
    );
    // Pass 2 higher but within margin -> prefers Pass 1
    assert_eq!(
        pick_better_pass(Some(-0.30), Some(-0.25), 0.15),
        ChosenPass::Pass1
    );
    // Missing logprobs -> defaults to Pass 1
    assert_eq!(pick_better_pass(None, Some(-0.2), 0.15), ChosenPass::Pass1);
    assert_eq!(pick_better_pass(Some(-0.2), None, 0.15), ChosenPass::Pass1);
}

#[test]
fn transcribe_runs_two_pass_disambiguation_for_auto_only() {
    let src = super::MODULE_SOURCE;
    let start = src
        .find("pub async fn run_transcription_pipeline")
        .expect("run_transcription_pipeline fn present");
    let end = src
        .find("Ok(PipelineOutcome { result, notice })")
        .expect("pipeline terminator");
    let body = &src[start..end];

    assert!(
        body.contains("args.segment.eq_ignore_ascii_case(\"auto\")")
            || body.contains("args.segment == \"auto\""),
        "transcribe must check for auto segment"
    );
    assert!(
        body.contains("pick_better_pass("),
        "transcribe must call pick_better_pass to evaluate two-pass results"
    );
}

// ------------------------------------------------------------------
// Executable pipeline tests (H1): the gating chain above is verified by
// running it against a mock client, not just by grepping the source.
// ------------------------------------------------------------------

use std::sync::Mutex;

struct MockClient {
    stt: Mutex<Vec<Result<Transcript, String>>>,
    translate: Mutex<Vec<Result<String, String>>>,
    process_calls: Mutex<Vec<crate::ai::Mode>>,
    stt_calls: Mutex<Vec<Option<String>>>,
    /// FA-04: how many process calls fail before they succeed.
    process_failures: Mutex<usize>,
    /// How many STT calls went through `transcribe_once` (no retry).
    once_calls: Mutex<usize>,
}

impl MockClient {
    fn with_stt(passes: Vec<Result<Transcript, String>>) -> Self {
        Self {
            stt: Mutex::new(passes),
            translate: Mutex::new(vec![Ok("translated".into())]),
            process_calls: Mutex::new(vec![]),
            stt_calls: Mutex::new(vec![]),
            process_failures: Mutex::new(0),
            once_calls: Mutex::new(0),
        }
    }
    fn transcript(text: &str, lang: &str, logprob: f64, no_speech: f64) -> Transcript {
        Transcript {
            text: text.into(),
            language: Some(lang.into()),
            avg_logprob: Some(logprob),
            no_speech_prob: Some(no_speech),
        }
    }
}

impl crate::ai::SttTextClient for MockClient {
    async fn transcribe(
        &self,
        _cfg: &Config,
        _audio: Vec<u8>,
        _mime: &str,
        language: Option<&str>,
    ) -> Result<Transcript, String> {
        self.stt_calls
            .lock()
            .unwrap()
            .push(language.map(str::to_string));
        self.stt.lock().unwrap().remove(0)
    }
    async fn transcribe_once(
        &self,
        cfg: &Config,
        audio: Vec<u8>,
        mime: &str,
        language: Option<&str>,
    ) -> Result<Transcript, String> {
        *self.once_calls.lock().unwrap() += 1;
        self.transcribe(cfg, audio, mime, language).await
    }
    async fn translate(&self, _cfg: &Config, _text: &str, _target: &str) -> Result<String, String> {
        self.translate.lock().unwrap().remove(0)
    }
    async fn process(
        &self,
        _cfg: &Config,
        text: &str,
        mode: crate::ai::Mode,
    ) -> Result<String, String> {
        self.process_calls.lock().unwrap().push(mode);
        let mut fails = self.process_failures.lock().unwrap();
        if *fails > 0 {
            *fails -= 1;
            return Err("text model outage".into());
        }
        Ok(format!("processed:{text}"))
    }
}

fn auto_args() -> TranscribeArgs {
    TranscribeArgs {
        audio: String::new(),
        mime: "audio/wav".into(),
        segment: "auto".into(),
        mode: "raw".into(),
        style: None,
    }
}

/// Single-pass form: a fixed output language so `transcribe` runs exactly
/// once (auto triggers a second, forced pass the rejection tests don't need).
fn fixed_args() -> TranscribeArgs {
    TranscribeArgs {
        audio: String::new(),
        mime: "audio/wav".into(),
        segment: "en".into(),
        mode: "raw".into(),
        style: None,
    }
}

fn cfg_with_text_key() -> Config {
    let mut cfg = defaults();
    cfg.ai.stt_api_key = String::from("k").into();
    cfg.ai.text_api_key = String::from("k").into();
    cfg
}

// Decision 2026-10-12: what the provider heard is delivered, whatever its
// confidence metrics say and whatever the phrase.
#[tokio::test]
async fn a_low_confidence_transcript_is_delivered_as_heard() {
    let client = MockClient::with_stt(vec![Ok(MockClient::transcript("hello", "en", -2.0, 0.9))]);
    let out = run_transcription_pipeline(&client, &defaults(), &fixed_args(), vec![0; 16])
        .await
        .unwrap();
    assert_eq!(out.result.transcript, "hello");
}

#[tokio::test]
async fn a_take_that_is_only_thank_you_is_delivered() {
    for said in ["Thank you.", "Thanks for watching!", "شكرا على المشاهدة"] {
        let client = MockClient::with_stt(vec![Ok(MockClient::transcript(said, "en", -0.2, 0.1))]);
        let out = run_transcription_pipeline(&client, &defaults(), &fixed_args(), vec![0; 16])
            .await
            .unwrap();
        assert_eq!(out.result.transcript, said);
    }
}

#[tokio::test]
async fn only_an_empty_transcript_is_refused() {
    let client = MockClient::with_stt(vec![Ok(MockClient::transcript("  ", "en", -0.2, 0.1))]);
    let err = run_transcription_pipeline(&client, &defaults(), &fixed_args(), vec![0; 16])
        .await
        .unwrap_err();
    assert!(err.contains("clearly"), "got: {err}");
}

#[tokio::test]
async fn auto_runs_two_passes_and_picks_the_higher_logprob() {
    let client = MockClient::with_stt(vec![
        Ok(MockClient::transcript("مرحبا", "ar", -0.5, 0.1)),
        Ok(MockClient::transcript("hello", "en", -0.2, 0.1)),
    ]);
    let out = run_transcription_pipeline(&client, &cfg_with_text_key(), &auto_args(), vec![0; 16])
        .await
        .unwrap();
    assert_eq!(out.result.transcript, "hello");
    assert_eq!(
        client.stt_calls.lock().unwrap().as_slice(),
        &[None, Some("en".into())]
    );
    // Pass 2 is optional (its failure keeps pass 1), so it never retries.
    assert_eq!(*client.once_calls.lock().unwrap(), 1);
}

/// An explicit selection is a promise about the spoken language. When
/// detection disagrees with it (the accent misdetection: English speech
/// detected as Arabic), the pipeline must distrust that detection and run
/// a forced pass in the selected language instead of silently translating
/// the misdetected transcript. Pass 2 wins by logprob, so the English
/// transcript is delivered and no translation runs.
#[tokio::test]
async fn explicit_selection_repasses_when_detected_language_disagrees() {
    let mut args = auto_args();
    args.segment = "en".into();
    let client = MockClient::with_stt(vec![
        Ok(MockClient::transcript("مرحبا", "arabic", -0.9, 0.1)),
        Ok(MockClient::transcript(
            "call Omar and close the ticket",
            "english",
            -0.2,
            0.1,
        )),
    ]);
    let out = run_transcription_pipeline(&client, &cfg_with_text_key(), &args, vec![0; 16])
        .await
        .unwrap();
    assert_eq!(out.result.transcript, "call Omar and close the ticket");
    assert_eq!(
        out.result.processed, None,
        "a winning forced pass is the truth: nothing to translate"
    );
    assert_eq!(
        client.stt_calls.lock().unwrap().as_slice(),
        &[None, Some("en".into())],
        "pass 1 must be unconstrained, pass 2 forced to the selected language"
    );
    assert_eq!(
        *client.once_calls.lock().unwrap(),
        1,
        "pass 2 never retries"
    );
}

/// The explicit-path re-pass doubles the STT cost. With `two_pass_auto`
/// off the user has already said they trust a single pass; the mismatch
/// must not silently spend a second provider call.
#[tokio::test]
async fn explicit_selection_skips_the_repass_when_two_pass_is_disabled() {
    let mut args = auto_args();
    args.segment = "en".into();
    let mut cfg = cfg_with_text_key();
    cfg.voice.two_pass_auto = false;
    let client = MockClient::with_stt(vec![Ok(MockClient::transcript(
        "مرحبا",
        "arabic",
        -0.2,
        0.1,
    ))]);
    let out = run_transcription_pipeline(&client, &cfg, &args, vec![0; 16])
        .await
        .unwrap();
    assert_eq!(out.result.transcript, "مرحبا");
    assert_eq!(client.stt_calls.lock().unwrap().as_slice(), &[None]);
}

#[tokio::test]
async fn explicit_selection_repasses_when_a_third_language_is_detected_m20() {
    let mut args = auto_args();
    args.segment = "en".into();
    let client = MockClient::with_stt(vec![
        Ok(MockClient::transcript(
            "kol Omar and klos",
            "turkish",
            -0.9,
            0.1,
        )),
        Ok(MockClient::transcript(
            "call Omar and close the ticket",
            "english",
            -0.2,
            0.1,
        )),
    ]);
    let out = run_transcription_pipeline(&client, &cfg_with_text_key(), &args, vec![0; 16])
        .await
        .unwrap();
    assert_eq!(out.result.transcript, "call Omar and close the ticket");
    assert_eq!(
        client.stt_calls.lock().unwrap().as_slice(),
        &[None, Some("en".into())]
    );
}

#[tokio::test]
async fn explicit_selection_stays_single_pass_when_no_language_is_reported_m20() {
    let mut args = auto_args();
    args.segment = "en".into();
    let client = MockClient::with_stt(vec![Ok(MockClient::transcript("hello", "", -0.2, 0.1))]);
    let out = run_transcription_pipeline(&client, &cfg_with_text_key(), &args, vec![0; 16])
        .await
        .unwrap();
    assert_eq!(out.result.transcript, "hello");
    assert_eq!(client.stt_calls.lock().unwrap().as_slice(), &[None]);
}

#[tokio::test]
async fn a_failed_forced_pass_on_mismatch_falls_back_to_pass1() {
    let mut args = auto_args();
    args.segment = "en".into();
    let client = MockClient::with_stt(vec![
        Ok(MockClient::transcript("مرحبا", "arabic", -0.2, 0.1)),
        Err("network down".into()),
    ]);
    let out = run_transcription_pipeline(&client, &cfg_with_text_key(), &args, vec![0; 16])
        .await
        .unwrap();
    assert_eq!(out.result.transcript, "مرحبا");
    assert_eq!(
        out.result.processed.as_deref(),
        Some("translated"),
        "the mismatch is genuine, so the translation path still runs"
    );
}

#[tokio::test]
async fn auto_stays_single_pass_when_detected_language_has_no_opposite() {
    let client = MockClient::with_stt(vec![Ok(MockClient::transcript("bonjour", "fr", -0.2, 0.1))]);
    let out = run_transcription_pipeline(&client, &cfg_with_text_key(), &auto_args(), vec![0; 16])
        .await
        .unwrap();
    assert_eq!(out.result.transcript, "bonjour");
    assert_eq!(client.stt_calls.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_failed_second_pass_falls_back_to_the_first() {
    let client = MockClient::with_stt(vec![
        Ok(MockClient::transcript("مرحبا", "ar", -0.5, 0.1)),
        Err("network down".into()),
    ]);
    let out = run_transcription_pipeline(&client, &defaults(), &auto_args(), vec![0; 16])
        .await
        .unwrap();
    assert_eq!(out.result.transcript, "مرحبا");
}

#[tokio::test]
async fn as_is_translates_when_detected_differs_from_target() {
    let mut args = auto_args();
    args.segment = "ar".into();
    let client = MockClient::with_stt(vec![
        Ok(MockClient::transcript("hello", "en", -0.2, 0.1)),
        // Pass 2 (forced ar) loses: the mismatch is genuine, so pass 1 and
        // the translation path below must still run.
        Ok(MockClient::transcript("مرحبا", "arabic", -1.4, 0.1)),
    ]);
    let out = run_transcription_pipeline(&client, &cfg_with_text_key(), &args, vec![0; 16])
        .await
        .unwrap();
    assert_eq!(out.result.processed.as_deref(), Some("translated"));
    assert_eq!(out.result.transcript, "hello");
}

#[tokio::test]
async fn translation_without_a_text_key_degrades_with_a_notice() {
    let mut args = auto_args();
    args.segment = "ar".into();
    let client = MockClient::with_stt(vec![
        Ok(MockClient::transcript("hello", "en", -0.2, 0.1)),
        // Pass 2 (forced ar) loses: the mismatch is genuine, so the take
        // degrades exactly as it did on the single-pass path.
        Ok(MockClient::transcript("مرحبا", "arabic", -1.4, 0.1)),
    ]);
    let out = run_transcription_pipeline(&client, &defaults(), &args, vec![0; 16])
        .await
        .unwrap();
    assert_eq!(out.notice, Some(PipelineNotice::TranslationNeedsKey));
    assert_eq!(out.result.transcript, "hello");
}

#[tokio::test]
async fn a_translate_outage_degrades_to_verbatim_delivery_f16_04() {
    let mut args = auto_args();
    args.segment = "ar".into();
    let client = MockClient::with_stt(vec![
        Ok(MockClient::transcript("hello", "en", -0.2, 0.1)),
        Ok(MockClient::transcript("مرحبا", "arabic", -1.4, 0.1)),
    ]);
    // The text model is down for the translate call...
    client.translate.lock().unwrap()[0] = Err("text model outage".into());
    // ...the fully transcribed take must still come back, verbatim, with
    // the same notice the streaming path's F16-12 degrade emits.
    let out = run_transcription_pipeline(&client, &cfg_with_text_key(), &args, vec![0; 16])
        .await
        .unwrap();
    assert_eq!(out.result.transcript, "hello");
    assert_eq!(out.result.processed, None);
    assert_eq!(out.notice, Some(PipelineNotice::TransformFailed));
}

#[tokio::test]
async fn a_process_outage_degrades_to_verbatim_delivery_f16_04() {
    let mut args = auto_args();
    args.segment = "en".into();
    args.mode = "rewrite".into();
    let client = MockClient::with_stt(vec![Ok(MockClient::transcript(
        "uh so like hello",
        "en",
        -0.2,
        0.1,
    ))]);
    *client.process_failures.lock().unwrap() = 1;
    let out = run_transcription_pipeline(&client, &cfg_with_text_key(), &args, vec![0; 16])
        .await
        .unwrap();
    assert_eq!(out.result.transcript, "uh so like hello");
    assert_eq!(out.result.processed, None);
    assert_eq!(out.notice, Some(PipelineNotice::TransformFailed));
}

#[tokio::test]
async fn a_mode_that_calls_the_text_model_returns_its_processed_result() {
    let mut args = auto_args();
    args.segment = "en".into();
    args.mode = "rewrite".into();
    let client = MockClient::with_stt(vec![Ok(MockClient::transcript(
        "uh so like hello",
        "en",
        -0.2,
        0.1,
    ))]);
    let out = run_transcription_pipeline(&client, &cfg_with_text_key(), &args, vec![0; 16])
        .await
        .unwrap();
    assert_eq!(
        out.result.processed.as_deref(),
        Some("processed:uh so like hello")
    );
}

#[tokio::test]
async fn auto_with_two_pass_disabled_runs_a_single_pass() {
    // With two_pass_auto the pipeline runs a second, forced-language STT pass
    // (doubling cost). Turning it off must leave detection to the one shot.
    let args = auto_args();
    let mut cfg = cfg_with_text_key();
    cfg.voice.two_pass_auto = false;
    let client = MockClient::with_stt(vec![
        Ok(MockClient::transcript("مرحبا", "ar", -0.5, 0.1)),
        Ok(MockClient::transcript("hello", "en", -0.2, 0.1)), // must NOT be consumed
    ]);
    let out = run_transcription_pipeline(&client, &cfg, &args, vec![0; 16])
        .await
        .unwrap();
    assert_eq!(out.result.transcript, "مرحبا");
    assert_eq!(out.result.mode, "raw");
    assert_eq!(client.stt_calls.lock().unwrap().as_slice(), &[None]);
}

// M1: an empty transcript with missing metrics must be an error.
#[tokio::test]
async fn an_empty_transcript_with_missing_metrics_is_an_error() {
    let client = MockClient::with_stt(vec![Ok(Transcript {
        text: String::new(),
        language: None,
        avg_logprob: None,
        no_speech_prob: None,
    })]);
    let err = run_transcription_pipeline(&client, &defaults(), &auto_args(), vec![0; 16])
        .await
        .unwrap_err();
    assert!(err.contains("clearly"), "got: {err}");
}

// F-36: a cancel used to leave translate/process/transcribe running (and the
// provider billing) for up to the 120 s client timeout.
#[test]
fn a_cancel_drops_work_still_waiting_on_a_provider() {
    let epoch = cancel_epoch();
    let canceller = std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_millis(50));
        cancel_transcription();
    });
    let started = std::time::Instant::now();
    let out =
        tauri::async_runtime::block_on(unless_cancelled(epoch, std::future::pending::<u32>()));
    canceller.join().unwrap();
    assert_eq!(out, None);
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}

#[test]
fn work_that_is_already_done_is_kept() {
    let epoch = cancel_epoch();
    let out = tauri::async_runtime::block_on(unless_cancelled(epoch, async { 7 }));
    assert_eq!(out, Some(7));
}

#[test]
fn a_cancel_before_the_wait_starts_is_not_missed() {
    let epoch = cancel_epoch();
    cancel_transcription();
    let out =
        tauri::async_runtime::block_on(unless_cancelled(epoch, std::future::pending::<u32>()));
    assert_eq!(out, None);
}

#[test]
fn both_provider_paths_are_raced_against_the_cancel() {
    let voice = super::MODULE_SOURCE;
    assert!(voice.contains(
        "run_transcription_pipeline(&core.ai, &cfg, &args, audio_bytes),\n    )\n    .await"
    ));
    let stream = crate::stt_stream::MODULE_SOURCE;
    assert!(stream.contains("voice::unless_cancelled(\n                cancel_epoch_at_start,\n                client.translate("));
    assert!(stream.contains(
        "voice::unless_cancelled(
            cancel_epoch_at_start,
            client.process_with("
    ));
}

/// X-4: a reply cut at the token limit gets its own notice, so the user
/// learns why the take came back as spoken.
#[tokio::test]
async fn a_cut_off_reply_raises_the_cut_off_notice_x_4() {
    let mut args = auto_args();
    args.segment = "ar".into();
    let client = MockClient::with_stt(vec![
        Ok(MockClient::transcript("hello", "en", -0.2, 0.1)),
        Ok(MockClient::transcript("مرحبا", "arabic", -1.4, 0.1)),
    ]);
    client.translate.lock().unwrap()[0] =
        Err("Translation reply was cut off at the token limit.".into());
    let out = run_transcription_pipeline(&client, &cfg_with_text_key(), &args, vec![0; 16])
        .await
        .unwrap();
    assert_eq!(out.result.transcript, "hello");
    assert_eq!(out.notice, Some(PipelineNotice::TransformCutOff));
}

#[test]
fn every_pipeline_notice_has_its_own_keys() {
    let all = [
        PipelineNotice::TranslationNeedsKey,
        PipelineNotice::TransformFailed,
        PipelineNotice::TransformCutOff,
        PipelineNotice::TransformNoCredit,
    ];
    let keys: std::collections::HashSet<_> = all.iter().map(|n| n.i18n_keys()).collect();
    assert_eq!(keys.len(), all.len());
    assert_eq!(
        PipelineNotice::transform_failure("text model outage"),
        PipelineNotice::TransformFailed
    );
}

/// X-2: a pass 1 with no confidence (Mistral, OpenAI gpt-*-transcribe, any
/// provider without segments) can never lose to pass 2 (pick_better_pass
/// keeps pass 1), so pass 2 was paid for and thrown away on every take.
#[tokio::test]
async fn no_second_pass_when_pass_one_has_no_confidence_x_2() {
    let no_logprob = |text: &str, lang: &str| Transcript {
        text: text.into(),
        language: Some(lang.into()),
        avg_logprob: None,
        no_speech_prob: None,
    };
    // Auto: the detected language would trigger the opposite-language pass.
    let client = MockClient::with_stt(vec![Ok(no_logprob("hello", "en"))]);
    let out = run_transcription_pipeline(&client, &defaults(), &auto_args(), vec![0; 16])
        .await
        .unwrap();
    assert_eq!(client.stt_calls.lock().unwrap().len(), 1, "auto");
    assert_eq!(out.result.transcript, "hello");
    assert_eq!(out.result.language.as_deref(), Some("en"));

    // Explicit: a detected language that disagrees would trigger the forced pass.
    let mut args = auto_args();
    args.segment = "ar".into();
    let client = MockClient::with_stt(vec![Ok(no_logprob("hello", "en"))]);
    run_transcription_pipeline(&client, &defaults(), &args, vec![0; 16])
        .await
        .unwrap();
    assert_eq!(client.stt_calls.lock().unwrap().len(), 1, "explicit");
}

/// F5: Cohere detects no language, so pass 1 names the take's language;
/// Arabic when the take has none.
#[tokio::test]
async fn cohere_pass_one_names_the_take_language_f5() {
    let mut cfg = defaults();
    cfg.ai.stt_provider = "cohere".into();
    for (segment, sent) in [("en", "en"), ("ar", "ar"), ("auto", "ar")] {
        let mut args = auto_args();
        args.segment = segment.into();
        let client = MockClient::with_stt(vec![Ok(Transcript {
            text: "hi".into(),
            language: None,
            avg_logprob: None,
            no_speech_prob: None,
        })]);
        run_transcription_pipeline(&client, &cfg, &args, vec![0; 16])
            .await
            .unwrap();
        assert_eq!(
            *client.stt_calls.lock().unwrap(),
            vec![Some(sent.to_string())],
            "{segment}"
        );
    }
    // Other providers still detect the language themselves.
    let client = MockClient::with_stt(vec![Ok(MockClient::transcript("hi", "en", -0.1, 0.1))]);
    run_transcription_pipeline(&client, &defaults(), &fixed_args(), vec![0; 16])
        .await
        .unwrap();
    assert_eq!(client.stt_calls.lock().unwrap()[0], None);
}

/// X-8: OpenRouter's `/models` lists only text models unless asked for the
/// transcription ones, so "Test connection" called its Whisper model unknown.
#[tokio::test]
async fn openrouter_lists_its_transcription_models_x_8() {
    let (base, server) = scripted_http_server(vec![
        ("200 OK", r#"{"data":[{"id":"openai/whisper-large-v3"}]}"#),
        ("400 Bad Request", "{}"),
    ]);
    let client = crate::ai::AiClient::new().unwrap();
    let check = check_stt_endpoint(&client, &stt_test_config("openrouter", &base))
        .await
        .unwrap();
    let lines = server.join().unwrap();
    assert_eq!(
        lines[0],
        "GET /v1/models?output_modalities=transcription HTTP/1.1"
    );
    assert_eq!(check.models, vec!["openai/whisper-large-v3"]);
    assert!(check.models_listed);
}

/// X-8: Cohere has no listing of its transcription models; the test checks
/// the upload route alone and does not judge the model name.
#[tokio::test]
async fn cohere_is_checked_by_the_upload_probe_alone_x_8() {
    let (base, server) = scripted_http_server(vec![("400 Bad Request", "{}")]);
    let client = crate::ai::AiClient::new().unwrap();
    let check = check_stt_endpoint(&client, &stt_test_config("cohere", &base))
        .await
        .unwrap();
    let lines = server.join().unwrap();
    assert_eq!(lines, vec!["POST /v1/v2/audio/transcriptions HTTP/1.1"]);
    assert_eq!(check.capability, Ok(()));
    assert!(check.models.is_empty());
    assert!(!check.models_listed);
}

/// X-8: a filtered or absent STT listing cannot stand in for the text slot.
#[test]
fn only_a_general_stt_listing_is_shared_with_the_text_slot_x_8() {
    for provider in ["openrouter", "cohere"] {
        let mut cfg = Config::default();
        cfg.ai.stt_provider = provider.into();
        cfg.ai.text_provider = provider.into();
        cfg.ai.text_base_url = cfg.ai.stt_base_url.clone();
        cfg.ai.text_api_key = cfg.ai.stt_api_key.clone();
        assert!(!connection_slots_share_probe(&cfg), "{provider}");
    }
}

// R-14: the combined test is green only when every configured service
// passed; one failure used to leave it green with the error dropped.
#[test]
fn the_combined_test_is_ok_only_when_every_configured_service_passed_r14() {
    use crate::ai::{CheckError, CheckKind};
    let ok: Option<Result<(), CheckError>> = Some(Ok(()));
    let rejected = Some(Err(CheckError::new(CheckKind::Rejected, "x")));
    let busy = Some(Err(CheckError::new(CheckKind::Unverified, "x")));
    let gone = Some(Err(CheckError::new(CheckKind::Failed, "x")));

    assert_eq!(connection_verdict(&ok, &ok), (true, None));
    assert_eq!(connection_verdict(&ok, &None), (true, None));
    assert_eq!(
        connection_verdict(&ok, &rejected),
        (false, Some("key_rejected"))
    );
    assert_eq!(
        connection_verdict(&busy, &ok),
        (false, Some("not_verified"))
    );
    // The worst outcome names the code.
    assert_eq!(connection_verdict(&busy, &gone), (false, Some("failed")));
    assert_eq!(
        connection_verdict(&gone, &rejected),
        (false, Some("key_rejected"))
    );
}

#[test]
fn each_service_reports_its_own_state_r14() {
    use crate::ai::{CheckError, CheckKind};
    assert_eq!(service_state(&None), None);
    assert_eq!(service_state(&Some(Ok(()))), Some("ok"));
    for (kind, state) in [
        (CheckKind::Rejected, "rejected"),
        (CheckKind::NoCredit, "no_credit"),
        (CheckKind::Unverified, "unverified"),
        (CheckKind::Failed, "failed"),
    ] {
        assert_eq!(
            service_state(&Some(Err(CheckError::new(kind, "x")))),
            Some(state)
        );
    }
}

#[test]
fn the_connection_fingerprint_follows_every_connection_setting_3_2() {
    let base = Config::default();
    let same = Config::default();
    assert_eq!(connection_fingerprint(&base), connection_fingerprint(&same));

    let mut key = Config::default();
    key.ai.stt_api_key = zeroize::Zeroizing::new("gsk_new".into());
    let mut model = Config::default();
    model.ai.text_model = "other-model".into();
    let mut url = Config::default();
    url.ai.text_base_url = "https://example.test/v1".into();
    for changed in [&key, &model, &url] {
        assert_ne!(
            connection_fingerprint(&base),
            connection_fingerprint(changed)
        );
    }

    let mut unrelated = Config::default();
    unrelated.general.theme = "light".into();
    assert_eq!(
        connection_fingerprint(&base),
        connection_fingerprint(&unrelated),
        "a theme change must not trigger a new network check"
    );
}

#[test]
fn a_cached_check_is_reused_only_for_the_same_settings_3_2() {
    let mut passed = ConnectionTest::failure("Connected successfully — 3 models available.");
    passed.ok = true;
    passed.error_code = None;
    let cache = Some((7, passed));
    assert!(cached_connection_check(&cache, 7).is_some_and(|r| r.ok));
    assert!(cached_connection_check(&cache, 8).is_none());
    assert!(cached_connection_check(&None, 7).is_none());
}

#[test]
fn an_unverified_check_is_not_kept_3_2() {
    let mut unverified =
        ConnectionTest::failure("STT: HTTP 429 (the provider could not check the key)");
    unverified.error_code = Some("not_verified".into());
    assert!(!connection_check_worth_keeping(&unverified));

    let mut rejected = ConnectionTest::failure("STT: HTTP 401 (the API key was rejected)");
    rejected.error_code = Some("key_rejected".into());
    assert!(connection_check_worth_keeping(&rejected));

    let mut passed = ConnectionTest::failure("ok");
    passed.ok = true;
    passed.error_code = None;
    assert!(connection_check_worth_keeping(&passed));
}

fn cfg_with_terms(terms: &[&str]) -> Config {
    let mut cfg = cfg_with_text_key();
    cfg.voice.stt_vocabulary = terms.iter().map(|t| t.to_string()).collect();
    cfg
}

#[tokio::test]
async fn a_take_that_is_only_the_vocabulary_is_held_with_its_text_feature_b() {
    let cfg = cfg_with_terms(&["Supabase", "Next.js", "Tauri", "React"]);
    let client = MockClient::with_stt(vec![Ok(MockClient::transcript(
        "Supabase, Next.js, Tauri, React.",
        "en",
        -0.2,
        0.1,
    ))]);
    let mut args = fixed_args();
    args.mode = "rewrite".into();
    let out = run_transcription_pipeline(&client, &cfg, &args, vec![0; 16])
        .await
        .unwrap();
    assert_eq!(out.notice, Some(PipelineNotice::VocabularyEcho));
    assert_eq!(out.result.transcript, "Supabase, Next.js, Tauri, React.");
    assert!(
        client.process_calls.lock().unwrap().is_empty(),
        "a held take never reaches the text model"
    );
}

#[tokio::test]
async fn a_take_ending_with_the_vocabulary_is_delivered_with_a_notice_feature_b() {
    let cfg = cfg_with_terms(&["Supabase", "Next.js", "Tauri"]);
    let client = MockClient::with_stt(vec![Ok(MockClient::transcript(
        "please deploy the app today. Supabase, Next.js",
        "en",
        -0.2,
        0.1,
    ))]);
    let out = run_transcription_pipeline(&client, &cfg, &fixed_args(), vec![0; 16])
        .await
        .unwrap();
    assert_eq!(out.notice, Some(PipelineNotice::VocabularyTail));
    assert_eq!(
        out.result.transcript,
        "please deploy the app today. Supabase, Next.js"
    );
}

#[tokio::test]
async fn terms_said_in_a_sentence_are_not_an_echo_feature_b() {
    let cfg = cfg_with_terms(&["Supabase", "Next.js", "Tauri"]);
    let said = "I moved Supabase and Next.js into the Tauri app";
    let client = MockClient::with_stt(vec![Ok(MockClient::transcript(said, "en", -0.2, 0.1))]);
    let out = run_transcription_pipeline(&client, &cfg, &fixed_args(), vec![0; 16])
        .await
        .unwrap();
    assert_eq!(out.notice, None);
    assert_eq!(out.result.transcript, said);
}

#[test]
fn both_paths_save_a_held_take_and_then_fail_it_feature_b() {
    let sync = super::MODULE_SOURCE;
    let held = sync
        .find("if outcome.notice == Some(PipelineNotice::VocabularyEcho)")
        .unwrap();
    assert!(sync[..held]
        .rfind("emit_transcription_completed(&app, &outcome.result)")
        .is_some());
    assert!(sync[held..].contains("return Err(VOCABULARY_ECHO_HELD.into())"));
    let stream = crate::stt_stream::MODULE_SOURCE;
    let at = stream
        .find("if echo == crate::replace::Echo::Full")
        .unwrap();
    // M22: the text step decides (a cancel first), the route announces.
    let block = &stream[at..at + 300];
    assert!(block.find("cancelled_since") < block.find("return StreamPost::EchoHeld(text)"));
    let arm = stream.find("StreamPost::EchoHeld(text) => {").unwrap();
    let block = &stream[arm..arm + 600];
    assert!(block.contains("voice::emit_transcription_completed(app, &held)"));
    assert!(block.contains("return Err(voice::VOCABULARY_ECHO_HELD.into())"));
}

#[tokio::test]
async fn a_command_instruction_is_used_as_said() {
    let mut cfg = cfg_with_text_key();
    cfg.voice.replacements = vec![crate::replace::Replacement {
        from: "shorter".into(),
        to: "longer".into(),
        enabled: true,
    }];
    // Arabic output selected, English heard: the forced Arabic pass loses.
    let client = MockClient::with_stt(vec![
        Ok(MockClient::transcript("make it shorter", "en", -0.2, 0.1)),
        Ok(MockClient::transcript("ميك إت", "ar", -1.5, 0.1)),
    ]);
    let mut args = fixed_args();
    args.segment = "ar".into();
    args.mode = crate::command::COMMAND_MODE.into();
    let out = run_transcription_pipeline(&client, &cfg, &args, vec![0; 16])
        .await
        .unwrap();
    assert_eq!(out.result.transcript, "make it shorter", "no rules");
    assert_eq!(out.result.processed, None, "no translation, no text model");
    assert_eq!(out.notice, None);
    assert!(client.process_calls.lock().unwrap().is_empty());
}

#[test]
fn a_command_recent_keeps_the_instruction_and_the_original() {
    let item = command_recent(" make it shorter ", "the old text", " short ");
    assert_eq!(item.mode, crate::command::COMMAND_MODE);
    assert_eq!(item.text, "short");
    assert_eq!(item.instruction, "make it shorter");
    assert_eq!(item.original, "the old text");
}

/// M1: nothing dictated into a password box, or with saving off, reaches disk.
#[test]
fn a_take_is_not_saved_for_a_password_box_or_with_saving_off() {
    let path = std::env::temp_dir().join(format!(
        "tamtama-test-save-recent-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    let settings = crate::config::Settings::new(path.clone());
    let take = |text: &str| {
        recent_item_from(&VoiceResult {
            transcript: text.into(),
            processed: None,
            language: None,
            mode: "raw".into(),
        })
    };

    save_recent(&settings, take("hunter2"), true).unwrap();
    assert!(settings.get().recents.is_empty(), "password box");

    save_recent(&settings, take("kept"), false).unwrap();
    assert_eq!(settings.get().recents.len(), 1);

    settings
        .save(serde_json::json!({ "general": { "saveRecents": false } }))
        .unwrap();
    save_recent(&settings, take("not kept"), false).unwrap();
    assert_eq!(settings.get().recents.len(), 1, "saving is off");
    let on_disk = std::fs::read_to_string(&path).unwrap();
    assert!(!on_disk.contains("hunter2") && !on_disk.contains("not kept"));
    let _ = std::fs::remove_file(&path);
}
