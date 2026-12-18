//! Cleaning text before it is sent: line breaks, invisible characters and length caps.

use crate::voice::MAX_PROCESS_TEXT_CHARS;

/// Collapses CRLF and lone CR to LF.
///
/// Every code unit becomes a keystroke, so a CRLF pair typed two Return presses
/// into the target -- one blank line per line break in a Structured-mode result.
pub fn normalise_line_breaks(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Drops C0/C1 control bytes that have no legitimate role in dictated text
/// before it is typed via SendInput/KEYEVENTF_UNICODE. `text` here can be a
/// transcript or processed result from a user-configurable, possibly
/// malicious or compromised, remote endpoint -- SendInput has no concept of
/// "this is just data", so whatever byte comes through becomes a real
/// keystroke in whatever window currently has focus. ESC can drive a
/// terminal's escape-sequence parser; backspace can visually erase text
/// already typed to hide an injected payload; the rest of C0 (bell, form
/// feed, ...) have no reason to appear in speech. `\n` and `\t` are kept:
/// multi-line dictation into a normal text field is the feature this exists
/// for, not part of the attack surface this closes.
///
/// F-07: invisible characters go too, by one policy `sanitizeForClipboard` in
/// voice.js mirrors (both are checked against
/// test/fixtures/sanitize_vectors.json). Joiners, presentation selectors and
/// direction marks stay only where real text needs them.
pub fn sanitize_for_synthetic_input(text: &str) -> String {
    let kept: Vec<char> = text
        .chars()
        .filter(|&c| c == '\n' || c == '\t' || !(c.is_control() || is_invisible_char(c)))
        .collect();
    let mut out = String::with_capacity(text.len());
    let mut prev: Option<char> = None;
    for (i, &c) in kept.iter().enumerate() {
        let keep = match c {
            // ZWJ/ZWNJ: Persian words, Indic conjuncts and emoji sequences
            // join two real characters; anywhere else they hide a split.
            '\u{200C}' | '\u{200D}' => {
                prev.is_some_and(joinable) && kept.get(i + 1).copied().is_some_and(joinable)
            }
            // VS15/VS16: once, after an emoji-capable base or a keycap digit.
            '\u{FE0E}' | '\u{FE0F}' => prev.is_some_and(takes_presentation_selector),
            // LRM/RLM/ALM: one mark does the job; a run is padding.
            '\u{200E}' | '\u{200F}' | '\u{061C}' => !prev.is_some_and(is_direction_mark),
            _ => true,
        };
        if keep {
            out.push(c);
            prev = Some(c);
        }
    }
    out
}

/// M6 + F-07: code points that render as nothing yet change how text is
/// shown, split or matched: bidi embeddings, overrides and isolates, U+2028/
/// 2029 (breaks that bypass the line-break normaliser), zero-width spaces and
/// invisible operators, fillers, the soft hyphen, the BOM, interlinear
/// annotation marks, shorthand and musical format controls, variation
/// selectors other than VS15/VS16, and tag characters (an invisible payload).
pub(super) const INVISIBLE_RANGES: &[(u32, u32)] = &[
    (0x00AD, 0x00AD),
    (0x034F, 0x034F),
    (0x115F, 0x1160),
    (0x17B4, 0x17B5),
    (0x180B, 0x180F),
    (0x200B, 0x200B),
    (0x2028, 0x202E),
    (0x2060, 0x206F),
    (0x3164, 0x3164),
    (0xFE00, 0xFE0D),
    (0xFEFF, 0xFEFF),
    (0xFFA0, 0xFFA0),
    (0xFFF0, 0xFFFC),
    (0x1BCA0, 0x1BCA3),
    (0x1D173, 0x1D17A),
    (0xE0000, 0xE0FFF),
];

pub(super) fn is_invisible_char(c: char) -> bool {
    let c = c as u32;
    INVISIBLE_RANGES
        .iter()
        .any(|&(lo, hi)| (lo..=hi).contains(&c))
}

pub(super) fn is_direction_mark(c: char) -> bool {
    matches!(c, '\u{200E}' | '\u{200F}' | '\u{061C}')
}

pub(super) fn is_steering_mark(c: char) -> bool {
    matches!(c, '\u{200C}' | '\u{200D}' | '\u{FE0E}' | '\u{FE0F}') || is_direction_mark(c)
}

/// A neighbour a joiner may stand next to: a real non-ASCII character. A
/// presentation selector counts on the left (an emoji ZWJ sequence such as
/// heart + VS16 + ZWJ + fire).
pub(super) fn joinable(c: char) -> bool {
    !c.is_ascii()
        && !c.is_whitespace()
        && (c == '\u{FE0F}' || c == '\u{FE0E}' || !is_steering_mark(c))
}

pub(super) fn takes_presentation_selector(c: char) -> bool {
    matches!(c, '0'..='9' | '#' | '*')
        || (!c.is_ascii() && !c.is_whitespace() && !is_steering_mark(c))
}

/// The single sanitiser both output routes converge on: normalise line breaks,
/// then drop control bytes. Kept as one pipeline so that a fix applied to the
/// typed path (`send_unicode_text_for_hotkey`) is automatically applied to the
/// clipboard path (`set_clipboard_text`) — the two must not drift apart, or a
/// control byte stripped on one route is pasted raw on the other.
pub fn sanitize_for_output(text: &str) -> String {
    sanitize_for_synthetic_input(&normalise_line_breaks(text))
}

/// F-04: whether Ctrl+V / Shift+Insert may go to the target now. A console
/// may only receive a single-line clipboard; an unreadable clipboard cannot be
/// shown to be single-line, so it is refused for a console too.
pub fn paste_is_safe_for_target(is_console: bool, clipboard: Option<&str>) -> bool {
    !is_console || clipboard.is_some_and(|text| !text.contains(is_paste_line_break))
}

/// Removes the control characters a console would act on. Only applied to
/// the typed route and only for console targets (F16-16).
pub fn strip_line_breaks(text: &str) -> String {
    // \r must go too: this runs BEFORE normalise_line_breaks (inside
    // sanitize_for_output), which would resurrect any surviving \r as \n —
    // the exact Enter keypress this function exists to prevent (F16-16).
    // R-11: each run of breaks becomes one space -- dropping them fused the
    // last word of a line onto the first of the next.
    let mut out = String::with_capacity(text.len());
    let mut in_break = false;
    for c in text.chars() {
        if matches!(c, '\n' | '\r' | '\t') {
            if !in_break {
                out.push(' ');
            }
            in_break = true;
        } else {
            out.push(c);
            in_break = false;
        }
    }
    out
}

/// Caps the length of text destined for synthetic output (typed via SendInput
/// or pasted via Ctrl+V). Shares the same bound as the text-processing side so
/// an unbounded string cannot be turned into ~20 million INPUT structs and
/// hours of keystrokes, or an unbounded clipboard write. Rejects with the same
/// error shape the text path uses.
/// F-10: the typed route sends two INPUT events per UTF-16 unit; past this many
/// characters it is minutes of keystrokes into whatever has focus. The renderer
/// keeps a longer take on the clipboard instead (`MAX_TYPED_TEXT_CHARS` in
/// voice.js).
pub(crate) const MAX_TYPED_TEXT_CHARS: usize = 20_000;

pub(crate) fn validate_typed_text_length(text: &str) -> Result<(), String> {
    let len = text.chars().count();
    if len > MAX_TYPED_TEXT_CHARS {
        return Err(format!(
            "Text is too long to type ({len} characters, limit {MAX_TYPED_TEXT_CHARS})."
        ));
    }
    Ok(())
}

pub(crate) fn validate_output_text_length(text: &str) -> Result<(), String> {
    let len = text.chars().count();
    if len > MAX_PROCESS_TEXT_CHARS {
        return Err(format!(
            "Text is too long ({len} characters, limit {MAX_PROCESS_TEXT_CHARS})."
        ));
    }
    Ok(())
}

/// DSS-06: line breaks to merge for a console paste.
pub(super) fn is_paste_line_break(c: char) -> bool {
    c == '\n' || c == '\r'
}

/// What the paste route puts on the clipboard for a target. A console runs
/// every pasted line, so a multi-line take pasted into legacy conhost, cmd or
/// PowerShell could execute several commands at once -- and the opt-in
/// auto-Enter would then run the last one. For a console, each run of line
/// breaks (with the whitespace around it) becomes ONE space and the result is
/// trimmed, so the take lands as a single line. Auto-Enter is unchanged.
/// Anything else, and a console text with no line break, is returned as is.
///
/// Not `strip_line_breaks`: that one deletes breaks for the typed route and
/// would glue "a\nb" into "ab"; a paste must keep the words apart.
pub fn text_for_paste_target(text: &str, is_console: bool) -> String {
    if !is_console || !text.contains(is_paste_line_break) {
        return text.to_string();
    }
    text.split(is_paste_line_break)
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}
