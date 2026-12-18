import { readFileSync } from 'node:fs';
import { describe, it, expect } from 'vitest';
import { applyWidgetVisibility } from '../../src/panel/views/settings.js';

// Showing or hiding the widget from any window (tray menu, panel switch,
// reset position) is announced on tamtama://widget-visibility, and the panel
// and the tray menu follow it (review R-10).
const MOD_RS = readFileSync('src-tauri/src/window/mod.rs', 'utf8');
const MAIN_JS = readFileSync('src/panel/main.js', 'utf8');
const MENU_JS = readFileSync('src/menu/menu.js', 'utf8');

function fnBody(src, signature) {
  const start = src.indexOf(signature);
  expect(start, signature).toBeGreaterThan(-1);
  return src.slice(start, src.indexOf('\n}\n', start));
}

describe('widget visibility reaches every window', () => {
  it('the backend announces every show and hide', () => {
    expect(fnBody(MOD_RS, 'fn announce_widget_visibility')).toContain('"tamtama://widget-visibility"');
    expect(fnBody(MOD_RS, 'pub fn show_widget')).toContain('announce_widget_visibility(&app, true)');
    expect(fnBody(MOD_RS, 'pub fn hide_widget')).toContain('announce_widget_visibility(&app, false)');
  });

  it('the panel and the tray menu listen for it', () => {
    expect(MAIN_JS).toMatch(/listen\('tamtama:\/\/widget-visibility'[\s\S]{0,200}applyWidgetVisibility\(visible\)/);
    expect(MENU_JS).toMatch(/listen\('tamtama:\/\/widget-visibility'[\s\S]{0,200}menuState\.isWidgetHidden = !visible/);
  });

  it('the panel moves both widget switches', () => {
    document.body.innerHTML = `
      <button id="sw-show-widget" aria-checked="true"></button>
      <button id="sw-overview-widget" aria-checked="true"></button>
    `;
    applyWidgetVisibility(false);
    expect(document.getElementById('sw-show-widget').getAttribute('aria-checked')).toBe('false');
    expect(document.getElementById('sw-overview-widget').getAttribute('aria-checked')).toBe('false');
    applyWidgetVisibility(true);
    expect(document.getElementById('sw-show-widget').getAttribute('aria-checked')).toBe('true');
  });
});
