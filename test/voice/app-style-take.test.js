// Feature A: the app a take starts in may give it a style, a mode and an
// auto-Enter of its own. They are resolved at the start and stay with that
// take, whatever app a later take starts in.
import { describe, it, expect, beforeEach, vi } from 'vitest';

let voice;
let invoked;
let target;

class FakeMediaRecorder {
  constructor() {
    this.mimeType = 'audio/webm';
    this.state = 'inactive';
  }

  start() { this.state = 'recording'; }

  stop() {
    this.state = 'inactive';
    this.ondataavailable?.({ data: new Blob(['audio-data'], { type: 'audio/webm' }) });
    this.onstop?.();
  }
}

const tick = (ms = 0) => new Promise((r) => setTimeout(r, ms));
const calls = (cmd) => invoked.filter((c) => c.cmd === cmd);

async function setup(autoEnter) {
  vi.resetModules();
  invoked = [];
  document.body.innerHTML = '<button id="widget-circle-btn"></button><div id="toast-stack" hidden></div>';
  globalThis.window = globalThis.window || {};
  let session = 0;
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        invoked.push({ cmd, args });
        if (cmd === 'voice_status') {
          return { ready: true, reason: '', sttKeySet: true, textKeySet: true, onboarded: true, sttStreaming: true };
        }
        if (cmd === 'get_config') return {};
        if (cmd === 'capture_take_target') return target;
        if (cmd === 'stt_stream_start') { session += 1; return session; }
        if (cmd === 'clipboard_snapshot') return { id: 1, complete: true };
        if (cmd === 'paste_text_for_target') return args?.text;
        if (cmd === 'inject_paste') return 'done';
        if (cmd === 'inject_enter') return 'done';
        if (cmd === 'stt_stream_finish') return { transcript: 'hello there', processed: '' };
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
      general: { autoPaste: true, autoEnter },
      voice: { defaultMode: 'raw', defaultLang: 'en', autoCopy: false },
    },
  });
  voice = await import('../../src/voice/voice.js');
  await voice.refreshVoiceStatus();
  voice.initVoice({ onError: () => {}, onTranscribed: () => {} });
}

async function oneTake() {
  expect(await voice.startRecording()).toBe('started');
  await tick();
  voice.stopRecording();
  await tick(1200);
}

describe('a take keeps its app rule (feature A)', () => {
  beforeEach(() => {
    target = { hwnd: 7, style: null, mode: null, autoEnter: null };
  });

  it('the style and the rule mode reach the transcription', async () => {
    await setup(false);
    target = { hwnd: 7, style: 'email', mode: 'rewrite', autoEnter: null };
    await oneTake();
    const finish = calls('stt_stream_finish')[0].args;
    expect(finish.mode).toBe('rewrite');
    expect(finish.style).toBe('email');
  });

  it('no rule sends no style and keeps the chosen mode', async () => {
    await setup(false);
    await oneTake();
    const finish = calls('stt_stream_finish')[0].args;
    expect(finish.mode).toBe('raw');
    expect('style' in finish).toBe(false);
  });

  it('a rule turns Enter on when the global switch is off', async () => {
    await setup(false);
    target = { hwnd: 7, style: null, mode: null, autoEnter: true };
    await oneTake();
    expect(calls('inject_enter')).toHaveLength(1);
  });

  it('a rule turns Enter off when the global switch is on', async () => {
    await setup(true);
    target = { hwnd: 7, style: null, mode: null, autoEnter: false };
    await oneTake();
    expect(calls('inject_paste')).toHaveLength(1);
    expect(calls('inject_enter')).toHaveLength(0);
  });

  it('an unknown mode from the backend is ignored', async () => {
    await setup(false);
    target = { hwnd: 7, style: null, mode: 'delete-everything', autoEnter: null };
    await oneTake();
    expect(calls('stt_stream_finish')[0].args.mode).toBe('raw');
  });
});
