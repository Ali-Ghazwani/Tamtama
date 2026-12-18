//! Refusing delivery to targets that cannot receive it: elevation and UIPI.

use super::super::winapi::GetForegroundWindow;
use super::target::window_app_pid;

/// What the paste route returns when no foreground window can be trusted to
/// receive Ctrl+V. The renderer matches the "No reliable paste target" prefix
/// (voice.js, i18n.js), so the wording is part of the contract.
#[cfg(windows)]
pub(super) const NO_PASTE_TARGET: &str =
    "No reliable paste target - the text was left on the clipboard.";

/// F-04: the paste route's refusal when focus moved to a console after the
/// clipboard was written. Not the "No reliable paste target" prefix: voice.js
/// must fall through to the typed route, which strips the line breaks.
#[cfg(windows)]
pub(super) const MULTILINE_PASTE_INTO_CONSOLE: &str =
    "Paste refused: the target became a terminal after the text was prepared.";

/// F-05: what every keystroke route returns when the window in front runs
/// elevated and this process does not. Windows (UIPI) discards the synthetic
/// input without telling the sender, so sending would report a delivery
/// that never happened. voice.js matches "runs as administrator".
#[cfg(windows)]
pub(crate) const ELEVATED_TARGET: &str = "The target app runs as administrator, so Windows blocks keystrokes from Tamtama - the text was left on the clipboard.";

/// The typed route's counterpart (FA-15).
#[cfg(windows)]
pub(super) const NO_TYPING_TARGET: &str =
    "No reliable typing target - the text was left on the clipboard.";

/// H7: the one gate every keystroke route passes before anything is sent.
/// `restore_target` brings the captured window back to the foreground and says
/// whether it is now a trustworthy target; without one nothing is sent, because
/// keystrokes would land in whatever else holds focus (or in this app).
/// `send` and `restore_target` are injected so the refusal runs under test,
/// where the real SendInput and focus calls must never fire.
/// F-05: `target_rejects_input` runs after the restore, against the window
/// that would receive the keystrokes.
#[cfg(windows)]
pub(super) fn send_only_to_a_reliable_target(
    restore_target: impl FnOnce() -> bool,
    target_rejects_input: impl FnOnce() -> bool,
    refusal: &str,
    send: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    if !restore_target() {
        return Err(refusal.to_string());
    }
    if target_rejects_input() {
        crate::log::info("delivery refused: elevated target");
        return Err(ELEVATED_TARGET.to_string());
    }
    send()
}

/// F-05: UIPI drops synthetic input sent to a process that runs elevated when
/// the sender does not; neither SendInput's return value nor GetLastError
/// reports it (Microsoft Learn, SendInput). An unknown elevation (the token
/// could not be queried) is not a refusal: the old behaviour stays. Pure so
/// the decision is unit-tested without Win32.
pub fn uipi_blocks_input(target_elevated: Option<bool>, sender_elevated: bool) -> bool {
    target_elevated == Some(true) && !sender_elevated
}

/// R-23: one log line per elevation verdict, with the failing step and its
/// Win32 error code when the target's elevation could not be read. The fix
/// for an unreadable elevated target waits on this evidence from a live test.
pub fn elevation_log_line(target: &Result<bool, String>, sender_elevated: bool) -> String {
    match target {
        Ok(elevated) => {
            format!("elevation check: target_elevated={elevated} sender_elevated={sender_elevated}")
        }
        Err(why) => format!(
            "elevation check: target_elevated=unknown ({why}) sender_elevated={sender_elevated}"
        ),
    }
}

/// TokenElevation of the process behind `process` (a process handle).
#[cfg(windows)]
pub(super) fn process_is_elevated(process: isize) -> Option<bool> {
    process_elevation(process).ok()
}

/// `process_is_elevated` with the failing step and Win32 error code (R-23).
#[cfg(windows)]
pub(super) fn process_elevation(process: isize) -> Result<bool, String> {
    use super::super::winapi::{GetTokenInformation, OpenProcessToken};
    use windows::Win32::Foundation::{CloseHandle, GetLastError, HANDLE};
    const TOKEN_QUERY: u32 = 0x0008;
    const TOKEN_ELEVATION_CLASS: i32 = 20;
    // SAFETY: `token` and `elevated` are valid out pointers for the calls; the
    // token handle is closed on every path once it was opened.
    unsafe {
        let mut token: isize = 0;
        if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
            return Err(format!("OpenProcessToken error {}", GetLastError().0));
        }
        let mut elevated: u32 = 0;
        let mut returned: u32 = 0;
        let ok = GetTokenInformation(
            token,
            TOKEN_ELEVATION_CLASS,
            &mut elevated as *mut u32 as *mut std::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
            &mut returned,
        );
        let err = GetLastError().0;
        let _ = CloseHandle(HANDLE(token as *mut std::ffi::c_void));
        if ok == 0 {
            Err(format!("GetTokenInformation error {err}"))
        } else {
            Ok(elevated != 0)
        }
    }
}

/// Whether the window in front would silently discard this process's
/// synthetic keystrokes (F-05).
#[cfg(windows)]
pub(super) fn foreground_rejects_synthetic_input() -> bool {
    // SAFETY: GetForegroundWindow takes no arguments and only reads.
    pid_rejects_synthetic_input(window_app_pid(unsafe { GetForegroundWindow() }))
}

/// The same check for any process: feature C checks its target up front.
#[cfg(windows)]
pub(in crate::window) fn pid_rejects_synthetic_input(fg_pid: u32) -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        GetCurrentProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    // SAFETY: read-only process queries; every opened handle is closed.
    unsafe {
        if fg_pid == 0 {
            return false;
        }
        let sender = process_is_elevated(GetCurrentProcess().0 as isize).unwrap_or(false);
        let target = match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, fg_pid) {
            Ok(handle) => {
                let elevated = process_elevation(handle.0 as isize);
                let _ = CloseHandle(handle);
                elevated
            }
            Err(e) => Err(format!("OpenProcess error {:#x}", e.code().0)),
        };
        crate::log::info(&elevation_log_line(&target, sender));
        uipi_blocks_input(target.ok(), sender)
    }
}
