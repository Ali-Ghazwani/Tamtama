//! Custom vocabulary: normalising terms and ranking them by use.

use super::model::Voice;

/// Soniox accepts ~10,000 characters of context; these bounds keep the term
/// list well inside it.
pub(super) const MAX_VOCABULARY_TERMS: usize = 1_000;

pub(super) const MAX_VOCABULARY_CHARS: usize = 8_000;

pub(super) const MAX_VOCABULARY_TERM_CHARS: usize = 100;

/// Trims, drops empty and overlong terms, dedupes case-insensitively (first
/// spelling wins), and caps the list by count and total characters. A term
/// that would overflow the character budget is skipped; shorter later terms
/// may still fit.
/// Feature B (6.5): drops the counts of terms no longer in the list.
pub(super) fn prune_vocabulary_usage(voice: &mut Voice) {
    let terms: std::collections::HashSet<String> = voice
        .stt_vocabulary
        .iter()
        .map(|t| t.to_lowercase())
        .collect();
    voice.vocabulary_usage.retain(|k, _| terms.contains(k));
}

/// Feature B (6.5): the vocabulary most-used first; terms used equally keep
/// the user's order.
pub fn vocabulary_by_usage(voice: &Voice) -> Vec<String> {
    let mut terms = voice.stt_vocabulary.clone();
    terms.sort_by_key(|t| {
        std::cmp::Reverse(
            voice
                .vocabulary_usage
                .get(&t.to_lowercase())
                .copied()
                .unwrap_or(0),
        )
    });
    terms
}

/// Feature B (6.4): the terms a text-model prompt carries, none when the
/// user did not turn that on.
pub fn text_model_vocabulary(voice: &Voice) -> Vec<String> {
    if voice.vocabulary_to_text_model {
        vocabulary_by_usage(voice)
    } else {
        Vec::new()
    }
}

/// Feature B (6.5): counts each term `text` uses.
pub(super) fn count_vocabulary_usage(voice: &mut Voice, text: &str) {
    let opts = crate::replace::FoldOpts::of(voice);
    for i in crate::replace::found_terms(text, &voice.stt_vocabulary, opts) {
        let key = voice.stt_vocabulary[i].to_lowercase();
        let n = voice.vocabulary_usage.entry(key).or_insert(0);
        *n = n.saturating_add(1);
    }
}

pub(super) fn normalize_vocabulary(items: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    let mut chars = 0usize;
    for item in items {
        let term = item.trim();
        let len = term.chars().count();
        if len == 0 || len > MAX_VOCABULARY_TERM_CHARS {
            continue;
        }
        if chars + len > MAX_VOCABULARY_CHARS || !seen.insert(term.to_lowercase()) {
            continue;
        }
        chars += len;
        out.push(term.to_string());
        if out.len() == MAX_VOCABULARY_TERMS {
            break;
        }
    }
    out
}
