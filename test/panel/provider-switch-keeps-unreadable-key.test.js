import { describe, it, expect, beforeEach, vi } from 'vitest';

// H-14 through the panel (review R-01, 2026-10-16): a key this PC cannot open
// reaches the panel as "" (no key). Switching provider armed KEY_CLEAR anyway,
// so Save erased the sealed key the backend fix was keeping.

const DOM = `
  <select id="cfg-stt-provider"><option value="groq">Groq</option><option value="openai">OpenAI</option></select>
  <input id="cfg-stt-model" /><input id="cfg-stt-url" /><input id="cfg-stt-key" />
  <select id="cfg-text-provider"><option value="groq">Groq</option><option value="openai">OpenAI</option></select>
  <input id="cfg-text-model" /><input id="cfg-text-url" /><input id="cfg-text-key" />
  <div id="seg-spoken-lang"><button data-val="auto" aria-pressed="true"></button></div>
  <div id="savebar-voice"><span class="msg"></span><button class="btn-save"></button><button class="btn-discard"></button></div>
`;

describe('switching provider in the panel', () => {
  let settings;
  let saved;

  beforeEach(async () => {
    vi.resetModules();
    document.body.innerHTML = DOM;
    saved = [];
    window.__TAURI__ = {
      core: {
        invoke: async (cmd, args) => {
          if (cmd === 'update_config') {
            saved.push(args.patch ?? args.config ?? args);
            return {};
          }
          return {};
        },
      },
      event: { emit: async () => {}, listen: async () => () => {} },
    };
    settings = await import('../../src/panel/views/settings.js');
    const store = await import('../../src/core/store.js');
    settings.initSettings();
    const ai = (stt, text) => ({
      sttProvider: 'groq', sttApiKey: stt, sttBaseUrl: 'https://api.groq.com/openai/v1', sttModel: 'whisper-large-v3-turbo',
      textProvider: 'groq', textApiKey: text, textBaseUrl: 'https://api.groq.com/openai/v1', textModel: 'm',
    });
    store.setState({ config: { ai: ai('', settings.KEY_SENTINEL), voice: {} } });
    settings.populateVoiceFormValues();
  });

  const pick = (id, v) => {
    const s = document.getElementById(id);
    s.value = v;
    s.dispatchEvent(new Event('change'));
  };
  const lastAi = () => saved.at(-1)?.ai || {};

  it('does not clear a key the panel never saw (unreadable on this PC)', async () => {
    pick('cfg-stt-provider', 'openai');
    await settings.saveVoiceAiSettings();
    expect(saved).toHaveLength(1);
    expect(lastAi().sttApiKey).not.toBe(settings.KEY_CLEAR);
    expect(lastAi().sttApiKey).toBe('');
  });

  it('still clears a readable key, which belongs to the old provider', async () => {
    pick('cfg-text-provider', 'openai');
    await settings.saveVoiceAiSettings();
    expect(lastAi().textApiKey).toBe(settings.KEY_CLEAR);
  });

  // R-07: typing a character and deleting it re-armed the stored-key
  // sentinel, so Save carried the old provider's key to the new one.
  it('keeps the old key armed for clearing after type-then-delete (R-07)', async () => {
    pick('cfg-text-provider', 'openai');
    const input = document.getElementById('cfg-text-key');
    input.value = 'x';
    input.dispatchEvent(new Event('input'));
    input.value = '';
    input.dispatchEvent(new Event('input'));
    await settings.saveVoiceAiSettings();
    expect(lastAi().textApiKey).toBe(settings.KEY_CLEAR);
  });
});
