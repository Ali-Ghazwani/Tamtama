import { describe, it, expect, beforeEach, vi } from 'vitest';

// Review P-07: switching away from the saved provider and back restored its
// key but reset the URL and model to the preset, so a saved Custom endpoint
// came back empty and a saved model was replaced by the preset's.

const DOM = `
  <select id="cfg-stt-provider"><option value="groq">Groq</option><option value="openai">OpenAI</option><option value="custom">Custom</option></select>
  <input id="cfg-stt-model" /><input id="cfg-stt-url" /><input id="cfg-stt-key" />
  <select id="cfg-text-provider"><option value="groq">Groq</option><option value="openai">OpenAI</option><option value="custom">Custom</option></select>
  <input id="cfg-text-model" /><input id="cfg-text-url" /><input id="cfg-text-key" />
  <div id="seg-spoken-lang"><button data-val="auto" aria-pressed="true"></button></div>
  <div id="savebar-voice"><span class="msg"></span><button class="btn-save"></button><button class="btn-discard"></button></div>
`;

describe('going back to the saved provider', () => {
  let settings;

  beforeEach(async () => {
    vi.resetModules();
    document.body.innerHTML = DOM;
    window.__TAURI__ = {
      core: { invoke: async () => ({}) },
      event: { emit: async () => {}, listen: async () => () => {} },
    };
    settings = await import('../../src/panel/views/settings.js');
    const store = await import('../../src/core/store.js');
    settings.initSettings();
    store.setState({
      config: {
        ai: {
          sttProvider: 'together', sttBaseUrl: 'https://api.together.xyz/v1', sttModel: 'openai/whisper-large-v3',
          textProvider: 'groq', textBaseUrl: 'https://api.groq.com/openai/v1', textModel: 'my-chosen-model',
        },
        voice: {},
      },
    });
    settings.populateVoiceFormValues();
  });

  const pick = (id, v) => {
    const s = document.getElementById(id);
    s.value = v;
    s.dispatchEvent(new Event('change'));
  };
  const val = (id) => document.getElementById(id).value;

  it('restores a saved Custom endpoint', () => {
    pick('cfg-stt-provider', 'groq');
    expect(val('cfg-stt-url')).toContain('groq');
    pick('cfg-stt-provider', 'custom');
    expect(val('cfg-stt-url')).toBe('https://api.together.xyz/v1');
    expect(val('cfg-stt-model')).toBe('openai/whisper-large-v3');
  });

  it('restores the saved model of a preset provider', () => {
    pick('cfg-text-provider', 'openai');
    pick('cfg-text-provider', 'groq');
    expect(val('cfg-text-url')).toBe('https://api.groq.com/openai/v1');
    expect(val('cfg-text-model')).toBe('my-chosen-model');
  });

  // F19: Custom's empty preset clears the fields when Custom is not the saved
  // provider, so a previous provider's URL and model are never saved under it.
  it('Custom that was not saved starts empty', () => {
    pick('cfg-text-provider', 'custom');
    expect(val('cfg-text-url')).toBe('');
    expect(val('cfg-text-model')).toBe('');
  });

  it('a provider that was not saved still gets its preset', () => {
    pick('cfg-text-provider', 'openai');
    expect(val('cfg-text-url')).toBe('https://api.openai.com/v1');
    pick('cfg-stt-provider', 'groq');
    pick('cfg-stt-provider', 'openai');
    expect(val('cfg-stt-url')).toBe('https://api.openai.com/v1');
  });
});
