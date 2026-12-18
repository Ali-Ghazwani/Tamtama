import { describe, it, expect, beforeEach, vi } from 'vitest';

// DSS-02: a take cancelled while its stream handshake is still retrying a
// "busy" refusal must stop retrying (its pre-roll would otherwise still reach
// the provider), and the cancel it sends must be one the backend accepts
// before the take has an id (`{ sessionId: null }`).

const PANEL = `
  <button id="widget-circle-btn"></button>
  <div id="toast-stack" hidden></div>
`;
const BUSY = 'A stream is already active.';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

let voice;
let invoked;
let recorders;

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

const startCalls = () => invoked.filter((c) => c.cmd === 'stt_stream_start');
const cancelCalls = () => invoked.filter((c) => c.cmd === 'stt_stream_cancel');

function installInvoke(onStart) {
  window.__TAURI__.core.invoke = async (cmd, args) => {
    invoked.push({ cmd, args });
    if (cmd === 'voice_status') {
      return { ready: true, reason: '', sttKeySet: true, textKeySet: true, onboarded: true };
    }
    if (cmd === 'get_config') return {};
    if (cmd === 'stt_stream_start') return onStart(startCalls().length);
    return null;
  };
}

beforeEach(async () => {
  vi.resetModules();
  invoked = [];
  recorders = [];
  document.body.innerHTML = PANEL;

  globalThis.window = globalThis.window || {};
  window.__TAURI__ = {
    core: { invoke: async () => null },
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
  installInvoke(() => null);
  await voice.refreshVoiceStatus();
});

describe('cancelling a take during the busy-retry handshake', () => {
  it('stops retrying once the take is cancelled, silently', async () => {
    installInvoke(() => { throw new Error(BUSY); });
    const errors = [];
    voice.initVoice({ onError: (e) => { errors.push(e); } });

    const starting = voice.startRecording();
    await sleep(20); // first attempt refused, the 250 ms back-off is running
    expect(startCalls()).toHaveLength(1);

    await voice.cancelTake();
    // Well past the back-off: the old loop woke here and asked again.
    await sleep(700);

    expect(startCalls()).toHaveLength(1);
    expect(await starting).toBe('started');
    expect(errors).toHaveLength(0);
    expect(recorders[0].state).toBe('inactive');
    expect(voice.isRecordingNow()).toBe(false);
  });

  it('sends the cancel as an explicit null session id, and only once', async () => {
    installInvoke(() => { throw new Error(BUSY); });
    voice.initVoice({ onError: () => {} });

    await voice.startRecording();
    await sleep(20);
    await voice.cancelTake();
    await sleep(700);

    const cancels = cancelCalls();
    expect(cancels).toHaveLength(1);
    expect(cancels[0].args).toEqual({ sessionId: null });
  });

  it('a superseded take stands down while the newer take keeps its own retries', async () => {
    // A newer take supersedes this one while it backs off: the old loop must
    // not ask the backend again on its behalf, the new one still may.
    installInvoke(() => { throw new Error(BUSY); });
    voice.initVoice({ onError: () => {} });

    voice.startRecording();
    await sleep(20);
    expect(startCalls()).toHaveLength(1);
    await voice.cancelTake();
    voice.startRecording(); // take B
    await sleep(20);
    const afterB = startCalls().length; // A's one + B's first
    expect(afterB).toBe(2);

    await sleep(300); // A's back-off ends here; only B may retry now
    expect(startCalls().length).toBe(afterB + 1);
    await voice.cancelTake();
  });

  it('a take that is not cancelled still retries up to eight times, then surfaces the refusal', async () => {
    installInvoke(() => { throw new Error(BUSY); });
    const errors = [];
    voice.initVoice({ onError: (e) => { errors.push(e); } });

    await voice.startRecording();
    // 8 attempts, each followed by a 250 ms back-off. Wait for the refusal
    // itself, not for a fixed time: 2400 ms was too tight on a loaded machine.
    await vi.waitFor(() => expect(errors.length).toBeGreaterThanOrEqual(1), { timeout: 8000, interval: 50 });

    expect(startCalls()).toHaveLength(8);
    // The handshake's own catch surfaces the refusal and the take's stop path
    // re-asserts it (idempotent badge paint, as in voice-streaming.test.js).
    expect(errors.length).toBeGreaterThanOrEqual(1);
    for (const e of errors) expect(e.message).toContain('already active');
    expect(cancelCalls()).toHaveLength(0);
  }, 10000);

  it('a busy refusal that clears is retried and the take starts', async () => {
    installInvoke((n) => {
      if (n < 3) throw new Error(BUSY);
      return 42;
    });
    const errors = [];
    voice.initVoice({ onError: (e) => { errors.push(e); } });

    await voice.startRecording();
    await sleep(700);

    expect(startCalls()).toHaveLength(3);
    expect(errors).toHaveLength(0);
    expect(voice.isRecordingNow()).toBe(true);
    voice.stopRecording();
  });

  it('a handshake already in flight when the take is cancelled still cancels its own id when it lands', async () => {
    let resolveStart;
    installInvoke(() => new Promise((res) => { resolveStart = () => res(7); }));
    voice.initVoice({ onError: () => {} });

    await voice.startRecording();
    await sleep(0);
    await voice.cancelTake(); // null cancel: the backend cancels the reservation
    resolveStart(); // the start still resolved before the cancel took hold
    await sleep(20);

    const cancels = cancelCalls().map((c) => c.args.sessionId);
    expect(cancels).toEqual([null, 7]);
  });
});
