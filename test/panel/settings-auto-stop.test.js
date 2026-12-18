import { describe, it, expect, beforeEach, vi, afterEach } from 'vitest';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';

const VOICE_DOM = `
  <select id="cfg-stt-provider"><option value="groq">Groq</option></select>
  <input id="cfg-stt-model" value="">
  <input id="cfg-stt-url" value="https://api.groq.com/openai/v1">
  <input id="cfg-stt-key" value="">
  <select id="cfg-text-provider"><option value="groq">Groq</option></select>
  <input id="cfg-text-model" value="">
  <input id="cfg-text-url" value="https://api.groq.com/openai/v1">
  <input id="cfg-text-key" value="">
  <div class="seg" id="seg-spoken-lang"><button data-val="auto" aria-pressed="true">Auto</button></div>
  <div class="seg" id="seg-default-mode"><button data-val="raw" aria-pressed="true">As-is</button></div>
  <div class="seg" id="seg-record-mode"><button data-val="hold" aria-pressed="true">Hold</button></div>
  <div id="voice-hotkey-display">Ctrl + Alt + Space</div>
  <input type="number" id="cfg-auto-stop-seconds" value="5">
  <button id="sw-auto-stop" role="switch" aria-checked="true"></button>
  <div class="row" id="row-stt-endpoint-profile">
    <div class="seg" id="seg-stt-endpoint-profile">
      <button type="button" data-val="dictation" aria-pressed="true">Dictation</button>
      <button type="button" data-val="live" aria-pressed="false">Live</button>
    </div>
  </div>
  <div id="savebar-voice"><button class="btn-save"></button><button class="btn-discard"></button></div>
  <div id="toast-stack"></div>
`;

let settings;
let store;
let invoked;

function setTauri() {
  invoked = [];
  globalThis.window = globalThis.window || {};
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        invoked.push({ cmd, args });
        if (cmd === 'get_config') return store.getState().config || {};
        return {};
      },
    },
    event: { emit: async () => {} },
  };
}

beforeEach(async () => {
  vi.resetModules();
  settings = await import('../../src/panel/views/settings.js');
  store = await import('../../src/core/store.js');
  document.body.innerHTML = VOICE_DOM;
  setTauri();
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe('silence auto-stop settings', () => {
  it('populateVoiceFormValues renders the toggle and seconds from config', () => {
    store.setState({ config: { voice: { autoStopEnabled: false, autoStopSeconds: 8 } } });
    settings.populateVoiceFormValues();
    expect(document.getElementById('sw-auto-stop').getAttribute('aria-checked')).toBe('false');
    expect(document.getElementById('cfg-auto-stop-seconds').value).toBe('8');
  });

  it('an empty config keeps the toggle on and the seconds at the 5 s default', () => {
    store.setState({ config: { voice: {} } });
    settings.populateVoiceFormValues();
    // autoStopEnabled defaults to true and autoStopSeconds to 5 when absent.
    expect(document.getElementById('sw-auto-stop').getAttribute('aria-checked')).toBe('true');
    expect(document.getElementById('cfg-auto-stop-seconds').value).toBe('5');
  });

  it('out-of-range stored values are clamped at populate time', () => {
    store.setState({ config: { voice: { autoStopSeconds: 2 } } });
    settings.populateVoiceFormValues();
    expect(document.getElementById('cfg-auto-stop-seconds').value).toBe('3');

    store.setState({ config: { voice: { autoStopSeconds: 900 } } });
    settings.populateVoiceFormValues();
    expect(document.getElementById('cfg-auto-stop-seconds').value).toBe('600');
  });

  it('saveVoiceAiSettings persists autoStopEnabled and clamped autoStopSeconds', async () => {
    store.setState({ config: { voice: {} } });
    document.getElementById('sw-auto-stop').setAttribute('aria-checked', 'false');

    await settings.saveVoiceAiSettings();
    const patch = invoked.find((c) => c.cmd === 'update_config')?.args?.patch;
    expect(patch.voice.autoStopEnabled).toBe(false);
    expect(patch.voice.autoStopSeconds).toBe(5);
    expect('stopWordEnabled' in patch.voice).toBe(false);
  });

  it('saving clamps low, high, and non-numeric seconds before they leave the form', async () => {
    store.setState({ config: { voice: {} } });

    const input = document.getElementById('cfg-auto-stop-seconds');
    for (const [raw, expected] of [['2', 3], ['900', 600], ['abc', 5]]) {
      input.value = raw;
      await settings.saveVoiceAiSettings();
      const patch = invoked.filter((c) => c.cmd === 'update_config').at(-1)?.args?.patch;
      expect(patch.voice.autoStopSeconds).toBe(expected);
      // The clamped value is written back so the form never shows a lie.
      expect(input.value).toBe(String(expected));
    }
  });

  it('the auto-stop row is closed before the shortcut row (no nested .row)', () => {
    // The stop-word switch's .row used to be left unclosed in the markup, so
    // the browser's error recovery nested the whole push-to-talk shortcut row
    // inside it. The DOM must show them as siblings.
    const dom = new JSDOM(readFileSync('src/index.html', 'utf8'));
    const doc = dom.window.document;
    const autoStopRow = doc.getElementById('sw-auto-stop').closest('.row');
    const shortcut = doc.getElementById('btn-recorder-hotkey');
    expect(shortcut.closest('.row')).not.toBe(autoStopRow);
    expect(autoStopRow.contains(shortcut)).toBe(false);
  });
});
