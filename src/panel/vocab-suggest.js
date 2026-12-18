/**
 * Vocabulary suggestions from a correction the user made inside Tamtama.
 *
 * Pure and offline: it only compares the text before and after the user's
 * edit. It never reads another app, and it only PROPOSES terms; adding one to
 * the vocabulary takes an explicit click (see recents.js).
 */

import { COMMON_ARABIC } from '../shared/common-words.js';

const MAX_SUGGESTIONS = 5;
const MAX_RUN_TOKENS = 3;
const MAX_TERM_CHARS = 100;
// The diff table is (n+1) x (m+1); past this many tokens on a side the edit is
// a rewrite, not a correction, and we propose nothing rather than allocate it.
const MAX_TOKENS_PER_SIDE = 1000;

// Punctuation stripped from the edges of a token (Latin and Arabic marks plus
// typographic quotes). Inner punctuation stays: Node.js, C#, shadcn/ui.
const EDGE_PUNCTUATION = new Set('.,،؛:!?؟"\'()“”‘’');
const LATIN_LETTER = /[A-Za-z]/;
const ARABIC_LETTER = /[\u0620-\u064A\u0671-\u06D3]/;
const MIN_ARABIC_TERM_CHARS = 3;

/** The folding `replace.rs` uses: no diacritics or tatweel, one alef, ى=ي, ة=ه, lower case. */
export function foldWord(word) {
  return String(word ?? '')
    .replace(/[\u0610-\u061A\u064B-\u065F\u0670\u06D6-\u06DC\u06DF-\u06E8\u06EA-\u06ED\u0640]/g, '')
    .replace(/[\u0622\u0623\u0625\u0671]/g, '\u0627')
    .replace(/\u0649/g, '\u064A')
    .replace(/\u0629/g, '\u0647')
    .toLowerCase();
}

const COMMON_ARABIC_FOLDED = new Set(COMMON_ARABIC.map(foldWord));

// Linear trim; a regex alternation with `$` backtracks quadratically on a long
// punctuation run. All edge characters are single UTF-16 units.
function trimEdgePunctuation(raw) {
  let start = 0;
  let end = raw.length;
  while (start < end && EDGE_PUNCTUATION.has(raw[start])) start += 1;
  while (end > start && EDGE_PUNCTUATION.has(raw[end - 1])) end -= 1;
  return raw.slice(start, end);
}

function tokenize(text) {
  return String(text ?? '')
    .split(/\s+/)
    .map(trimEdgePunctuation)
    .filter(Boolean);
}

/**
 * The stretches where `after` differs from `before`, as { del, ins } token
 * runs between the words both share (longest common subsequence).
 */
function changedRegions(before, after) {
  const n = before.length;
  const m = after.length;
  // dp[i][j] = longest common subsequence of before[i..] and after[j..].
  const dp = Array.from({ length: n + 1 }, () => new Int32Array(m + 1));
  for (let i = n - 1; i >= 0; i -= 1) {
    for (let j = m - 1; j >= 0; j -= 1) {
      dp[i][j] = before[i] === after[j] ? dp[i + 1][j + 1] + 1 : Math.max(dp[i + 1][j], dp[i][j + 1]);
    }
  }
  const regions = [];
  let del = [];
  let ins = [];
  const flush = () => {
    if (del.length || ins.length) regions.push({ del, ins });
    del = [];
    ins = [];
  };
  let i = 0;
  let j = 0;
  while (i < n || j < m) {
    if (i < n && j < m && before[i] === after[j]) {
      flush();
      i += 1;
      j += 1;
    } else if (j === m || (i < n && dp[i + 1][j] >= dp[i][j + 1])) {
      del.push(before[i]);
      i += 1;
    } else {
      ins.push(after[j]);
      j += 1;
    }
  }
  flush();
  return regions;
}

/**
 * An Arabic word the user put in place of exactly one other word: a name or
 * a term the provider misheard. Not a common word, at least 3 letters, and
 * only when the edit changed at most half the take.
 */
function arabicFixes(regions, beforeCount) {
  const changed = regions.reduce((sum, r) => sum + Math.max(r.del.length, r.ins.length), 0);
  if (changed * 2 > beforeCount) return [];
  const out = [];
  for (const { del, ins } of regions) {
    if (del.length !== 1 || ins.length !== 1) continue;
    const word = ins[0];
    const folded = foldWord(word);
    if (!ARABIC_LETTER.test(word) || LATIN_LETTER.test(word)) continue;
    if ([...folded].length < MIN_ARABIC_TERM_CHARS || COMMON_ARABIC_FOLDED.has(folded)) continue;
    if (foldWord(del[0]) === folded || out.includes(word)) continue;
    out.push(word);
  }
  return out;
}

/** Maximal stretches of consecutive tokens that each contain a Latin letter. */
function latinGroups(run) {
  const groups = [];
  let group = [];
  for (const token of run) {
    if (LATIN_LETTER.test(token)) {
      group.push(token);
    } else if (group.length) {
      groups.push(group);
      group = [];
    }
  }
  if (group.length) groups.push(group);
  return groups;
}

/**
 * Terms the user typed while correcting `before` into `after`, at most 5, in
 * order of appearance. Each is a 1-3 word run that replaced or was inserted
 * into the original, contains a Latin letter, is not already in
 * `existingVocab` (case-insensitive) and fits the 100-character term cap.
 *
 * Decisions:
 * - A changed run is split at words without a Latin letter, so "Supabase و
 *   FastAPI" yields two terms and "الان Supabase" yields just "Supabase": a
 *   term never carries its Arabic neighbours.
 * - A stretch of more than 3 consecutive Latin words is a rewritten sentence,
 *   not a term: skipped whole, never cut into pieces.
 * - Feature B (#16): an Arabic word that replaced exactly one word is
 *   proposed too (after the Latin terms), unless it is a common word, is
 *   shorter than 3 letters, only changed diacritics or letter forms, or the
 *   edit rewrote more than half the take.
 */
export function suggestTerms(before, after, existingVocab) {
  const known = new Set((Array.isArray(existingVocab) ? existingVocab : []).map((t) => String(t).toLowerCase()));
  const out = [];
  const beforeTokens = tokenize(before);
  const afterTokens = tokenize(after);
  if (beforeTokens.length > MAX_TOKENS_PER_SIDE || afterTokens.length > MAX_TOKENS_PER_SIDE) return out;
  const regions = changedRegions(beforeTokens, afterTokens);
  for (const { ins: run } of regions) {
    if (!run.length) continue;
    for (const group of latinGroups(run)) {
      if (group.length > MAX_RUN_TOKENS) continue;
      const term = group.join(' ');
      const key = term.toLowerCase();
      if ([...term].length > MAX_TERM_CHARS || known.has(key)) continue;
      known.add(key);
      out.push(term);
      if (out.length === MAX_SUGGESTIONS) return out;
    }
  }
  for (const term of arabicFixes(regions, beforeTokens.length)) {
    const key = foldWord(term);
    if ([...term].length > MAX_TERM_CHARS || known.has(term.toLowerCase()) || known.has(key)) continue;
    known.add(key);
    out.push(term);
    if (out.length === MAX_SUGGESTIONS) return out;
  }
  return out;
}
