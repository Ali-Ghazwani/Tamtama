// 4.3 (WCAG 2.5.8): the "Get an API key" link and the Recent "Clear" button
// were text-sized targets, about 16 px tall. Both now reserve 24 px.
import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';

const SHEETS = ['controls.css', 'pages.css'].map((n) => readFileSync(`src/styles/${n}`, 'utf8')).join('\n');

function minHeight(selector) {
  const esc = selector.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const m = new RegExp(`(?:^|[}\\n])${esc}\\{([^}]*)\\}`).exec(SHEETS);
  expect(m, selector).not.toBeNull();
  return Number(/min-height:(\d+)px/.exec(m[1])?.[1] ?? 0);
}

describe('small text buttons are at least 24 px tall', () => {
  for (const selector of ['.key-page-link', '.btn-clear-recents']) {
    it(selector, () => {
      expect(minHeight(selector)).toBeGreaterThanOrEqual(24);
    });
  }
});
