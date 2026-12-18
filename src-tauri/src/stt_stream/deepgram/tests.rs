use super::*;
use zeroize::Zeroizing;

#[test]
fn finish_sequence_finalizes_and_closes_the_stream_f16_09() {
    let frames = DeepgramBackend.finish_sequence();
    let texts: Vec<&str> = frames
        .iter()
        .map(|m| m.to_text().expect("text frame"))
        .collect();
    assert!(
        texts.iter().any(|t| t.contains("Finalize")),
        "Finalize must flush the buffered audio"
    );
    assert!(
        texts.iter().any(|t| t.contains("CloseStream")),
        "FA-09: CloseStream must end the audio stream so the tail finals arrive"
    );
}

fn vocab_cfg(model: &str, vocabulary: &[&str]) -> SttStreamConfig {
    SttStreamConfig {
        provider: "deepgram".to_string(),
        api_key: Zeroizing::new("k".to_string()),
        model: model.to_string(),
        endpoint_profile: EndpointProfile::Dictation,
        base_url: "https://api.deepgram.com/v1".to_string(),
        language: "ar".to_string(),
        vocabulary: vocabulary.iter().map(|t| t.to_string()).collect(),
    }
}

#[test]
fn vocabulary_reaches_deepgram_as_keyterms_in_list_order() {
    let url = deepgram_ws_url(&vocab_cfg("nova-3", &["commit", "pull request", "CI/CD"]));
    assert!(
        url.ends_with("&language=ar&keyterm=commit&keyterm=pull+request&keyterm=CI%2FCD"),
        "got: {url}"
    );
    // An empty model means nova-3, so it gets the keyterms too.
    let default_model = deepgram_ws_url(&vocab_cfg("", &["commit"]));
    assert!(
        default_model.ends_with("&keyterm=commit"),
        "got: {default_model}"
    );
}

#[test]
fn an_empty_vocabulary_sends_no_keyterm() {
    let url = deepgram_ws_url(&vocab_cfg("nova-3", &[]));
    assert!(!url.contains("keyterm"), "got: {url}");
}

#[test]
fn keyterms_are_a_nova_3_feature_only() {
    let vocabulary = vec!["commit".to_string()];
    assert_eq!(deepgram_keyterms("nova-3", &vocabulary), vec!["commit"]);
    assert_eq!(
        deepgram_keyterms(" Nova-3-Medical ", &vocabulary),
        vec!["commit"]
    );
    assert!(deepgram_keyterms("nova-2", &vocabulary).is_empty());
    assert!(deepgram_keyterms("enhanced", &vocabulary).is_empty());
    let url = deepgram_ws_url(&vocab_cfg("nova-2", &["commit"]));
    assert!(!url.contains("keyterm"), "got: {url}");
}

#[test]
fn only_the_first_fifty_terms_are_sent() {
    let vocabulary: Vec<String> = (0..60).map(|i| format!("t{i}")).collect();
    let sent = deepgram_keyterms("nova-3", &vocabulary);
    assert_eq!(sent.len(), 50);
    assert_eq!(sent.first(), Some(&"t0"));
    assert_eq!(sent.last(), Some(&"t49"));
}

#[test]
fn keyterms_stop_before_the_byte_budget_is_passed() {
    // Each 99-byte term costs 100; the budget of 450 admits four.
    let vocabulary: Vec<String> = (0..10).map(|_| "x".repeat(99)).collect();
    assert_eq!(deepgram_keyterms("nova-3", &vocabulary).len(), 4);
    // Exactly on the budget still fits: 4 x 100 + (49 + 1) = 450.
    let mut exact: Vec<String> = (0..4).map(|_| "x".repeat(99)).collect();
    exact.push("y".repeat(49));
    exact.push("z".to_string());
    let sent = deepgram_keyterms("nova-3", &exact);
    assert_eq!(sent.len(), 5);
    assert_eq!(sent[4], "y".repeat(49));
    // Bytes, not characters: 150 Arabic letters are 300 bytes.
    let arabic: Vec<String> = (0..3).map(|_| "\u{0628}".repeat(150)).collect();
    assert_eq!(deepgram_keyterms("nova-3", &arabic).len(), 1);
}

#[test]
fn the_shipped_default_list_sends_no_keyterm() {
    // Decision 2026-10-10: the vocabulary starts empty.
    let vocabulary = crate::config::Config::default().voice.stt_vocabulary;
    assert!(deepgram_keyterms("nova-3", &vocabulary).is_empty());
}

#[test]
fn deepgram_ws_url_formats_correctly() {
    let cfg = SttStreamConfig {
        provider: "deepgram".to_string(),
        api_key: Zeroizing::new("k".to_string()),
        model: "nova-3".to_string(),
        endpoint_profile: EndpointProfile::Dictation,
        base_url: "https://api.deepgram.com/v1".to_string(),
        language: "auto".to_string(),
        vocabulary: Vec::new(),
    };
    let url = deepgram_ws_url(&cfg);
    assert!(url.starts_with("wss://api.deepgram.com/v1/listen?"));
    assert!(url.contains("model=nova-3"));
    assert!(url.contains("endpointing=500"));
    assert!(url.contains("interim_results=true"));
    assert!(url.contains("smart_format=true"));
    assert!(!url.contains("utterance_end_ms"));

    let live_cfg = SttStreamConfig {
        provider: "deepgram".to_string(),
        api_key: Zeroizing::new("k".to_string()),
        model: "".to_string(),
        endpoint_profile: EndpointProfile::Live,
        base_url: "".to_string(),
        language: String::new(),
        vocabulary: Vec::new(),
    };
    let live_url = deepgram_ws_url(&live_cfg);
    assert!(live_url.contains("model=nova-3"));
    assert!(live_url.contains("endpointing=300"));
    assert!(!live_url.contains("utterance_end_ms"));
}

#[tokio::test]
async fn auto_language_is_refused_before_any_connection_v1() {
    let mut cfg = SttStreamConfig {
        provider: "deepgram".to_string(),
        api_key: Zeroizing::new("k".to_string()),
        model: "nova-3".to_string(),
        endpoint_profile: EndpointProfile::Dictation,
        // Unroutable on purpose: a refusal must not even try to connect.
        base_url: "ws://127.0.0.1:1".to_string(),
        language: "auto".to_string(),
        vocabulary: Vec::new(),
    };
    for lang in ["auto", "AUTO", "", "  "] {
        cfg.language = lang.to_string();
        let Err(err) = DeepgramBackend.connect(&cfg).await else {
            panic!("language {lang:?} must be refused");
        };
        assert_eq!(err, DEEPGRAM_NEEDS_LANGUAGE, "language {lang:?}");
    }
    cfg.language = "ar".to_string();
    let Err(err) = DeepgramBackend.connect(&cfg).await else {
        panic!("nothing listens on that port");
    };
    assert_ne!(
        err, DEEPGRAM_NEEDS_LANGUAGE,
        "an explicit language reaches the socket"
    );
}

#[test]
fn explicit_language_rides_the_url_and_auto_stays_off_f19() {
    // Deepgram streaming cannot detect language (pre-recorded only) and
    // nova-3 `multi` does not cover Arabic — an explicit choice must
    // reach the socket verbatim, auto must never translate to `multi`.
    let mut cfg = SttStreamConfig {
        provider: "deepgram".to_string(),
        api_key: Zeroizing::new("k".to_string()),
        model: "nova-3".to_string(),
        endpoint_profile: EndpointProfile::Dictation,
        base_url: String::new(),
        language: "ar".to_string(),
        vocabulary: Vec::new(),
    };
    let url = deepgram_ws_url(&cfg);
    assert!(url.contains("&language=ar"), "got: {url}");

    cfg.language = "auto".to_string();
    let auto_url = deepgram_ws_url(&cfg);
    assert!(!auto_url.contains("language="), "got: {auto_url}");

    cfg.language = String::new();
    assert!(!deepgram_ws_url(&cfg).contains("language="));

    cfg.language = "AUTO".to_string();
    assert!(
        !deepgram_ws_url(&cfg).contains("language="),
        "case-insensitive auto"
    );
}

#[test]
fn parse_interim_results_frame() {
    let raw = r#"{
            "type": "Results",
            "channel_index": [0, 1],
            "duration": 1.0,
            "start": 0.0,
            "is_final": false,
            "speech_final": false,
            "channel": {
                "alternatives": [
                    {
                        "transcript": "hello wor",
                        "confidence": 0.8,
                        "words": []
                    }
                ]
            }
        }"#;
    let events = parse_deepgram_frame(raw).expect("parsed interim frame");
    assert_eq!(events.len(), 1);
    match &events[0] {
        TranscriptEvent::Partial { text } => {
            assert_eq!(text, "hello wor");
        }
        _ => panic!("expected Partial event"),
    }
}

#[test]
fn parse_final_and_speech_final_frames() {
    let final_raw = r#"{
            "type": "Results",
            "channel_index": [0, 1],
            "duration": 1.5,
            "start": 0.0,
            "is_final": true,
            "speech_final": false,
            "channel": {
                "alternatives": [
                    {
                        "transcript": "hello world",
                        "confidence": 0.99,
                        "languages": ["en"],
                        "words": []
                    }
                ]
            }
        }"#;
    let events = parse_deepgram_frame(final_raw).expect("parsed final frame");
    assert_eq!(events.len(), 2);
    match &events[0] {
        TranscriptEvent::Final { text, language } => {
            assert_eq!(text, "hello world ");
            assert_eq!(language.as_deref(), Some("en"));
        }
        _ => panic!("expected Final event"),
    }
    match &events[1] {
        TranscriptEvent::Partial { text } => {
            assert_eq!(text, "");
        }
        _ => panic!("expected Partial empty"),
    }

    let speech_final_raw = r#"{
            "type": "Results",
            "channel_index": [0, 1],
            "duration": 2.0,
            "start": 0.0,
            "is_final": true,
            "speech_final": true,
            "channel": {
                "alternatives": [
                    {
                        "transcript": " how are you?",
                        "confidence": 0.95,
                        "languages": ["en"],
                        "words": []
                    }
                ]
            }
        }"#;
    let events = parse_deepgram_frame(speech_final_raw).expect("parsed speech_final frame");
    assert_eq!(events.len(), 3);
    assert!(matches!(&events[0], TranscriptEvent::Final { text, .. } if text == "how are you? "));
    assert!(matches!(&events[1], TranscriptEvent::SegmentEnd));
    assert!(matches!(&events[2], TranscriptEvent::Partial { text } if text.is_empty()));
}

fn results_frame(transcript: &str, is_final: bool) -> String {
    serde_json::json!({
        "type": "Results",
        "is_final": is_final,
        "speech_final": false,
        "channel": { "alternatives": [{ "transcript": transcript }] }
    })
    .to_string()
}

/// Feeds frames through the parser into the assembler the way the stream
/// loop does.
fn assemble(frames: &[(&str, bool)]) -> crate::stt_stream::TranscriptAssembler {
    let mut assembler = crate::stt_stream::TranscriptAssembler::new();
    for (transcript, is_final) in frames {
        for event in parse_deepgram_frame(&results_frame(transcript, *is_final)).unwrap() {
            match event {
                TranscriptEvent::Final { text, language } => assembler.push_final(&text, language),
                TranscriptEvent::Partial { text } => assembler.set_hypothesis(&text),
                _ => {}
            }
        }
    }
    assembler
}

#[test]
fn finalized_segments_are_separated_by_a_space() {
    // Report 2026-10-10: the words at every pause ran together.
    let english = assemble(&[("hello world", true), ("how are you", true)]);
    assert_eq!(english.assemble_finish_text(), "hello world how are you");

    let arabic = assemble(&[("مرحبا بك", true), ("كيف الحال", true)]);
    assert_eq!(arabic.assemble_finish_text(), "مرحبا بك كيف الحال");
}

#[test]
fn the_live_view_separates_the_finals_from_the_current_hypothesis() {
    let assembler = assemble(&[("hello world", true), ("how are", false)]);
    assert_eq!(assembler.current_partial_view(), "hello world how are");
    assert_eq!(assembler.assemble_finish_text(), "hello world how are");
}

#[test]
fn a_blank_final_segment_adds_nothing() {
    for blank in ["", "   "] {
        let events = parse_deepgram_frame(&results_frame(blank, true)).unwrap();
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, TranscriptEvent::Final { .. })),
            "{blank:?} must not emit a Final, got {events:?}"
        );
    }
    let assembler = assemble(&[("hello", true), ("  ", true), ("world", true)]);
    assert_eq!(assembler.assemble_finish_text(), "hello world");
}

#[test]
fn an_interim_result_is_passed_through_unchanged() {
    let events = parse_deepgram_frame(&results_frame("how are", false)).unwrap();
    assert_eq!(
        events,
        vec![TranscriptEvent::Partial {
            text: "how are".into()
        }]
    );
}

#[test]
fn parse_utterance_end_completed_and_error_frames() {
    let utt_raw = r#"{"type": "UtteranceEnd"}"#;
    let events = parse_deepgram_frame(utt_raw).expect("parsed UtteranceEnd");
    assert_eq!(events.len(), 1);
    assert!(matches!(events[0], TranscriptEvent::SegmentEnd));

    let comp_raw = r#"{"type": "Completed"}"#;
    let events = parse_deepgram_frame(comp_raw).expect("parsed Completed");
    assert_eq!(events.len(), 1);
    assert!(matches!(events[0], TranscriptEvent::Finished));

    let err_raw =
        r#"{"type": "Error", "message": "Invalid credentials", "description": "Auth error"}"#;
    let events = parse_deepgram_frame(err_raw).expect("parsed Error");
    assert_eq!(events.len(), 1);
    match &events[0] {
        TranscriptEvent::ProtocolError(e) => {
            assert!(e.contains("Invalid credentials"));
        }
        _ => panic!("expected ProtocolError"),
    }
}

#[test]
fn connect_error_strings_are_capped_hsa_006() {
    // HSA-006's hostile sweep found the streaming siblings of the sync-path
    // cap: both connect-path errors here embed tungstenite's Display (which
    // prints the full URL) or the configured URL itself, and
    // stt_stream_start hands them to the renderer uncapped — a ~1 MiB
    // configured base URL made a ~1 MiB toast string. Both sites must wrap
    // in the same 200-byte cap ai.rs applies, and the count pins that
    // neither site can silently lose the wrap.
    let src = include_str!("../deepgram.rs");
    let prod = src.split("#[cfg(test)]").next().unwrap_or("");
    assert_eq!(
        prod.matches("truncate_on_char_boundary(").count(),
        2,
        "both connect error sites must carry the 200-byte cap"
    );
    assert!(
        prod.contains("Invalid Deepgram URL: {e}"),
        "the URL parse-failure message must keep its site identity"
    );
    // R-38: the parse error already names the URL; printing it again
    // doubled the message (and its vocabulary query) inside the cap.
    assert!(!prod.contains("({url_str})"));
    assert!(
        prod.contains("Deepgram WebSocket connection error: {}"),
        "the connect-failure message must keep its site identity"
    );
}

/// The user's audio stays out of Deepgram's Model Improvement Program.
#[test]
fn every_url_opts_out_of_model_improvement() {
    for (model, language) in [("nova-3", "ar"), ("nova-2", "auto"), ("", "en")] {
        let url = deepgram_ws_url(&SttStreamConfig {
            provider: "deepgram".into(),
            api_key: zeroize::Zeroizing::new("k".into()),
            model: model.into(),
            endpoint_profile: EndpointProfile::Dictation,
            base_url: String::new(),
            language: language.into(),
            vocabulary: vec!["term".into()],
        });
        let query: Vec<(String, String)> = url::Url::parse(&url)
            .unwrap()
            .query_pairs()
            .into_owned()
            .collect();
        assert!(
            query.contains(&("mip_opt_out".into(), "true".into())),
            "{url}"
        );
    }
}

/// A local server that refuses the WebSocket upgrade with `response`.
async fn refusing_server(response: &'static str) -> std::net::SocketAddr {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = vec![0u8; 8192];
        let mut head = Vec::new();
        while !head.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = sock.read(&mut buf).await.unwrap();
            if n == 0 {
                return;
            }
            head.extend_from_slice(&buf[..n]);
        }
        sock.write_all(response.as_bytes()).await.unwrap();
        sock.flush().await.unwrap();
    });
    addr
}

fn refused_cfg(addr: std::net::SocketAddr) -> SttStreamConfig {
    SttStreamConfig {
        provider: "deepgram".to_string(),
        api_key: Zeroizing::new("SECRET-KEY".to_string()),
        model: "nova-3".to_string(),
        endpoint_profile: EndpointProfile::Dictation,
        base_url: format!("ws://{addr}"),
        language: "ar".to_string(),
        vocabulary: Vec::new(),
    }
}

/// DG-2: Deepgram puts the reason for a refused handshake in `dg-error`;
/// the user sees it instead of a bare HTTP status.
#[tokio::test]
async fn a_refused_handshake_names_the_dg_error_reason_dg_2() {
    let addr = refusing_server(
        "HTTP/1.1 400 Bad Request\r\ndg-error: Keyterm limit exceeded\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
    )
    .await;
    let Err(err) = DeepgramBackend.connect(&refused_cfg(addr)).await else {
        panic!("the upgrade is refused");
    };
    assert!(err.contains("HTTP 400"), "{err}");
    assert!(err.contains("Keyterm limit exceeded"), "{err}");
    assert!(!err.contains("SECRET-KEY"), "{err}");
    assert!(err.len() <= 203, "{err}");
}

/// Without `dg-error`, the start of the response body is the reason.
#[tokio::test]
async fn a_refused_handshake_falls_back_to_the_body_dg_2() {
    let addr = refusing_server(
        "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: 33\r\nConnection: close\r\n\r\n{\"err_msg\":\"Invalid credentials\"}",
    )
    .await;
    let Err(err) = DeepgramBackend.connect(&refused_cfg(addr)).await else {
        panic!("the upgrade is refused");
    };
    assert!(err.contains("HTTP 401"), "{err}");
    assert!(err.contains("Invalid credentials"), "{err}");
}

/// DG-3: UtteranceEnd and SpeechStarted carry `channel` as an array of
/// numbers, not the Results object; the frame failed to parse.
#[test]
fn utterance_end_and_speech_started_frames_parse_dg_3() {
    let events =
        parse_deepgram_frame(r#"{"type":"UtteranceEnd","channel":[0,1],"last_word_end":2.5}"#)
            .expect("UtteranceEnd parses");
    assert!(
        matches!(events.as_slice(), [TranscriptEvent::SegmentEnd]),
        "{events:?}"
    );
    let events = parse_deepgram_frame(r#"{"type":"SpeechStarted","channel":[0],"timestamp":1.2}"#)
        .expect("SpeechStarted parses");
    assert!(events.is_empty(), "{events:?}");
}

#[test]
fn a_query_or_fragment_in_the_base_cannot_break_the_request_l12() {
    let mut cfg = vocab_cfg("nova-3", &[]);
    cfg.base_url = "https://dg.example/v1?team=x#frag".to_string();
    let url = deepgram_ws_url(&cfg);
    assert!(
        url.starts_with("wss://dg.example/v1/listen?encoding=linear16"),
        "{url}"
    );
    assert_eq!(url.matches('?').count(), 1, "{url}");
    assert!(!url.contains('#') && !url.contains("team=x"), "{url}");
}
