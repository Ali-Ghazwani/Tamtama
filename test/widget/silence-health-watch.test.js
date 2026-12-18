import { describe, it, expect, beforeEach, vi } from 'vitest';

// HC-FRZ (field 2026-09-26): the mic delivered pure digital silence for
// 8.7 hours (frames flowing at real rate, noise floor 0.0000) and nothing
// detected it — every health check passed, the day's takes produced
// nothing, and the click-time flood froze the whole machine. The contract:
// the 30s health poll treats "frames advancing + floor at absolute zero +
// live mic" as a poisoned stream binding (two consecutive polls = 60 s of
// digital silence) and rewarms WITH a microphone release — rebinding the
// same stream is the documented permanent-silence trap, so only a fresh
// acquisition can cure it.

const engineStats = { frames: 0, noiseFloor: 0.0000 };

vi.mock('../../src/voice/voice.js', () => ({
  initVoice: () => {},
  startRecording: vi.fn(async () => 'started'),
  stopRecording: vi.fn(() => 'stopped'),
  cancelTake: vi.fn(async () => {}),
  setVoiceMode: () => {},
  setVoiceLanguage: () => {},
  getVoiceMode: () => 'raw',
  isTakeInProgress: vi.fn(() => false),
  refreshVoiceStatus: async () => ({ ready: true, sttKeySet: true }),
  warmMicrophone: vi.fn(async () => null),
  releaseMicrophone: vi.fn(),
  lastTakeUsedStreaming: () => false,
  setMicEndedHandler: () => {},
  hasLiveMic: () => true,
  isTap: (downAt, upAt) => upAt - downAt < 300,
}));

vi.mock('../../src/audio/auto-stop.js', async (importOriginal) => {
  const actual = await importOriginal();
  return {
    ...actual,
    createAutoStopEngine: vi.fn(async () => ({
      setStream: vi.fn(),
      state: vi.fn(() => 'running'),
      stats: vi.fn(() => ({ ...engineStats })),
      arm: vi.fn(async () => {}),
      disarm: vi.fn(),
      stop: vi.fn(),
      createStreamTap: vi.fn(async () => ({})),
      prepareStreamTap: vi.fn(async () => ({})),
      createAnalyserTap: vi.fn(() => ({ fftSize: 1024 })),
    })),
  };
});

const invocations = [];

function installTauri() {
  invocations.length = 0;
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        invocations.push({ cmd, args });
        if (cmd === 'get_config') {
          return { general: { locale: 'en', theme: 'dark' }, voice: {} };
        }
        if (cmd === 'voice_status') {
          return { ready: true, sttKeySet: true };
        }
        return null;
      },
    },
    event: { listen: async () => () => {} },
  };
}

beforeEach(() => {
  vi.resetModules();
  engineStats.frames = 0;
  engineStats.noiseFloor = 0.0000;
  installTauri();
});

describe('the health poll detects a poisoned (pure-silence) mic binding', () => {
  it('rewarms with a mic release after 60s of digital silence with live frames', async () => {
    (await import('../../src/core/store.js')).setState({ voice: { sttKeySet: true } }); // H1: a keyed user with a warm mic
    vi.useFakeTimers();
    try {
      const voiceMod = await import('../../src/voice/voice.js');
      voiceMod.warmMicrophone.mockResolvedValue({ getTracks: () => [] });
      const widget = await import('../../src/widget/widget.js');
      const voice = await import('../../src/voice/voice.js');
      widget.bindAudioHealthWatch();

      engineStats.noiseFloor = 0.0000;
      await vi.advanceTimersByTimeAsync(30_100);
      engineStats.frames = 4000;
      await vi.advanceTimersByTimeAsync(30_100);
      engineStats.frames = 8000;

      const debugLines = invocations
        .filter((i) => i.cmd === 'debug_log')
        .map((i) => i.args?.line);
      expect(debugLines.some((l) => /health=dead reason=silence/.test(l))).toBe(true);
      expect(
        voice.releaseMicrophone,
        'a poisoned binding must be released before re-acquiring (rebinding the same stream is the documented silence trap)',
      ).toHaveBeenCalled();
      expect(voice.releaseMicrophone.mock.invocationCallOrder[0]).toBeLessThan(
        voice.warmMicrophone.mock.invocationCallOrder[voice.warmMicrophone.mock.invocationCallOrder.length - 1],
      );
    } finally {
      vi.useRealTimers();
    }
  });

  it('does not rewarm for a healthy floor', async () => {
    vi.useFakeTimers();
    try {
      const voiceMod = await import('../../src/voice/voice.js');
      voiceMod.warmMicrophone.mockResolvedValue({ getTracks: () => [] });
      const widget = await import('../../src/widget/widget.js');
      const voice = await import('../../src/voice/voice.js');
      widget.bindAudioHealthWatch();
      const releasesAfterBoot = voice.releaseMicrophone.mock.calls.length;

      engineStats.noiseFloor = 0.004;
      engineStats.frames = 1000;
      await vi.advanceTimersByTimeAsync(30_100);
      engineStats.frames = 5000;
      await vi.advanceTimersByTimeAsync(30_100);

      const debugLines = invocations
        .filter((i) => i.cmd === 'debug_log')
        .map((i) => i.args?.line);
      expect(debugLines.some((l) => /health=dead reason=silence/.test(l))).toBe(false);
      expect(voice.releaseMicrophone.mock.calls.length).toBe(releasesAfterBoot);
    } finally {
      vi.useRealTimers();
    }
  });
});
