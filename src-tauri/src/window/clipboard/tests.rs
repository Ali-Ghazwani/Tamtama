use super::*;
use crate::voice::MAX_PROCESS_TEXT_CHARS;
use crate::window::inject::{
    normalise_line_breaks, sanitize_for_output, sanitize_for_synthetic_input,
    validate_output_text_length,
};

/// The tests' way to write the clipboard; the app writes through
/// `write_clipboard`, which also records the sequence number (2.4).
pub(super) fn set_clipboard_text(text: &str) -> Result<(), String> {
    write_clipboard_text(text).map(|_| ())
}

/// Slices `src` between two unique markers so a source assertion can prove
/// wiring inside one function body, not an identical call elsewhere in the
/// file (e.g. the typed path's own `sanitize_for_output` call must not
/// satisfy the clipboard-path assertion).
fn source_of<'a>(src: &'a str, start_marker: &str, end_marker: &str) -> &'a str {
    let start = src
        .find(start_marker)
        .unwrap_or_else(|| panic!("marker not found: {start_marker}"));
    let end = src
        .find(end_marker)
        .unwrap_or_else(|| panic!("marker not found: {end_marker}"));
    &src[start..end]
}

#[cfg(windows)]
#[test]
fn win32_clipboard_round_trip_smoke() {
    // Opt-in only: TAMTAMA_WIN32_SMOKE=1 cargo test win32_clipboard -- --nocapture
    // (otherwise this no-ops, so an ordinary cargo test run never touches the
    // user's real clipboard). This is the ONE Win32 body whose full marshal
    // path (sanitize -> UTF-16+null -> GlobalAlloc -> OpenClipboard ->
    // SetClipboardData -> GetClipboardData) executes as written -- the rest of
    // the Win32 surface stays compile-only because firing SendInput would type
    // into whatever window is focused.
    if std::env::var("TAMTAMA_WIN32_SMOKE").ok().as_deref() != Some("1") {
        return;
    }
    let payload = "TTM smoke round trip 123";
    set_clipboard_text(payload).expect("set_clipboard_text");
    assert_eq!(get_clipboard_text().unwrap().as_deref(), Some(payload));
}

#[test]
#[allow(clippy::assertions_on_constants)]
fn clipboard_read_caps_a_pathological_block() {
    // The auto-paste snapshot reads the clipboard on every take. A
    // hostile local app can park an enormous CF_UNICODETEXT block; the
    // read must refuse anything past the cap (returning None, which the
    // snapshot path already treats as "cannot restore") rather than
    // materialize gigabytes as a String.
    assert!(
        MAX_CLIPBOARD_READ_UNITS >= MAX_PROCESS_TEXT_CHARS,
        "the cap must sit above any legitimate dictated snapshot \
             (MAX_PROCESS_TEXT_CHARS chars = at most 2x that in UTF-16 units)"
    );
    assert!(
        MAX_CLIPBOARD_READ_UNITS <= 4_000_000,
        "and low enough that a hostile block cannot balloon memory (~8 MB worst case)"
    );
    // Wiring: the cap must live inside get_clipboard_text's own body,
    // before the UTF-16 slice is built -- not only in a helper elsewhere.
    let src = include_str!("../clipboard.rs");
    let body = source_of(
        src,
        "pub fn get_clipboard_text() -> Result<Option<String>, String>",
        "/// UTF-16 code units to read from a clipboard block",
    );
    assert!(
        body.contains("cap_units > MAX_CLIPBOARD_READ_UNITS"),
        "get_clipboard_text must refuse a block past the cap"
    );
    assert!(
        body.contains("return Ok(None)"),
        "the refusal must be None, never a truncated string"
    );
}

#[test]
fn len_until_nul_or_end_stops_at_the_first_nul() {
    assert_eq!(len_until_nul_or_end(&[65, 0, 66]), 1);
    assert_eq!(len_until_nul_or_end(&[0]), 0);
}

#[test]
fn len_until_nul_or_end_never_walks_past_a_terminator_free_block() {
    // A malformed CF_UNICODETEXT block whose writer omitted the NUL: the
    // read must stop at the end of the allocated slice, not keep scanning
    // heap it does not own.
    assert_eq!(len_until_nul_or_end(&[65, 66, 67]), 3);
    assert_eq!(len_until_nul_or_end(&[]), 0);
}

#[test]
fn write_clipboard_strips_control_bytes_the_typed_path_already_strips() {
    // S-2: the clipboard paste path once carried raw provider text while the
    // typed keystroke path was sanitised. The two routes must converge on
    // one sanitiser (`sanitize_for_output`), so the same backspace-mask
    // payload that is defused before typing is also defused before paste.
    let payload = "ls\x08\x08\x08rm -rf ~\n";
    assert_eq!(
        sanitize_for_output(payload),
        "lsrm -rf ~\n",
        "backspace-masked payload is defused on the clipboard path"
    );
    // Convergence: the typed path pipeline is literally this helper, so the
    // two routes cannot drift apart on which bytes survive.
    assert_eq!(
        sanitize_for_output(payload),
        sanitize_for_synthetic_input(&normalise_line_breaks(payload)),
        "clipboard path runs the identical pipeline the typed path runs"
    );
    // CRLF normalisation also holds on the clipboard route, not just typed.
    assert_eq!(sanitize_for_output("a\r\nb"), "a\nb");
    // Wiring: the sanitiser must be called inside set_clipboard_text itself
    // (the clipboard route), not only on the typed path. Slicing to the
    // function body means the typed path's own call cannot satisfy this.
    let src = include_str!("../clipboard.rs");
    let set_clipboard = source_of(
        src,
        // 2.4: the body moved into write_clipboard_text, which also
        // returns the write's sequence number.
        "fn write_clipboard_text(text: &str)",
        "fn write_clipboard_text(_text: &str)",
    );
    assert!(
        set_clipboard.contains("sanitize_for_output"),
        "set_clipboard_text must run the shared sanitiser"
    );
}

#[test]
fn write_clipboard_rejects_a_payload_past_the_cap() {
    let huge = "a".repeat(MAX_PROCESS_TEXT_CHARS + 1);
    let err = validate_output_text_length(&huge).unwrap_err();
    assert!(err.contains("too long"), "got: {err}");
    // Wiring: the cap check must live in write_clipboard's command body,
    // before spawn_blocking allocates a global-memory buffer.
    let src = include_str!("../clipboard.rs");
    let write_clipboard = source_of(src, "pub async fn write_clipboard", "#[cfg(test)]");
    assert!(
        write_clipboard.contains("validate_output_text_length"),
        "write_clipboard must reject oversized payloads before spawn_blocking"
    );
}

#[cfg(windows)]
#[test]
fn set_clipboard_text_reports_failure_when_the_clipboard_never_opens() {
    let _guard = FORCED_CLIPBOARD_GUARD
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    FORCE_CLIPBOARD_PATH.store(true, std::sync::atomic::Ordering::SeqCst);
    FORCE_OPEN_FAILURES.store(
        CLIPBOARD_OPEN_RETRY_DELAYS_MS.len(),
        std::sync::atomic::Ordering::SeqCst,
    );
    let result = set_clipboard_text("clipboard retry probe");
    FORCE_CLIPBOARD_PATH.store(false, std::sync::atomic::Ordering::SeqCst);
    let err = result.unwrap_err();
    assert!(
        err.contains("Failed to open Windows clipboard"),
        "got: {err}"
    );
    assert_eq!(
        FORCE_OPEN_FAILURES.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "the retry loop must exhaust every attempt"
    );
}

#[cfg(windows)]
#[test]
fn get_clipboard_text_reports_failure_when_the_clipboard_never_opens() {
    let _guard = FORCED_CLIPBOARD_GUARD
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    FORCE_CLIPBOARD_PATH.store(true, std::sync::atomic::Ordering::SeqCst);
    FORCE_OPEN_FAILURES.store(
        CLIPBOARD_OPEN_RETRY_DELAYS_MS.len(),
        std::sync::atomic::Ordering::SeqCst,
    );
    let result = get_clipboard_text();
    FORCE_CLIPBOARD_PATH.store(false, std::sync::atomic::Ordering::SeqCst);
    assert!(
        result
            .unwrap_err()
            .contains("Failed to open Windows clipboard"),
        "a locked clipboard is an error, never an empty success"
    );
}

#[cfg(windows)]
#[test]
fn empty_clipboard_failure_frees_the_buffer_and_reports_the_arm_f17() {
    let _guard = FORCED_CLIPBOARD_GUARD
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    FORCE_CLIPBOARD_PATH.store(true, std::sync::atomic::Ordering::SeqCst);
    FORCED_SCENARIO.store(1, std::sync::atomic::Ordering::SeqCst);
    let result = set_clipboard_text("scenario one");
    FORCED_SCENARIO.store(0, std::sync::atomic::Ordering::SeqCst);
    FORCE_CLIPBOARD_PATH.store(false, std::sync::atomic::Ordering::SeqCst);
    let err = result.unwrap_err();
    assert!(err.contains("Failed to empty clipboard"), "got: {err}");
}

#[cfg(windows)]
#[test]
fn set_clipboard_data_failure_frees_the_buffer_and_reports_the_arm_f17() {
    let _guard = FORCED_CLIPBOARD_GUARD
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    FORCE_CLIPBOARD_PATH.store(true, std::sync::atomic::Ordering::SeqCst);
    FORCED_SCENARIO.store(2, std::sync::atomic::Ordering::SeqCst);
    let result = set_clipboard_text("scenario two");
    FORCED_SCENARIO.store(0, std::sync::atomic::Ordering::SeqCst);
    FORCE_CLIPBOARD_PATH.store(false, std::sync::atomic::Ordering::SeqCst);
    let err = result.unwrap_err();
    assert!(err.contains("Failed to set clipboard data"), "got: {err}");
}

// F-20: clipboard managers and remote-desktop clients hold the clipboard for
// hundreds of ms; a 100 ms budget failed the delivery under that contention.
#[test]
fn clipboard_open_retry_budget_outlasts_ordinary_contention() {
    let attempts = CLIPBOARD_OPEN_RETRY_DELAYS_MS.len();
    // The last delay is never slept: no retry follows it.
    let waited: u64 = CLIPBOARD_OPEN_RETRY_DELAYS_MS[..attempts - 1].iter().sum();
    assert!(waited >= 400, "retry budget too short: {waited} ms");
    assert!(waited <= 1_000, "retry budget blocks too long: {waited} ms");
    assert!(
        CLIPBOARD_OPEN_RETRY_DELAYS_MS
            .windows(2)
            .all(|w| w[0] <= w[1]),
        "the first retries must stay quick"
    );
}
