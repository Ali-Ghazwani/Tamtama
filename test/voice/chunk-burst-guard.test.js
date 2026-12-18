import { describe, it, expect, beforeEach, vi } from 'vitest';

// HC-FRZ (field 2026-09-26): a renderer-side runaway pushed ~3,800 chunk
// IPC calls per second and nothing in the renderer bounded it. Real audio
// batch-flushes ~5 calls per second; anything past 200 in a rolling second
// is a runaway, and the take must die through the stream-death path instead
// of flooding the machine.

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

describe('the chunk burst guard (HC-FRZ)', () => {
  it('kills the take through the stream-death path past 200 sends in a second', async () => {
    const onStreamDied = vi.fn();
    voice.initVoice({
      onTranscribed: vi.fn(),
      onError: vi.fn(),
      onStreamDied,
      ensureAudioEngine: async () => {},
      getAudioEngine: () => ({
        createStreamTap: async (cb) => {
          tapCallback = cb;
        },
        prepareStreamTap: async () => {},
      }),
    });

    await voice.startRecording();
    await new Promise((r) => setTimeout(r, 30));
    expect(tapCallback).toBeTypeOf('function');
    const chunksBefore = invoked.filter((c) => c.cmd === 'stt_stream_chunk').length;

    // ~250 batched sends inside one rolling second (1500 frames / 6 per batch).
    pumpFrames(1500);
    await new Promise((r) => setTimeout(r, 10));

    expect(onStreamDied).toHaveBeenCalled();
    const chunksAfter = invoked.filter((c) => c.cmd === 'stt_stream_chunk').length;
    expect(chunksAfter - chunksBefore).toBeLessThanOrEqual(
      205,
      'the burst guard must stop the sends, not ride the flood out',
    );
  });

  it('leaves real-time audio untouched', async () => {
    await voice.startRecording();
    await new Promise((r) => setTimeout(r, 30));
    const chunksBefore = invoked.filter((c) => c.cmd === 'stt_stream_chunk').length;

    // ~2 s of real-time frames (31/s, flush every 6).
    for (let burst = 0; burst < 8; burst += 1) {
      pumpFrames(8);
      await new Promise((r) => setTimeout(r, 250));
    }

    const chunksAfter = invoked.filter((c) => c.cmd === 'stt_stream_chunk').length;
    expect(chunksAfter - chunksBefore).toBeGreaterThan(0);
    expect(chunksAfter - chunksBefore).toBeLessThan(40);
  });
});
