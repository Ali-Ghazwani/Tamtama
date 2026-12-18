//! 2.4 / R-54: the whole clipboard, kept across a paste and put back.
//!
//! The paste route used to keep only the clipboard's text, so an image or
//! copied files were lost after every dictation. Now Rust keeps every format
//! it can copy byte for byte (HGLOBAL data with no handles inside) and puts
//! them back after the paste. The restore runs only when the clipboard still
//! holds our write: the clipboard sequence number is read right after our
//! write closes the clipboard, and compared again while the restore holds it
//! open, so a copy the user made in between is never overwritten.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

/// Above this the snapshot keeps the text only and says so.
pub const MAX_SNAPSHOT_BYTES: usize = 32 * 1024 * 1024;
/// A slow clipboard owner (delayed rendering) may not stall the paste.
pub const SNAPSHOT_TIME_BUDGET: Duration = Duration::from_millis(500);
/// Overlapping takes each hold one; older ones are dropped first.
const MAX_SNAPSHOTS: usize = 3;

const CF_TEXT: u32 = 1;
const CF_OEMTEXT: u32 = 7;
const CF_DIB: u32 = 8;
const CF_UNICODETEXT: u32 = 13;
const CF_HDROP: u32 = 15;
const CF_LOCALE: u32 = 16;
const CF_DIBV5: u32 = 17;
const FIRST_REGISTERED_FORMAT: u32 = 0xC000;

/// Registered formats kept by name: plain HGLOBAL data, no handles inside.
const KEPT_REGISTERED: &[&str] = &[
    "HTML Format",
    "Rich Text Format",
    "PNG",
    "image/png",
    "Preferred DropEffect",
    "Shell IDList Array",
    "FileNameW",
];

/// The Win+V markers. Never copied: the restore writes its own.
const PRIVACY_NAMES: &[&str] = &[
    "ExcludeClipboardContentFromMonitorProcessing",
    "CanIncludeInClipboardHistory",
    "CanUploadToCloudClipboard",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatKind {
    /// Copied and put back.
    Keep,
    /// Windows makes it again from a kept format, or the restore writes it.
    Skip,
    /// GDI handles, owner-display, private and unknown formats.
    Unsupported,
}

pub fn classify_format(id: u32, registered_name: Option<&str>) -> FormatKind {
    match id {
        CF_UNICODETEXT | CF_DIB | CF_DIBV5 | CF_HDROP => FormatKind::Keep,
        CF_TEXT | CF_OEMTEXT | CF_LOCALE => FormatKind::Skip,
        id if id >= FIRST_REGISTERED_FORMAT => match registered_name {
            Some(name) if KEPT_REGISTERED.contains(&name) => FormatKind::Keep,
            Some(name) if PRIVACY_NAMES.contains(&name) => FormatKind::Skip,
            _ => FormatKind::Unsupported,
        },
        _ => FormatKind::Unsupported,
    }
}

/// The text goes first, so a size or time limit drops the rest, not it.
pub fn capture_order(mut ids: Vec<u32>) -> Vec<u32> {
    ids.sort_by_key(|&id| id != CF_UNICODETEXT);
    ids
}

/// Complete unless a keepable format was dropped, or nothing could be kept
/// from a clipboard that held only formats we cannot copy. Office copies
/// also carry private formats; their text, HTML and RTF still come back, so
/// that is not worth a notice.
pub fn snapshot_complete(kept: usize, dropped: usize, unsupported: usize) -> bool {
    dropped == 0 && (kept > 0 || unsupported == 0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoreDecision {
    Restore,
    /// The user (or a newer take) copied something after our write.
    MovedOn,
    /// This take never wrote; the clipboard is the user's own.
    NotWritten,
}

pub fn restore_decision(written_seq: Option<u32>, current_seq: u32) -> RestoreDecision {
    match written_seq {
        None => RestoreDecision::NotWritten,
        Some(seq) if seq == current_seq => RestoreDecision::Restore,
        Some(_) => RestoreDecision::MovedOn,
    }
}

/// Each kept format: its id and its bytes.
type Formats = Vec<(u32, Vec<u8>)>;

struct Entry {
    id: u64,
    formats: Formats,
    complete: bool,
    written_seq: Option<u32>,
}

static STORE: Mutex<VecDeque<Entry>> = Mutex::new(VecDeque::new());
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn store_insert(formats: Formats, complete: bool) -> u64 {
    let id = NEXT_ID.fetch_add(1, Ordering::SeqCst);
    let mut store = STORE.lock().unwrap_or_else(|e| e.into_inner());
    while store.len() >= MAX_SNAPSHOTS {
        store.pop_front();
    }
    store.push_back(Entry {
        id,
        formats,
        complete,
        written_seq: None,
    });
    id
}

fn store_take(id: u64) -> Option<Entry> {
    let mut store = STORE.lock().unwrap_or_else(|e| e.into_inner());
    let at = store.iter().position(|e| e.id == id)?;
    store.remove(at)
}

/// Called by `write_clipboard` with the sequence number of its own write.
pub fn record_written_seq(id: u64, seq: u32) {
    let mut store = STORE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(entry) = store.iter_mut().find(|e| e.id == id) {
        entry.written_seq = Some(seq);
    }
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotInfo {
    pub id: u64,
    pub complete: bool,
}

#[cfg(windows)]
fn registered_format_name(id: u32) -> Option<String> {
    use windows::Win32::System::DataExchange::GetClipboardFormatNameW;
    let mut buf = [0u16; 128];
    let len = unsafe { GetClipboardFormatNameW(id, &mut buf) };
    (len > 0).then(|| String::from_utf16_lossy(&buf[..len as usize]))
}

/// Copies one HGLOBAL format, or `None` when it is unreadable or larger than
/// `room`. Must run while the clipboard is open.
#[cfg(windows)]
fn read_hglobal_format(id: u32, room: usize) -> Option<Vec<u8>> {
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::System::DataExchange::GetClipboardData;
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    unsafe {
        let handle = GetClipboardData(id).ok()?;
        if handle.0.is_null() {
            return None;
        }
        let hglobal = HGLOBAL(handle.0);
        let size = GlobalSize(hglobal);
        if size == 0 || size > room {
            return None;
        }
        let ptr = GlobalLock(hglobal);
        if ptr.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(ptr as *const u8, size).to_vec();
        let _ = GlobalUnlock(hglobal);
        Some(bytes)
    }
}

#[cfg(windows)]
fn capture_clipboard() -> Result<(Formats, bool), String> {
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EnumClipboardFormats, OpenClipboard,
    };

    if super::real_clipboard_blocked() {
        return Ok((Vec::new(), true));
    }
    let opened = super::open_clipboard_with_retry(|| unsafe {
        OpenClipboard(windows::Win32::Foundation::HWND::default()).is_ok()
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

    let started = std::time::Instant::now();
    let mut ids = Vec::new();
    let mut next = 0;
    loop {
        next = unsafe { EnumClipboardFormats(next) };
        if next == 0 {
            break;
        }
        ids.push(next);
    }
    let (mut kept, mut dropped, mut unsupported, mut total) = (0, 0, 0, 0usize);
    let mut formats = Vec::new();
    for id in capture_order(ids) {
        let name = (id >= FIRST_REGISTERED_FORMAT)
            .then(|| registered_format_name(id))
            .flatten();
        match classify_format(id, name.as_deref()) {
            FormatKind::Skip => continue,
            FormatKind::Unsupported => {
                unsupported += 1;
                continue;
            }
            FormatKind::Keep => {}
        }
        if started.elapsed() > SNAPSHOT_TIME_BUDGET {
            dropped += 1;
            continue;
        }
        match read_hglobal_format(id, MAX_SNAPSHOT_BYTES - total) {
            Some(bytes) => {
                total += bytes.len();
                kept += 1;
                formats.push((id, bytes));
            }
            None => dropped += 1,
        }
    }
    if dropped > 0 {
        crate::log::info(&format!(
            "clipboard snapshot: {kept} kept, {dropped} dropped (size or time limit)"
        ));
    }
    Ok((formats, snapshot_complete(kept, dropped, unsupported)))
}

#[cfg(not(windows))]
fn capture_clipboard() -> Result<(Formats, bool), String> {
    Ok((Vec::new(), true))
}

/// Puts `formats` back when the clipboard still holds our write. The check
/// and the write happen under one open, so nothing can slip in between.
#[cfg(windows)]
fn write_back(
    formats: &[(u32, Vec<u8>)],
    written_seq: Option<u32>,
) -> Result<RestoreDecision, String> {
    use std::ffi::c_void;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, GetClipboardSequenceNumber, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

    if super::real_clipboard_blocked() {
        return Ok(restore_decision(written_seq, written_seq.unwrap_or(0)));
    }
    let opened = super::open_clipboard_with_retry(|| unsafe {
        OpenClipboard(windows::Win32::Foundation::HWND::default()).is_ok()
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

    let decision = restore_decision(written_seq, unsafe { GetClipboardSequenceNumber() });
    if decision != RestoreDecision::Restore {
        return Ok(decision);
    }
    unsafe {
        EmptyClipboard().map_err(|e| format!("Failed to empty clipboard: {e}"))?;
        for (id, bytes) in formats {
            let Ok(handle) = GlobalAlloc(GMEM_MOVEABLE, bytes.len()) else {
                continue;
            };
            let ptr = GlobalLock(handle);
            if ptr.is_null() {
                let _ = super::GlobalFree(handle.0);
                continue;
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr() as *const c_void, ptr, bytes.len());
            let _ = GlobalUnlock(handle);
            if SetClipboardData(*id, HANDLE(handle.0)).is_err() {
                let _ = super::GlobalFree(handle.0);
            }
        }
    }
    // #45: the user's own content is already in Win+V history; putting it
    // back must not add it a second time.
    if let Err(e) = super::mark_clipboard_content_private() {
        crate::log::warn(&format!("clipboard history exclusion not applied: {e}"));
    }
    Ok(RestoreDecision::Restore)
}

#[cfg(not(windows))]
fn write_back(
    _formats: &[(u32, Vec<u8>)],
    written_seq: Option<u32>,
) -> Result<RestoreDecision, String> {
    Ok(restore_decision(written_seq, written_seq.unwrap_or(0)))
}

pub(super) fn take_snapshot() -> Result<SnapshotInfo, String> {
    let (formats, complete) = capture_clipboard()?;
    Ok(SnapshotInfo {
        id: store_insert(formats, complete),
        complete,
    })
}

/// What the renderer hears back: "restored", "partial" (restored, but part
/// of the old clipboard could not be kept), "moved_on", "not_written" or
/// "gone" (the snapshot was dropped for a newer one).
pub fn restore_outcome(decision: Option<RestoreDecision>, complete: bool) -> &'static str {
    match decision {
        None => "gone",
        Some(RestoreDecision::Restore) if complete => "restored",
        Some(RestoreDecision::Restore) => "partial",
        Some(RestoreDecision::MovedOn) => "moved_on",
        Some(RestoreDecision::NotWritten) => "not_written",
    }
}

pub(super) fn restore_snapshot(id: u64) -> Result<&'static str, String> {
    let Some(entry) = store_take(id) else {
        return Ok(restore_outcome(None, true));
    };
    let decision = write_back(&entry.formats, entry.written_seq)?;
    Ok(restore_outcome(Some(decision), entry.complete))
}

/// Keeps the current clipboard for a later [`clipboard_restore`].
#[tauri::command]
pub async fn clipboard_snapshot() -> Result<SnapshotInfo, String> {
    tauri::async_runtime::spawn_blocking(take_snapshot)
        .await
        .map_err(|e| e.to_string())?
}

/// Puts a snapshot back if the clipboard still holds this take's write.
#[tauri::command]
pub async fn clipboard_restore(id: u64) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || restore_snapshot(id).map(str::to_string))
        .await
        .map_err(|e| e.to_string())?
}

/// Drops a snapshot that will not be restored (auto-copy keeps the take).
#[tauri::command]
pub fn clipboard_discard(id: u64) {
    let _ = store_take(id);
}

#[cfg(test)]
mod tests;
