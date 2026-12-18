//! Feature C: the Windows side of a command. Reads the selection in the
//! target app through UI Automation (no keystrokes), copies it with Ctrl+C
//! when UI Automation cannot, and pastes the result. Every clipboard step
//! keeps the user's clipboard (2.4) and puts it back. Nothing read is logged.

use crate::command::{self, Selection, TargetFacts};

/// What UI Automation saw in the focused control of the target.
#[derive(Debug, Clone, Default)]
pub struct Probe {
    pub terminal: bool,
    pub password: bool,
    pub read_only: bool,
    pub selection: Selection,
}

/// How long the selection read may take. Chromium builds its accessibility
/// tree lazily, so the first read in a browser can be slow.
#[cfg(windows)]
const PROBE_TIMEOUT_MS: u64 = 600;

/// The target the shortcut press captured, checked for a command. Returns
/// its window, its process and what UI Automation read there.
#[cfg(windows)]
pub fn begin() -> Result<(isize, u32, Probe), String> {
    use super::winapi::GetForegroundWindow;
    let hwnd = super::focus::captured_target_hwnd();
    if hwnd == 0 {
        return Err(command::TARGET_NONE.into());
    }
    let pid = super::inject::window_app_pid(hwnd);
    let console = super::inject::process_image_path(pid)
        .is_some_and(|path| super::inject::process_image_is_console(&path));
    // SAFETY: GetForegroundWindow takes no arguments and only reads.
    let in_front = unsafe { GetForegroundWindow() } == hwnd;
    let probe = if in_front && !console {
        probe_focused(pid)
    } else {
        Probe::default()
    };
    let facts = TargetFacts {
        own_window: pid == 0 || pid == std::process::id(),
        elevated: super::inject::pid_rejects_synthetic_input(pid),
        console,
        terminal: probe.terminal,
        password: probe.password,
        read_only: probe.read_only,
    };
    if let Some(refusal) = command::refusal(&facts) {
        return Err(refusal.into());
    }
    Ok((hwnd, pid, probe))
}

#[cfg(not(windows))]
pub fn begin() -> Result<(isize, u32, Probe), String> {
    Err(command::TARGET_NONE.into())
}

/// Reads the focused control on a thread of its own, with a time limit, so a
/// hung UI Automation provider cannot hold the command.
#[cfg(windows)]
fn probe_focused(pid: u32) -> Probe {
    let (tx, rx) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("command-probe".into())
        .spawn(move || {
            let _ = tx.send(probe_now(pid));
        });
    if spawned.is_err() {
        return Probe::default();
    }
    rx.recv_timeout(std::time::Duration::from_millis(PROBE_TIMEOUT_MS))
        .unwrap_or_default()
}

#[cfg(windows)]
fn probe_now(pid: u32) -> Probe {
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED,
    };
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationTextPattern, IUIAutomationValuePattern,
        UIA_TextPatternId, UIA_ValuePatternId,
    };
    // SAFETY: COM is initialised on this short-lived thread and released on
    // the way out; every interface is created and used here only, and every
    // result is checked.
    unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            return Probe::default();
        }
        struct ComGuard;
        impl Drop for ComGuard {
            fn drop(&mut self) {
                // SAFETY: pairs the successful CoInitializeEx above.
                unsafe { CoUninitialize() };
            }
        }
        let _com = ComGuard;
        let Ok(uia) =
            CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
        else {
            return Probe::default();
        };
        let Ok(element) = uia.GetFocusedElement() else {
            return Probe::default();
        };
        if element.CurrentProcessId().map(|p| p as u32) != Ok(pid) {
            return Probe::default();
        }
        let is_password = element
            .CurrentIsPassword()
            .map(|b| b.as_bool())
            .unwrap_or(false);
        let class_name = element
            .CurrentClassName()
            .map(|s| s.to_string())
            .unwrap_or_default();
        let name = element
            .CurrentName()
            .map(|s| s.to_string())
            .unwrap_or_default();
        let control_type = element.CurrentControlType().map(|t| t.0).unwrap_or(0);
        let kind = super::uia::with_password_flag(
            is_password,
            super::uia::classify_focused_control(&class_name, &name, control_type),
        );
        let mut probe = Probe {
            terminal: kind == super::uia::FocusedControl::Terminal,
            password: kind == super::uia::FocusedControl::Password,
            ..Probe::default()
        };
        if probe.terminal || probe.password {
            return probe;
        }
        probe.read_only = element
            .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .and_then(|p| p.CurrentIsReadOnly())
            .map(|b| b.as_bool())
            .unwrap_or(false);
        let Ok(ranges) = element
            .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
            .and_then(|p| p.GetSelection())
        else {
            return probe;
        };
        let count = ranges.Length().unwrap_or(0);
        let room = command::MAX_SELECTION_CHARS as i32 + 1;
        let mut text = String::new();
        for i in 0..count {
            if let Ok(part) = ranges.GetElement(i).and_then(|r| r.GetText(room)) {
                text.push_str(&part.to_string());
            }
            if text.chars().count() > command::MAX_SELECTION_CHARS {
                break;
            }
        }
        probe.selection = if text.trim().is_empty() {
            Selection::Empty
        } else {
            Selection::Text(text)
        };
        probe
    }
}

/// The selection read again, for the check before the paste.
#[cfg(windows)]
pub fn selection_now(hwnd: isize, pid: u32) -> Option<u64> {
    use super::winapi::GetForegroundWindow;
    // SAFETY: GetForegroundWindow takes no arguments and only reads.
    if unsafe { GetForegroundWindow() } != hwnd {
        return None;
    }
    match probe_focused(pid).selection {
        Selection::Text(text) => Some(command::fingerprint(&text)),
        _ => None,
    }
}

#[cfg(not(windows))]
pub fn selection_now(_hwnd: isize, _pid: u32) -> Option<u64> {
    None
}

/// Whether the target window is still in front.
#[cfg(windows)]
pub fn target_in_front(hwnd: isize) -> bool {
    // SAFETY: GetForegroundWindow takes no arguments and only reads.
    unsafe { super::winapi::GetForegroundWindow() == hwnd }
}

#[cfg(not(windows))]
pub fn target_in_front(_hwnd: isize) -> bool {
    false
}

/// Ctrl+C fallback: copies the selection with the user's clipboard kept and
/// put back. `None` when nothing was copied. Waits for the command shortcut
/// to be let go first, so a held Win or Alt cannot turn Ctrl+C into another
/// shortcut.
#[cfg(windows)]
pub fn copy_selection(hotkey: &str, pid: u32) -> Result<Option<String>, String> {
    use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
    super::inject::wait_for_hotkey_release(hotkey, std::time::Duration::from_secs(1));
    let snapshot = super::clipboard::snapshot_now()?;
    let Some(sentinel_seq) = super::clipboard::write_recorded(command::COPY_SENTINEL, snapshot)?
    else {
        return Ok(None);
    };
    let sent = super::inject::send_ctrl_c_for_hotkey(hotkey);
    let mut copied = None;
    if sent.is_ok() {
        let deadline = std::time::Instant::now() + command::COPY_WAIT;
        while std::time::Instant::now() < deadline {
            std::thread::sleep(command::COPY_POLL);
            // SAFETY: a plain read of the clipboard sequence number.
            let seq = unsafe { GetClipboardSequenceNumber() };
            if seq != sentinel_seq {
                // Give the owner a moment to finish writing its formats.
                std::thread::sleep(command::COPY_POLL);
                // SAFETY: as above.
                let settled = unsafe { GetClipboardSequenceNumber() };
                copied = super::clipboard::get_clipboard_text()
                    .ok()
                    .flatten()
                    .filter(|t| t != command::COPY_SENTINEL);
                super::clipboard::mark_written(snapshot, settled);
                break;
            }
        }
    }
    let _ = super::clipboard::restore_now(snapshot);
    sent?;
    let image = super::inject::process_image_path(pid);
    Ok(copied.filter(|t| !command::looks_like_line_copy(image.as_deref(), t)))
}

#[cfg(not(windows))]
pub fn copy_selection(_hotkey: &str, _pid: u32) -> Result<Option<String>, String> {
    Ok(None)
}

/// Pastes `text` over the selection and puts the user's clipboard back.
#[cfg(windows)]
pub fn paste(text: &str, hotkey: &str) -> Result<(), String> {
    let snapshot = super::clipboard::snapshot_now()?;
    if let Err(e) = super::clipboard::write_recorded(text, snapshot) {
        let _ = super::clipboard::restore_now(snapshot);
        return Err(e);
    }
    let sent = super::inject::send_ctrl_v_for_hotkey(hotkey);
    if sent.is_err() {
        // The result stays on the clipboard for the user to paste.
        super::clipboard::discard_now(snapshot);
        return sent;
    }
    std::thread::sleep(std::time::Duration::from_millis(
        command::RESTORE_AFTER_PASTE_MS,
    ));
    let _ = super::clipboard::restore_now(snapshot);
    Ok(())
}

#[cfg(not(windows))]
pub fn paste(_text: &str, _hotkey: &str) -> Result<(), String> {
    Ok(())
}

/// Puts `text` on the clipboard (kept out of clipboard history).
pub fn copy_to_clipboard(text: &str) -> Result<(), String> {
    super::clipboard::write_text(text).map(|_| ())
}
