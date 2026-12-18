//! Tauri commands that start, feed, finish and cancel a stream.

use super::assembler::salvage_aborted_assembly;
use super::assembler::TranscriptAssembler;
use super::backend::streaming_backend;
use super::chunks::enqueue_chunk;
use super::chunks::max_chunk_b64_len;
use super::chunks::ChunkQueueError;
use super::chunks::CmdInbox;
use super::chunks::CHUNK_DROPS;
use super::chunks::MAX_CHUNK_BYTES;
use super::finish::finish_and_post_process;
use super::hub::StreamCmd;
use super::hub::StreamHub;
use super::hub::StreamOutput;
use super::hub::StreamSession;
use super::limits::CANCEL_GRACE_TIMEOUT;
use super::limits::CMD_SEND_TIMEOUT;
use super::run_loop::run_stream_loop;
use super::types::EndpointProfile;
use super::types::SttStreamConfig;
use crate::voice::VoiceResult;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, State};
use tokio::sync::{mpsc, oneshot};
use zeroize::Zeroizing;

/// Pre-roll cap: 2 s of 16 kHz PCM16. The renderer sends at most 1.5 s.
pub(super) const PREROLL_MAX_BYTES: usize = 64_000;

/// Decodes the take's pre-roll. Anything unusable yields `None`: a bad
/// pre-roll must never cost the take itself. Over the cap, the newest bytes
/// are kept; a trailing half sample is dropped.
pub(super) fn decode_preroll(preroll: Option<&str>) -> Option<Vec<u8>> {
    use base64::{engine::general_purpose, Engine as _};
    let b64 = preroll.filter(|s| !s.is_empty())?;
    // Twice the cap, encoded: anything larger is hostile, refused undecoded.
    if b64.len() > (2 * PREROLL_MAX_BYTES).div_ceil(3) * 4 {
        return None;
    }
    let mut bytes = general_purpose::STANDARD.decode(b64).ok()?;
    if bytes.len() > PREROLL_MAX_BYTES {
        bytes.drain(..bytes.len() - PREROLL_MAX_BYTES);
    }
    bytes.truncate(bytes.len() & !1);
    Some(bytes)
}

#[tauri::command(async)]
pub async fn stt_stream_start(
    core: State<'_, crate::Core>,
    hub: State<'_, StreamHub>,
    app: AppHandle,
    preroll: Option<String>,
) -> Result<u64, String> {
    let cfg = core.config.get();
    let backend = streaming_backend(&cfg.ai.stt_provider)
        .ok_or_else(|| "Streaming is not supported by this provider.".to_string())?;

    if !crate::config::has_credentials(&cfg.ai, crate::config::KeySlot::Stt) {
        return Err("No speech API key is configured. Add one in Settings → Voice & AI.".into());
    }
    if cfg.ai.stt_model.trim().is_empty() {
        return Err(
            "No Speech-to-Text model selected. Please select a model in Voice & AI settings."
                .into(),
        );
    }

    let stream_cfg = SttStreamConfig {
        provider: cfg.ai.stt_provider.clone(),
        api_key: Zeroizing::new(cfg.ai.stt_api_key.trim().to_string()),
        model: cfg.ai.stt_model.trim().to_string(),
        endpoint_profile: EndpointProfile::from_config(&cfg.voice.stt_endpoint_profile),
        base_url: cfg.ai.stt_base_url.clone(),
        language: cfg.voice.default_lang.clone(),
        vocabulary: crate::config::vocabulary_by_usage(&cfg.voice),
    };

    let session_id = hub.reserve_with_preroll(decode_preroll(preroll.as_deref()))?;

    let ws_stream = match backend.connect(&stream_cfg).await {
        Ok(stream) => stream,
        Err(e) => {
            hub.abort_reserve(session_id);
            return Err(e);
        }
    };

    // F19: single-channel handoff. The placeholder session's receiver and
    // sender are THE loop's channel — no second channel is created, so
    // nothing is ever swapped and the microsecond drain race cannot exist.
    // Chunks queued during the connect window sit in this same channel and
    // flow out of the loop's live arm in FIFO order once the handshake lands.
    // DSS-02: scoped to OUR id. A take cancelled during the connect has its
    // reservation cancelled (`stt_stream_cancel(None)`); a newer take may
    // already hold the slot by now and must not be mistaken for ours. The
    // sender and the byte budget (DSS-08) come out of one lock.
    let (cmd_tx, chunk_budget) = match hub.chunk_sender_and_budget_for(Some(session_id))? {
        Some(route) => route,
        None => {
            hub.abort_reserve(session_id);
            return Err("Stream session vanished during start.".into());
        }
    };
    let cmd_rx = match hub.take_pending_rx(session_id) {
        Some(rx) => rx,
        None => {
            hub.abort_reserve(session_id);
            return Err("Stream session vanished during start.".into());
        }
    };

    let (finish_tx, finish_rx) = oneshot::channel::<Result<StreamOutput, String>>();
    let assembler = Arc::new(Mutex::new(TranscriptAssembler::new()));

    let task_handle = tauri::async_runtime::spawn(run_stream_loop(
        ws_stream,
        backend,
        stream_cfg,
        CmdInbox {
            rx: cmd_rx,
            budget: chunk_budget.clone(),
        },
        assembler.clone(),
        finish_tx,
        app,
    ));

    let session = StreamSession {
        id: session_id,
        cmd_tx,
        chunk_budget,
        pending_rx: Mutex::new(None),
        finish_rx: Mutex::new(Some(finish_rx)),
        assembler,
        task_handle,
    };

    hub.complete_reserve(session_id, session)?;

    crate::log::info(&format!(
        "stt stream start: provider={} model={}",
        backend.id(),
        cfg.ai.stt_model.trim()
    ));
    Ok(session_id)
}

#[tauri::command(async)]
pub async fn stt_stream_chunk(
    hub: State<'_, StreamHub>,
    session_id: Option<u64>,
    audio: String,
) -> Result<(), String> {
    // Chunk gate BEFORE the decode (F16-21: the per-chunk cap must not be the
    // whole-take cap, and it must not be paid in decoded memory either). The
    // old order admitted a whole-take-sized request, allocated its decoded
    // buffer, and only then failed the 2 MB chunk check; real chunks are
    // ~6 KB, so anything past the encoded bound is hostile and refused
    // without decoding.
    let max_chunk_b64 = max_chunk_b64_len();
    if audio.len() > max_chunk_b64 {
        return Err("Audio chunk is too large.".into());
    }

    // The chunk cap is far below the whole-take cap, which the session
    // enforces on the running total.
    use base64::{engine::general_purpose, Engine as _};
    let bytes = general_purpose::STANDARD
        .decode(&audio)
        .map_err(|e| format!("Invalid base64 audio: {e}"))?;

    if bytes.len() > MAX_CHUNK_BYTES {
        return Err("Audio chunk is too large.".into());
    }

    let route = hub.chunk_sender_and_budget_for(session_id)?;

    if let Some((cmd_tx, budget)) = route {
        match enqueue_chunk(&cmd_tx, &budget, bytes) {
            Ok(()) => {
                CHUNK_DROPS.record_send();
                Ok(())
            }
            // DSS-08: a chunk the session's byte budget has no room for is
            // dropped exactly like one the full queue refuses.
            Err(ChunkQueueError::Full | ChunkQueueError::OverBudget) => {
                // HC-FRZ (field 2026-09-26): a renderer-side runaway pushed
                // thousands of calls per second into this arm; per-call warn
                // lines saturated the machine. Rate-limit the log, and let
                // sustained drops error the session so the renderer's
                // failure path ends the take instead of flooding forever.
                CHUNK_DROPS.warn_if_due();
                if let Some(err) = CHUNK_DROPS.record_drop() {
                    return Err(err);
                }
                Ok(())
            }
            Err(ChunkQueueError::Closed) => Err("Stream task has stopped.".into()),
        }
    } else if session_id.is_some() {
        // The id names a take that is already gone (finished, cancelled, or
        // superseded). Dropping is correct; erroring here would bill the
        // dead-stream breaker of whatever take is live for one trailing
        // chunk of a take that ended.
        crate::log::warn("stt_stream_chunk: session no longer active; dropping a trailing chunk");
        Ok(())
    } else {
        Err("No active stream session.".into())
    }
}

/// Queues one session command, bounded (F5-03a). A loop wedged inside
/// `ws.send` with an already-full 32-chunk queue never drains the channel;
/// an unbounded `send` would park finish/cancel before their result
/// timeouts ever started — the same hang F5-03 closed for the await, via
/// the other door. Returns false when the command could not be queued
/// (timeout, or the channel closed because the loop is already gone); the
/// caller then aborts the task, which is the actual recovery.
pub async fn send_cmd_bounded(tx: &mpsc::Sender<StreamCmd>, cmd: StreamCmd) -> bool {
    matches!(
        tokio::time::timeout(CMD_SEND_TIMEOUT, tx.send(cmd)).await,
        Ok(Ok(()))
    )
}

#[tauri::command(async)]
pub async fn stt_stream_finish(
    session_id: u64,
    hub: State<'_, StreamHub>,
    core: State<'_, crate::Core>,
    app: AppHandle,
    mode: String,
    segment: String,
    style: Option<String>,
) -> Result<VoiceResult, String> {
    crate::voice::validate_take_labels(&mode, &segment)?;
    crate::app_style::validate_style(style.as_deref())?;
    // M9: the "Transcribing" phase starts here; a cancel from now on drops the result.
    let cancel_epoch_at_start = crate::voice::cancel_epoch();
    // F16-22: finish only the session this take started; a superseded take
    // must not consume a newer session's result.
    let session = hub
        .take_session_if(session_id)
        .ok_or_else(|| "No active stream session.".to_string())?;

    // The send is bounded for the same reason as the rx await below: a wedged
    // loop with a full queue must not park this command on the channel. On a
    // failed queue the loop cannot finish anyway — abort so the rx branch
    // below surfaces the failure instead of waiting on a dead channel.
    if !send_cmd_bounded(&session.cmd_tx, StreamCmd::Finish).await {
        session.task_handle.abort();
    }

    let rx = {
        let mut g = session.finish_rx.lock().map_err(|e| e.to_string())?;
        g.take()
            .ok_or_else(|| "Stream session finish channel already taken.".to_string())?
    };

    // Bounded on purpose: the Finish arm's ws.send sits outside the live
    // loop's read-idle select (180 s since F16-04B — FA-06: an earlier
    // version of this comment still said 15 s), and tungstenite has no
    // request timeout of its own (reqwest's does not apply). A silent TCP
    // drop after wifi loss or sleep used to leave this await pending until
    // the OS stopped retransmitting, with the pill stuck on
    // "Transcribing..." (F5-03). Abort the wedged loop so a dead socket
    // cannot outlive the take either.
    let stream_res = match tokio::time::timeout(Duration::from_secs(20), rx).await {
        Ok(Ok(inner)) => {
            let (level, line) = stream_finish_log_line(&inner);
            crate::log::log(level, &line);
            inner
        }
        Ok(Err(_)) => {
            session.task_handle.abort();
            crate::log::warn("stt stream finish: loop terminated before finishing");
            salvage_aborted_assembly(
                &session.assembler,
                "Stream session task terminated before finishing.",
            )
        }
        Err(_) => {
            session.task_handle.abort();
            crate::log::warn("stt stream finish: timed out");
            salvage_aborted_assembly(&session.assembler, "Streaming finish timed out.")
        }
    };
    let stream_out = stream_res?;

    let result = finish_and_post_process(
        stream_out,
        &core,
        &app,
        &mode,
        &segment,
        style.as_deref(),
        cancel_epoch_at_start,
    )
    .await;
    if let Some(line) = stream_refused_log_line(&result) {
        crate::log::warn(&line);
    }
    result
}

/// The rolling-log line for the stream loop's own finish result. A loop that
/// ended in an error (the provider closed with no text, an oversized frame)
/// used to log "ok chars=0", hiding why the take failed. The reason can carry
/// a provider close frame, so it is bounded like every network-authored line.
pub(crate) fn stream_finish_log_line(
    result: &Result<StreamOutput, String>,
) -> (crate::log::Level, String) {
    match result {
        Ok(out) => (
            crate::log::Level::Info,
            format!("stt stream finish: ok chars={}", out.text.chars().count()),
        ),
        Err(reason) => (
            crate::log::Level::Warn,
            format!(
                "stt stream finish: failed: {}",
                crate::log::bounded_provider_detail(reason)
            ),
        ),
    }
}

/// The rolling-log line for a take the post-processing step refused (no
/// usable text, an oversized transcript); its errors are the app's own
/// messages, never transcript text.
pub(crate) fn stream_refused_log_line(result: &Result<VoiceResult, String>) -> Option<String> {
    result.as_ref().err().map(|reason| {
        format!(
            "stt stream finish: refused: {}",
            crate::log::bounded_provider_detail(reason)
        )
    })
}

/// Graceful cancel: the loop's `StreamCmd::Cancel` arm is the only path that
/// closes the websocket with a proper handshake. An unconditional
/// `task_handle.abort()` microseconds after queueing the command meant the
/// abort always won the race — every cancel tore the socket down abnormally
/// and the careful `ws.close()` arm was dead code. Give the loop a bounded
/// window to run its close; abort stays the recovery for a loop that cannot.
pub async fn cancel_session_gracefully(session: StreamSession, grace: Duration) {
    if send_cmd_bounded(&session.cmd_tx, StreamCmd::Cancel).await {
        let mut handle = session.task_handle;
        if tokio::time::timeout(grace, &mut handle).await.is_err() {
            crate::log::warn(
                "stt_stream_cancel: graceful close timed out; aborting the stream task",
            );
            handle.abort();
        }
    } else {
        crate::log::warn("stt_stream_cancel: command not queued; aborting the stream task");
        session.task_handle.abort();
    }
}

#[tauri::command(async)]
pub async fn stt_stream_cancel(
    session_id: Option<u64>,
    hub: State<'_, StreamHub>,
) -> Result<(), String> {
    cancel_requested_session(&hub, session_id).await;
    Ok(())
}

/// `Some(id)`: cancel only the session this take started. A stale cancel from
/// a take superseded mid-connect must not kill a newer session (F16-22).
/// `None` (DSS-02): the take was cancelled before `stt_stream_start` handed
/// it an id; cancel the session if it is still in its handshake, and do
/// nothing when there is none or the only session is already running.
pub(super) async fn cancel_requested_session(hub: &StreamHub, session_id: Option<u64>) {
    match session_id {
        Some(id) => {
            if let Some(session) = hub.take_session_if(id) {
                cancel_session_gracefully(session, CANCEL_GRACE_TIMEOUT).await;
                crate::log::info(&format!("stt_stream_cancel: session {id} cancelled"));
            } else {
                crate::log::warn(&format!(
                    "stt_stream_cancel: session {id} not active; ignoring"
                ));
            }
        }
        None => {
            if hub.cancel_reserved() {
                crate::log::info("stt_stream_cancel: cancelled a session still in its handshake");
            } else {
                crate::log::info("stt_stream_cancel: no handshake in flight; ignoring");
            }
        }
    }
}
