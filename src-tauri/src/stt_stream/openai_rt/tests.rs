use super::*;
use zeroize::Zeroizing;

#[test]
fn backend_metadata_and_spec() {
    let backend = OpenAiRealtimeBackend::new();
    assert_eq!(backend.id(), "openai-realtime");
    let spec = backend.audio_spec();
    assert_eq!(spec.rate, 24000);
    assert_eq!(spec.channels, 1);
}

#[test]
fn start_messages_generates_session_update_json() {
    let backend = OpenAiRealtimeBackend::new();
    let cfg = SttStreamConfig {
        provider: "openai-realtime".into(),
        api_key: Zeroizing::new("sk-test-key".to_string()),
        model: "gpt-live-transcribe".into(),
        endpoint_profile: crate::stt_stream::EndpointProfile::Dictation,
        base_url: DEFAULT_OPENAI_RT_URL.into(),
        language: "auto".into(),
        vocabulary: Vec::new(),
    };
    let msgs = backend.start_messages(&cfg);
    assert_eq!(msgs.len(), 1);
    if let Message::Text(txt) = &msgs[0] {
        let v: serde_json::Value = serde_json::from_str(txt).unwrap();
        assert_eq!(v["type"], "session.update");
        assert_eq!(v["session"]["type"], "transcription");
        assert_eq!(
            v["session"]["audio"]["input"]["transcription"]["model"],
            "gpt-live-transcribe"
        );
        assert!(
            v["session"]["audio"]["input"]["transcription"]
                .get("language")
                .is_none(),
            "auto must leave input_language unset so the model auto-detects"
        );
        assert!(v["session"]["audio"]["input"]["turn_detection"].is_null());
    } else {
        panic!("Expected Message::Text");
    }
}

#[test]
fn explicit_language_rides_the_session_as_the_plural_languages_array() {
    let backend = OpenAiRealtimeBackend::new();
    let cfg = SttStreamConfig {
        provider: "openai-realtime".into(),
        api_key: Zeroizing::new("k".to_string()),
        model: "gpt-live-transcribe".into(),
        endpoint_profile: crate::stt_stream::EndpointProfile::Dictation,
        base_url: String::new(),
        language: "ar".into(),
        vocabulary: Vec::new(),
    };
    let msgs = backend.start_messages(&cfg);
    let started = msgs[0].to_text().unwrap();
    let v: serde_json::Value = serde_json::from_str(started).unwrap();
    assert_eq!(
            v["session"]["audio"]["input"]["transcription"]["languages"],
            serde_json::json!(["ar"]),
            "an explicit spoken language must reach the nested session as the plural languages array (gpt-live-transcribe contract)"
        );
    assert!(
        v["session"]["audio"]["input"]["transcription"]
            .get("language")
            .is_none(),
        "the singular field must not be sent alongside languages"
    );
}

#[test]
fn no_legacy_flat_recovery_is_offered() {
    // The current API reference documents no flat
    // transcription_session.update event, so a recovery built on it can
    // only produce a second error. No recovery message may be offered.
    let backend = OpenAiRealtimeBackend::new();
    assert!(backend
        .recovery_message("Unknown event type 'session.update'")
        .is_none());
    assert!(backend.recovery_message("unrecognized field").is_none());
    assert!(backend.recovery_message("invalid parameter").is_none());
}

#[test]
fn connect_wraps_in_10s_timeout() {
    // Source-pin test: the connect future is wrapped in tokio::time::timeout
    // at the 10s boundary. This is a compile-time check via the source code
    // string — the exact wrapping pattern must survive any future refactor.
    let src = include_str!("../openai_rt.rs");
    // Production code only: this test's own text contains the pattern too.
    let prod = src.split("#[cfg(test)]\nmod tests").next().unwrap_or(src);
    assert!(
        prod.contains("tokio::time::timeout(Duration::from_secs(10),"),
        "connect must be wrapped in a 10s timeout"
    );
}

#[test]
fn wrap_audio_generates_append_with_base64() {
    let backend = OpenAiRealtimeBackend::new();
    let pcm = vec![0x01, 0x02, 0x03, 0x04];
    let msg = backend.wrap_audio(pcm.clone());
    if let Message::Text(txt) = msg {
        let v: serde_json::Value = serde_json::from_str(&txt).unwrap();
        assert_eq!(v["type"], "input_audio_buffer.append");
        let b64 = v["audio"].as_str().unwrap();
        assert_eq!(STANDARD.encode(&pcm), b64);
    } else {
        panic!("Expected Message::Text");
    }
}

#[test]
fn finish_sequence_and_keepalive() {
    let backend = OpenAiRealtimeBackend::new();
    let finish = backend.finish_sequence();
    assert_eq!(finish.len(), 1);
    if let Message::Text(txt) = &finish[0] {
        let v: serde_json::Value = serde_json::from_str(txt).unwrap();
        assert_eq!(v["type"], "input_audio_buffer.commit");
    } else {
        panic!("Expected Message::Text");
    }

    let keepalive = backend.keepalive();
    assert!(matches!(keepalive, Some(Message::Ping(_))));
}

#[test]
fn a_replayed_completed_frame_emits_nothing_fs_103() {
    // FS-103: a redelivered completed frame (server or proxy replay)
    // must not double the transcript -- the assembler APPENDS Finals, so
    // the second delivery of the same (item, text) is fully redundant.
    let mut state = OpenAiRtSessionState::default();
    let completed = r#"{"type":"conversation.item.input_audio_transcription.completed","item_id":"item_1","transcript":"Hello world."}"#;
    let first = parse_openai_realtime_frame_with_state(completed, &mut state).unwrap();
    assert!(matches!(first[0], TranscriptEvent::Final { .. }));
    let second = parse_openai_realtime_frame_with_state(completed, &mut state).unwrap();
    assert!(
        second.is_empty(),
        "a replayed completed frame must emit nothing, got {second:?}"
    );

    let other_item = r#"{"type":"conversation.item.input_audio_transcription.completed","item_id":"item_2","transcript":"Hello world."}"#;
    let third = parse_openai_realtime_frame_with_state(other_item, &mut state).unwrap();
    assert!(
        matches!(third[0], TranscriptEvent::Final { .. }),
        "a DIFFERENT item with the same text is not a replay and must still emit"
    );
}

#[test]
fn two_session_states_never_see_each_others_text_fs_104() {
    // FS-104: the parent kept the delta accumulator in a process-global
    // Mutex on the backend static, so two takes (or one take after a
    // poisoned lock) shared or lost text. Routed through the backend's
    // own session-state seam -- the exact path run_stream_loop uses --
    // so a regression to a shared or global state fails HERE.
    let backend = &OPENAI_REALTIME_BACKEND;
    let mut take_a = backend.create_session_state();
    let mut take_b = backend.create_session_state();
    assert!(
        take_a.is_some() && take_b.is_some(),
        "openai-rt must provide per-session state"
    );
    let d = |delta: &str| {
        format!(
            r#"{{"type":"conversation.item.input_audio_transcription.delta","item_id":"item_1","delta":"{delta}"}}"#
        )
    };
    let parse = |text: String, slot: &mut Option<Box<dyn Any + Send>>| {
        backend.parse_inbound_with_state(&text, slot).unwrap()
    };

    assert_eq!(
        parse(d("Alpha"), &mut take_a),
        vec![TranscriptEvent::Partial {
            text: "Alpha".into()
        }]
    );
    assert_eq!(
        parse(d("Beta"), &mut take_b),
        vec![TranscriptEvent::Partial {
            text: "Beta".into()
        }]
    );
    assert_eq!(
        parse(d(" one"), &mut take_a),
        vec![TranscriptEvent::Partial {
            text: "Alpha one".into()
        }],
        "take A's accumulator must not have seen take B's text"
    );
    assert_eq!(
        parse(d(" two"), &mut take_b),
        vec![TranscriptEvent::Partial {
            text: "Beta two".into()
        }],
        "take B's accumulator must not have seen take A's text"
    );
}

#[test]
fn parse_delta_and_completed_frames() {
    let mut state = OpenAiRtSessionState::default();
    let delta1 = r#"{"type":"conversation.item.input_audio_transcription.delta","item_id":"item_1","delta":"Hello"}"#;
    let events1 = parse_openai_realtime_frame_with_state(delta1, &mut state).unwrap();
    assert_eq!(
        events1,
        vec![TranscriptEvent::Partial {
            text: "Hello".into()
        }]
    );

    let delta2 = r#"{"type":"conversation.item.input_audio_transcription.delta","item_id":"item_1","delta":" world"}"#;
    let events2 = parse_openai_realtime_frame_with_state(delta2, &mut state).unwrap();
    assert_eq!(
        events2,
        vec![TranscriptEvent::Partial {
            text: "Hello world".into()
        }]
    );

    let completed = r#"{"type":"conversation.item.input_audio_transcription.completed","item_id":"item_1","transcript":"Hello world."}"#;
    let events3 = parse_openai_realtime_frame_with_state(completed, &mut state).unwrap();
    assert_eq!(
        events3,
        vec![
            TranscriptEvent::Final {
                text: "Hello world.".into(),
                language: None
            },
            TranscriptEvent::Partial {
                text: String::new()
            },
            TranscriptEvent::SegmentEnd,
            TranscriptEvent::Finished
        ]
    );
}

#[test]
fn parse_error_frames() {
    let failed = r#"{"type":"conversation.item.input_audio_transcription.failed","error":{"message":"Model rejected audio"}}"#;
    let events = parse_openai_realtime_frame(failed).unwrap();
    assert_eq!(
        events,
        vec![TranscriptEvent::ProtocolError(
            "Model rejected audio".into()
        )]
    );

    let top_err = r#"{"type":"error","error":{"message":"Rate limit exceeded"}}"#;
    let events2 = parse_openai_realtime_frame(top_err).unwrap();
    assert_eq!(
        events2,
        vec![TranscriptEvent::ProtocolError("Rate limit exceeded".into())]
    );
}

#[test]
fn parse_ignored_frames() {
    let session_created = r#"{"type":"session.created","session":{}}"#;
    let events = parse_openai_realtime_frame(session_created).unwrap();
    assert!(events.is_empty());
}

#[test]
fn the_nested_session_shape_disables_turn_detection() {
    let shape = nested_session_update("gpt-live-transcribe", None, &[]);
    assert_eq!(shape["type"], "session.update");
    assert_eq!(
        shape["session"]["audio"]["input"]["transcription"]["model"],
        "gpt-live-transcribe"
    );
    assert!(shape["session"]["audio"]["input"]["turn_detection"].is_null());
}

#[test]
fn recovery_offers_nothing_for_any_error_class() {
    let backend = OpenAiRealtimeBackend::new();
    assert_eq!(
        backend.recovery_message("all good"),
        None,
        "ordinary failures take the FA-01 degrade path"
    );
    assert_eq!(
        backend.recovery_message("Rate limit exceeded"),
        None,
        "rate limits degrade; nothing to recover with"
    );
    assert_eq!(
        backend.recovery_message("Unknown event type 'session.update'"),
        None,
        "the legacy flat event no longer exists in the API; no recovery shape is offered"
    );
}

#[test]
fn connect_error_strings_are_capped_hsa_006() {
    // HSA-006's hostile sweep found the streaming siblings of the sync-path
    // cap: all three connect-path errors embed tungstenite's Display (which
    // prints the full URL) or the redacted-but-unbounded endpoint string,
    // and stt_stream_start hands them to the renderer uncapped — a ~1 MiB
    // configured base URL made a ~1 MiB toast string. The count pins that
    // no site can silently lose the wrap while its message survives.
    let src = include_str!("../openai_rt.rs");
    let prod = src.split("#[cfg(test)]").next().unwrap_or("");
    assert_eq!(
        prod.matches("truncate_on_char_boundary(").count(),
        3,
        "all three connect error sites must carry the 200-byte cap"
    );
    assert!(
        prod.contains("Invalid OpenAI Realtime WebSocket request: {e}"),
        "the request-parse message must keep its site identity"
    );
    assert!(
        prod.contains("at {shown_url}: {}\""),
        "the connect-failure message must keep its site identity"
    );
    assert!(
        prod.contains("at {shown_url} within 10s."),
        "the timeout message must keep its site identity"
    );
}

/// ORT-1: the user's terms reach gpt-live-transcribe as `keywords`.
#[test]
fn the_vocabulary_goes_out_as_keywords_ort_1() {
    let terms: Vec<String> = ["Tauri", "a<b", "line\nbreak", "  ", "WebSocket"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let shape = nested_session_update("gpt-live-transcribe", Some("ar"), &terms);
    let transcription = &shape["session"]["audio"]["input"]["transcription"];
    assert_eq!(
        transcription["keywords"],
        serde_json::json!(["Tauri", "WebSocket"])
    );
    assert_eq!(transcription["languages"], serde_json::json!(["ar"]));

    // No list, no field; another model, no field.
    let shape = nested_session_update("gpt-live-transcribe", None, &[]);
    assert!(shape["session"]["audio"]["input"]["transcription"]
        .get("keywords")
        .is_none());
    let shape = nested_session_update("gpt-4o-transcribe", None, &terms);
    assert!(shape["session"]["audio"]["input"]["transcription"]
        .get("keywords")
        .is_none());
}

#[test]
fn at_most_100_keywords_ort_1() {
    let terms: Vec<String> = (0..150).map(|i| format!("t{i}")).collect();
    let shape = nested_session_update("gpt-live-transcribe", None, &terms);
    let keywords = shape["session"]["audio"]["input"]["transcription"]["keywords"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(keywords.len(), 100);
    assert_eq!(keywords[0], "t0");
}
