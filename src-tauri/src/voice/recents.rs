//! Saving finished takes to Recent and announcing completion.

use super::types::VoiceResult;
use crate::config::RecentItem;
use tauri::{AppHandle, Emitter, Manager};

/// Deliver a finished take to the windows that render it.
///
/// ONE `emit`, never a loop. Every earlier attempt to "target" the windows
/// individually delivered twice, for a reason that is invisible from the
/// signature: `emit_to` cannot narrow delivery to a JS listener that was
/// registered without an explicit target.
///
/// `tauri 2.11.5`, `src/event/listener.rs`:
///
/// ```text
/// fn match_any_or_filter<F>(target: &EventTarget, filter: &Option<F>) -> bool {
///     *target == EventTarget::Any || filter.as_ref().map(|f| f(target)).unwrap_or(true)
/// }
/// ```
///
/// The `EventTarget::Any` arm short-circuits **before** the filter is
/// consulted, and the JS `listen(event, handler)` used throughout `api.js`
/// registers with `EventTarget::Any`. So every `emit_to`, whatever target it
/// names, still reaches every `Any` listener in every webview. Two calls in a
/// loop therefore fired the control panel's single recents listener twice and
/// every dictation appeared twice in Recent, 17ms apart (`addRecentDictation`
/// has no de-duplication). `WebviewWindow::emit` and `emit_to(label)` were
/// both broad for their own separate reasons; naming the exact
/// `EventTarget::webview_window` did not help either.
///
/// A single app-wide `emit` delivers exactly once per listening webview.
///
/// The widget still never receives the transcript, and not because of
/// targeting: `emit_js_filter` only touches a webview that has a handler
/// registered for this event name, and the widget registers none. Targeting
/// was never what kept the text away from it.
///
/// The menu DOES receive the full dictated text. That is a deliberate,
/// justified exposure: the menu renders "Copy last result", and the menu
/// webview already holds write-clipboard, so keeping the text in that window
/// adds no new capability. It is documented here because it is the one place a
/// full transcript is handed to the least-privileged webview's memory.
pub(super) static RECENT_SAVE_NOTICE_SHOWN: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// F-74: tell the user once, not on every take; a later successful save
/// re-arms it. Panel only: the widget's notice listener would paint an error
/// badge over a delivered take.
pub(super) fn notify_recent_save_failed(app: &AppHandle) {
    if !RECENT_SAVE_NOTICE_SHOWN.swap(true, std::sync::atomic::Ordering::Relaxed) {
        let _ = app.emit(
            "tamtama://panel-notice",
            serde_json::json!({
                "title": "voice.recentSaveFailedTitle",
                "desc": "voice.recentSaveFailedDesc",
                "variant": "info",
            }),
        );
    }
}

/// Writes a take to Recent, unless saving is off or it went into a password
/// box. Not saving is not an error.
pub(crate) fn save_recent(
    config: &crate::config::Settings,
    item: RecentItem,
    into_password: bool,
) -> Result<(), String> {
    if into_password || !config.get().general.save_recents {
        return Ok(());
    }
    config.append_recent(item)
}

pub(crate) fn emit_transcription_completed(app: &AppHandle, result: &VoiceResult) {
    // HSA-009: the recent-dictation entry is persisted HERE, in Rust, before
    // the event fires. The broadcast payload is what any webview can forge,
    // so the control panel no longer persists from it -- it refetches this
    // list instead, and only the pipeline's own VoiceResult ever reaches
    // config.json. Appending first also means that refetch cannot race the
    // write and miss the take it announces. A failed persist never costs the
    // take: it is logged (numbers and paths only) and the emit proceeds.
    if let Some(core) = app.try_state::<crate::Core>() {
        let item = recent_item_from(result);
        match save_recent(&core.config, item, crate::window::target_is_password()) {
            Ok(()) => RECENT_SAVE_NOTICE_SHOWN.store(false, std::sync::atomic::Ordering::Relaxed),
            Err(e) => {
                crate::log::warn(&format!("could not persist the take as a recent: {e}"));
                notify_recent_save_failed(app);
            }
        }
    }
    let _ = app.emit("tamtama://transcription-completed", result);
}

/// The persisted form of one completed take (HSA-009). Mirrors the entry the
/// control panel used to build: processed text when a mode ran, verbatim
/// transcript otherwise; the timestamp is RFC 3339 so the panel formats it
/// per locale at hydrate. The id only has to be unique within the list
/// (a DOM key); wall-clock nanoseconds plus a process-local sequence is
/// unique across takes and across restarts.
pub(super) fn recent_item_from(result: &VoiceResult) -> RecentItem {
    let (id, timestamp) = recent_stamp();
    RecentItem {
        id,
        text: result
            .processed
            .as_deref()
            .unwrap_or(&result.transcript)
            .trim()
            .to_string(),
        transcript: result.transcript.trim().to_string(),
        mode: if result.mode.is_empty() {
            "raw".to_string()
        } else {
            result.mode.clone()
        },
        timestamp,
        // Set by sanitize_recents when the take is longer than the cap.
        truncated: false,
        ..RecentItem::default()
    }
}

/// A recent's id and RFC 3339 timestamp.
pub(super) fn recent_stamp() -> (String, String) {
    static RECENT_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let now = time::OffsetDateTime::now_utc();
    let seq = RECENT_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    (
        format!("{}{:09}-{seq}", now.unix_timestamp(), now.nanosecond()),
        now.format(&time::format_description::well_known::Rfc3339)
            .unwrap_or_default(),
    )
}

/// Feature C: the recent a command leaves: the result, what the user said
/// and the text it replaced (`sanitize_recents` cuts it to the cap).
pub(crate) fn command_recent(instruction: &str, original: &str, result: &str) -> RecentItem {
    let (id, timestamp) = recent_stamp();
    RecentItem {
        id,
        text: result.trim().to_string(),
        transcript: instruction.trim().to_string(),
        mode: crate::command::COMMAND_MODE.to_string(),
        timestamp,
        truncated: false,
        instruction: instruction.trim().to_string(),
        original: original.to_string(),
    }
}
