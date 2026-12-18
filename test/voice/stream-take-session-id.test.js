import { describe, it, expect, beforeEach, vi } from 'vitest';

// R-06: a chunk must carry its own take's stream id, never the previous
// take's id that is still finishing. R-51: the burst guard must release the
// backend session even when the stream-death handler is wired.
const PANEL = `
  <button id="widget-circle-btn"></button>
  <div id="toast-stack" hidden></div>
`;

let voice;
let invoked;
let voiceStatus;
let recorders;
let tapCallback;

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
  tapCallback = null;
  voiceStatus = { ready: true, reason: '', sttKeySet: true, textKeySet: true };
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
      ai: { sttProvider: 'soniox' },
      voice: { sttStreaming: true, defaultMode: 'raw', defaultLang: 'en' },
    },
  });

  voice = await import('../../src/voice/voice.js');
  await voice.refreshVoiceStatus();
  voice.initVoice({
    onTranscribed: vi.fn(),
    onError: vi.fn(),
    onStreamDied: vi.fn(),
    ensureAudioEngine: async () => {},
    getAudioEngine: () => ({
      createStreamTap: async (cb) => {
        tapCallback = cb;
      },
      prepareStreamTap: async () => {},
    }),
  });
});

function pumpFrames(count) {
  const frame = new Int16Array(512);
  for (let i = 0; i < count; i += 1) tapCallback?.(frame);
}

function chunkIds() {
  return invoked.filter((c) => c.cmd === 'stt_stream_chunk').map((c) => c.args.sessionId);
}

const tick = (ms = 30) => new Promise((r) => setTimeout(r, ms));

describe('the stream chunk session id is per take (R-06)', () => {
  it('never sends the previous take\'s id while the next take connects', async () => {
    let releaseFinish;
    let releaseSecondStart;
    let starts = 0;
    const base = window.__TAURI__.core.invoke;
    window.__TAURI__.core.invoke = async (cmd, args) => {
      if (cmd === 'stt_stream_start') {
        invoked.push({ cmd, args });
        starts += 1;
        if (starts === 1) return 'S-1';
        return new Promise((resolve) => { releaseSecondStart = () => resolve('S-2'); });
      }
      if (cmd === 'stt_stream_finish') {
        invoked.push({ cmd, args });
        return new Promise((resolve) => {
          releaseFinish = () => resolve({ transcript: 'one', processed: '' });
        });
      }
      return base(cmd, args);
    };

    await voice.startRecording();
    await tick();
    pumpFrames(12);
    await tick();
    expect(chunkIds()).toContain('S-1');

    voice.stopRecording();
    await tick();
    expect(releaseFinish).toBeTypeOf('function');

    const before = chunkIds().length;
    await voice.startRecording();
    await tick();
    pumpFrames(12);
    await tick();
    const duringConnect = chunkIds().slice(before);
    expect(duringConnect.length).toBeGreaterThan(0);
    expect(duringConnect).not.toContain('S-1');

    releaseSecondStart();
    await tick();
    const afterHandshake = chunkIds().length;
    pumpFrames(12);
    await tick();
    expect(chunkIds().slice(afterHandshake)).toEqual(expect.arrayContaining(['S-2']));
    expect(chunkIds().slice(afterHandshake)).not.toContain('S-1');
    releaseFinish();
    await tick();
  });
});

describe('the burst guard releases the backend session (R-51)', () => {
  it('cancels the session even when the stream-death handler is wired', async () => {
    await voice.startRecording();
    await tick();
    pumpFrames(1500);
    await tick(10);
    const cancels = invoked.filter((c) => c.cmd === 'stt_stream_cancel');
    expect(cancels.map((c) => c.args.sessionId)).toContain('S-1');
  });
});
