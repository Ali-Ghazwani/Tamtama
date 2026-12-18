// R-20: URLs, model ids and keys are Latin text. In the Arabic UI they took
// the page's RTL direction (a URL read "v1/openai/..." from the right) and got
// spell-check squiggles and autocomplete. The term list may hold Arabic terms,
// so it follows each line's own direction instead of forcing LTR.
import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';

const HTML = readFileSync('src/index.html', 'utf8');
const PAGES = readFileSync('src/styles/pages.css', 'utf8');
const tag = (id) => {
  const m = new RegExp(`<(?:input|textarea)[^>]*id="${id}"[^>]*>`).exec(HTML);
  expect(m, id).not.toBeNull();
  return m[0];
};

describe('technical fields (R-20)', () => {
  for (const id of ['cfg-stt-model', 'cfg-stt-url', 'cfg-stt-key', 'cfg-text-model', 'cfg-text-url', 'cfg-text-key']) {
    it(`${id} is LTR with no spell-check, autocomplete or capitalisation`, () => {
      const t = tag(id);
      expect(t).toMatch(/\sdir="ltr"/);
      expect(t).toMatch(/\sspellcheck="false"/);
      expect(t).toMatch(/\sautocomplete="off"/);
      expect(t).toMatch(/\sautocapitalize="off"/);
    });
  }

  it('the term list takes each line\'s own direction', () => {
    const t = tag('cfg-stt-vocabulary');
    expect(t).toMatch(/\sdir="auto"/);
    expect(t).toMatch(/\sspellcheck="false"/);
    expect(PAGES).toMatch(/\.vocab-input\{[^}]*unicode-bidi:plaintext/);
  });
});
