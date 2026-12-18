//! WebView2 browser-chrome, permission, and native-icon configuration.

use tauri::Runtime;

use super::winapi::{
    DestroyIcon, ExtractIconExW, GetModuleFileNameW, GetWindowLongPtrW, SendMessageW,
    SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, ICON_BIG, ICON_SMALL, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WM_SETICON, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW,
};

#[cfg(windows)]
pub fn apply_widget_no_activate<R: Runtime>(window: &tauri::WebviewWindow<R>) {
    if let Ok(hwnd) = window.hwnd() {
        let hwnd_raw = hwnd.0 as isize;
        unsafe {
            let ex = GetWindowLongPtrW(hwnd_raw, GWL_EXSTYLE);
            let target_flags = WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
            let new_ex = ex | target_flags;
            if new_ex != ex {
                SetWindowLongPtrW(hwnd_raw, GWL_EXSTYLE, new_ex);
                let flags =
                    SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED;
                let _ = SetWindowPos(hwnd_raw, 0, 0, 0, 0, 0, flags);
            }
        }
    }
}

#[cfg(not(windows))]
pub fn apply_widget_no_activate<R: Runtime>(_window: &tauri::WebviewWindow<R>) {}

/// Turns off WebView2 browser chrome: Ctrl++/Ctrl+- page zoom, F5 reload, Ctrl+P.
/// Editing shortcuts (Ctrl+C/V/A) stay available.
pub fn disable_browser_page_zoom(window: &tauri::WebviewWindow) {
    let _ = window.with_webview(|webview| {
        #[cfg(windows)]
        apply_webview2_no_browser_zoom(webview);
        #[cfg(not(windows))]
        let _ = webview;
    });
}

#[cfg(windows)]
fn apply_webview2_no_browser_zoom(webview: tauri::webview::PlatformWebview) {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Settings3;
    use windows_core::Interface;

    let controller = webview.controller();
    unsafe {
        let Ok(core) = controller.CoreWebView2() else {
            return;
        };
        let Ok(settings) = core.Settings() else {
            return;
        };
        let _ = settings.SetIsZoomControlEnabled(false);
        if let Ok(settings3) = settings.cast::<ICoreWebView2Settings3>() {
            let _ = settings3.SetAreBrowserAcceleratorKeysEnabled(false);
        }
    }
}

fn is_app_origin(uri: &str) -> bool {
    is_app_origin_for(uri, cfg!(debug_assertions))
}

/// Whether `uri` is the app's own origin. The app is served from
/// `http(s)://tauri.localhost`; the loopback names (`localhost`, `127.0.0.1`)
/// are only a dev-server concern (vite on `localhost:1420`), so they are
/// accepted only in a debug build so they do not widen a silent, promptless
/// microphone grant to any page served from loopback in a release installer.
fn is_app_origin_for(uri: &str, allow_loopback: bool) -> bool {
    // Parse using the url crate so userinfo or complex paths cannot deceive
    // the origin check (same reasoning as config.rs::validate_base_url).
    let Ok(parsed) = url::Url::parse(uri) else {
        return false;
    };
    if parsed.scheme() != "https" && parsed.scheme() != "http" {
        return false;
    }
    match parsed.host() {
        Some(url::Host::Domain(d)) => {
            d.eq_ignore_ascii_case("tauri.localhost")
                || (allow_loopback && d.eq_ignore_ascii_case("localhost"))
        }
        Some(url::Host::Ipv4(a)) => allow_loopback && a.is_loopback(),
        Some(url::Host::Ipv6(a)) => allow_loopback && a.is_loopback(),
        None => false,
    }
}

/// Auto-allow WebView2 microphone requests from this app's origin.
///
/// The 50px widget cannot host WebView2's Allow UI. Without this handler the
/// prompt attaches to main and steals focus after the user clicks Allow.
///
/// L9: clipboard read is deliberately NOT granted. A silent grant let any script
/// in the control panel read what the user copied. The panel's Paste item asks
/// WebView2 (`navigator.clipboard.readText()`), which shows its own permission
/// prompt on the panel; the widget uses the native `read_clipboard` command.
///
/// FA-17: the tokens of every registration, kept so the handler can be
/// removed (nothing removes it today — it lives for the process).
#[cfg(windows)]
static PERMISSION_HANDLER_TOKENS: std::sync::Mutex<Vec<i64>> = std::sync::Mutex::new(Vec::new());

pub fn grant_webview_permissions(window: &tauri::WebviewWindow) {
    let _ = window.with_webview(|webview| {
        #[cfg(windows)]
        apply_webview2_permission_grants(webview);
        #[cfg(not(windows))]
        let _ = webview;
    });
}

#[cfg(windows)]
fn apply_webview2_permission_grants(webview: tauri::webview::PlatformWebview) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_PERMISSION_KIND_MICROPHONE, COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION,
        COREWEBVIEW2_PERMISSION_STATE_ALLOW,
    };
    use webview2_com::{take_pwstr, PermissionRequestedEventHandler};

    let controller = webview.controller();
    let Ok(core) = (unsafe { controller.CoreWebView2() }) else {
        return;
    };
    let handler = PermissionRequestedEventHandler::create(Box::new(
        move |_core, args| -> windows_core::Result<()> {
            let Some(args) = args else {
                return Ok(());
            };
            unsafe {
                let mut kind = COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION;
                args.PermissionKind(&mut kind)?;
                // Microphone only: the widget cannot host the Allow UI. Every
                // other kind (clipboard read included, L9) keeps WebView2's
                // default prompt.
                if kind != COREWEBVIEW2_PERMISSION_KIND_MICROPHONE {
                    return Ok(());
                }
                let mut uri = windows_core::PWSTR::null();
                args.Uri(&mut uri)?;
                if is_app_origin(&take_pwstr(uri)) {
                    args.SetState(COREWEBVIEW2_PERMISSION_STATE_ALLOW)?;
                }
            }
            Ok(())
        },
    ));
    let mut token = 0i64;
    // FA-17: the registration token used to be dropped on the floor, which
    // made removing the handler impossible even in principle. The handler
    // still lives for the whole process, but the tokens are kept so a future
    // teardown CAN remove it.
    match unsafe { core.add_PermissionRequested(&handler, &mut token) } {
        Ok(()) => {
            if let Ok(mut tokens) = PERMISSION_HANDLER_TOKENS.lock() {
                tokens.push(token);
            }
        }
        Err(e) => crate::log::warn(&format!(
            "could not register PermissionRequested handler: {e}"
        )),
    }
}

/// Taskbar buttons use ICON_SMALL. Tauri's RGBA Image upscales ICO entry 0;
/// WM_SETICON from the EXE resource is what Calculator does.
pub fn apply_native_window_icon(window: &tauri::WebviewWindow) {
    #[cfg(windows)]
    apply_native_window_icon_win(window);
    #[cfg(not(windows))]
    let _ = window;
}

/// F19: the HICONs this process set on window title bars. WM_SETICON does
/// NOT copy or take ownership (per Microsoft's WM_SETICON page — the FA-17
/// comment claiming otherwise was wrong), so the handles extracted from the
/// EXE must stay alive for as long as any window uses them. They live for
/// the process here; when an icon is replaced, the PREVIOUS owned handle
/// returned in SendMessageW's reply is the one that gets destroyed.
#[cfg(windows)]
static OWNED_WINDOW_ICONS: std::sync::Mutex<Vec<isize>> = std::sync::Mutex::new(Vec::new());

#[cfg(windows)]
fn apply_native_window_icon_win(window: &tauri::WebviewWindow) {
    let Ok(hwnd) = window.hwnd() else {
        return;
    };
    let hwnd_raw = hwnd.0 as isize;
    let mut path = [0u16; 520];
    let len = unsafe { GetModuleFileNameW(0, path.as_mut_ptr(), path.len() as u32) };
    if len == 0 {
        return;
    }
    let mut large: isize = 0;
    let mut small: isize = 0;
    let n = unsafe { ExtractIconExW(path.as_ptr(), 0, &mut large, &mut small, 1) };
    if n == 0 {
        return;
    }
    unsafe {
        let keep = |handle: isize, icon_kind: usize| {
            if handle == 0 {
                return;
            }
            // The reply is the icon the window used before. Destroy it only
            // when it is one of ours — a stock/shared handle from elsewhere
            // is not ours to free.
            let previous = SendMessageW(hwnd_raw, WM_SETICON, icon_kind, handle);
            let mut owned = OWNED_WINDOW_ICONS.lock().unwrap_or_else(|e| e.into_inner());
            if previous != 0 && owned.contains(&previous) {
                DestroyIcon(previous);
                owned.retain(|&h| h != previous);
            }
            owned.push(handle);
        };
        keep(small, ICON_SMALL);
        keep(large, ICON_BIG);
    }
}

#[cfg(test)]
mod tests;
