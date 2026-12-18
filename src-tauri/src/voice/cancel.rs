//! Cancelling a take in flight: the epoch counter and cancel-aware waits.

/// M9: bumped by `cancel_transcription`. A take snapshots it when its
/// "Transcribing" phase begins and compares before saving or announcing the
/// result, so cancelling during that phase drops the text instead of filing it
/// under Recents. The cancel carries no take id: the renderer bumps its own
/// generation at the same moment, so everything still in flight is cancelled
/// on both sides together (the same shape as the injection epoch).
pub(super) static CANCEL_EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(crate) fn cancel_epoch() -> u64 {
    CANCEL_EPOCH.load(std::sync::atomic::Ordering::SeqCst)
}

pub(crate) fn cancelled_since(epoch: u64) -> bool {
    cancel_epoch() != epoch
}

/// F-36: carries every epoch bump to the takes awaiting a provider, so a
/// cancel drops their in-flight requests instead of letting them run (and
/// bill) for up to the 120 s client timeout.
pub(super) fn cancel_signal() -> &'static tokio::sync::watch::Sender<u64> {
    static SIGNAL: std::sync::OnceLock<tokio::sync::watch::Sender<u64>> =
        std::sync::OnceLock::new();
    SIGNAL.get_or_init(|| tokio::sync::watch::channel(0).0)
}

/// Resolves once a cancel lands after `epoch` was taken.
pub(super) async fn until_cancelled_since(epoch: u64) {
    // Subscribe before reading the epoch: a cancel between the two is seen by
    // the read, a later one by `changed`.
    let mut rx = cancel_signal().subscribe();
    loop {
        if cancelled_since(epoch) {
            return;
        }
        if rx.changed().await.is_err() {
            // The sender is a static and is never dropped.
            std::future::pending::<()>().await;
        }
    }
}

/// F-36: runs `work` unless the take is cancelled first; a cancel drops
/// `work` (and with it any HTTP request it is awaiting) and yields `None`.
/// Finished work wins a tie, so a result that is already there is kept.
pub(crate) async fn unless_cancelled<T>(
    epoch: u64,
    work: impl std::future::Future<Output = T>,
) -> Option<T> {
    tokio::select! {
        biased;
        out = work => Some(out),
        _ = until_cancelled_since(epoch) => None,
    }
}

/// Marks every transcription started before now as cancelled.
#[tauri::command]
pub fn cancel_transcription() {
    let epoch = CANCEL_EPOCH.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    cancel_signal().send_replace(epoch);
}
