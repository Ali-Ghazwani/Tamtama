//! Feature B (#12-#15): the user's own replacement rules ("wrong" -> "right"),
//! applied to every take after speech-to-text and before the text model.
//!
//! Matching is on a folded copy of the text (lower case, Arabic diacritics
//! and tatweel removed, the alef forms as one, optionally ى/ي and ة/ه as
//! one), but the output keeps the original text around every match: a map
//! from each folded character back to its span in the original says what to
//! copy and what to replace. The replacement itself is inserted literally.
//!
//! - Whole words only. Rust's `regex` has no look-around, so the boundary
//!   check is done by hand: a match may not touch a letter, mark or digit on
//!   the side where the rule itself starts or ends with one.
//! - One pass, left to right, the longest rule first at each position. A
//!   replacement is never matched again, so rules never chain.
//! - A take the rules would leave empty is delivered as it was.
//!
//! Folding follows the Arabic normalization rules of Lucene's
//! `ArabicNormalizer` (the rules only, no code). No NFC pass: speech
//! providers already return NFC.

use serde::{Deserialize, Deserializer, Serialize};
use std::collections::HashMap;

const MAX_RULES: usize = 200;
const MAX_FROM_CHARS: usize = 100;
const MAX_TO_CHARS: usize = 200;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Replacement {
    pub from: String,
    pub to: String,
    pub enabled: bool,
}

impl Default for Replacement {
    fn default() -> Self {
        Self {
            from: String::new(),
            to: String::new(),
            enabled: true,
        }
    }
}

impl Replacement {
    pub fn new(from: &str, to: &str) -> Self {
        Self {
            from: from.into(),
            to: to.into(),
            enabled: true,
        }
    }
}

/// How loosely a rule matches.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FoldOpts {
    /// ى and ي, ة and ه count as the same letter.
    pub loose_letters: bool,
    /// An Arabic rule also matches after a joined و ف ب ل ك or ال.
    pub arabic_prefixes: bool,
}

impl FoldOpts {
    pub fn of(voice: &crate::config::Voice) -> Self {
        Self {
            loose_letters: voice.replace_loose_letters,
            arabic_prefixes: voice.replace_arabic_prefixes,
        }
    }
}

/// Serde `deserialize_with`: a rule that does not parse is dropped alone.
pub fn lenient_replacements<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Replacement>, D::Error> {
    let raw = serde_json::Value::deserialize(d)?;
    match raw {
        serde_json::Value::Array(items) => Ok(items
            .into_iter()
            .filter_map(|v| serde_json::from_value(v).ok())
            .collect()),
        _ => Err(serde::de::Error::custom("replacements must be a list")),
    }
}

fn is_arabic_diacritic(c: char) -> bool {
    matches!(c,
        '\u{0610}'..='\u{061A}'
        | '\u{064B}'..='\u{065F}'
        | '\u{0670}'
        | '\u{06D6}'..='\u{06DC}'
        | '\u{06DF}'..='\u{06E8}'
        | '\u{06EA}'..='\u{06ED}')
}

fn is_mark(c: char) -> bool {
    is_arabic_diacritic(c)
        || matches!(c,
            '\u{0300}'..='\u{036F}'
            | '\u{1AB0}'..='\u{1AFF}'
            | '\u{1DC0}'..='\u{1DFF}'
            | '\u{20D0}'..='\u{20FF}'
            | '\u{FE20}'..='\u{FE2F}')
}

/// `\p{L}\p{M}\p{N}`: what a whole-word match may not touch.
pub fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || is_mark(c)
}

fn is_arabic_letter(c: char) -> bool {
    matches!(c, '\u{0620}'..='\u{064A}' | '\u{0671}'..='\u{06D3}' | '\u{06FA}'..='\u{06FF}')
}

/// The folded form of one character: none (dropped), or one or more.
fn fold_char(c: char, opts: FoldOpts, out: &mut Vec<char>) {
    if is_arabic_diacritic(c) || c == '\u{0640}' {
        return;
    }
    let c = match c {
        '\u{0622}' | '\u{0623}' | '\u{0625}' | '\u{0671}' => '\u{0627}',
        '\u{0649}' if opts.loose_letters => '\u{064A}',
        '\u{0629}' if opts.loose_letters => '\u{0647}',
        other => other,
    };
    out.extend(c.to_lowercase());
}

/// The folded text and, for each folded character, the byte span of the
/// original it came from. A dropped character (a diacritic, tatweel) joins
/// the span of the one before it, so a match takes its marks along.
struct Folded {
    chars: Vec<char>,
    spans: Vec<(usize, usize)>,
}

fn fold(text: &str, opts: FoldOpts) -> Folded {
    let mut chars = Vec::with_capacity(text.len());
    let mut spans: Vec<(usize, usize)> = Vec::with_capacity(text.len());
    let mut buf = Vec::with_capacity(4);
    for (at, c) in text.char_indices() {
        let end = at + c.len_utf8();
        buf.clear();
        fold_char(c, opts, &mut buf);
        if buf.is_empty() {
            if let Some(last) = spans.last_mut() {
                last.1 = end;
            }
            continue;
        }
        for &f in &buf {
            chars.push(f);
            spans.push((at, end));
        }
    }
    Folded { chars, spans }
}

/// The folded form of a rule or a word, for comparing.
pub fn fold_text(text: &str, opts: FoldOpts) -> String {
    fold(text, opts).chars.into_iter().collect()
}

/// What a rule may hold: a non-empty `from` with a letter or digit in it, no
/// longer than 100 characters, a `to` of at most 200, not the same text, and
/// one rule per folded `from` (the first wins). At most 200 rules.
pub fn normalize_replacements(rules: Vec<Replacement>) -> Vec<Replacement> {
    let strict = FoldOpts {
        loose_letters: true,
        arabic_prefixes: false,
    };
    let mut seen = std::collections::HashSet::new();
    rules
        .into_iter()
        .filter_map(|r| {
            let from = r.from.trim().to_string();
            let to = r.to.trim().to_string();
            let from_len = from.chars().count();
            if from_len == 0
                || from_len > MAX_FROM_CHARS
                || to.chars().count() > MAX_TO_CHARS
                || from == to
                || !from.chars().any(is_word_char)
            {
                return None;
            }
            seen.insert(fold_text(&from, strict))
                .then_some(Replacement {
                    from,
                    to,
                    enabled: r.enabled,
                })
        })
        .take(MAX_RULES)
        .collect()
}

/// Joined Arabic proclitics, folded.
const PREFIXES: [&str; 13] = [
    "و", "ف", "ب", "ل", "ك", "ال", "وال", "فال", "بال", "كال", "لل", "ولل", "فلل",
];

struct Rule {
    pat: Vec<char>,
    arabic_start: bool,
}

/// Whether the folded text may start a match at `s`.
fn left_ok(chars: &[char], s: usize, rule: &Rule, opts: FoldOpts) -> bool {
    if !is_word_char(rule.pat[0]) || s == 0 || !is_word_char(chars[s - 1]) {
        return true;
    }
    if !(opts.arabic_prefixes && rule.arabic_start) {
        return false;
    }
    let mut w = s;
    while w > 0 && is_word_char(chars[w - 1]) {
        w -= 1;
    }
    let prefix: String = chars[w..s].iter().collect();
    PREFIXES.contains(&prefix.as_str())
}

fn right_ok(chars: &[char], e: usize, rule: &Rule) -> bool {
    let last = rule.pat[rule.pat.len() - 1];
    !is_word_char(last) || e == chars.len() || !is_word_char(chars[e])
}

/// One match: the byte span of the original text and the index of the rule
/// in the slice given to `scan`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    pub start: usize,
    pub end: usize,
    pub rule: usize,
}

/// Every match of the enabled `rules` in `text`, left to right, the longest
/// rule first at each position, never overlapping (see the module doc).
pub fn scan(text: &str, rules: &[Replacement], opts: FoldOpts) -> Vec<Hit> {
    let mut compiled: Vec<(usize, Rule)> = rules
        .iter()
        .enumerate()
        .filter(|(_, r)| r.enabled)
        .filter_map(|(k, r)| {
            let pat = fold(r.from.trim(), opts).chars;
            (!pat.is_empty()).then(|| {
                (
                    k,
                    Rule {
                        arabic_start: is_arabic_letter(pat[0]),
                        pat,
                    },
                )
            })
        })
        .collect();
    if compiled.is_empty() || text.is_empty() {
        return Vec::new();
    }
    // Longest first; the sort is stable, so equal lengths keep list order.
    compiled.sort_by_key(|(_, r)| std::cmp::Reverse(r.pat.len()));
    let mut by_first: HashMap<char, Vec<usize>> = HashMap::new();
    for (i, (_, r)) in compiled.iter().enumerate() {
        by_first.entry(r.pat[0]).or_default().push(i);
    }

    let folded = fold(text, opts);
    let chars = &folded.chars;
    let mut hits = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        let hit = by_first.get(&chars[i]).and_then(|candidates| {
            candidates.iter().map(|&k| &compiled[k]).find(|(_, r)| {
                let e = i + r.pat.len();
                e <= chars.len()
                    && chars[i..e] == r.pat[..]
                    && left_ok(chars, i, r, opts)
                    && right_ok(chars, e, r)
            })
        });
        let Some((rule, r)) = hit else {
            i += 1;
            continue;
        };
        let e = i + r.pat.len();
        let start = folded.spans[i]
            .0
            .max(hits.last().map_or(0, |h: &Hit| h.end));
        let end = folded.spans[e - 1].1;
        hits.push(Hit {
            start,
            end,
            rule: *rule,
        });
        // Skip every folded character that came from the consumed original.
        i = e;
        while i < chars.len() && folded.spans[i].0 < end {
            i += 1;
        }
    }
    hits
}

/// `text` with every enabled rule applied once (see the module doc).
pub fn apply(text: &str, rules: &[Replacement], opts: FoldOpts) -> String {
    let hits = scan(text, rules, opts);
    if hits.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut copied = 0usize; // bytes of `text` already handled
    let mut deleted = false;
    for hit in hits {
        let to = rules[hit.rule].to.trim();
        let start = hit.start.max(copied);
        let mut end = hit.end.max(start);
        out.push_str(&text[copied..start]);
        if to.is_empty() {
            deleted = true;
            let rest = &text[end..];
            let next = rest.chars().next();
            if next.is_some_and(|c| c == ' ') && (out.is_empty() || out.ends_with(' ')) {
                end += rest.len() - rest.trim_start_matches(' ').len();
            } else if next.is_some_and(|c| !c.is_whitespace() && !is_word_char(c)) {
                let kept = out.trim_end_matches(' ').len();
                out.truncate(kept);
            }
        } else {
            out.push_str(to);
        }
        copied = end;
    }
    out.push_str(&text[copied..]);
    if deleted {
        out = out.trim().to_string();
    }
    if out.trim().is_empty() {
        return text.to_string();
    }
    out
}

fn term_rules(terms: &[String]) -> Vec<Replacement> {
    terms.iter().map(|t| Replacement::new(t, "")).collect()
}

/// The indexes of `terms` that occur in `text` as whole words (folded like
/// a rule). Where two terms overlap, the longer one counts.
pub fn found_terms(text: &str, terms: &[String], opts: FoldOpts) -> Vec<usize> {
    let mut found: Vec<usize> = scan(text, &term_rules(terms), opts)
        .into_iter()
        .map(|h| h.rule)
        .collect();
    found.sort_unstable();
    found.dedup();
    found
}

/// Feature B (6.6): whether a take is the vocabulary read back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Echo {
    None,
    /// The take ends with two terms in the order they were sent.
    Tail,
    /// At least 90% of the take is terms, three or more of them in the order
    /// they were sent.
    Full,
}

/// Whether `text` is (or ends with) `sent`, the vocabulary in the order the
/// provider got it. Some providers return the list they were given when
/// they hear nothing: that is not the user's speech.
pub fn vocabulary_echo(text: &str, sent: &[String], opts: FoldOpts) -> Echo {
    if sent.len() < 2 {
        return Echo::None;
    }
    let hits = scan(text, &term_rules(sent), opts);
    if hits.len() < 2 {
        return Echo::None;
    }
    let words = |s: &str| s.chars().filter(|&c| is_word_char(c)).count();
    let total = words(text);
    let covered: usize = hits.iter().map(|h| words(&text[h.start..h.end])).sum();
    let (mut longest, mut run) = (1usize, 1usize);
    for pair in hits.windows(2) {
        run = if pair[1].rule == pair[0].rule + 1 {
            run + 1
        } else {
            1
        };
        longest = longest.max(run);
    }
    if longest >= 3 && covered * 10 >= total * 9 {
        return Echo::Full;
    }
    let (a, b) = (hits[hits.len() - 2], hits[hits.len() - 1]);
    let no_words = |s: &str| words(s) == 0;
    if b.rule == a.rule + 1
        && no_words(&text[a.end..b.start])
        && no_words(&text[b.end..])
        && !no_words(&text[..a.start])
    {
        Echo::Tail
    } else {
        Echo::None
    }
}

/// The take's text after the user's rules.
pub fn apply_config(text: &str, voice: &crate::config::Voice) -> String {
    apply(text, &voice.replacements, FoldOpts::of(voice))
}

#[cfg(test)]
mod tests;
