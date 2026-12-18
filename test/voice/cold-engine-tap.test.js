import { describe, it, expect, vi, beforeEach } from 'vitest';

// Hostile B1: a streaming take that starts while the shared engine is still
// being created must still get its audio tap. The no-argument
// ensureAutoStopEngine() call (voice.js's take-time ensureAudioEngine wiring)
// used to early-return null while creation was in flight, so the tap was
// never bound and the whole take recorded zero audio for the backend. The
// contract pinned here: a call without a stream JOINS the in-flight creation
// instead of reporting "no engine", and the health poll treats a warm mic
// with no engine as a dead stack worth rewarming.

let resolveCreation;

vi.mock('../../src/voice/voice.js', () => ({
  initVoice: () => {},
  startRecording: async () => {},
  stopRecording: vi.fn(() => 'stopped'),
  cancelTake: async () => {},
  setVoiceMode: () => {},
  setVoiceLanguage: () => {},
  getVoiceMode: () => 'raw',
  isTakeInProgress: () => false,
  refreshVoiceStatus: async () => ({ ready: true }),
  warmMicrophone: vi.fn(async () => null),
  releaseMicrophone: vi.fn(),
  lastTakeUsedStreaming: () => false,
  setMicEndedHandler: () => {},
  hasLiveMic: () => true,
  isTap: (downAt, upAt) => upAt - downAt < 300,
}));

vi.mock('../../src/audio/auto-stop.js', () => ({
  createAutoStopEngine: vi.fn(
    () =>
      new Promise((resolve) => {
        resolveCreation = resolve;
      }),
  ),
  clampAutoStopSeconds: (s) => s,
}));

const invocations = [];

beforeEach(() => {
  vi.resetModules();
  resolveCreation = null;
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
});

describe('cold engine: take-time no-arg ensureAutoStopEngine', () => {
  it('joins the in-flight creation instead of resolving null', async () => {
    const { ensureAutoStopEngine } = await import('../../src/widget/widget.js');
    const voice = await import('../../src/voice/voice.js');
    const stream = { getTracks: () => [] };

    const startedWithStream = ensureAutoStopEngine(stream);
    const joinedNoArg = ensureAutoStopEngine();

    expect(resolveCreation, 'creation must be in flight').toBeTypeOf('function');
    const engine = { setStream: vi.fn(), state: () => 'running' };
    resolveCreation(engine);
    const [fromStream, fromNoArg] = await Promise.all([startedWithStream, joinedNoArg]);

    expect(fromStream).toBe(engine);
    expect(fromNoArg, 'a take starting mid-creation must receive the engine, not null').toBe(engine);
    expect(voice.warmMicrophone).not.toHaveBeenCalled();
  });

  it('health poll rewarms a warm mic with no engine', async () => {
    (await import('../../src/core/store.js')).setState({ voice: { sttKeySet: true } }); // H1: a keyed user with a warm mic
    vi.useFakeTimers();
    try {
      const widget = await import('../../src/widget/widget.js');
      const voice = await import('../../src/voice/voice.js');
      widget.bindAudioHealthWatch();
      voice.warmMicrophone.mockResolvedValue({ getTracks: () => [] });

      await vi.advanceTimersByTimeAsync(30_100);
      resolveCreation?.({ setStream: vi.fn(), state: () => 'running' });
      await vi.advanceTimersByTimeAsync(0);

      const rewarmLines = invocations
        .filter((i) => i.cmd === 'debug_log')
        .map((i) => i.args?.line)
        .filter((l) => /^rewarm=ok reason=/.test(l));
      expect(
        rewarmLines.length,
        'a warm mic with a missing engine is a dead stack; the poll must rewarm it',
      ).toBeGreaterThan(0);
    } finally {
      vi.useRealTimers();
    }
  });
});
