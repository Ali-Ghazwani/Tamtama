// H-07 (hostile audit 2026-10-15): upload providers -- the default Groq among
// them -- got no pre-roll and no release tail. Only streaming takes opened
// with the 300 ms before the press and kept recording 200 ms after release,
// while PRIVACY.md and SECURITY.md promised it for every take.
import { describe, it, expect, beforeEach, vi } from 'vitest';

const wavCalls = [];
vi.mock('../../src/audio/convert.js', () => ({
  blobToWav: async (blob, opts) => {
    wavCalls.push({ blob, opts });
    const out = new Blob(['wav'], { type: 'audio/wav' });
    out.hasSpeech = true;
    return out;
  },
}));

let voice;
let invoked;
let drainCalls;
let preRollFrames;
let engineReady;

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

function frame(value) {
  return new Int16Array(512).fill(value);
}

const tick = (ms = 0) => new Promise((r) => setTimeout(r, ms));
const transcribed = () => invoked.some((c) => c.cmd === 'transcribe');

beforeEach(async () => {
  vi.resetModules();
  wavCalls.length = 0;
  invoked = [];
  drainCalls = [];
  preRollFrames = [];
  engineReady = true;
  document.body.innerHTML = '<button id="widget-circle-btn"></button><div id="toast-stack" hidden></div>';

  globalThis.window = globalThis.window || {};
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        invoked.push({ cmd, args });
        if (cmd === 'voice_status') {
          return { ready: true, reason: '', sttKeySet: true, textKeySet: true, sttStreaming: false };
        }
        if (cmd === 'get_config') return {};
        if (cmd === 'transcribe') return { transcript: 'hello', processed: '' };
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
      ai: { sttProvider: 'groq' },
      general: { autoPaste: false, autoEnter: false },
      voice: { sttStreaming: true, defaultMode: 'raw', defaultLang: 'en', autoCopy: false },
    },
  });

  voice = await import('../../src/voice/voice.js');
  await voice.refreshVoiceStatus();
  voice.initVoice({
    onTranscribed: () => {},
    onError: () => {},
    getAudioEngine: () => (engineReady ? {
      drainPreRoll: (since) => {
        drainCalls.push(since);
        const out = preRollFrames;
        preRollFrames = [];
        return out;
      },
    } : null),
  });
});

describe('upload take pre-roll (H-07)', () => {
  it('drains from 300 ms before the press', async () => {
    expect(await voice.startRecording({ pressedAt: 1000 })).toBe('started');
    expect(drainCalls).toEqual([700]);
  });

  it('puts the pre-roll in front of the recording, oldest first', async () => {
    preRollFrames = [frame(16384), frame(-16384)];
    await voice.startRecording({ pressedAt: 1000 });
    voice.stopRecording();
    await tick(20);

    expect(wavCalls).toHaveLength(1);
    const lead = wavCalls[0].opts.lead;
    expect(lead).toBeInstanceOf(Float32Array);
    expect(lead.length).toBe(1024);
    expect(lead[0]).toBeCloseTo(0.5);
    expect(lead[1023]).toBeCloseTo(-0.5);
    expect(transcribed()).toBe(true);
  });

  it('a cold mic (no engine yet) records without a pre-roll', async () => {
    engineReady = false;
    await voice.startRecording({ pressedAt: 1000 });
    voice.stopRecording();
    await tick(20);
    expect(wavCalls[0].opts.lead).toBeUndefined();
    expect(transcribed()).toBe(true);
  });

  it('never reaches back past the end of the previous take', async () => {
    const now = vi.spyOn(performance, 'now');
    now.mockReturnValue(5000);
    await voice.startRecording({ pressedAt: 4900 });
    voice.stopRecording(); // the recorder ends at 5000
    await tick(20);

    now.mockReturnValue(5100);
    await voice.startRecording({ pressedAt: 5100 });
    expect(drainCalls).toEqual([4600, 5000]);
    now.mockRestore();
  });
});

describe('upload take release tail (H-07)', () => {
  it('keeps recording for the tail, then transcribes', async () => {
    await voice.startRecording({ pressedAt: 1000 });
    expect(voice.stopRecording({ tailMs: 200 })).toBe('stopped');
    await tick(100);
    expect(wavCalls).toHaveLength(0);
    expect(voice.isRecordingNow()).toBe(true);

    await tick(200);
    expect(wavCalls).toHaveLength(1);
    expect(transcribed()).toBe(true);
  });

  it('a plain stop stays immediate', async () => {
    await voice.startRecording({ pressedAt: 1000 });
    voice.stopRecording();
    await tick(20);
    expect(wavCalls).toHaveLength(1);
  });

  it('cancel during the tail never transcribes', async () => {
    await voice.startRecording({ pressedAt: 1000 });
    voice.stopRecording({ tailMs: 200 });
    await tick(10);
    await voice.cancelTake();
    await tick(300);
    expect(wavCalls).toHaveLength(0);
    expect(transcribed()).toBe(false);
  });
});

describe('a press inside the release tail (review R-05)', () => {
  it('ends the tail at once and starts the new take', async () => {
    await voice.startRecording({ pressedAt: 1000 });
    expect(voice.stopRecording({ tailMs: 200 })).toBe('stopped');
    await tick(50);

    expect(await voice.startRecording({ pressedAt: 1100 })).toBe('started');
    await tick(20);
    // The earlier take kept what it recorded and went to the provider.
    expect(wavCalls).toHaveLength(1);
    expect(voice.isRecordingNow()).toBe(true);

    voice.stopRecording();
    await tick(50);
    expect(wavCalls).toHaveLength(2);
  });
});

// A real MediaRecorder fires onstop asynchronously, after stop() returns.
class AsyncStopRecorder extends FakeMediaRecorder {
  stop() {
    this.state = 'inactive';
    setTimeout(() => {
      this.ondataavailable?.({ data: new Blob(['audio-data'], { type: 'audio/webm' }) });
      this.onstop?.();
    }, 15);
  }
}

describe('a press while the tail is being ended (review N-02, N-03)', () => {
  const startDuringTail = async () => {
    globalThis.MediaRecorder = AsyncStopRecorder;
    await voice.startRecording({ pressedAt: 1000 });
    voice.stopRecording({ tailMs: 200 });
    await tick(50);
    const before = voice.currentTakeId();
    const start = voice.startRecording({ pressedAt: 1100 }); // waits for the old onstop
    return { before, start };
  };

  it('a tap cancels the start it began; the earlier take is still transcribed', async () => {
    const { before, start } = await startDuringTail();
    expect(voice.isTakeInProgress()).toBe(true);
    expect(await voice.cancelTapTake(before)).toBe('cancelled');
    expect(await start).toBe('aborted');
    await tick(30);
    expect(voice.isTakeInProgress()).toBe(false);
    expect(wavCalls).toHaveLength(1);
  });

  it('a release (stop) during the wait stands the start down too', async () => {
    const { start } = await startDuringTail();
    expect(voice.stopRecording({ tailMs: 200 })).toBe('aborted');
    expect(await start).toBe('aborted');
    await tick(30);
    expect(voice.isTakeInProgress()).toBe(false);
  });

  it('Escape during the wait cancels at once, not after the 1 s bound', async () => {
    const { start } = await startDuringTail();
    const t0 = Date.now();
    await voice.cancelTake();
    expect(await start).toBe('aborted');
    expect(Date.now() - t0).toBeLessThan(200);
    await tick(50);
    expect(voice.isTakeInProgress()).toBe(false);
    expect(wavCalls).toHaveLength(0);
  });
});
