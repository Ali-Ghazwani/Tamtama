import { readFileSync } from 'node:fs';
import { describe, it, expect } from 'vitest';
import { STT_PRESETS, TEXT_PRESETS } from '../../src/core/providers.js';
import { APP_DEFAULT_TEXT_MODEL } from '../../src/core/defaults.js';
import { readRustSource } from '../helpers/source.js';

const allTextEntries = [
  ...TEXT_PRESETS.map((p) => ({ id: p.id, ...p })),
];

describe('provider presets', () => {
  // The Groq text preset shipped llama-3.3-70b-versatile, which Groq deprecated
  // on 2026-08-16 naming gpt-oss-120b as the replacement. Selecting Groq -- the
  // default provider -- overwrote the app default with the deprecated id.
  it.each(
    allTextEntries.filter((e) => e.provider === 'groq' || e.id === 'groq')
  )('$id uses the app default text model', (entry) => {
    expect(entry.model).toBe(APP_DEFAULT_TEXT_MODEL);
  });

  // DeepSeek dropped the /v1 segment from its documented base URL and retired
  // deepseek-chat on 2026-07-24. The stale pair produced a routing 404, which
  // the app surfaced only as "The AI provider returned HTTP 404."
  it('points DeepSeek at its documented base URL and a current model', () => {
    const ds = TEXT_PRESETS.find((p) => p.id === 'deepseek');
    expect(ds.baseUrl).toBe('https://api.deepseek.com');
    expect(ds.baseUrl).not.toMatch(/\/v1$/);
    expect(ds.model).not.toBe('deepseek-chat');
    expect(ds.model).not.toBe('deepseek-reasoner');
  });

  it('never lists a text-only provider as a speech source', () => {
    // DeepSeek has no /audio/transcriptions route, so an STT base URL pointing
    // there is a guaranteed 404.
    expect(STT_PRESETS.map((p) => p.id)).not.toContain('deepseek');
  });

  it('gives every non-custom preset a base URL and a model', () => {
    for (const preset of [...STT_PRESETS, ...TEXT_PRESETS]) {
      if (preset.id === 'custom') continue;
      expect(preset.baseUrl, `${preset.id} baseUrl`).toBeTruthy();
      expect(preset.model, `${preset.id} model`).toBeTruthy();
      expect(preset.baseUrl, `${preset.id} baseUrl trailing slash`).not.toMatch(/\/$/);
    }
  });

  it('offers Arabic and English for Cohere, which detects neither, and no Auto', async () => {
    const { sttProviderSpokenLanguages, sttProviderAllowsAutoLanguage } = await import('../../src/core/providers.js');
    expect(sttProviderSpokenLanguages('cohere')).toEqual(['ar', 'en']);
    expect(sttProviderAllowsAutoLanguage('cohere')).toBe(false);
    // Every other provider accepts both languages; Deepgram alone also refuses Auto (V1).
    for (const id of ['groq', 'openai', 'soniox', 'deepgram', 'openai-realtime', 'custom']) {
      expect(sttProviderSpokenLanguages(id), id).toBeNull();
    }
    expect(sttProviderAllowsAutoLanguage('groq')).toBe(true);
    expect(sttProviderAllowsAutoLanguage('deepgram')).toBe(false);
    // Speechmatics real-time has no detection; the other two detect it.
    expect(sttProviderAllowsAutoLanguage('speechmatics')).toBe(false);
    expect(sttProviderAllowsAutoLanguage('elevenlabs')).toBe(true);
    expect(sttProviderAllowsAutoLanguage('assemblyai')).toBe(true);
  });

  it('marks soniox, deepgram, and openai-realtime presets with streaming: true and supportsStreaming helper returns true', async () => {
    const { sttProviderSupportsStreaming } = await import('../../src/core/providers.js');
    const soniox = STT_PRESETS.find((p) => p.id === 'soniox');
    expect(soniox).toBeDefined();
    expect(soniox.streaming).toBe(true);
    expect(soniox.model).toBe('stt-rt-v5');
    const deepgram = STT_PRESETS.find((p) => p.id === 'deepgram');
    expect(deepgram).toBeDefined();
    expect(deepgram.streaming).toBe(true);
    expect(deepgram.model).toBe('nova-3');
    const openAiRt = STT_PRESETS.find((p) => p.id === 'openai-realtime');
    expect(openAiRt).toBeDefined();
    expect(openAiRt.streaming).toBe(true);
    expect(openAiRt.model).toBe('gpt-live-transcribe');
    expect(sttProviderSupportsStreaming('soniox')).toBe(true);
    expect(sttProviderSupportsStreaming('deepgram')).toBe(true);
    expect(sttProviderSupportsStreaming('openai-realtime')).toBe(true);
    for (const [id, model] of [
      ['elevenlabs', 'scribe_v2_realtime'],
      ['assemblyai', 'universal-3-6-pro'],
      ['speechmatics', 'enhanced'],
    ]) {
      const preset = STT_PRESETS.find((p) => p.id === id);
      expect(preset?.streaming, id).toBe(true);
      expect(preset.model, id).toBe(model);
      expect(preset.baseUrl, id).toMatch(/^wss:\/\//);
      expect(sttProviderSupportsStreaming(id), id).toBe(true);
    }
    expect(sttProviderSupportsStreaming('groq')).toBe(false);
    expect(sttProviderSupportsStreaming('openai')).toBe(false);
    expect(sttProviderSupportsStreaming('custom')).toBe(false);
    expect(sttProviderSupportsStreaming(undefined)).toBe(false);
  });
});

describe('STT provider dropdown matches the preset list', () => {
  // The settings page's provider <select> is hand-written in index.html; a
  // preset without a dropdown option silently misrenders the saved provider
  // and the next save corrupts the config (the Soniox 0.0.2 incident).
  it('has a dropdown option for every STT preset (and vice versa)', () => {
    const html = readFileSync('src/index.html', 'utf8');
    const at = html.indexOf('id="cfg-stt-provider"');
    const select = html.slice(at, html.indexOf('</select>', at));
    const optionIds = [...select.matchAll(/<option value="([^"]+)"/g)].map((m) => m[1]);
    const presetIds = STT_PRESETS.map((preset) => preset.id);
    for (const id of presetIds) {
      expect(optionIds, `dropdown lacks preset "${id}"`).toContain(id);
    }
    for (const id of optionIds) {
      expect(presetIds, `dropdown option "${id}" has no preset`).toContain(id);
    }
  });
});

describe('text provider dropdown matches the preset list', () => {
  it('has a dropdown option for every text preset (and vice versa)', () => {
    const html = readFileSync('src/index.html', 'utf8');
    const at = html.indexOf('id="cfg-text-provider"');
    const select = html.slice(at, html.indexOf('</select>', at));
    const optionIds = [...select.matchAll(/<option value="([^"]+)"/g)].map((m) => m[1]);
    const presetIds = TEXT_PRESETS.map((preset) => preset.id);
    expect([...optionIds].sort()).toEqual([...presetIds].sort());
  });
});

describe('every preset host is a known provider host', () => {
  // A preset whose host is missing from KNOWN_PROVIDER_HOSTS (config.rs) asks
  // the user to confirm the app's own default endpoint on the first save.
  const rust = readRustSource('src-tauri/src/config.rs');
  const block = rust.slice(rust.indexOf('pub const KNOWN_PROVIDER_HOSTS'));
  const known = [...block.slice(0, block.indexOf('];')).matchAll(/"([^"]+)"/g)].map((m) => m[1]);

  // Each case is named by where the preset lives as well as its URL: several
  // presets share a base URL, and identical test names hide which one failed.
  const presets = [
    ...STT_PRESETS.map((p) => [`stt/${p.id}`, p]),
    ...TEXT_PRESETS.map((p) => [`text/${p.id}`, p]),
  ]
    // Ollama runs on this machine and takes no key, so nothing is confirmed.
    .filter(([, p]) => p?.baseUrl && new URL(p.baseUrl).hostname !== 'localhost');

  it.each(presets.map(([name, p]) => [name, p.baseUrl]))('%s %s', (_name, baseUrl) => {
    expect(known).toContain(new URL(baseUrl).hostname);
  });

  it('ships no Together preset (removed 2026-10-16)', () => {
    const all = [...STT_PRESETS, ...TEXT_PRESETS];
    expect(all.map((p) => p.id)).not.toContain('together');
    expect(known).not.toContain('api.together.xyz');
  });
});

describe('DeepSeek preset', () => {
  // api-docs.deepseek.com (checked 2026-10-16): `deepseek-flash` is the model
  // name; `deepseek-v4-flash` is a retired id DeepSeek still routes for now.
  it('uses the current model name', () => {
    const preset = TEXT_PRESETS.find((p) => p.id === 'deepseek');
    expect(preset.model).toBe('deepseek-flash');
  });
});
