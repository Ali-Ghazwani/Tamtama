import { describe, it, expect, beforeEach, vi } from 'vitest';

// Hostile C7-3: a REAL hold (>= TAP_MS) released while startRecording is
// still awaiting the audio engine was silently aborted — stopRecording's
// in-flight branch aborted whenever no handshake existed yet, and the start
// never re-checked abortStart after the engine await. The take's captured
// audio vanished with no error, no log. The contract: a real hold takes the
// normal stop, and the in-flight start stands down instead of arming a
// session after the take is over.

const PANEL = `
  <button id="widget-circle-btn"></button>
  <div id="toast-stack" hidden></div>
`;

let voice;
let invoked;
let voiceStatus;
let listeners;
let recorders;
let resolveEngine;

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

class FakeAudioContext {
  async decodeAudioData() {
    const channelData = new Float32Array(16000 * 0.5).fill(0.2);
    return { numberOfChannels: 1, sampleRate: 16000, getChannelData: () => channelData };
  }
  close() {}
}

beforeEach(async () => {
  vi.resetModules();
  invoked = [];
  recorders = [];
  listeners = {};
  voiceStatus = { ready: true, reason: '', sttKeySet: true, textKeySet: true };
  resolveEngine = null;
  document.body.innerHTML = PANEL;

  globalThis.window = globalThis.window || {};
  const FakeCtx = FakeAudioContext;
  globalThis.AudioContext = FakeCtx;
  window.AudioContext = FakeCtx;
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        invoked.push({ cmd, args });
        if (cmd === 'voice_status') return voiceStatus;
        if (cmd === 'get_config') return {};
        if (cmd === 'stt_stream_start') return 'S-1';
        if (cmd === 'stt_stream_chunk') return null;
        if (cmd === 'stt_stream_finish') return { transcript: 'finished', processed: '' };
        if (cmd === 'stt_stream_cancel') return null;
        if (cmd === 'transcribe') return { transcript: 'sync transcript', processed: '' };
        return null;
      },
    },
    event: {
      listen: async (name, fn) => { listeners[name] = fn; return () => {}; },
      emit: async () => {},
    },
  };

  globalThis.MediaRecorder = FakeMediaRecorder;
  navigator.mediaDevices = {
    getUserMedia: async () => ({
      getTracks: () => [{ readyState: 'live', stop: () => {} }],
    }),
  };

  const store = await import('../../src/core/store.js');
  store.setState({
    config: {
      ai: { sttProvider: 'soniox' },
      voice: { sttStreaming: true, defaultMode: 'raw', defaultLang: 'en' },
    },
  });

  voice = await import('../../src/voice/voice.js');
  await voice.refreshVoiceStatus();
  voice.initVoice({
    onTranscribed: vi.fn(),
    onError: vi.fn(),
    ensureAudioEngine: () => new Promise((resolve) => { resolveEngine = resolve; }),
    getAudioEngine: () => null,
  });
});

describe('a real hold released while the engine binds', () => {
  it('stops normally instead of silently aborting, and the start stands down', async () => {
    // The engine await sits on startRecording's own critical path — the
    // stop must land while it is still pending, exactly like a key release.
    const startPromise = voice.startRecording();
    await new Promise((r) => setTimeout(r, 320));
    const outcome = voice.stopRecording();
    expect(outcome).toBe('stopped');

    resolveEngine?.({
      createStreamTap: async () => {},
      prepareStreamTap: async () => {},
    });
    const started = await startPromise;
    await new Promise((r) => setTimeout(r, 30));
    expect(['stale', 'aborted']).toContain(started);
    const starts = invoked.filter((c) => c.cmd === 'stt_stream_start');
    expect(starts.length).toBe(0);
  });
});
