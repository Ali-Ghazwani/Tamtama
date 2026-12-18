use super::*;
use crate::stt_stream::{
    run_stream_loop, ChunkByteBudget, CmdInbox, EndpointProfile, StreamCmd, StreamOutput,
    TranscriptAssembler,
};
use std::sync::{Arc, Mutex};
use tokio::sync::{mpsc, oneshot};
use zeroize::Zeroizing;

fn cfg(base_url: &str, language: &str, vocabulary: &[&str]) -> SttStreamConfig {
    SttStreamConfig {
        provider: "speechmatics".into(),
        api_key: Zeroizing::new("sm-SECRET-KEY".to_string()),
        model: SPEECHMATICS_DEFAULT_MODEL.into(),
        endpoint_profile: EndpointProfile::Dictation,
        base_url: base_url.into(),
        language: language.into(),
        vocabulary: vocabulary.iter().map(|s| s.to_string()).collect(),
    }
}

#[test]
fn arabic_is_the_bilingual_pack_and_auto_has_none() {
    assert_eq!(
        speechmatics_language(&cfg("", "ar", &[])).as_deref(),
        Some("ar_en")
    );
    assert_eq!(
        speechmatics_language(&cfg("", "ar-SA", &[])).as_deref(),
        Some("ar_en")
    );
    assert_eq!(
        speechmatics_language(&cfg("", "en", &[])).as_deref(),
        Some("en")
    );
    assert_eq!(
        speechmatics_language(&cfg("", "en-US", &[])).as_deref(),
        Some("en")
    );
    assert_eq!(speechmatics_language(&cfg("", "auto", &[])), None);
    assert_eq!(speechmatics_language(&cfg("", "", &[])), None);
}

#[tokio::test]
async fn auto_is_refused_before_any_connection() {
    let err = SpeechmaticsBackend
        .connect(&cfg("ws://127.0.0.1:9", "auto", &[]))
        .await
        .expect_err("no language, no session");
    assert_eq!(err, SPEECHMATICS_NEEDS_LANGUAGE);
}

#[test]
fn every_base_form_reaches_the_v2_socket() {
    assert_eq!(
        speechmatics_ws_url(&cfg("", "ar", &[])),
        "wss://eu.rt.speechmatics.com/v2/"
    );
    for base in [
        "https://us.rt.speechmatics.com",
        "wss://us.rt.speechmatics.com/v2",
        "wss://us.rt.speechmatics.com/v2/",
    ] {
        assert_eq!(
            speechmatics_ws_url(&cfg(base, "ar", &[])),
            "wss://us.rt.speechmatics.com/v2/",
            "{base}"
        );
    }
}

#[test]
fn start_recognition_matches_the_documented_shape() {
    let start = start_recognition(
        &cfg("", "ar", &["Kubernetes", " ", "pull request"]),
        "ar_en",
    );
    assert_eq!(
        start,
        serde_json::json!({
            "message": "StartRecognition",
            "audio_format": {"type": "raw", "encoding": "pcm_s16le", "sample_rate": 16000},
            "transcription_config": {
                "language": "ar_en",
                "model": "enhanced",
                "enable_partials": true,
                "max_delay": 2.0,
                "additional_vocab": ["Kubernetes", "pull request"],
            }
        })
    );
    let bare = start_recognition(&cfg("", "en", &[]), "en");
    assert!(bare["transcription_config"]
        .get("additional_vocab")
        .is_none());
}

#[test]
fn transcripts_map_to_events_with_the_word_language() {
    let partial = parse_speechmatics_frame(
        r#"{"message":"AddPartialTranscript","format":"2.1","metadata":{"start_time":0,"end_time":1,"transcript":"افتح "},"results":[]}"#,
    )
    .unwrap();
    assert_eq!(
        partial,
        vec![TranscriptEvent::Partial {
            text: "افتح".into()
        }]
    );
    let fin = parse_speechmatics_frame(
        r#"{"message":"AddTranscript","format":"2.1","metadata":{"start_time":0,"end_time":1.2,"transcript":"افتح الـ dashboard"},"results":[{"type":"word","start_time":0,"end_time":0.5,"alternatives":[{"content":"افتح","confidence":0.98,"language":"ar"}]}]}"#,
    )
    .unwrap();
    assert_eq!(
        fin,
        vec![
            TranscriptEvent::Final {
                text: "افتح الـ dashboard ".into(),
                language: Some("ar".into())
            },
            TranscriptEvent::Partial {
                text: String::new()
            },
        ]
    );
    assert_eq!(
        parse_speechmatics_frame(r#"{"message":"EndOfTranscript"}"#).unwrap(),
        vec![TranscriptEvent::Finished]
    );
    for quiet in [
        r#"{"message":"AudioAdded","seq_no":3}"#,
        r#"{"message":"Info","type":"recognition_quality","reason":"x"}"#,
        r#"{"message":"Warning","type":"duration_limit_exceeded","reason":"x"}"#,
        r#"{"message":"EndOfUtterance","metadata":{"start_time":1,"end_time":1}}"#,
    ] {
        assert_eq!(parse_speechmatics_frame(quiet).unwrap(), vec![], "{quiet}");
    }
}

#[test]
fn errors_surface_with_their_type() {
    assert_eq!(
        parse_speechmatics_frame(
            r#"{"message":"Error","type":"quota_exceeded","reason":"Quota exceeded","code":4005}"#
        )
        .unwrap(),
        vec![TranscriptEvent::ProtocolError(
            "Streaming error from Speechmatics (quota_exceeded): Quota exceeded".into()
        )]
    );
    assert!(parse_speechmatics_frame("[").is_err());
}

#[test]
fn end_of_stream_carries_the_audio_message_count() {
    let msgs = SpeechmaticsBackend.finish_sequence_for(17, &mut None);
    assert_eq!(msgs.len(), 1);
    let v: serde_json::Value = serde_json::from_str(msgs[0].to_text().unwrap()).unwrap();
    assert_eq!(
        v,
        serde_json::json!({"message": "EndOfStream", "last_seq_no": 17})
    );
    assert!(SpeechmaticsBackend.keepalive().is_none());
    assert!(SpeechmaticsBackend.audio_frame_bounds_ms().is_none());
}

#[derive(Default)]
struct ServerLog {
    auth: String,
    start: Option<serde_json::Value>,
    audio_before_started: usize,
    audio_messages: u64,
    last_seq_no: Option<u64>,
}

/// A server speaking the documented protocol. It answers `StartRecognition`
/// after a delay and records any audio that arrives before it did, counts
/// `AddAudio` messages, and answers `EndOfStream` with the final segment and
/// `EndOfTranscript`.
#[tokio::test]
#[allow(clippy::result_large_err)] // the handshake callback type is tungstenite's
async fn a_full_take_against_a_local_server_counts_audio_and_ends_cleanly() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let log = Arc::new(Mutex::new(ServerLog::default()));
    let log_srv = log.clone();
    tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let log_hdr = log_srv.clone();
        let mut ws =
            tokio_tungstenite::accept_hdr_async(tcp, move |req: &Request, resp: Response| {
                log_hdr.lock().unwrap().auth = req
                    .headers()
                    .get("Authorization")
                    .map(|v| v.to_str().unwrap().to_string())
                    .unwrap_or_default();
                Ok(resp)
            })
            .await
            .unwrap();
        let mut started = false;
        let mut seq = 0u64;
        while let Some(Ok(msg)) = ws.next().await {
            match msg {
                Message::Text(text) => {
                    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
                    match v["message"].as_str().unwrap() {
                        "StartRecognition" => {
                            log_srv.lock().unwrap().start = Some(v);
                            tokio::time::sleep(Duration::from_millis(200)).await;
                            // Anything that arrived meanwhile is still queued.
                            started = true;
                            ws.send(Message::text(
                                r#"{"message":"RecognitionStarted","id":"s","language_pack_info":{}}"#,
                            ))
                            .await
                            .unwrap();
                        }
                        "EndOfStream" => {
                            log_srv.lock().unwrap().last_seq_no = v["last_seq_no"].as_u64();
                            ws.send(Message::text(
                                r#"{"message":"AddTranscript","metadata":{"transcript":"وراجع الـ pull request"},"results":[{"alternatives":[{"content":"وراجع","language":"ar"}]}]}"#,
                            ))
                            .await
                            .unwrap();
                            ws.send(Message::text(r#"{"message":"EndOfTranscript"}"#))
                                .await
                                .unwrap();
                        }
                        other => panic!("unexpected client message {other}"),
                    }
                }
                Message::Binary(_) => {
                    {
                        let mut l = log_srv.lock().unwrap();
                        if !started {
                            l.audio_before_started += 1;
                        }
                        l.audio_messages += 1;
                    }
                    seq += 1;
                    ws.send(Message::text(format!(
                        r#"{{"message":"AudioAdded","seq_no":{seq}}}"#
                    )))
                    .await
                    .unwrap();
                    if seq == 2 {
                        ws.send(Message::text(
                            r#"{"message":"AddTranscript","metadata":{"transcript":"افتح الـ dashboard"},"results":[]}"#,
                        ))
                        .await
                        .unwrap();
                    }
                }
                _ => {}
            }
        }
    });

    let config = cfg(&format!("ws://{addr}"), "ar", &["dashboard"]);
    let connect_at = std::time::Instant::now();
    let ws = SpeechmaticsBackend
        .connect(&config)
        .await
        .expect("recognition starts");
    assert!(
        connect_at.elapsed() >= Duration::from_millis(200),
        "connect returns only after RecognitionStarted"
    );
    let app = tauri::test::mock_app();
    let (cmd_tx, cmd_rx) = mpsc::channel(16);
    let (finish_tx, finish_rx) = oneshot::channel::<Result<StreamOutput, String>>();
    tokio::spawn(run_stream_loop(
        ws,
        &SpeechmaticsBackend,
        config,
        CmdInbox {
            rx: cmd_rx,
            budget: ChunkByteBudget::default(),
        },
        Arc::new(Mutex::new(TranscriptAssembler::new())),
        finish_tx,
        app.handle().clone(),
    ));
    for _ in 0..4 {
        cmd_tx
            .send(StreamCmd::Chunk(vec![0u8; 6_080]))
            .await
            .unwrap();
    }
    let finish_at = std::time::Instant::now();
    cmd_tx.send(StreamCmd::Finish).await.unwrap();
    let out = tokio::time::timeout(Duration::from_secs(5), finish_rx)
        .await
        .expect("answers")
        .expect("sender kept")
        .expect("a clean finish");
    assert!(
        finish_at.elapsed() < Duration::from_secs(2),
        "ended on EndOfTranscript"
    );
    assert_eq!(out.text, "افتح الـ dashboard وراجع الـ pull request");
    assert_eq!(out.language.as_deref(), Some("ar"));
    assert!(out.degraded.is_none());
    let l = log.lock().unwrap();
    assert_eq!(l.auth, "Bearer sm-SECRET-KEY");
    assert_eq!(l.audio_before_started, 0);
    assert_eq!(l.audio_messages, 4);
    assert_eq!(
        l.last_seq_no,
        Some(4),
        "last_seq_no is the count of AddAudio"
    );
    let start = l.start.as_ref().expect("StartRecognition");
    assert_eq!(start["transcription_config"]["language"], "ar_en");
    assert_eq!(
        start["transcription_config"]["additional_vocab"],
        serde_json::json!(["dashboard"])
    );
}

#[tokio::test]
async fn an_error_instead_of_recognition_started_fails_the_connect() {
    use futures_util::{SinkExt, StreamExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
        let _ = ws.next().await;
        let _ = ws
            .send(Message::text(
                r#"{"message":"Error","type":"invalid_language","reason":"xx is not supported"}"#,
            ))
            .await;
    });
    let err = SpeechmaticsBackend
        .connect(&cfg(&format!("ws://{addr}"), "en", &[]))
        .await
        .expect_err("refused");
    assert_eq!(
        err,
        "Streaming error from Speechmatics (invalid_language): xx is not supported"
    );
}
