import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';

// Field report 2026-10-05: the first word of a take is lost and the last
// syllable is clipped. The take must (1) open with the audio from 300 ms
// before the press, delivered INSIDE stt_stream_start so it reaches the
// backend's reserved session before any live chunk, and (2) keep streaming
// for a short tail after a real release before it finishes.

const PANEL = `
  <button id="widget-circle-btn"></button>
  <div id="toast-stack" hidden></div>
`;

let voice;
let invoked;
let tapCallback;
let drainCalls;
let preRollFrames;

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

function frame(tag) {
  const f = new Int16Array(512);
  f[0] = tag;
  return f;
}

function tagsOfBase64(b64) {
  const bytes = Buffer.from(b64, 'base64');
  const samples = new Int16Array(bytes.buffer, bytes.byteOffset, bytes.byteLength / 2);
  const tags = [];
  for (let i = 0; i < samples.length; i += 512) tags.push(samples[i]);
  return tags;
}

const chunkTags = () => invoked
  .filter((c) => c.cmd === 'stt_stream_chunk')
  .flatMap((c) => tagsOfBase64(c.args.audio));

const startCall = () => invoked.find((c) => c.cmd === 'stt_stream_start');
const finishCalled = () => invoked.some((c) => c.cmd === 'stt_stream_finish');
const tick = (ms) => new Promise((r) => setTimeout(r, ms));

beforeEach(async () => {
  vi.resetModules();
  invoked = [];
  tapCallback = null;
  drainCalls = [];
  preRollFrames = [];
  document.body.innerHTML = PANEL;

  globalThis.window = globalThis.window || {};
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        invoked.push({ cmd, args });
        if (cmd === 'voice_status') return { ready: true, reason: '', sttKeySet: true, textKeySet: true };
        if (cmd === 'get_config') return {};
        if (cmd === 'stt_stream_start') return 7;
        if (cmd === 'stt_stream_finish') return { transcript: 'done', processed: '' };
        return null;
      },
    },
    event: { listen: async () => () => {}, emit: async () => {} },
  };

  globalThis.MediaRecorder = FakeMediaRecorder;
  navigator.mediaDevices = {
    getUserMedia: async () => ({ getTracks: () => [{ readyState: 'live', stop: () => {} }] }),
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
    ensureAudioEngine: async () => {},
    getAudioEngine: () => ({
      createStreamTap: async (cb) => { tapCallback = cb; },
      prepareStreamTap: async () => {},
      drainPreRoll: (since) => {
        drainCalls.push(since);
        const out = preRollFrames;
        preRollFrames = [];
        return out;
      },
    }),
  });
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe('pre-roll at take start', () => {
  it('drains from 300 ms before the press', async () => {
    await voice.startRecording({ pressedAt: 1000 });
    expect(drainCalls).toEqual([700]);
  });

  it('without a press time, drains from 300 ms before the start call', async () => {
    vi.spyOn(performance, 'now').mockReturnValue(5000);
    await voice.startRecording();
    expect(drainCalls).toEqual([4700]);
  });

  it('hands the pre-roll to stt_stream_start, oldest frame first', async () => {
    preRollFrames = [frame(11), frame(12), frame(13)];
    await voice.startRecording({ pressedAt: 1000 });
    await tick(0);
    const call = startCall();
    expect(call).toBeDefined();
    expect(tagsOfBase64(call.args.preroll)).toEqual([11, 12, 13]);
  });

  it('sends no pre-roll when the ring is empty', async () => {
    await voice.startRecording({ pressedAt: 1000 });
    await tick(0);
    expect(startCall().args.preroll).toBeNull();
  });

  it('never duplicates pre-roll frames into the live chunks', async () => {
    preRollFrames = [frame(1), frame(2)];
    await voice.startRecording({ pressedAt: 1000 });
    await tick(0);
    for (let t = 10; t < 16; t += 1) tapCallback(frame(t));
    await tick(0);
    expect(chunkTags()).toEqual([10, 11, 12, 13, 14, 15]);
    expect(tagsOfBase64(startCall().args.preroll)).toEqual([1, 2]);
  });
});

describe('release tail', () => {
  it('keeps streaming for the tail, then finishes', async () => {
    await voice.startRecording({ pressedAt: 1000 });
    await tick(0);
    expect(voice.stopRecording({ tailMs: 200 })).toBe('stopped');

    await tick(60);
    expect(finishCalled()).toBe(false);
    // Speech still arriving inside the tail reaches the provider.
    for (let t = 20; t < 26; t += 1) tapCallback(frame(t));
    await tick(0);
    expect(chunkTags()).toEqual([20, 21, 22, 23, 24, 25]);

    await tick(250);
    expect(finishCalled()).toBe(true);
  });

  it('finish does not start before the tail elapses', async () => {
    await voice.startRecording({ pressedAt: 1000 });
    await tick(0);
    voice.stopRecording({ tailMs: 200 });
    await tick(150);
    expect(finishCalled()).toBe(false);
  });

  it('a plain stop stays immediate', async () => {
    await voice.startRecording({ pressedAt: 1000 });
    await tick(0);
    expect(voice.stopRecording()).toBe('stopped');
    await tick(20);
    expect(finishCalled()).toBe(true);
  });

  it('a plain stop during the tail ends the take now', async () => {
    await voice.startRecording({ pressedAt: 1000 });
    await tick(0);
    voice.stopRecording({ tailMs: 200 });
    await tick(10);
    expect(voice.stopRecording()).toBe('stopped');
    await tick(20);
    expect(finishCalled()).toBe(true);
  });

  it('a second tailed stop during the tail does not extend it', async () => {
    await voice.startRecording({ pressedAt: 1000 });
    await tick(0);
    voice.stopRecording({ tailMs: 200 });
    await tick(120);
    expect(voice.stopRecording({ tailMs: 200 })).toBe('stopped');
    await tick(130);
    expect(finishCalled()).toBe(true);
  });

  it('cancel during the tail cancels and never finishes', async () => {
    await voice.startRecording({ pressedAt: 1000 });
    await tick(0);
    voice.stopRecording({ tailMs: 200 });
    await tick(10);
    await voice.cancelTake();
    await tick(300);
    expect(finishCalled()).toBe(false);
    expect(invoked.some((c) => c.cmd === 'stt_stream_cancel')).toBe(true);
    expect(voice.isRecordingNow()).toBe(false);
  });
});
