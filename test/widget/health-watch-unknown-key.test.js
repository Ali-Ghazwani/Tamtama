import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';

// H1 rework (review D1): an UNKNOWN speech-key state must fail closed on every
// path that opens the microphone. refreshVoiceStatus() stores
// { ready: false, reason } on an IPC failure, so sttKeySet can go undefined
// while a keyed user's mic is held. Then a track-ended event or a live-mic
// health branch (ctx closed, engine missing, silence) used to warm the
// microphone again. Only a KNOWN false releases a held mic (a transient IPC
// failure must not drop a keyed user's warm mic); only a known true reopens one.

let takeLive;
let micLive;
let micEndedHandler;
let engineState;
let engineFrames;
let debugLines;

vi.mock('../../src/voice/voice.js', () => ({
  initVoice: () => {},
  startRecording: vi.fn(async () => 'started'),
  stopRecording: vi.fn(() => 'stopped'),
  cancelTake: vi.fn(async () => {}),
  setVoiceMode: () => {},
  setVoiceLanguage: () => {},
  getVoiceMode: () => 'raw',
  isTakeInProgress: vi.fn(() => takeLive),
  refreshVoiceStatus: async () => ({ ready: true }),
  warmMicrophone: vi.fn(async () => {
    micLive = true;
    return { getTracks: () => [] };
  }),
  releaseMicrophone: vi.fn(() => {
    micLive = false;
  }),
  lastTakeUsedStreaming: () => false,
  setMicEndedHandler: (fn) => {
    micEndedHandler = fn;
  },
  hasLiveMic: () => micLive,
  isTap: (downAt, upAt) => upAt - downAt < 300,
}));

vi.mock('../../src/audio/auto-stop.js', () => ({
  createAutoStopEngine: vi.fn(async () => ({
    setStream: vi.fn(),
    arm: vi.fn(async () => {}),
    disarm: vi.fn(),
    stop: vi.fn(),
    state: vi.fn(() => engineState),
    createAnalyserTap: vi.fn(() => ({ fftSize: 1024 })),
    prepareStreamTap: vi.fn(async () => {}),
    // Frames advance every poll with a zero noise floor: the silence shape.
    stats: vi.fn(() => ({ frames: (engineFrames += 100), noiseFloor: 0.00001 })),
  })),
  clampAutoStopSeconds: (s) => s,
}));

let store;
let voice;
let widget;

beforeEach(async () => {
  vi.resetModules();
  vi.clearAllMocks();
  vi.useFakeTimers();
  takeLive = false;
  micLive = true; // a keyed user's warm, held microphone
  micEndedHandler = null;
  engineState = 'running';
  engineFrames = 0;
  debugLines = [];
  globalThis.window = globalThis.window || {};
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        if (cmd === 'debug_log') debugLines.push(args.line);
        return null;
      },
    },
    event: { listen: async () => () => {} },
  };
  store = await import('../../src/core/store.js');
  store.setState({
    config: {
      ai: { sttProvider: 'soniox' },
      voice: { sttStreaming: true, defaultMode: 'raw', defaultLang: 'en' },
    },
  });
  voice = await import('../../src/voice/voice.js');
  widget = await import('../../src/widget/widget.js');
});

afterEach(() => {
  vi.useRealTimers();
});

// Unknown: the key property is absent, as after a failed status refresh.
const keyUnknown = () => store.setState({ voice: { ready: false, reason: 'core unavailable' } });
const keyKnown = (sttKeySet) => store.setState({ voice: { ready: true, sttKeySet } });
const bootEngine = () => widget.ensureAutoStopEngine({ id: 's1' });

describe('an unknown speech-key state fails closed', () => {
  it('13: a held mic whose track ends with the key unknown is not warmed again', async () => {
    keyUnknown();
    micEndedHandler();
    await vi.advanceTimersByTimeAsync(0);

    expect(voice.warmMicrophone).not.toHaveBeenCalled();
  });

  it('14a: key unknown, live mic, engine ctx closed at a tick -> no rewarm', async () => {
    await bootEngine();
    widget.bindAudioHealthWatch();
    keyUnknown();
    engineState = 'closed';

    await vi.advanceTimersByTimeAsync(31_000);

    expect(voice.warmMicrophone).not.toHaveBeenCalled();
  });

  it('14b: key unknown, live mic, no engine at a tick -> no rewarm', async () => {
    widget.bindAudioHealthWatch();
    keyUnknown();

    await vi.advanceTimersByTimeAsync(31_000);

    expect(voice.warmMicrophone).not.toHaveBeenCalled();
  });

  it('14c: key unknown, live mic, silence detected over two ticks -> no rewarm', async () => {
    await bootEngine();
    widget.bindAudioHealthWatch();
    keyUnknown();

    await vi.advanceTimersByTimeAsync(61_000);

    expect(voice.warmMicrophone).not.toHaveBeenCalled();
    expect(voice.releaseMicrophone).not.toHaveBeenCalled();
  });

  it('14d: key unknown, dead mic at a tick -> no health=dead diagnostic is logged', async () => {
    widget.bindAudioHealthWatch();
    micLive = false;
    keyUnknown();

    await vi.advanceTimersByTimeAsync(31_000);

    expect(debugLines.some((l) => l.startsWith('health=dead'))).toBe(false);
  });

  it('9b: no voice status ever loaded -> rewarm resolves false, it does not throw', async () => {
    await expect(widget.rewarmAudioStack('boot')).resolves.toBe(false);
    expect(voice.warmMicrophone).not.toHaveBeenCalled();
  });

  it('15: key unknown at a tick -> the held mic is NOT released', async () => {
    await bootEngine();
    widget.bindAudioHealthWatch();
    keyUnknown();

    await vi.advanceTimersByTimeAsync(91_000);

    expect(voice.releaseMicrophone).not.toHaveBeenCalled();
    expect(micLive).toBe(true);
  });

  it('16: key unknown, dead mic, then the key becomes true -> the next tick warms', async () => {
    widget.bindAudioHealthWatch();
    micLive = false;
    keyUnknown();
    await vi.advanceTimersByTimeAsync(31_000);
    expect(voice.warmMicrophone).not.toHaveBeenCalled();

    keyKnown(true);
    await vi.advanceTimersByTimeAsync(30_000);

    expect(voice.warmMicrophone).toHaveBeenCalledTimes(1);
  });

  it('17: boot with the key true still warms (guard)', async () => {
    keyKnown(true);
    micLive = false;

    await expect(widget.rewarmAudioStack('boot')).resolves.toBe(true);

    expect(voice.warmMicrophone).toHaveBeenCalledTimes(1);
  });

  it('18: an explicit take with the key false still reaches startRecording (guard, unchanged)', async () => {
    keyKnown(false);
    micLive = false;

    await widget.requestStartRecording({});

    expect(voice.startRecording).toHaveBeenCalledTimes(1);
  });
});
