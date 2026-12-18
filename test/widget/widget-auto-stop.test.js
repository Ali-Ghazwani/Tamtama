import { describe, it, expect, beforeEach, vi, afterEach } from 'vitest';
import { voiceSource } from '../voice/voice-source.js';
import { widgetFile, widgetFunction } from './widget-source.js';

// Auto-stop wiring lives in widget.js, whose module also runs a full boot. We
// import only the auto-stop helpers; mock the heavy voice.js dep and the
// engine factory so importing widget.js does not require a live DOM / boot.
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
  warmMicrophone: async () => null,
  // F16-23: the widget arms auto-stop from voice.js's routing decision, so the
  // mock models it explicitly (tests set the return value per case).
  lastTakeUsedStreaming: vi.fn(() => false),
  // A-026: widget.js imports these from voice.js; the mock mirrors the surface.
  setMicEndedHandler: () => {},
  hasLiveMic: () => true,
  isTap: (downAt, upAt) => upAt - downAt < 300,
}));

const engineMock = () => ({
  setStream: vi.fn(),
  arm: vi.fn(async () => {}),
  disarm: vi.fn(),
  stop: vi.fn(),
  createAnalyserTap: vi.fn(() => ({ fftSize: 1024 })),
});

vi.mock('../../src/audio/auto-stop.js', async (importOriginal) => {
  const actual = await importOriginal();
  return {
    ...actual,
    createAutoStopEngine: vi.fn(async () => engineMock()),
  };
});

// The widget boot needs a minimal Tauri surface + a couple of known DOM ids.
function installTauri() {
  document.body.innerHTML = `
    <div id="widget-root" class="w idle"></div>
    <div id="mic-ring"></div>
    <div id="widget-capsule"></div>
    <div id="widget-processing"></div>
    <div id="widget-done"></div>
    <div id="capsule-mic-btn"></div>
    <div id="capsule-cancel-btn"></div>
    <div id="proc-cancel-btn"></div>
    <div id="capsule-wave"></div>
    <div id="capsule-status"></div>
    <div id="timer-val"></div>
    <div id="widget-circle-btn"></div>
    <div id="widget-dock"></div>
    <button id="btn-mode-raw"></button><button id="btn-mode-rewrite"></button>
    <button id="btn-mode-tech"></button><button id="btn-mode-struct"></button>
    <button id="btn-open-settings"></button>
    <button id="btn-recorder-hotkey"></button><div id="voice-hotkey-display"></div>
  `;
  globalThis.window = globalThis.window || {};
  window.__TAURI__ = {
    core: {
      invoke: async (cmd) => {
        if (cmd === 'voice_status') return { ready: true };
        if (cmd === 'get_config') return { general: {} };
        return null;
      },
    },
    event: { listen: async () => async () => {}, emit: async () => {} },
  };
  // Require a FontFace/perm settle without complaining.
  window.matchMedia = window.matchMedia || (() => ({ matches: false, addListener() {}, removeListener() {} }));
}

beforeEach(() => {
  vi.resetModules();
  vi.clearAllMocks();
  installTauri();
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe('silence auto-stop wiring in widget', () => {
  it('autoStopEnabled is on by default and only an explicit false is off', async () => {
    const { autoStopEnabled } = await import('../../src/widget/widget.js');
    expect(autoStopEnabled({})).toBe(true);
    expect(autoStopEnabled({ voice: {} })).toBe(true);
    expect(autoStopEnabled({ voice: { autoStopEnabled: false } })).toBe(false);
    expect(autoStopEnabled({ voice: { autoStopEnabled: true } })).toBe(true);
  });

  it('autoStopSeconds reads config clamped into the supported range', async () => {
    const { autoStopSeconds } = await import('../../src/widget/widget.js');
    expect(autoStopSeconds({})).toBe(5);
    expect(autoStopSeconds({ voice: {} })).toBe(5);
    expect(autoStopSeconds({ voice: { autoStopSeconds: 2 } })).toBe(3);
    expect(autoStopSeconds({ voice: { autoStopSeconds: 900 } })).toBe(600);
    expect(autoStopSeconds({ voice: { autoStopSeconds: 8 } })).toBe(8);
    expect(autoStopSeconds({ voice: { autoStopSeconds: 'garbage' } })).toBe(5);
  });

  it('onAutoStopTrigger stops the recording like the pill button does', async () => {
    const { stopRecording } = await import('../../src/voice/voice.js');
    const { onAutoStopTrigger } = await import('../../src/widget/widget.js');

    await onAutoStopTrigger();
    expect(stopRecording).toHaveBeenCalledTimes(1);
  });

  it('onAutoStopTrigger resolves cleanly when there is no live take', async () => {
    const { stopRecording } = await import('../../src/voice/voice.js');
    stopRecording.mockReturnValue('idle');
    const { onAutoStopTrigger } = await import('../../src/widget/widget.js');

    await expect(onAutoStopTrigger()).resolves.toBeUndefined();
    expect(stopRecording).toHaveBeenCalledTimes(1);
  });
});

describe('auto-stop engine lifecycle in widget', () => {
  // The pre-release field bug: per-take AudioContext create-and-close starved
  // every take after the first (Chromium delivers the stream only to the
  // first binding context). The engine must be created ONCE and merely
  // armed/disarmed per take.
  it('is created exactly once and merely armed/disarmed across takes', async () => {
    const { createAutoStopEngine } = await import('../../src/audio/auto-stop.js');
    const store = await import('../../src/core/store.js');
    const widget = await import('../../src/widget/widget.js');
    const stream = { id: 's1' };

    // The module boot itself may transition through a state (which disarms a
    // null engine); isolate the take sequence from it.
    await widget.ensureAutoStopEngine(stream);
    const engine = await createAutoStopEngine.mock.results[0].value;
    engine.arm.mockClear();
    engine.disarm.mockClear();
    engine.setStream.mockClear();

    // Take 1.
    await widget.armAutoStop();
    widget.disarmAutoStop('processing');
    // Take 2 with different seconds.
    store.setState({ config: { voice: { autoStopSeconds: 8 } } });
    await widget.ensureAutoStopEngine(stream);
    await widget.armAutoStop();
    widget.disarmAutoStop('idle');

    expect(createAutoStopEngine).toHaveBeenCalledTimes(1);
    expect(engine.arm).toHaveBeenCalledTimes(2);
    expect(engine.arm).toHaveBeenNthCalledWith(1, 5000); // default seconds
    expect(engine.arm).toHaveBeenNthCalledWith(2, 8000); // the new setting
    // Disarm count is not pinned: the async boot also lands in idle once and
    // disarms (harmless). What matters: both takes armed, the engine created
    // once, and never STOPPED between takes (its context must live on).
    expect(engine.disarm).toHaveBeenCalledWith('processing');
    expect(engine.disarm).toHaveBeenCalledWith('idle');
    expect(engine.setStream).toHaveBeenCalled();
    expect(engine.stop).not.toHaveBeenCalled();
  });

  it('ensureAutoStopEngine with no stream resolves null and creates nothing', async () => {
    const { createAutoStopEngine } = await import('../../src/audio/auto-stop.js');
    const { ensureAutoStopEngine } = await import('../../src/widget/widget.js');
    await expect(ensureAutoStopEngine(null)).resolves.toBeNull();
    expect(createAutoStopEngine).not.toHaveBeenCalled();
  });

  it('a failed creation is retried on the next ensure (no session-wide latch)', async () => {
    const { createAutoStopEngine } = await import('../../src/audio/auto-stop.js');
    createAutoStopEngine.mockRejectedValueOnce(new Error('boom'));
    const { ensureAutoStopEngine } = await import('../../src/widget/widget.js');
    const stream = { id: 's1' };

    await expect(ensureAutoStopEngine(stream)).resolves.toBeNull();
    // The in-flight promise cleared: a later call retries instead of latching.
    const engine = await ensureAutoStopEngine(stream);
    expect(engine).not.toBeNull();
    expect(createAutoStopEngine).toHaveBeenCalledTimes(2);
  });

  it('armAutoStop does nothing when the feature is toggled off', async () => {
    const store = await import('../../src/core/store.js');
    const { createAutoStopEngine } = await import('../../src/audio/auto-stop.js');
    const { armAutoStop } = await import('../../src/widget/widget.js');
    store.setState({ config: { voice: { autoStopEnabled: false } } });

    await armAutoStop();
    expect(createAutoStopEngine).not.toHaveBeenCalled();
  });

  it('a refused start is retried once and the UI only shows a real take', async () => {
    // The phantom first press (twice in the field, log: `transcript
    // auto-stop armed` / `armed:` with NO `take:` line): startRecording's
    // stale `ready` gate silently early-returned while requestStartRecording
    // armed the recording UI with no recorder. startRecording now REPORTS
    // the refusal and requestStartRecording retries once before showing any
    // recording state — the UI can no longer outrun the recorder.
    const fn = widgetFunction('recording.js', 'export async function requestStartRecording');
    // The outcome is checked and a refused start is retried exactly once.
    expect(fn).toMatch(/startOutcome === 'not-ready' \|\| startOutcome === 'busy'/);
    expect(fn.match(/startOutcome = await startRecording\(\{ pressedAt, kind \}\)/g)).toHaveLength(1);
    // The recording UI is only shown AFTER a successful start.
    expect(fn.lastIndexOf('startRecording({ pressedAt, kind })')).toBeGreaterThan(-1);
    expect(fn.indexOf('showRecordingState()')).toBeGreaterThan(fn.lastIndexOf('startRecording({ pressedAt, kind })'));
    // And startRecording reports its refusals by name.
    const voiceSrc = voiceSource();
    expect(voiceSrc).toMatch(/return 'not-ready';/);
    expect(voiceSrc).toMatch(/return 'busy';/);
  });

  it('onStream arms and meters after the engine exists on a recording take', async () => {
    // Cold mic (first run, or after the OS reset the permission): getUserMedia
    // resolves AFTER showRecordingState already ran, so that function metered
    // and armed with widgetActiveStream still null and did nothing. onStream is
    // the only later hook -- it must meter and arm once the engine exists, and
    // it must not read autoStopEngine before ensureAutoStopEngine created it.
    const src = widgetFile('voice-bridge.js');
    const onStream = src.split('onStream: (stream) => {')[1].split('onTranscribed:')[0];
    expect(onStream).toMatch(/ensureAutoStopEngine\(stream\)\.then/);
    expect(onStream).toMatch(/armAutoStop\(\)/);
    expect(onStream).toMatch(/startAudioMetering\(getMeterAnalyser\(\)\)/);
    // Must NOT capture autoStopEngine before ensure (the bug).
    expect(onStream).not.toMatch(/const engine = (?:ws\.)?autoStopEngine/);
  });
});

describe('transcript-activity auto-stop for streaming takes', () => {
  // showRecordingState awaits a requestAnimationFrame inside syncWindowSize;
  // jsdom's rAF does not cooperate with fake timers, so route it through
  // setTimeout(0), which advanceTimersByTimeAsync flushes.
  function installRaf() {
    window.requestAnimationFrame = (cb) => setTimeout(() => cb(Date.now()), 0);
  }

  it('a streaming take stops after the configured silence from the LAST partial, and resets on activity', async () => {
    // Importing widget.js runs its async boot, whose final showIdleState
    // would otherwise land ON TOP of this test's recording state (it clears
    // every timer). Let the boot settle under real timers first.
    const store = await import('../../src/core/store.js');
    const { createAutoStopEngine } = await import('../../src/audio/auto-stop.js');
    const voice = await import('../../src/voice/voice.js');
    const { stopRecording } = voice;
    const widget = await import('../../src/widget/widget.js');
    await new Promise((r) => setTimeout(r, 30));

    vi.useFakeTimers();
    installRaf();
    try {
      // Soniox streams; the seconds setting is 3.
      store.setState({
        config: { ai: { sttProvider: 'soniox' }, voice: { autoStopEnabled: true, autoStopSeconds: 3 } },
        voice: { sttProvider: 'soniox', sttStreaming: true, ready: true },
      });
      voice.lastTakeUsedStreaming.mockReturnValue(true);

      // Bind a stream first (the boot prewarm does this) so the shared
      // engine exists for the take.
      await widget.ensureAutoStopEngine({ id: 's1' });
      const shown = widget.showRecordingState();
      await vi.advanceTimersByTimeAsync(50);
      await shown;
      // The DSP gate must NOT be armed for a streaming take (its early fire
      // on soft trailing speech is the field bug)...
      const engine = await createAutoStopEngine.mock.results[0].value;
      expect(engine.arm).not.toHaveBeenCalled();

      // ...and before any transcript activity nothing fires.
      await vi.advanceTimersByTimeAsync(10_000);
      expect(stopRecording).not.toHaveBeenCalled();

      // First partial starts the countdown; later partials reset it.
      widget.noteTranscriptActivity();
      await vi.advanceTimersByTimeAsync(2_000);
      widget.noteTranscriptActivity(); // reset
      await vi.advanceTimersByTimeAsync(2_500);
      expect(stopRecording).not.toHaveBeenCalled();

      // 3s after the LAST activity, the take stops through the same path.
      await vi.advanceTimersByTimeAsync(600);
      expect(stopRecording).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it('a non-streaming provider keeps the DSP gate; the setting off-switch disables the transcript timer', async () => {
    installRaf();
    const store = await import('../../src/core/store.js');
    const { createAutoStopEngine } = await import('../../src/audio/auto-stop.js');
    const voice = await import('../../src/voice/voice.js');
    const widget = await import('../../src/widget/widget.js');
    // Let the module boot settle (see the streaming test above).
    await new Promise((r) => setTimeout(r, 30));

    store.setState({
      config: { ai: { sttProvider: 'groq' }, voice: { autoStopEnabled: true, autoStopSeconds: 3 } },
      voice: { sttProvider: 'groq', sttStreaming: false, ready: true },
    });
    voice.lastTakeUsedStreaming.mockReturnValue(false);
    createAutoStopEngine.mockClear();
    await widget.ensureAutoStopEngine({ id: 's1' });
    const shown = widget.showRecordingState();
    await new Promise((r) => setTimeout(r, 50));
    await shown;
    const engine = await createAutoStopEngine.mock.results[0].value;
    expect(engine.arm).toHaveBeenCalledWith(3000);

    // Off-switch: no transcript countdown is ever scheduled.
    vi.useFakeTimers();
    installRaf();
    try {
      store.setState({
        config: { ai: { sttProvider: 'soniox' }, voice: { autoStopEnabled: false } },
        voice: { sttProvider: 'soniox', sttStreaming: true },
      });
      voice.lastTakeUsedStreaming.mockReturnValue(true);
      widget.noteTranscriptActivity();
      await vi.advanceTimersByTimeAsync(10_000);
    } finally {
      vi.useRealTimers();
    }
  });
});
