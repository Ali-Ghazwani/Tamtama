import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';
import { readModuleSource } from '../helpers/source.js';
import { widgetFile, widgetSource } from '../widget/widget-source.js';

const WIDGET_HTML = readFileSync('src/widget.html', 'utf8');
const WIDGET_JS = widgetSource();
const WIDGET_VIEW_JS = widgetFile('view.js');
const WIDGET_CSS = readFileSync('src/styles/widget.css', 'utf8');
const PAGES_CSS = readFileSync('src/styles/pages.css', 'utf8');
const BASE_CSS = readFileSync('src/styles/base.css', 'utf8');
const SHELL_CSS = readFileSync('src/styles/shell.css', 'utf8');
const CONTROLS_CSS = readFileSync('src/styles/controls.css', 'utf8');
const INDEX_HTML = readFileSync('src/index.html', 'utf8');
const SETTINGS_JS = readModuleSource('src/panel/views/settings.js');
const CONTEXT_MENU_JS = readFileSync('src/components/context-menu.js', 'utf8');
const MENU_JS = readFileSync('src/menu/menu.js', 'utf8');
const I18N_JS = readFileSync('src/i18n/dictionary.js', 'utf8');

describe('widget pill', () => {
  it('uses #i-list icon for structured mode button', () => {
    expect(WIDGET_HTML).toMatch(/id="btn-mode-struct"[^>]*>[\s\S]*?<use href="#i-list"/);
  });

  it('orders recording capsule elements as stop button, wave, then timer', () => {
    const stopIndex = WIDGET_HTML.indexOf('id="capsule-mic-btn"');
    const waveIndex = WIDGET_HTML.indexOf('id="capsule-wave"');
    const timerIndex = WIDGET_HTML.indexOf('id="capsule-timer"');

    expect(stopIndex).toBeGreaterThan(-1);
    expect(waveIndex).toBeGreaterThan(-1);
    expect(timerIndex).toBeGreaterThan(-1);
    expect(stopIndex).toBeLessThan(waveIndex);
    expect(waveIndex).toBeLessThan(timerIndex);
  });

  it('does not use dblclick for widget expansion in widget.js', () => {
    expect(WIDGET_JS).not.toContain('dblclick');
  });

  it('opens the ring on right-click or long-press, never on hover', () => {
    // the unpublished mic-ring design brief, steps 49-53: hover-dwell -- the old dock's opener,
    // and the reason it opened by accident -- is gone. Right-click and a
    // long-press are the only deliberate ways in.
    expect(WIDGET_JS).toContain('contextmenu');
    expect(WIDGET_JS).toContain('pointerType');
    expect(WIDGET_JS).toContain('450');
    expect(WIDGET_JS).toContain('pointerleave');
    expect(WIDGET_JS).not.toContain('pointerenter');
  });

  it('shows circle button during expanded state rather than hiding it', () => {
    expect(WIDGET_VIEW_JS).toMatch(/showExpandedState[\s\S]*?showIds:\s*\[[^\]]*'widget-circle-btn'/);
  });
});

describe('appearance savebar', () => {
  it('keeps appearance savebar visible by default in HTML without display:none', () => {
    expect(INDEX_HTML).not.toMatch(/id="savebar-appearance"[^>]*style="display:none"/);
  });

  it('persists voice.autoCopy and autostart in settings.js', () => {
    expect(SETTINGS_JS).toMatch(/voice:\s*\{[\s\S]*?autoCopy/);
  });

  it('does not call reload_windows or reloadWindows in frontend source', () => {
    expect(SETTINGS_JS).not.toContain('reloadWindows');
    expect(SETTINGS_JS).not.toContain('reload_windows');
  });
});

describe('context menus', () => {
  it('panel context menu contains test-connections and open-logs without quit', () => {
    expect(CONTEXT_MENU_JS).toMatch(/data-menu-action="test-connections"[\s\S]*?<use href="#i-refresh"/);
    expect(CONTEXT_MENU_JS).toContain('data-menu-action="open-logs"');
    expect(CONTEXT_MENU_JS).not.toMatch(/Menu 3: Control Panel[\s\S]*?data-menu-action="quit"/);
  });

  it('widget menu does not include the hardcoded version header', () => {
    expect(CONTEXT_MENU_JS).not.toContain('Tamtama · v1.0.0');
  });

  it('menu.js shows no shortcut badge for copy last result (L20: nothing implements one) and has the show widget toggle', () => {
    expect(MENU_JS).not.toContain('Ctrl+Shift+C');
    expect(MENU_JS).toContain('menu.showWidget');
  });
});

describe('tokens and rtl', () => {
  it('does not contain undefined --fs-base in pages.css', () => {
    expect(PAGES_CSS).not.toContain('--fs-base');
  });

  it('has spec padding 28px 18px on empty state in pages.css', () => {
    expect(PAGES_CSS).toMatch(/\.empty\s*\{\s*padding:\s*28px 18px;/);
  });

  it('includes prefers-reduced-motion media query in base.css', () => {
    expect(BASE_CSS).toContain('@media (prefers-reduced-motion: reduce)');
  });

  it('uses var(--accent-soft) for pressed state in widget.css', () => {
    expect(WIDGET_CSS).not.toContain('228, 164, 58');
    expect(WIDGET_CSS).toContain('var(--accent-soft)');
  });

  it('includes [dir="rtl"] rail border rule in shell.css', () => {
    expect(SHELL_CSS).toMatch(/\[dir="rtl"\]\s+\.rail/);
  });

  it('positions switch knob origin on start using CSS logical properties', () => {
    expect(CONTROLS_CSS).toMatch(/\.switch::after\s*\{[^}]*inset-inline-start:\s*3px/);
  });

  it('defines distinct active badge on theme tiles using CSS logical properties', () => {
    expect(CONTROLS_CSS).toMatch(/\.tile\[aria-pressed="true"\]::after/);
    expect(CONTROLS_CSS).toMatch(/\.tile\[aria-pressed="true"\]::after\s*\{[^}]*inset-inline-end:\s*6px/);
  });
});

describe('titlebar controls', () => {
  it('includes the rail-footer theme toggle, and no dead locale toggle', () => {
    expect(INDEX_HTML).toContain('id="rail-theme-toggle"');
    // The locale toggle was display:none yet still wired to a live handler; the
    // real language switch is the AR/EN pair in the rail actions.
    expect(INDEX_HTML).not.toContain('id="rail-locale-toggle"');
    expect(INDEX_HTML).toContain('id="btn-lang-ar"');
    expect(INDEX_HTML).toContain('id="btn-lang-en"');
    // The footer controls carry .rail-ctl; the exact class list varies
    // (icon-only theme toggle), so match the token, not a full class attribute.
    expect(INDEX_HTML).toMatch(/class="rail-ctl[ "]/);
    expect(INDEX_HTML).toMatch(/id="i-moon"/);
    expect(INDEX_HTML).toMatch(/id="i-sun"/);
    expect(SHELL_CSS).toContain('.rail-ctl');
    expect(SHELL_CSS).toContain('.rail-actions');
  });
});

describe('connection pills', () => {
  it('uses i18n keys for stt and text connection pills in index.html', () => {
    expect(INDEX_HTML).toMatch(/id="stt-conn-pill"[\s\S]*?data-i18n="(dash\.connected|set\.(notConfigured|configured))"/);
    expect(INDEX_HTML).toMatch(/id="text-conn-pill"[\s\S]*?data-i18n="(dash\.connected|set\.(notConfigured|configured))"/);
  });

  it('defines dash.connected translation key in the i18n dictionary', () => {
    expect(I18N_JS).toContain("'dash.connected'");
  });
});

describe('recents list synchronization', () => {
  it('defines tamtama://transcription-completed listener in main.js that refetches, never persists', () => {
    const mainJs = readFileSync('src/panel/main.js', 'utf8');
    expect(mainJs).toContain('tamtama://transcription-completed');
    expect(mainJs).not.toContain('addRecentDictation');
    const listener = mainJs.slice(mainJs.indexOf("'tamtama://transcription-completed'"));
    const body = listener.slice(0, listener.indexOf('});'));
    expect(body).toContain('api.config()');
    expect(body).toContain('applyRecentsFromConfig');
    expect(body).not.toMatch(/saveConfig/);
  });
});

describe('product UI branding', () => {
  it('does not expose internal framework names in product chrome or About panel', () => {
    expect(INDEX_HTML).not.toContain('v1.0.0 · Tauri');
    expect(INDEX_HTML).not.toContain('Tauri 2 · Rust · WebView2');
    expect(INDEX_HTML).toContain('Windows desktop');
  });
});
