//! Audio chunk intake: size caps, the queued-bytes budget and drop accounting.

use super::hub::StreamCmd;
use super::limits::MAX_AUDIO_BYTES;
use std::sync::Arc;
use tokio::sync::mpsc;

/// HC-FRZ (field 2026-09-26): sustained `stt_stream_chunk` queue-full drops
/// mean nothing is draining audio — a wedged loop, or a renderer-side
/// runaway. Real audio batch-flushes ~5 calls/s into a 256-slot queue, so
/// LIMIT consecutive drops cannot be healthy traffic; erroring there lets
/// the renderer's existing failure path end the take, bounding any flood.
#[derive(Default)]
pub struct ChunkDropBreaker {
    consecutive: std::sync::atomic::AtomicU32,
    logged: std::sync::atomic::AtomicBool,
}

impl ChunkDropBreaker {
    pub const LIMIT: u32 = 24;

    pub(super) fn record_send(&self) {
        self.consecutive
            .store(0, std::sync::atomic::Ordering::SeqCst);
        self.logged
            .store(false, std::sync::atomic::Ordering::SeqCst);
    }

    pub(super) fn record_drop(&self) -> Option<String> {
        let n = self
            .consecutive
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1;
        if n >= Self::LIMIT {
            self.consecutive
                .store(0, std::sync::atomic::Ordering::SeqCst);
            return Some("The speech stream stopped accepting audio.".into());
        }
        None
    }

    pub(super) fn warn_if_due(&self) {
        if !self.logged.swap(true, std::sync::atomic::Ordering::SeqCst) {
            crate::log::warn(
                "stt_stream_chunk: bounded queue full; dropping frames (rate-limited)",
            );
        }
    }
}

pub(super) static CHUNK_DROPS: ChunkDropBreaker = ChunkDropBreaker {
    consecutive: std::sync::atomic::AtomicU32::new(0),
    logged: std::sync::atomic::AtomicBool::new(false),
};

/// Largest single decoded audio chunk `stt_stream_chunk` accepts (F16-21).
/// Real chunks are ~6 KB; anything near this is hostile or a runaway.
pub(super) const MAX_CHUNK_BYTES: usize = 2 * 1024 * 1024;

const _: () = assert!(MAX_CHUNK_BYTES < MAX_AUDIO_BYTES);

/// Length of the base64 text a maximal chunk encodes to; the gate that runs
/// before the decode refuses anything longer.
pub(super) fn max_chunk_b64_len() -> usize {
    MAX_CHUNK_BYTES.div_ceil(3) * 4
}

/// DSS-08: per-session ceiling on the audio bytes waiting in the command
/// queue. The queue is also bounded by count (256 slots), but 256 chunks of
/// `MAX_CHUNK_BYTES` would be 512 MiB. Real traffic is ~6 KB per chunk (the
/// connect window holds ~200 of them, ~1.2 MB) and the pre-roll is capped at
/// 64,000 bytes, so 8 MiB is far above anything healthy.
pub const MAX_QUEUED_CHUNK_BYTES: usize = 8 * 1024 * 1024;

/// DSS-08: how many audio bytes a session's command queue currently holds.
/// The producer (`stt_stream_chunk`, the pre-roll) reserves before queueing;
/// the loop releases when it receives the chunk. Clones share one counter.
#[derive(Clone, Default)]
pub struct ChunkByteBudget(Arc<std::sync::atomic::AtomicUsize>);

impl ChunkByteBudget {
    /// Atomically claims `n` bytes; false (and no change) when that would
    /// push the queue past `MAX_QUEUED_CHUNK_BYTES`.
    pub(super) fn try_reserve(&self, n: usize) -> bool {
        self.0
            .fetch_update(
                std::sync::atomic::Ordering::SeqCst,
                std::sync::atomic::Ordering::SeqCst,
                |held| {
                    held.checked_add(n)
                        .filter(|total| *total <= MAX_QUEUED_CHUNK_BYTES)
                },
            )
            .is_ok()
    }

    /// Gives `n` bytes back. Saturates at zero, so a release can never wrap
    /// the counter even if it exceeds what is held.
    pub(super) fn release(&self, n: usize) {
        let _ = self.0.fetch_update(
            std::sync::atomic::Ordering::SeqCst,
            std::sync::atomic::Ordering::SeqCst,
            |held| Some(held.saturating_sub(n)),
        );
    }

    // Read only by the budget's own tests. (Deliberately not test-gated:
    // several source-pin tests split the file at the first test-gate
    // attribute to find the production region.)
    #[allow(dead_code)]
    pub(super) fn queued(&self) -> usize {
        self.0.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// The receiving half of a session's command queue together with the byte
/// budget its chunks were reserved against (DSS-08): the loop releases the
/// budget as it takes chunks off the queue.
pub struct CmdInbox {
    pub rx: mpsc::Receiver<StreamCmd>,
    pub budget: ChunkByteBudget,
}

/// Why a chunk was not queued.
#[derive(Debug)]
pub(super) enum ChunkQueueError {
    /// The session's byte budget has no room for it.
    OverBudget,
    /// The 256-slot queue is full.
    Full,
    /// The loop is gone.
    Closed,
}

/// Queues one audio chunk under the session's byte budget. The reservation is
/// taken before the send and handed back if the send does not happen, so a
/// refused chunk never leaves the counter raised.
pub(super) fn enqueue_chunk(
    tx: &mpsc::Sender<StreamCmd>,
    budget: &ChunkByteBudget,
    bytes: Vec<u8>,
) -> Result<(), ChunkQueueError> {
    let len = bytes.len();
    if !budget.try_reserve(len) {
        return Err(ChunkQueueError::OverBudget);
    }
    match tx.try_send(StreamCmd::Chunk(bytes)) {
        Ok(()) => Ok(()),
        Err(mpsc::error::TrySendError::Full(_)) => {
            budget.release(len);
            Err(ChunkQueueError::Full)
        }
        Err(mpsc::error::TrySendError::Closed(_)) => {
            budget.release(len);
            Err(ChunkQueueError::Closed)
        }
    }
}
