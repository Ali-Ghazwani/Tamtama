import { describe, it, expect, vi, beforeEach } from 'vitest';
import { readFileSync } from 'node:fs';
import { readRustSource } from '../helpers/source.js';

// F-68: Ctrl + Alt + Space is owned by other desktop apps on many machines,
// so push-to-talk was dead on first run. The default is now Win + Alt + Space,
// and when the default in use is taken the backend moves to the next free
// default; the control panel says so once.

let status;

function installTauri() {
  window.__TAURI__ = {
    core: {
      invoke: async (cmd) => (cmd === 'voice_status' ? status : {}),
    },
    event: { listen: async () => () => {}, emit: async () => {} },
  };
}

function mountRail() {
  document.body.innerHTML = `
    <div id="toast-stack"></div>
    <div class="status-line" id="rail-status">
      <span class="led" id="rail-status-led"></span>
      <span id="rail-status-text"></span>
      <button id="rail-shortcut-change" style="display:none"></button>
    </div>`;
}

describe('default push-to-talk shortcut', () => {
  beforeEach(() => {
    vi.resetModules();
    installTauri();
    mountRail();
  });

  it('is Win + Alt + Space in the frontend, the markup and the backend', async () => {
    const { DEFAULT_HOTKEY } = await import('../../src/core/defaults.js');
    expect(DEFAULT_HOTKEY).toBe('Win + Alt + Space');
    expect(readFileSync('src/index.html', 'utf8')).toContain('id="voice-hotkey-display">Win + Alt + Space<');
    expect(readRustSource('src-tauri/src/config.rs')).toContain(
      'pub const DEFAULT_HOTKEY: &str = "Win + Alt + Space";',
    );
    expect(readFileSync('src/panel/views/settings.js', 'utf8')).not.toContain("'Ctrl + Alt + Space'");
  });

  it('tells the user once when a taken default was replaced', async () => {
    const { setLocale } = await import('../../src/i18n/index.js');
    setLocale('en');
    status = { hotkeyOk: true, hotkeyReplacedFrom: 'Ctrl + Alt + Space', hotkey: 'Win + Alt + Space' };
    const { refreshHotkeyHealth } = await import('../../src/panel/views/settings.js');
    await refreshHotkeyHealth();
    await refreshHotkeyHealth();
    const toasts = document.querySelectorAll('#toast-stack .toast');
    expect(toasts).toHaveLength(1);
    expect(toasts[0].textContent).toContain('Ctrl + Alt + Space is taken by another app');
    expect(toasts[0].textContent).toContain('Win + Alt + Space');
    expect(document.getElementById('rail-status-text').dataset.i18n).toBe('dash.shortcutActive');
  });

  it('says nothing when the shortcut was not replaced', async () => {
    status = { hotkeyOk: true, hotkeyReplacedFrom: null, hotkey: 'Win + Alt + Space' };
    const { refreshHotkeyHealth } = await import('../../src/panel/views/settings.js');
    await refreshHotkeyHealth();
    expect(document.querySelectorAll('#toast-stack .toast')).toHaveLength(0);
  });

  it('has the notice in Arabic and English', async () => {
    const { DICTIONARY } = await import('../../src/i18n/dictionary.js');
    for (const locale of ['ar', 'en']) {
      expect(DICTIONARY[locale]['dash.shortcutReplaced']).toMatch(/\{from\}[\s\S]*\{to\}/);
    }
  });
});
