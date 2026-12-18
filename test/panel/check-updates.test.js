import { readFileSync } from 'node:fs';
import { describe, it, expect, vi, afterEach } from 'vitest';
import { DICTIONARY } from '../../src/i18n/dictionary.js';

// "Check for updates": the app keeps its no-network promise, so the button
// only asks the backend to open the fixed releases page in the browser.
describe('Check for updates button', () => {
  afterEach(() => {
    delete window.__TAURI__;
    vi.resetModules();
  });

  it('is in About and labelled in both languages', () => {
    const html = readFileSync('src/index.html', 'utf8');
    expect(html).toContain('id="btn-check-updates"');
    for (const key of ['dash.updates', 'dash.updatesHelp', 'dash.checkUpdates']) {
      expect(DICTIONARY.en[key], key).toBeTruthy();
      expect(DICTIONARY.ar[key], key).toBeTruthy();
    }
    expect(DICTIONARY.en['dash.checkUpdates']).toBe('Check for updates');
  });

  it('opens the releases page through the backend with no URL from the webview', async () => {
    const calls = [];
    window.__TAURI__ = {
      core: { invoke: async (cmd, args) => { calls.push({ cmd, args }); return null; } },
      event: { listen: async () => () => {} },
    };
    document.body.innerHTML = `
      <select id="cfg-stt-provider"><option value="groq">Groq</option></select>
      <input id="cfg-stt-url" /><input id="cfg-stt-model" /><input id="cfg-stt-key" />
      <select id="cfg-text-provider"><option value="groq">Groq</option></select>
      <input id="cfg-text-url" /><input id="cfg-text-model" /><input id="cfg-text-key" />
      <div id="seg-spoken-lang"><button data-val="auto" aria-pressed="true"></button></div>
      <button id="btn-check-updates"></button>
    `;
    const { initSettings } = await import('../../src/panel/views/settings.js');
    initSettings();
    calls.length = 0;
    document.getElementById('btn-check-updates').click();
    await vi.waitFor(() => expect(calls.some((c) => c.cmd === 'open_releases_page')).toBe(true));
    const call = calls.find((c) => c.cmd === 'open_releases_page');
    expect(call.args ?? {}).toEqual({});
  });
});
