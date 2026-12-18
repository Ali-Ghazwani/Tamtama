// M8: a new take started while the previous one is still being transcribed no
// longer drops the previous text. It is pasted in front of the newer take's
// text, or on its own when the newer take delivers nothing.
import { describe, it, expect, beforeEach, vi } from 'vitest';

let voice;
let invoked;
let recorders;
let finishResults;
let resolvers;

class FakeMediaRecorder {
  constructor() {
    this.mimeType = 'audio/webm';
    this.state = 'inactive';
    recorders.push(this);
  }

  start() { this.state = 'recording'; }

  stop() {
    this.state = 'inactive';
    this.ondataavailable?.({ data: new Blob(['audio-data'], { type: 'audio/webm' }) });
    this.onstop?.();
  }
}

const tick = (ms = 0) => new Promise((r) => setTimeout(r, ms));
// Every text handed to the paste path, in order.
// (paste_text_for_target takes the text; a null answer from the mock makes
// voice.js fall back to write_clipboard with the same text, so count one.)
const pasted = () => invoked
  .filter((c) => c.cmd === 'paste_text_for_target')
  .map((c) => c.args?.text)
  .filter((text) => typeof text === 'string');

beforeEach(async () => {
  vi.resetModules();
  invoked = [];
  recorders = [];
  resolvers = [];
  // One entry per finish call, in order: 'hold' keeps the call pending until
  // resolvers[i]() is called; anything else is returned at once.
  finishResults = [];
  document.body.innerHTML = '<button id="widget-circle-btn"></button><div id="toast-stack" hidden></div>';

  globalThis.window = globalThis.window || {};
  let startCount = 0;
  let finishCount = 0;
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        invoked.push({ cmd, args });
        if (cmd === 'voice_status') {
          return { ready: true, reason: '', sttKeySet: true, textKeySet: true, onboarded: true, sttStreaming: true };
        }
        if (cmd === 'get_config') return {};
        if (cmd === 'stt_stream_start') { startCount += 1; return startCount; }
        if (cmd === 'read_clipboard') return 'prior clipboard';
        if (cmd === 'stt_stream_finish') {
          const plan = finishResults[finishCount];
          const index = finishCount;
          finishCount += 1;
          if (plan?.hold) {
            return new Promise((res, rej) => {
              resolvers[index] = () => (plan.error ? rej(new Error(plan.error)) : res(plan.result));
            });
          }
          if (plan?.error) throw new Error(plan.error);
          return plan?.result ?? { transcript: '', processed: '' };
        }
        return null;
      },
    },
    event: { listen: async () => () => {}, emit: async () => {}, emitTo: async () => {} },
  };

  globalThis.MediaRecorder = FakeMediaRecorder;
  navigator.mediaDevices = {
    getUserMedia: async () => ({ getTracks: () => [{ readyState: 'live', stop: () => {} }] }),
  };

  const store = await import('../../src/core/store.js');
  store.setState({
    config: {
      ai: { sttProvider: 'soniox' },
      general: { autoPaste: true, autoEnter: false },
      voice: { sttStreaming: true, defaultMode: 'raw', defaultLang: 'en', autoCopy: false },
    },
  });

  voice = await import('../../src/voice/voice.js');
  await voice.refreshVoiceStatus();
});

async function takeAndStop() {
  expect(await voice.startRecording()).toBe('started');
  await tick();
  voice.stopRecording();
  await tick();
}

describe('a take started while the previous one is transcribing', () => {
  it('pastes the first text in front of the second, once', async () => {
    finishResults = [
      { hold: true, result: { transcript: 'first sentence', processed: '' } },
      { result: { transcript: 'second sentence', processed: '' } },
    ];
    const errors = [];
    voice.initVoice({ onError: (e) => errors.push(e), onTranscribed: () => {} });

    await takeAndStop(); // take 1: its finish hangs
    expect(await voice.startRecording()).toBe('started'); // take 2 starts over it
    await tick();
    resolvers[0](); // take 1's text arrives while take 2 records
    await tick(20);
    expect(pasted()).toEqual([]); // nothing is pasted under the user's held keys

    voice.stopRecording(); // take 2 ends and delivers both
    await tick(700);

    expect(pasted()).toContain('first sentence second sentence');
    expect(pasted().filter((text) => text.includes('first sentence'))).toHaveLength(1);
    expect(errors).toHaveLength(0);
  });

  it('pastes the first text alone when the second take fails', async () => {
    finishResults = [
      { hold: true, result: { transcript: 'first sentence', processed: '' } },
      { error: 'WebSocket closed unexpectedly' },
    ];
    const errors = [];
    voice.initVoice({ onError: (e) => errors.push(e), onTranscribed: () => {} });

    await takeAndStop();
    expect(await voice.startRecording()).toBe('started');
    await tick();
    resolvers[0]();
    await tick(20);
    voice.stopRecording();
    await tick(700);

    expect(errors).toHaveLength(1);
    expect(pasted()).toContain('first sentence');
  });

  it('pastes the first text alone when it arrives after the second was delivered', async () => {
    finishResults = [
      { hold: true, result: { transcript: 'late first', processed: '' } },
      { result: { transcript: 'quick second', processed: '' } },
    ];
    voice.initVoice({ onError: () => {}, onTranscribed: () => {} });

    await takeAndStop();
    await takeAndStop(); // take 2 starts, stops and delivers while take 1 hangs
    await tick(700);
    expect(pasted()).toContain('quick second');
    expect(pasted().some((text) => text.includes('late first'))).toBe(false);

    resolvers[0]();
    await tick(700);
    expect(pasted()).toContain('late first');
  });

  it('a cancel drops the carried text too', async () => {
    finishResults = [
      { hold: true, result: { transcript: 'first sentence', processed: '' } },
    ];
    voice.initVoice({ onError: () => {}, onTranscribed: () => {} });

    await takeAndStop();
    expect(await voice.startRecording()).toBe('started');
    await tick();
    resolvers[0]();
    await tick(20);
    await voice.cancelTake();
    await tick(700);

    expect(pasted()).toEqual([]);
  });

  it('a take cancelled before a new one starts is not carried', async () => {
    finishResults = [
      { hold: true, result: { transcript: 'cancelled text', processed: '' } },
      { result: { transcript: 'second sentence', processed: '' } },
    ];
    voice.initVoice({ onError: () => {}, onTranscribed: () => {} });

    await takeAndStop();
    await voice.cancelTake(); // Escape during "Transcribing"
    await takeAndStop();
    resolvers[0]?.();
    await tick(700);

    expect(pasted()).toContain('second sentence');
    expect(pasted().some((text) => text.includes('cancelled text'))).toBe(false);
  });
});
