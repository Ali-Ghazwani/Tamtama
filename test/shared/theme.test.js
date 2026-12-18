import { describe, it, expect, beforeEach } from 'vitest';
import { readFileSync } from 'node:fs';
import { applyTheme } from '../../src/core/theme.js';

// jsdom has no matchMedia. theme.js reads `mql.matches` and caches the mql it
// first sees in module scope, so window.matchMedia must return ONE stable
// object for the whole suite — a fresh object per call would (a) break
// removeEventListener pairing and (b) let applyTheme keep reading a stale
// matches snapshot. Return the same instance; reset its state between tests.
const mql = {
  matches: true,
  listeners: new Set(),
  addEventListener(_t, fn) { this.listeners.add(fn); },
  removeEventListener(_t, fn) { this.listeners.delete(fn); },
};
window.matchMedia = () => mql;

function resetThemeState(initialMatches) {
  mql.matches = initialMatches;
  mql.listeners.clear();
  delete document.documentElement.dataset.theme;
  applyTheme('light'); // clears any stale systemMediaListener from a prior test
  mql.matches = initialMatches;
}

describe('applyTheme', () => {
  beforeEach(() => { document.body.innerHTML = ''; });

  it('applies light and dark directly', () => {
    resetThemeState(false);
    applyTheme('light');
    expect(document.documentElement.dataset.theme).toBe('light');
    if (document.body) expect(document.body.dataset.theme).toBe('light');
    applyTheme('dark');
    expect(document.documentElement.dataset.theme).toBe('dark');
  });

  it('resolves system from matchMedia and reacts to changes', () => {
    resetThemeState(true);
    applyTheme('system');
    expect(document.documentElement.dataset.theme).toBe('dark');
    mql.matches = false;
    mql.listeners.forEach((fn) => fn({ matches: false }));
    expect(document.documentElement.dataset.theme).toBe('light');
  });

  it('registers exactly one listener across repeated system selections', () => {
    resetThemeState(true);
    applyTheme('system');
    applyTheme('system');
    applyTheme('system');
    expect(mql.listeners.size).toBe(1);
  });

  it('removes the system listener when switching away', () => {
    resetThemeState(true);
    applyTheme('system');
    expect(mql.listeners.size).toBe(1);
    applyTheme('dark');
    expect(mql.listeners.size).toBe(0);
  });

  it('marks only the matching tile aria-pressed', () => {
    resetThemeState(false);
    document.body.innerHTML = `<div id="theme-tiles">
      <div class="tile" data-theme-val="light"></div>
      <div class="tile" data-theme-val="dark"></div></div>`;
    applyTheme('dark');
    const tiles = [...document.querySelectorAll('#theme-tiles .tile')];
    expect(tiles.map((t) => t.getAttribute('aria-pressed'))).toEqual(['false', 'true']);
  });
});

describe('the Interface size (R-18)', () => {
  // The clamp (0.8-2, NaN -> 1) moved to Rust's `main_zoom_factor`, tested in
  // window/tests.rs. The page itself no longer scales anything.
  it('is not a CSS variable the page sets', async () => {
    const theme = await import('../../src/core/theme.js');
    expect(theme.applyUiScale).toBeUndefined();
    const rust = readFileSync('src-tauri/src/window/mod.rs', 'utf8');
    expect(rust).toMatch(/ui_scale\.clamp\(0\.8, 2\.0\)/);
  });
});
