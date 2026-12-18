import { describe, it, expect, beforeEach, vi } from 'vitest';

// Health back-off: a microphone that stays silent (a muted headset, a device
// that delivers only zeros) used to be released and reopened every minute
// for as long as the app ran. The contract: after each health rewarm the
// next waits 1, 2, then at most 5 minutes; a poll that hears real audio
// resets the wait; a device Windows reports as muted is not reopened at all.

const engineStats = { frames: 0, noiseFloor: 0 };
const warmTrack = { readyState: 'live', muted: false };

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
        if (cmd === 'get_config') return { general: { locale: 'en', theme: 'dark' }, voice: {} };
        if (cmd === 'voice_status') return { ready: true, sttKeySet: true };
        return null;
      },
    },
    event: { listen: async () => () => {} },
  };
}

function debugLines() {
  return invocations.filter((i) => i.cmd === 'debug_log').map((i) => i.args?.line || '');
}

const silenceRewarms = () => debugLines().filter((l) => /rewarm=ok reason=health-silence/.test(l)).length;

/** Advances one 30 s poll with the frames moving and the given floor. */
async function poll(floor) {
  engineStats.frames += 1500;
  engineStats.noiseFloor = floor;
  await vi.advanceTimersByTimeAsync(30_000);
}

async function boot() {
  (await import('../../src/core/store.js')).setState({ voice: { sttKeySet: true } });
  const voice = await import('../../src/voice/voice.js');
  voice.warmMicrophone.mockResolvedValue({ getTracks: () => [warmTrack], getAudioTracks: () => [warmTrack] });
  const widget = await import('../../src/widget/widget.js');
  await widget.rewarmAudioStack('boot');
  widget.bindAudioHealthWatch();
  return voice;
}

beforeEach(() => {
  vi.resetModules();
  engineStats.frames = 0;
  engineStats.noiseFloor = 0;
  warmTrack.muted = false;
  installTauri();
});

describe('health rewarm back-off', () => {
  it('spaces repeated silence rewarms out instead of one per minute', async () => {
    vi.useFakeTimers();
    try {
      await boot();
      // 20 minutes of digital silence: without back-off that is 20 rewarms.
      for (let i = 0; i < 40; i += 1) await poll(0);
      const rewarms = silenceRewarms();
      expect(rewarms).toBeGreaterThanOrEqual(3);
      expect(rewarms).toBeLessThanOrEqual(6);
      expect(debugLines().some((l) => /health=wait reason=health-silence/.test(l))).toBe(true);
    } finally {
      vi.useRealTimers();
    }
  });

  it('never waits more than 5 minutes between rewarms', async () => {
    vi.useFakeTimers();
    try {
      await boot();
      for (let i = 0; i < 40; i += 1) await poll(0);
      const before = silenceRewarms();
      // 5.5 more minutes of silence: at least one more rewarm at the cap.
      for (let i = 0; i < 11; i += 1) await poll(0);
      expect(silenceRewarms()).toBeGreaterThan(before);
    } finally {
      vi.useRealTimers();
    }
  });

  it('resets the wait once a poll hears real audio', async () => {
    vi.useFakeTimers();
    try {
      await boot();
      for (let i = 0; i < 20; i += 1) await poll(0); // back-off grows
      await poll(0.004); // the room is heard: the stack is healthy
      const before = silenceRewarms();
      await poll(0);
      await poll(0);
      expect(silenceRewarms(), 'the first silence after a healthy poll rewarms at once').toBe(before + 1);
    } finally {
      vi.useRealTimers();
    }
  });

  it('does not reopen a microphone Windows reports as muted', async () => {
    vi.useFakeTimers();
    try {
      const voice = await boot();
      const releasesAfterBoot = voice.releaseMicrophone.mock.calls.length;
      warmTrack.muted = true;
      for (let i = 0; i < 10; i += 1) await poll(0);
      expect(silenceRewarms()).toBe(0);
      expect(debugLines().some((l) => /health=skip reason=muted/.test(l))).toBe(true);
      expect(voice.releaseMicrophone.mock.calls.length).toBe(releasesAfterBoot);
    } finally {
      vi.useRealTimers();
    }
  });
});
