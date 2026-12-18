import { describe, it, expect, beforeEach, vi } from 'vitest';

// FS-307: startRecording bumps the generation epoch but never cancelled the
// PREVIOUS take's typed delivery. Only cancelTake and the widget's Escape
// hatch sent cancel_injection, so a new take started while the old take's
// fallback was still typing left the old epoch valid -- the old transcript
// finished typing into whatever window the new take was aiming at. The start
// of a take must cancel any in-flight injection the same way the other
// abort paths do (FA-03 shape).

let voice;
let invoked;

class FakeMediaRecorder {
  constructor() { this.mimeType = 'audio/webm'; this.state = 'inactive'; }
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
  document.body.innerHTML = '<button id="widget-circle-btn"></button><div id="toast-stack" hidden></div>';

  globalThis.window = globalThis.window || {};
  const FakeCtx = FakeAudioContext;
  globalThis.AudioContext = FakeCtx;
  window.AudioContext = FakeCtx;
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        invoked.push({ cmd, args });
        if (cmd === 'voice_status') {
          return { ready: true, reason: '', sttKeySet: true, textKeySet: true };
        }
        return null;
      },
    },
    event: { listen: async () => () => {}, emit: async () => {} },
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
      ai: { sttProvider: 'groq', sttModel: 'whisper-large-v3-turbo' },
      general: { autoPaste: true, autoCopy: false, autoEnter: false },
      voice: { sttStreaming: true, defaultMode: 'raw', defaultLang: 'en' },
    },
  });

  voice = await import('../../src/voice/voice.js');
  await voice.refreshVoiceStatus();
});

describe('startRecording cancels a stale injection', () => {
  it('fires cancel_injection at take start', async () => {
    voice.initVoice({ onTranscribed: vi.fn(), onError: vi.fn() });
    await voice.startRecording();

    expect(
      invoked.some((i) => i.cmd === 'cancel_injection'),
      'the generation bump must be paired with cancelling the previous take\'s delivery',
    ).toBe(true);
  });
});
