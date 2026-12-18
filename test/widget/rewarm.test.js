import { describe, it, expect, vi, beforeEach } from 'vitest';

const invocations = [];

// The rewarm path lives in widget.js, whose module boots on import. Mock the
// heavy deps (same harness as widget-enter-toggle.test.js) so the test drives
// rewarmAudioStack without live media devices.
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

const debugLines = () => invocations.filter((i) => i.cmd === 'debug_log').map((i) => i.args?.line);

beforeEach(() => {
  installTauri();
});

describe('rewarmAudioStack', () => {
  it('rebinds a healthy engine to the new stream and tap, naming the trigger in the log', async () => {
    (await import('../../src/core/store.js')).setState({ voice: { sttKeySet: true } }); // H1: a keyed user with a warm mic
    const { rewarmAudioStack, ensureAutoStopEngine } = await import('../../src/widget/widget.js');
    const { warmMicrophone } = await import('../../src/voice/voice.js');
    const firstStream = { getTracks: () => [] };
    warmMicrophone.mockResolvedValue(firstStream);
    await ensureAutoStopEngine(firstStream);
    const enginesBefore = engines.length;

    const secondStream = { getTracks: () => [] };
    warmMicrophone.mockResolvedValue(secondStream);
    const ok = await rewarmAudioStack('track-ended');

    expect(ok).toBe(true);
    expect(engines.length).toBe(enginesBefore, 'a healthy engine is reused, not recreated');
    const engine = engines[engines.length - 1];
    expect(engine.setStream).toHaveBeenCalledWith(secondStream);
    // F10: the rewarm preloads the tap WITHOUT rebinding it — the old
    // createStreamTap(() => {}) replaced voice.js's live take callback with
    // a no-op and silenced every later streaming take.
    expect(engine.prepareStreamTap).toHaveBeenCalled();
    expect(engine.createStreamTap).not.toHaveBeenCalled();
    expect(debugLines().some((l) => /^rewarm=ok reason=track-ended/.test(l))).toBe(true);
  });

  it('reports a failed rebuild instead of swallowing it', async () => {
    (await import('../../src/core/store.js')).setState({ voice: { sttKeySet: true } }); // H1: a keyed user with a warm mic
    const { rewarmAudioStack } = await import('../../src/widget/widget.js');
    const { warmMicrophone } = await import('../../src/voice/voice.js');
    warmMicrophone.mockResolvedValue(null);

    const ok = await rewarmAudioStack('health-mic');

    expect(ok).toBe(false);
    expect(debugLines()).toContain('rewarm=failed reason=health-mic');
  });

  it('replaces an engine whose AudioContext closed, releasing the poisoned mic binding first', async () => {
    (await import('../../src/core/store.js')).setState({ voice: { sttKeySet: true } }); // H1: a keyed user with a warm mic
    const { rewarmAudioStack, ensureAutoStopEngine } = await import('../../src/widget/widget.js');
    const voice = await import('../../src/voice/voice.js');
    const stream = { getTracks: () => [] };
    voice.warmMicrophone.mockResolvedValue(stream);
    await ensureAutoStopEngine(stream);
    engines[engines.length - 1].state.mockReturnValue('closed');
    const enginesBefore = engines.length;

    await rewarmAudioStack('health-ctx');

    expect(engines.length).toBe(enginesBefore + 1, 'a closed context must not be reused');
    expect(engines[engines.length - 1].state()).toBe('running');
    // The closed context poisoned the stream's binding — a getUserMedia
    // stream only feeds the first context that bound it, so the rewarm must
    // release the mic before re-acquiring, not rebind the same stream.
    expect(voice.releaseMicrophone).toHaveBeenCalled();
    expect(voice.releaseMicrophone.mock.invocationCallOrder[0]).toBeLessThan(
      voice.warmMicrophone.mock.invocationCallOrder[voice.warmMicrophone.mock.invocationCallOrder.length - 1],
    );
    expect(debugLines().some((l) => /^rewarm=ok reason=health-ctx/.test(l))).toBe(true);
  });
});

describe('mic ended hook (real voice module)', () => {
  it('fires the registered handler and logs when the live mic dies', async () => {
    vi.resetModules();
    vi.doUnmock('../../src/voice/voice.js');
    invocations.length = 0;
    const listeners = {};
    const track = {
      kind: 'audio',
      readyState: 'live',
      getSettings: () => ({}),
      applyConstraints: vi.fn(async () => {}),
      stop: vi.fn(),
      addEventListener: (evt, fn) => {
        listeners[evt] = fn;
      },
    };
    navigator.mediaDevices = {
      getUserMedia: vi.fn(async () => ({
        getTracks: () => [track],
        getAudioTracks: () => [track],
      })),
    };
    const voice = await import('../../src/voice/voice.js');
    const onEnded = vi.fn();
    voice.setMicEndedHandler(onEnded);
    await voice.warmMicrophone();

    track.readyState = 'ended';
    listeners.ended();

    expect(onEnded).toHaveBeenCalled();
    expect(debugLines()).toContain('mic ended');
    expect(voice.hasLiveMic()).toBe(false, 'a ended track is not live');
  });
});
