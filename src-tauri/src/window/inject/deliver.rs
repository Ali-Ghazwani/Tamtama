//! Delivery orchestration: the injection lock, epoch cancellation and the public inject calls.

use super::sanitize::is_paste_line_break;
use super::sanitize::text_for_paste_target;
use super::sanitize::validate_typed_text_length;
use super::send::send_ctrl_v_for_hotkey;
use super::send::send_enter_for_hotkey;
use super::send::send_unicode_text_for_hotkey;
use super::target::paste_target_is_console;

/// F16-17: injections are serialized so two overlapping takes cannot
/// interleave keystrokes mid-word. Held only inside the blocking thread.
pub(super) static INJECT_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// FA-02: bumped by the `cancel_injection` command. Each injection snapshots
/// the epoch when the command is QUEUED (before its settle sleep) and aborts
/// per chunk when the live epoch has moved on. The old resettable bool was
/// was reset by every queued command under the lock, so a pending Escape was
/// silently erased by the very next injection (the auto-Enter suffix); an
/// epoch only ever moves forward, so a cancel kills exactly the injections
/// that predate it and can never be rolled back by a newer one.
pub(super) static INJECT_EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The typed route's error text for a cancelled injection. `run_delivery`
/// maps it onto the distinct `InjectOutcome::Cancelled` result.
pub(super) const CANCELLED_MESSAGE: &str = "Injection cancelled.";

/// "No delivery to follow": the value of `DELIVERED_EPOCH` before any paste or
/// typed delivery completed, and after the Enter that belonged to one. The
/// live epoch can never reach it.
pub(super) const NO_DELIVERY: u64 = u64::MAX;

/// B5: the epoch under which the latest paste/typed delivery COMPLETED. The
/// auto-Enter that follows is only valid while the live epoch still equals it,
/// so one cancel token spans the whole delivery (paste/type + Enter) inside
/// the backend, however the renderer sequences its calls. Written and read
/// under `INJECT_LOCK`.
pub(super) static DELIVERED_EPOCH: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(NO_DELIVERY);

/// What a paste or typed injection reports to the renderer. `Cancelled` is
/// distinct from `Done` so the renderer never logs a success or presses Enter
/// for a delivery the user cancelled. `Cancelled` means no key went out;
/// `SentThenCancelled` (H-13) means the keys were sent and the cancel landed
/// after, so the target may still read the clipboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum InjectOutcome {
    Done,
    Cancelled,
    #[serde(rename = "sent_cancelled")]
    SentThenCancelled,
}

/// What the Enter step did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EnterOutcome {
    Sent,
    Skipped,
    Cancelled,
}

/// Runs one paste/typed delivery under the epoch snapshotted at queue time.
/// A cancel before the send or a cancel reported by the typed route yields
/// `Cancelled`; a cancel that lands during the send yields
/// `SentThenCancelled` (the keys already went out). Only an uncancelled
/// delivery records its epoch in `delivered` for the Enter to check. A refused
/// or failed delivery erases any older record. Pure over its closures so the
/// decision is testable without Win32.
pub(super) fn run_delivery(
    epoch: u64,
    delivered: &std::sync::atomic::AtomicU64,
    live_epoch: impl Fn() -> u64,
    send: impl FnOnce() -> Result<(), String>,
) -> Result<InjectOutcome, String> {
    use std::sync::atomic::Ordering::SeqCst;
    if live_epoch() != epoch {
        delivered.store(NO_DELIVERY, SeqCst);
        return Ok(InjectOutcome::Cancelled);
    }
    match send() {
        Ok(()) => {}
        Err(message) if message == CANCELLED_MESSAGE => {
            delivered.store(NO_DELIVERY, SeqCst);
            return Ok(InjectOutcome::Cancelled);
        }
        Err(message) => {
            delivered.store(NO_DELIVERY, SeqCst);
            return Err(message);
        }
    }
    if live_epoch() != epoch {
        return Ok(InjectOutcome::SentThenCancelled);
    }
    delivered.store(epoch, SeqCst);
    Ok(InjectOutcome::Done)
}

/// Runs the auto-Enter for the latest delivery. It is refused unless a
/// delivery recorded its epoch AND the live epoch still equals it, so a cancel
/// at any point after the delivery began (including before this command was
/// even invoked) stops the keystroke. The record is consumed: one delivery
/// buys one Enter.
pub(super) fn run_enter(
    delivered: &std::sync::atomic::AtomicU64,
    live_epoch: impl Fn() -> u64,
    send: impl FnOnce() -> Result<bool, String>,
) -> Result<EnterOutcome, String> {
    let recorded = delivered.swap(NO_DELIVERY, std::sync::atomic::Ordering::SeqCst);
    if recorded != live_epoch() {
        return Ok(EnterOutcome::Cancelled);
    }
    Ok(if send()? {
        EnterOutcome::Sent
    } else {
        EnterOutcome::Skipped
    })
}

#[tauri::command]
pub async fn inject_paste(
    app: tauri::AppHandle,
    core: tauri::State<'_, crate::Core>,
) -> Result<InjectOutcome, String> {
    let hotkey = core.config.get().voice.hotkey;
    // F19: the single-shot routes now snapshot the cancel epoch at queue
    // time like the typed route — a cancel landing while the command sits
    // behind the settle sleep or the lock kills the keystroke instead of
    // firing it after the user said stop.
    let epoch = INJECT_EPOCH.load(std::sync::atomic::Ordering::SeqCst);
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let outcome = tauri::async_runtime::spawn_blocking(move || {
        paste_body(epoch, || send_ctrl_v_for_hotkey(&hotkey))
    })
    .await
    .map_err(|e| e.to_string())?;
    watch_after_paste(&app, &outcome);
    outcome
}

pub(super) fn live_epoch() -> u64 {
    INJECT_EPOCH.load(std::sync::atomic::Ordering::SeqCst)
}

/// The paste command's blocking body: the real injection lock, the real
/// cancel epoch and the shared delivery record, with only the key send passed
/// in. Plain function so tests drive the whole sequence against the real
/// shared state.
pub(super) fn paste_body(
    epoch: u64,
    send: impl FnOnce() -> Result<(), String>,
) -> Result<InjectOutcome, String> {
    let _guard = INJECT_LOCK.lock();
    let outcome = run_delivery(epoch, &DELIVERED_EPOCH, live_epoch, send);
    if matches!(
        outcome,
        Ok(InjectOutcome::Cancelled | InjectOutcome::SentThenCancelled)
    ) {
        crate::log::warn("inject_paste: cancelled");
    }
    outcome
}

/// The typed command's blocking body; see `paste_body`.
pub(super) fn typed_body(
    epoch: u64,
    send: impl FnOnce() -> Result<(), String>,
) -> Result<InjectOutcome, String> {
    let _guard = INJECT_LOCK.lock();
    run_delivery(epoch, &DELIVERED_EPOCH, live_epoch, send)
}

/// The Enter command's blocking body; see `paste_body`. A cancelled Enter is
/// logged here, where the decision is made.
pub(super) fn enter_body(
    send: impl FnOnce() -> Result<bool, String>,
) -> Result<EnterOutcome, String> {
    let _guard = INJECT_LOCK.lock();
    let outcome = run_enter(&DELIVERED_EPOCH, live_epoch, send);
    if matches!(outcome, Ok(EnterOutcome::Cancelled)) {
        crate::log::warn("inject_enter: cancelled");
    }
    outcome
}

#[tauri::command]
pub async fn inject_text(
    text: String,
    core: tauri::State<'_, crate::Core>,
) -> Result<InjectOutcome, String> {
    // F16-75: an empty payload is a no-op, not a focus dance. The full route
    // below sleeps 50ms, takes the injection lock and performs a focus
    // restore with modifier release/re-press -- all side effects with
    // nothing to type.
    if text.is_empty() {
        return Ok(InjectOutcome::Done);
    }
    // Reject before building the INPUT vector: an unbounded string becomes
    // ~20 million structs and hours of keystrokes on a spawn_blocking thread.
    validate_typed_text_length(&text)?;
    // FA-02: queue-time snapshot, before the settle sleep.
    let epoch = INJECT_EPOCH.load(std::sync::atomic::Ordering::SeqCst);
    let hotkey = core.config.get().voice.hotkey;
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    tauri::async_runtime::spawn_blocking(move || {
        typed_body(epoch, || {
            send_unicode_text_for_hotkey(&text, &hotkey, epoch)
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn inject_enter(
    app: tauri::AppHandle,
    core: tauri::State<'_, crate::Core>,
    target: Option<i64>,
) -> Result<InjectOutcome, String> {
    let hotkey = core.config.get().voice.hotkey;
    // R-03: the window the delivered take started in (see capture_active_target).
    let take_target = target.map(|h| h as isize);
    // B5: no epoch is snapshotted here. Taking a fresh one at call time was
    // the bug -- a cancel that landed before this command was invoked was
    // invisible. The epoch that counts is the one the delivery ran under
    // (DELIVERED_EPOCH); run_enter compares the live epoch against it.
    // Same settle window as inject_paste: when this follows a successful
    // paste, the target needs a beat to drain the Ctrl+V before Enter.
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    // F19: the helper reports a skip as Ok(false) — Enter stays a
    // convenience suffix that never fails the take, but the skip is no
    // longer silent: the widget's tamtama://notice listener surfaces it.
    let outcome = tauri::async_runtime::spawn_blocking(move || {
        enter_body(|| send_enter_for_hotkey(&hotkey, take_target))
    })
    .await
    .map_err(|e| e.to_string())??;
    let (reply, notify_skipped) = enter_reply(outcome);
    if notify_skipped {
        use tauri::Emitter;
        let _ = app.emit(
            "tamtama://notice",
            serde_json::json!({
                "title": "voice.autoEnterSkippedTitle",
                "desc": "voice.autoEnterSkippedDesc",
                "variant": "info",
            }),
        );
    }
    Ok(reply)
}

/// What `inject_enter` reports for an Enter outcome: the result for the
/// renderer, and whether the user gets the "Enter skipped" notice. A cancelled
/// Enter is never reported as sent.
pub(super) fn enter_reply(outcome: EnterOutcome) -> (InjectOutcome, bool) {
    match outcome {
        EnterOutcome::Sent => (InjectOutcome::Done, false),
        EnterOutcome::Skipped => (InjectOutcome::Done, true),
        EnterOutcome::Cancelled => (InjectOutcome::Cancelled, false),
    }
}

/// DSS-06: the text the paste route must put on the clipboard for the
/// current target. voice.js calls this before `write_clipboard`; for a
/// console target the line breaks are merged into spaces (see
/// `text_for_paste_target`). Widget-only (capability grant).
#[tauri::command(async)]
pub fn paste_text_for_target(text: String) -> String {
    let console = paste_target_is_console();
    if console && text.contains(is_paste_line_break) {
        crate::log::info("paste route: console target; merging line breaks");
    }
    let prepared = text_for_paste_target(&text, console);
    *PREPARED_PASTE.lock().unwrap_or_else(|e| e.into_inner()) = Some(prepared.clone());
    prepared
}

/// Feature B (6.7): the text the next paste puts in the field, for the
/// auto-learn watch. Taken by the paste that sends it; memory only.
pub(super) static PREPARED_PASTE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// After a paste went out: watch the field when the user turned that on.
pub(super) fn watch_after_paste(app: &tauri::AppHandle, outcome: &Result<InjectOutcome, String>) {
    let prepared = PREPARED_PASTE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    let enabled = tauri::Manager::try_state::<crate::Core>(app)
        .is_some_and(|core| core.config.get().voice.auto_learn);
    if let Some(text) = text_to_watch(outcome, enabled, prepared) {
        super::super::watch::after_paste(app, text);
    }
}

/// Only a paste that went out whole, with the feature on, is watched.
pub(super) fn text_to_watch(
    outcome: &Result<InjectOutcome, String>,
    enabled: bool,
    prepared: Option<String>,
) -> Option<String> {
    (enabled && matches!(outcome, Ok(InjectOutcome::Done)))
        .then_some(prepared)
        .flatten()
}

/// F16-17/FA-02: Escape during a long typed injection stops it at the next
/// chunk. Bumping the epoch kills every injection queued before this point
/// -- and can never be silently undone by a newer one.
#[tauri::command]
pub async fn cancel_injection() -> Result<(), String> {
    cancel_injection_now();
    Ok(())
}

/// The epoch bump behind `cancel_injection`, for the global Escape (R-08).
pub fn cancel_injection_now() {
    INJECT_EPOCH.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
}
