use super::*;
use crate::stt_stream::{
    run_stream_loop, ChunkByteBudget, CmdInbox, EndpointProfile, StreamCmd, StreamOutput,
    TranscriptAssembler,
};
use futures_util::SinkExt;
use std::sync::{Arc, Mutex};
use tokio::sync::{mpsc, oneshot};
use zeroize::Zeroizing;

fn cfg(base_url: &str, model: &str, language: &str, vocabulary: &[&str]) -> SttStreamConfig {
    SttStreamConfig {
        provider: "assemblyai".into(),
        api_key: Zeroizing::new("aai-SECRET-KEY".to_string()),
        model: model.into(),
        endpoint_profile: EndpointProfile::Dictation,
        base_url: base_url.into(),
        language: language.into(),
        vocabulary: vocabulary.iter().map(|s| s.to_string()).collect(),
    }
}

fn decoded_query(url: &str) -> Vec<(String, String)> {
    let parsed = url::Url::parse(url).unwrap();
    parsed.query_pairs().into_owned().collect()
}

#[test]
fn the_default_url_asks_for_the_code_switching_model_with_detection() {
    let url = assemblyai_ws_url(&cfg("", "", "auto", &[]));
    assert!(
        url.starts_with("wss://streaming.assemblyai.com/v3/ws?"),
        "{url}"
    );
    assert_eq!(
        decoded_query(&url),
        vec![
            ("speech_model".into(), "universal-3-6-pro".into()),
            ("sample_rate".into(), "16000".into()),
            ("encoding".into(), "pcm_s16le".into()),
            ("language_detection".into(), "true".into()),
        ]
    );
    assert!(!url.contains("SECRET"));
}

#[test]
fn an_explicit_language_and_keyterms_are_json_arrays() {
    let url = assemblyai_ws_url(&cfg(
        "",
        "universal-3-6-pro",
        "ar",
        &["Kubernetes", "pull request", ""],
    ));
    let query = decoded_query(&url);
    assert!(
        query.contains(&("language_codes".into(), r#"["ar","en"]"#.into())),
        "{query:?}"
    );
    let english = decoded_query(&assemblyai_ws_url(&cfg("", "universal-3-5-pro", "en", &[])));
    assert!(english.contains(&("language_codes".into(), r#"["en","ar"]"#.into())));
    let french = decoded_query(&assemblyai_ws_url(&cfg("", "", "fr", &[])));
    assert!(french.contains(&("language_codes".into(), r#"["fr"]"#.into())));
    assert!(
        query.contains(&(
            "keyterms_prompt".into(),
            r#"["Kubernetes","pull request"]"#.into()
        )),
        "{query:?}"
    );
}

#[test]
fn the_english_only_model_gets_no_language_parameters() {
    let url = assemblyai_ws_url(&cfg("", "universal-streaming-english", "en", &[]));
    assert!(!url.contains("language_"), "{url}");
    assert!(url.contains("format_turns=true"), "{url}");
}

#[test]
fn universal_streaming_models_ask_for_formatted_turns_and_get_no_language_codes() {
    let query = decoded_query(&assemblyai_ws_url(&cfg(
        "",
        "universal-streaming-multilingual",
        "ar",
        &[],
    )));
    assert!(query.contains(&("language_detection".into(), "true".into())));
    assert!(query.contains(&("format_turns".into(), "true".into())));
    assert!(
        !query.iter().any(|(k, _)| k == "language_codes"),
        "{query:?}"
    );
    let pro = assemblyai_ws_url(&cfg("", "", "ar", &[]));
    assert!(!pro.contains("format_turns"), "{pro}");
}

#[test]
fn the_formatted_copy_replaces_an_unformatted_end_of_turn() {
    let mut state = AssemblyAiState::default();
    let mut events = Vec::new();
    for frame in [
        r#"{"type":"Turn","turn_order":0,"turn_is_formatted":false,"end_of_turn":true,"transcript":"open the dashboard"}"#,
        r#"{"type":"Turn","turn_order":0,"turn_is_formatted":true,"end_of_turn":true,"transcript":"Open the dashboard.","language_code":"en"}"#,
        r#"{"type":"Turn","turn_order":1,"turn_is_formatted":false,"end_of_turn":true,"transcript":"and the pull request"}"#,
        r#"{"type":"Turn","turn_order":2,"turn_is_formatted":false,"end_of_turn":false,"transcript":"then"}"#,
        r#"{"type":"Turn","turn_order":2,"turn_is_formatted":false,"end_of_turn":true,"transcript":"then merge"}"#,
        r#"{"type":"Termination"}"#,
    ] {
        events.extend(parse_assemblyai_frame(frame, &mut state).unwrap());
    }
    let finals: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            TranscriptEvent::Final { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    // Turn 1 never got its formatted copy: the next turn delivers it as is;
    // turn 2 is delivered by the session end.
    assert_eq!(
        finals,
        vec![
            "Open the dashboard. ",
            "and the pull request ",
            "then merge "
        ]
    );
    assert_eq!(events.last(), Some(&TranscriptEvent::Finished));
}

#[test]
fn keyterms_stop_at_one_hundred_and_skip_terms_over_fifty_characters() {
    let mut vocab: Vec<String> = vec!["y".repeat(51)];
    vocab.extend((0..120).map(|i| format!("t{i}")));
    let terms = assemblyai_keyterms(&vocab);
    assert_eq!(terms.len(), 100);
    assert_eq!(terms[0], "t0");
}

#[test]
fn every_base_form_reaches_the_v3_socket() {
    for base in [
        "https://streaming.eu.assemblyai.com",
        "https://streaming.eu.assemblyai.com/v3",
        "wss://streaming.eu.assemblyai.com/v3/ws",
    ] {
        let url = assemblyai_ws_url(&cfg(base, "", "auto", &[]));
        assert!(
            url.starts_with("wss://streaming.eu.assemblyai.com/v3/ws?"),
            "{base} -> {url}"
        );
    }
}

#[test]
fn turns_replace_the_partial_and_the_end_of_turn_is_final_once() {
    let mut state = AssemblyAiState::default();
    let mut events = Vec::new();
    for frame in [
        r#"{"type":"Begin","id":"x","expires_at":1}"#,
        r#"{"type":"SpeechStarted","timestamp":10}"#,
        r#"{"type":"Turn","turn_order":0,"turn_is_formatted":false,"end_of_turn":false,"transcript":"افتح","end_of_turn_confidence":0.1,"words":[]}"#,
        r#"{"type":"Turn","turn_order":0,"turn_is_formatted":false,"end_of_turn":false,"transcript":"افتح الـ dashboard","end_of_turn_confidence":0.2,"words":[]}"#,
        r#"{"type":"Turn","turn_order":0,"turn_is_formatted":true,"end_of_turn":true,"transcript":"افتح الـ Dashboard.","language_code":"ar","language_confidence":0.9,"end_of_turn_confidence":0.9,"words":[]}"#,
        r#"{"type":"Turn","turn_order":0,"turn_is_formatted":true,"end_of_turn":true,"transcript":"افتح الـ Dashboard.","end_of_turn_confidence":0.9,"words":[]}"#,
        r#"{"type":"Termination","audio_duration_seconds":3,"session_duration_seconds":4}"#,
    ] {
        events.extend(parse_assemblyai_frame(frame, &mut state).unwrap());
    }
    assert_eq!(
        events,
        vec![
            TranscriptEvent::Partial {
                text: "افتح".into()
            },
            TranscriptEvent::Partial {
                text: "افتح الـ dashboard".into()
            },
            TranscriptEvent::Final {
                text: "افتح الـ Dashboard. ".into(),
                language: Some("ar".into())
            },
            TranscriptEvent::Partial {
                text: String::new()
            },
            TranscriptEvent::Finished,
        ]
    );
}

#[test]
fn errors_surface_with_their_code() {
    let events = parse_assemblyai_frame(
        r#"{"type":"Error","error_code":3007,"error":"Audio Transmission Rate Exceeded"}"#,
        &mut AssemblyAiState::default(),
    )
    .unwrap();
    assert_eq!(
        events,
        vec![TranscriptEvent::ProtocolError(
            "Streaming error from AssemblyAI (3007): Audio Transmission Rate Exceeded".into()
        )]
    );
    assert!(parse_assemblyai_frame("{", &mut AssemblyAiState::default()).is_err());
}

#[test]
fn the_backend_declares_the_documented_bounds_and_terminate() {
    let backend = AssemblyAiBackend;
    assert_eq!(backend.audio_frame_bounds_ms(), Some((50, 1000)));
    assert_eq!(backend.audio_pacing_lead(), Some(Duration::from_secs(2)));
    // A1/A2: the docs end a session with ForceEndpoint (the open turn is
    // finalised) and then Terminate; Terminate alone could lose the last turn.
    let finish: Vec<String> = backend
        .finish_sequence()
        .iter()
        .map(|m| m.to_text().unwrap().to_string())
        .collect();
    assert_eq!(
        finish,
        vec![
            r#"{"type":"ForceEndpoint"}"#.to_string(),
            r#"{"type":"Terminate"}"#.to_string()
        ]
    );
    assert!(backend.keepalive().is_none());
}

/// A2: an empty end-of-turn neither clears the words on screen nor marks
/// the turn delivered, so its non-empty copy still counts.
#[test]
fn an_empty_end_of_turn_keeps_the_partial_and_the_turn_open_a_2() {
    let mut state = AssemblyAiState::default();
    let partial = r#"{"type":"Turn","turn_order":2,"end_of_turn":false,"transcript":"merge the"}"#;
    let empty = r#"{"type":"Turn","turn_order":2,"end_of_turn":true,"turn_is_formatted":true,"transcript":""}"#;
    let full = r#"{"type":"Turn","turn_order":2,"end_of_turn":true,"turn_is_formatted":true,"transcript":"Merge the PR."}"#;
    parse_assemblyai_frame(partial, &mut state).unwrap();
    let events = parse_assemblyai_frame(empty, &mut state).unwrap();
    assert!(events.is_empty(), "{events:?}");
    assert_eq!(state.last_final_turn, None);
    let events = parse_assemblyai_frame(full, &mut state).unwrap();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, TranscriptEvent::Final { text, .. } if text == "Merge the PR. ")),
        "{events:?}"
    );
}

/// Accepts one client, records the handshake, and runs `session`.
async fn local_server<F, Fut>(session: F) -> (std::net::SocketAddr, Arc<Mutex<(String, String)>>)
where
    F: FnOnce(tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ()> + Send,
{
    use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new((String::new(), String::new())));
    let seen_srv = seen.clone();
    tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        #[allow(clippy::result_large_err)] // the callback type is tungstenite's
        let callback = move |req: &Request, resp: Response| {
            let auth = req
                .headers()
                .get("Authorization")
                .map(|v| v.to_str().unwrap().to_string())
                .unwrap_or_default();
            *seen_srv.lock().unwrap() = (auth, req.uri().to_string());
            Ok(resp)
        };
        let ws = tokio_tungstenite::accept_hdr_async(tcp, callback)
            .await
            .unwrap();
        session(ws).await;
    });
    (addr, seen)
}

#[tokio::test]
async fn an_error_before_begin_fails_the_connect_with_the_reason() {
    let (addr, _) = local_server(|mut ws| async move {
        ws.send(Message::text(
            r#"{"type":"Error","error_code":1008,"error":"Invalid API key"}"#,
        ))
        .await
        .unwrap();
    })
    .await;
    let err = AssemblyAiBackend
        .connect(&cfg(&format!("ws://{addr}"), "", "auto", &[]))
        .await
        .expect_err("no session without Begin");
    assert_eq!(
        err,
        "Streaming error from AssemblyAI (1008): Invalid API key"
    );
}

/// A server that enforces the documented rules: 50-1000 ms messages, never
/// more than 2.5 s ahead of real time, Terminate answered by the final turn
/// and Termination.
#[tokio::test]
async fn a_full_take_with_a_queued_opening_stays_inside_the_rate_and_size_rules() {
    let violations = Arc::new(Mutex::new(Vec::<String>::new()));
    let violations_srv = violations.clone();
    let (addr, seen) = local_server(move |mut ws| async move {
        ws.send(Message::text(
            r#"{"type":"Begin","id":"s","expires_at":1,"configuration":{"model":"universal-3-6-pro"}}"#,
        ))
        .await
        .unwrap();
        let began = std::time::Instant::now();
        let mut audio_secs = 0.0f64;
        while let Some(Ok(msg)) = futures_util::StreamExt::next(&mut ws).await {
            match msg {
                Message::Binary(pcm) => {
                    let ms = pcm.len() as f64 / 32.0;
                    if !(50.0..=1000.0).contains(&ms) {
                        violations_srv.lock().unwrap().push(format!("chunk {ms} ms"));
                    }
                    audio_secs += ms / 1000.0;
                    let elapsed = began.elapsed().as_secs_f64();
                    if audio_secs > elapsed + 2.5 {
                        violations_srv
                            .lock()
                            .unwrap()
                            .push(format!("{audio_secs:.2} s audio in {elapsed:.2} s"));
                        let _ = ws
                            .send(Message::text(
                                r#"{"type":"Error","error_code":3007,"error":"Audio Transmission Rate Exceeded"}"#,
                            ))
                            .await;
                        return;
                    }
                    let _ = ws
                        .send(Message::text(
                            r#"{"type":"Turn","turn_order":0,"turn_is_formatted":false,"end_of_turn":false,"transcript":"merge the","end_of_turn_confidence":0.1,"words":[]}"#,
                        ))
                        .await;
                }
                Message::Text(t) if t.as_str() == r#"{"type":"Terminate"}"# => {
                    ws.send(Message::text(
                        r#"{"type":"Turn","turn_order":0,"turn_is_formatted":true,"end_of_turn":true,"transcript":"Merge the pull request.","language_code":"en","end_of_turn_confidence":0.9,"words":[]}"#,
                    ))
                    .await
                    .unwrap();
                    ws.send(Message::text(
                        r#"{"type":"Termination","audio_duration_seconds":4,"session_duration_seconds":2}"#,
                    ))
                    .await
                    .unwrap();
                }
                _ => {}
            }
        }
    })
    .await;

    let config = cfg(&format!("ws://{addr}"), "", "auto", &[]);
    let ws = AssemblyAiBackend
        .connect(&config)
        .await
        .expect("Begin arrives");
    let app = tauri::test::mock_app();
    let (cmd_tx, cmd_rx) = mpsc::channel(64);
    let (finish_tx, finish_rx) = oneshot::channel::<Result<StreamOutput, String>>();
    // 4 s queued before the loop starts (a slow connect plus the pre-roll),
    // in the renderer's 190 ms chunks, and a 5 ms crumb at the end.
    for _ in 0..21 {
        cmd_tx
            .send(StreamCmd::Chunk(vec![0u8; 6_080]))
            .await
            .unwrap();
    }
    cmd_tx.send(StreamCmd::Chunk(vec![0u8; 160])).await.unwrap();
    cmd_tx.send(StreamCmd::Finish).await.unwrap();
    tokio::spawn(run_stream_loop(
        ws,
        &AssemblyAiBackend,
        config,
        CmdInbox {
            rx: cmd_rx,
            budget: ChunkByteBudget::default(),
        },
        Arc::new(Mutex::new(TranscriptAssembler::new())),
        finish_tx,
        app.handle().clone(),
    ));
    let out = tokio::time::timeout(Duration::from_secs(10), finish_rx)
        .await
        .expect("answers")
        .expect("sender kept")
        .expect("a clean finish");
    assert_eq!(violations.lock().unwrap().clone(), Vec::<String>::new());
    assert_eq!(out.text, "Merge the pull request.");
    assert_eq!(out.language.as_deref(), Some("en"));
    assert!(out.degraded.is_none());
    let (auth, uri) = seen.lock().unwrap().clone();
    assert_eq!(auth, "aai-SECRET-KEY", "the raw key, no Bearer prefix");
    assert!(
        uri.starts_with("/v3/ws?speech_model=universal-3-6-pro"),
        "{uri}"
    );
}

/// P-05: an empty formatted copy does not erase the unformatted words of
/// the same turn; they are delivered instead.
#[test]
fn an_empty_formatted_copy_keeps_the_unformatted_words_p_05() {
    let mut state = AssemblyAiState::default();
    let unformatted = r#"{"type":"Turn","turn_order":4,"end_of_turn":true,"turn_is_formatted":false,"transcript":"merge the pr"}"#;
    let empty_formatted = r#"{"type":"Turn","turn_order":4,"end_of_turn":true,"turn_is_formatted":true,"transcript":""}"#;
    parse_assemblyai_frame(unformatted, &mut state).unwrap();
    let events = parse_assemblyai_frame(empty_formatted, &mut state).unwrap();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, TranscriptEvent::Final { text, .. } if text == "merge the pr ")),
        "{events:?}"
    );
    assert_eq!(state.last_final_turn, Some(4));
    assert!(state.unformatted.is_none());
}
