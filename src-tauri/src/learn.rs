//! Feature B (#16-#18): learning a correction from the "Correct" button.
//!
//! When the user corrects a recent take, the words they changed become a
//! candidate pair ("heard" -> "meant"). A pair seen in two corrections
//! becomes a rule in `voice.replacements`. One correction alone never does:
//! a single edit can be a change of mind, not a speech-to-text error.
//!
//! Only small substitutions are learned: one to three words replaced by one
//! to three words, in an edit that changed at most half the take. A lone
//! common word ("in", "في") is never learned. When the take was rewritten by
//! the text model, the heard side must also appear in what the provider
//! returned, so only speech-to-text errors are learned.

use crate::replace::{self, FoldOpts, Replacement};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::OnceLock;

const MAX_RUN_TOKENS: usize = 3;
const MAX_TOKENS_PER_SIDE: usize = 1000;
const MAX_PENDING: usize = 100;
/// Corrections that must show the same pair before it becomes a rule.
pub const LEARN_AFTER: u32 = 2;

const FOLD: FoldOpts = FoldOpts {
    loose_letters: true,
    arabic_prefixes: false,
};

/// A pair seen in fewer than `LEARN_AFTER` corrections.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct PendingCorrection {
    pub from: String,
    pub to: String,
    pub seen: u32,
}

/// Serde `deserialize_with`: an entry that does not parse is dropped alone.
pub fn lenient_pending<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Vec<PendingCorrection>, D::Error> {
    let raw = serde_json::Value::deserialize(d)?;
    match raw {
        serde_json::Value::Array(items) => Ok(items
            .into_iter()
            .filter_map(|v| serde_json::from_value(v).ok())
            .collect()),
        _ => Err(serde::de::Error::custom(
            "pendingCorrections must be a list",
        )),
    }
}

/// Keeps entries that could still become a rule; at most 100, newest first.
pub fn normalize_pending(items: Vec<PendingCorrection>) -> Vec<PendingCorrection> {
    let mut seen = HashSet::new();
    items
        .into_iter()
        .filter(|p| {
            let from = p.from.trim();
            !from.is_empty()
                && from.chars().count() <= 100
                && p.to.chars().count() <= 200
                && p.seen >= 1
                && p.seen < LEARN_AFTER
                && seen.insert((replace::fold_text(from, FOLD), p.to.trim().to_string()))
        })
        .take(MAX_PENDING)
        .collect()
}

/// The words in `src/shared/common-words.js`, folded. One list for both sides.
fn common_words() -> &'static HashSet<String> {
    static WORDS: OnceLock<HashSet<String>> = OnceLock::new();
    WORDS.get_or_init(|| {
        let src = include_str!("../../src/shared/common-words.js");
        let body = src.split_once("export const").map_or("", |(_, b)| b);
        // Every '...' or "..." string literal; the file holds nothing else quoted.
        let mut out = HashSet::new();
        let mut chars = body.chars();
        while let Some(c) = chars.next() {
            if c == '\'' || c == '"' {
                let word: String = chars.by_ref().take_while(|&x| x != c).collect();
                if !word.is_empty() {
                    out.insert(replace::fold_text(&word, FOLD));
                }
            }
        }
        out
    })
}

pub fn is_common_word(word: &str) -> bool {
    common_words().contains(&replace::fold_text(word, FOLD))
}

const EDGE_PUNCTUATION: &[char] = &[
    '.', ',', '،', '؛', ':', '!', '?', '؟', '"', '\'', '(', ')', '“', '”', '‘', '’',
];

fn tokens(text: &str) -> Vec<&str> {
    text.split_whitespace()
        .map(|t| t.trim_matches(EDGE_PUNCTUATION))
        .filter(|t| !t.is_empty())
        .collect()
}

/// The stretches where `after` differs from `before`: (deleted, inserted)
/// token runs between the words both share, by longest common subsequence.
fn changed_regions<'a>(before: &[&'a str], after: &[&'a str]) -> Vec<(Vec<&'a str>, Vec<&'a str>)> {
    let (n, m) = (before.len(), after.len());
    let mut dp = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i][j] = if before[i] == after[j] {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }
    let mut regions = Vec::new();
    let (mut del, mut ins) = (Vec::new(), Vec::new());
    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        if i < n && j < m && before[i] == after[j] {
            if !del.is_empty() || !ins.is_empty() {
                regions.push((std::mem::take(&mut del), std::mem::take(&mut ins)));
            }
            i += 1;
            j += 1;
        } else if j == m || (i < n && dp[i + 1][j] >= dp[i][j + 1]) {
            del.push(before[i]);
            i += 1;
        } else {
            ins.push(after[j]);
            j += 1;
        }
    }
    if !del.is_empty() || !ins.is_empty() {
        regions.push((del, ins));
    }
    regions
}

fn contains_phrase(text: &str, phrase: &str) -> bool {
    let probe = [Replacement::new(phrase, "\u{E000}")];
    replace::apply(text, &probe, FOLD).contains('\u{E000}')
}

/// The pairs one correction teaches: `previous` is the text the row showed,
/// `corrected` what the user saved, `transcript` what the provider returned.
pub fn correction_pairs(
    previous: &str,
    corrected: &str,
    transcript: &str,
) -> Vec<(String, String)> {
    let before = tokens(previous);
    let after = tokens(corrected);
    if before.is_empty() || before.len() > MAX_TOKENS_PER_SIDE || after.len() > MAX_TOKENS_PER_SIDE
    {
        return Vec::new();
    }
    let regions = changed_regions(&before, &after);
    let changed: usize = regions.iter().map(|(d, i)| d.len().max(i.len())).sum();
    // An edit of more than half the take is a rewrite, not a correction.
    if changed * 2 > before.len() {
        return Vec::new();
    }
    let rewritten = previous.trim() != transcript.trim();
    let mut out: Vec<(String, String)> = Vec::new();
    for (del, ins) in regions {
        if del.is_empty()
            || ins.is_empty()
            || del.len() > MAX_RUN_TOKENS
            || ins.len() > MAX_RUN_TOKENS
        {
            continue;
        }
        let from = del.join(" ");
        let to = ins.join(" ");
        if from == to
            || replace::fold_text(&from, FOLD).chars().count() < 2
            || (del.len() == 1 && is_common_word(&from))
            || !from.chars().any(replace::is_word_char)
            || (rewritten && !contains_phrase(transcript, &from))
        {
            continue;
        }
        if !out.iter().any(|(f, _)| f == &from) {
            out.push((from, to));
        }
    }
    out
}

/// Counts `pairs` in `pending` and moves each pair seen `LEARN_AFTER` times
/// into `rules` (first, so it wins over an older rule). Returns the new rules.
pub fn record(
    pending: &mut Vec<PendingCorrection>,
    rules: &mut Vec<Replacement>,
    pairs: Vec<(String, String)>,
) -> Vec<Replacement> {
    let mut learned = Vec::new();
    for (from, to) in pairs {
        let key = replace::fold_text(&from, FOLD);
        if rules
            .iter()
            .any(|r| replace::fold_text(&r.from, FOLD) == key && r.to == to)
        {
            continue;
        }
        let at = pending
            .iter()
            .position(|p| replace::fold_text(&p.from, FOLD) == key && p.to == to);
        let seen = match at {
            Some(k) => pending.remove(k).seen + 1,
            None => 1,
        };
        if seen >= LEARN_AFTER {
            rules.retain(|r| replace::fold_text(&r.from, FOLD) != key);
            let rule = Replacement::new(&from, &to);
            rules.insert(0, rule.clone());
            learned.push(rule);
        } else {
            pending.insert(0, PendingCorrection { from, to, seen });
        }
    }
    pending.truncate(MAX_PENDING);
    learned
}

// ---------------------------------------------------------------------------
// 6.7: learning from an edit made in the target app (off by default).
//
// After a paste, the field the text went into is read every 500 ms for up to
// 30 s (`window::watch`). The words around the pasted text anchor it; the
// last good reading of the stretch between them is what the user made of the
// take. Its pairs pass the same filters as a Correct, and two more: the
// heard side has at least 3 letters, and both sides look alike (a misheard
// word, not a reworded one). Nothing read is logged or stored except the
// pairs themselves.

pub const WATCH_INTERVAL_MS: u64 = 500;
pub const WATCH_POLLS: usize = 60;
/// How much of a field one reading takes.
pub const MAX_FIELD_CHARS: usize = 20_000;
const CONTEXT_CHARS: usize = 40;
const MIN_WATCHED_FROM_CHARS: usize = 3;
/// Normalized edit distance above which two words are a rewording.
const MAX_DISTANCE: f64 = 0.65;

/// One watched paste: the text and the words on either side of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    delivered: String,
    before: String,
    after: String,
    latest: String,
}

fn tail_chars(s: &str, n: usize) -> &str {
    let skip = s.chars().count().saturating_sub(n);
    s.char_indices().nth(skip).map_or("", |(at, _)| &s[at..])
}

fn head_chars(s: &str, n: usize) -> &str {
    s.char_indices().nth(n).map_or(s, |(at, _)| &s[..at])
}

impl Session {
    /// Anchors the paste in the first reading; None when the field does not
    /// hold the pasted text (nothing to compare with).
    pub fn start(field: &str, delivered: &str) -> Option<Self> {
        let delivered = delivered.trim();
        if delivered.is_empty() {
            return None;
        }
        let at = field.rfind(delivered)?;
        Some(Self {
            delivered: delivered.to_string(),
            before: tail_chars(&field[..at], CONTEXT_CHARS).to_string(),
            after: head_chars(&field[at + delivered.len()..], CONTEXT_CHARS).to_string(),
            latest: delivered.to_string(),
        })
    }

    /// Takes a later reading. One where the anchors are gone, or the stretch
    /// between them grew far past the take, is skipped.
    pub fn observe(&mut self, field: &str) {
        let start = if self.before.is_empty() {
            0
        } else {
            match field.find(&self.before) {
                Some(at) => at + self.before.len(),
                None => return,
            }
        };
        let end = if self.after.is_empty() {
            field.len()
        } else {
            match field[start..].find(&self.after) {
                Some(at) => start + at,
                None => return,
            }
        };
        let region = field[start..end].trim();
        if region.is_empty() || region.chars().count() > self.delivered.chars().count() * 3 + 200 {
            return;
        }
        self.latest = region.to_string();
    }

    /// The pairs the user's edit teaches.
    pub fn pairs(&self) -> Vec<(String, String)> {
        if self.latest == self.delivered {
            return Vec::new();
        }
        correction_pairs(&self.delivered, &self.latest, &self.delivered)
            .into_iter()
            .filter(|(from, to)| {
                replace::fold_text(from, FOLD).chars().count() >= MIN_WATCHED_FROM_CHARS
                    && looks_alike(from, to)
            })
            .collect()
    }
}

/// Levenshtein distance over folded characters, divided by the longer side.
fn looks_alike(a: &str, b: &str) -> bool {
    let a: Vec<char> = replace::fold_text(a, FOLD).chars().collect();
    let b: Vec<char> = replace::fold_text(b, FOLD).chars().collect();
    let longest = a.len().max(b.len());
    if longest == 0 {
        return false;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut diag = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let up = row[j + 1];
            row[j + 1] = (up + 1).min(row[j] + 1).min(diag + usize::from(ca != cb));
            diag = up;
        }
    }
    (row[b.len()] as f64 / longest as f64) <= MAX_DISTANCE
}

/// One reading of the watched field.
pub enum Reading {
    Text(String),
    /// Focus left the field, the field is a password or a terminal, or it
    /// could not be read: the watch ends here.
    Stop,
}

/// Runs one watch: the first reading anchors the paste, then `wait` paces
/// the readings (false ends the watch early, e.g. a newer paste) for at most
/// `polls` more. Returns the pairs of the last good reading.
pub fn watch(
    delivered: &str,
    mut read: impl FnMut() -> Reading,
    mut wait: impl FnMut() -> bool,
    polls: usize,
) -> Vec<(String, String)> {
    let Reading::Text(first) = read() else {
        return Vec::new();
    };
    let Some(mut session) = Session::start(&first, delivered) else {
        return Vec::new();
    };
    for _ in 0..polls {
        if !wait() {
            break;
        }
        match read() {
            Reading::Text(field) => session.observe(&field),
            Reading::Stop => break,
        }
    }
    session.pairs()
}

#[cfg(test)]
mod tests;
