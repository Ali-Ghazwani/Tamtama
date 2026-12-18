import { describe, it, expect } from 'vitest';

// The three code-switching providers: picking one fills its endpoint and
// model, and "Auto" follows whether the provider can detect the language.
function mountVoiceForm() {
  document.body.innerHTML = `
    <select id="cfg-stt-provider">
      <option value="groq">Groq</option>
      <option value="elevenlabs">ElevenLabs</option>
      <option value="assemblyai">AssemblyAI</option>
      <option value="speechmatics">Speechmatics</option>
    </select>
    <input id="cfg-stt-url" />
    <input id="cfg-stt-model" />
    <input id="cfg-stt-key" />
    <div id="seg-spoken-lang">
      <button data-val="auto" aria-pressed="true"></button>
      <button data-val="ar" aria-pressed="false"></button>
      <button data-val="en" aria-pressed="false"></button>
    </div>
    <div id="lang-streaming-warning" hidden></div>
  `;
}

async function pick(provider) {
  const select = document.getElementById('cfg-stt-provider');
  select.value = provider;
  select.dispatchEvent(new Event('change'));
  await Promise.resolve();
}

const button = (val) => document.querySelector(`#seg-spoken-lang button[data-val="${val}"]`);

describe('ElevenLabs, AssemblyAI and Speechmatics in the settings form', () => {
  it('fills each provider endpoint and model, and refuses Auto only for Speechmatics', async () => {
    mountVoiceForm();
    const { initSettings } = await import('../../src/panel/views/settings.js');
    initSettings();

    for (const [provider, url, model] of [
      ['elevenlabs', 'wss://api.elevenlabs.io/v1/speech-to-text/realtime', 'scribe_v2_realtime'],
      ['assemblyai', 'wss://streaming.assemblyai.com/v3/ws', 'universal-3-6-pro'],
    ]) {
      await pick(provider);
      expect(document.getElementById('cfg-stt-url').value, provider).toBe(url);
      expect(document.getElementById('cfg-stt-model').value, provider).toBe(model);
      expect(button('auto').disabled, provider).toBe(false);
    }

    await pick('speechmatics');
    expect(document.getElementById('cfg-stt-url').value).toBe('wss://eu.rt.speechmatics.com/v2');
    expect(document.getElementById('cfg-stt-model').value).toBe('enhanced');
    expect(button('auto').disabled).toBe(true);
    expect(button('auto').getAttribute('aria-pressed')).toBe('false');
    expect(button('ar').disabled).toBe(false);
  });
});
