import { readFileSync } from 'node:fs';
import { describe, it, expect, vi, afterEach } from 'vitest';
import { STT_PRESETS, TEXT_PRESETS } from '../../src/core/providers.js';
import { DICTIONARY } from '../../src/i18n/dictionary.js';

// "Get an API key": a new user had no pointer to where a key comes from. The
// link names the provider only; the backend owns the URL table.
const RUST = readFileSync('src-tauri/src/config/urls.rs', 'utf8');
const URL_TABLE = RUST.slice(RUST.indexOf('fn key_page_url'), RUST.indexOf('RELEASES_URL'));

describe('Get an API key link', () => {
  afterEach(() => {
    delete window.__TAURI__;
    vi.resetModules();
  });

  it('has a key page for every preset provider except Custom', () => {
    const ids = new Set([...STT_PRESETS, ...TEXT_PRESETS].map((p) => p.id).filter((id) => id !== 'custom'));
    for (const id of ids) {
      expect(URL_TABLE, id).toMatch(new RegExp(`"${id}"[^=]*=> "https://`));
    }
    expect(URL_TABLE).not.toContain('"custom"');
  });

  it('is labelled in both languages and present under both key fields', () => {
    expect(DICTIONARY.en['set.getKey']).toBe('Get an API key');
    expect(DICTIONARY.ar['set.getKey']).toBeTruthy();
    const html = readFileSync('src/index.html', 'utf8');
    expect(html).toContain('id="btn-stt-key-page"');
    expect(html).toContain('id="btn-text-key-page"');
  });

  it('hides for Custom and opens the picked provider page', async () => {
    const calls = [];
    window.__TAURI__ = {
      core: { invoke: async (cmd, args) => { calls.push({ cmd, args }); return null; } },
      event: { listen: async () => () => {} },
    };
    document.body.innerHTML = `
      <select id="cfg-stt-provider">
        <option value="groq">Groq</option>
        <option value="custom">Custom</option>
      </select>
      <input id="cfg-stt-url" /><input id="cfg-stt-model" /><input id="cfg-stt-key" />
      <button id="btn-stt-key-page"></button>
      <select id="cfg-text-provider">
        <option value="deepseek">DeepSeek</option>
        <option value="custom">Custom</option>
      </select>
      <input id="cfg-text-url" /><input id="cfg-text-model" /><input id="cfg-text-key" />
      <button id="btn-text-key-page"></button>
      <div id="seg-spoken-lang"><button data-val="auto" aria-pressed="true"></button></div>
    `;
    const { initSettings } = await import('../../src/panel/views/settings.js');
    initSettings();
    const pick = (id, v) => {
      const select = document.getElementById(id);
      select.value = v;
      select.dispatchEvent(new Event('change'));
    };
    const stt = document.getElementById('btn-stt-key-page');
    const text = document.getElementById('btn-text-key-page');

    pick('cfg-stt-provider', 'custom');
    pick('cfg-text-provider', 'custom');
    expect(stt.hidden).toBe(true);
    expect(text.hidden).toBe(true);

    pick('cfg-stt-provider', 'groq');
    pick('cfg-text-provider', 'deepseek');
    expect(stt.hidden).toBe(false);
    expect(text.hidden).toBe(false);

    calls.length = 0;
    stt.click();
    text.click();
    await vi.waitFor(() => expect(calls.filter((c) => c.cmd === 'open_key_page')).toHaveLength(2));
    expect(calls.filter((c) => c.cmd === 'open_key_page').map((c) => c.args)).toEqual([
      { provider: 'groq' },
      { provider: 'deepseek' },
    ]);
  });
});
