import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';

/**
 * R-18: the Interface size is the webview's page zoom, set in Rust. While it
 * was CSS `zoom` on html.app-shell, Chromium resolved vw/vh against the
 * unzoomed viewport and a `100vw/100vh` shell at 125% hung a quarter off the
 * window. Percentages fill the window at every size either way, so the
 * stylesheets keep to them.
 */
const SHEETS = {
  'styles/base.css': readFileSync('src/styles/base.css', 'utf8'),
  'styles/shell.css': readFileSync('src/styles/shell.css', 'utf8'),
  'styles/pages.css': readFileSync('src/styles/pages.css', 'utf8'),
  'styles/controls.css': readFileSync('src/styles/controls.css', 'utf8'),
};

/** Viewport-percentage units, including the small/large/dynamic variants. */
const VIEWPORT_UNIT = /\b\d*\.?\d+(?:[sld]?v(?:w|h|i|b|min|max))\b/gi;

/** Prose about the units is not a use of them. */
function withoutComments(css) {
  return css.replace(/\/\*[\s\S]*?\*\//g, ' ');
}

describe('the zoomed control panel never sizes itself against the raw viewport', () => {
  for (const [name, css] of Object.entries(SHEETS)) {
    it(`${name} uses no viewport units`, () => {
      const hits = withoutComments(css).match(VIEWPORT_UNIT) || [];
      expect(hits).toEqual([]);
    });
  }

  it('the shell fills its containing block instead of the viewport', () => {
    const shell = SHEETS['styles/shell.css'];
    const rule = shell.match(/\.window\s*\{[^}]*\}/s)?.[0] ?? '';
    expect(rule).toMatch(/height:\s*100%/);
    expect(rule).toMatch(/width:\s*100%/);
  });

  it('html and body are given a height for those percentages to resolve against', () => {
    expect(SHEETS['styles/base.css']).toMatch(/html\s*,\s*body\s*\{[^}]*height:\s*100%/s);
  });
});
