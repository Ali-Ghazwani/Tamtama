import { describe, it, expect, beforeEach, vi } from 'vitest';

// FS-303: the 30s audio-health poll ran unconditionally, including during a
// live take. Its silence branch fires rewarmAudioStack('health-silence'),
// which calls releaseMicrophone() -- the primitive that stops the LIVE
// take's tracks. A user quiet for a minute mid-dictation could have their
// recording killed by their own health poll. While a take is in progress
// the poll must stand down; between takes it must keep working.

let takeLive;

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
  warmMicrophone: vi.fn(async () => ({ getTracks: () => [] })),
  releaseMicrophone: vi.fn(),
  lastTakeUsedStreaming: () => false,
  setMicEndedHandler: () => {},
  hasLiveMic: () => true,
  isTap: (downAt, upAt) => upAt - downAt < 300,
}));

let engineFrames;

const engineMock = () => ({
  setStream: vi.fn(),
  arm: vi.fn(async () => {}),
  disarm: vi.fn(),
  stop: vi.fn(),
  state: vi.fn(() => 'running'),
  createAnalyserTap: vi.fn(() => ({ fftSize: 1024 })),
  prepareStreamTap: vi.fn(async () => {}),
  stats: vi.fn(() => ({ frames: (engineFrames += 100), noiseFloor: 0.00001 })),
});

vi.mock('../../src/audio/auto-stop.js', () => ({
  createAutoStopEngine: vi.fn(async () => engineMock()),
  clampAutoStopSeconds: (s) => s,
}));

beforeEach(async () => {
  vi.resetModules();
  vi.clearAllMocks();
  takeLive = false;
  engineFrames = 0;
  globalThis.window = globalThis.window || {};
  window.__TAURI__ = {
    core: {
      invoke: async () => null,
    },
    event: { listen: async () => () => {} },
  };
  const store = await import('../../src/core/store.js');
  store.setState({
    config: {
      ai: { sttProvider: 'soniox' },
      voice: { sttStreaming: true, defaultMode: 'raw', defaultLang: 'en' },
    },
  });
});

async function bootHealthWatch() {
  const widget = await import('../../src/widget/widget.js');
  await widget.ensureAutoStopEngine({ id: 's1' });
  widget.bindAudioHealthWatch();
  return widget;
}

describe('the audio-health poll during a live take', () => {
  it('stands down while a take is in progress', async () => {
    vi.useFakeTimers();
    try {
      const voice = await import('../../src/voice/voice.js');
      await bootHealthWatch();
      takeLive = true;

      await vi.advanceTimersByTimeAsync(91_000);

      expect(
        voice.releaseMicrophone,
        'the poll must not run the silence kill against a live take',
      ).not.toHaveBeenCalled();
      expect(voice.warmMicrophone).not.toHaveBeenCalled();
    } finally {
      vi.useRealTimers();
    }
  });

  it('still kills a dead stack between takes', async () => {
    (await import('../../src/core/store.js')).setState({ voice: { sttKeySet: true } }); // H1: a keyed user with a warm mic
    vi.useFakeTimers();
    try {
      const voice = await import('../../src/voice/voice.js');
      await bootHealthWatch();
      takeLive = false;

      await vi.advanceTimersByTimeAsync(61_000);

      expect(
        voice.releaseMicrophone,
        'the same silence shape outside a take must still rewarm',
      ).toHaveBeenCalled();
    } finally {
      vi.useRealTimers();
    }
  });
});
