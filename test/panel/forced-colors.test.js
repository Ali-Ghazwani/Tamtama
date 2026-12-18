// R-19: in Windows high contrast (forced colors) box-shadow is dropped, so a
// focus ring drawn with box-shadow on a control with `outline:none` vanished.
// Form controls' borders (--line-2) were also near-invisible: 1.3-1.7:1, under
// the 3:1 a control's edge needs (WCAG 1.4.11).
import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';

const css = (name) => readFileSync(`src/styles/${name}`, 'utf8').replace(/\/\*[\s\S]*?\*\//g, ' ');
const TOKENS = css('tokens.css');
const CONTROLS = css('controls.css');
const PAGES = css('pages.css');

const luminance = (hex) => {
  const c = hex.replace('#', '');
  const [r, g, b] = [0, 2, 4]
    .map((i) => parseInt(c.slice(i, i + 2), 16) / 255)
    .map((x) => (x <= 0.03928 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
const ratio = (a, b) => {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
};

/** The first top-level block for `selector`, as a map of its custom properties. */
function tokens(selector) {
  const start = TOKENS.indexOf(`${selector}{`) >= 0 ? TOKENS.indexOf(`${selector}{`) : TOKENS.indexOf(`${selector} {`);
  expect(start, selector).toBeGreaterThan(-1);
  const body = TOKENS.slice(TOKENS.indexOf('{', start) + 1, TOKENS.indexOf('}', start));
  return new Map([...body.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)].map((m) => [m[1], m[2].trim()]));
}

/** The declarations of the rule whose selector list is exactly `selector`. */
function rule(sheet, selector) {
  const esc = selector.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const m = new RegExp(`(?:^|[}\\n])${esc}\\s*\\{([^}]*)\\}`).exec(sheet);
  expect(m, selector).not.toBeNull();
  return m[1];
}

describe('control edges clear 3:1 (R-19)', () => {
  for (const selector of [':root', '[data-theme="dark"]', '[data-theme="light"]']) {
    it(`${selector}: --control-border on every surface a control sits on`, () => {
      const t = tokens(selector);
      const border = t.get('--control-border');
      expect(border, '--control-border').toMatch(/^#[0-9a-f]{6}$/i);
      for (const surface of ['--bg', '--surface', '--surface-2', '--surface-3']) {
        expect(ratio(border, t.get(surface)), `${border} on ${surface}`).toBeGreaterThanOrEqual(3);
      }
    });
  }

  it('form controls and the switch track use it', () => {
    for (const [sheet, sel] of [
      [CONTROLS, '.select select'],
      [CONTROLS, '.field .input'],
      [PAGES, '.vocab-input'],
    ]) {
      expect(rule(sheet, sel), sel).toMatch(/border:1px solid var\(--control-border\)/);
    }
    expect(CONTROLS).toMatch(/\.num-input\{[^}]*border:1px solid var\(--control-border\)/);
    expect(PAGES).toMatch(/\.r-edit-input\{[^}]*border:1px solid var\(--control-border\)/);
    expect(CONTROLS).toMatch(/\.switch\{[^}]*background:var\(--control-border\)/);
  });
});

describe('focus survives forced colors (R-19)', () => {
  it('no focus state is drawn with box-shadow alone', () => {
    for (const [name, sheet] of [['controls.css', CONTROLS], ['pages.css', PAGES]]) {
      for (const m of sheet.matchAll(/([^{}]*:focus(?:-visible|-within)[^{}]*)\{([^}]*)\}/g)) {
        if (/box-shadow/.test(m[2])) {
          expect(m[2], `${name} ${m[1].trim()}`).toMatch(/outline:\s*2px solid/);
        }
        expect(m[2], `${name} ${m[1].trim()}`).not.toMatch(/outline:\s*(none|0)\b/);
      }
    }
  });

  for (const name of ['tokens.css', 'controls.css', 'pages.css', 'shell.css', 'widget.css']) {
    it(`${name} has a forced-colors block`, () => {
      expect(css(name)).toMatch(/@media\s*\(forced-colors:\s*active\)/);
    });
  }

  it('only status indicators opt out of the system colors', () => {
    const all = ['tokens.css', 'controls.css', 'pages.css', 'shell.css', 'widget.css'].map(css).join('\n');
    for (const m of all.matchAll(/([^{}]*)\{[^}]*forced-color-adjust:\s*none/g)) {
      expect(m[1], m[1].trim()).toMatch(/\.led|\.dot|\.meter|\.pill|\.wave/);
    }
  });

  it('the key-page link uses the AA accent ink', () => {
    expect(CONTROLS).toMatch(/\.key-page-link\{[^}]*color:var\(--accent-text\)/);
  });
});
