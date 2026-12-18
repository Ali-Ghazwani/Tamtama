import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';

// R-28: the behaviour behind widget.test.js's boot-prewarm source check. At
// boot the widget opens the microphone only for a known speech key (H1), says
// why when it does not, and retries a failed status fetch once.

const status = vi.hoisted(() => ({ replies: [] }));

vi.mock('../../src/voice/voice.js', () => ({
  initVoice: () => {},
  startRecording: async () => 'stopped',
  stopRecording: vi.fn(() => 'stopped'),
  cancelTake: async () => {},
  setVoiceMode: () => {},
  setVoiceLanguage: () => {},
  getVoiceMode: () => 'raw',
  isTakeInProgress: () => false,
  refreshVoiceStatus: vi.fn(async () => status.replies.shift() ?? null),
  warmMicrophone: vi.fn(async () => ({ getTracks: () => [] })),
  releaseMicrophone: vi.fn(),
  lastTakeUsedStreaming: () => false,
  setMicEndedHandler: () => {},
  hasLiveMic: () => false,
  isTap: (downAt, upAt) => upAt - downAt < 300,
}));

vi.mock('../../src/audio/auto-stop.js', () => ({
  createAutoStopEngine: vi.fn(async () => ({
    setStream: vi.fn(),
    arm: vi.fn(async () => {}),
    disarm: vi.fn(),
    stop: vi.fn(),
    state: vi.fn(() => 'running'),
    createAnalyserTap: vi.fn(() => ({ fftSize: 1024 })),
    prepareStreamTap: vi.fn(async () => {}),
    stats: vi.fn(() => ({ frames: 1, noiseFloor: 0.5 })),
  })),
  clampAutoStopSeconds: (s) => s,
}));

let logged;

async function boot(replies, key) {
  status.replies = replies;
  const store = await import('../../src/core/store.js');
  store.setState({
    config: { ai: { sttProvider: 'soniox' }, voice: { defaultMode: 'raw', defaultLang: 'en' } },
    voice: { ready: true, sttKeySet: key },
  });
  await import('../../src/widget/widget.js');
  await vi.advanceTimersByTimeAsync(3000);
  return import('../../src/voice/voice.js');
}

beforeEach(() => {
  vi.resetModules();
  vi.clearAllMocks();
  vi.useFakeTimers();
  logged = [];
  globalThis.window = globalThis.window || {};
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        if (cmd === 'debug_log') logged.push(args?.line ?? args?.message ?? JSON.stringify(args));
        return null;
      },
    },
    event: { listen: async () => () => {}, emit: async () => {}, emitTo: async () => {} },
  };
});

afterEach(() => {
  vi.useRealTimers();
});

describe('the boot prewarm', () => {
  it('does not open the microphone without a speech key, and says why', async () => {
    const voice = await boot([{ ready: false, sttKeySet: false }], false);
    expect(voice.warmMicrophone).not.toHaveBeenCalled();
    expect(logged.join('\n')).toContain('warm=skip reason=no-key');
  });

  it('opens the microphone once for a configured install', async () => {
    const voice = await boot([{ ready: true, sttKeySet: true }], true);
    expect(voice.warmMicrophone).toHaveBeenCalledTimes(1);
  });

  it('retries a failed status fetch once before deciding', async () => {
    const voice = await boot([null, { ready: true, sttKeySet: true }], true);
    expect(logged.join('\n')).toContain('warm=skip reason=status-failed');
    expect(voice.warmMicrophone).toHaveBeenCalledTimes(1);
  });

  it('gives up after a second failed status fetch', async () => {
    const voice = await boot([null, null], true);
    expect(logged.join('\n')).toContain('warm=skip reason=status-failed-final');
    expect(voice.warmMicrophone).not.toHaveBeenCalled();
  });
});
