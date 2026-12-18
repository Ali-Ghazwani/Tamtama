import { describe, it, expect, vi, beforeEach } from 'vitest';

// Hostile seed 4: the closed-AudioContext rewarm branch builds a new engine
// and rebinds the SAME getUserMedia stream to it. The project's own
// documented platform constraint (widget.js engine docblock, auto-stop.js)
// is that a getUserMedia stream only ever feeds the first context that
// bound it — once that context closes, later contexts receive silence. The
// contract pinned here: when the health poll finds a closed context, the
// mic must be RELEASED before the rewarm re-acquires it, so the new context
// binds a fresh stream instead of a dead one.

const invocations = [];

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

const engines = [];
vi.mock('../../src/audio/auto-stop.js', () => ({
  createAutoStopEngine: vi.fn(async () => {
    const engine = {
      setStream: vi.fn(),
      state: vi.fn(() => 'running'),
      arm: vi.fn(async () => {}),
      disarm: vi.fn(),
      stop: vi.fn(),
      createStreamTap: vi.fn(async () => ({})),
      prepareStreamTap: vi.fn(async () => ({})),
      createAnalyserTap: vi.fn(() => ({ fftSize: 1024 })),
    };
    engines.push(engine);
    return engine;
  }),
  clampAutoStopSeconds: (s) => s,
}));

beforeEach(() => {
  invocations.length = 0;
  engines.length = 0;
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

describe('closed-context rewarm must release the poisoned mic binding (hostile seed 4)', () => {
  it('releases the microphone before re-acquiring on the closed-ctx path', async () => {
    (await import('../../src/core/store.js')).setState({ voice: { sttKeySet: true } }); // H1: a keyed user with a warm mic
    const { rewarmAudioStack, ensureAutoStopEngine } = await import('../../src/widget/widget.js');
    const voice = await import('../../src/voice/voice.js');
    const stream = { getTracks: () => [] };
    voice.warmMicrophone.mockResolvedValue(stream);
    await ensureAutoStopEngine(stream);
    engines[engines.length - 1].state.mockReturnValue('closed');

    voice.warmMicrophone.mockResolvedValue({ getTracks: () => [] });
    const ok = await rewarmAudioStack('health-ctx');

    expect(ok).toBe(true);
    expect(voice.releaseMicrophone).toHaveBeenCalled();
    expect(
      voice.releaseMicrophone.mock.invocationCallOrder[0],
      'the poisoned stream binding must be released BEFORE the rewarm re-acquires the mic',
    ).toBeLessThan(voice.warmMicrophone.mock.invocationCallOrder[voice.warmMicrophone.mock.invocationCallOrder.length - 1]);
    expect(engines.length).toBe(2, 'the closed engine is still replaced');
  });
});
