//! Win32 clipboard marshal (CF_UNICODETEXT) and its IPC commands.

use super::inject::{sanitize_for_output, validate_output_text_length};
use super::winapi::GlobalFree;

mod snapshot;
pub use snapshot::{
    __cmd__clipboard_discard, __cmd__clipboard_restore, __cmd__clipboard_snapshot,
    __tauri_command_name_clipboard_discard, __tauri_command_name_clipboard_restore,
    __tauri_command_name_clipboard_snapshot,
};
pub use snapshot::{clipboard_discard, clipboard_restore, clipboard_snapshot};

/// Feature C: the clipboard steps of a command (`command_io`).
pub(super) fn snapshot_now() -> Result<u64, String> {
    snapshot::take_snapshot().map(|s| s.id)
}

pub(super) fn restore_now(id: u64) -> Result<&'static str, String> {
    snapshot::restore_snapshot(id)
}

pub(super) fn discard_now(id: u64) {
    snapshot::clipboard_discard(id);
}

pub(super) fn mark_written(id: u64, seq: u32) {
    snapshot::record_written_seq(id, seq);
}

/// Writes `text` (sanitized, kept out of clipboard history) and returns the
/// sequence number of the write.
pub(super) fn write_text(text: &str) -> Result<Option<u32>, String> {
    validate_output_text_length(text)?;
    write_clipboard_text(text)
}

/// [`write_text`], with the write recorded on snapshot `id` for its restore.
pub(super) fn write_recorded(text: &str, id: u64) -> Result<Option<u32>, String> {
    let seq = write_text(text)?;
    if let Some(seq) = seq {
        snapshot::record_written_seq(id, seq);
    }
    Ok(seq)
}

#[cfg(all(test, windows))]
static FORCED_CLIPBOARD_GUARD: std::sync::Mutex<()> = std::sync::Mutex::new(());
#[cfg(windows)]
static FORCE_CLIPBOARD_PATH: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
#[cfg(all(test, windows))]
static FORCE_OPEN_FAILURES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
// F17 A-012 failure scenarios. 0 = real calls; 1 = a simulated open success
// plus a failing EmptyClipboard; 2 = a simulated open success, a succeeding
// EmptyClipboard and a failing SetClipboardData. Neither scenario touches the
// user's clipboard: the open itself is simulated, so the real
// EmptyClipboard / SetClipboardData never run.
#[cfg(all(test, windows))]
static FORCED_SCENARIO: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cfg(windows)]
fn clipboard_scenario_forced_open() -> bool {
    #[cfg(all(test, windows))]
    {
        if FORCED_SCENARIO.load(std::sync::atomic::Ordering::SeqCst) != 0 {
            return true;
        }
    }
    false
}

#[cfg(windows)]
fn empty_clipboard_checked() -> Result<(), windows::core::Error> {
    use windows::Win32::System::DataExchange::EmptyClipboard;
    #[cfg(all(test, windows))]
    {
        match FORCED_SCENARIO.load(std::sync::atomic::Ordering::SeqCst) {
            1 => return Err(windows::core::Error::from_win32()),
            2 => return Ok(()),
            _ => {}
        }
    }
    unsafe { EmptyClipboard() }
}

#[cfg(windows)]
fn set_clipboard_data_checked(
    handle: windows::Win32::Foundation::HANDLE,
) -> Result<windows::Win32::Foundation::HANDLE, windows::core::Error> {
    use windows::Win32::System::DataExchange::SetClipboardData;
    #[cfg(all(test, windows))]
    {
        if FORCED_SCENARIO.load(std::sync::atomic::Ordering::SeqCst) == 2 {
            return Err(windows::core::Error::from_win32());
        }
    }
    const CF_UNICODETEXT: u32 = 13;
    unsafe { SetClipboardData(CF_UNICODETEXT, handle) }
}

#[cfg(windows)]
fn clipboard_open_forced_to_fail() -> bool {
    #[cfg(all(test, windows))]
    {
        if FORCE_OPEN_FAILURES.load(std::sync::atomic::Ordering::SeqCst) > 0 {
            return FORCE_OPEN_FAILURES.fetch_sub(1, std::sync::atomic::Ordering::SeqCst) > 0;
        }
    }
    false
}

/// F-20: pause after each failed `OpenClipboard`, in milliseconds. The
/// clipboard is a machine-wide lock; clipboard managers, remote-desktop
/// clients and Office routinely hold it for tens to hundreds of ms. The old
/// budget (10 x 10 ms = 100 ms) failed the delivery under that ordinary
/// contention. Backing off spreads ~600 ms over 10 attempts while keeping
/// the first retries quick.
pub(crate) const CLIPBOARD_OPEN_RETRY_DELAYS_MS: [u64; 10] =
    [5, 10, 20, 30, 50, 70, 100, 130, 170, 200];

/// Calls `try_open` until it succeeds or every attempt in
/// `CLIPBOARD_OPEN_RETRY_DELAYS_MS` is spent. No sleep after the last failure.
#[cfg(windows)]
fn open_clipboard_with_retry(mut try_open: impl FnMut() -> bool) -> bool {
    for (attempt, delay) in CLIPBOARD_OPEN_RETRY_DELAYS_MS.iter().enumerate() {
        if try_open() {
            return true;
        }
        if attempt + 1 < CLIPBOARD_OPEN_RETRY_DELAYS_MS.len() {
            std::thread::sleep(std::time::Duration::from_millis(*delay));
        }
    }
    false
}

/// Writes `text` and returns the clipboard sequence number of that write,
/// read right after the close (`None` when the real clipboard is blocked in
/// tests). R-54: the snapshot restore compares against it.
#[cfg(windows)]
fn write_clipboard_text(text: &str) -> Result<Option<u32>, String> {
    use std::ffi::c_void;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardSequenceNumber, OpenClipboard,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

    // Ordinary cargo test runs must never touch the user's real clipboard.
    // The opt-in TAMTAMA_WIN32_SMOKE=1 lets the smoke test in mod tests execute
    // the full marshal path (sanitize -> UTF-16+null -> GlobalAlloc ->
    // OpenClipboard -> SetClipboardData -> GetClipboardData) as written.
    if real_clipboard_blocked() {
        return Ok(None);
    }

    // Converge on the same sanitiser the typed keystroke path uses. A paste via
    // Ctrl+V is as dangerous as typed input -- the target reads the pasted
    // bytes as its own control stream (escapes, backspace-masked payloads). The
    // \n / \t carve-out is unchanged and documented on the helper.
    let text = sanitize_for_output(text);

    let utf16: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes_len = utf16.len() * std::mem::size_of::<u16>();

    unsafe {
        // Fill the buffer before touching the clipboard. Emptying it first meant
        // a failed allocation left the user with nothing at all: their previous
        // clipboard was gone and no replacement had been written.
        let hglobal = GlobalAlloc(GMEM_MOVEABLE, bytes_len)
            .map_err(|e| format!("Failed to allocate global memory: {e}"))?;

        let ptr = GlobalLock(hglobal);
        if ptr.is_null() {
            let _ = GlobalFree(hglobal.0);
            return Err("Failed to lock global memory".to_string());
        }
        std::ptr::copy_nonoverlapping(utf16.as_ptr() as *const c_void, ptr, bytes_len);
        let _ = GlobalUnlock(hglobal);

        // The clipboard is a machine-wide lock; another app may be holding it.
        let opened = open_clipboard_with_retry(|| {
            if clipboard_scenario_forced_open() {
                return true;
            }
            if clipboard_open_forced_to_fail() {
                return false;
            }
            OpenClipboard(windows::Win32::Foundation::HWND::default()).is_ok()
        });
        if !opened {
            let _ = GlobalFree(hglobal.0);
            return Err("Failed to open Windows clipboard".to_string());
        }

        struct ClipboardGuard;
        impl Drop for ClipboardGuard {
            fn drop(&mut self) {
                unsafe {
                    let _ = CloseClipboard();
                }
            }
        }
        let _guard = ClipboardGuard;

        if let Err(e) = empty_clipboard_checked() {
            let _ = GlobalFree(hglobal.0);
            return Err(format!("Failed to empty clipboard: {e}"));
        }

        // Ownership of the handle passes to the system only when this succeeds.
        if let Err(e) = set_clipboard_data_checked(HANDLE(hglobal.0)) {
            let _ = GlobalFree(hglobal.0);
            return Err(format!("Failed to set clipboard data: {e}"));
        }

        // H2: the dictation is private. The text is already on the clipboard,
        // so a failure here only costs the privacy markers: logged, never a
        // failed paste.
        if let Err(e) = mark_clipboard_content_private() {
            crate::log::warn(&format!("clipboard history exclusion not applied: {e}"));
        }

        // Closing makes Windows add the formats it synthesizes (CF_TEXT,
        // CF_OEMTEXT, CF_LOCALE), and each one moves the sequence number.
        // Read it right after the close: that is the number our write leaves.
        drop(_guard);
        Ok(Some(GetClipboardSequenceNumber()))
    }
}

/// H2: registered formats Windows reads to keep an item out of clipboard
/// history (Win+V) and cloud sync (Microsoft Learn, "Clipboard Formats").
/// `ExcludeClipboardContentFromMonitorProcessing` excludes from both when
/// present with any data; the other two carry a DWORD, 0 = do not include /
/// do not upload. The value is a real allocation: with `OpenClipboard(NULL)`
/// there is no owner window to render a delayed (null) handle on request.
#[cfg(windows)]
const PRIVACY_FORMATS: [(windows::core::PCWSTR, u32); 3] = [
    (
        windows::core::w!("ExcludeClipboardContentFromMonitorProcessing"),
        1,
    ),
    (windows::core::w!("CanIncludeInClipboardHistory"), 0),
    (windows::core::w!("CanUploadToCloudClipboard"), 0),
];

/// Must run while this process holds the clipboard open, after
/// `SetClipboardData` for the text. Tries all three formats; the first failure
/// is reported once everything has been attempted.
#[cfg(windows)]
fn mark_clipboard_content_private() -> Result<(), String> {
    use std::ffi::c_void;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::DataExchange::{RegisterClipboardFormatW, SetClipboardData};
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

    // Simulated-open test scenarios never touch the real clipboard.
    #[cfg(all(test, windows))]
    {
        if FORCED_SCENARIO.load(std::sync::atomic::Ordering::SeqCst) != 0 {
            return Ok(());
        }
    }

    let mut first_error: Option<String> = None;
    for (name, value) in PRIVACY_FORMATS {
        let attempt = || -> Result<(), String> {
            unsafe {
                let format = RegisterClipboardFormatW(name);
                if format == 0 {
                    return Err("could not register the format".to_string());
                }
                let handle = GlobalAlloc(GMEM_MOVEABLE, std::mem::size_of::<u32>())
                    .map_err(|e| format!("allocation failed: {e}"))?;
                let ptr = GlobalLock(handle);
                if ptr.is_null() {
                    let _ = GlobalFree(handle.0);
                    return Err("could not lock the allocation".to_string());
                }
                std::ptr::copy_nonoverlapping(
                    value.to_ne_bytes().as_ptr() as *const c_void,
                    ptr,
                    std::mem::size_of::<u32>(),
                );
                let _ = GlobalUnlock(handle);
                if let Err(e) = SetClipboardData(format, HANDLE(handle.0)) {
                    let _ = GlobalFree(handle.0);
                    return Err(format!("SetClipboardData failed: {e}"));
                }
                Ok(())
            }
        };
        if let Err(e) = attempt() {
            first_error.get_or_insert(e);
        }
    }
    first_error.map_or(Ok(()), Err)
}

#[cfg(not(windows))]
fn write_clipboard_text(_text: &str) -> Result<Option<u32>, String> {
    Ok(None)
}

/// Upper bound on one clipboard read, in UTF-16 code units (~2 MB of text).
///
/// The auto-paste snapshot reads the clipboard before every paste. The
/// GlobalSize bound keeps the scan inside the allocation, but the allocation
/// itself is the clipboard owner's choice: a hostile local app can park an
/// enormous CF_UNICODETEXT block and have this read materialize all of it as
/// a String. Legit dictated output is capped at MAX_PROCESS_TEXT_CHARS
// (~500k chars ≈ 1 MB of UTF-16), so anything past this bound is
/// pathological, not a clipboard to restore. `None` (never a truncated
/// string) is deliberate: the snapshot path already treats None as "cannot
/// restore" and surfaces the clipboard-used notice, whereas truncation would
/// silently restore corrupted prior-clipboard content.
const MAX_CLIPBOARD_READ_UNITS: usize = 1_000_000;

/// True while `cargo test` must not touch the user's real clipboard. The
/// opt-in TAMTAMA_WIN32_SMOKE=1 (or FORCE_CLIPBOARD_PATH) runs the real marshal
/// path.
#[cfg(windows)]
fn real_clipboard_blocked() -> bool {
    cfg!(test)
        && !FORCE_CLIPBOARD_PATH.load(std::sync::atomic::Ordering::SeqCst)
        && std::env::var("TAMTAMA_WIN32_SMOKE").ok().as_deref() != Some("1")
}

#[cfg(windows)]
pub fn get_clipboard_text() -> Result<Option<String>, String> {
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

    if real_clipboard_blocked() {
        return Ok(None);
    }

    let opened = open_clipboard_with_retry(|| {
        if clipboard_open_forced_to_fail() {
            return false;
        }
        unsafe { OpenClipboard(windows::Win32::Foundation::HWND::default()) }.is_ok()
    });
    if !opened {
        return Err("Failed to open Windows clipboard".to_string());
    }

    struct ClipboardGuard;
    impl Drop for ClipboardGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseClipboard();
            }
        }
    }
    let _guard = ClipboardGuard;

    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        let handle = match GetClipboardData(CF_UNICODETEXT) {
            Ok(h) => h,
            Err(_) => return Ok(None),
        };
        if handle.0.is_null() {
            return Ok(None);
        }
        let hglobal = HGLOBAL(handle.0);
        let ptr = GlobalLock(hglobal);
        if ptr.is_null() {
            return Ok(None);
        }
        // Bound the scan by the block's own size: the clipboard owner sizes
        // the allocation, and nothing in the CF_UNICODETEXT contract guarantees
        // a NUL terminator inside it. The old unbounded loop walked off the
        // allocation on a malformed block (hostile or merely buggy writer).
        let cap_units = GlobalSize(hglobal) / std::mem::size_of::<u16>();
        if cap_units > MAX_CLIPBOARD_READ_UNITS {
            // Pathological block: refuse the read entirely (None = "nothing
            // restorable"), never a truncated string. The clipboard guard
            // still closes the clipboard on this early return.
            let _ = GlobalUnlock(hglobal);
            return Ok(None);
        }
        let units = std::slice::from_raw_parts(ptr as *const u16, cap_units);
        let len = len_until_nul_or_end(units);
        let text = String::from_utf16_lossy(&units[..len]);
        let _ = GlobalUnlock(hglobal);
        Ok(Some(text))
    }
}

/// UTF-16 code units to read from a clipboard block: everything up to the
/// first NUL, never past the end of the slice that was actually allocated.
fn len_until_nul_or_end(units: &[u16]) -> usize {
    units.iter().position(|&u| u == 0).unwrap_or(units.len())
}

#[cfg(not(windows))]
pub fn get_clipboard_text() -> Result<Option<String>, String> {
    Ok(None)
}

#[tauri::command]
pub async fn read_clipboard() -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(get_clipboard_text)
        .await
        .map_err(|e| e.to_string())?
}

/// `snapshot`: the paste route's clipboard snapshot; this write's sequence
/// number is recorded with it, so the restore knows the write is still ours.
#[tauri::command]
pub async fn write_clipboard(text: String, snapshot: Option<u64>) -> Result<(), String> {
    // Reject before spawn_blocking so an oversized payload never allocates a
    // full global-memory buffer or blocks the clipboard retry loop.
    validate_output_text_length(&text)?;
    // Win32 clipboard calls block, and the retry loop sleeps for up to ~600ms.
    // Running that on an async-runtime worker stalls every other IPC command
    // scheduled onto the same thread.
    tauri::async_runtime::spawn_blocking(move || {
        let seq = write_clipboard_text(&text)?;
        if let (Some(id), Some(seq)) = (snapshot, seq) {
            snapshot::record_written_seq(id, seq);
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests;
