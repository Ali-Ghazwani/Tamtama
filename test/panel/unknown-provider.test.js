import { describe, it, expect, beforeEach, vi } from 'vitest';

// A saved provider id with no dropdown option (Together, removed
// 2026-10-16) left the <select> blank, and the next save wrote 'groq'
// together with the old URL, model and key. An unknown id is shown as
// Custom, so the saved endpoint is kept as it is.
const VOICE_DOM = `
  <select id="cfg-stt-provider"><option value="groq">Groq</option><option value="custom">Custom</option></select>
  <input id="cfg-stt-model" value="">
  <input id="cfg-stt-url" value="">
  <input id="cfg-stt-key" value="">
  <select id="cfg-text-provider"><option value="groq">Groq</option><option value="custom">Custom</option></select>
  <input id="cfg-text-model" value="">
  <input id="cfg-text-url" value="">
  <input id="cfg-text-key" value="">
  <div class="seg" id="seg-spoken-lang"><button data-val="auto" aria-pressed="true">Auto</button></div>
  <div class="seg" id="seg-default-mode"><button data-val="raw" aria-pressed="true">As-is</button></div>
  <div class="seg" id="seg-record-mode"><button data-val="hold" aria-pressed="true">Hold</button></div>
  <div id="voice-hotkey-display">Ctrl + Alt + Space</div>
  <textarea id="cfg-stt-vocabulary"></textarea>
  <div id="savebar-voice"><button class="btn-save"></button><button class="btn-discard"></button></div>
  <div id="toast-stack"></div>
`;

describe('a saved provider id the app no longer offers', () => {
  let settings;
  let store;
  let invoked;

  beforeEach(async () => {
    vi.resetModules();
    settings = await import('../../src/panel/views/settings.js');
    store = await import('../../src/core/store.js');
    document.body.innerHTML = VOICE_DOM;
    invoked = [];
    window.__TAURI__ = {
      core: {
        invoke: async (cmd, args) => {
          invoked.push({ cmd, args });
          if (cmd === 'get_config') return store.getState().config || {};
          return {};
        },
      },
      event: { emit: async () => {}, listen: async () => () => {} },
    };
    store.setState({
      config: {
        ai: {
          sttProvider: 'together',
          sttBaseUrl: 'https://api.together.xyz/v1',
          sttModel: 'openai/whisper-large-v3',
          textProvider: 'together',
          textBaseUrl: 'https://api.together.xyz/v1',
          textModel: 'some-model',
        },
        voice: {},
      },
    });
  });

  const lastPatch = () => invoked.filter((c) => c.cmd === 'update_config').at(-1)?.args?.patch;

  it('is shown as Custom with its endpoint kept', () => {
    settings.populateVoiceFormValues();
    expect(document.getElementById('cfg-stt-provider').value).toBe('custom');
    expect(document.getElementById('cfg-text-provider').value).toBe('custom');
    expect(document.getElementById('cfg-stt-url').value).toBe('https://api.together.xyz/v1');
    expect(document.getElementById('cfg-text-model').value).toBe('some-model');
  });

  it('a save never rewrites it as Groq', async () => {
    settings.populateVoiceFormValues();
    await settings.saveVoiceAiSettings();
    const patch = lastPatch();
    expect(patch.ai.sttProvider).toBe('custom');
    expect(patch.ai.textProvider).toBe('custom');
    expect(patch.ai.sttBaseUrl).toBe('https://api.together.xyz/v1');
  });
});
