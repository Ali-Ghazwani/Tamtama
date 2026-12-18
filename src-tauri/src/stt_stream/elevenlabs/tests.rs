use super::*;
use crate::stt_stream::{
    run_stream_loop, ChunkByteBudget, CmdInbox, EndpointProfile, StreamCmd, StreamOutput,
    TranscriptAssembler,
};
use futures_util::{SinkExt, StreamExt};
use std::sync::{Arc, Mutex};
use tokio::sync::{mpsc, oneshot};
use zeroize::Zeroizing;

fn cfg(base_url: &str, language: &str, vocabulary: &[&str]) -> SttStreamConfig {
    SttStreamConfig {
        provider: "elevenlabs".into(),
        api_key: Zeroizing::new("xi-SECRET-KEY".to_string()),
        model: ELEVENLABS_DEFAULT_MODEL.into(),
        endpoint_profile: EndpointProfile::Dictation,
        base_url: base_url.into(),
        language: language.into(),
        vocabulary: vocabulary.iter().map(|s| s.to_string()).collect(),
    }
}

fn parse_all(state: &mut ElevenLabsState, frames: &[&str]) -> Vec<TranscriptEvent> {
    frames
        .iter()
        .flat_map(|f| parse_elevenlabs_frame(f, state).expect("parses"))
        .collect()
}

#[test]
fn the_default_url_carries_the_documented_parameters_and_never_the_key() {
    let url = elevenlabs_ws_url(&cfg("", "auto", &[]));
    assert_eq!(
        url,
        "wss://api.elevenlabs.io/v1/speech-to-text/realtime?model_id=scribe_v2_realtime&audio_format=pcm_16000&commit_strategy=manual&include_language_detection=true"
    );
    assert!(!url.contains("SECRET"));
}

#[test]
fn an_explicit_language_and_the_keyterms_are_encoded() {
    let url = elevenlabs_ws_url(&cfg(
        "",
        "ar",
        &["Kubernetes", "C++ & Rust", "", "a-term-longer-than-twenty"],
    ));
    assert!(
        url.ends_with(
            "&language_code=ar&secondary_languages=en&keyterms=Kubernetes&keyterms=C%2B%2B+%26+Rust"
        ),
        "{url}"
    );
    let english = elevenlabs_ws_url(&cfg("", "en", &[]));
    assert!(
        english.ends_with("&language_code=en&secondary_languages=ar"),
        "{english}"
    );
    let french = elevenlabs_ws_url(&cfg("", "fr", &[]));
    assert!(french.ends_with("&language_code=fr"), "{french}");
}

#[test]
fn keyterms_stop_at_fifty_and_skip_long_terms() {
    let vocab: Vec<String> = (0..60).map(|i| format!("term{i}")).collect();
    let terms = elevenlabs_keyterms(&vocab);
    assert_eq!(terms.len(), 50);
    assert_eq!(terms[0], "term0");
    let long = vec!["x".repeat(21), "عربي".to_string()];
    assert_eq!(elevenlabs_keyterms(&long), vec!["عربي"]);
}

#[test]
fn every_base_form_reaches_the_realtime_path() {
    for base in [
        "https://api.eu.residency.elevenlabs.io",
        "https://api.eu.residency.elevenlabs.io/v1",
        "wss://api.eu.residency.elevenlabs.io/v1/speech-to-text/realtime",
    ] {
        let url = elevenlabs_ws_url(&cfg(base, "auto", &[]));
        assert!(
            url.starts_with("wss://api.eu.residency.elevenlabs.io/v1/speech-to-text/realtime?"),
            "{base} -> {url}"
        );
    }
}

#[test]
fn audio_and_the_closing_commit_use_the_documented_message() {
    let backend = ElevenLabsBackend;
    let Message::Text(audio) = backend.wrap_audio(vec![1, 2, 3]) else {
        panic!("text frame expected");
    };
    let audio: serde_json::Value = serde_json::from_str(&audio).unwrap();
    assert_eq!(
        audio,
        serde_json::json!({"message_type":"input_audio_chunk","audio_base_64":"AQID","commit":false,"sample_rate":16000})
    );
    let finish = backend.finish_sequence();
    assert_eq!(finish.len(), 1);
    let commit: serde_json::Value = serde_json::from_str(finish[0].to_text().unwrap()).unwrap();
    assert_eq!(commit["commit"], true);
    assert_eq!(commit["audio_base_64"], "");
    assert_eq!(backend.audio_frame_bounds_ms(), Some((100, 1000)));
    assert!(backend.keepalive().is_none());
}

#[test]
fn partials_and_commits_map_to_events_with_the_language() {
    let mut state = ElevenLabsState::default();
    let events = parse_all(
        &mut state,
        &[
            r#"{"message_type":"session_started","session_id":"s","config":{}}"#,
            r#"{"message_type":"partial_transcript","text":"افتح الـ"}"#,
            r#"{"message_type":"committed_transcript","text":" افتح الـ dashboard "}"#,
            r#"{"message_type":"committed_transcript_with_timestamps","text":"افتح الـ dashboard","language_code":"ara","words":[]}"#,
        ],
    );
    assert_eq!(
        events,
        vec![
            TranscriptEvent::Partial {
                text: "افتح الـ".into()
            },
            TranscriptEvent::Final {
                text: "افتح الـ dashboard ".into(),
                language: None
            },
            TranscriptEvent::Partial {
                text: String::new()
            },
            TranscriptEvent::Final {
                text: String::new(),
                language: Some("ara".into())
            },
        ]
    );
}

#[test]
fn the_take_ends_after_the_closing_commit_and_its_timestamps() {
    let mut state = ElevenLabsState::default();
    // An automatic commit whose timestamps are still on the way.
    parse_all(
        &mut state,
        &[r#"{"message_type":"committed_transcript","text":"one"}"#],
    );
    state.finishing = true;
    let early = parse_all(
        &mut state,
        &[
            r#"{"message_type":"committed_transcript_with_timestamps","text":"one","language_code":"eng"}"#,
        ],
    );
    assert!(
        !early.contains(&TranscriptEvent::Finished),
        "the closing commit has not arrived"
    );
    let closing = parse_all(
        &mut state,
        &[r#"{"message_type":"committed_transcript","text":"two"}"#],
    );
    assert!(
        !closing.contains(&TranscriptEvent::Finished),
        "its timestamps are still pending"
    );
    let done = parse_all(
        &mut state,
        &[
            r#"{"message_type":"committed_transcript_with_timestamps","text":"two","language_code":"eng"}"#,
        ],
    );
    assert_eq!(done.last(), Some(&TranscriptEvent::Finished));
}

#[test]
fn provider_errors_surface_with_their_type() {
    for kind in [
        "auth_error",
        "quota_exceeded",
        "rate_limited",
        "transcriber_error",
    ] {
        let frame = format!(r#"{{"message_type":"{kind}","error":"nope"}}"#);
        let events = parse_elevenlabs_frame(&frame, &mut ElevenLabsState::default()).unwrap();
        assert_eq!(
            events,
            vec![TranscriptEvent::ProtocolError(format!(
                "Streaming error from ElevenLabs ({kind}): nope"
            ))]
        );
    }
}

#[test]
fn nothing_left_to_commit_at_the_finish_ends_the_take_cleanly() {
    for kind in ["insufficient_audio_activity", "commit_throttled"] {
        let mut state = ElevenLabsState {
            finishing: true,
            ..Default::default()
        };
        let frame = format!(r#"{{"message_type":"{kind}","error":"no speech"}}"#);
        let events = parse_elevenlabs_frame(&frame, &mut state).unwrap();
        assert_eq!(events, vec![TranscriptEvent::Finished], "{kind}");
    }
}

#[test]
fn an_ignored_commit_waits_for_a_pending_language_message() {
    // An earlier auto-commit's timestamps message is still due: the take
    // ends only once it arrives, so its language is not lost.
    let mut state = ElevenLabsState::default();
    let mut events = parse_all(
        &mut state,
        &[r#"{"message_type":"committed_transcript","text":"one"}"#],
    );
    state.finishing = true;
    events.extend(parse_all(
        &mut state,
        &[r#"{"message_type":"commit_throttled","error":"only 0.01s"}"#],
    ));
    assert!(!events.contains(&TranscriptEvent::Finished));
    let last = parse_all(
        &mut state,
        &[r#"{"message_type":"committed_transcript_with_timestamps","language_code":"en"}"#],
    );
    assert_eq!(last.last(), Some(&TranscriptEvent::Finished));
}

#[test]
fn silence_and_ignored_commits_mid_take_do_not_end_it() {
    let mut state = ElevenLabsState::default();
    for kind in ["insufficient_audio_activity", "commit_throttled"] {
        let frame = format!(r#"{{"message_type":"{kind}","error":"x"}}"#);
        assert_eq!(parse_elevenlabs_frame(&frame, &mut state).unwrap(), vec![]);
    }
}

#[test]
fn an_error_without_a_message_type_still_ends_the_take() {
    let events =
        parse_elevenlabs_frame(r#"{"error":"bad"}"#, &mut ElevenLabsState::default()).unwrap();
    assert_eq!(
        events,
        vec![TranscriptEvent::ProtocolError(
            "Streaming error from ElevenLabs (error): bad".into()
        )]
    );
    assert_eq!(
        parse_elevenlabs_frame(r#"{"text":"x"}"#, &mut ElevenLabsState::default()).unwrap(),
        vec![]
    );
}

#[test]
fn malformed_and_unknown_frames_do_not_end_the_take() {
    let mut state = ElevenLabsState::default();
    assert!(parse_elevenlabs_frame("not json", &mut state).is_err());
    assert_eq!(
        parse_elevenlabs_frame(r#"{"message_type":"warning","warning":"w"}"#, &mut state).unwrap(),
        vec![]
    );
}

/// A local server speaking the documented protocol: it checks the header and
/// the query, answers partials while audio flows, and on the closing commit
/// sends the committed transcript and its delayed timestamps message.
#[tokio::test]
#[allow(clippy::result_large_err)] // the handshake callback type is tungstenite's
async fn a_full_take_against_a_local_server_finishes_on_the_closing_commit() {
    use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new((String::new(), String::new())));
    let seen_srv = seen.clone();
    let audio_bytes = Arc::new(Mutex::new(0usize));
    let audio_srv = audio_bytes.clone();
    tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_hdr_async(tcp, |req: &Request, resp: Response| {
            let key = req
                .headers()
                .get("xi-api-key")
                .map(|v| v.to_str().unwrap().to_string())
                .unwrap_or_default();
            *seen_srv.lock().unwrap() = (key, req.uri().to_string());
            Ok(resp)
        })
        .await
        .unwrap();
        ws.send(Message::text(
            r#"{"message_type":"session_started","session_id":"s","config":{}}"#,
        ))
        .await
        .unwrap();
        while let Some(Ok(msg)) = ws.next().await {
            let Message::Text(text) = msg else { continue };
            let v: serde_json::Value = serde_json::from_str(&text).unwrap();
            assert_eq!(v["message_type"], "input_audio_chunk");
            use base64::{engine::general_purpose, Engine as _};
            let pcm = general_purpose::STANDARD
                .decode(v["audio_base_64"].as_str().unwrap())
                .unwrap();
            *audio_srv.lock().unwrap() += pcm.len();
            if v["commit"] == true {
                ws.send(Message::text(
                    r#"{"message_type":"committed_transcript","text":"راجع الـ pull request"}"#,
                ))
                .await
                .unwrap();
                ws.send(Message::text(
                    r#"{"message_type":"committed_transcript_with_timestamps","text":"راجع الـ pull request","language_code":"ar","words":[]}"#,
                ))
                .await
                .unwrap();
            } else {
                ws.send(Message::text(
                    r#"{"message_type":"partial_transcript","text":"راجع"}"#,
                ))
                .await
                .unwrap();
            }
        }
    });

    let config = cfg(&format!("ws://{addr}"), "auto", &["pull request"]);
    let ws = ElevenLabsBackend.connect(&config).await.expect("connects");
    let app = tauri::test::mock_app();
    let (cmd_tx, cmd_rx) = mpsc::channel(16);
    let (finish_tx, finish_rx) = oneshot::channel::<Result<StreamOutput, String>>();
    tokio::spawn(run_stream_loop(
        ws,
        &ElevenLabsBackend,
        config,
        CmdInbox {
            rx: cmd_rx,
            budget: ChunkByteBudget::default(),
        },
        Arc::new(Mutex::new(TranscriptAssembler::new())),
        finish_tx,
        app.handle().clone(),
    ));
    // 190 ms chunks, as the renderer sends them, and a 10 ms crumb.
    for _ in 0..5 {
        cmd_tx
            .send(StreamCmd::Chunk(vec![0u8; 6_080]))
            .await
            .unwrap();
    }
    cmd_tx.send(StreamCmd::Chunk(vec![0u8; 320])).await.unwrap();
    let started = std::time::Instant::now();
    cmd_tx.send(StreamCmd::Finish).await.unwrap();
    let out = tokio::time::timeout(Duration::from_secs(5), finish_rx)
        .await
        .expect("answers")
        .expect("sender kept")
        .expect("a clean finish");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "finished on the closing commit, not the 3 s drain gap"
    );
    assert_eq!(out.text, "راجع الـ pull request");
    assert_eq!(out.language.as_deref(), Some("ar"));
    assert!(out.degraded.is_none());
    let (key, uri) = seen.lock().unwrap().clone();
    assert_eq!(key, "xi-SECRET-KEY");
    assert!(
        uri.starts_with("/v1/speech-to-text/realtime?model_id=scribe_v2_realtime"),
        "{uri}"
    );
    assert!(uri.contains("keyterms=pull+request"), "{uri}");
    assert!(!uri.contains("SECRET"));
    // 5 x 6,080 + 320 bytes, the 320-byte crumb padded to 100 ms.
    assert_eq!(*audio_bytes.lock().unwrap(), 5 * 6_080 + 3_200);
}
