import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';

// H1 (privacy): with no speech-to-text key the app never opens the
// microphone. prewarmAtBoot honoured that, but the 30 s audio-health poll saw
// `hasLiveMic() === false` and rewarmed the mic anyway (log: warm=skip
// reason=no-key, then 30 s later health=dead reason=mic, then warm=ok).

let takeLive;
let micLive;
let micEndedHandler;

vi.mock('../../src/voice/voice.js', () => ({
  initVoice: () => {},
  startRecording: async () => 'stopped',
  stopRecording: vi.fn(() => 'stopped'),
  cancelTake: async () => {},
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

const engineMock = () => ({
  setStream: vi.fn(),
  arm: vi.fn(async () => {}),
  disarm: vi.fn(),
  stop: vi.fn(),
  state: vi.fn(() => 'running'),
  createAnalyserTap: vi.fn(() => ({ fftSize: 1024 })),
  prepareStreamTap: vi.fn(async () => {}),
  stats: vi.fn(() => ({ frames: 1, noiseFloor: 0.5 })),
});

vi.mock('../../src/audio/auto-stop.js', () => ({
  createAutoStopEngine: vi.fn(async () => engineMock()),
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
  micLive = false;
  micEndedHandler = null;
  globalThis.window = globalThis.window || {};
  window.__TAURI__ = {
    core: { invoke: async () => null },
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
  await widget.ensureAutoStopEngine({ id: 's1' });
  widget.bindAudioHealthWatch();
});

afterEach(() => {
  vi.useRealTimers();
});

const setKey = (sttKeySet) => store.setState({ voice: { ready: true, sttKeySet } });

describe('the audio-health poll never opens the microphone without a speech key', () => {
  it('6: no key -> no getUserMedia/warm at 31 s, 61 s or 5 minutes', async () => {
    setKey(false);

    await vi.advanceTimersByTimeAsync(31_000);
    expect(voice.warmMicrophone).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(30_000);
    expect(voice.warmMicrophone).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(5 * 60_000);

    expect(voice.warmMicrophone).not.toHaveBeenCalled();
    expect(micLive).toBe(false);
  });

  it('7: the key arrives later -> the next tick warms the microphone', async () => {
    setKey(false);
    await vi.advanceTimersByTimeAsync(31_000);
    expect(voice.warmMicrophone).not.toHaveBeenCalled();

    setKey(true);
    await vi.advanceTimersByTimeAsync(30_000);

    expect(voice.warmMicrophone).toHaveBeenCalledTimes(1);
    expect(micLive).toBe(true);
  });

  it('8: with a key a dead mic is rewarmed at the tick, as before', async () => {
    setKey(true);

    await vi.advanceTimersByTimeAsync(31_000);

    expect(voice.warmMicrophone).toHaveBeenCalledTimes(1);
  });

  it('9: an unknown key state (status not loaded / not a boolean) fails closed', async () => {
    await vi.advanceTimersByTimeAsync(31_000);
    expect(voice.warmMicrophone).not.toHaveBeenCalled();

    store.setState({ voice: { ready: true, sttKeySet: 'yes' } });
    await vi.advanceTimersByTimeAsync(60_000);
    store.setState({ voice: { ready: true, sttKeySet: undefined } });
    await vi.advanceTimersByTimeAsync(60_000);

    expect(voice.warmMicrophone).not.toHaveBeenCalled();
  });

  it('10: removing the key releases the held microphone and later ticks do not reopen it', async () => {
    setKey(true);
    micLive = true;
    await vi.advanceTimersByTimeAsync(31_000);
    expect(voice.releaseMicrophone).not.toHaveBeenCalled();

    setKey(false);
    await vi.advanceTimersByTimeAsync(30_000);
    expect(voice.releaseMicrophone).toHaveBeenCalledTimes(1);
    expect(micLive).toBe(false);

    await vi.advanceTimersByTimeAsync(5 * 60_000);

    expect(voice.warmMicrophone).not.toHaveBeenCalled();
    expect(voice.releaseMicrophone).toHaveBeenCalledTimes(1);
  });

  it('F-58: the release helper closes a held microphone at once, never mid-take', () => {
    micLive = true;
    setKey(false);
    takeLive = true;
    expect(widget.releaseWarmMicIfKeyGone('key-removed')).toBe(false);
    expect(voice.releaseMicrophone).not.toHaveBeenCalled();
    takeLive = false;
    expect(widget.releaseWarmMicIfKeyGone('key-removed')).toBe(true);
    expect(voice.releaseMicrophone).toHaveBeenCalledTimes(1);
    setKey(true);
    micLive = true;
    expect(widget.releaseWarmMicIfKeyGone('key-removed')).toBe(false);
  });

  it('F-58: the config listener refreshes the key state and releases at once', async () => {
    const { widgetFile } = await import('./widget-source.js');
    const src = widgetFile('listeners.js');
    const at = src.indexOf("listen('tamtama://config'");
    expect(at).toBeGreaterThan(-1);
    const body = src.slice(at, src.indexOf('});', src.indexOf('syncEnterToggle();', at)));
    expect(body).toMatch(/await refreshVoiceStatus\(\);\s*releaseWarmMicIfKeyGone\('key-removed'\)/);
  });

  it('10b: no key and no held microphone -> nothing is released either', async () => {
    setKey(false);
    await vi.advanceTimersByTimeAsync(61_000);
    expect(voice.releaseMicrophone).not.toHaveBeenCalled();
  });

  it('12: a take in progress keeps the early return, even when the key was removed', async () => {
    setKey(false);
    micLive = true;
    takeLive = true;

    await vi.advanceTimersByTimeAsync(91_000);

    expect(voice.releaseMicrophone).not.toHaveBeenCalled();
    expect(voice.warmMicrophone).not.toHaveBeenCalled();
  });

  it('the track-ended rewarm does not reopen the microphone without a key', async () => {
    setKey(false);

    micEndedHandler();
    await vi.advanceTimersByTimeAsync(0);

    expect(voice.warmMicrophone).not.toHaveBeenCalled();
  });

  it('the track-ended rewarm still runs with a key', async () => {
    setKey(true);

    micEndedHandler();
    await vi.advanceTimersByTimeAsync(0);

    expect(voice.warmMicrophone).toHaveBeenCalledTimes(1);
  });

  it('rewarmAudioStack itself refuses to warm without a key and reports it', async () => {
    setKey(false);

    await expect(widget.rewarmAudioStack('boot')).resolves.toBe(false);

    expect(voice.warmMicrophone).not.toHaveBeenCalled();
  });
});

// R-28: the behaviour behind the config-listener source check above.
describe('a config change that removes the speech key', () => {
  it('releases a held microphone at once, and never mid-take', async () => {
    const handlers = {};
    window.__TAURI__ = {
      core: { invoke: async () => null },
      event: {
        listen: async (name, fn) => {
          handlers[name] = fn;
          return () => {};
        },
        emit: async () => {},
        emitTo: async () => {},
      },
    };
    vi.resetModules();
    store = await import('../../src/core/store.js');
    voice = await import('../../src/voice/voice.js');
    widget = await import('../../src/widget/widget.js');
    await vi.advanceTimersByTimeAsync(100);
    expect(handlers['tamtama://config'], 'the widget listens for config changes').toBeTypeOf('function');

    voice.releaseMicrophone.mockClear();
    setKey(false);
    micLive = true;
    takeLive = true;
    await handlers['tamtama://config']({ payload: {} });
    expect(voice.releaseMicrophone).not.toHaveBeenCalled();

    takeLive = false;
    await handlers['tamtama://config']({ payload: {} });
    expect(voice.releaseMicrophone).toHaveBeenCalledTimes(1);
  });
});
