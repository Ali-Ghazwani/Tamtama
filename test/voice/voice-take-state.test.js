import { describe, it, expect, beforeEach, vi, afterEach } from 'vitest';
import { fakeSnapshots } from './fake-clipboard.js';

const PANEL = `
  <button id="widget-circle-btn"></button>
  <div id="toast-stack" hidden></div>
`;

let voice;
let invoked;
let voiceStatus;
let transcribeImpl;
let recorders;
let lastError;
let transcribedPayload;
let fakeBlobData = ['valid_audio_chunk'];

class FakeMediaRecorder {
  constructor(stream) {
    this.stream = stream;
    this.mimeType = 'audio/webm';
    this.state = 'inactive';
    recorders.push(this);
  }

  start() {
    this.state = 'recording';
  }

  stop() {
    this.state = 'inactive';
    const blob = new Blob(fakeBlobData, { type: this.mimeType });
    this.ondataavailable?.({ data: blob });
    this.onstop?.();
  }
}

class FakeAudioContext {
  async decodeAudioData() {
    const sampleRate = 16000;
    const length = 16000 * 0.5;
    const channelData = new Float32Array(length);
    for (let i = 0; i < length; i++) {
      channelData[i] = Math.sin((2 * Math.PI * 440 * i) / sampleRate) * 0.4;
    }
    return {
      numberOfChannels: 1,
      sampleRate,
      getChannelData: () => channelData,
    };
  }
  close() {}
}

beforeEach(async () => {
  vi.resetModules();
  vi.useFakeTimers();
  invoked = [];
  recorders = [];
  lastError = null;
  transcribedPayload = null;
  fakeBlobData = ['valid_audio_chunk'];
  voiceStatus = { ready: true, reason: '', sttKeySet: true, textKeySet: true, onboarded: true };
  transcribeImpl = async () => ({ transcript: 'hello world', processed: '' });
  document.body.innerHTML = PANEL;

  globalThis.window = globalThis.window || {};
  globalThis.AudioContext = FakeAudioContext;
  window.AudioContext = FakeAudioContext;
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        invoked.push({ cmd, args });
        if (cmd === 'voice_status') return voiceStatus;
        if (cmd === 'transcribe') return transcribeImpl(args);
        if (cmd === 'get_config') return {};
        return null;
      },
    },
    event: {
      listen: async () => () => {},
    },
  };
  navigator.mediaDevices = {
    getUserMedia: async () => ({
      getTracks: () => [{ stop: vi.fn() }],
    }),
  };
  globalThis.MediaRecorder = FakeMediaRecorder;
  if (!Blob.prototype.arrayBuffer) {
    Blob.prototype.arrayBuffer = function arrayBuffer() { return Promise.resolve(new ArrayBuffer(4)); };
  }

  voice = await import('../../src/voice/voice.js');
  voice.initVoice({
    onTranscribed: (p) => { transcribedPayload = p; },
    onError: (err) => { lastError = err; },
  });
  await voice.refreshVoiceStatus();
});

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe('voice state machine and cancel poison', () => {
  it('after cancelTake, a second start+stop calls onTranscribed or onError without poison', async () => {
    await voice.startRecording();
    expect(voice.isRecordingNow()).toBe(true);

    await voice.cancelTake();
    expect(voice.isRecordingNow()).toBe(false);

    // Second take
    await voice.startRecording();
    expect(voice.isRecordingNow()).toBe(true);

    const res = voice.stopRecording();
    expect(res).toBe('stopped');

    await vi.runAllTimersAsync();
    expect(transcribedPayload).not.toBeNull();
    expect(transcribedPayload.transcript).toBe('hello world');
  });

  it('empty blob triggers onError with Error object', async () => {
    fakeBlobData = []; // empty blob size = 0
    await voice.startRecording();
    voice.stopRecording();

    await vi.runAllTimersAsync();
    expect(lastError).toBeInstanceOf(Error);
  });

  it('stopRecording during pending getUserMedia aborts without starting recorder', async () => {
    let resolveGUM;
    navigator.mediaDevices.getUserMedia = () => new Promise((resolve) => {
      resolveGUM = resolve;
    });

    const startPromise = voice.startRecording();
    const stopResult = voice.stopRecording();
    expect(stopResult).toBe('aborted');

    resolveGUM({ getTracks: () => [{ stop: vi.fn() }] });
    await startPromise;

    expect(voice.isRecordingNow()).toBe(false);
    expect(recorders.length).toBe(0);
    expect(lastError).toBeNull();
  });

  it('cancelTake during pending getUserMedia aborts silently, like stopRecording', async () => {
    // Same abort path as the test above, but the user asked for this one
    // via an explicit cancel (Escape / the cancel button) rather than a
    // quick stop-tap. Getting nothing back is exactly what they asked for --
    // an error badge for it would read as something having gone wrong.
    let resolveGUM;
    navigator.mediaDevices.getUserMedia = () => new Promise((resolve) => {
      resolveGUM = resolve;
    });

    const startPromise = voice.startRecording();
    await voice.cancelTake();

    resolveGUM({ getTracks: () => [{ stop: vi.fn() }] });
    await startPromise;

    expect(voice.isRecordingNow()).toBe(false);
    expect(recorders.length).toBe(0);
    expect(lastError).toBeNull();
  });

  it('a fresh start while an aborted one is still winding down actually records, with no stale error', async () => {
    let resolveFirstGUM;
    const firstStreamTracks = [{ stop: vi.fn() }];
    const secondStreamTracks = [{ stop: vi.fn() }];
    let gumCalls = 0;
    navigator.mediaDevices.getUserMedia = () => {
      gumCalls += 1;
      if (gumCalls === 1) {
        return new Promise((resolve) => {
          resolveFirstGUM = resolve;
        });
      }
      return Promise.resolve({ getTracks: () => secondStreamTracks });
    };

    // PTT down: first take begins, parked on its own pending getUserMedia.
    const firstStartPromise = voice.startRecording();
    expect(voice.isTakeInProgress()).toBe(true);

    // PTT up, quickly: aborts the first take before it ever acquires a stream.
    expect(voice.stopRecording()).toBe('aborted');

    // PTT down again: must actually proceed, not be swallowed by the first
    // take's still-pending isStartingRecording. Both takes share the in-flight
    // getUserMedia so the second does not wait on a second prompt.
    const secondStartPromise = voice.startRecording();
    expect(voice.isTakeInProgress()).toBe(true);

    resolveFirstGUM({ getTracks: () => firstStreamTracks });
    await firstStartPromise;
    await secondStartPromise;

    expect(voice.isRecordingNow()).toBe(true);
    expect(recorders.length).toBe(1);
    expect(lastError).toBeNull();
    expect(gumCalls).toBe(1);
    expect(firstStreamTracks[0].stop).not.toHaveBeenCalled();
    expect(secondStreamTracks[0].stop).not.toHaveBeenCalled();

    voice.stopRecording();
    await vi.runAllTimersAsync();
    expect(firstStreamTracks[0].stop).not.toHaveBeenCalled();
  });

  it('a second take reuses the live stream instead of calling getUserMedia again', async () => {
    const gum = vi.fn(async () => ({
      getTracks: () => [{ stop: vi.fn(), readyState: 'live' }],
    }));
    navigator.mediaDevices.getUserMedia = gum;

    await voice.startRecording();
    voice.stopRecording();
    await vi.runAllTimersAsync();

    await voice.startRecording();
    expect(gum).toHaveBeenCalledTimes(1);
    expect(recorders.length).toBe(2);
  });

  it('asks the device for a low-latency capture, not the default AEC pipeline', async () => {
    const gum = vi.fn(async () => ({
      getTracks: () => [{ stop: vi.fn(), readyState: 'live' }],
    }));
    navigator.mediaDevices.getUserMedia = gum;
    await voice.startRecording();
    expect(gum.mock.calls[0][0]).toEqual(voice.MIC_CONSTRAINTS);
  });

  it('hold PTT start when ready is false does not record', async () => {
    voiceStatus.ready = false;
    await voice.refreshVoiceStatus();

    await voice.startRecording();
    expect(voice.isRecordingNow()).toBe(false);
    expect(recorders.length).toBe(0);
  });

  it('copyTextToClipboard returns boolean indicating success or failure', async () => {
    const success = await voice.copyTextToClipboard('test text');
    expect(success).toBe(true);

    const empty = await voice.copyTextToClipboard('');
    expect(empty).toBe(false);
  });

  it('copyTextToClipboard returns false when writeClipboard and clipboard.writeText reject', async () => {
    window.__TAURI__.core.invoke = async (cmd) => {
      if (cmd === 'write_clipboard') throw new Error('denied');
      return null;
    };
    navigator.clipboard = {
      writeText: async () => {
        throw new Error('denied');
      },
    };
    const failed = await voice.copyTextToClipboard('test text');
    expect(failed).toBe(false);
  });

  it('cancelling while a transcript is in flight to be pasted stops the paste', async () => {
    const store = await import('../../src/core/store.js');
    store.setState({ config: { general: { autoPaste: true }, voice: { autoCopy: false } } });

    await voice.startRecording();
    voice.stopRecording();

    // Let transcribe() resolve and hand off to setTranscript(), which is
    // fire-and-forget from transcribe()'s point of view. setTranscript is now
    // parked on its own 60ms pre-paste delay -- a real timer, held by the
    // fake clock -- not yet at the injectText call.
    await vi.advanceTimersByTimeAsync(0);

    await voice.cancelTake();

    // Release the 60ms delay. setTranscript must see the take is stale and
    // stop before injecting anything into whatever the user focused next.
    await vi.runAllTimersAsync();

    expect(invoked.some((i) => i.cmd === 'inject_text')).toBe(false);
    expect(invoked.some((i) => i.cmd === 'inject_paste')).toBe(false);
    expect(invoked.some((i) => i.cmd === 'write_clipboard')).toBe(false);
  });

  it('cancelling during auto-copy restores the prior clipboard and skips the Copied toast', async () => {
    const store = await import('../../src/core/store.js');
    store.setState({ config: { general: { autoPaste: false }, voice: { autoCopy: true } } });

    let resolveWrite;
    const writes = [];
    const emitted = [];
    // 2.4: Rust's snapshot and sequence-checked restore, modelled.
    let clipboard = 'prior-clip';
    const snapshots = fakeSnapshots(() => clipboard, (v) => { clipboard = v; });
    window.__TAURI__.core.invoke = async (cmd, args) => {
      invoked.push({ cmd, args });
      if (cmd === 'voice_status') return voiceStatus;
      if (cmd === 'transcribe') return transcribeImpl(args);
      if (cmd === 'read_clipboard') return clipboard;
      if (snapshots.handles(cmd)) return snapshots.run(cmd, args);
      if (cmd === 'write_clipboard') {
        writes.push(args?.text);
        clipboard = args?.text;
        snapshots.recordWrite(args);
        if (writes.length === 1) {
          return new Promise((resolve) => {
            resolveWrite = resolve;
          });
        }
        return null;
      }
      return null;
    };
    window.__TAURI__.event.emit = async (event, payload) => {
      emitted.push({ event, payload });
    };

    await voice.startRecording();
    voice.stopRecording();
    await vi.advanceTimersByTimeAsync(0);

    await voice.cancelTake();
    resolveWrite();
    await vi.runAllTimersAsync();

    expect(writes[0]).toBe('hello world');
    expect(clipboard).toBe('prior-clip');
    expect(emitted.some((e) => (e.event === 'tamtama://notice' || e.event === 'tamtama://panel-notice') && e.payload?.variant === 'success')).toBe(false);
    expect(invoked.some((i) => i.cmd === 'inject_paste')).toBe(false);
  });

  it('cancel during blobToWav does not error or call transcribe', async () => {
    let resolveDecode;
    class HangAudioContext {
      async decodeAudioData() {
        return new Promise((resolve) => {
          resolveDecode = resolve;
        });
      }
      close() {}
    }
    globalThis.AudioContext = HangAudioContext;
    window.AudioContext = HangAudioContext;

    await voice.startRecording();
    voice.stopRecording();
    await vi.advanceTimersByTimeAsync(0);

    await voice.cancelTake();
    resolveDecode({
      numberOfChannels: 1,
      sampleRate: 16000,
      getChannelData: () => {
        const data = new Float32Array(16000);
        for (let i = 0; i < data.length; i++) data[i] = Math.sin((2 * Math.PI * 440 * i) / 16000) * 0.4;
        return data;
      },
    });
    await vi.runAllTimersAsync();

    expect(lastError).toBeNull();
    expect(invoked.some((i) => i.cmd === 'transcribe')).toBe(false);
  });

  it('uses the language snapshotted at stop, not a settings change during convert', async () => {
    let resolveDecode;
    class HangAudioContext {
      async decodeAudioData() {
        return new Promise((resolve) => {
          resolveDecode = resolve;
        });
      }
      close() {}
    }
    globalThis.AudioContext = HangAudioContext;
    window.AudioContext = HangAudioContext;

    await voice.startRecording();
    voice.stopRecording();
    await vi.advanceTimersByTimeAsync(0);

    voice.setVoiceLanguage('ar');
    resolveDecode({
      numberOfChannels: 1,
      sampleRate: 16000,
      getChannelData: () => {
        const data = new Float32Array(16000);
        for (let i = 0; i < data.length; i++) data[i] = Math.sin((2 * Math.PI * 440 * i) / 16000) * 0.4;
        return data;
      },
    });
    await vi.runAllTimersAsync();

    const call = invoked.find((i) => i.cmd === 'transcribe');
    expect(call).toBeDefined();
    expect(call.args.args.segment).toBe('auto');
  });

  it('routes the copy confirmation through tamtama://panel-notice when no toast stack is present', async () => {
    // The PANEL fixture in this file has no #toast-stack -- the same shape
    // as the real widget window, where the stack exists but is hidden. A
    // toast raised straight into either draws into nothing; only routing
    // through notify()'s fallback reaches the user. FS-305: the fallback is
    // emitTo(['main']), never a broadcast -- a broadcast re-reaches the
    // widget and its notice listener kills a live take.
    const emitted = [];
    window.__TAURI__.event.emit = async (event, payload) => {
      emitted.push({ event, payload, target: 'broadcast' });
    };
    window.__TAURI__.event.emitTo = async (targets, event, payload) => {
      emitted.push({ event, payload, target: targets });
    };

    const ok = await voice.copyTextToClipboard('hello world');

    expect(ok).toBe(true);
    const notice = emitted.find((e) => e.event === 'tamtama://panel-notice');
    expect(notice).toBeDefined();
    expect(notice.payload.variant).toBe('success');
    expect(notice.target).toContain('main');
    expect(notice.target).not.toBe('broadcast');
  });
});
