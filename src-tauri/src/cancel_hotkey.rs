//! R-08: a global Escape that cancels the take in flight.
//!
//! The widget is `WS_EX_NOACTIVATE`, so it never holds keyboard focus and its
//! own `keydown` listener never sees Escape while the user works in another
//! app. A registered hotkey does: `RegisterHotKey` takes plain Escape from
//! every app while it is registered, so it is held only while a take is
//! recording, processing or delivering.
//!
//! Rust owns the state, not the widget. The widget asks for Escape with a
//! lease that runs out on its own (`LEASE`), so a crashed or reloaded webview
//! cannot leave Escape swallowed system-wide; the widget clears the lease at
//! boot, and the 5 s watchdog reconciles the registration with the lease.
//! Registration never runs inside the shortcut handler (the plugin holds its
//! shortcut mutex there) nor on the main thread (`register` blocks on it).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Runtime};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Shortcut};

/// The longest a take can hold Escape: the widget's 5-minute recording cap
/// plus the processing timeout and a delivery margin. The widget renews the
/// lease on every state change, so only a dead widget ever reaches it.
pub const LEASE: Duration = Duration::from_secs(5 * 60 + 180);

/// The event the widget listens to: cancel whatever the take is doing.
pub const CANCEL_EVENT: &str = "tamtama://cancel-take";

static LEASE_UNTIL: Mutex<Option<Instant>> = Mutex::new(None);
static REGISTERED: AtomicBool = AtomicBool::new(false);
static FAILURE_LOGGED: AtomicBool = AtomicBool::new(false);
/// Serialises register/unregister. Lock rule (R-40): never taken on the main
/// thread, never inside the shortcut handler.
static ESC_LOCK: Mutex<()> = Mutex::new(());

pub fn escape_shortcut() -> Shortcut {
    Shortcut::new(None, Code::Escape)
}

/// Whether Escape should be registered now.
pub fn esc_wanted(lease_until: Option<Instant>, now: Instant) -> bool {
    lease_until.is_some_and(|until| now < until)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EscAction {
    Register,
    Unregister,
    Keep,
}

pub fn plan(wanted: bool, registered: bool) -> EscAction {
    match (wanted, registered) {
        (true, false) => EscAction::Register,
        (false, true) => EscAction::Unregister,
        _ => EscAction::Keep,
    }
}

/// The lease after the widget says a take is (or is no longer) active.
pub fn next_lease(active: bool, now: Instant) -> Option<Instant> {
    active.then(|| now + LEASE)
}

fn set_lease(active: bool) {
    *LEASE_UNTIL.lock().unwrap_or_else(|e| e.into_inner()) = next_lease(active, Instant::now());
}

/// R-35: whether a take is recording, processing or delivering, as far as
/// the widget last told Rust.
pub fn take_active() -> bool {
    esc_wanted(
        *LEASE_UNTIL.lock().unwrap_or_else(|e| e.into_inner()),
        Instant::now(),
    )
}

/// Brings the registration in line with the lease. Called from the command
/// (a worker thread) and from the watchdog; never from the main thread.
pub fn reconcile<R: Runtime>(app: &AppHandle<R>) {
    let _guard = ESC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let lease = *LEASE_UNTIL.lock().unwrap_or_else(|e| e.into_inner());
    let wanted = esc_wanted(lease, Instant::now());
    match plan(wanted, REGISTERED.load(Ordering::SeqCst)) {
        EscAction::Register => match app.global_shortcut().register(escape_shortcut()) {
            Ok(()) => {
                REGISTERED.store(true, Ordering::SeqCst);
                FAILURE_LOGGED.store(false, Ordering::SeqCst);
            }
            Err(e) => {
                // Another app may hold Escape. Logged once; the widget's own
                // Escape (when it has focus) and the cancel button still work.
                if !FAILURE_LOGGED.swap(true, Ordering::SeqCst) {
                    crate::log::warn(&format!("could not register Escape for cancel: {e}"));
                }
            }
        },
        EscAction::Unregister => {
            let _ = app.global_shortcut().unregister(escape_shortcut());
            REGISTERED.store(false, Ordering::SeqCst);
            if !wanted && lease.is_some() {
                *LEASE_UNTIL.lock().unwrap_or_else(|e| e.into_inner()) = None;
            }
        }
        EscAction::Keep => {}
    }
}

/// The shortcut handler's Escape branch: tell the widget to cancel, and stop
/// any typed injection at its next chunk. Only the press counts.
pub fn on_escape_pressed<R: Runtime>(app: &AppHandle<R>) {
    crate::window::cancel_injection_now();
    let _ = app.emit_to("widget", CANCEL_EVENT, ());
}

/// Widget-only: a take began, changed phase, or ended.
#[tauri::command(async)]
pub fn set_cancel_hotkey<R: Runtime>(app: AppHandle<R>, active: bool) {
    set_lease(active);
    reconcile(&app);
}

#[cfg(test)]
mod tests;
