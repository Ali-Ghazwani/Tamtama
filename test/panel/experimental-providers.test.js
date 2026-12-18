import { readFileSync } from 'node:fs';
import { describe, it, expect } from 'vitest';
import { STT_PRESETS, sttProviderIsExperimental } from '../../src/core/providers.js';
import { DICTIONARY } from '../../src/i18n/dictionary.js';

// H-12 (hostile audit 2026-10-15): only Groq and Soniox are run against the
// live service before a release. The picker labels every other preset
// experimental and says so under the select while one is picked (Custom is the
// user's own server, so it carries no label).
const EXPERIMENTAL = [
  'openai', 'openrouter', 'mistral', 'cohere', 'deepgram',
  'openai-realtime', 'elevenlabs', 'assemblyai', 'speechmatics',
];
const OPTION_KEYS = {
  openai: 'set.providerOpenai',
  openrouter: 'set.providerOpenrouter',
  mistral: 'set.providerMistral',
  cohere: 'set.providerCohere',
  deepgram: 'set.providerDeepgram',
  'openai-realtime': 'set.providerOpenaiRealtime',
  elevenlabs: 'set.providerElevenlabs',
  assemblyai: 'set.providerAssemblyai',
  speechmatics: 'set.providerSpeechmatics',
};

describe('experimental speech providers (H-12)', () => {
  it('marks every preset but Groq, Soniox and Custom', () => {
    const marked = STT_PRESETS.filter((p) => sttProviderIsExperimental(p.id)).map((p) => p.id);
    expect(marked.sort()).toEqual([...EXPERIMENTAL].sort());
    expect(sttProviderIsExperimental('groq')).toBe(false);
    expect(sttProviderIsExperimental('soniox')).toBe(false);
    expect(sttProviderIsExperimental('custom')).toBe(false);
    expect(sttProviderIsExperimental(undefined)).toBe(false);
  });

  it('labels each option in both languages', () => {
    const html = readFileSync('src/index.html', 'utf8');
    for (const id of EXPERIMENTAL) {
      const key = OPTION_KEYS[id];
      expect(html, id).toContain(`<option value="${id}" data-i18n="${key}">`);
      const label = STT_PRESETS.find((p) => p.id === id).label;
      expect(DICTIONARY.en[key]).toBe(`${label} (experimental)`);
      expect(DICTIONARY.ar[key]).toBe(`${label} (تجريبي)`);
    }
    expect(DICTIONARY.en['set.experimentalProviderNote']).toBeTruthy();
    expect(DICTIONARY.ar['set.experimentalProviderNote']).toBeTruthy();
  });

  it('shows the note only while an experimental provider is picked', async () => {
    document.body.innerHTML = `
      <select id="cfg-stt-provider">
        <option value="groq">Groq</option>
        <option value="soniox">Soniox</option>
        <option value="elevenlabs">ElevenLabs</option>
        <option value="openai-realtime">OpenAI Realtime</option>
      </select>
      <div id="stt-experimental-note" hidden></div>
      <input id="cfg-stt-url" /><input id="cfg-stt-model" /><input id="cfg-stt-key" />
      <div id="seg-spoken-lang"><button data-val="auto" aria-pressed="true"></button></div>
    `;
    const { initSettings } = await import('../../src/panel/views/settings.js');
    initSettings();
    const select = document.getElementById('cfg-stt-provider');
    const note = document.getElementById('stt-experimental-note');
    const pick = (v) => { select.value = v; select.dispatchEvent(new Event('change')); };

    pick('elevenlabs');
    expect(note.hidden).toBe(false);
    pick('soniox');
    expect(note.hidden).toBe(true);
    pick('openai-realtime');
    expect(note.hidden).toBe(false);
    pick('groq');
    expect(note.hidden).toBe(true);
  });

  it('labels every experimental option on the real page', () => {
    const html = readFileSync('src/index.html', 'utf8');
    const stt = html.slice(html.indexOf('<select id="cfg-stt-provider">'));
    for (const p of STT_PRESETS) {
      const option = stt.match(new RegExp(`<option value="${p.id}"[^>]*>([^<]*)</option>`))[1];
      expect(option.endsWith('(experimental)'), p.id).toBe(sttProviderIsExperimental(p.id));
    }
  });
});
