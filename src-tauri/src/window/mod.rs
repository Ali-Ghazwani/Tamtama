//! Window management for Tamtama.
//!
//! Split out of the former ~3,600-line `window.rs` (audit F4-03) into
//! focused submodules; every public item is re-exported here so
//! `crate::window::X` paths are unchanged. Pure file move -- no behavior
//! change.

mod clipboard;
pub(crate) mod command_io;
mod focus;
mod geometry;
mod inject;
mod ring;
mod uia;
mod watch;
mod watchdog;
mod webview2;
mod winapi;
mod zorder;

pub use clipboard::{
    clipboard_discard, clipboard_restore, clipboard_snapshot, read_clipboard, write_clipboard,
};
#[cfg(test)]
pub(crate) use focus::take_target_for as take_target_for_test;
pub use focus::{
    capture_active_target, capture_active_target_window, capture_take_target, remember_main_panel,
    seen_app_names, spawn_foreground_tracker,
};
pub use geometry::{
    flush_widget_position, get_widget_position, restore_stored_widget_position,
    schedule_widget_position_save, set_widget_bounds, set_widget_size, WidgetMoveDebouncer,
};
pub use inject::{
    cancel_injection, cancel_injection_now, enter_sends_message, inject_enter, inject_paste,
    inject_text, paste_text_for_target, process_image_is_console,
};
pub use ring::{set_widget_ring, WidgetRingStash};
pub use watchdog::spawn_widget_watchdog;
pub use webview2::{
    apply_native_window_icon, apply_widget_no_activate, disable_browser_page_zoom,
    grant_webview_permissions,
};
pub use zorder::sync_widget_z_order;

use tauri::{AppHandle, Emitter, EventTarget, Manager, Runtime};
use tauri_plugin_autostart::ManagerExt;

use geometry::{clamp_popup_origin, reset_widget_size, work_area_containing, WorkAreaPhysical};

/// F-02: a native Yes/No question, owned by `owner` (0 for none), with "No" as
/// the default button. Blocks the calling thread until answered: call it from
/// a blocking task, never the main thread. False under test.
#[cfg(windows)]
pub fn confirm_dialog(owner: isize, text: &str, right_to_left: bool) -> bool {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_RIGHT, MB_RTLREADING,
        MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO,
    };
    if cfg!(test) {
        return false;
    }
    let mut style = MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2 | MB_SETFOREGROUND | MB_TOPMOST;
    if right_to_left {
        style |= MB_RTLREADING | MB_RIGHT;
    }
    // SAFETY: both strings outlive the call; `owner` is a window handle or 0.
    let answer = unsafe {
        MessageBoxW(
            HWND(owner as *mut _),
            &HSTRING::from(text),
            &HSTRING::from(if right_to_left { APP_NAME_AR } else { APP_NAME }),
            style,
        )
    };
    answer == IDYES
}

/// The app's name, as the UI writes it in each language.
pub const APP_NAME: &str = "Tamtama";
pub const APP_NAME_AR: &str = "تمتمة";

/// Whether the focused control of the window the shortcut press captured is a
/// password box. False when UI Automation cannot say.
pub fn target_is_password() -> bool {
    #[cfg(windows)]
    {
        let hwnd = focus::captured_target_hwnd();
        hwnd != 0
            && uia::focused_control(inject::window_app_pid(hwnd))
                == Some(uia::FocusedControl::Password)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(not(windows))]
pub fn confirm_dialog(_owner: isize, _text: &str, _right_to_left: bool) -> bool {
    false
}

/// R-13: a native error box with one OK button, for a panic that ends the
/// app. Called only from the panic hook.
#[cfg(windows)]
pub fn error_dialog(text: &str) {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MB_TOPMOST,
    };
    // SAFETY: both strings outlive the call; no owner window.
    unsafe {
        MessageBoxW(
            HWND(std::ptr::null_mut()),
            &HSTRING::from(text),
            &HSTRING::from(APP_NAME),
            MB_OK | MB_ICONERROR | MB_SETFOREGROUND | MB_TOPMOST,
        );
    }
}

#[cfg(not(windows))]
pub fn error_dialog(_text: &str) {}

/// R-18: the Interface size is the control panel's page zoom, set by the
/// webview itself. CSS `zoom` scaled the drawing but not the layout viewport,
/// so media queries never saw the smaller page and 175%/200% cut Voice & AI
/// off. A real page zoom shrinks the CSS viewport and the layout reflows.
pub fn main_zoom_factor(ui_scale: f64) -> f64 {
    if ui_scale.is_finite() {
        ui_scale.clamp(0.8, 2.0)
    } else {
        1.0
    }
}

pub fn apply_main_zoom<R: Runtime>(app: &AppHandle<R>, ui_scale: f64) {
    if let Some(main) = app.get_webview_window("main") {
        if let Err(e) = main.set_zoom(main_zoom_factor(ui_scale)) {
            crate::log::warn(&format!("could not set the panel zoom: {e}"));
        }
    }
}

#[doc(hidden)]
pub use clipboard::{
    __cmd__clipboard_discard, __cmd__clipboard_restore, __cmd__clipboard_snapshot,
    __tauri_command_name_clipboard_discard, __tauri_command_name_clipboard_restore,
    __tauri_command_name_clipboard_snapshot,
};
pub use clipboard::{
    __cmd__read_clipboard, __cmd__write_clipboard, __tauri_command_name_read_clipboard,
    __tauri_command_name_write_clipboard,
};
#[doc(hidden)]
pub use focus::{
    __cmd__capture_active_target, __cmd__capture_take_target, __cmd__seen_app_names,
    __tauri_command_name_capture_active_target, __tauri_command_name_capture_take_target,
    __tauri_command_name_seen_app_names,
};
#[doc(hidden)]
pub use geometry::{
    __cmd__get_widget_position, __cmd__set_widget_bounds, __cmd__set_widget_size,
    __tauri_command_name_get_widget_position, __tauri_command_name_set_widget_bounds,
    __tauri_command_name_set_widget_size,
};
#[doc(hidden)]
pub use inject::{
    __cmd__cancel_injection, __cmd__inject_enter, __cmd__inject_paste, __cmd__inject_text,
    __cmd__paste_text_for_target, __tauri_command_name_cancel_injection,
    __tauri_command_name_inject_enter, __tauri_command_name_inject_paste,
    __tauri_command_name_inject_text, __tauri_command_name_paste_text_for_target,
};
#[doc(hidden)]
pub use ring::{__cmd__set_widget_ring, __tauri_command_name_set_widget_ring};

/// True for the "the value was not there" error, which both branches treat as
/// success: `RegDeleteValue` on a missing value returns ERROR_FILE_NOT_FOUND,
/// which surfaced to the user as "The system cannot find the file specified.
/// (os error 2)" when they turned autostart off.
fn is_missing_value_error(message: &str) -> bool {
    message.contains("not find") || message.contains("os error 2")
}

#[tauri::command(async)]
pub fn set_autostart<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    enable: bool,
) -> Result<(), String> {
    let autostart_manager = app.autolaunch();
    if enable {
        // auto-launch 0.5 writes the Run value with RegKey::set_value, which
        // overwrites whatever is there. enable() therefore refreshes a stale
        // path pointing at a previous install on its own -- clearing the entry
        // first bought nothing and opened a window where a failed enable() left
        // the user with no registration at all and no way to restore the old one.
        autostart_manager.enable().map_err(|e| e.to_string())
    } else {
        // No is_enabled() probe: disabling an absent value is already the
        // desired end state, so the read only added a way to fail.
        match autostart_manager.disable() {
            Ok(()) => Ok(()),
            Err(e) => {
                let message = e.to_string();
                if is_missing_value_error(&message) {
                    Ok(())
                } else {
                    Err(message)
                }
            }
        }
    }
}

/// Brings `general.autostart` back in line with what Windows actually has.
///
/// Nothing reconciled the two: the config could claim the app launches at
/// startup while the Run key held nothing, which is what made the settings page
/// call disable() on a missing value and surface "The system cannot find the
/// file specified. (os error 2)".
///
/// This runs during `setup`, so it corrects memory only. Writing the file here
/// cleared `load_warning` before the first `get_config` could deliver it, and on
/// a lossy load it committed the degraded config over the original. The value
/// reaches disk on the next save the user asks for.
pub fn reconcile_autostart(app: &AppHandle) {
    // Err and Ok(false) are not the same answer. A transient registry read
    // failure -- policy, AV interference, handle exhaustion -- must not be
    // recorded as "not registered": the Run value would stay, the app would keep
    // starting with Windows, and the settings page would show the switch off.
    let registered = match app.autolaunch().is_enabled() {
        Ok(value) => value,
        Err(e) => {
            crate::log::warn(&format!(
                "could not read the autostart registration ({e}); leaving general.autostart as it is"
            ));
            return;
        }
    };
    if let Some(core) = app.try_state::<crate::Core>() {
        core.config.set_autostart_in_memory(registered);
    }
    // M28: a Run entry written by an older build has no `--autostart` argument,
    // so that login would still open the control panel. enable() overwrites the
    // value with the current path and argument; a failure leaves the old entry.
    // Not in a debug build: `tauri dev` must not point the entry at its own exe.
    if registered && !cfg!(debug_assertions) {
        if let Err(e) = app.autolaunch().enable() {
            crate::log::warn(&format!("could not refresh the autostart entry ({e})"));
        }
    }
}

/// Tells every window the widget was shown or hidden, so the tray item and the
/// control panel switches follow a change made anywhere else.
fn announce_widget_visibility<R: Runtime>(app: &AppHandle<R>, visible: bool) {
    let _ = app.emit("tamtama://widget-visibility", visible);
}

#[tauri::command]
pub fn show_widget(app: AppHandle) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("widget") {
        apply_widget_no_activate(&win);
        win.show().map_err(|e| e.to_string())?;
        win.unminimize().map_err(|e| e.to_string())?;
        sync_widget_z_order(&app);
        announce_widget_visibility(&app, true);
    }
    Ok(())
}

#[tauri::command]
pub fn hide_widget(app: AppHandle) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("widget") {
        win.hide().map_err(|e| e.to_string())?;
        announce_widget_visibility(&app, false);
    }
    Ok(())
}

#[tauri::command]
pub fn is_widget_visible(app: AppHandle) -> Result<bool, String> {
    if let Some(win) = app.get_webview_window("widget") {
        win.is_visible().map_err(|e| e.to_string())
    } else {
        Ok(false)
    }
}

#[tauri::command]
pub fn show_main(app: AppHandle) -> Result<(), String> {
    present_main(&app);
    Ok(())
}

pub fn present_main<R: Runtime>(app: &AppHandle<R>) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
    }
    sync_widget_z_order(app);
}

/// The control panel's minimum size in tauri.conf.json (logical pixels).
const MAIN_MIN_SIZE: (f64, f64) = (800.0, 700.0);

/// L3: the size and the minimum size the control panel may have on a screen
/// whose work area is `work` (all logical pixels). Neither may exceed the work
/// area: at 1180x900 the bottom of the window, Save bar included, was off a
/// 1080p laptop screen at 125%, and at 150% even the 700 minimum did not fit.
pub fn fit_to_work_area(
    size: (f64, f64),
    min: (f64, f64),
    work: (f64, f64),
) -> ((f64, f64), (f64, f64)) {
    let fit = |value: f64, limit: f64| {
        if limit > 0.0 && value > limit {
            limit
        } else {
            value
        }
    };
    (
        (fit(size.0, work.0), fit(size.1, work.1)),
        (fit(min.0, work.0), fit(min.1, work.1)),
    )
}

/// Shrinks the control panel onto its monitor's work area at startup (L3).
/// A window that already fits is left alone.
pub fn fit_main_to_work_area<R: Runtime>(app: &AppHandle<R>) {
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    let Ok(Some(monitor)) = win.current_monitor() else {
        return;
    };
    let Ok(outer) = win.outer_size() else {
        return;
    };
    let scale = monitor.scale_factor();
    if scale <= 0.0 {
        return;
    }
    let work = monitor.work_area();
    let work_size = (
        work.size.width as f64 / scale,
        work.size.height as f64 / scale,
    );
    let current = (outer.width as f64 / scale, outer.height as f64 / scale);
    let (size, min) = fit_to_work_area(current, MAIN_MIN_SIZE, work_size);
    if size == current {
        return;
    }
    let _ = win.set_min_size(Some(tauri::LogicalSize::new(min.0, min.1)));
    let _ = win.set_size(tauri::LogicalSize::new(size.0, size.1));
    let _ = win.set_position(tauri::LogicalPosition::new(
        work.position.x as f64 / scale + (work_size.0 - size.0) / 2.0,
        work.position.y as f64 / scale,
    ));
    crate::log::info(&format!(
        "main window fitted to the work area ({:.0}x{:.0} -> {:.0}x{:.0})",
        current.0, current.1, size.0, size.1
    ));
}

#[tauri::command]
pub fn hide_main(app: AppHandle) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("main") {
        win.hide().map_err(|e| e.to_string())?;
    }
    sync_widget_z_order(&app);
    Ok(())
}

#[tauri::command]
pub fn minimize_main(app: AppHandle) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("main") {
        win.minimize().map_err(|e| e.to_string())?;
    }
    sync_widget_z_order(&app);
    Ok(())
}

#[tauri::command]
pub fn maximize_main(app: AppHandle) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("main") {
        let is_max = win.is_maximized().unwrap_or(false);
        if is_max {
            win.unmaximize().map_err(|e| e.to_string())?;
        } else {
            win.maximize().map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[tauri::command]
pub fn menu_toggle_record(app: AppHandle) -> Result<(), String> {
    emit_to_widget(&app, "widget-toggle-record", ())
}

/// Tray menu "Cancel recording": the same cancel the global Escape sends
/// (R-08). The menu webview may not emit events itself (menu.json).
#[tauri::command(async)]
pub fn menu_cancel_take(app: AppHandle) -> Result<(), String> {
    cancel_injection_now();
    emit_to_widget(&app, crate::cancel_hotkey::CANCEL_EVENT, ())
}

#[tauri::command(async)]
pub fn menu_set_mode(
    app: AppHandle,
    core: tauri::State<'_, crate::Core>,
    mode: String,
) -> Result<(), String> {
    // FA-12: the mode flows to the provider pipeline as takeMode; only the
    // shipped modes may pass. Today's producers are literal buttons, so this
    // is an input-validation backstop, not a behavior change.
    if !matches!(mode.as_str(), "raw" | "rewrite" | "tech" | "structured") {
        return Err(format!("Unknown dictation mode '{mode}'."));
    }
    // A-030: a tray choice that never reaches disk survives at most one take
    // -- every dictation persists recents, whose config broadcast resets the
    // widget to the stored defaultMode. Persist through the config engine
    // exactly like the ring's own buttons, then repaint. F19: the persist
    // also broadcasts tamtama://config so the settings-page radio follows.
    core.config.save(serde_json::json!({
        "voice": { "defaultMode": mode }
    }))?;
    let _ = app.emit("tamtama://config", ());
    emit_to_widget(&app, "mode-changed", serde_json::json!({ "mode": mode }))
}

#[tauri::command(async)]
pub fn menu_reset_widget_position(
    app: AppHandle,
    core: tauri::State<'_, crate::Core>,
) -> Result<(), String> {
    // The reset used to live entirely in the widget webview (the event
    // below); when that webview is hung, the ONE documented recovery for a
    // lost widget did nothing. Rust performs the real reset itself -- clear
    // the stored position, move to the default spot, make sure the window is
    // visible and in the right z-band -- and the event remains as a repaint
    // hint for a live webview. The webview's own handler repeats the config
    // write idempotently; -1 normalizes to "no stored position" on save.
    // F16-10 shape: the reset itself must proceed even when the save fails
    // (the window move below is the recovery the user asked for), but the
    // failure may not be silent — a lost save means the next boot restores
    // the lost position again and the user cannot tell why.
    if let Err(e) = core.config.save(serde_json::json!({
        "general": { "widgetX": -1.0, "widgetY": -1.0 }
    })) {
        crate::log::warn(&format!("config save skipped: {e}"));
    }
    if let Some(win) = app.get_webview_window("widget") {
        apply_widget_no_activate(&win);
        let _ = win.show();
        let _ = win.unminimize();
        // R-35: the Escape lease (R-08) is Rust's record of a live take.
        let scale = win.scale_factor().unwrap_or(1.0);
        let current = win
            .outer_size()
            .map(|s| (s.width as f64 / scale, s.height as f64 / scale))
            .unwrap_or((f64::NAN, f64::NAN));
        let (width, height) = reset_widget_size(crate::cancel_hotkey::take_active(), current);
        set_widget_bounds(app.clone(), Some(50.0), Some(50.0), width, height, None)?;
        sync_widget_z_order(&app);
        announce_widget_visibility(&app, true);
    }
    emit_to_widget(&app, "widget-reset-pos", ())
}

/// Routes a menu action to the widget. The security boundary this serves is
/// the ACL one, not a delivery one: the tray menu webview is denied raw
/// `core:event` emission, so it cannot fire these events itself and must go
/// through the three explicitly granted `menu_*` commands. The widget holds
/// the transcribe / inject-text / update-config grants; the menu does not.
///
/// `emit_to` does NOT restrict which webview receives this. `tauri 2.11.5`
/// `event/listener.rs::match_any_or_filter` short-circuits on
/// `*target == EventTarget::Any` before the target filter is consulted, and
/// the JS `listen(event, handler)` in `api.js` registers `Any`. So any webview
/// that registers a handler for one of these event names would receive it
/// regardless of the target named here. What actually keeps these events
/// widget-only is that no other window registers a handler for them (see
/// `src/widget/widget.js` -- `widget-toggle-record`, `mode-changed`,
/// `widget-reset-pos`). `emit_to` is kept because it is the tightest intent
/// the API can express, and because it still filters Rust-side listeners; it
/// is not load-bearing. Emitting once, never in a loop, is what matters --
/// see `voice::emit_transcription_completed` for what a loop cost.
fn emit_to_widget(
    app: &AppHandle,
    event: &str,
    payload: impl serde::Serialize + Clone,
) -> Result<(), String> {
    app.emit_to(EventTarget::webview_window("widget"), event, payload)
        .map_err(|e| e.to_string())
}

// The show_menu IPC command was removed (2026-09-10 audit): no window held
// the allow-show-menu capability and no JS caller existed -- the tray reaches
// this through the internal show_menu_at below.

pub fn show_menu_at<R: Runtime>(app: &AppHandle<R>, x: f64, y: f64) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("menu") {
        let origin_x = x as i32;
        let origin_y = y as i32;
        let monitors = app.available_monitors().unwrap_or_default();
        let cursor_work = work_area_containing(origin_x, origin_y, &monitors);
        let final_pos = if let Some(work_area) = cursor_work.or_else(|| {
            win.current_monitor().ok().flatten().map(|monitor| {
                let work = monitor.work_area();
                WorkAreaPhysical {
                    min_x: work.position.x,
                    max_x: work.position.x + work.size.width as i32,
                    min_y: work.position.y,
                    max_y: work.position.y + work.size.height as i32,
                }
            })
        }) {
            let scale = win.scale_factor().unwrap_or(1.0);
            let size = win.outer_size().unwrap_or(tauri::PhysicalSize {
                width: (240.0 * scale) as u32,
                height: (440.0 * scale) as u32,
            });
            let (cx, cy) = clamp_popup_origin(
                origin_x,
                origin_y,
                size.width as i32,
                size.height as i32,
                work_area,
            );
            tauri::PhysicalPosition { x: cx, y: cy }
        } else {
            tauri::PhysicalPosition {
                x: origin_x,
                y: origin_y,
            }
        };

        let _ = win.set_position(tauri::Position::Physical(final_pos));
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
    }
    Ok(())
}

#[tauri::command]
pub fn hide_menu(app: AppHandle) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("menu") {
        let _ = win.hide();
    }
    Ok(())
}

#[tauri::command(async)]
pub async fn exit_app(app: AppHandle) -> Result<(), String> {
    // The flush ends in config save_to_disk's sync_all() — a blocking disk
    // fsync. exit_app used to be a sync command, which Tauri runs on the
    // MAIN thread, so a slow disk (or an AV scan) froze the UI at quit for
    // the whole fsync. Async commands run on the runtime; the flush parks
    // in spawn_blocking and app.exit fires once the position is saved.
    let handle = app.clone();
    let flushed =
        tauri::async_runtime::spawn_blocking(move || flush_widget_position(&handle)).await;
    if let Ok(Err(e)) = flushed {
        crate::log::warn(&format!("exit: widget position flush failed: {e}"));
    }
    app.exit(0);
    Ok(())
}

// Not Windows-only: also used by WidgetMoveDebouncer, which is cross-platform.
// R-52: monotonic milliseconds since the first call, plus one so 0 keeps
// meaning "never captured". The wall clock moved with every clock change.
pub(crate) fn now_millis() -> u64 {
    static ORIGIN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let origin = *ORIGIN.get_or_init(std::time::Instant::now);
    monotonic_millis(origin, std::time::Instant::now())
}

/// `now_millis` over an injected clock.
pub(crate) fn monotonic_millis(origin: std::time::Instant, now: std::time::Instant) -> u64 {
    (now.saturating_duration_since(origin).as_millis() as u64).saturating_add(1)
}

#[cfg(test)]
mod tests;
