use super::*;

#[test]
fn streaming_registry_contains_soniox_deepgram_and_openai_rt_at_p4() {
    assert!(streaming_backend("soniox").is_some());
    assert_eq!(streaming_backend("soniox").unwrap().id(), "soniox");
    assert!(streaming_backend("deepgram").is_some());
    assert_eq!(streaming_backend("deepgram").unwrap().id(), "deepgram");
    assert!(streaming_backend("openai-realtime").is_some());
    assert_eq!(
        streaming_backend("openai-realtime").unwrap().id(),
        "openai-realtime"
    );
    assert_eq!(streaming_backend("elevenlabs").unwrap().id(), "elevenlabs");
    assert_eq!(streaming_backend("assemblyai").unwrap().id(), "assemblyai");
    assert_eq!(
        streaming_backend("speechmatics").unwrap().id(),
        "speechmatics"
    );
    assert!(streaming_backend("groq").is_none());
    assert!(streaming_backend("unknown").is_none());
}

#[test]
fn resample_pcm16_empty_and_identity() {
    assert_eq!(resample_pcm16(&[], 16000, 24000), Vec::<u8>::new());
    let original = vec![0x10, 0x00, 0x20, 0x00];
    assert_eq!(resample_pcm16(&original, 16000, 16000), original);
    assert_eq!(resample_pcm16(&original, 0, 24000), original);
    assert_eq!(resample_pcm16(&original, 16000, 0), original);
}

#[test]
fn a_one_byte_chunk_resamples_to_nothing_and_leaves_state_untouched_fs_110() {
    // FS-110: the audit's "slice underflow panic" claim was refuted (the
    // n_in == 0 guard returns before the tail slice is reachable), but
    // nothing tested the boundary. A lone byte carries no sample: the
    // output must be empty and the carried prev_tail from the PREVIOUS
    // chunk must survive untouched, or the next chunk's boundary
    // interpolation interpolates against garbage.
    let (_, state) = resample_pcm16_continuing(
        &[0x11, 0x22, 0x33, 0x44],
        16000,
        24000,
        ResampleState::default(),
    );
    let last_sample = state.prev_tail().expect("a full chunk sets prev_tail");

    let (out, next) = resample_pcm16_continuing(&[0xAB], 16000, 24000, state);
    assert!(
        out.is_empty(),
        "a lone byte is no sample; it must produce nothing"
    );
    assert_eq!(
        next.prev_tail(),
        Some(last_sample),
        "the carried state must pass through untouched"
    );
}

#[test]
fn an_odd_trailing_byte_does_not_corrupt_the_carried_tail_sample_fs_110() {
    // FS-110: odd-length input can only arrive malformed (real PCM16
    // chunks are whole-sample aligned). prev_tail must be the last WHOLE
    // sample -- reading the literal last two bytes straddles the orphan
    // byte and fed a garbage sample into the next chunk's interpolation.
    let pcm = [0x34, 0x12, 0x78];
    let (out, state) = resample_pcm16_continuing(&pcm, 16000, 24000, ResampleState::default());
    assert!(!out.is_empty());
    assert_eq!(
        state.prev_tail(),
        Some(0x1234),
        "prev_tail is the last whole sample, not the straddled last two bytes"
    );
}

#[test]
fn sustained_chunk_queue_drops_kill_the_session_instead_of_flooding() {
    // HC-FRZ (field 2026-09-26): a renderer-side runaway pushed ~3,800
    // stt_stream_chunk calls per second into a full queue; every call
    // was dropped with its own warn line and the storm saturated the
    // whole machine for minutes. Sustained drops must trip a breaker
    // that errors the session (the JS failure path then ends the take),
    // a successful send must reset the streak, and the warn must be
    // rate-limited rather than per-call.
    let breaker = ChunkDropBreaker::default();
    for i in 0..ChunkDropBreaker::LIMIT - 1 {
        assert!(
            breaker.record_drop().is_none(),
            "drop {i} must not kill yet"
        );
    }
    let err = breaker
        .record_drop()
        .expect("the LIMITth consecutive drop kills the session");
    assert!(err.contains("stopped accepting audio"));
    breaker.record_send();
    assert!(
        breaker.record_drop().is_none(),
        "a successful send resets the streak"
    );

    let src = super::MODULE_SOURCE;
    let prod = src.split("#[cfg(test)]").next().unwrap_or("");
    assert!(
        prod.contains("CHUNK_DROPS.record_send()"),
        "the success arm resets the breaker"
    );
    assert!(
        prod.contains("CHUNK_DROPS.record_drop()"),
        "the queue-full arm consults the breaker"
    );
}

#[test]
fn two_consecutive_keepalive_send_failures_kill_the_session() {
    // FS-706: the trip/reset contract lived as an inline u32 in the
    // select loop. One failed send may be transient backpressure; a
    // second one (>= KEEPALIVE_INTERVAL later) proves the socket is gone
    // and must end the session through the degraded-delivery path, and a
    // successful send must reset the streak.
    let mut breaker = KeepaliveBreaker::default();
    assert!(
        breaker.record_failure("soniox").is_none(),
        "one failed send may be transient; the session stays alive"
    );
    let reason = breaker
        .record_failure("soniox")
        .expect("a second consecutive failure kills the session");
    assert!(reason.contains("keepalive send failed"));
    breaker.record_send();
    assert!(
        breaker.record_failure("soniox").is_none(),
        "a successful send resets the streak"
    );

    let src = super::MODULE_SOURCE;
    let prod = src.split("#[cfg(test)]").next().unwrap_or("");
    assert!(
        prod.contains("keepalive_breaker.record_failure(backend.id())"),
        "the keepalive arm must consult the breaker with the backend id"
    );
    assert!(
        prod.contains("keepalive_breaker.record_send()"),
        "a healthy keepalive arm resets the breaker"
    );
    assert!(
        !prod.contains("keepalive_send_failures"),
        "the inline counter must not survive beside the breaker"
    );
}

#[test]
fn chunked_resampling_matches_the_one_shot_resample() {
    // Hostile C2: the streaming loop resamples each Chunk independently,
    // so the last output sample of every batch was a zero-order hold of
    // the final input sample instead of the interpolation against the
    // next batch's first sample — a periodic discontinuity fed to the
    // STT model at every batch boundary. The continuing form threads the
    // boundary state so the concatenation of per-chunk outputs is
    // byte-identical to the one-shot resample (all but the final
    // deferred sample, which only the one-shot's end-of-input clamp can
    // produce).
    let mut input = Vec::new();
    for i in 0..8192u32 {
        let v = (i as f32 * 0.28).sin() * 20000.0;
        input.extend_from_slice(&(v as i16).to_le_bytes());
    }
    let one_shot = resample_pcm16(&input, 16000, 24000);
    assert!(!one_shot.is_empty());

    let mut state = ResampleState::default();
    let mut joined = Vec::new();
    for chunk in input.chunks(2 * 333) {
        let (bytes, next) = resample_pcm16_continuing(chunk, 16000, 24000, state);
        joined.extend_from_slice(&bytes);
        state = next;
    }
    assert_eq!(one_shot.len() - joined.len(), 2);
    assert_eq!(
            joined,
            one_shot[..one_shot.len() - 2],
            "per-chunk resampling must be sample-exact against the one-shot resample at every batch boundary"
        );

    let (bytes, state) =
        resample_pcm16_continuing(&input[..2 * 100], 16000, 24000, ResampleState::default());
    assert!(!bytes.is_empty());
    let last_in = i16::from_le_bytes([input[198], input[199]]);
    assert_eq!(state.prev_tail(), Some(last_in));
}

#[test]
fn resample_pcm16_16k_to_24k_step_signal() {
    // Step signal: 4 samples of 0, then 4 samples of 10000
    let mut in_bytes = Vec::new();
    for _ in 0..4 {
        in_bytes.extend_from_slice(&0i16.to_le_bytes());
    }
    for _ in 0..4 {
        in_bytes.extend_from_slice(&10000i16.to_le_bytes());
    }

    let out_bytes = resample_pcm16(&in_bytes, 16000, 24000);
    let out_samples = out_bytes.len() / 2;
    // 8 * 3 / 2 = 12 samples
    assert_eq!(out_samples, 12);

    let mut out_i16 = Vec::new();
    for chunk in out_bytes.chunks_exact(2) {
        out_i16.push(i16::from_le_bytes([chunk[0], chunk[1]]));
    }

    // Starts at 0
    assert_eq!(out_i16[0], 0);
    // Ends at 10000
    assert_eq!(out_i16[out_samples - 1], 10000);
    // All intermediate values are monotonic and bounded
    for &val in &out_i16 {
        assert!((0..=10000).contains(&val));
    }
}

#[test]
fn resample_pcm16_16k_to_24k_chirp_signal() {
    // 1600 samples (0.1s at 16kHz) of a 440Hz sine wave
    let n_in = 1600;
    let mut in_bytes = Vec::with_capacity(n_in * 2);
    for i in 0..n_in {
        let t = i as f64 / 16000.0;
        let val = (t * 440.0 * 2.0 * std::f64::consts::PI).sin() * 20000.0;
        let sample = val.round().clamp(i16::MIN as f64, i16::MAX as f64) as i16;
        in_bytes.extend_from_slice(&sample.to_le_bytes());
    }

    let out_bytes = resample_pcm16(&in_bytes, 16000, 24000);
    let out_samples = out_bytes.len() / 2;
    // 1600 * 24000 / 16000 = 2400 samples
    assert_eq!(out_samples, 2400);

    // Verify peak stays within reasonable range (no clipping wrap-around)
    for chunk in out_bytes.chunks_exact(2) {
        let sample = i16::from_le_bytes([chunk[0], chunk[1]]);
        assert!(sample.abs() <= 20050);
    }
}

#[test]
fn live_profile_uses_the_official_lower_latency_values() {
    let handshake = soniox::SonioxHandshake::with_profile("stt-rt-v5", EndpointProfile::Live);
    let json_val = serde_json::to_value(&handshake).expect("serialization works");
    assert_eq!(json_val["endpoint_latency_adjustment_level"], 2);
    assert_eq!(json_val["endpoint_sensitivity"], 0.3);
    assert_eq!(json_val["max_endpoint_delay_ms"], 1500);
    assert_eq!(EndpointProfile::from_config("LIVE"), EndpointProfile::Live);
    assert_eq!(
        EndpointProfile::from_config("anything-else"),
        EndpointProfile::Dictation
    );
}

#[test]
fn text_assembly_and_ordering() {
    let mut assembler = TranscriptAssembler::new();

    assembler.set_hypothesis("Hello");
    assert_eq!(assembler.current_partial_view(), "Hello");

    assembler.push_final("Hello", Some("en".to_string()));
    assembler.set_hypothesis(" world");
    assert_eq!(assembler.current_partial_view(), "Hello world");
    assert_eq!(assembler.assemble_final_text(), "Hello");

    assembler.push_final(" world", None);
    assembler.set_hypothesis("");
    assert_eq!(assembler.current_partial_view(), "Hello world");
    assert_eq!(assembler.assemble_final_text(), "Hello world");
    assert_eq!(assembler.detected_language.as_deref(), Some("en"));
}

/// Field bug 2026-10-16: the live view kept the FIRST 4000 characters, so a
/// long take stopped sending partials; the pill froze and the silence
/// auto-stop (counted from the last partial) cut a user still talking.
#[test]
fn partial_view_keeps_moving_past_its_cap() {
    let mut assembler = TranscriptAssembler::new();
    assembler.push_final(&"a".repeat(4000), None);
    assembler.set_hypothesis(" new words");
    let view = assembler.current_partial_view();
    assert!(
        view.ends_with(" new words"),
        "the view shows the latest words"
    );
    assert_eq!(view.chars().count(), 4000);
    assembler.set_hypothesis(" newer words");
    assert_ne!(
        assembler.current_partial_view(),
        view,
        "a later partial changes the view"
    );
}

#[test]
fn a_failed_stream_finish_is_logged_as_a_failure_with_its_reason() {
    let failed: Result<StreamOutput, String> = Err("soniox WebSocket closed unexpectedly.".into());
    let (level, line) = stream_finish_log_line(&failed);
    assert_eq!(level, crate::log::Level::Warn);
    assert!(
        !line.contains(" ok "),
        "a failure must not read as ok: {line}"
    );
    assert!(line.contains("failed"), "{line}");
    assert!(
        line.contains("soniox WebSocket closed unexpectedly."),
        "the reason is named: {line}"
    );
}

#[test]
fn a_failed_stream_finish_reason_is_bounded_for_the_log() {
    let failed: Result<StreamOutput, String> = Err(format!("bad\nline {}", "x".repeat(500)));
    let (_, line) = stream_finish_log_line(&failed);
    assert!(!line.contains('\n'), "control characters are stripped");
    assert!(
        line.len() < 300,
        "the provider detail is capped: {} bytes",
        line.len()
    );
}

#[test]
fn a_finished_stream_still_logs_ok_with_its_length() {
    let ok: Result<StreamOutput, String> = Ok(StreamOutput {
        text: "hello".into(),
        language: None,
        degraded: None,
    });
    let (level, line) = stream_finish_log_line(&ok);
    assert_eq!(level, crate::log::Level::Info);
    assert_eq!(line, "stt stream finish: ok chars=5");
}

#[test]
fn a_take_the_post_processing_refused_is_logged_with_its_reason() {
    let refused: Result<VoiceResult, String> =
        Err("Couldn't hear that clearly, please try again.".into());
    let line = stream_refused_log_line(&refused).expect("a refused take is logged");
    assert!(line.contains("refused"), "{line}");
    assert!(line.contains("Couldn't hear that clearly"), "{line}");
    let delivered: Result<VoiceResult, String> = Ok(VoiceResult {
        transcript: "hi".into(),
        processed: None,
        language: None,
        mode: "asis".into(),
    });
    assert_eq!(stream_refused_log_line(&delivered), None);
}

#[test]
fn a_cancelled_running_session_leaves_a_log_line() {
    // The renderer's cancel line is rate limited (WebLogRate) and can be
    // dropped; the backend line is the record that the session really ended.
    let src = super::MODULE_SOURCE;
    let some_arm = src
        .split("async fn cancel_requested_session")
        .nth(1)
        .expect("cancel_requested_session exists")
        .split("None => {")
        .next()
        .expect("bounded by the None arm");
    assert!(
        some_arm.contains("stt_stream_cancel: session {id} cancelled"),
        "a cancel that ends a running session must be logged"
    );
}

#[test]
fn non_final_tokens_are_replaced_not_appended() {
    let mut assembler = TranscriptAssembler::new();

    assembler.set_hypothesis("Hello");
    assert_eq!(assembler.current_partial_view(), "Hello");

    assembler.set_hypothesis("Hellowor");
    assert_eq!(assembler.current_partial_view(), "Hellowor");

    assembler.push_final("Hello world", Some("en".to_string()));
    assembler.set_hypothesis("");
    assert_eq!(assembler.current_partial_view(), "Hello world");
    assert_eq!(assembler.assemble_final_text(), "Hello world");
}

#[test]
fn endpoint_end_tokens_never_reach_the_text() {
    let mut assembler = TranscriptAssembler::new();
    assembler.set_hypothesis("hello");
    assert_eq!(assembler.current_partial_view(), "hello");

    assembler.push_final("hello", None);
    assembler.set_hypothesis(" world");
    assert_eq!(assembler.current_partial_view(), "hello world");
    assert_eq!(assembler.assemble_final_text(), "hello");

    assembler.push_final(" world", None);
    assembler.set_hypothesis("");
    assert_eq!(assembler.assemble_final_text(), "hello world");

    assembler.push_final(" and friends", None);
    assert_eq!(assembler.assemble_finish_text(), "hello world and friends");
    assert_eq!(assembler.current_partial_view(), "hello world and friends");
    assert!(!soniox::is_protocol_marker("hello"));
    assert!(!soniox::is_protocol_marker("<b>"));
}

#[test]
fn tokens_concat_without_invented_spaces() {
    let mut assembler = TranscriptAssembler::new();
    assembler.push_final("Ever", None);
    assembler.push_final("y", None);
    assembler.push_final("on", None);
    assembler.push_final("e", None);
    assembler.push_final(" ", None);
    assembler.push_final("how", None);
    assert_eq!(assembler.current_partial_view(), "Everyone how");
    assert_eq!(assembler.assemble_final_text(), "Everyone how");
}

#[test]
fn finish_text_is_not_capped_at_4000_chars() {
    // F16-07: delivered finish text must not silently truncate at 4 000 chars.
    // The partial-view cap stays (partial previews are still UX, not delivery),
    // but assemble_finish_text returns the full raw concatenation.
    let mut assembler = TranscriptAssembler::new();
    let long_word = "a".repeat(5000);
    assembler.push_final(&long_word, None);
    // partial view is still capped (used for live preview UX)
    assert_eq!(assembler.current_partial_view().chars().count(), 4000);
    // but finish text is NOT capped
    assert_eq!(assembler.assemble_finish_text().chars().count(), 5000);
}

#[test]
fn a_streaming_take_is_refused_only_when_empty_m19() {
    assert!(usable_stream_text("   ").is_err());
    assert!(usable_stream_text("").is_err());
    // No phrase is filtered: a take that is only "Thank you." is delivered.
    for said in ["Thank you.", "Thank you so much", "See you next time."] {
        assert_eq!(
            usable_stream_text(&format!(" {said} ")).as_deref(),
            Ok(said)
        );
    }
}

#[tokio::test]
async fn state_machine_single_session_and_cleared_on_cancel() {
    let hub = StreamHub::new();
    assert!(!hub.is_active());

    let id = hub.reserve().expect("first reserve succeeds");
    assert!(hub.is_active());

    let (cmd_tx, _cmd_rx) = mpsc::channel(1);
    let (_finish_tx, finish_rx) = oneshot::channel();
    let task_handle = tauri::async_runtime::spawn(async {});

    let session = StreamSession {
        id,
        cmd_tx,
        chunk_budget: ChunkByteBudget::default(),
        pending_rx: Mutex::new(None),
        finish_rx: Mutex::new(Some(finish_rx)),
        assembler: Arc::new(Mutex::new(TranscriptAssembler::new())),
        task_handle,
    };

    hub.complete_reserve(id, session)
        .expect("complete reserve succeeds");
    assert!(hub.is_active());

    let taken = hub.take_session();
    assert!(taken.is_some());
    assert!(!hub.is_active());

    let taken_again = hub.take_session();
    assert!(taken_again.is_none());
}

#[tokio::test]
async fn reserve_twice_rejects_the_second() {
    let hub = StreamHub::new();
    let id1 = hub.reserve().expect("first reserve succeeds");
    assert!(id1 > 0);
    assert!(hub.is_active());

    let err = hub.reserve().expect_err("second reserve must fail");
    assert_eq!(err, "A stream is already active.");
}

#[tokio::test]
async fn reserve_replaces_a_dead_session_whose_channel_is_closed() {
    let hub = StreamHub::new();
    let id = hub.reserve().expect("first reserve succeeds");
    drop(hub.take_pending_rx(id));

    let id2 = hub.reserve().expect("a dead slot must be reusable");
    assert_ne!(id, id2, "the reap must hand out a fresh session id");
    assert!(hub.is_active());
}

#[tokio::test]
async fn complete_reserve_with_stale_id_fails_and_keeps_current() {
    let hub = StreamHub::new();
    let id = hub.reserve().expect("reserve succeeds");

    let (cmd_tx, _cmd_rx) = mpsc::channel(1);
    let (_finish_tx, finish_rx) = oneshot::channel();
    let task_handle = tauri::async_runtime::spawn(async {});

    let session = StreamSession {
        id,
        cmd_tx,
        chunk_budget: ChunkByteBudget::default(),
        pending_rx: Mutex::new(None),
        finish_rx: Mutex::new(Some(finish_rx)),
        assembler: Arc::new(Mutex::new(TranscriptAssembler::new())),
        task_handle,
    };

    let stale_id = id + 999;
    let err = hub
        .complete_reserve(stale_id, session)
        .expect_err("stale id must fail");
    assert_eq!(err, "Stream was cancelled during start.");
    assert!(hub.is_active());
}

#[tokio::test]
async fn abort_reserve_removes_only_its_own_id() {
    let hub = StreamHub::new();
    let id = hub.reserve().expect("reserve succeeds");

    hub.abort_reserve(id + 100);
    assert!(hub.is_active());

    hub.abort_reserve(id);
    assert!(!hub.is_active());
}

#[tokio::test]
async fn reserved_session_absorbs_chunks_until_the_loop_takes_over() {
    let hub = StreamHub::new();
    let id = hub.reserve().expect("reserve succeeds");

    let tx = hub
        .chunk_sender()
        .expect("sender")
        .expect("session present");
    tx.try_send(StreamCmd::Chunk(vec![1, 2, 3]))
        .expect("queued");

    let mut queued = hub.take_pending_rx(id).expect("pending rx handed over");
    match queued.recv().await {
        Some(StreamCmd::Chunk(bytes)) => assert_eq!(bytes, vec![1, 2, 3]),
        other => panic!("expected the queued chunk, got present={}", other.is_some()),
    }
    assert!(hub.take_pending_rx(id).is_none(), "second take is empty");
}

#[tokio::test]
async fn the_connect_window_buffer_holds_a_long_connect_worth_of_chunks() {
    // FS-101: real audio batch-flushes ~5 sends/s, so a 32-slot buffer
    // covers only 6.4 s of connect window before chunks silently drop
    // (the opening words on a slow connect). 256 slots cover ~51 s --
    // past any connect flow -- while a renderer flood still hits Full
    // and the HC-FRZ drop breaker, so a runaway stays bounded.
    let hub = StreamHub::new();
    let id = hub.reserve().expect("reserve succeeds");
    let tx = hub
        .chunk_sender()
        .expect("sender")
        .expect("session present");
    for i in 0..200u16 {
        tx.try_send(StreamCmd::Chunk(vec![i as u8, 0]))
            .expect("every connect-window chunk must be buffered, not dropped");
    }

    let mut queued = hub.take_pending_rx(id).expect("pending rx handed over");
    let mut delivered = 0u16;
    while let Ok(StreamCmd::Chunk(bytes)) = queued.try_recv() {
        assert_eq!(bytes, vec![delivered as u8, 0], "FIFO order preserved");
        delivered += 1;
    }
    assert_eq!(delivered, 200, "all connect-window chunks reach the loop");
}

#[tokio::test]
async fn take_pending_rx_rejects_a_stale_id() {
    let hub = StreamHub::new();
    let _id = hub.reserve().expect("reserve succeeds");
    assert!(hub.take_pending_rx(999).is_none());
}

#[test]
fn cumulative_size_cap_string_matches_voice_rs() {
    let expected_msg = "Recording is too large (over 25 MB).";
    assert_eq!(
        format!(
            "Recording is too large (over {} MB).",
            MAX_AUDIO_BYTES / (1024 * 1024)
        ),
        expected_msg
    );
}

#[test]
fn stream_finish_emits_transcription_completed_via_the_shared_helper() {
    let src = super::MODULE_SOURCE;
    let fn_src = src
        .split("pub async fn finish_and_post_process")
        .nth(1)
        .expect("finish_and_post_process exists")
        .split("pub async fn stt_stream_start")
        .next()
        .expect("function is bounded by stt_stream_start");
    assert!(
        fn_src.contains("voice::emit_transcription_completed"),
        "finish_and_post_process must call voice::emit_transcription_completed \
             so Overview recents and the tray Copy-last item update after a stream take"
    );
    assert!(
        !fn_src.contains("tamtama://transcription-completed"),
        "must reuse the helper; a second raw emit of the same event double-delivers \
             to EventTarget::Any listeners (documented on emit_transcription_completed)"
    );
    // Feature B (6.6): a vocabulary echo is held, but still saved as a recent
    // through the same helper, so there are two emits; each follows the
    // VoiceResult it emits, and both follow the empty-transcript check.
    let empty_check = fn_src.find("usable_stream_text(").expect("empty check");
    let mut rest = fn_src;
    let mut emits = 0;
    while let Some(at) = rest.find("voice::emit_transcription_completed") {
        let before = &rest[..at];
        assert!(
            before.rfind("VoiceResult {").is_some(),
            "emit only after VoiceResult is built (never on the empty-transcript Err path)"
        );
        assert!(fn_src.len() - rest.len() + at > empty_check);
        emits += 1;
        rest = &rest[at + 1..];
    }
    assert_eq!(emits, 2);
}

#[test]
fn stt_stream_finish_awaits_with_a_timeout() {
    let src = super::MODULE_SOURCE;
    let fn_src = src
        .split("pub async fn stt_stream_finish")
        .nth(1)
        .expect("stt_stream_finish exists")
        .split("pub async fn stt_stream_cancel")
        .next()
        .expect("bounded by cancel");
    assert!(
        fn_src.contains("tokio::time::timeout"),
        "rx.await must be bounded so a silent TCP drop cannot hang the pill"
    );
    assert!(
        fn_src.contains("task_handle.abort()"),
        "timeout must abort the wedged loop"
    );
}

#[test]
fn stt_stream_cancel_delegates_to_the_graceful_helper() {
    let src = super::MODULE_SOURCE;
    let fn_src = src
        .split("#[tauri::command(async)]\npub async fn stt_stream_cancel")
        .nth(1)
        .expect("stt_stream_cancel exists")
        .split("#[cfg(test)]")
        .next()
        .expect("bounded by the test module");
    assert!(
        fn_src.contains("cancel_session_gracefully(session, CANCEL_GRACE_TIMEOUT)"),
        "the command must run the graceful path, not its own inline abort"
    );
    assert!(
        !fn_src.contains("session.task_handle.abort()"),
        "an unconditional abort after the send kills the graceful close arm \
             it just queued — abort belongs to the helper's failure arms only"
    );
}

#[tokio::test]
async fn cancel_session_gracefully_lets_the_loop_close_on_its_own() {
    let (cmd_tx, mut cmd_rx) = mpsc::channel::<StreamCmd>(1);
    let (_finish_tx, finish_rx) = oneshot::channel();
    let closed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let closed_flag = Arc::clone(&closed);
    let task_handle = tauri::async_runtime::spawn(async move {
        // The loop's Cancel arm: observe the command, close, exit.
        while let Some(cmd) = cmd_rx.recv().await {
            if matches!(cmd, StreamCmd::Cancel) {
                break;
            }
        }
        closed_flag.store(true, std::sync::atomic::Ordering::SeqCst);
    });
    let session = StreamSession {
        id: 1,
        cmd_tx,
        chunk_budget: ChunkByteBudget::default(),
        pending_rx: Mutex::new(None),
        finish_rx: Mutex::new(Some(finish_rx)),
        assembler: Arc::new(Mutex::new(TranscriptAssembler::new())),
        task_handle,
    };

    let started = std::time::Instant::now();
    cancel_session_gracefully(session, Duration::from_secs(2)).await;

    assert!(
        closed.load(std::sync::atomic::Ordering::SeqCst),
        "the loop must reach its own close path, not be aborted under it"
    );
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "a responsive loop must not burn the whole grace window"
    );
}

#[tokio::test]
async fn cancel_session_gracefully_aborts_a_loop_that_never_closes() {
    let (cmd_tx, _cmd_rx) = mpsc::channel::<StreamCmd>(1);
    let (_finish_tx, finish_rx) = oneshot::channel();
    let task_handle = tauri::async_runtime::spawn(async {
        futures_util::future::pending::<()>().await;
    });
    let session = StreamSession {
        id: 1,
        cmd_tx,
        chunk_budget: ChunkByteBudget::default(),
        pending_rx: Mutex::new(None),
        finish_rx: Mutex::new(Some(finish_rx)),
        assembler: Arc::new(Mutex::new(TranscriptAssembler::new())),
        task_handle,
    };

    let grace = Duration::from_millis(200);
    let started = std::time::Instant::now();
    cancel_session_gracefully(session, grace).await;

    assert!(
        started.elapsed() >= grace,
        "a wedged loop must cost exactly the grace window, then be aborted"
    );
}

#[tokio::test]
async fn send_cmd_bounded_returns_promptly_when_the_channel_is_full() {
    let (tx, mut rx) = mpsc::channel::<StreamCmd>(32);
    for i in 0..32 {
        tx.try_send(StreamCmd::Chunk(vec![i as u8]))
            .expect("fill the queue");
    }
    let started = std::time::Instant::now();
    let queued = send_cmd_bounded(&tx, StreamCmd::Finish).await;
    assert!(!queued, "the queue is full; the command cannot be queued");
    assert!(
        started.elapsed() < CMD_SEND_TIMEOUT + std::time::Duration::from_secs(2),
        "must not park on the full channel (elapsed {:?})",
        started.elapsed()
    );
    assert!(
        matches!(rx.try_recv(), Ok(StreamCmd::Chunk(_))),
        "queued chunks stay intact"
    );
}

#[test]
fn finish_and_cancel_send_their_commands_through_the_bounded_helper() {
    let src = super::MODULE_SOURCE;
    let finish = src
        .split("pub async fn stt_stream_finish")
        .nth(1)
        .expect("finish exists")
        .split("pub async fn stt_stream_cancel")
        .next()
        .expect("bounded by cancel");
    let cancel = src
        .split("pub async fn cancel_session_gracefully")
        .nth(1)
        .expect("graceful cancel helper exists")
        .split("pub async fn stt_stream_cancel")
        .next()
        .expect("bounded by the command");
    assert!(
        finish.contains("send_cmd_bounded(&session.cmd_tx, StreamCmd::Finish)"),
        "finish must queue its command through the bounded helper"
    );
    assert!(
        cancel.contains("send_cmd_bounded(&session.cmd_tx, StreamCmd::Cancel)"),
        "cancel must queue its command through the bounded helper"
    );
}

#[test]
fn assemble_finish_text_adopts_the_partial_when_no_finals_exist() {
    let mut assembler = TranscriptAssembler::new();
    assembler.set_hypothesis("Hello world");
    assert_eq!(assembler.current_partial_view(), "Hello world");
    assert_eq!(assembler.assemble_final_text(), "");
    assert_eq!(assembler.assemble_finish_text(), "Hello world");
}

#[test]
fn assemble_finish_text_includes_non_finals_even_when_finals_exist() {
    let mut assembler = TranscriptAssembler::new();
    assembler.push_final("Hello", None);
    assembler.set_hypothesis(" world");
    assert_eq!(assembler.assemble_final_text(), "Hello");
    assert_eq!(assembler.assemble_finish_text(), "Hello world");
    assert_eq!(TranscriptAssembler::new().assemble_finish_text(), "");
}

#[test]
fn finish_drain_is_inbound_aware_and_finish_adopts_the_partial() {
    let src = super::MODULE_SOURCE;
    // Production code only: this test's own text contains the pattern too.
    let prod = src.split("#[cfg(test)]\nmod tests").next().unwrap_or(src);
    assert!(
        prod.contains("FINISH_DRAIN_TOTAL_CAP: Duration = Duration::from_secs(8)"),
        "the drain cap must stay an explicit 8s constant"
    );
    let finish_arm = src
        .split("Some(StreamCmd::Finish) => {")
        .nth(1)
        .expect("finish arm exists")
        .split("Some(StreamCmd::Cancel) | None => {")
        .next()
        .expect("bounded by the cancel arm");
    assert!(
        finish_arm.contains(".reset(tokio::time::Instant::now() + finish_drain_gap)"),
        "the silence gap must reset on transcript-bearing drain frames (FA-07: text only)"
    );
    assert!(
        finish_arm.contains("FINISH_DRAIN_TOTAL_CAP"),
        "the hard cap must gate the drain"
    );
    assert!(
        finish_arm.contains("assemble_finish_text()"),
        "the finish send must use assemble_finish_text"
    );
    assert!(
        !finish_arm.contains("assemble_final_text()"),
        "the finish arm must not fall back to finals-only text"
    );
}

#[test]
fn keepalive_arm_never_resets_the_read_idle_watchdog_f16_04() {
    let src = super::MODULE_SOURCE;
    let arm = src
        .split("_ = &mut keepalive =>")
        .nth(1)
        .expect("keepalive arm exists")
        .split("cmd_opt = cmd_rx.recv() =>")
        .next()
        .expect("bounded by the cmd arm");
    assert!(
        !arm.contains("idle.as_mut()"),
        "the keepalive arm must not reset the read-idle watchdog (F16-04)"
    );
    assert!(arm.contains("keepalive_breaker.record_failure(backend.id())"));
}

#[test]
fn translation_requires_a_detected_language_f16_11() {
    let src = super::MODULE_SOURCE;
    let prod = src.split("#[cfg(test)]").next().unwrap_or("");
    let start = prod.find("let wants_translation =").expect("anchor");
    let end = prod[start..].find(";").expect("end") + start;
    let line = &prod[start..end];
    assert!(
        line.contains("!detected.is_empty()"),
        "F16-11 guard missing: {line}"
    );
}

#[test]
fn transform_failure_degrades_to_verbatim_delivery_f16_12() {
    let src = super::MODULE_SOURCE;
    // Pin the PRODUCTION region only: this test's own body spells the
    // absence patterns out, so a whole-file pin would be self-referential
    // (the negatives could never hold, the positives could never fail).
    let prod = src.split("#[cfg(test)]").next().unwrap_or("");
    assert!(
        prod.contains("stream transform failed"),
        "F16-12 degrade arm missing"
    );
    assert!(
        prod.contains("stream translation failed"),
        "F16-12 translate arm missing"
    );
    assert!(
        !prod.contains("core.ai.translate(&cfg, &text, target).await?"),
        "F16-12: translate still propagates with ?"
    );
    assert!(
        !prod.contains("core.ai.process(&cfg, &text, mode).await?"),
        "F16-12: process still propagates with ?"
    );
}

#[test]
fn ws_arm_resets_idle_only_on_transcript_frames_f16_04b_f16_07() {
    let src = super::MODULE_SOURCE;
    // Production region only (this test's own body mentions the anchor), and
    // the LAST occurrence inside it: the drain loop has its own
    // `ws_msg = ws.next() => {`; the live arm is the later one.
    let prod = src.split("#[cfg(test)]").next().unwrap_or("");
    let start = prod.rfind("ws_msg = ws.next() => {").expect("anchor");
    let arm = &prod[start..];
    let text_marker = "Some(Ok(Message::Text(txt))) => {";
    let text_arm = arm
        .split(text_marker)
        .nth(1)
        .expect("text arm")
        .split("Some(Ok(Message::Binary(")
        .next()
        .expect("the binary arm bounds the text arm");
    // F16-04B: the documented 180 s budget still gates the live arm.
    assert!(
        text_arm.contains("idle.as_mut().reset(tokio::time::Instant::now() + READ_IDLE_TIMEOUT)"),
        "F16-04B: the idle reset must live in the Text arm"
    );
    assert!(
        !text_arm.contains("Duration::from_secs(15)"),
        "F16-04B: 15s reset still present"
    );
    // FA-07: the reset must NOT sit at the arm head, where Binary/ping
    // frames would pass it before the frame is classified.
    let head = &arm[..arm.find(text_marker).expect("arm head")];
    assert!(
        !head.contains("idle.as_mut()"),
        "FA-07: the arm head must not reset the watchdog for unclassified frames"
    );
    // FA-07: Binary frames are budgeted, not free.
    let binary_arm = arm
        .split("Some(Ok(Message::Binary(bytes))) => {")
        .nth(1)
        .expect("binary arm");
    assert!(
        binary_arm.contains("inbound_text_bytes += bytes.len();"),
        "FA-07: binary chatter must count toward the inbound budget"
    );
}

#[test]
fn degraded_output_is_none_with_no_finals_f16_26() {
    let a = TranscriptAssembler::new();
    assert!(a.degraded_output("dead").is_none());
}

#[test]
fn degraded_output_delivers_finals_and_language_f16_26() {
    let mut a = TranscriptAssembler::new();
    a.push_final("hello ", Some("en".to_string()));
    a.set_hypothesis("wor");
    let out = a.degraded_output("dead").expect("finals exist");
    assert_eq!(out.text, "hello wor");
    assert_eq!(out.language.as_deref(), Some("en"));
    assert_eq!(out.degraded.as_deref(), Some("dead"));
}

#[test]
fn stream_death_arms_deliver_the_degraded_output_f16_26() {
    let src = super::MODULE_SOURCE;
    let prod = src.split("#[cfg(test)]").next().unwrap_or("");
    for reason in [
        "WebSocket closed unexpectedly.",
        "WebSocket error: {e}",
        "WebSocket connection lost (keepalive send failed).",
        "streaming timed out (read-idle).",
    ] {
        assert!(
            prod.contains(reason),
            "F16-26: death-arm reason string changed or missing: {reason}"
        );
    }
    assert!(
        prod.matches("assembler.degraded_output(").count() >= 7,
        "F16-26/FA-01/A-028: every death arm -- transport, protocol, and the \
             abort-salvage in stt_stream_finish -- must consult degraded_output()"
    );
    // FA-01: the two ProtocolError arms specifically. On the unfixed
    // parent they sent Err directly and the count above stayed at 4.
    let protocol_arms = prod
        .matches("degraded delivery after protocol error")
        .count();
    assert!(
        protocol_arms >= 2,
        "FA-01: both ProtocolError arms (drain and live) must degrade, not discard"
    );
}

#[test]
fn both_protocol_error_log_lines_bound_the_provider_text_hsa_003() {
    // HSA-003: both ProtocolError arms logged the provider's error text
    // verbatim -- a frame with an embedded \n forged extra records in
    // the rolling log that read like real ones, and an unbounded one
    // shipped megabytes of provider text into tamtama.log. The
    // provider-authored detail must pass through the log module's
    // single-line, 200-byte bound on both arms.
    let src = super::MODULE_SOURCE;
    let prod = src.split("#[cfg(test)]").next().unwrap_or("");
    assert_eq!(
        prod.matches("degraded delivery after protocol error")
            .count(),
        2,
        "the drain and live arms are the only protocol-error log sites"
    );
    assert_eq!(
            prod.matches("crate::log::bounded_provider_detail(&err)")
                .count(),
            4,
            "each protocol-error log line and each error handed to the UI (L11) must bound the provider text"
        );
}

#[test]
fn both_parse_sites_thread_the_backend_session_state_fs_104() {
    let src = super::MODULE_SOURCE;
    let prod = src.split("#[cfg(test)]").next().unwrap_or("");
    assert_eq!(
        prod.matches("backend.parse_inbound_with_state").count(),
        2,
        "FS-104: the live loop AND the finish drain must parse through the per-session state"
    );
    assert!(
        !prod.contains("backend.parse_inbound(&txt)"),
        "FS-104: no loop site may fall back to the stateless parse"
    );
    assert!(
        prod.contains("backend.create_session_state()"),
        "FS-104: the loop must create the backend's session state before the first frame"
    );
}

#[test]
fn inbound_text_budget_enforced_on_both_parse_sites_f16_20() {
    let src = super::MODULE_SOURCE;
    // Production region only: this test's own body spells the anchor out.
    let prod = src.split("#[cfg(test)]").next().unwrap_or("");
    let mut idxs = Vec::new();
    let mut from = 0;
    while let Some(i) = prod[from..].find("backend.parse_inbound_with_state") {
        idxs.push(from + i);
        from = from + i + 1;
    }
    assert!(
        idxs.len() >= 2,
        "expected both parse sites, found {}",
        idxs.len()
    );
    for &i in &idxs {
        // Slice from the enclosing inbound-text arm, not a fixed byte
        // window: the guard must be in the SAME arm as the parse call.
        let arm_start = prod[..i]
            .rfind("Some(Ok(Message::Text(txt))) => {")
            .expect("inbound text arm start");
        let guarded = &prod[arm_start..i];
        assert!(
            guarded.contains("MAX_INBOUND_FRAME_BYTES"),
            "F16-20: parse site at byte {i} lacks the frame budget"
        );
    }
    assert!(prod.contains("inbound_text_bytes += txt.len();"));
}

#[test]
fn chunk_command_caps_decoded_size_f16_21() {
    let src = super::MODULE_SOURCE;
    let start = src.find("pub async fn stt_stream_chunk").expect("anchor");
    let end = src[start..].find("hub.chunk_sender").expect("end") + start;
    let body = &src[start..end];
    assert!(body.contains("MAX_CHUNK_BYTES"), "F16-21 cap missing");
    assert!(
        body.contains("if bytes.len() > MAX_CHUNK_BYTES"),
        "F16-21: the comparison is missing (const alone proves nothing)"
    );
    assert!(
        body.contains("\"Audio chunk is too large.\""),
        "F16-21: the cap's error string is missing"
    );
    // The encoded-bound gate must sit BEFORE the base64 decode, or an
    // oversized request is fully decoded (allocated) before rejection.
    let decode_at = body.find(".decode(").expect("decode call");
    let encoded_gate = body.find("max_chunk_b64").expect("encoded chunk bound");
    assert!(
        encoded_gate < decode_at,
        "the chunk cap must reject before the decode allocates"
    );
}

#[tokio::test]
async fn session_scoped_cancel_ignores_superseded_ids_f16_22() {
    let hub = StreamHub::new();
    let first = hub.reserve().expect("reserve");
    assert!(hub.reserve().is_err(), "singleton slot");
    assert!(
        hub.take_session_if(first + 999).is_none(),
        "wrong id must not take the slot"
    );
    assert!(hub.is_active(), "session survived the wrong-id cancel");
    assert!(hub.take_session_if(first).is_some(), "right id takes it");
    assert!(!hub.is_active());
}

#[tokio::test]
async fn chunk_sender_for_scopes_chunks_to_their_session() {
    let hub = StreamHub::new();
    let id = hub.reserve().expect("reserve");

    let unscoped = hub.chunk_sender_for(None).expect("lock");
    assert!(
        unscoped.is_some(),
        "the connect window (no id yet) routes to the active reservation"
    );

    let scoped = hub.chunk_sender_for(Some(id)).expect("lock");
    assert!(scoped.is_some(), "the owning take's chunks flow");

    let foreign = hub.chunk_sender_for(Some(id + 999)).expect("lock");
    assert!(
        foreign.is_none(),
        "a trailing chunk from another take must not enter this session"
    );
}

#[test]
fn the_connect_window_queue_is_the_loop_channel_f19() {
    let src = super::MODULE_SOURCE;
    let prod = src.split("#[cfg(test)]").next().unwrap_or("");
    let start = prod
        .split("pub async fn stt_stream_start")
        .nth(1)
        .expect("stt_stream_start exists")
        .split("#[tauri::command]")
        .next()
        .expect("bounded by the next command");
    assert!(
        !start.contains("mpsc::channel::<StreamCmd>"),
        "F19: stt_stream_start must not create a second command channel — \
             the placeholder queue IS the loop's channel"
    );
    assert!(
        start.contains("take_pending_rx") && start.contains("chunk_sender"),
        "F19: the handoff takes the placeholder receiver and clones its sender"
    );
    let sig = prod
        .split("pub async fn run_stream_loop")
        .nth(1)
        .expect("run_stream_loop exists");
    let head = &sig[..sig.find(") where").unwrap_or(sig.len())];
    assert!(
        !head.contains("queued_rx"),
        "F19: the loop takes one channel; the drain block is gone"
    );
}

mod executable_loop {
    use super::*;
    use std::collections::VecDeque;
    use std::pin::Pin;
    use std::sync::{Arc, Mutex};
    use std::task::{Context, Poll, Waker};

    use tokio_tungstenite::tungstenite::Error as WsError;

    const FINAL_FRAME: &str = r#"{"type":"Results","is_final":true,"speech_final":false,"channel":{"alternatives":[{"transcript":"hello world","languages":["en"]}]}}"#;
    const ERROR_FRAME: &str = r#"{"type":"Error","message":"boom"}"#;

    #[derive(Default)]
    struct Inner {
        inbound: VecDeque<Result<Message, WsError>>,
        gate: bool,
        closed: bool,
        /// F-13: the provider stopped reading; every send stays pending.
        stuck: bool,
        waker: Option<Waker>,
        /// Every message the loop sent, in order.
        sent: Vec<Message>,
    }

    #[derive(Clone, Default)]
    struct MockWs(Arc<Mutex<Inner>>);

    impl MockWs {
        fn with_inbound(gated: bool, inbound: &[&str]) -> Self {
            let mut queue = VecDeque::new();
            for frame in inbound {
                queue.push_back(Ok(Message::Text((*frame).to_string().into())));
            }
            Self(Arc::new(Mutex::new(Inner {
                inbound: queue,
                gate: gated,
                ..Default::default()
            })))
        }

        fn is_closed(&self) -> bool {
            self.0.lock().unwrap().closed
        }
    }

    impl Stream for MockWs {
        type Item = Result<Message, WsError>;
        fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
            let mut inner = self.0.lock().unwrap();
            if !inner.gate {
                if let Some(msg) = inner.inbound.pop_front() {
                    return Poll::Ready(Some(msg));
                }
                if inner.closed {
                    return Poll::Ready(None);
                }
            }
            inner.waker = Some(cx.waker().clone());
            Poll::Pending
        }
    }

    impl Sink<Message> for MockWs {
        type Error = WsError;
        fn poll_ready(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Result<(), WsError>> {
            if self.0.lock().unwrap().stuck {
                return Poll::Pending;
            }
            Poll::Ready(Ok(()))
        }
        fn start_send(self: Pin<&mut Self>, item: Message) -> Result<(), WsError> {
            let mut inner = self.0.lock().unwrap();
            if inner.gate {
                let opens = item
                    .to_text()
                    .map(|t| t.contains("Finalize") || t.contains("CloseStream"))
                    .unwrap_or(false);
                if opens {
                    inner.gate = false;
                }
            }
            inner.sent.push(item);
            if let Some(w) = inner.waker.take() {
                w.wake();
            }
            Ok(())
        }
        fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Result<(), WsError>> {
            Poll::Ready(Ok(()))
        }
        fn poll_close(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Result<(), WsError>> {
            self.0.lock().unwrap().closed = true;
            Poll::Ready(Ok(()))
        }
    }

    async fn run_loop(
        ws: MockWs,
        cmd_rx: mpsc::Receiver<StreamCmd>,
    ) -> oneshot::Receiver<Result<StreamOutput, String>> {
        run_loop_with_budget(ws, cmd_rx, ChunkByteBudget::default()).await
    }

    async fn run_loop_with_budget(
        ws: MockWs,
        cmd_rx: mpsc::Receiver<StreamCmd>,
        budget: ChunkByteBudget,
    ) -> oneshot::Receiver<Result<StreamOutput, String>> {
        let app = tauri::test::mock_app();
        let (finish_tx, finish_rx) = oneshot::channel();
        let cfg = SttStreamConfig {
            provider: "deepgram".into(),
            api_key: Zeroizing::new("k".to_string()),
            model: "nova-3".into(),
            endpoint_profile: EndpointProfile::Dictation,
            base_url: String::new(),
            language: "auto".into(),
            vocabulary: Vec::new(),
        };
        tauri::async_runtime::spawn(run_stream_loop(
            ws,
            streaming_backend("deepgram").unwrap(),
            cfg,
            CmdInbox { rx: cmd_rx, budget },
            Arc::new(Mutex::new(TranscriptAssembler::new())),
            finish_tx,
            app.handle().clone(),
        ));
        finish_rx
    }

    async fn wait_until_released(budget: &ChunkByteBudget) {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while budget.queued() != 0 {
            assert!(
                std::time::Instant::now() < deadline,
                "the loop never released the queued bytes (still {})",
                budget.queued()
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    #[tokio::test]
    async fn the_loop_releases_every_chunk_it_receives_from_the_byte_budget() {
        let ws = MockWs::with_inbound(false, &[]);
        let budget = ChunkByteBudget::default();
        let (cmd_tx, cmd_rx) = mpsc::channel(8);
        for _ in 0..3 {
            enqueue_chunk(&cmd_tx, &budget, vec![0u8; 100]).expect("queued");
        }
        assert_eq!(budget.queued(), 300);
        let _finish = run_loop_with_budget(ws, cmd_rx, budget.clone()).await;
        wait_until_released(&budget).await;
        drop(cmd_tx);
    }

    #[tokio::test]
    async fn the_chunk_that_trips_the_cumulative_cap_is_released_too() {
        let ws = MockWs::with_inbound(false, &[]);
        let budget = ChunkByteBudget::default();
        let (cmd_tx, cmd_rx) = mpsc::channel(8);
        // The producer caps a chunk at 2 MiB, so this over-the-cap chunk
        // models the cumulative 25 MB total tripping on a normal one; the
        // counter holds a full queue's worth that must come back.
        assert!(budget.try_reserve(MAX_QUEUED_CHUNK_BYTES));
        cmd_tx
            .try_send(StreamCmd::Chunk(vec![0u8; MAX_AUDIO_BYTES + 1]))
            .expect("queued");
        let rx = run_loop_with_budget(ws, cmd_rx, budget.clone()).await;
        let err = finish_within(rx).await.unwrap_err();
        assert!(err.contains("too large"), "got: {err}");
        assert_eq!(budget.queued(), 0, "released before the cap check");
        drop(cmd_tx);
    }

    async fn finish_within(
        rx: oneshot::Receiver<Result<StreamOutput, String>>,
    ) -> Result<StreamOutput, String> {
        tokio::time::timeout(Duration::from_secs(5), rx)
            .await
            .expect("the loop must finish inside the test window")
            .expect("the finish sender must not be dropped silently")
    }

    #[tokio::test]
    async fn a_protocol_error_before_any_transcript_surfaces_the_error_fa_01() {
        let ws = MockWs::with_inbound(false, &[ERROR_FRAME]);
        let (cmd_tx, cmd_rx) = mpsc::channel(8);
        let rx = run_loop(ws, cmd_rx).await;
        let res = finish_within(rx).await;
        let message = res.unwrap_err();
        assert!(
            message.contains("boom"),
            "expected the provider error, got: {message}"
        );
        drop(cmd_tx);
    }

    #[tokio::test]
    async fn a_protocol_error_after_finals_delivers_the_assembled_text_fa_01() {
        let ws = MockWs::with_inbound(false, &[FINAL_FRAME, ERROR_FRAME]);
        let (cmd_tx, cmd_rx) = mpsc::channel(8);
        let rx = run_loop(ws, cmd_rx).await;
        let out = finish_within(rx)
            .await
            .expect("the finals must survive the protocol error");
        assert_eq!(out.text, "hello world");
        assert_eq!(out.language.as_deref(), Some("en"));
        drop(cmd_tx);
    }

    #[tokio::test]
    async fn the_finish_drain_survives_a_protocol_error_and_delivers_finals_fa_01() {
        let ws = MockWs::with_inbound(true, &[FINAL_FRAME, ERROR_FRAME]);
        let (cmd_tx, cmd_rx) = mpsc::channel(8);
        cmd_tx.send(StreamCmd::Finish).await.expect("queued");
        let rx = run_loop(ws.clone(), cmd_rx).await;
        let out = finish_within(rx)
            .await
            .expect("the drain must deliver the assembled finals");
        assert_eq!(out.text, "hello world");
        assert_eq!(out.language.as_deref(), Some("en"));
        assert!(ws.is_closed(), "the loop must close the socket on exit");
    }

    // F-13: a provider that stops reading must not hold the take forever.
    #[tokio::test(start_paused = true)]
    async fn a_provider_that_stops_reading_ends_the_take_with_the_assembled_text_f_13() {
        let ws = MockWs::with_inbound(false, &[FINAL_FRAME]);
        let app = tauri::test::mock_app();
        let (cmd_tx, cmd_rx) = mpsc::channel(8);
        let (finish_tx, finish_rx) = oneshot::channel();
        let assembler = Arc::new(Mutex::new(TranscriptAssembler::new()));
        let cfg = SttStreamConfig {
            provider: "deepgram".into(),
            api_key: Zeroizing::new("k".to_string()),
            model: "nova-3".into(),
            endpoint_profile: EndpointProfile::Dictation,
            base_url: String::new(),
            language: "auto".into(),
            vocabulary: Vec::new(),
        };
        let started = tokio::time::Instant::now();
        tokio::spawn(run_stream_loop(
            ws.clone(),
            streaming_backend("deepgram").unwrap(),
            cfg,
            CmdInbox {
                rx: cmd_rx,
                budget: ChunkByteBudget::default(),
            },
            assembler.clone(),
            finish_tx,
            app.handle().clone(),
        ));
        // Let the final frame land without moving the paused clock.
        for _ in 0..1000 {
            let assembled = assembler
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .assemble_finish_text();
            if assembled == "hello world" {
                break;
            }
            tokio::task::yield_now().await;
        }
        ws.0.lock().unwrap().stuck = true;
        for _ in 0..2 {
            cmd_tx
                .send(StreamCmd::Chunk(vec![0u8; 320]))
                .await
                .expect("queued");
        }
        let out = finish_rx
            .await
            .expect("the loop must answer")
            .expect("the assembled text must survive the wedged socket");
        assert_eq!(out.text, "hello world");
        assert!(
            out.degraded
                .as_deref()
                .is_some_and(|r| r.contains("stopped accepting audio")),
            "got: {:?}",
            out.degraded
        );
        assert!(
            started.elapsed() <= 2 * WS_SEND_TIMEOUT + CANCEL_GRACE_TIMEOUT,
            "two bounded sends, then the bounded close"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_wedged_send_times_out_and_a_wedged_close_returns() {
        let mut ws = MockWs::with_inbound(false, &[]);
        ws.0.lock().unwrap().stuck = true;
        let err = send_bounded(&mut ws, Message::Text("x".into()))
            .await
            .expect_err("a send that never completes must time out");
        assert!(matches!(err, SendFailure::TimedOut));
        close_bounded(&mut ws).await;
    }

    #[test]
    fn only_timed_out_audio_sends_trip_the_breaker() {
        let mut breaker = AudioSendBreaker::default();
        let failed = SendFailure::Failed(WsError::ConnectionClosed);
        assert_eq!(breaker.record_failure(&failed, "x"), None);
        assert_eq!(breaker.record_failure(&failed, "x"), None);
        assert_eq!(breaker.record_failure(&SendFailure::TimedOut, "x"), None);
        breaker.record_send();
        assert_eq!(breaker.record_failure(&SendFailure::TimedOut, "x"), None);
        assert!(breaker
            .record_failure(&SendFailure::TimedOut, "x")
            .is_some_and(|r| r.contains("stopped accepting audio")));
    }

    /// A backend with frame bounds, pacing and a count-bearing finish, like
    /// the providers that need them (AssemblyAI, ElevenLabs, Speechmatics).
    struct FramedBackend;

    impl StreamingSttBackend for FramedBackend {
        fn id(&self) -> &'static str {
            "framed"
        }
        fn audio_spec(&self) -> StreamAudioSpec {
            StreamAudioSpec {
                rate: 16000,
                channels: 1,
            }
        }
        fn connect<'a>(
            &'a self,
            _cfg: &'a SttStreamConfig,
        ) -> Pin<Box<dyn std::future::Future<Output = Result<WsStream, String>> + Send + 'a>>
        {
            Box::pin(async { Err("not used".to_string()) })
        }
        fn start_messages(&self, _cfg: &SttStreamConfig) -> Vec<Message> {
            Vec::new()
        }
        fn wrap_audio(&self, pcm: Vec<u8>) -> Message {
            Message::Binary(pcm.into())
        }
        fn parse_inbound(&self, _text: &str) -> Result<Vec<TranscriptEvent>, String> {
            Ok(Vec::new())
        }
        fn finish_sequence(&self) -> Vec<Message> {
            vec![Message::Text("never used".to_string().into())]
        }
        fn keepalive(&self) -> Option<Message> {
            None
        }
        fn audio_frame_bounds_ms(&self) -> Option<(u32, u32)> {
            Some((50, 1000))
        }
        fn audio_pacing_lead(&self) -> Option<Duration> {
            Some(Duration::from_secs(1))
        }
        fn finish_sequence_for(
            &self,
            audio_frames_sent: u64,
            _state: &mut Option<Box<dyn std::any::Any + Send>>,
        ) -> Vec<Message> {
            vec![Message::Text(format!("end:{audio_frames_sent}").into())]
        }
    }

    static FRAMED: FramedBackend = FramedBackend;

    fn binary_lengths(sent: &[Message]) -> Vec<usize> {
        sent.iter()
            .filter_map(|m| match m {
                Message::Binary(b) => Some(b.len()),
                _ => None,
            })
            .collect()
    }

    #[tokio::test(start_paused = true)]
    async fn framed_audio_is_split_merged_padded_paced_and_counted() {
        let ws = MockWs::with_inbound(false, &[]);
        let app = tauri::test::mock_app();
        let (cmd_tx, cmd_rx) = mpsc::channel(16);
        let (finish_tx, finish_rx) = oneshot::channel();
        let cfg = SttStreamConfig {
            provider: "framed".into(),
            api_key: Zeroizing::new("k".to_string()),
            model: "m".into(),
            endpoint_profile: EndpointProfile::Dictation,
            base_url: String::new(),
            language: "auto".into(),
            vocabulary: Vec::new(),
        };
        // A 2.5 s pre-roll-sized chunk, a 10 ms crumb, then a 20 ms crumb.
        cmd_tx
            .send(StreamCmd::Chunk(vec![1u8; 80_000]))
            .await
            .unwrap();
        cmd_tx.send(StreamCmd::Chunk(vec![2u8; 320])).await.unwrap();
        cmd_tx.send(StreamCmd::Chunk(vec![3u8; 640])).await.unwrap();
        cmd_tx.send(StreamCmd::Finish).await.unwrap();
        let started = tokio::time::Instant::now();
        tokio::spawn(run_stream_loop(
            ws.clone(),
            &FRAMED,
            cfg,
            CmdInbox {
                rx: cmd_rx,
                budget: ChunkByteBudget::default(),
            },
            Arc::new(Mutex::new(TranscriptAssembler::new())),
            finish_tx,
            app.handle().clone(),
        ));
        let _ = finish_rx.await.expect("the loop must answer");
        let sent = ws.0.lock().unwrap().sent.clone();
        // 2.5 s splits into 1 s + 1 s + 0.5 s; the two crumbs (30 ms) stay
        // below the 50 ms minimum until the finish pads them to 50 ms.
        assert_eq!(binary_lengths(&sent), vec![32_000, 32_000, 16_000, 1_600]);
        let tail = sent
            .iter()
            .find_map(|m| match m {
                Message::Binary(b) if b.len() == 1_600 => Some(b.to_vec()),
                _ => None,
            })
            .expect("the padded tail");
        assert_eq!(&tail[..960], &[vec![2u8; 320], vec![3u8; 640]].concat()[..]);
        assert!(tail[960..].iter().all(|&b| b == 0), "padded with silence");
        assert_eq!(
            sent.iter()
                .filter_map(|m| match m {
                    Message::Text(t) => Some(t.as_str()),
                    _ => None,
                })
                .collect::<Vec<_>>(),
            vec!["end:4"],
            "the finish carries the count of audio messages sent"
        );
        // 2.55 s of audio with a 1 s lead: the sender waited ~1.5 s.
        let waited = started.elapsed();
        assert!(waited >= Duration::from_millis(1_500), "{waited:?}");
    }

    #[test]
    fn the_framer_merges_splits_and_pads() {
        let mut framer = AudioFramer::new(16_000, (50, 1000));
        assert!(framer.push(vec![0u8; 320]).is_empty(), "10 ms waits");
        assert_eq!(
            framer
                .push(vec![0u8; 1_280])
                .iter()
                .map(Vec::len)
                .collect::<Vec<_>>(),
            vec![1_600]
        );
        assert_eq!(
            framer
                .push(vec![0u8; 64_000])
                .iter()
                .map(Vec::len)
                .collect::<Vec<_>>(),
            vec![32_000, 32_000]
        );
        assert_eq!(framer.flush(), None);
        assert!(framer.push(vec![7u8; 32_100]).len() == 1);
        assert_eq!(
            framer.flush().map(|t| t.len()),
            Some(1_600),
            "100 bytes padded to 50 ms"
        );
    }

    #[test]
    fn the_pacer_lets_the_lead_through_then_waits_for_the_clock() {
        let now = tokio::time::Instant::now();
        let mut pacer = AudioPacer::new(16_000, Duration::from_secs(1));
        assert_eq!(
            pacer.delay_before(now, 32_000),
            Duration::ZERO,
            "1 s is inside the lead"
        );
        let wait = pacer.delay_before(now, 32_000);
        assert_eq!(
            wait,
            Duration::from_secs(1),
            "the second second waits a second"
        );
        let later = now + Duration::from_secs(5);
        assert_eq!(
            pacer.delay_before(later, 32_000),
            Duration::ZERO,
            "the clock caught up"
        );
        assert_eq!(
            pacer.delay_before(later, 32_000),
            Duration::from_secs(1),
            "falling behind the clock buys no burst beyond the lead"
        );
    }

    #[test]
    fn the_framer_keeps_whole_samples() {
        let mut framer = AudioFramer::new(16_000, (50, 1000));
        let frames = framer.push(vec![1u8; 1_601]);
        assert_eq!(frames.iter().map(Vec::len).collect::<Vec<_>>(), vec![1_600]);
        assert!(
            framer.push(vec![2u8; 1]).is_empty(),
            "the odd byte got its pair"
        );
        assert_eq!(framer.flush().map(|t| t.len()), Some(1_600));
        framer.push(vec![3u8; 32_001]);
        let tail = framer.flush().expect("one byte held");
        assert_eq!(tail.len() % 2, 0);
    }

    #[test]
    fn the_take_language_is_the_one_that_carried_most_of_the_text() {
        let mut assembler = TranscriptAssembler::new();
        assembler.push_final("Dashboard ", Some("en".into()));
        assert_eq!(assembler.detected_language.as_deref(), Some("en"));
        assembler.push_final("افتح الصفحة وراجع الطلب ", Some("ar".into()));
        assert_eq!(assembler.detected_language.as_deref(), Some("ar"));
        // A language reported after its text (ElevenLabs) is weighed by it.
        assembler.push_final("open the pull request and the dashboard now ", None);
        assembler.push_final("", Some("en-US".into()));
        assert_eq!(assembler.detected_language.as_deref(), Some("en"));
    }

    #[test]
    fn salvage_returns_the_fallback_when_nothing_was_assembled() {
        let assembler = Arc::new(Mutex::new(TranscriptAssembler::new()));
        let err = salvage_aborted_assembly(&assembler, "Streaming finish timed out.")
            .expect_err("an empty assembly cannot be salvaged");
        assert_eq!(err, "Streaming finish timed out.");
    }

    #[tokio::test]
    async fn an_aborted_wedged_loop_still_hands_over_its_assembled_text() {
        // A-028: the network half-dies (TCP alive, socket wedged) after the
        // provider already finalised words. The loop never delivers on its
        // own; the finish command aborts it and must still get the text.
        let ws = MockWs::with_inbound(false, &[FINAL_FRAME]);
        let app = tauri::test::mock_app();
        let (_cmd_tx, cmd_rx) = mpsc::channel(8);
        let (finish_tx, _finish_rx) = oneshot::channel();
        let assembler = Arc::new(Mutex::new(TranscriptAssembler::new()));
        let cfg = SttStreamConfig {
            provider: "deepgram".into(),
            api_key: Zeroizing::new("k".to_string()),
            model: "nova-3".into(),
            endpoint_profile: EndpointProfile::Dictation,
            base_url: String::new(),
            language: "auto".into(),
            vocabulary: Vec::new(),
        };
        let task = tauri::async_runtime::spawn(run_stream_loop(
            ws,
            streaming_backend("deepgram").unwrap(),
            cfg,
            CmdInbox {
                rx: cmd_rx,
                budget: ChunkByteBudget::default(),
            },
            assembler.clone(),
            finish_tx,
            app.handle().clone(),
        ));

        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let assembled = {
                let assembler = assembler.lock().unwrap_or_else(|e| e.into_inner());
                assembler.assemble_finish_text()
            };
            if assembled == "hello world" {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the loop must assemble the final frame inside the test window"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        task.abort();
        let salvaged = salvage_aborted_assembly(&assembler, "Streaming finish timed out.")
            .expect("the aborted loop's text must survive");
        assert_eq!(salvaged.text, "hello world");
        assert_eq!(
            salvaged.degraded.as_deref(),
            Some("Streaming finish timed out.")
        );
    }

    fn close(code: u16, reason: &str) -> Message {
        use tokio_tungstenite::tungstenite::protocol::frame::{coding::CloseCode, CloseFrame};
        Message::Close(Some(CloseFrame {
            code: CloseCode::from(code),
            reason: reason.to_string().into(),
        }))
    }

    impl MockWs {
        fn with_frames(gated: bool, frames: Vec<Result<Message, WsError>>) -> Self {
            Self(Arc::new(Mutex::new(Inner {
                inbound: frames.into(),
                gate: gated,
                ..Default::default()
            })))
        }
    }

    fn text(frame: &str) -> Message {
        Message::Text(frame.to_string().into())
    }

    /// X-5: the provider's close code and reason reach the user instead of
    /// "closed unexpectedly".
    #[tokio::test]
    async fn a_live_close_names_the_code_and_reason_x_5() {
        let ws = MockWs::with_frames(false, vec![Ok(close(1008, "DATA-0000"))]);
        let (cmd_tx, cmd_rx) = mpsc::channel(8);
        let message = finish_within(run_loop(ws, cmd_rx).await).await.unwrap_err();
        assert_eq!(message, "deepgram closed the connection (1008: DATA-0000).");
        drop(cmd_tx);
    }

    #[tokio::test]
    async fn a_live_close_without_a_frame_keeps_the_old_message_x_5() {
        let ws = MockWs::with_frames(false, vec![Ok(Message::Close(None))]);
        let (cmd_tx, cmd_rx) = mpsc::channel(8);
        let message = finish_within(run_loop(ws, cmd_rx).await).await.unwrap_err();
        assert_eq!(message, "deepgram WebSocket closed unexpectedly.");
        drop(cmd_tx);
    }

    /// During the finish drain, an abnormal close after finals delivers the
    /// finals marked degraded; with nothing assembled it is the error.
    #[tokio::test]
    async fn an_abnormal_close_during_the_drain_is_reported_x_5() {
        let ws = MockWs::with_frames(
            true,
            vec![Ok(text(FINAL_FRAME)), Ok(close(1011, "internal"))],
        );
        let (cmd_tx, cmd_rx) = mpsc::channel(8);
        cmd_tx.send(StreamCmd::Finish).await.expect("queued");
        let out = finish_within(run_loop(ws, cmd_rx).await)
            .await
            .expect("the finals survive");
        assert_eq!(out.text, "hello world");
        assert_eq!(
            out.degraded.as_deref(),
            Some("deepgram closed the connection (1011: internal).")
        );

        let ws = MockWs::with_frames(true, vec![Ok(close(1011, "internal"))]);
        let (cmd_tx, cmd_rx) = mpsc::channel(8);
        cmd_tx.send(StreamCmd::Finish).await.expect("queued");
        let message = finish_within(run_loop(ws, cmd_rx).await).await.unwrap_err();
        assert_eq!(message, "deepgram closed the connection (1011: internal).");
    }

    /// 1000 and 1001 (and no frame) are a normal end of the drain.
    #[tokio::test]
    async fn a_normal_close_ends_the_drain_cleanly_x_5() {
        for frame in [
            Ok(close(1000, "")),
            Ok(close(1001, "going away")),
            Ok(Message::Close(None)),
        ] {
            let ws = MockWs::with_frames(true, vec![Ok(text(FINAL_FRAME)), frame]);
            let (cmd_tx, cmd_rx) = mpsc::channel(8);
            cmd_tx.send(StreamCmd::Finish).await.expect("queued");
            let out = finish_within(run_loop(ws, cmd_rx).await).await.unwrap();
            assert_eq!(out.text, "hello world");
            assert_eq!(out.degraded, None);
        }
    }

    // R-15: a budget or size trip threw the whole take away, though the
    // provider had already finalised words. They are delivered, marked partial.
    fn assert_partial(out: Result<StreamOutput, String>) {
        let out = out.expect("the finalised words must survive the trip");
        assert_eq!(out.text, "hello world");
        assert!(out.degraded.is_some(), "a partial delivery must say so");
    }

    fn oversized_text() -> Message {
        text(&" ".repeat(MAX_INBOUND_FRAME_BYTES + 1))
    }

    fn budget_frames(binary: bool) -> Vec<Message> {
        let frame = MAX_INBOUND_FRAME_BYTES;
        (0..=MAX_INBOUND_TOTAL_BYTES / frame)
            .map(|_| {
                if binary {
                    Message::Binary(vec![0u8; frame].into())
                } else {
                    text(&" ".repeat(frame))
                }
            })
            .collect()
    }

    #[tokio::test]
    async fn an_oversized_live_frame_keeps_the_finals_r15() {
        let ws = MockWs::with_frames(false, vec![Ok(text(FINAL_FRAME)), Ok(oversized_text())]);
        let (cmd_tx, cmd_rx) = mpsc::channel(8);
        assert_partial(finish_within(run_loop(ws, cmd_rx).await).await);
        drop(cmd_tx);
    }

    #[tokio::test]
    async fn an_exhausted_live_budget_keeps_the_finals_r15() {
        let mut frames = vec![Ok(text(FINAL_FRAME))];
        frames.extend(budget_frames(true).into_iter().map(Ok));
        let ws = MockWs::with_frames(false, frames);
        let (cmd_tx, cmd_rx) = mpsc::channel(8);
        assert_partial(finish_within(run_loop(ws, cmd_rx).await).await);
        drop(cmd_tx);
    }

    #[tokio::test]
    async fn an_oversized_drain_frame_keeps_the_finals_r15() {
        let ws = MockWs::with_frames(true, vec![Ok(text(FINAL_FRAME)), Ok(oversized_text())]);
        let (cmd_tx, cmd_rx) = mpsc::channel(8);
        cmd_tx.send(StreamCmd::Finish).await.expect("queued");
        assert_partial(finish_within(run_loop(ws, cmd_rx).await).await);
    }

    #[tokio::test]
    async fn an_exhausted_drain_budget_keeps_the_finals_r15() {
        let mut frames = vec![Ok(text(FINAL_FRAME))];
        frames.extend(budget_frames(false).into_iter().map(Ok));
        let ws = MockWs::with_frames(true, frames);
        let (cmd_tx, cmd_rx) = mpsc::channel(8);
        cmd_tx.send(StreamCmd::Finish).await.expect("queued");
        assert_partial(finish_within(run_loop(ws, cmd_rx).await).await);
    }

    #[tokio::test]
    async fn a_recording_over_the_size_cap_keeps_the_finals_r15() {
        let ws = MockWs::with_frames(false, vec![Ok(text(FINAL_FRAME))]);
        let (cmd_tx, cmd_rx) = mpsc::channel(8);
        let rx = run_loop(ws, cmd_rx).await;
        // Let the final frame land first.
        tokio::time::sleep(Duration::from_millis(50)).await;
        cmd_tx
            .send(StreamCmd::Chunk(vec![0u8; MAX_AUDIO_BYTES + 1]))
            .await
            .expect("queued");
        let out = finish_within(rx).await;
        let reason = out.as_ref().ok().and_then(|o| o.degraded.clone());
        assert_partial(out);
        assert!(reason.unwrap_or_default().contains("too large"));
    }

    // R-15: the drain cap cutting off a still-open hypothesis delivered it
    // as if it were complete.
    #[tokio::test(start_paused = true)]
    async fn a_drain_cut_by_the_cap_is_marked_partial_r15() {
        const INTERIM: &str = r#"{"type":"Results","is_final":false,"speech_final":false,"channel":{"alternatives":[{"transcript":"hello there","languages":["en"]}]}}"#;
        let ws = MockWs::with_frames(true, vec![Ok(text(INTERIM))]);
        let (cmd_tx, cmd_rx) = mpsc::channel(8);
        cmd_tx.send(StreamCmd::Finish).await.expect("queued");
        let rx = run_loop(ws, cmd_rx).await;
        let out = rx
            .await
            .expect("answered")
            .expect("the hypothesis is delivered");
        assert_eq!(out.text, "hello there");
        assert!(out.degraded.is_some(), "a cut-off drain must say so");
    }

    /// Runs `provider`'s loop with the clock paused while a Pong arrives
    /// every 20 s. Returns whether the take was still open after `span`
    /// with no transcript traffic.
    async fn open_after_pongs(provider: &str, span: Duration) -> bool {
        let ws = MockWs::with_inbound(false, &[]);
        let app = tauri::test::mock_app();
        let (cmd_tx, cmd_rx) = mpsc::channel(8);
        let (finish_tx, mut finish_rx) = oneshot::channel();
        let cfg = SttStreamConfig {
            provider: provider.into(),
            api_key: Zeroizing::new("k".to_string()),
            model: "gpt-4o-transcribe".into(),
            endpoint_profile: EndpointProfile::Dictation,
            base_url: String::new(),
            language: "auto".into(),
            vocabulary: Vec::new(),
        };
        tokio::spawn(run_stream_loop(
            ws.clone(),
            streaming_backend(provider).unwrap(),
            cfg,
            CmdInbox {
                rx: cmd_rx,
                budget: ChunkByteBudget::default(),
            },
            Arc::new(Mutex::new(TranscriptAssembler::new())),
            finish_tx,
            app.handle().clone(),
        ));
        let started = tokio::time::Instant::now();
        while started.elapsed() < span {
            tokio::time::sleep(Duration::from_secs(20)).await;
            let mut inner = ws.0.lock().unwrap();
            inner
                .inbound
                .push_back(Ok(Message::Pong(Vec::new().into())));
            if let Some(w) = inner.waker.take() {
                w.wake();
            }
        }
        let open = finish_rx.try_recv().is_err();
        drop(cmd_tx);
        open
    }

    // R-16: OpenAI Realtime sends no transcript until the commit at the end,
    // so a take over 180 s died on the read-idle watchdog while the socket
    // answered every keepalive. An inbound Pong is remote proof of life.
    #[tokio::test(start_paused = true)]
    async fn an_answered_keepalive_keeps_a_commit_at_end_take_open_r16() {
        assert!(
            open_after_pongs(
                "openai-realtime",
                READ_IDLE_TIMEOUT + Duration::from_secs(60)
            )
            .await
        );
    }

    // F16-04 still holds for backends that stream transcripts: a Pong is
    // not transcript traffic there.
    #[tokio::test(start_paused = true)]
    async fn a_pong_does_not_extend_a_streaming_backends_watchdog_r16() {
        assert!(!open_after_pongs("deepgram", READ_IDLE_TIMEOUT + Duration::from_secs(60)).await);
    }
}

// F-40: the stream config must not print its key either.
#[test]
fn stream_config_debug_hides_the_key() {
    let cfg = SttStreamConfig {
        provider: "soniox".into(),
        api_key: zeroize::Zeroizing::new("sk-stream-DEBUGLEAK".to_string()),
        model: "m".into(),
        endpoint_profile: EndpointProfile::Dictation,
        base_url: "wss://example.invalid".into(),
        language: "auto".into(),
        vocabulary: vec![],
    };
    let printed = format!("{cfg:?}");
    assert!(!printed.contains("DEBUGLEAK"), "{printed}");
    assert!(printed.contains("<redacted>"), "{printed}");
}

// F-11: the library's defaults (16 MiB frames, 64 MiB messages) buffered an
// oversized frame before the app's 1 MiB check ran. With ws_config the client
// refuses it from the frame header; a frame under the cap still arrives.
#[tokio::test]
async fn an_oversized_frame_is_refused_by_the_websocket_layer() {
    use tokio_tungstenite::tungstenite::{Error, Message};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
        let _ = ws.send(Message::text("ok")).await;
        let _ = ws
            .send(Message::text("x".repeat(MAX_INBOUND_FRAME_BYTES + 1)))
            .await;
    });
    let (mut client, _) = tokio_tungstenite::connect_async_with_config(
        format!("ws://{addr}"),
        Some(ws_config()),
        false,
    )
    .await
    .unwrap();
    let first = client.next().await.unwrap().unwrap();
    assert_eq!(first, Message::text("ok"));
    let second = client.next().await.unwrap();
    assert!(matches!(second, Err(Error::Capacity(_))), "{second:?}");
}

#[test]
fn every_provider_connects_with_the_bounded_websocket_config() {
    for src in [
        include_str!("soniox.rs"),
        include_str!("deepgram.rs"),
        include_str!("openai_rt.rs"),
        include_str!("elevenlabs.rs"),
        include_str!("assemblyai.rs"),
        include_str!("speechmatics.rs"),
    ] {
        let compact: String = src.split_whitespace().collect();
        assert!(compact.contains("connect_async_with_config("));
        assert!(compact.contains("Some(super::ws_config()),false"));
        assert!(!src.contains("tokio_tungstenite::connect_async("));
    }
}

// F-10: the streaming route applies the same transcript cap as the upload route.
#[test]
fn the_stream_finish_refuses_an_oversized_transcript() {
    let src = super::MODULE_SOURCE;
    let body = src
        .split("pub async fn finish_and_post_process")
        .nth(1)
        .expect("finish_and_post_process exists");
    let head = &body[..body.find("let cfg = core.config.get();").unwrap_or(0)];
    assert!(head.contains("ai::transcript_over_pipeline_cap(&text)"));
}

// M22: the stream route's text step, run against a mock client.
mod post_process {
    use super::*;
    use crate::ai::{Mode, SttTextClient, Transcript};
    use crate::config::{defaults, Config};
    use std::sync::Mutex;

    #[derive(Default)]
    struct Mock {
        calls: Mutex<Vec<String>>,
        fail: bool,
        /// The text model never answers, like a request still in flight.
        hang: bool,
    }

    impl SttTextClient for Mock {
        async fn transcribe(
            &self,
            _cfg: &Config,
            _audio: Vec<u8>,
            _mime: &str,
            _language: Option<&str>,
        ) -> Result<Transcript, String> {
            unreachable!("the stream route has its transcript already")
        }
        async fn translate(
            &self,
            _cfg: &Config,
            text: &str,
            target: &str,
        ) -> Result<String, String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("translate:{target}:{text}"));
            if self.fail {
                return Err("outage".into());
            }
            Ok(format!("[{target}] {text}"))
        }
        async fn process(&self, _cfg: &Config, text: &str, mode: Mode) -> Result<String, String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("process:{mode:?}:{text}"));
            if self.hang {
                std::future::pending::<()>().await;
            }
            if self.fail {
                return Err("outage".into());
            }
            Ok(format!("processed:{text}"))
        }
    }

    fn keyed() -> Config {
        let mut cfg = defaults();
        cfg.ai.stt_api_key = String::from("k").into();
        cfg.ai.text_api_key = String::from("k").into();
        cfg
    }

    async fn run(
        client: &Mock,
        cfg: &Config,
        text: &str,
        detected: Option<&str>,
        mode: &str,
        segment: &str,
    ) -> StreamPost {
        post_process_stream_text(
            client,
            cfg,
            text.into(),
            detected,
            mode,
            segment,
            None,
            crate::voice::cancel_epoch(),
        )
        .await
    }

    fn done(post: StreamPost) -> (String, Option<String>, Option<PipelineNotice>) {
        match post {
            StreamPost::Done {
                transcript,
                processed,
                notice,
            } => (transcript, processed, notice),
            _ => panic!("expected a delivered take"),
        }
    }

    #[tokio::test]
    async fn a_raw_take_with_no_detected_language_is_delivered_without_a_call() {
        let client = Mock::default();
        let (text, processed, notice) =
            done(run(&client, &keyed(), "hello", None, "raw", "ar").await);
        assert_eq!((text.as_str(), processed, notice), ("hello", None, None));
        assert!(
            client.calls.lock().unwrap().is_empty(),
            "F16-11: unknown means don't translate"
        );
    }

    #[tokio::test]
    async fn a_raw_take_in_the_other_language_is_translated() {
        let client = Mock::default();
        let (text, processed, _) =
            done(run(&client, &keyed(), "hello", Some("en"), "raw", "ar").await);
        assert_eq!(text, "hello");
        assert_eq!(processed.as_deref(), Some("[ar] hello"));
    }

    #[tokio::test]
    async fn a_translation_with_no_text_key_delivers_verbatim_with_a_notice() {
        let client = Mock::default();
        let mut cfg = keyed();
        cfg.ai.text_api_key = String::new().into();
        let (text, processed, notice) =
            done(run(&client, &cfg, "hello", Some("en"), "raw", "ar").await);
        assert_eq!((text.as_str(), processed), ("hello", None));
        assert_eq!(notice, Some(PipelineNotice::TranslationNeedsKey));
        assert!(client.calls.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_rewrite_runs_the_text_model_after_the_users_rules() {
        let client = Mock::default();
        let mut cfg = keyed();
        cfg.voice.replacements = vec![crate::replace::Replacement {
            from: "kubernetis".into(),
            to: "Kubernetes".into(),
            enabled: true,
        }];
        let (text, processed, notice) = done(
            run(
                &client,
                &cfg,
                "deploy kubernetis",
                Some("en"),
                "rewrite",
                "en",
            )
            .await,
        );
        assert_eq!(text, "deploy Kubernetes");
        assert_eq!(processed.as_deref(), Some("processed:deploy Kubernetes"));
        assert_eq!(notice, None);
        assert_eq!(
            *client.calls.lock().unwrap(),
            vec!["process:Rewrite:deploy Kubernetes"]
        );
    }

    #[tokio::test]
    async fn a_failed_rewrite_delivers_the_transcript_with_a_notice() {
        let client = Mock {
            fail: true,
            ..Mock::default()
        };
        let (text, processed, notice) =
            done(run(&client, &keyed(), "hello", Some("en"), "rewrite", "en").await);
        assert_eq!((text.as_str(), processed), ("hello", None));
        assert_eq!(notice, Some(PipelineNotice::TransformFailed));
    }

    #[tokio::test]
    async fn a_command_is_used_as_said() {
        let client = Mock::default();
        let mut cfg = keyed();
        cfg.voice.replacements = vec![crate::replace::Replacement {
            from: "shorter".into(),
            to: "longer".into(),
            enabled: true,
        }];
        match run(
            &client,
            &cfg,
            "make it shorter",
            Some("en"),
            crate::command::COMMAND_MODE,
            "ar",
        )
        .await
        {
            StreamPost::Command(text) => assert_eq!(text, "make it shorter"),
            _ => panic!("expected the instruction"),
        }
        assert!(client.calls.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn the_vocabulary_read_back_is_held_and_a_tail_is_flagged() {
        let client = Mock::default();
        let mut cfg = keyed();
        cfg.voice.stt_vocabulary = vec!["Kubernetes".into(), "Grafana".into(), "Terraform".into()];
        match run(
            &client,
            &cfg,
            "Kubernetes, Grafana, Terraform",
            Some("en"),
            "rewrite",
            "en",
        )
        .await
        {
            StreamPost::EchoHeld(text) => assert_eq!(text, "Kubernetes, Grafana, Terraform"),
            _ => panic!("a full echo is held"),
        }
        assert!(
            client.calls.lock().unwrap().is_empty(),
            "nothing is sent to the text model"
        );

        let (text, _, notice) = done(
            run(
                &client,
                &cfg,
                "I deployed the new cluster today with Grafana Terraform",
                Some("en"),
                "raw",
                "en",
            )
            .await,
        );
        assert!(text.starts_with("I deployed"));
        assert_eq!(notice, Some(PipelineNotice::VocabularyTail));
    }

    #[tokio::test]
    async fn a_cancel_drops_the_text_model_request_in_flight() {
        let client = Mock {
            hang: true,
            ..Mock::default()
        };
        // An epoch no cancel will ever reach reads as "cancelled since".
        let gone = crate::voice::cancel_epoch().wrapping_add(1 << 40);
        let post = post_process_stream_text(
            &client,
            &keyed(),
            "hello".into(),
            Some("en"),
            "rewrite",
            "en",
            None,
            gone,
        )
        .await;
        assert!(matches!(post, StreamPost::Cancelled));
        assert_eq!(client.calls.lock().unwrap().len(), 1, "sent, then dropped");
    }
}
