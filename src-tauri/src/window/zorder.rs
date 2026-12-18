//! Widget z-band management relative to the Control Panel.

use tauri::{AppHandle, Manager, Runtime};

use super::winapi::{
    GetForegroundWindow, SetWindowPos, HWND_NOTOPMOST, HWND_TOP, HWND_TOPMOST, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE,
};

/// A WS_EX_TOPMOST window sits above every non-topmost window, including this
/// process's Control Panel (MSDN Window Features / Z-Order). The widget must
/// only enter the topmost band when the panel is not on screen or not in the foreground.
pub fn widget_should_be_topmost(
    main_visible: bool,
    main_minimized: bool,
    main_foreground: bool,
) -> bool {
    !(main_visible && !main_minimized && main_foreground)
}

/// Which Z-order slot the widget belongs in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WidgetZSlot {
    /// Above every non-topmost window, and it stays there when deactivated.
    TopmostBand,
    /// Top of the ordinary band: above this app's Control Panel, but below
    /// other applications' topmost windows.
    TopOfNormalBand,
}

/// Asking for `HWND_NOTOPMOST` is not enough to keep the widget in sight while
/// the panel is up. MSDN `SetWindowPos`, `hWndInsertAfter`: HWND_NOTOPMOST
/// "places the window above all non-topmost windows ... This flag has no
/// effect if the window is already a non-topmost window."
///
/// `sync_widget_z_order` runs on every Focused and Resized event of the panel,
/// so only the first call -- the one that actually leaves the topmost band --
/// did anything. Activating the panel raises it to the top of the non-topmost
/// group, and every later sync was a no-op, so a maximized panel buried the
/// widget permanently: it carries WS_EX_NOACTIVATE, so no click can raise it
/// back either.
///
/// `HWND_TOP` is the slot that actually lifts it back. It cannot replace the
/// demotion, though: HWND_TOP on a window that is still topmost only moves it
/// to the top of the *topmost* band. Nor can the panel's own HWND be used as
/// `hWndInsertAfter` -- that names the window which must *precede* the widget,
/// so it pushes the widget one slot behind the panel, which is measurably what
/// happened when this was first written. Measured with EnumWindows against the
/// running app, panel activated: HWND_TOP moved the widget from z-position 17
/// to 16 and the panel to 17, WS_EX_TOPMOST still clear.
pub fn widget_z_slot(
    main_visible: bool,
    main_minimized: bool,
    main_foreground: bool,
) -> WidgetZSlot {
    if widget_should_be_topmost(main_visible, main_minimized, main_foreground) {
        WidgetZSlot::TopmostBand
    } else {
        WidgetZSlot::TopOfNormalBand
    }
}

fn main_cover_state<R: Runtime>(app: &AppHandle<R>) -> (bool, bool, bool) {
    match app.get_webview_window("main") {
        Some(main) => {
            let visible = main.is_visible().unwrap_or(false);
            let minimized = main.is_minimized().unwrap_or(false);
            #[cfg(windows)]
            let foreground = match main.hwnd() {
                Ok(hwnd) => {
                    let fg = unsafe { GetForegroundWindow() };
                    fg == hwnd.0 as isize
                }
                Err(_) => false,
            };
            #[cfg(not(windows))]
            let foreground = true;
            (visible, minimized, foreground)
        }
        None => (false, false, false),
    }
}

fn apply_widget_topmost_band<R: Runtime>(window: &tauri::WebviewWindow<R>, slot: WidgetZSlot) {
    #[cfg(windows)]
    if let Ok(hwnd) = window.hwnd() {
        // Do not call Tauri set_always_on_top: tao uses SWP_ASYNCWINDOWPOS and
        // the WS_EX_TOPMOST style bit (tao#1234). Z-order is SetWindowPos.
        let raw = hwnd.0 as isize;
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        unsafe {
            match slot {
                WidgetZSlot::TopmostBand => {
                    SetWindowPos(raw, HWND_TOPMOST, 0, 0, 0, 0, flags);
                }
                WidgetZSlot::TopOfNormalBand => {
                    // Order matters. HWND_TOP on a window that is still topmost
                    // would only move it to the top of the topmost band, so the
                    // demotion has to come first; it is a no-op once the widget
                    // is already out of the band, which is exactly the case the
                    // second call exists to repair.
                    SetWindowPos(raw, HWND_NOTOPMOST, 0, 0, 0, 0, flags);
                    SetWindowPos(raw, HWND_TOP, 0, 0, 0, 0, flags);
                }
            }
        }
        return;
    }
    let _ = window.set_always_on_top(matches!(slot, WidgetZSlot::TopmostBand));
}

pub fn sync_widget_z_order<R: Runtime>(app: &AppHandle<R>) {
    let Some(widget) = app.get_webview_window("widget") else {
        return;
    };
    let (visible, minimized, foreground) = main_cover_state(app);
    apply_widget_topmost_band(&widget, widget_z_slot(visible, minimized, foreground));
}

#[cfg(test)]
mod tests;
