use super::*;

#[test]
fn connect_url_defaults_to_the_cloud_endpoint_when_base_is_empty_f16_10() {
    assert_eq!(soniox_connect_url(""), SONIOX_WS_ENDPOINT);
    assert_eq!(soniox_connect_url("   "), SONIOX_WS_ENDPOINT);
}

#[test]
fn connect_url_maps_the_stock_soniox_rest_base_to_the_cloud_ws_endpoint_f17_a024() {
    // The preset stores api.soniox.com/v1 (the REST host the models
    // listing needs); the streaming WebSocket is a different host. Every
    // persisted spelling of the stock REST base (validate_base_url
    // requires a scheme) must reach the real endpoint.
    assert_eq!(
        soniox_connect_url("https://api.soniox.com/v1"),
        SONIOX_WS_ENDPOINT
    );
    assert_eq!(
        soniox_connect_url("https://api.soniox.com"),
        SONIOX_WS_ENDPOINT
    );
    assert_eq!(
        soniox_connect_url("http://api.soniox.com/v1"),
        SONIOX_WS_ENDPOINT
    );
}

#[test]
fn connect_url_honors_the_configured_base_f16_10() {
    // F16-29: the field used to be accepted and ignored, breaking the
    // self-host/proxy story the settings UI promises.
    assert_eq!(
        soniox_connect_url("wss://proxy.example.net/soniox"),
        "wss://proxy.example.net/soniox"
    );
    assert_eq!(
        soniox_connect_url("https://proxy.example.net"),
        "wss://proxy.example.net"
    );
    // http upgrades to ws; the config layer already confines http bases
    // to loopback (validate_base_url).
    assert_eq!(
        soniox_connect_url("http://127.0.0.1:8901"),
        "ws://127.0.0.1:8901"
    );
    assert_eq!(
        soniox_connect_url("host.lan:9000/ws"),
        "wss://host.lan:9000/ws"
    );
}

// F-77: one WebSocket mapping for every backend; a query or fragment never
// survives into the URL a backend extends.
#[test]
fn ws_base_url_maps_the_scheme_and_drops_query_and_fragment() {
    use crate::stt_stream::ws_base_url;
    assert_eq!(ws_base_url("https://h.example/v1/"), "wss://h.example/v1");
    assert_eq!(ws_base_url("http://127.0.0.1:8/x"), "ws://127.0.0.1:8/x");
    assert_eq!(
        ws_base_url("wss://h.example/rt?a=1#f"),
        "wss://h.example/rt"
    );
    assert_eq!(ws_base_url("ws://localhost:9"), "ws://localhost:9");
    assert_eq!(ws_base_url("h.example/v1?x"), "wss://h.example/v1");
    assert_eq!(
        soniox_connect_url("wss://proxy.example.net/s?evil=1"),
        "wss://proxy.example.net/s"
    );
}

#[test]
fn start_message_json_matches_specification() {
    let handshake = SonioxHandshake::with_profile("stt-rt-v5", EndpointProfile::Dictation);
    let json_val = serde_json::to_value(&handshake).expect("serialization works");

    assert!(
        json_val.get("api_key").is_none(),
        "SX-01: the key is a header"
    );
    assert_eq!(json_val["model"], "stt-rt-v5");
    assert_eq!(json_val["audio_format"], "pcm_s16le");
    assert_eq!(json_val["num_channels"], 1);
    assert_eq!(json_val["sample_rate"], 16000);
    assert_eq!(json_val["enable_language_identification"], true);
    assert_eq!(json_val["language_hints"], serde_json::json!(["ar", "en"]));
    assert_eq!(json_val["enable_endpoint_detection"], true);
    assert_eq!(json_val["endpoint_latency_adjustment_level"], 0);
    assert_eq!(json_val["endpoint_sensitivity"], 0.0);
    assert_eq!(json_val["max_endpoint_delay_ms"], 2000);
}

#[test]
fn start_messages_consume_the_spoken_language_selection() {
    // A-052 wired the spoken-language selection into Deepgram
    // (language=...) and OpenAI Realtime (input_language) but Soniox's
    // handshake never read it: every take ran bilingual identification
    // with hints ["ar","en"] regardless of an explicit selection, and
    // English speech came back contaminated with Arabic (field
    // 2026-09-26). An explicit choice must steer the handshake to that
    // one language; auto keeps the bilingual hints.
    let cfg = |language: &str| SttStreamConfig {
        provider: "soniox".into(),
        api_key: zeroize::Zeroizing::new("test-key-123".into()),
        model: "stt-rt-v5".into(),
        endpoint_profile: EndpointProfile::Dictation,
        base_url: String::new(),
        language: language.into(),
        vocabulary: Vec::new(),
    };
    let handshake_json = |language: &str| {
        let msgs = SonioxBackend.start_messages(&cfg(language));
        match msgs.first() {
            Some(Message::Text(t)) => {
                serde_json::from_str::<serde_json::Value>(t).expect("handshake json")
            }
            _ => panic!("start_messages must lead with the TEXT handshake"),
        }
    };
    assert_eq!(
        handshake_json("en")["language_hints"],
        serde_json::json!(["en"])
    );
    assert_eq!(
        handshake_json("ar")["language_hints"],
        serde_json::json!(["ar"])
    );
    assert_eq!(handshake_json("en")["enable_language_identification"], true);
    assert_eq!(
        handshake_json("auto")["language_hints"],
        serde_json::json!(["ar", "en"])
    );
    assert_eq!(
        handshake_json("")["language_hints"],
        serde_json::json!(["ar", "en"])
    );
}

#[test]
fn parse_token_frame() {
    let raw = r#"{
            "tokens": [
                {"text": "Hello", "start_ms": 600, "end_ms": 760, "confidence": 0.97, "is_final": true, "language": "en"}
            ],
            "final_audio_proc_ms": 760,
            "total_audio_proc_ms": 880
        }"#;

    let events = parse_soniox_frame(raw).expect("valid json frame");
    assert_eq!(events.len(), 2);
    match &events[0] {
        TranscriptEvent::Final { text, language } => {
            assert_eq!(text, "Hello");
            assert_eq!(language.as_deref(), Some("en"));
        }
        _ => panic!("expected Final event"),
    }
    match &events[1] {
        TranscriptEvent::Partial { text } => {
            assert_eq!(text, "");
        }
        _ => panic!("expected Partial event"),
    }
}

#[test]
fn parse_finished_frame() {
    let raw = r#"{"tokens": [], "finished": true}"#;
    let events = parse_soniox_frame(raw).expect("valid finished frame");
    assert_eq!(events.len(), 1);
    assert!(matches!(events[0], TranscriptEvent::Finished));
}

#[test]
fn parse_error_frame() {
    let raw = r#"{
            "tokens": [],
            "error_code": 403,
            "error_type": "permission_denied",
            "error_message": "Invalid credentials",
            "request_id": "req-1"
        }"#;

    let events = parse_soniox_frame(raw).expect("parsed error frame");
    assert_eq!(events.len(), 1);
    match &events[0] {
        TranscriptEvent::ProtocolError(err) => {
            assert_eq!(
                err,
                "Streaming error from Soniox (permission_denied): Invalid credentials. Request ID: req-1."
            );
        }
        _ => panic!("expected ProtocolError event"),
    }
}

#[test]
fn end_of_audio_is_an_empty_text_frame_not_an_empty_binary_chunk() {
    let backend = SonioxBackend;
    let seq = backend.finish_sequence();
    assert_eq!(seq.len(), 2);
    assert_eq!(
        seq[0],
        Message::Text(r#"{"type":"finalize"}"#.to_string().into())
    );
    assert_eq!(seq[1], Message::Text(String::new().into()));
    assert!(!seq.iter().any(|m| matches!(m, Message::Binary(_))));

    let src = include_str!("../soniox.rs");
    let fn_src = src
        .split("fn finish_sequence")
        .nth(1)
        .expect("finish_sequence exists")
        .split("fn keepalive")
        .next()
        .expect("bounded by keepalive");
    assert!(
        fn_src.contains("Message::Text(String::new().into())"),
        "the end-of-audio signal must be an empty TEXT frame (ws.send(\"\"))"
    );
    assert!(
        fn_src.contains(r#"{"type":"finalize"}"#),
        "pending tokens must be forced final before end-of-audio (F9-03)"
    );
    assert!(
        !fn_src.contains("Message::Binary"),
        "an empty BINARY frame is a zero-byte audio chunk — the server ignores it"
    );
}

fn header_cfg(base_url: &str) -> SttStreamConfig {
    SttStreamConfig {
        provider: "soniox".into(),
        api_key: zeroize::Zeroizing::new("sx-SECRET-KEY".into()),
        model: "stt-rt-v5".into(),
        endpoint_profile: EndpointProfile::Dictation,
        base_url: base_url.into(),
        language: "auto".into(),
        vocabulary: Vec::new(),
    }
}

/// SX-01: from 2027-01-15 Soniox refuses a connection whose key arrives only
/// as `api_key` in the start message. The key goes in the Authorization
/// header; no subprotocol is offered (header and protocol together is a 400).
#[tokio::test]
async fn the_key_goes_in_the_authorization_header_sx_01() {
    use std::sync::{Arc, Mutex};
    use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new((String::new(), None::<String>)));
    let seen_srv = seen.clone();
    tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        #[allow(clippy::result_large_err)] // the callback type is tungstenite's
        let callback = move |req: &Request, resp: Response| {
            let header = |name: &str| {
                req.headers()
                    .get(name)
                    .map(|v| v.to_str().unwrap().to_string())
            };
            *seen_srv.lock().unwrap() = (
                header("Authorization").unwrap_or_default(),
                header("Sec-WebSocket-Protocol"),
            );
            Ok(resp)
        };
        let _ws = tokio_tungstenite::accept_hdr_async(tcp, callback)
            .await
            .unwrap();
    });
    let cfg = header_cfg(&format!("ws://{addr}"));
    SonioxBackend.connect(&cfg).await.expect("connects");
    let (auth, protocol) = seen.lock().unwrap().clone();
    assert_eq!(auth, "Bearer sx-SECRET-KEY");
    assert_eq!(protocol, None, "no subprotocol next to the header");
}

#[test]
fn the_start_message_carries_no_key_sx_01() {
    let cfg = header_cfg("");
    let messages = SonioxBackend.start_messages(&cfg);
    let Message::Text(text) = &messages[0] else {
        panic!("the start message is text");
    };
    let json: serde_json::Value = serde_json::from_str(text).unwrap();
    assert!(json.get("api_key").is_none(), "{json}");
    assert!(!text.contains("sx-SECRET-KEY"));
    assert_eq!(json["model"], "stt-rt-v5");
}

/// Replaces the HSA-006 call-count pin: a failed connect names Soniox, stays
/// within the 200-byte cap, and never carries the key, URL credentials or query.
#[tokio::test]
async fn a_connect_error_is_short_and_carries_no_secret() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let long_path = "p".repeat(400);
    let cfg = header_cfg(&format!(
        "ws://user:pw-SECRET@127.0.0.1:{port}/{long_path}?token=q-SECRET"
    ));
    let Err(err) = SonioxBackend.connect(&cfg).await else {
        panic!("nothing listens on the port");
    };
    assert!(err.contains("Soniox"), "{err}");
    assert!(
        err.len() <= 203,
        "200 bytes plus \"...\": {} bytes",
        err.len()
    );
    assert!(!err.contains("SECRET"), "{err}");
}

/// X-7: Soniox's documented error types say what went wrong, with its own
/// message and the request ID for support.
#[test]
fn soniox_error_types_name_the_cause_x_7() {
    let frame = |ty: &str| {
        format!(
            r#"{{"tokens":[],"error_code":400,"error_type":"{ty}","error_message":"detail here","request_id":"r-9"}}"#
        )
    };
    for (ty, needle) in [
        ("unauthenticated", "rejected the API key"),
        (
            "organization_balance_exhausted",
            crate::ai::NO_CREDIT_NEEDLE,
        ),
        (
            "organization_monthly_budget_exhausted",
            crate::ai::NO_CREDIT_NEEDLE,
        ),
        (
            "project_monthly_budget_exhausted",
            crate::ai::NO_CREDIT_NEEDLE,
        ),
        ("invalid_request", "technical terms"),
        ("model_not_available", "model is not available"),
        ("limit_exceeded", "usage limit"),
        ("max_concurrent_connections_reached", "usage limit"),
    ] {
        let events = parse_soniox_frame(&frame(ty)).expect("parsed");
        let TranscriptEvent::ProtocolError(err) = &events[0] else {
            panic!("{ty}: expected a protocol error");
        };
        assert!(err.contains(needle), "{ty}: {err}");
        assert!(err.contains(ty), "{ty}: {err}");
        assert!(err.contains("r-9"), "{ty}: {err}");
        assert!(err.len() <= 203, "{ty}: {err}");
    }
}

/// SX-03: a regional REST base (EU, Japan, India) streams to the same
/// region's WebSocket host, and a bare `stt-rt` host gets the documented path.
#[test]
fn regional_bases_reach_the_regional_socket_sx_03() {
    for region in ["eu", "jp", "in"] {
        let socket = format!("wss://stt-rt.{region}.soniox.com/transcribe-websocket");
        assert_eq!(
            soniox_connect_url(&format!("https://api.{region}.soniox.com/v1")),
            socket
        );
        assert_eq!(
            soniox_connect_url(&format!("https://api.{region}.soniox.com")),
            socket
        );
        assert_eq!(
            soniox_connect_url(&format!("wss://stt-rt.{region}.soniox.com")),
            socket
        );
        assert_eq!(
            soniox_connect_url(&format!("wss://stt-rt.{region}.soniox.com/")),
            socket
        );
    }
    assert_eq!(
        soniox_connect_url("wss://stt-rt.soniox.com"),
        SONIOX_WS_ENDPOINT
    );
    // An explicit path on the streaming host is kept.
    assert_eq!(
        soniox_connect_url("wss://stt-rt.eu.soniox.com/other"),
        "wss://stt-rt.eu.soniox.com/other"
    );
    // A look-alike host is not a Soniox region.
    assert_eq!(
        soniox_connect_url("https://api.eu.soniox.com.evil.test"),
        "wss://api.eu.soniox.com.evil.test"
    );
}

#[test]
fn regional_soniox_hosts_need_no_confirmation_sx_03() {
    for region in ["eu", "jp", "in"] {
        for prefix in ["api", "stt-rt"] {
            let host = format!("{prefix}.{region}.soniox.com");
            assert!(
                crate::config::KNOWN_PROVIDER_HOSTS.contains(&host.as_str()),
                "{host}"
            );
        }
    }
}
