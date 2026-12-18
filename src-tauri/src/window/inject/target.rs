//! Classifying the focused window: terminals, consoles and the paste chord they need.

use super::super::uia::FocusedControl;
use super::super::winapi::{GetForegroundWindow, GetWindowThreadProcessId};

/// F16-16: process image names whose windows are consoles/terminals. A
/// hostile STT provider can smuggle `\n` into a transcript; typed or pasted
/// into a console, that executes. Every line break is merged for these.
///
/// F-01: hosts that pass keystrokes to a shell the app cannot see into are on
/// it too: Remote Desktop, virtual-machine and remote-control windows, and SSH
/// clients. Code editors whose UI cannot tell their terminal pane from their
/// editor (JetBrains, Visual Studio, Zed) stay here; VS Code and its forks
/// moved to `FOCUS_DECIDES_PROCESS_NAMES`.
pub(super) const CONSOLE_PROCESS_NAMES: &[&str] = &[
    "windowsterminal.exe",
    "conhost.exe",
    "openconsole.exe",
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "powershell_ise.exe",
    "mintty.exe",
    "wt.exe",
    "alacritty.exe",
    "wezterm-gui.exe",
    "wezterm.exe",
    "hyper.exe",
    "conemu.exe",
    "conemu64.exe",
    "conemuc.exe",
    "conemuc64.exe",
    "cmder.exe",
    "wsl.exe",
    "bash.exe",
    "ssh.exe",
    "tabby.exe",
    "putty.exe",
    "kitty.exe",
    "warp.exe",
    "ghostty.exe",
    "rio.exe",
    "termius.exe",
    "securecrt.exe",
    "xshell.exe",
    // Remote sessions and virtual machines: the keystrokes reach a desktop
    // whose focused window is invisible from here.
    "mstsc.exe",
    "msrdc.exe",
    "vmconnect.exe",
    "virtualboxvm.exe",
    "vmware.exe",
    "vmplayer.exe",
    "anydesk.exe",
    "teamviewer.exe",
    "rustdesk.exe",
    // Editors with an integrated terminal that UI Automation cannot tell apart.
    "devenv.exe",
    "zed.exe",
    "idea64.exe",
    "pycharm64.exe",
    "webstorm64.exe",
    "clion64.exe",
    "goland64.exe",
    "rider64.exe",
    "rustrover64.exe",
    "phpstorm64.exe",
    "rubymine64.exe",
    "datagrip64.exe",
    "studio64.exe",
];

/// Image-name prefixes for terminals that ship versioned executables
/// (MobaXterm_Personal_24.2.exe).
pub(super) const CONSOLE_PROCESS_PREFIXES: &[&str] = &["mobaxterm"];

/// F-01/F-72: hosts that show either a text field or a terminal in the same
/// process -- browsers (web terminals) and VS Code with its forks (editor and
/// integrated terminal). The focused element decides; only a positively
/// identified text field keeps its line breaks.
pub(super) const FOCUS_DECIDES_PROCESS_NAMES: &[&str] = &[
    "code.exe",
    "code - insiders.exe",
    "cursor.exe",
    "windsurf.exe",
    "codium.exe",
    "vscodium.exe",
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "brave.exe",
    "opera.exe",
    "vivaldi.exe",
];

/// F-01: top-level window classes of console hosts. A console program that is
/// not on the name list (python.exe, node.exe in classic conhost) is still in
/// a console window.
pub(super) const CONSOLE_WINDOW_CLASSES: &[&str] = &[
    "ConsoleWindowClass",
    "PseudoConsoleWindow",
    "CASCADIA_HOSTING_WINDOW_CLASS",
    "PuTTY",
    "KiTTY",
    "TscShellContainerClass",
];

pub fn window_class_is_console(class_name: &str) -> bool {
    // mintty registers "mintty" or "mintty-<pid>" for tabs.
    CONSOLE_WINDOW_CLASSES.contains(&class_name) || class_name.starts_with("mintty")
}

pub(in crate::window) fn process_image_name(image_path: &str) -> String {
    image_path
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

pub fn process_image_is_console(image_path: &str) -> bool {
    let name = process_image_name(image_path);
    CONSOLE_PROCESS_NAMES.contains(&name.as_str())
        || CONSOLE_PROCESS_PREFIXES.iter().any(|p| name.starts_with(p))
}

/// The key combination that pastes the clipboard into a target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteChord {
    CtrlV,
    ShiftInsert,
}

/// M3: terminals where Ctrl+V does not paste and Shift+Insert does. mintty
/// was confirmed live (the prompt showed `^V`); Alacritty and WezTerm are
/// taken from their documented default key bindings. PuTTY and its fork
/// KiTTY send Ctrl+V to the remote host as a literal ^V and paste on
/// Shift+Insert (documented default); without them a take was reported as
/// delivered while the remote shell received nothing.
pub(super) const SHIFT_INSERT_PROCESS_NAMES: [&str; 5] = [
    "mintty.exe",
    "alacritty.exe",
    "wezterm-gui.exe",
    "putty.exe",
    "kitty.exe",
];

pub fn paste_chord_for_image(image_path: &str) -> PasteChord {
    if SHIFT_INSERT_PROCESS_NAMES.contains(&process_image_name(image_path).as_str()) {
        PasteChord::ShiftInsert
    } else {
        PasteChord::CtrlV
    }
}

/// The image path of the process that owns the window in front, if readable.
#[cfg(windows)]
pub(super) fn foreground_process_image() -> Option<String> {
    // SAFETY: reads window state only.
    process_image_path(window_app_pid(unsafe { GetForegroundWindow() }))
}

/// A packaged (UWP) app's top-level frame belongs to ApplicationFrameHost.exe;
/// the app's own process owns a child window of it. Returns that child's
/// process for a frame-host window, `host_pid` otherwise. Pure for tests.
pub fn uwp_app_pid(host_image: Option<&str>, host_pid: u32, child_pids: &[u32]) -> u32 {
    let is_frame_host =
        host_image.is_some_and(|p| process_image_name(p) == "applicationframehost.exe");
    if !is_frame_host {
        return host_pid;
    }
    child_pids
        .iter()
        .copied()
        .find(|&pid| pid != 0 && pid != host_pid)
        .unwrap_or(host_pid)
}

/// The process that owns what `hwnd` shows: its own, or for a UWP frame the
/// app process behind it (`uwp_app_pid`).
#[cfg(windows)]
pub(in crate::window) fn window_app_pid(hwnd: isize) -> u32 {
    use super::super::winapi::{GetWindow, GW_HWNDNEXT};
    const GW_CHILD: u32 = 5;
    let mut pid: u32 = 0;
    // SAFETY: reads window state; every out pointer is valid for its call.
    unsafe {
        let _ = GetWindowThreadProcessId(hwnd, &mut pid);
        let image = process_image_path(pid);
        if !image
            .as_deref()
            .is_some_and(|p| process_image_name(p) == "applicationframehost.exe")
        {
            return pid;
        }
        let mut child_pids = Vec::new();
        let mut child = GetWindow(hwnd, GW_CHILD);
        while child != 0 && child_pids.len() < 64 {
            let mut child_pid: u32 = 0;
            let _ = GetWindowThreadProcessId(child, &mut child_pid);
            child_pids.push(child_pid);
            child = GetWindow(child, GW_HWNDNEXT);
        }
        uwp_app_pid(image.as_deref(), pid, &child_pids)
    }
}

/// F-38/F-01/F-72: whether a target must be treated as a console, so its line
/// breaks are merged. Unknown is a console: flattening a take in an editor is
/// cosmetic, keeping provider line breaks in a shell runs them.
///
/// - an unreadable process image: console;
/// - a console window class or a console process name: console;
/// - otherwise the focused element (`focus`, queried only when needed): a
///   terminal input or no answer is a console; a text field is not; a
///   document or anything else is a console only in the hosts that can show
///   either (`FOCUS_DECIDES_PROCESS_NAMES`).
///
/// Pure so the rules are unit-tested without Win32.
pub fn target_is_terminal(
    image_path: Option<&str>,
    window_class: Option<&str>,
    focus: impl FnOnce() -> Option<FocusedControl>,
) -> bool {
    let Some(image_path) = image_path else {
        return true;
    };
    if window_class.is_some_and(window_class_is_console) || process_image_is_console(image_path) {
        return true;
    }
    match focus() {
        None | Some(FocusedControl::Terminal) => true,
        Some(FocusedControl::Edit | FocusedControl::Password) => false,
        Some(FocusedControl::Document | FocusedControl::Other) => {
            FOCUS_DECIDES_PROCESS_NAMES.contains(&process_image_name(image_path).as_str())
        }
    }
}

/// R-31: auto-Enter in a password box would submit a sign-in form with
/// dictated text. Unknown focus keeps the old behaviour.
pub fn auto_enter_allowed(focus: Option<FocusedControl>) -> bool {
    focus != Some(FocusedControl::Password)
}

/// The verdict for a window: its process image, its class, and -- only when
/// those do not decide -- the element that holds keyboard focus. Meant for the
/// foreground window; the focus query ignores an element of another process.
#[cfg(windows)]
pub(super) fn window_is_terminal(hwnd: isize) -> bool {
    let pid = window_app_pid(hwnd);
    target_is_terminal(
        process_image_path(pid).as_deref(),
        window_class_name(hwnd).as_deref(),
        || super::super::uia::focused_control(pid),
    )
}

#[cfg(windows)]
pub(super) fn window_class_name(hwnd: isize) -> Option<String> {
    let mut buf = [0u16; 256];
    // SAFETY: `buf` outlives the call and its length is passed.
    let len =
        unsafe { super::super::winapi::GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    (len > 0).then(|| String::from_utf16_lossy(&buf[..len as usize]))
}

/// The verdict for a process whose window is not in front: without the
/// focused element only a positive "text field" could keep line breaks, so
/// this is a console unless proven otherwise -- which it cannot be.
#[cfg(windows)]
pub fn target_is_console(pid: u32) -> bool {
    target_is_terminal(process_image_path(pid).as_deref(), None, || None)
}

#[cfg(windows)]
pub(in crate::window) fn process_image_path(pid: u32) -> Option<String> {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    if pid == 0 {
        return None;
    }
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return None;
        };
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let queried = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if !queried {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

#[cfg(not(windows))]
pub fn target_is_console(_pid: u32) -> bool {
    false
}

/// The typed route's console verdict: the verified foreground window when
/// there is one (with its focused element), otherwise the captured target.
#[cfg(windows)]
pub(super) fn typed_target_is_terminal(fg_hwnd: isize, fg_pid: u32) -> bool {
    let pid = console_check_pid(fg_pid, crate::window::focus::captured_target_pid());
    if fg_pid != 0 && pid == fg_pid {
        window_is_terminal(fg_hwnd)
    } else {
        target_is_console(pid)
    }
}

/// The pid the typed route's console check must classify: the verified
/// foreground window receives the keystrokes, so its pid decides -- the
/// captured one only answers when no window could be verified (FS-202).
/// Pure so the decision is unit-tested without Win32.
pub fn console_check_pid(fg_pid: u32, captured_pid: u32) -> u32 {
    if fg_pid != 0 {
        fg_pid
    } else {
        captured_pid
    }
}

/// The pid whose window receives the paste: the external foreground window
/// when there is one, otherwise the captured target (the widget is ours, and
/// `restore_target_focus_if_needed` raises the captured window in that case).
/// Pure so the decision is unit-tested without Win32.
pub fn paste_target_pid(fg_pid: u32, own_pid: u32, captured_pid: u32) -> u32 {
    let external_fg = if fg_pid == own_pid { 0 } else { fg_pid };
    console_check_pid(external_fg, captured_pid)
}

#[cfg(windows)]
pub(super) fn paste_target_is_console() -> bool {
    use super::super::winapi::GetCurrentProcessId;
    if cfg!(test) {
        return false;
    }
    let mut fg_pid: u32 = 0;
    // SAFETY: both calls only read process/window state; `fg_pid` is a valid
    // out pointer for the duration of the call.
    let (fg_hwnd, own_pid) = unsafe {
        let fg_hwnd = GetForegroundWindow();
        let _ = GetWindowThreadProcessId(fg_hwnd, &mut fg_pid);
        (fg_hwnd, GetCurrentProcessId())
    };
    let pid = paste_target_pid(fg_pid, own_pid, crate::window::focus::captured_target_pid());
    // The external window in front receives the paste: ask its focused
    // element. The captured target (our widget is in front) has none to ask.
    if fg_pid != own_pid && pid == fg_pid && fg_pid != 0 {
        window_is_terminal(fg_hwnd)
    } else {
        target_is_console(pid)
    }
}

#[cfg(not(windows))]
pub(super) fn paste_target_is_console() -> bool {
    false
}
