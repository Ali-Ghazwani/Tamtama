//! Raw Win32 declarations shared by the window submodules.
//!
//! One home for the `unsafe extern "system"` blocks and the Win32 constants,
//! so zorder/focus/webview2/geometry never redeclare a prototype and a typo
//! cannot fork the API surface. Everything here is `pub(crate)` and
//! `#[cfg(windows)]`; submodules provide non-Windows stubs where needed.

/// Moves and resizes in one call so no intermediate frame is drawn with the
/// old size at the new position (or vice versa) -- `set_position` followed by
/// `set_size` as two Tauri calls showed the ring's window briefly ~95px off
/// before the second call landed.
#[cfg(windows)]
pub(crate) fn set_window_pos_physical(win: &tauri::WebviewWindow, x: i32, y: i32, w: u32, h: u32) {
    if let Ok(hwnd) = win.hwnd() {
        let hwnd_raw = hwnd.0 as isize;
        unsafe {
            let flags = SWP_NOZORDER | SWP_NOACTIVATE;
            let _ = SetWindowPos(hwnd_raw, 0, x, y, w as i32, h as i32, flags);
        }
    }
}

#[cfg(not(windows))]
pub(crate) fn set_window_pos_physical(win: &tauri::WebviewWindow, x: i32, y: i32, w: u32, h: u32) {
    let _ = win.set_size(tauri::Size::Physical(tauri::PhysicalSize {
        width: w,
        height: h,
    }));
    let _ = win.set_position(tauri::Position::Physical(tauri::PhysicalPosition { x, y }));
}

/// Brings a minimized window back to its last size and position without
/// activating it. `win.unminimize()` is not usable for the widget's self-heal:
/// tao runs SW_SHOW then SW_RESTORE, both of which activate, and a dictation
/// app must never take the foreground from the window the text is pasted into.
#[cfg(windows)]
pub(crate) fn show_window_no_activate(win: &tauri::WebviewWindow) {
    if let Ok(hwnd) = win.hwnd() {
        let _ = unsafe { ShowWindow(hwnd.0 as isize, SW_SHOWNOACTIVATE) };
    }
}

#[cfg(not(windows))]
pub(crate) fn show_window_no_activate(win: &tauri::WebviewWindow) {
    let _ = win.unminimize();
}

#[cfg(windows)]
pub(crate) const SW_SHOWNOACTIVATE: i32 = 4;
#[cfg(windows)]
pub(crate) const GWL_EXSTYLE: i32 = -20;
#[cfg(windows)]
pub(crate) const WS_EX_NOACTIVATE: isize = 0x08000000;
#[cfg(windows)]
pub(crate) const WS_EX_TOOLWINDOW: isize = 0x00000080;
#[cfg(windows)]
pub(crate) const SWP_NOSIZE: u32 = 0x0001;
#[cfg(windows)]
pub(crate) const SWP_NOMOVE: u32 = 0x0002;
#[cfg(windows)]
pub(crate) const SWP_NOZORDER: u32 = 0x0004;
#[cfg(windows)]
pub(crate) const SWP_NOACTIVATE: u32 = 0x0010;
#[cfg(windows)]
pub(crate) const HWND_TOPMOST: isize = -1;
#[cfg(windows)]
pub(crate) const HWND_NOTOPMOST: isize = -2;
#[cfg(windows)]
pub(crate) const HWND_TOP: isize = 0;
#[cfg(windows)]
pub(crate) const SWP_FRAMECHANGED: u32 = 0x0020;
#[cfg(windows)]
pub(crate) const SW_RESTORE: i32 = 9;
#[cfg(windows)]
pub(crate) const WM_SETICON: u32 = 0x0080;
#[cfg(windows)]
pub(crate) const ICON_SMALL: usize = 0;
#[cfg(windows)]
pub(crate) const ICON_BIG: usize = 1;

#[cfg(windows)]
#[link(name = "user32")]
unsafe extern "system" {
    pub(crate) fn GetWindowLongPtrW(hwnd: isize, index: i32) -> isize;
    pub(crate) fn SetWindowLongPtrW(hwnd: isize, index: i32, new_long: isize) -> isize;
    pub(crate) fn SetWindowPos(
        hwnd: isize,
        hwnd_insert_after: isize,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        flags: u32,
    ) -> i32;
    pub(crate) fn GetForegroundWindow() -> isize;
    pub(crate) fn SetForegroundWindow(hwnd: isize) -> i32;
    pub(crate) fn BringWindowToTop(hwnd: isize) -> i32;
    pub(crate) fn GetWindowThreadProcessId(hwnd: isize, lpdw_process_id: *mut u32) -> u32;
    pub(crate) fn IsIconic(hwnd: isize) -> i32;
    pub(crate) fn IsWindow(hwnd: isize) -> i32;
    pub(crate) fn ShowWindow(hwnd: isize, n_cmd_show: i32) -> i32;
    pub(crate) fn AttachThreadInput(id_attach: u32, id_attach_to: u32, f_attach: i32) -> i32;
    pub(crate) fn SendMessageW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
    pub(crate) fn GetWindowTextW(hwnd: isize, lpstring: *mut u16, cch_max_count: i32) -> i32;
    pub(crate) fn GetClassNameW(hwnd: isize, lpclassname: *mut u16, n_max_count: i32) -> i32;
    pub(crate) fn GetWindow(hwnd: isize, ucmd: u32) -> isize;
    pub(crate) fn IsWindowVisible(hwnd: isize) -> i32;
    pub(crate) fn GetAncestor(hwnd: isize, flags: u32) -> isize;
    pub(crate) fn DestroyIcon(hicon: isize) -> i32;
}

#[cfg(windows)]
pub(crate) const GW_HWNDNEXT: u32 = 2;
#[cfg(windows)]
pub(crate) const GA_ROOT: u32 = 2;
#[cfg(windows)]
pub(crate) const DWMWA_CLOAKED: u32 = 14;

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    pub(crate) fn GetCurrentThreadId() -> u32;
    pub(crate) fn GetCurrentProcessId() -> u32;
    pub(crate) fn GetModuleFileNameW(hmodule: isize, filename: *mut u16, size: u32) -> u32;
    // windows 0.58 does not re-export GlobalFree from Win32::System::Memory.
    pub(crate) fn GlobalFree(hmem: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
}

// F-05: token queries for the UIPI (elevated target) check in inject.rs.
#[cfg(windows)]
#[link(name = "advapi32")]
unsafe extern "system" {
    pub(crate) fn OpenProcessToken(process: isize, desired_access: u32, token: *mut isize) -> i32;
    pub(crate) fn GetTokenInformation(
        token: isize,
        information_class: i32,
        information: *mut std::ffi::c_void,
        information_length: u32,
        return_length: *mut u32,
    ) -> i32;
}

// R-09: a cloaked window (another virtual desktop, a suspended UWP frame) is
// "visible" to IsWindowVisible but not on screen.
#[cfg(windows)]
#[link(name = "dwmapi")]
unsafe extern "system" {
    pub(crate) fn DwmGetWindowAttribute(
        hwnd: isize,
        attribute: u32,
        value: *mut std::ffi::c_void,
        size: u32,
    ) -> i32;
}

#[cfg(windows)]
#[link(name = "shell32")]
unsafe extern "system" {
    pub(crate) fn ExtractIconExW(
        file: *const u16,
        index: i32,
        large: *mut isize,
        small: *mut isize,
        nicons: u32,
    ) -> u32;
}

#[cfg(test)]
mod tests;
