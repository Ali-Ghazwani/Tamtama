//! F-01/F-72: what kind of control holds keyboard focus, read through UI
//! Automation. A process name cannot tell a browser tab running a web terminal
//! from one composing an email, or VS Code's editor from its integrated
//! terminal; the focused element can.

/// What the focused element is, as far as line breaks are concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusedControl {
    /// A terminal input: a line break there runs a command.
    Terminal,
    /// A text field (UIA Edit): a line break starts a new line.
    Edit,
    /// A document (UIA Document): a word processor body, or a whole web page.
    Document,
    /// Anything else (a pane, a button, a canvas).
    Other,
    /// R-31: a password box (UIA IsPassword). Single-line; no auto-Enter.
    Password,
}

/// UIA_EditControlTypeId.
pub const UIA_EDIT: i32 = 50004;
/// UIA_DocumentControlTypeId.
pub const UIA_DOCUMENT: i32 = 50030;

/// How long a delivery waits for the answer. Chromium turns its accessibility
/// tree on lazily, so the first query after a browser starts can be slow; no
/// answer in time is treated as "unknown", which the caller flattens.
#[cfg(windows)]
const FOCUS_QUERY_TIMEOUT_MS: u64 = 250;

/// Classifies a focused element from its UIA ClassName, Name and ControlType.
///
/// - xterm.js, the terminal behind web terminals and VS Code's integrated
///   terminal, focuses a textarea with the class `xterm-helper-textarea`
///   (Chromium exposes the HTML class as the UIA ClassName) and the label
///   "Terminal input".
/// - Windows Terminal's control reports the ClassName `TermControl`.
///
/// A name that starts with "terminal" is enough on its own: a false match only
/// merges lines, a miss can run them.
pub fn classify_focused_control(class_name: &str, name: &str, control_type: i32) -> FocusedControl {
    let terminal_class = class_name
        .split_ascii_whitespace()
        .any(|c| c == "xterm-helper-textarea" || c == "TermControl");
    let terminal_name = name
        .trim_start()
        .get(..8)
        .is_some_and(|head| head.eq_ignore_ascii_case("terminal"));
    if terminal_class || terminal_name {
        FocusedControl::Terminal
    } else if control_type == UIA_EDIT {
        FocusedControl::Edit
    } else if control_type == UIA_DOCUMENT {
        FocusedControl::Document
    } else {
        FocusedControl::Other
    }
}

/// R-31: UIA reports a password box as a plain Edit; its IsPassword flag
/// wins over the class/name/type verdict.
pub fn with_password_flag(is_password: bool, classified: FocusedControl) -> FocusedControl {
    if is_password {
        FocusedControl::Password
    } else {
        classified
    }
}

/// The focused control, if it belongs to `expected_pid` and UI Automation
/// answers within the timeout. `None` means unknown.
#[cfg(windows)]
pub fn focused_control(expected_pid: u32) -> Option<FocusedControl> {
    if cfg!(test) || expected_pid == 0 {
        return None;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    // A thread of its own: COM is initialised there and nowhere else, and a
    // target that hangs keeps only this thread waiting, not the delivery.
    std::thread::Builder::new()
        .name("uia-focus".into())
        .spawn(move || {
            let _ = tx.send(query_focused_control(expected_pid));
        })
        .ok()?;
    rx.recv_timeout(std::time::Duration::from_millis(FOCUS_QUERY_TIMEOUT_MS))
        .ok()
        .flatten()
}

#[cfg(not(windows))]
pub fn focused_control(_expected_pid: u32) -> Option<FocusedControl> {
    None
}

#[cfg(windows)]
fn query_focused_control(expected_pid: u32) -> Option<FocusedControl> {
    use windows::core::Interface;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED,
    };
    use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation, IUIAutomation2};

    // SAFETY: COM is initialised on this thread before any COM call and
    // uninitialised after every interface created here has been dropped (they
    // live inside the closure).
    unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            return None;
        }
        let verdict = (|| {
            let uia: IUIAutomation =
                CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
            if let Ok(uia2) = uia.cast::<IUIAutomation2>() {
                let timeout = FOCUS_QUERY_TIMEOUT_MS as u32;
                let _ = uia2.SetConnectionTimeout(timeout);
                let _ = uia2.SetTransactionTimeout(timeout);
            }
            let element = uia.GetFocusedElement().ok()?;
            // Focus elsewhere (our own widget, another app) says nothing about
            // the target.
            if element.CurrentProcessId().ok()? as u32 != expected_pid {
                return None;
            }
            let class_name = element
                .CurrentClassName()
                .map(|s| s.to_string())
                .unwrap_or_default();
            let name = element
                .CurrentName()
                .map(|s| s.to_string())
                .unwrap_or_default();
            let control_type = element.CurrentControlType().ok()?.0;
            let is_password = element
                .CurrentIsPassword()
                .map(|b| b.as_bool())
                .unwrap_or(false);
            Some(with_password_flag(
                is_password,
                classify_focused_control(&class_name, &name, control_type),
            ))
        })();
        CoUninitialize();
        verdict
    }
}

#[cfg(test)]
mod tests;
