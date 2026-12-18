// 4.6 + 4.7: letter-spacing breaks Arabic letter joining, and a physical
// `right:` puts the needs-key dot on the wrong corner in RTL. The Enter glyph
// points back toward the line start, which is the right side in Arabic.
import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';

const strip = (css) => css.replace(/\/\*[\s\S]*?\*\//g, ' ');
const TOKENS = strip(readFileSync('src/styles/tokens.css', 'utf8'));
const WIDGET = strip(readFileSync('src/styles/widget.css', 'utf8'));

/** Every rule as [selector list, body]. */
const rules = (css) => [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map((m) => [m[1].trim(), m[2]]);

describe('Arabic letter-spacing (4.6)', () => {
  for (const sel of ['.page-head h1', '.mono', '.logo b']) {
    it(`${sel} has no tracking in Arabic`, () => {
      const hit = rules(TOKENS).find(([selectors, body]) =>
        selectors.split(',').map((s) => s.trim()).includes(`${sel}:lang(ar)`) && /letter-spacing:\s*0/.test(body));
      expect(hit, sel).toBeTruthy();
    });
  }
});

describe('RTL uses logical sides (4.7)', () => {
  it('the needs-key dot sits at the inline end', () => {
    const [, body] = rules(WIDGET).find(([s]) => s === '.ring-btn.needs-key::after');
    expect(body).toMatch(/inset-inline-end:/);
    expect(body).not.toMatch(/(^|[\s;])(right|left):/);
  });

  it('the Enter glyph mirrors in RTL', () => {
    const hit = rules(WIDGET).find(([s, body]) => s.includes('[dir="rtl"]') && s.includes('#capsule-enter-btn .icon') && /scaleX\(-1\)/.test(body));
    expect(hit).toBeTruthy();
  });
});
