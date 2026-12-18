//! `StreamHub`: the one live stream session and its command channel.

use super::assembler::TranscriptAssembler;
use super::chunks::enqueue_chunk;
use super::chunks::ChunkByteBudget;
use std::sync::{Arc, Mutex};
use tokio::sync::{mpsc, oneshot};

pub enum StreamCmd {
    Chunk(Vec<u8>),
    Finish,
    Cancel,
}

pub struct StreamSession {
    pub id: u64,
    pub cmd_tx: mpsc::Sender<StreamCmd>,
    /// DSS-08: bytes waiting in `cmd_tx`'s queue; shared with the loop.
    pub chunk_budget: ChunkByteBudget,
    /// Reserved-but-not-yet-running session: chunks that arrived during the
    /// connect window live here until the real loop takes the receiver over.
    pub pending_rx: Mutex<Option<mpsc::Receiver<StreamCmd>>>,
    pub finish_rx: Mutex<Option<oneshot::Receiver<Result<StreamOutput, String>>>>,
    /// A-028: the loop task's assembler, shared so the finish command can
    /// salvage the assembled transcript when it has to abort a wedged loop.
    pub assembler: Arc<Mutex<TranscriptAssembler>>,
    pub task_handle: tauri::async_runtime::JoinHandle<()>,
}

#[derive(Debug)]
pub struct StreamOutput {
    pub text: String,
    pub language: Option<String>,
    pub degraded: Option<String>,
}

pub struct StreamHub {
    inner: Mutex<Option<StreamSession>>,
    next_id: std::sync::atomic::AtomicU64,
}

impl StreamHub {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(None),
            next_id: std::sync::atomic::AtomicU64::new(1),
        }
    }

    #[allow(dead_code)]
    pub fn is_active(&self) -> bool {
        self.inner.lock().map(|g| g.is_some()).unwrap_or(false)
    }

    // F16-22: both commands are session-scoped now, so this unscoped take is
    // reachable only from the hub's own tests -- same shape as `is_active`.
    #[allow(dead_code)]
    pub fn take_session(&self) -> Option<StreamSession> {
        self.inner.lock().ok().and_then(|mut g| g.take())
    }

    /// F16-22: take the session only if it is the one the caller started;
    /// a superseded take must not consume a newer session's slot.
    pub fn take_session_if(&self, id: u64) -> Option<StreamSession> {
        let mut g = self.inner.lock().ok()?;
        if g.as_ref().is_some_and(|s| s.id == id) {
            g.take()
        } else {
            None
        }
    }

    // stt_stream_start always goes through reserve_with_preroll; this
    // pre-roll-free shape is reachable only from the hub's own tests.
    #[allow(dead_code)]
    pub fn reserve(&self) -> Result<u64, String> {
        self.reserve_with_preroll(None)
    }

    /// `reserve`, with the take's pre-roll (the audio from just before the
    /// press) queued as the first chunk while the slot lock is still held, so
    /// no live chunk can land ahead of it.
    pub fn reserve_with_preroll(&self, preroll: Option<Vec<u8>>) -> Result<u64, String> {
        let mut g = self.inner.lock().map_err(|e| e.to_string())?;
        // A loop that exited on its own (read-idle watchdog, unexpected close,
        // transport error) leaves its session in the slot with the command
        // receiver already gone: dead, not busy. finish and cancel clear the
        // slot on their own paths, so this is the only other way out -- and
        // without it every later start is refused with "A stream is already
        // active." until the app is restarted (F5-08). The placeholder session
        // created below keeps its receiver in `pending_rx` for the whole
        // connect window, so a healthy start is never mistaken for a dead one.
        if g.as_ref().is_some_and(|s| s.cmd_tx.is_closed()) {
            let _ = g.take();
        }
        if g.is_some() {
            return Err("A stream is already active.".into());
        }
        let id = self
            .next_id
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // FS-101: real audio batch-flushes ~5 sends/s, so 32 slots covered
        // only 6.4 s of connect window before chunks silently dropped (the
        // take's opening words on a slow connect). 256 slots cover ~51 s —
        // past any connect flow — while a renderer flood still hits Full and
        // the HC-FRZ drop breaker, so a runaway stays bounded.
        let (cmd_tx, cmd_rx) = mpsc::channel(256);
        let chunk_budget = ChunkByteBudget::default();
        if let Some(pcm) = preroll {
            // A fresh 256-slot channel under an empty budget (the pre-roll is
            // capped at 64,000 bytes): this first enqueue cannot be refused.
            let _ = enqueue_chunk(&cmd_tx, &chunk_budget, pcm);
        }
        let (_finish_tx, finish_rx) = oneshot::channel();
        let assembler = Arc::new(Mutex::new(TranscriptAssembler::new()));
        let task_handle = tauri::async_runtime::spawn(async {});

        *g = Some(StreamSession {
            id,
            cmd_tx,
            chunk_budget,
            pending_rx: Mutex::new(Some(cmd_rx)),
            finish_rx: Mutex::new(Some(finish_rx)),
            assembler,
            task_handle,
        });
        Ok(id)
    }

    // Production reaches the queue through `chunk_sender_and_budget_for`; the
    // sender-only views remain for the hub's own tests -- same shape as
    // `is_active`.
    #[allow(dead_code)]
    pub fn chunk_sender(&self) -> Result<Option<mpsc::Sender<StreamCmd>>, String> {
        let lock = self.inner.lock().map_err(|e| e.to_string())?;
        Ok(lock.as_ref().map(|s| s.cmd_tx.clone()))
    }

    #[allow(dead_code)]
    pub fn chunk_sender_for(
        &self,
        id: Option<u64>,
    ) -> Result<Option<mpsc::Sender<StreamCmd>>, String> {
        Ok(self.chunk_sender_and_budget_for(id)?.map(|(tx, _)| tx))
    }

    /// Session-scoped chunk routing. `None` (the connect window, before the
    /// frontend knows the id its handshake will claim) follows the active
    /// reservation. A known id must match the session that is live — without
    /// the check, a trailing chunk from a finished take N landed in whatever
    /// session held the slot next, and N's words could surface inside N+1's
    /// transcript. The queue's byte budget (DSS-08) comes from the same lock,
    /// so the sender and the budget always belong to one session.
    pub fn chunk_sender_and_budget_for(
        &self,
        id: Option<u64>,
    ) -> Result<Option<(mpsc::Sender<StreamCmd>, ChunkByteBudget)>, String> {
        let lock = self.inner.lock().map_err(|e| e.to_string())?;
        Ok(lock
            .as_ref()
            .filter(|s| id.is_none_or(|want| s.id == want))
            .map(|s| (s.cmd_tx.clone(), s.chunk_budget.clone())))
    }

    /// Hands the reserved session's queued-audio receiver to the caller
    /// (stt_stream_start, right before spawning the real loop). Chunks that
    /// arrived during the connect window are inside it; after this call the
    /// placeholder channel no longer receives.
    pub fn take_pending_rx(&self, id: u64) -> Option<mpsc::Receiver<StreamCmd>> {
        let mut g = self.inner.lock().ok()?;
        let session = g.as_mut()?;
        if session.id != id {
            return None;
        }
        let mut guard = session.pending_rx.lock().ok()?;
        guard.take()
    }

    pub fn complete_reserve(&self, id: u64, real: StreamSession) -> Result<(), String> {
        let mut g = self.inner.lock().map_err(|e| e.to_string())?;
        if let Some(existing) = g.as_mut() {
            if existing.id == id {
                *existing = real;
                return Ok(());
            }
        }
        real.task_handle.abort();
        Err("Stream was cancelled during start.".into())
    }

    /// DSS-02: cancels a session whose handshake has not finished, which is
    /// the one thing a take cancelled before `stt_stream_start` returned can
    /// address (it has no id yet). A reserved session still holds its
    /// receiver in `pending_rx`; once the loop has taken the receiver the
    /// session is running and is left alone. Returns whether one was
    /// cancelled. The in-flight start notices on its next hub call: its
    /// session is gone, so it errors out instead of starting the loop.
    pub fn cancel_reserved(&self) -> bool {
        let Ok(mut g) = self.inner.lock() else {
            return false;
        };
        let reserved = g
            .as_ref()
            .is_some_and(|s| s.pending_rx.lock().is_ok_and(|rx| rx.is_some()));
        if !reserved {
            return false;
        }
        g.take().map(|s| s.task_handle.abort()).is_some()
    }

    pub fn abort_reserve(&self, id: u64) {
        if let Ok(mut g) = self.inner.lock() {
            if let Some(session) = g.as_ref() {
                if session.id == id {
                    if let Some(removed) = g.take() {
                        removed.task_handle.abort();
                    }
                }
            }
        }
    }
}

impl Default for StreamHub {
    fn default() -> Self {
        Self::new()
    }
}
