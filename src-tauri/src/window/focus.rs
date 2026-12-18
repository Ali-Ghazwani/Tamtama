//! Foreground-target capture and restore for keystroke delivery.

use super::now_millis;
use super::winapi::{
    AttachThreadInput, BringWindowToTop, DwmGetWindowAttribute, GetAncestor, GetClassNameW,
    GetCurrentProcessId, GetCurrentThreadId, GetForegroundWindow, GetWindow, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, SetForegroundWindow, ShowWindow,
    DWMWA_CLOAKED, GA_ROOT, GW_HWNDNEXT, SW_RESTORE,
};

/// F16-34: the captured target used to live in four separate statics (hwnd,
/// captured-at, title, pid) written and read with no common lock, so the
/// restore could assemble a torn snapshot -- new hwnd with the old title, or
/// a pid read after the window it belonged to was replaced. One struct under
/// one lock: capture writes it whole, restore clones it whole.
#[derive(Clone)]
struct CapturedTarget {
    hwnd: isize,
    captured_at_ms: u64,
    /// The window title at capture time, so a reuse of the captured hwnd
    /// within its freshness window can still tell a page/document the user
    /// navigated away from apart from the one that was actually focused when
    /// captured -- see cached_target_still_matches.
    title: String,
    /// F16-16: pid of the captured target, kept beside the hwnd so the typed
    /// injection route can identify console targets without re-walking Win32.
    pid: u32,
}

#[cfg(windows)]
static FOCUS_TARGET: std::sync::Mutex<CapturedTarget> = std::sync::Mutex::new(CapturedTarget {
    hwnd: 0,
    captured_at_ms: 0,
    title: String::new(),
    pid: 0,
});

/// F16-16: the pid captured with the last external target window (`0` when
/// none was captured or on a non-Windows build).
#[cfg(windows)]
pub fn captured_target_pid() -> u32 {
    FOCUS_TARGET.lock().unwrap_or_else(|e| e.into_inner()).pid
}

#[cfg(not(windows))]
pub fn captured_target_pid() -> u32 {
    0
}

/// The window captured when the current take started (`0` when none).
#[cfg(windows)]
pub fn captured_target_hwnd() -> isize {
    FOCUS_TARGET.lock().unwrap_or_else(|e| e.into_inner()).hwnd
}

/// H-01: auto-Enter is sent only into the window the take started in. The
/// text itself still goes to the window in front (owner decision M1), but a
/// switch to another window while the take was processed must not send the
/// line there. Nothing captured means no Enter.
pub(crate) fn enter_target_is_captured(current_fg: isize, captured: isize) -> bool {
    captured != 0 && current_fg == captured
}

/// Review R-03: the window Enter must match. The renderer sends the window
/// captured when the delivered take started (`Some(0)` when the joined text
/// came from takes in different windows). Every hotkey press re-captures the
/// global target, so that global value is only the fallback for a caller that
/// sends no target.
pub(crate) fn enter_expected_target(take_target: Option<isize>, captured: isize) -> isize {
    take_target.unwrap_or(captured)
}

#[cfg(windows)]
pub(crate) fn window_title(hwnd: isize) -> String {
    let mut buf = [0u16; 512];
    let len = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize])
}

/// How long a captured foreground window may be trusted as "the app the user
/// was just in" before `restore_target_focus_if_needed` refuses to reuse it.
/// Bounds two failure modes of an otherwise-unbounded cache: a window closed
/// long ago whose HWND value was recycled by an unrelated window (`IsWindow`
/// alone cannot detect this -- it only proves *some* window currently holds
/// that handle), and a window the user simply moved on from in the meantime.
#[cfg(windows)]
const LAST_EXTERNAL_HWND_MAX_AGE_MS: u64 = 120_000;

/// Pure staleness check, kept separate from the Win32 shell so it can be unit
/// tested directly. `0` means "never captured".
fn is_capture_fresh(captured_at_ms: u64, now_ms: u64, max_age_ms: u64) -> bool {
    captured_at_ms != 0 && now_ms.saturating_sub(captured_at_ms) <= max_age_ms
}

/// True if a cached focus target is still probably showing what it was when
/// captured. `IsWindow` alone only proves *some* window still owns the
/// handle within LAST_EXTERNAL_HWND_MAX_AGE_MS -- not that the user hasn't
/// navigated it elsewhere (a browser tab loading a different page, a
/// document reopened with different content) while briefly alt-tabbed back
/// into Tamtama. A changed window title is the cheap signal available for
/// "this probably isn't the same page/document anymore". FA-08: an empty
/// captured title used to match anything; a title that APPEARS between
/// capture and restore is exactly the navigate-away signal, so empty now
/// matches only empty (the F16-33 pid re-check still guards process
/// recycling underneath this).
fn strip_title_decorations(title: &str) -> &str {
    title
        .trim_start_matches(|c: char| {
            c == '*' || c == '●' || c == '(' || c.is_ascii_digit() || c == ')'
        })
        .trim()
}

fn cached_target_still_matches(captured_title: &str, current_title: &str) -> bool {
    if captured_title == current_title {
        return true;
    }
    if captured_title.is_empty() || current_title.is_empty() {
        return false;
    }
    let stripped_captured = strip_title_decorations(captured_title);
    let stripped_current = strip_title_decorations(current_title);
    !stripped_captured.is_empty() && stripped_captured == stripped_current
}

/// R-09: what decides whether a window can take a paste.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WindowFacts<'a> {
    pub class: &'a str,
    pub visible: bool,
    /// DWM hides it: another virtual desktop, a suspended UWP frame.
    pub cloaked: bool,
    /// Its own root (`GA_ROOT`), not a child control.
    pub is_root: bool,
}

/// The desktop, the taskbars and the popup-menu class: never a paste target.
const SHELL_WINDOW_CLASSES: &[&str] = &[
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "#32768",
];

pub(crate) fn is_eligible_target(facts: &WindowFacts) -> bool {
    facts.visible && !facts.cloaked && facts.is_root && !SHELL_WINDOW_CLASSES.contains(&facts.class)
}

#[cfg(windows)]
pub(crate) fn window_is_eligible(hwnd: isize) -> bool {
    if hwnd == 0 {
        return false;
    }
    let mut buf = [0u16; 256];
    let len = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    let class = String::from_utf16_lossy(&buf[..len.max(0) as usize]);
    let mut cloaked: u32 = 0;
    let cloaked_read = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut std::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
        )
    } == 0;
    is_eligible_target(&WindowFacts {
        class: &class,
        visible: unsafe { IsWindowVisible(hwnd) } != 0,
        cloaked: cloaked_read && cloaked != 0,
        is_root: unsafe { GetAncestor(hwnd, GA_ROOT) } == hwnd,
    })
}

/// What a take start (or a foreground change) records as the paste target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CaptureChoice {
    /// The external window in front.
    Foreground,
    /// One of our own windows other than the panel (tray menu, widget): the
    /// last app the user was in.
    LastExternal,
    /// No target: the panel, the desktop or a taskbar is in front.
    Clear,
}

/// R-09: with the panel in front, the window under it (often the browser)
/// used to be captured and receive the paste. The panel now means "no
/// target", so the text stays on the clipboard with a notice.
pub(crate) fn capture_choice(
    fg_is_own: bool,
    fg_is_panel: bool,
    fg_eligible: bool,
) -> CaptureChoice {
    match (fg_is_own, fg_is_panel, fg_eligible) {
        (true, true, _) => CaptureChoice::Clear,
        (true, false, _) => CaptureChoice::LastExternal,
        (false, _, true) => CaptureChoice::Foreground,
        (false, _, false) => CaptureChoice::Clear,
    }
}

/// The main panel's window, recorded at setup (`0` until then).
static MAIN_PANEL_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

#[cfg(windows)]
pub fn remember_main_panel(win: &tauri::WebviewWindow) {
    if let Ok(hwnd) = win.hwnd() {
        MAIN_PANEL_HWND.store(hwnd.0 as isize, std::sync::atomic::Ordering::SeqCst);
    }
}

#[cfg(not(windows))]
pub fn remember_main_panel(_win: &tauri::WebviewWindow) {}

#[cfg(windows)]
fn is_main_panel(hwnd: isize) -> bool {
    let panel = MAIN_PANEL_HWND.load(std::sync::atomic::Ordering::SeqCst);
    panel != 0 && hwnd != 0 && unsafe { GetAncestor(hwnd, GA_ROOT) } == panel
}

/// The foreground as the tracker last saw it. `None`: the tracker is not
/// running, so the caller walks the z-order instead. `Some` with hwnd 0: the
/// panel (or no eligible window) was in front last.
#[cfg(windows)]
static LAST_EXTERNAL: std::sync::Mutex<Option<CapturedTarget>> = std::sync::Mutex::new(None);

#[cfg(windows)]
fn cleared_target() -> CapturedTarget {
    CapturedTarget {
        hwnd: 0,
        captured_at_ms: 0,
        title: String::new(),
        pid: 0,
    }
}

#[cfg(windows)]
fn track_foreground(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    let mut pid: u32 = 0;
    unsafe {
        let _ = GetWindowThreadProcessId(hwnd, &mut pid);
    }
    if pid == 0 {
        return;
    }
    let own = pid == unsafe { GetCurrentProcessId() };
    let next = match capture_choice(
        own,
        own && is_main_panel(hwnd),
        !own && window_is_eligible(hwnd),
    ) {
        CaptureChoice::Foreground => CapturedTarget {
            hwnd,
            captured_at_ms: now_millis(),
            title: window_title(hwnd),
            pid,
        },
        CaptureChoice::Clear => cleared_target(),
        // The tray menu or the widget: the app before it stays the target.
        CaptureChoice::LastExternal => return,
    };
    if next.hwnd != 0 {
        remember_seen_app(&app_name_of(next.hwnd));
    }
    *LAST_EXTERNAL.lock().unwrap_or_else(|e| e.into_inner()) = Some(next);
}

#[cfg(windows)]
unsafe extern "system" fn on_foreground_changed(
    _hook: windows::Win32::UI::Accessibility::HWINEVENTHOOK,
    _event: u32,
    hwnd: windows::Win32::Foundation::HWND,
    id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    // OBJID_WINDOW only: the window itself, not one of its parts.
    if id_object == 0 {
        track_foreground(hwnd.0 as isize);
    }
}

/// R-09: a thread with its own message loop follows foreground changes
/// (`SetWinEventHook`, out of context: no DLL is injected anywhere), so a
/// take started from the tray menu goes to the app the user was in, not to
/// whatever sits under the menu in the z-order.
#[cfg(windows)]
pub fn spawn_foreground_tracker() {
    use windows::Win32::Foundation::{HMODULE, HWND};
    use windows::Win32::UI::Accessibility::SetWinEventHook;
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GetMessageW, EVENT_SYSTEM_FOREGROUND, MSG, WINEVENT_OUTOFCONTEXT,
    };
    if cfg!(test) {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("foreground-tracker".into())
        .spawn(|| unsafe {
            track_foreground(GetForegroundWindow());
            let hook = SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                HMODULE::default(),
                Some(on_foreground_changed),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            );
            if hook.is_invalid() {
                *LAST_EXTERNAL.lock().unwrap_or_else(|e| e.into_inner()) = None;
                crate::log::warn("foreground tracker unavailable; using the z-order walk");
                return;
            }
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
                DispatchMessageW(&msg);
            }
        });
    if spawned.is_err() {
        crate::log::warn("foreground tracker thread did not start");
    }
}

#[cfg(not(windows))]
pub fn spawn_foreground_tracker() {}

/// The tracker's last external window when it is still the same live,
/// eligible window. `Some(None)`: the tracker says there is no target.
#[cfg(windows)]
fn last_external_target() -> Option<Option<CapturedTarget>> {
    let last = LAST_EXTERNAL
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()?;
    if last.hwnd == 0 {
        return Some(None);
    }
    let mut pid_now: u32 = 0;
    unsafe {
        let _ = GetWindowThreadProcessId(last.hwnd, &mut pid_now);
    }
    if unsafe { IsWindow(last.hwnd) } == 0 || pid_now != last.pid || !window_is_eligible(last.hwnd)
    {
        return None;
    }
    Some(Some(CapturedTarget {
        captured_at_ms: now_millis(),
        title: window_title(last.hwnd),
        ..last
    }))
}

#[cfg(windows)]
fn find_top_external_window(start: isize, current_pid: u32) -> Option<(isize, u32, String)> {
    unsafe {
        let mut curr = if start != 0 {
            GetWindow(start, GW_HWNDNEXT)
        } else {
            0
        };
        while curr != 0 {
            let mut pid: u32 = 0;
            let _ = GetWindowThreadProcessId(curr, &mut pid);
            if pid != 0
                && pid != current_pid
                && IsWindowVisible(curr) != 0
                && IsIconic(curr) == 0
                && window_is_eligible(curr)
            {
                let title = window_title(curr);
                if !title.is_empty() {
                    return Some((curr, pid, title));
                }
            }
            curr = GetWindow(curr, GW_HWNDNEXT);
        }
        None
    }
}

#[cfg(windows)]
pub fn capture_active_target_window() {
    unsafe {
        let fg = GetForegroundWindow();
        if fg == 0 {
            return;
        }
        let mut pid: u32 = 0;
        let _ = GetWindowThreadProcessId(fg, &mut pid);
        if pid == 0 {
            return;
        }
        let current_pid = GetCurrentProcessId();
        let own = pid == current_pid;
        let choice = capture_choice(
            own,
            own && is_main_panel(fg),
            !own && window_is_eligible(fg),
        );
        let next = match choice {
            CaptureChoice::Foreground => Some(CapturedTarget {
                hwnd: fg,
                captured_at_ms: now_millis(),
                title: window_title(fg),
                pid,
            }),
            CaptureChoice::Clear => Some(cleared_target()),
            CaptureChoice::LastExternal => match last_external_target() {
                Some(tracked) => Some(tracked.unwrap_or_else(cleared_target)),
                None => find_top_external_window(fg, current_pid).map(|(hwnd, ext_pid, title)| {
                    CapturedTarget {
                        hwnd,
                        captured_at_ms: now_millis(),
                        title,
                        pid: ext_pid,
                    }
                }),
            },
        };
        if let Some(next) = next {
            if next.hwnd == 0 {
                crate::log::info("take target: none (panel, desktop or taskbar in front)");
            }
            *FOCUS_TARGET.lock().unwrap_or_else(|e| e.into_inner()) = next;
        }
    }
}

#[cfg(not(windows))]
pub fn capture_active_target_window() {}

/// Captures the window in front and returns it, so the renderer can keep it
/// with the take that started (review R-03). `0` when none is known.
#[tauri::command]
pub fn capture_active_target() -> Result<i64, String> {
    capture_active_target_window();
    #[cfg(windows)]
    {
        Ok(captured_target_hwnd() as i64)
    }
    #[cfg(not(windows))]
    {
        Ok(0)
    }
}

/// Feature A: the process name behind `hwnd` (for a UWP frame, the app's own
/// process), as rules store it. Empty when it cannot be read.
#[cfg(windows)]
fn app_name_of(hwnd: isize) -> String {
    if hwnd == 0 {
        return String::new();
    }
    super::inject::process_image_path(super::inject::window_app_pid(hwnd))
        .map(|path| crate::app_style::app_name(&path))
        .unwrap_or_default()
}

#[cfg(not(windows))]
fn app_name_of(_hwnd: isize) -> String {
    String::new()
}

/// Feature A: the apps the user was in lately, newest first, for the rule
/// editor's picker. Process names only, in memory only.
static SEEN_APPS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
const MAX_SEEN_APPS: usize = 20;

pub(crate) fn remember_seen_app(name: &str) {
    if name.is_empty() {
        return;
    }
    let mut seen = SEEN_APPS.lock().unwrap_or_else(|e| e.into_inner());
    seen.retain(|n| n != name);
    seen.insert(0, name.to_string());
    seen.truncate(MAX_SEEN_APPS);
}

#[tauri::command]
pub fn seen_app_names() -> Vec<String> {
    SEEN_APPS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The window a take starts in, and what its app's rule gives the take.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TakeTarget {
    pub hwnd: i64,
    pub style: Option<String>,
    pub mode: Option<String>,
    pub auto_enter: Option<bool>,
}

pub(crate) fn take_target_for(hwnd: i64, app: &str, voice: &crate::config::Voice) -> TakeTarget {
    let found = if hwnd == 0 {
        None
    } else {
        crate::app_style::resolve(voice.app_styles_enabled, &voice.app_rules, app)
    }
    .unwrap_or_default();
    TakeTarget {
        hwnd,
        style: found.style,
        mode: found.mode,
        auto_enter: found.auto_enter,
    }
}

/// Feature A: `capture_active_target` plus the app's rule, resolved now so
/// the take keeps it (a later take in another app never reads it).
#[tauri::command]
pub fn capture_take_target(core: tauri::State<'_, crate::Core>) -> Result<TakeTarget, String> {
    let hwnd = capture_active_target()?;
    let app = app_name_of(hwnd as isize);
    remember_seen_app(&app);
    Ok(take_target_for(hwnd, &app, &core.config.get().voice))
}

/// The scalar inputs to [`decide_paste_target`], bundled so the decision
/// stays under clippy's argument-count point and reads like the other
/// pure helpers in this module (`WorkAreaPhysical`, `WidgetPosition`, ...).
#[derive(Debug, Clone, Copy)]
struct FocusSnapshot {
    current_fg: isize,
    current_fg_pid: u32,
    current_pid: u32,
    captured: isize,
    /// F16-33: the pid recorded at capture time (never 0 -- capture refuses 0).
    captured_pid: u32,
    /// F16-33: the pid that owns `captured` RIGHT NOW. Windows reuses hwnd
    /// values across processes; when these two differ, the captured window is
    /// gone and a stranger owns the handle.
    captured_pid_now: u32,
    captured_at: u64,
    now: u64,
}

/// Decides which window should receive the injected paste.
///
/// The current foreground window usually IS where the user is working, so a
/// real external window in front is taken as the target. When our own window
/// is in front (the widget drew focus) we defer to the last captured external
/// window instead. `None` means "no reliable target" -- the capture is stale or
/// its window is gone -- and the caller then refuses to inject rather than
/// paste into a window the user is not actually looking at.
///
/// Deliberately pure (no Win32) so the decision is unit-testable; the caller
/// supplies `is_window`/`title_matches` closures that probe the OS.
fn decide_paste_target(
    snap: FocusSnapshot,
    is_window: impl Fn(isize) -> bool,
    title_matches: impl Fn() -> bool,
) -> Option<isize> {
    if snap.current_fg != 0 && snap.current_fg_pid != snap.current_pid {
        // A real external window is in front -- that is the user's target.
        return Some(snap.current_fg);
    }
    // Our own window (or none) is in front: fall back to the captured one.
    let fresh = is_capture_fresh(snap.captured_at, snap.now, LAST_EXTERNAL_HWND_MAX_AGE_MS);
    if fresh
        && snap.captured != 0
        && is_window(snap.captured)
        // F16-33: IsWindow only proves SOME window owns the handle. If a
        // different process owns it now, the hwnd was recycled and the
        // captured window is gone -- typing there would land in a stranger's
        // window. Fail closed: a pid query that returns 0 (a half-dead
        // window) also refuses.
        && snap.captured_pid != 0
        && snap.captured_pid_now == snap.captured_pid
        && title_matches()
    {
        return Some(snap.captured);
    }
    None
}

/// R-09: the delivery decision. The panel in front gets no paste (the text
/// stays on the clipboard with a notice); an external window in front that
/// cannot take a paste (desktop, taskbar, cloaked) is treated like our own
/// window in front, so the captured target is tried instead.
fn decide_delivery_target(
    panel_in_front: bool,
    fg_eligible: bool,
    mut snap: FocusSnapshot,
    is_window: impl Fn(isize) -> bool,
    title_matches: impl Fn() -> bool,
) -> Option<isize> {
    if panel_in_front {
        return None;
    }
    if !fg_eligible && snap.current_fg_pid != snap.current_pid {
        snap.current_fg = 0;
    }
    decide_paste_target(snap, is_window, title_matches)
}

/// Brings `hwnd` to the foreground reliably, retrying where a single
/// `SetForegroundWindow` from a background process is refused.
///
/// Windows lets the foreground process set the foreground; from the background
/// (our widget being shown while the user works elsewhere) it is often denied
/// unless we attach to the target's input queue or fake a key tap. One attempt
/// is not enough -- the restore has been observed to miss and land the
/// following Ctrl+V on the widget. Retry a bounded number of times, then log
/// whether we actually reached the target so a residual failure is visible
/// instead of silent.
#[cfg(windows)]
fn bring_window_to_front(hwnd: isize, current_fg: isize) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
        VK_MENU,
    };

    unsafe {
        let current_thread = GetCurrentThreadId();
        let target_thread = GetWindowThreadProcessId(hwnd, std::ptr::null_mut());
        let fg_thread = if current_fg != 0 {
            GetWindowThreadProcessId(current_fg, std::ptr::null_mut())
        } else {
            0
        };

        if IsIconic(hwnd) != 0 {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }

        let attached_fg = if fg_thread != 0 && fg_thread != current_thread {
            AttachThreadInput(current_thread, fg_thread, 1) != 0
        } else {
            false
        };
        let attached_target = if target_thread != 0 && target_thread != current_thread {
            AttachThreadInput(current_thread, target_thread, 1) != 0
        } else {
            false
        };

        let make_alt = |up: bool| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_MENU,
                    wScan: 0,
                    dwFlags: if up {
                        KEYEVENTF_KEYUP
                    } else {
                        Default::default()
                    },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };

        let mut success = false;
        for _ in 0..3 {
            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);
            if GetForegroundWindow() == hwnd {
                success = true;
                break;
            }
            // A bare Alt also opens the target's menu bar and can swallow the
            // next keystroke, so it stays the fallback for when the attach was
            // not enough. F16-35: but never while the user is PHYSICALLY
            // holding Alt -- the synthetic up releases their real Alt (an
            // AltGr chord, a numeric alt-code mid-composition) and the
            // matching down leaves a logically stuck key when they release.
            // Held means the attach and SetForegroundWindow carry the raise.
            let alt_is_held = GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000 != 0;
            if !alt_is_held {
                let alt_inputs = [make_alt(false), make_alt(true)];
                let _ = SendInput(&alt_inputs, std::mem::size_of::<INPUT>() as i32);
            }
            let _ = SetForegroundWindow(hwnd);
            if GetForegroundWindow() == hwnd {
                success = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }

        if attached_fg {
            let _ = AttachThreadInput(current_thread, fg_thread, 0);
        }
        if attached_target {
            let _ = AttachThreadInput(current_thread, target_thread, 0);
        }

        let target_title = window_title(hwnd);
        let reached = GetForegroundWindow() == hwnd;
        // HSA-004: SECURITY.md promises window titles stay dev-console-only;
        // an unconditional eprintln shipped the paste target's document title
        // to any attached stderr in release builds.
        if cfg!(debug_assertions) && success && reached {
            eprintln!(
                "Tamtama: paste target '{}' is in the foreground",
                target_title
            );
        }
        std::thread::sleep(std::time::Duration::from_millis(40));

        // F16-15: the caller must not type into whatever IS foreground. Report
        // the final state (re-read after the settle sleep) as the return value
        // so a failed raise keeps the text on the clipboard instead.
        let brought = GetForegroundWindow() == hwnd;
        if !brought {
            crate::log::warn("could not bring paste target to front; injection will be refused");
        }
        brought
    }
}

/// Returns false when no reliable target exists; the caller must not inject.
#[cfg(windows)]
pub fn restore_target_focus_if_needed() -> bool {
    if cfg!(test) {
        return true;
    }

    unsafe {
        let current_fg = GetForegroundWindow();
        let mut current_fg_pid: u32 = 0;
        let _ = GetWindowThreadProcessId(current_fg, &mut current_fg_pid);
        let current_pid = GetCurrentProcessId();
        let target_snapshot = FOCUS_TARGET
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let saved_hwnd = target_snapshot.hwnd;
        // F16-33: who owns the captured handle NOW. Compared against the pid
        // recorded at capture; a recycled hwnd (another process) is refused.
        let mut captured_pid_now: u32 = 0;
        let _ = GetWindowThreadProcessId(saved_hwnd, &mut captured_pid_now);

        let panel_in_front = is_main_panel(current_fg);
        if panel_in_front {
            crate::log::info("the panel is in front; the text stays on the clipboard");
        }
        let target = decide_delivery_target(
            panel_in_front,
            current_fg_pid == current_pid || window_is_eligible(current_fg),
            FocusSnapshot {
                current_fg,
                current_fg_pid,
                current_pid,
                captured: saved_hwnd,
                captured_pid: target_snapshot.pid,
                captured_pid_now,
                captured_at: target_snapshot.captured_at_ms,
                now: now_millis(),
            },
            |h| IsWindow(h) != 0,
            || cached_target_still_matches(&target_snapshot.title, &window_title(saved_hwnd)),
        );

        match target {
            Some(t) if t != 0 && t != current_fg && IsWindow(t) != 0 => {
                // The external foreground (usually the user's app) is taken
                // when it exists; otherwise we restore the captured one.
                // F16-15: a failed raise means the keystrokes would go to
                // whatever IS foreground; refuse so the text stays on the
                // clipboard.
                if !bring_window_to_front(t, current_fg) {
                    return false;
                }
                true
            }
            Some(t) if t != 0 && t == current_fg => {
                // Already where the user is looking; nothing to restore.
                let _ = t;
                true
            }
            _ => {
                crate::log::warn(&format!(
                    "no reliable paste target; refusing to inject. foreground_pid={current_fg_pid}, current_pid={current_pid}, captured={saved_hwnd}"
                ));
                false
            }
        }
    }
}

#[cfg(not(windows))]
pub fn restore_target_focus_if_needed() -> bool {
    true
}

#[cfg(test)]
mod tests;
