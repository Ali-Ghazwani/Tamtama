//! Real-time streaming Speech-to-Text engine and provider registry.
//!
//! Design decisions D-1 through D-7:
//! - D-1: Backend WS bridge (Rust) ensures API keys never reach the renderer.
//! - D-2: Streaming acts as an accelerator over the synchronous fallback path.
//! - D-3: Single WS session per take enforced in Rust via `StreamHub`.
//! - D-4: Streaming taps the shared persistent AudioContext (never a new one).
//! - D-5: Non-blocking backpressure — a bounded command queue (256 slots
//!   since FS-101, so a slow connect window cannot drop the take's opening
//!   words; a renderer flood still hits Full and the drop breaker).
//! - D-6: Presets/config; `{models:[{id}]}` catalog; tokens concatenated as-is.
//! - D-7: End-of-audio is an empty TEXT frame; the finish drain is
//!   inbound-aware (8 s hard cap) and adopts the live hypothesis when the
//!   server's finalize loses the race.
//!
//! Local safety bounds outside those decisions: `MAX_AUDIO_BYTES` (25 MB,
//! mirroring voice.rs's sync cap).

mod assembler;
mod audio;
mod backend;
mod chunks;
mod commands;
mod finish;
mod hub;
mod limits;
mod run_loop;
mod transport;
mod types;

pub use self::backend::{missing_language_reason, streaming_backend, StreamingSttBackend};
pub(crate) use self::commands::{
    __cmd__stt_stream_cancel, __cmd__stt_stream_chunk, __cmd__stt_stream_finish,
    __cmd__stt_stream_start, __tauri_command_name_stt_stream_cancel,
    __tauri_command_name_stt_stream_chunk, __tauri_command_name_stt_stream_finish,
    __tauri_command_name_stt_stream_start,
};
pub use self::commands::{
    stt_stream_cancel, stt_stream_chunk, stt_stream_finish, stt_stream_start,
};
pub use self::hub::StreamHub;
pub use self::limits::CANCEL_GRACE_TIMEOUT;
pub(crate) use self::transport::{connect_error_text, send_bounded, ws_base_url, ws_config};
pub use self::types::{
    EndpointProfile, StreamAudioSpec, SttStreamConfig, TranscriptEvent, WsStream,
};

pub mod assemblyai;

pub mod deepgram;

pub mod elevenlabs;

pub mod openai_rt;

pub mod soniox;

pub mod speechmatics;

/// The whole `stt_stream` module's source (submodules first, the root last, so
/// the root's `#[cfg(test)]` tail is the final thing in it). The source-pin
/// tests read this, so a pinned line passes wherever it lives.
#[cfg(test)]
pub(crate) const MODULE_SOURCE: &str = concat!(
    include_str!("types.rs"),
    include_str!("limits.rs"),
    include_str!("chunks.rs"),
    include_str!("transport.rs"),
    include_str!("backend.rs"),
    include_str!("audio.rs"),
    include_str!("assembler.rs"),
    include_str!("hub.rs"),
    include_str!("run_loop.rs"),
    include_str!("finish.rs"),
    include_str!("commands.rs"),
    include_str!("mod.rs"),
);

// Items the tests below reach through `use super::*`.
#[cfg(test)]
use self::assembler::salvage_aborted_assembly;
#[cfg(test)]
use self::assembler::TranscriptAssembler;
#[cfg(test)]
use self::audio::{
    resample_pcm16, resample_pcm16_continuing, AudioFramer, AudioPacer, ResampleState,
};
#[cfg(test)]
use self::chunks::{enqueue_chunk, max_chunk_b64_len, ChunkQueueError, MAX_CHUNK_BYTES};
#[cfg(test)]
use self::chunks::{ChunkByteBudget, ChunkDropBreaker, CmdInbox, MAX_QUEUED_CHUNK_BYTES};
#[cfg(test)]
use self::commands::{cancel_requested_session, decode_preroll, PREROLL_MAX_BYTES};
#[cfg(test)]
use self::commands::{
    cancel_session_gracefully, send_cmd_bounded, stream_finish_log_line, stream_refused_log_line,
};
#[cfg(test)]
use self::finish::usable_stream_text;
#[cfg(test)]
use self::finish::{post_process_stream_text, StreamPost};
#[cfg(test)]
use self::hub::{StreamCmd, StreamOutput, StreamSession};
#[cfg(test)]
use self::limits::{
    CMD_SEND_TIMEOUT, MAX_AUDIO_BYTES, MAX_INBOUND_FRAME_BYTES, MAX_INBOUND_TOTAL_BYTES,
    READ_IDLE_TIMEOUT,
};
#[cfg(test)]
use self::run_loop::run_stream_loop;
#[cfg(test)]
use self::transport::{close_bounded, SendFailure, WS_SEND_TIMEOUT};
#[cfg(test)]
use self::transport::{AudioSendBreaker, KeepaliveBreaker};
#[cfg(test)]
use crate::voice::{PipelineNotice, VoiceResult};
#[cfg(test)]
use futures_util::{Sink, SinkExt, Stream, StreamExt};
#[cfg(test)]
use std::sync::{Arc, Mutex};
#[cfg(test)]
use std::time::Duration;
#[cfg(test)]
use tokio::sync::{mpsc, oneshot};
#[cfg(test)]
pub use tokio_tungstenite::tungstenite::Message;
#[cfg(test)]
use zeroize::Zeroizing;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod caps_drift_tests;

#[cfg(test)]
mod preroll_tests {
    use super::*;
    use base64::{engine::general_purpose, Engine as _};

    fn b64(bytes: &[u8]) -> String {
        general_purpose::STANDARD.encode(bytes)
    }

    #[test]
    fn no_preroll_decodes_to_none() {
        assert_eq!(decode_preroll(None), None);
        assert_eq!(decode_preroll(Some("")), None);
    }

    #[test]
    fn preroll_decodes_pcm_bytes() {
        assert_eq!(
            decode_preroll(Some(&b64(&[1, 2, 3, 4]))),
            Some(vec![1, 2, 3, 4])
        );
    }

    #[test]
    fn preroll_drops_a_trailing_odd_byte() {
        // PCM16: a half sample would shift every later sample's byte order.
        assert_eq!(decode_preroll(Some(&b64(&[1, 2, 3]))), Some(vec![1, 2]));
    }

    #[test]
    fn invalid_preroll_is_ignored_not_fatal() {
        // A bad pre-roll must never cost the take itself.
        assert_eq!(decode_preroll(Some("@@not base64@@")), None);
    }

    #[test]
    fn preroll_is_capped_to_its_newest_bytes() {
        // 2 s of 16 kHz PCM16 = 64,000 bytes; anything older is dropped.
        assert_eq!(PREROLL_MAX_BYTES, 64_000);
        let mut long = vec![0u8; 70_000];
        long[69_998] = 7;
        long[69_999] = 9;
        long[6_000] = 5; // first kept byte
        let out = decode_preroll(Some(&b64(&long))).expect("kept");
        assert_eq!(out.len(), 64_000);
        assert_eq!(out[0], 5);
        assert_eq!(&out[63_998..], &[7, 9]);
    }

    #[test]
    fn a_preroll_exactly_at_the_cap_is_kept_whole() {
        let exact = vec![3u8; PREROLL_MAX_BYTES];
        assert_eq!(decode_preroll(Some(&b64(&exact))), Some(exact));
    }

    #[test]
    fn a_payload_of_exactly_twice_the_cap_is_decoded_and_trimmed() {
        // The hostile gate refuses only payloads LARGER than twice the cap;
        // exactly twice the cap is a legitimate (if long) pre-roll.
        let mut twice = vec![0u8; 2 * PREROLL_MAX_BYTES];
        twice[PREROLL_MAX_BYTES] = 4; // first byte of the newest half
        let out = decode_preroll(Some(&b64(&twice))).expect("accepted");
        assert_eq!(out.len(), PREROLL_MAX_BYTES);
        assert_eq!(out[0], 4);
    }

    #[test]
    fn an_oversized_preroll_payload_is_refused_without_decoding() {
        let huge = "A".repeat(PREROLL_MAX_BYTES * 4);
        assert_eq!(decode_preroll(Some(&huge)), None);
    }

    #[tokio::test]
    async fn reserve_queues_the_preroll_ahead_of_every_chunk() {
        let hub = StreamHub::new();
        let id = hub
            .reserve_with_preroll(Some(vec![10, 11]))
            .expect("reserve succeeds");
        let tx = hub
            .chunk_sender_for(None)
            .expect("sender")
            .expect("session present");
        tx.try_send(StreamCmd::Chunk(vec![20, 21])).expect("queued");

        let mut queued = hub.take_pending_rx(id).expect("pending rx");
        match queued.recv().await {
            Some(StreamCmd::Chunk(bytes)) => assert_eq!(bytes, vec![10, 11]),
            _ => panic!("the pre-roll must be the first queued audio"),
        }
        match queued.recv().await {
            Some(StreamCmd::Chunk(bytes)) => assert_eq!(bytes, vec![20, 21]),
            _ => panic!("the live chunk follows the pre-roll"),
        }
    }

    #[tokio::test]
    async fn reserve_without_preroll_queues_nothing() {
        let hub = StreamHub::new();
        let id = hub.reserve_with_preroll(None).expect("reserve succeeds");
        let mut queued = hub.take_pending_rx(id).expect("pending rx");
        assert!(queued.try_recv().is_err());
    }

    #[tokio::test]
    async fn a_refused_reserve_does_not_queue_its_preroll_anywhere() {
        let hub = StreamHub::new();
        let first = hub.reserve().expect("first reserve");
        assert!(hub.reserve_with_preroll(Some(vec![1, 2])).is_err());
        let mut queued = hub.take_pending_rx(first).expect("pending rx");
        assert!(
            queued.try_recv().is_err(),
            "a busy refusal must not leak its pre-roll into the live session"
        );
    }

    #[test]
    fn stt_stream_start_hands_the_preroll_to_the_reservation() {
        let src = crate::stt_stream::MODULE_SOURCE;
        let prod = src.split("#[cfg(test)]").next().unwrap_or("");
        let start = prod
            .split("pub async fn stt_stream_start")
            .nth(1)
            .expect("stt_stream_start exists")
            .split("#[tauri::command")
            .next()
            .expect("bounded");
        assert!(start.contains("preroll: Option<String>"));
        assert!(start.contains("hub.reserve_with_preroll(decode_preroll(preroll.as_deref()))"));
        assert!(start.contains("vocabulary: crate::config::vocabulary_by_usage(&cfg.voice)"));
    }

    // DSS-08: the command queue is bounded by count (256) AND by bytes.
    mod chunk_byte_budget {
        use super::*;

        const CAP: usize = MAX_QUEUED_CHUNK_BYTES;

        #[test]
        fn the_encoded_chunk_gate_is_the_base64_length_of_a_maximal_chunk() {
            // 2 MiB = 2,097,152 bytes -> 699,051 three-byte groups -> 4 chars each.
            assert_eq!(max_chunk_b64_len(), 2_796_204);
            // The gate must admit exactly what a legitimate maximal chunk encodes to.
            let maximal = vec![0u8; MAX_CHUNK_BYTES];
            let encoded = general_purpose::STANDARD.encode(&maximal);
            assert_eq!(encoded.len(), max_chunk_b64_len());
            // One group more is no legitimate chunk.
            let over = vec![0u8; MAX_CHUNK_BYTES + 3];
            assert!(general_purpose::STANDARD.encode(&over).len() > max_chunk_b64_len());
        }

        #[test]
        fn the_cap_is_eight_mebibytes() {
            assert_eq!(CAP, 8 * 1024 * 1024);
        }

        #[test]
        fn accepts_up_to_the_cap_exactly_and_refuses_the_next_byte() {
            let budget = ChunkByteBudget::default();
            assert!(budget.try_reserve(CAP - 1));
            assert!(budget.try_reserve(1), "exactly the cap is still allowed");
            assert_eq!(budget.queued(), CAP);
            assert!(!budget.try_reserve(1), "one byte past the cap is refused");
            assert_eq!(budget.queued(), CAP, "a refusal changes nothing");
        }

        #[test]
        fn a_single_reservation_larger_than_the_cap_is_refused() {
            let budget = ChunkByteBudget::default();
            assert!(!budget.try_reserve(CAP + 1));
            assert_eq!(budget.queued(), 0);
        }

        #[test]
        fn a_huge_reservation_cannot_overflow_the_counter() {
            let budget = ChunkByteBudget::default();
            assert!(budget.try_reserve(5));
            assert!(!budget.try_reserve(usize::MAX));
            assert_eq!(budget.queued(), 5);
        }

        #[test]
        fn a_zero_byte_reservation_is_always_granted() {
            let budget = ChunkByteBudget::default();
            assert!(budget.try_reserve(CAP));
            assert!(budget.try_reserve(0));
            assert_eq!(budget.queued(), CAP);
        }

        #[test]
        fn release_frees_room_for_new_reservations() {
            let budget = ChunkByteBudget::default();
            assert!(budget.try_reserve(CAP));
            assert!(!budget.try_reserve(1000));
            budget.release(1000);
            assert_eq!(budget.queued(), CAP - 1000);
            assert!(budget.try_reserve(1000));
            assert!(!budget.try_reserve(1));
        }

        #[test]
        fn releasing_more_than_is_held_never_underflows() {
            let budget = ChunkByteBudget::default();
            assert!(budget.try_reserve(10));
            budget.release(25);
            assert_eq!(budget.queued(), 0, "saturates at zero, no wrap-around");
            assert!(
                budget.try_reserve(CAP),
                "a wrapped counter would refuse everything"
            );
            budget.release(1);
            let fresh = ChunkByteBudget::default();
            fresh.release(7);
            assert_eq!(fresh.queued(), 0);
        }

        #[test]
        fn an_interleaved_sequence_tracks_the_exact_total() {
            let budget = ChunkByteBudget::default();
            assert!(budget.try_reserve(3_000_000));
            assert!(budget.try_reserve(4_000_000));
            assert!(
                !budget.try_reserve(2_000_000),
                "9 MB does not fit under 8 MiB"
            );
            budget.release(3_000_000);
            assert!(budget.try_reserve(2_000_000));
            assert_eq!(budget.queued(), 6_000_000);
            budget.release(6_000_000);
            assert_eq!(budget.queued(), 0);
        }

        #[test]
        fn clones_share_one_counter() {
            let producer = ChunkByteBudget::default();
            let consumer = producer.clone();
            assert!(producer.try_reserve(100));
            assert_eq!(consumer.queued(), 100);
            consumer.release(100);
            assert_eq!(producer.queued(), 0);
        }

        #[test]
        fn concurrent_reservations_never_exceed_the_cap() {
            let budget = ChunkByteBudget::default();
            let one_mib = 1024 * 1024;
            let mut workers = Vec::new();
            for _ in 0..8 {
                let budget = budget.clone();
                workers.push(std::thread::spawn(move || {
                    let mut granted = 0u32;
                    for _ in 0..2000 {
                        if budget.try_reserve(one_mib) {
                            assert!(budget.queued() <= CAP, "the cap was exceeded");
                            granted += 1;
                            budget.release(one_mib);
                        }
                    }
                    granted
                }));
            }
            let total: u32 = workers.into_iter().map(|w| w.join().expect("worker")).sum();
            assert!(total > 0, "somebody must have been granted room");
            assert_eq!(budget.queued(), 0, "every grant was released");
        }

        fn channel_with_budget(
            slots: usize,
        ) -> (mpsc::Sender<StreamCmd>, mpsc::Receiver<StreamCmd>) {
            mpsc::channel(slots)
        }

        #[test]
        fn only_four_two_mebibyte_chunks_fit_not_two_hundred_fifty_six() {
            let budget = ChunkByteBudget::default();
            let (tx, _rx) = channel_with_budget(256);
            let mut accepted = 0;
            let mut over_budget = 0;
            for _ in 0..256 {
                match enqueue_chunk(&tx, &budget, vec![0u8; MAX_CHUNK_BYTES]) {
                    Ok(()) => accepted += 1,
                    Err(ChunkQueueError::OverBudget) => over_budget += 1,
                    Err(other) => panic!("unexpected refusal: {other:?}"),
                }
            }
            assert_eq!(accepted, 4, "8 MiB holds four 2 MiB chunks");
            assert_eq!(over_budget, 252);
            assert_eq!(budget.queued(), 4 * MAX_CHUNK_BYTES);
        }

        #[test]
        fn a_connect_window_of_two_hundred_real_chunks_all_fits() {
            let budget = ChunkByteBudget::default();
            let (tx, mut rx) = channel_with_budget(256);
            for i in 0..200u16 {
                enqueue_chunk(&tx, &budget, vec![i as u8; 6 * 1024])
                    .expect("a real-sized connect-window chunk must never be refused");
            }
            assert_eq!(budget.queued(), 200 * 6 * 1024);
            let mut delivered = 0;
            while rx.try_recv().is_ok() {
                delivered += 1;
            }
            assert_eq!(delivered, 200);
        }

        #[test]
        fn all_two_hundred_fifty_six_slots_of_real_chunks_fit_the_budget() {
            let budget = ChunkByteBudget::default();
            let (tx, _rx) = channel_with_budget(256);
            for _ in 0..256 {
                enqueue_chunk(&tx, &budget, vec![0u8; 6 * 1024]).expect("fits");
            }
            assert!(matches!(
                enqueue_chunk(&tx, &budget, vec![0u8; 6 * 1024]),
                Err(ChunkQueueError::Full)
            ));
        }

        #[test]
        fn a_budget_refused_chunk_leaves_the_counter_untouched() {
            let budget = ChunkByteBudget::default();
            let (tx, _rx) = channel_with_budget(8);
            for _ in 0..4 {
                enqueue_chunk(&tx, &budget, vec![0u8; MAX_CHUNK_BYTES]).expect("fits");
            }
            let before = budget.queued();
            assert!(matches!(
                enqueue_chunk(&tx, &budget, vec![0u8; 1]),
                Err(ChunkQueueError::OverBudget)
            ));
            assert_eq!(budget.queued(), before);
        }

        #[test]
        fn a_full_queue_refusal_gives_its_reservation_back() {
            let budget = ChunkByteBudget::default();
            let (tx, _rx) = channel_with_budget(1);
            enqueue_chunk(&tx, &budget, vec![0u8; 100]).expect("first fits the slot");
            assert!(matches!(
                enqueue_chunk(&tx, &budget, vec![0u8; 250]),
                Err(ChunkQueueError::Full)
            ));
            assert_eq!(budget.queued(), 100, "only the queued chunk stays counted");
        }

        #[test]
        fn a_closed_queue_refusal_gives_its_reservation_back() {
            let budget = ChunkByteBudget::default();
            let (tx, rx) = channel_with_budget(4);
            drop(rx);
            assert!(matches!(
                enqueue_chunk(&tx, &budget, vec![0u8; 100]),
                Err(ChunkQueueError::Closed)
            ));
            assert_eq!(budget.queued(), 0);
        }

        #[test]
        fn the_producer_treats_a_budget_refusal_like_a_full_queue() {
            let src = crate::stt_stream::MODULE_SOURCE;
            let prod = src.split("#[cfg(test)]").next().unwrap_or("");
            let start = prod
                .find("pub async fn stt_stream_chunk")
                .expect("stt_stream_chunk exists");
            let end = prod[start..]
                .find("pub async fn send_cmd_bounded")
                .expect("bounded by send_cmd_bounded")
                + start;
            let body = &prod[start..end];
            assert!(
                body.contains("enqueue_chunk("),
                "the byte budget gate is missing"
            );
            assert!(
                body.contains("ChunkQueueError::Full | ChunkQueueError::OverBudget"),
                "an over-budget chunk must share the Full arm (warn + breaker)"
            );
        }

        #[tokio::test]
        async fn the_preroll_counts_against_the_session_budget() {
            let hub = StreamHub::new();
            let id = hub
                .reserve_with_preroll(Some(vec![0u8; 1234]))
                .expect("reserve succeeds");
            let (_tx, budget) = hub
                .chunk_sender_and_budget_for(Some(id))
                .expect("lock")
                .expect("session present");
            assert_eq!(budget.queued(), 1234);

            let empty = StreamHub::new();
            let _ = empty.reserve_with_preroll(None).expect("reserve");
            let (_tx, budget) = empty
                .chunk_sender_and_budget_for(None)
                .expect("lock")
                .expect("session present");
            assert_eq!(budget.queued(), 0);
        }

        #[tokio::test]
        async fn the_budget_is_scoped_to_its_session_id() {
            let hub = StreamHub::new();
            let id = hub.reserve().expect("reserve");
            assert!(hub
                .chunk_sender_and_budget_for(Some(id + 999))
                .expect("lock")
                .is_none());
            assert!(hub
                .chunk_sender_and_budget_for(None)
                .expect("lock")
                .is_some());
        }

        #[test]
        fn the_loop_and_the_started_session_share_the_reservations_budget() {
            let src = crate::stt_stream::MODULE_SOURCE;
            let prod = src.split("#[cfg(test)]").next().unwrap_or("");
            let start = prod
                .split("pub async fn stt_stream_start")
                .nth(1)
                .expect("stt_stream_start exists")
                .split("#[tauri::command")
                .next()
                .expect("bounded");
            assert!(
                start.contains("chunk_budget"),
                "the real session needs the budget"
            );
            assert!(
                start.contains("budget,") || start.contains("chunk_budget.clone()"),
                "the loop must receive the same budget"
            );
        }
    }

    // DSS-02: cancelling a take whose handshake has not produced an id yet.
    mod cancel_during_handshake {
        use super::*;

        #[tokio::test]
        async fn none_cancels_a_session_that_is_still_reserved() {
            let hub = StreamHub::new();
            let id = hub.reserve().expect("reserve");
            cancel_requested_session(&hub, None).await;
            assert!(!hub.is_active(), "the reservation must be released");
            assert!(
                hub.take_pending_rx(id).is_none(),
                "the in-flight start must find its session gone"
            );
            assert!(hub
                .chunk_sender_and_budget_for(Some(id))
                .expect("lock")
                .is_none());
        }

        #[tokio::test]
        async fn none_with_no_session_does_nothing() {
            let hub = StreamHub::new();
            cancel_requested_session(&hub, None).await;
            assert!(!hub.is_active());
            // A later start still works.
            assert!(hub.reserve().is_ok());
        }

        #[tokio::test]
        async fn none_never_cancels_a_running_session() {
            let hub = StreamHub::new();
            let id = hub.reserve().expect("reserve");
            // The real loop took the receiver over: the session is running.
            let _rx = hub.take_pending_rx(id).expect("loop takes the receiver");
            cancel_requested_session(&hub, None).await;
            assert!(hub.is_active(), "a running session is not a handshake");
        }

        #[tokio::test]
        async fn cancel_reserved_reports_whether_it_cancelled_anything() {
            let hub = StreamHub::new();
            assert!(!hub.cancel_reserved(), "nothing to cancel");
            let id = hub.reserve().expect("reserve");
            let rx = hub.take_pending_rx(id).expect("running");
            assert!(!hub.cancel_reserved(), "running sessions are not cancelled");
            drop(rx);
            let hub2 = StreamHub::new();
            hub2.reserve().expect("reserve");
            assert!(hub2.cancel_reserved());
            assert!(!hub2.cancel_reserved(), "second call finds nothing");
        }

        #[tokio::test]
        async fn some_id_still_cancels_exactly_that_session() {
            let hub = StreamHub::new();
            let id = hub.reserve().expect("reserve");
            cancel_requested_session(&hub, Some(id + 999)).await;
            assert!(hub.is_active(), "a superseded id must not cancel the slot");
            cancel_requested_session(&hub, Some(id)).await;
            assert!(!hub.is_active(), "the owning id cancels its session");
        }

        #[tokio::test]
        async fn some_id_cancels_a_running_session() {
            let hub = StreamHub::new();
            let id = hub.reserve().expect("reserve");
            let _rx = hub.take_pending_rx(id).expect("running");
            cancel_requested_session(&hub, Some(id)).await;
            assert!(!hub.is_active());
        }

        #[tokio::test]
        async fn a_new_reservation_after_a_cancelled_one_is_not_cancelled_by_the_old_start() {
            let hub = StreamHub::new();
            let old = hub.reserve().expect("reserve");
            cancel_requested_session(&hub, None).await;
            let newer = hub.reserve().expect("slot is free again");
            assert_ne!(old, newer);
            // The cancelled start wakes up and checks its own id only.
            assert!(hub.take_pending_rx(old).is_none());
            assert!(hub.is_active(), "the newer reservation is untouched");
        }

        #[test]
        fn the_command_accepts_an_optional_session_id() {
            let src = crate::stt_stream::MODULE_SOURCE;
            let prod = src.split("#[cfg(test)]").next().unwrap_or("");
            assert!(
                prod.contains("pub async fn stt_stream_cancel(\n    session_id: Option<u64>,")
                    || prod.contains("pub async fn stt_stream_cancel(session_id: Option<u64>,")
            );
        }
    }
}
