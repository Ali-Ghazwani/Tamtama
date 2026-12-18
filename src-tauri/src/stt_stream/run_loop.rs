//! The per-session read/write loop shared by every backend.

use super::assembler::deliver_degraded;
use super::assembler::TranscriptAssembler;
use super::audio::resample_pcm16_continuing;
use super::audio::AudioFramer;
use super::audio::AudioPacer;
use super::audio::ResampleState;
use super::backend::StreamingSttBackend;
use super::chunks::CmdInbox;
use super::hub::StreamCmd;
use super::hub::StreamOutput;
use super::limits::FINISH_DRAIN_TOTAL_CAP;
use super::limits::KEEPALIVE_INTERVAL;
use super::limits::MAX_AUDIO_BYTES;
use super::limits::MAX_INBOUND_FRAME_BYTES;
use super::limits::MAX_INBOUND_TOTAL_BYTES;
use super::limits::READ_IDLE_TIMEOUT;
use super::transport::abnormal_close_reason;
use super::transport::close_bounded;
use super::transport::send_bounded;
use super::transport::AudioSendBreaker;
use super::transport::KeepaliveBreaker;
use super::types::SttStreamConfig;
use super::types::TranscriptEvent;
use futures_util::{Sink, Stream, StreamExt};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Runtime};
use tokio::sync::oneshot;
use tokio_tungstenite::tungstenite::Message;

pub async fn run_stream_loop<S, R>(
    mut ws: S,
    backend: &'static dyn StreamingSttBackend,
    cfg: SttStreamConfig,
    inbox: CmdInbox,
    assembler: Arc<Mutex<TranscriptAssembler>>,
    finish_tx: oneshot::Sender<Result<StreamOutput, String>>,
    app: AppHandle<R>,
) where
    S: Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>>
        + Sink<Message, Error = tokio_tungstenite::tungstenite::Error>
        + Unpin
        + Send
        + 'static,
    R: Runtime,
{
    let CmdInbox {
        rx: mut cmd_rx,
        budget: chunk_budget,
    } = inbox;
    let _ = (backend.audio_spec(), &cfg.provider);
    for msg in backend.start_messages(&cfg) {
        if let Err(e) = send_bounded(&mut ws, msg).await {
            close_bounded(&mut ws).await;
            let _ = finish_tx.send(Err(format!(
                "Failed to send start handshake to {}: {e}",
                backend.id()
            )));
            return;
        }
    }

    let mut cumulative_bytes: usize = 0;
    let mut dropped_chunks: usize = 0;
    let mut last_emitted_partial = String::new();
    let mut finish_tx_slot = Some(finish_tx);
    let mut inbound_text_bytes: usize = 0;
    // Hostile C2: the resampler threads its boundary state across chunks so
    // batch edges interpolate against the neighbouring sample instead of
    // holding it.
    let mut resample_state = ResampleState::default();
    // FS-104: the backend's per-session parse state (OpenAI-RT's delta
    // accumulator + replay dedup), owned by THIS loop task -- never a
    // process-global shared across takes.
    let mut backend_session_state = backend.create_session_state();

    // F19: the connect-window queue IS the loop's command channel now — the
    // old second channel + one-shot drain had a microsecond window where a
    // chunk addressed to the placeholder sender after the drain's last
    // try_recv but before complete_reserve was never read. One channel,
    // swapped never: chunks buffered during the connect flow out of the
    // live arm below in FIFO order.
    // Max gap between inbound frames while draining a finish. Any frame
    // proves the server is still flushing its finalize, so the gap resets on
    // every inbound message; only `finish_drain_gap`-worth of SILENCE
    // (or the 8s `FINISH_DRAIN_TOTAL_CAP`) ends the drain.
    let finish_drain_gap = Duration::from_secs(3);
    let idle = tokio::time::sleep(READ_IDLE_TIMEOUT);
    tokio::pin!(idle);
    let keepalive = tokio::time::sleep(KEEPALIVE_INTERVAL);
    tokio::pin!(keepalive);
    let mut keepalive_breaker = KeepaliveBreaker::default();
    let mut audio_send_breaker = AudioSendBreaker::default();
    let target_rate = backend.audio_spec().rate;
    let mut framer = backend
        .audio_frame_bounds_ms()
        .map(|bounds| AudioFramer::new(target_rate, bounds));
    let mut pacer = backend
        .audio_pacing_lead()
        .map(|lead| AudioPacer::new(target_rate, lead));
    let mut audio_frames_sent: u64 = 0;

    loop {
        tokio::select! {
            _ = &mut keepalive => {
                let mut send_failed = false;
                if let Some(msg) = backend.keepalive() {
                    if let Err(e) = send_bounded(&mut ws, msg).await {
                        send_failed = true;
                        crate::log::warn(&format!("{} keepalive send failed: {e}", backend.id()));
                    }
                }
                // Two consecutive failed sends (>= 20 s apart) mean the socket
                // is gone; a single failure may be transient backpressure.
                if send_failed {
                    if let Some(reason) = keepalive_breaker.record_failure(backend.id()) {
                        // F16-26: deliver what was assembled instead of discarding it.
                        let degraded = {
                            let assembler = assembler.lock().unwrap_or_else(|e| e.into_inner());
                            assembler.degraded_output(&reason)
                        };
                        match degraded {
                            Some(degraded) => {
                                crate::log::warn(&format!(
                                    "{} degraded delivery: {}",
                                    backend.id(),
                                    crate::log::bounded_provider_detail(&reason)
                                ));
                                if let Some(tx) = finish_tx_slot.take() {
                                    let _ = tx.send(Ok(degraded));
                                }
                            }
                            None => {
                                if let Some(tx) = finish_tx_slot.take() {
                                    let _ = tx.send(Err(reason));
                                }
                            }
                        }
                        close_bounded(&mut ws).await;
                        break;
                    }
                } else {
                    keepalive_breaker.record_send();
                }
                keepalive
                    .as_mut()
                    .reset(tokio::time::Instant::now() + KEEPALIVE_INTERVAL);
                // F16-04: the idle timer is NOT reset here. A local timer
                // firing is not evidence the REMOTE is alive; resetting it
                // unconditionally made the watchdog unreachable dead code.
            }
            cmd_opt = cmd_rx.recv() => {
                match cmd_opt {
                    Some(StreamCmd::Chunk(bytes)) => {
                        // DSS-08: the chunk has left the queue, so its bytes
                        // are free again -- also the one that trips the cap.
                        chunk_budget.release(bytes.len());
                        cumulative_bytes += bytes.len();
                        if cumulative_bytes > MAX_AUDIO_BYTES {
                            // R-15: the words already finalised survive the cap.
                            deliver_degraded(
                                backend.id(),
                                &assembler,
                                &mut finish_tx_slot,
                                "Recording is too large (over 25 MB).".into(),
                            );
                            close_bounded(&mut ws).await;
                            break;
                        }
                        let audio_bytes = if target_rate != 16000 && target_rate != 0 {
                            let (resampled, next_state) =
                                resample_pcm16_continuing(&bytes, 16000, target_rate, resample_state);
                            resample_state = next_state;
                            resampled
                        } else {
                            bytes
                        };
                        let frames = match framer.as_mut() {
                            Some(framer) => framer.push(audio_bytes),
                            // An empty message is an end-of-audio signal to
                            // some providers, never a chunk.
                            None if audio_bytes.is_empty() => Vec::new(),
                            None => vec![audio_bytes],
                        };
                        let mut tripped = false;
                        for frame in frames {
                            if let Some(pacer) = pacer.as_mut() {
                                let wait = pacer.delay_before(tokio::time::Instant::now(), frame.len());
                                if !wait.is_zero() {
                                    tokio::time::sleep(wait).await;
                                }
                            }
                            let audio_msg = backend.wrap_audio(frame);
                            match send_bounded(&mut ws, audio_msg).await {
                                Ok(()) => {
                                    audio_send_breaker.record_send();
                                    audio_frames_sent += 1;
                                }
                                Err(e) => {
                                    dropped_chunks += 1;
                                    crate::log::warn(&format!("{} WS audio send failed: {e}; dropped={dropped_chunks}", backend.id()));
                                    // F-13: a provider that stops reading wedges the
                                    // send; two timed-out chunks in a row end the
                                    // take with what was already assembled.
                                    if let Some(reason) = audio_send_breaker.record_failure(&e, backend.id()) {
                                        deliver_degraded(backend.id(), &assembler, &mut finish_tx_slot, reason);
                                        close_bounded(&mut ws).await;
                                        tripped = true;
                                        break;
                                    }
                                }
                            }
                        }
                        if tripped {
                            break;
                        }
                    }
                    Some(StreamCmd::Finish) => {
                        // The framer's held remainder is the take's last audio.
                        if let Some(tail) = framer.as_mut().and_then(AudioFramer::flush) {
                            if let Some(pacer) = pacer.as_mut() {
                                let wait = pacer.delay_before(tokio::time::Instant::now(), tail.len());
                                if !wait.is_zero() {
                                    tokio::time::sleep(wait).await;
                                }
                            }
                            match send_bounded(&mut ws, backend.wrap_audio(tail)).await {
                                Ok(()) => audio_frames_sent += 1,
                                Err(e) => crate::log::warn(&format!(
                                    "{} WS final audio send failed: {e}",
                                    backend.id()
                                )),
                            }
                        }
                        for msg in backend.finish_sequence_for(audio_frames_sent, &mut backend_session_state) {
                            if let Err(e) = send_bounded(&mut ws, msg).await {
                                crate::log::warn(&format!(
                                    "Failed to send finish sequence message to {}: {e}",
                                    backend.id()
                                ));
                            }
                        }
                        let drain_started = tokio::time::Instant::now();
                        let drain_gap = tokio::time::sleep(finish_drain_gap);
                        tokio::pin!(drain_gap);
                        let drain_cap =
                            tokio::time::sleep_until(drain_started + FINISH_DRAIN_TOTAL_CAP);
                        tokio::pin!(drain_cap);

                        let mut timed_out = false;
                        loop {
                            tokio::select! {
                                _ = &mut drain_gap => {
                                    timed_out = true;
                                    break;
                                }
                                _ = &mut drain_cap => {
                                    timed_out = true;
                                    break;
                                }
                                ws_msg = ws.next() => {
                                    match ws_msg {
                                        Some(Ok(Message::Text(txt))) => {
                                            // F16-20: inbound transcript budget.
                                            if txt.len() > MAX_INBOUND_FRAME_BYTES {
                                                deliver_degraded(
                                                    backend.id(),
                                                    &assembler,
                                                    &mut finish_tx_slot,
                                                    format!("{} sent an oversized frame.", backend.id()),
                                                );
                                                break;
                                            }
                                            inbound_text_bytes += txt.len();
                                            if inbound_text_bytes > MAX_INBOUND_TOTAL_BYTES {
                                                deliver_degraded(
                                                    backend.id(),
                                                    &assembler,
                                                    &mut finish_tx_slot,
                                                    format!("{} transcript stream exceeded its budget.", backend.id()),
                                                );
                                                break;
                                            }
                                            // FA-07: as in the live loop -- only
                                            // transcript-bearing traffic extends the
                                            // drain gap; discarded Binary frames no
                                            // longer keep the drain alive.
                                            drain_gap
                                                .as_mut()
                                                .reset(tokio::time::Instant::now() + finish_drain_gap);
                                            match backend.parse_inbound_with_state(
                                                &txt,
                                                &mut backend_session_state,
                                            ) {
                                                Ok(events) => {
                                                    let mut finished = false;
                                                    for event in events {
                                                        match event {
                                            TranscriptEvent::Final { text, language } => {
                                                assembler
                                                    .lock()
                                                    .unwrap_or_else(|e| e.into_inner())
                                                    .push_final(&text, language);
                                            }
                                            TranscriptEvent::Partial { text } => {
                                                assembler
                                                    .lock()
                                                    .unwrap_or_else(|e| e.into_inner())
                                                    .set_hypothesis(&text);
                                            }
                                            TranscriptEvent::SegmentEnd => {}
                                            TranscriptEvent::Finished => {
                                                finished = true;
                                            }
                                            TranscriptEvent::ProtocolError(err) => {
                                                // FA-01: a provider protocol
                                                // failure is a transport death
                                                // like any other — the text the
                                                // user already watched must
                                                // survive it. Mirrors the F16-26
                                                // arms below.
                                                let degraded = {
                                                    let assembler =
                                                        assembler.lock().unwrap_or_else(|e| e.into_inner());
                                                    assembler.degraded_output(&err)
                                                };
                                                match degraded {
                                                                    Some(degraded) => {
                                                                        crate::log::warn(&format!(
                                                                            "{} degraded delivery after protocol error: {}",
                                                                            backend.id(),
                                                                            crate::log::bounded_provider_detail(&err)
                                                                        ));
                                                                        if let Some(tx) = finish_tx_slot.take() {
                                                                            let _ = tx.send(Ok(degraded));
                                                                        }
                                                                    }
                                                                    None => {
                                                                        if let Some(tx) = finish_tx_slot.take() {
                                                                            let _ = tx.send(Err(crate::log::bounded_provider_detail(&err)));
                                                                        }
                                                                    }
                                                                }
                                                                close_bounded(&mut ws).await;
                                                                return;
                                                            }
                                                        }
                                                    }
                                                    if finished {
                                                        break;
                                                    }
                                                }
                                                Err(e) => {
                                                    crate::log::warn(&format!(
                                                        "Unparsed {} frame during drain: {} (len={})",
                                                        backend.id(),
                                                        crate::log::parse_error_kind(&e),
                                                        e.len()
                                                    ));
                                                }
                                            }
                                        }
                                        Some(Ok(Message::Close(frame))) => {
                                            // X-5: an abnormal close is a death
                                            // like a protocol error; 1000/1001
                                            // end the drain normally.
                                            if let Some(reason) =
                                                abnormal_close_reason(backend.id(), frame.as_ref())
                                            {
                                                let degraded = {
                                                    let assembler =
                                                        assembler.lock().unwrap_or_else(|e| e.into_inner());
                                                    assembler.degraded_output(&reason)
                                                };
                                                if degraded.is_some() {
                                                    crate::log::warn(&format!(
                                                        "{} degraded delivery after close: {reason}",
                                                        backend.id()
                                                    ));
                                                }
                                                if let Some(tx) = finish_tx_slot.take() {
                                                    let _ = tx.send(degraded.ok_or(reason));
                                                }
                                                close_bounded(&mut ws).await;
                                                return;
                                            }
                                            break;
                                        }
                                        None => {
                                            break;
                                        }
                                        Some(Err(e)) => {
                                            crate::log::warn(&format!("{} WS error during drain: {e}", backend.id()));
                                            break;
                                        }
                                        _ => {}
                                    }
                                }
                            }
                        }
                        let (hypothesis_empty, finals_len, hypothesis_len, finish_text, finish_language) = {
                            let assembler = assembler.lock().unwrap_or_else(|e| e.into_inner());
                            (
                                assembler.hypothesis.is_empty(),
                                assembler.finals.len(),
                                assembler.hypothesis.len(),
                                assembler.assemble_finish_text(),
                                assembler.detected_language.clone(),
                            )
                        };
                        if timed_out && !hypothesis_empty {
                            crate::log::info(&format!(
                                "{} finish drain deadline hit: finals_len={} hypothesis_len={}",
                                backend.id(),
                                finals_len,
                                hypothesis_len
                            ));
                        }

                        // R-15: a drain the cap cut off mid-hypothesis is partial.
                        let degraded = (timed_out && !hypothesis_empty).then(|| {
                            crate::log::bounded_provider_detail(&format!(
                                "{} finish drain deadline hit",
                                backend.id()
                            ))
                        });
                        if let Some(tx) = finish_tx_slot.take() {
                            let _ = tx.send(Ok(StreamOutput {
                                text: finish_text,
                                language: finish_language,
                                degraded,
                            }));
                        }
                        close_bounded(&mut ws).await;
                        break;
                    }
                    Some(StreamCmd::Cancel) | None => {
                        if let Some(tx) = finish_tx_slot.take() {
                            let _ = tx.send(Err("Cancelled".into()));
                        }
                        close_bounded(&mut ws).await;
                        break;
                    }
                }
            }

            ws_msg = ws.next() => {
                match ws_msg {
                    Some(Ok(Message::Text(txt))) => {
                        // F16-20: inbound transcript budget.
                        if txt.len() > MAX_INBOUND_FRAME_BYTES {
                            deliver_degraded(
                                backend.id(),
                                &assembler,
                                &mut finish_tx_slot,
                                format!("{} sent an oversized frame.", backend.id()),
                            );
                            close_bounded(&mut ws).await;
                            return;
                        }
                        inbound_text_bytes += txt.len();
                        if inbound_text_bytes > MAX_INBOUND_TOTAL_BYTES {
                            deliver_degraded(
                                backend.id(),
                                &assembler,
                                &mut finish_tx_slot,
                                format!("{} transcript stream exceeded its budget.", backend.id()),
                            );
                            close_bounded(&mut ws).await;
                            return;
                        }
                        // F16-04B kept the documented 180 s budget; FA-07 moves the
                        // reset here: only transcript-bearing traffic extends the
                        // watchdog. Binary/ping chatter used to reset it before the
                        // match and silently fell to `_ => {}`, so a broken endpoint
                        // could hold the single session slot forever while shedding
                        // every byte unaccounted.
                        idle.as_mut().reset(tokio::time::Instant::now() + READ_IDLE_TIMEOUT);
                        match backend.parse_inbound_with_state(&txt, &mut backend_session_state) {
                            Ok(events) => {
                                for event in events {
                                    match event {
                                        TranscriptEvent::Final { text, language } => {
                                            assembler
                                                .lock()
                                                .unwrap_or_else(|e| e.into_inner())
                                                .push_final(&text, language);
                                        }
                                        TranscriptEvent::Partial { text } => {
                                            assembler
                                                .lock()
                                                .unwrap_or_else(|e| e.into_inner())
                                                .set_hypothesis(&text);
                                        }
                                        TranscriptEvent::SegmentEnd => {}
                                        TranscriptEvent::Finished => {
                                            // FA-05/FA-16: additive in the live loop. A
                                            // provider that completes per utterance (its
                                            // own VAD, despite turn_detection: null)
                                            // must not end the take early — only the
                                            // user's stop ends a take, through the
                                            // Finish command's drain below. That drain is
                                            // also the only remaining exit that delivers,
                                            // via assemble_finish_text, so the two exits
                                            // of one take can no longer disagree about a
                                            // pending hypothesis.
                                            crate::log::warn(&format!(
                                                "{} sent Finished outside the finish drain; treating it as a segment end.",
                                                backend.id()
                                            ));
                                        }
                                        TranscriptEvent::ProtocolError(err) => {
                                            // FA-05: a session-shape rejection is
                                            // recoverable — the backend may offer the
                                            // documented alternative shape once; resend
                                            // it and keep the take alive. `continue`
                                            // ends this event loop; the select then
                                            // keeps listening on the same socket.
                                            if let Some(recovery) = backend.recovery_message(&err) {
                                                if send_bounded(&mut ws, recovery).await.is_ok() {
                                                    continue;
                                                }
                                            }
                                            // FA-01: same contract as the drain arm — a
                                            // provider error event (rate limit, model
                                            // error, malformed frame) must not discard
                                            // partials the user watched appear.
                                            let degraded = {
                                                let assembler =
                                                    assembler.lock().unwrap_or_else(|e| e.into_inner());
                                                assembler.degraded_output(&err)
                                            };
                                            match degraded {
                                                Some(degraded) => {
                                                    crate::log::warn(&format!(
                                                        "{} degraded delivery after protocol error: {}",
                                                        backend.id(),
                                                        crate::log::bounded_provider_detail(&err)
                                                    ));
                                                    if let Some(tx) = finish_tx_slot.take() {
                                                        let _ = tx.send(Ok(degraded));
                                                    }
                                                }
                                                None => {
                                                    if let Some(tx) = finish_tx_slot.take() {
                                                        let _ = tx.send(Err(crate::log::bounded_provider_detail(&err)));
                                                    }
                                                }
                                            }
                                            close_bounded(&mut ws).await;
                                            return;
                                        }
                                    }
                                }
                                let partial = {
                                    let assembler = assembler.lock().unwrap_or_else(|e| e.into_inner());
                                    assembler.current_partial_view()
                                };
                                if partial != last_emitted_partial {
                                    last_emitted_partial = partial.clone();
                                    let _ = app.emit("tamtama://stt-partial", serde_json::json!({ "text": partial }));
                                }
                            }
                            Err(e) => {
                                crate::log::warn(&format!(
                                    "{} frame parse warning: {} (len={})",
                                    backend.id(),
                                    crate::log::parse_error_kind(&e),
                                    e.len()
                                ));
                            }
                        }
                    }
                    Some(Ok(Message::Pong(_))) if backend.pong_proves_liveness() => {
                        idle.as_mut().reset(tokio::time::Instant::now() + READ_IDLE_TIMEOUT);
                    }
                    Some(Ok(Message::Binary(bytes))) => {
                        // FA-07: binary frames carry no transcript on any shipped
                        // backend; they count toward the inbound budget so a
                        // chattering endpoint cannot hold the session slot
                        // indefinitely while shedding every byte unaccounted.
                        inbound_text_bytes += bytes.len();
                        if inbound_text_bytes > MAX_INBOUND_TOTAL_BYTES {
                            deliver_degraded(
                                backend.id(),
                                &assembler,
                                &mut finish_tx_slot,
                                format!("{} transcript stream exceeded its budget.", backend.id()),
                            );
                            close_bounded(&mut ws).await;
                            return;
                        }
                    }
                    closed @ (Some(Ok(Message::Close(_))) | None) => {
                        // F16-26: deliver what was assembled instead of discarding it.
                        // X-5: with the provider's close code and reason when it
                        // sent a frame; no frame keeps the old message.
                        let frame = match &closed {
                            Some(Ok(Message::Close(frame))) => frame.as_ref(),
                            _ => None,
                        };
                        let reason = abnormal_close_reason(backend.id(), frame)
                            .unwrap_or_else(|| format!("{} WebSocket closed unexpectedly.", backend.id()));
                        let degraded = {
                            let assembler = assembler.lock().unwrap_or_else(|e| e.into_inner());
                            assembler.degraded_output(&reason)
                        };
                        match degraded {
                            Some(degraded) => {
                                crate::log::warn(&format!(
                                    "{} degraded delivery: {}",
                                    backend.id(),
                                    crate::log::bounded_provider_detail(&reason)
                                ));
                                if let Some(tx) = finish_tx_slot.take() {
                                    let _ = tx.send(Ok(degraded));
                                }
                            }
                            None => {
                                if let Some(tx) = finish_tx_slot.take() {
                                    let _ = tx.send(Err(reason));
                                }
                            }
                        }
                        break;
                    }
                    Some(Err(e)) => {
                        // F16-26: deliver what was assembled instead of discarding it.
                        let reason = format!("{} WebSocket error: {e}", backend.id());
                        let degraded = {
                            let assembler = assembler.lock().unwrap_or_else(|e| e.into_inner());
                            assembler.degraded_output(&reason)
                        };
                        match degraded {
                            Some(degraded) => {
                                crate::log::warn(&format!(
                                    "{} degraded delivery: {}",
                                    backend.id(),
                                    crate::log::bounded_provider_detail(&reason)
                                ));
                                if let Some(tx) = finish_tx_slot.take() {
                                    let _ = tx.send(Ok(degraded));
                                }
                            }
                            None => {
                                if let Some(tx) = finish_tx_slot.take() {
                                    let _ = tx.send(Err(reason));
                                }
                            }
                        }
                        break;
                    }
                    _ => {}
                }
            }

            _ = &mut idle => {
                // F16-26: deliver what was assembled instead of discarding it.
                let reason = format!("{} streaming timed out (read-idle).", backend.id());
                let degraded = {
                    let assembler = assembler.lock().unwrap_or_else(|e| e.into_inner());
                    assembler.degraded_output(&reason)
                };
                match degraded {
                    Some(degraded) => {
                        crate::log::warn(&format!(
                            "{} degraded delivery: {}",
                            backend.id(),
                            crate::log::bounded_provider_detail(&reason)
                        ));
                        if let Some(tx) = finish_tx_slot.take() {
                            let _ = tx.send(Ok(degraded));
                        }
                    }
                    None => {
                        if let Some(tx) = finish_tx_slot.take() {
                            let _ = tx.send(Err(reason));
                        }
                    }
                }
                close_bounded(&mut ws).await;
                break;
            }
        }
    }

    if dropped_chunks > 0 {
        crate::log::info(&format!(
            "{} stream session completed with {dropped_chunks} dropped chunk(s)",
            backend.id()
        ));
    }
}
