/**
 * Custom STT vocabulary: terms the provider should expect (names, product
 * and technical words spoken inside Arabic). Stored as `voice.sttVocabulary`;
 * the backend normalizes (trim, dedupe, caps) on save. The list starts empty:
 * Soniox bills the whole list on every take.
 */

/** Textarea text -> list: one term per line; commas (`,` or `،`) also split. */
export function parseVocabulary(text) {
  return String(text ?? '')
    .split(/[\r\n,،]+/)
    .map((term) => term.trim())
    .filter(Boolean);
}

/**
 * L15: the caps config.rs `normalize_vocabulary` applies on save, mirrored so
 * the page can count before saving. A test keeps the numbers in step.
 */
export const MAX_VOCABULARY_TERMS = 1000;
export const MAX_VOCABULARY_CHARS = 8000;
export const MAX_VOCABULARY_TERM_CHARS = 100;

/** The list as the backend will store it (same rules, same order). */
export function normalizeVocabulary(list) {
  const seen = new Set();
  const out = [];
  let chars = 0;
  for (const item of list) {
    const term = String(item).trim();
    const len = [...term].length;
    if (len === 0 || len > MAX_VOCABULARY_TERM_CHARS) continue;
    if (chars + len > MAX_VOCABULARY_CHARS || seen.has(term.toLowerCase())) continue;
    seen.add(term.toLowerCase());
    chars += len;
    out.push(term);
    if (out.length === MAX_VOCABULARY_TERMS) break;
  }
  return { terms: out, chars };
}

/** List -> textarea text, one term per line. */
export function formatVocabulary(list) {
  return Array.isArray(list) ? list.join('\n') : '';
}
