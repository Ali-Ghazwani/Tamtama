//! The Recent list: item shape, clipping and sanitising.

use serde::{Deserialize, Serialize};

/// One Overview recent. Text only — audio is never stored.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct RecentItem {
    pub id: String,
    pub text: String,
    pub transcript: String,
    pub mode: String,
    pub timestamp: String,
    /// R-32: the take was longer than [`MAX_RECENT_CHARS`] and was cut (the
    /// stored text ends with an ellipsis). The take itself was delivered whole.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
    /// Feature C: what the user said for a command recent (`text` holds the
    /// result).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub instruction: String,
    /// Feature C: the selection the command replaced, cut to
    /// [`MAX_RECENT_CHARS`].
    #[serde(skip_serializing_if = "String::is_empty")]
    pub original: String,
}

pub const MAX_RECENTS: usize = 20;

pub const MAX_RECENT_CHARS: usize = 4000;

pub(super) fn clip_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max).collect()
    }
}

/// R-32: a take's text cut to `max` characters, the last one an ellipsis,
/// and whether it was cut.
pub(super) fn clip_marked(s: &str, max: usize) -> (String, bool) {
    if s.chars().count() <= max {
        return (s.to_string(), false);
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('\u{2026}');
    (out, true)
}

pub(super) fn sanitize_recents(items: Vec<RecentItem>) -> Vec<RecentItem> {
    items
        .into_iter()
        .take(MAX_RECENTS)
        .map(|mut item| {
            let (text, text_cut) = clip_marked(&item.text, MAX_RECENT_CHARS);
            let (transcript, transcript_cut) = clip_marked(&item.transcript, MAX_RECENT_CHARS);
            let (original, original_cut) = clip_marked(&item.original, MAX_RECENT_CHARS);
            item.text = text;
            item.transcript = transcript;
            item.original = original;
            item.instruction = clip_chars(&item.instruction, crate::command::MAX_INSTRUCTION_CHARS);
            item.truncated |= text_cut || transcript_cut || original_cut;
            if item.mode.is_empty() {
                item.mode = "raw".into();
            }
            item
        })
        .collect()
}
