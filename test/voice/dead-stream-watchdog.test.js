import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';

// F16-13 behavioral tests: the 45s first-partial watchdog. The stream started
// but no partial ever came back (a dead WebSocket produces nothing, so the
// transcript silence timer never arms) -- the watchdog must end the take at
// exactly 45s, a live partial must retire it for the rest of the take, and a
// cancelled take must never fire it late.

vi.mock('../../src/voice/voice.js', () => ({
  initVoice: () => {},
  startRecording: async () => 'stopped',
  stopRecording: vi.fn(() => 'stopped'),
  cancelTake: async () => {},
  setVoiceMode: () => {},
  setVoiceLanguage: () => {},
  getVoiceMode: () => 'raw',
  isTakeInProgress: () => false,
  refreshVoiceStatus: async () => ({ ready: true }),
  warmMicrophone: async () => null,
  lastTakeUsedStreaming: vi.fn(() => false),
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
  window.matchMedia = window.matchMedia || (() => ({ matches: false, addListener() {}, removeListener() {} }));
}

// showRecordingState awaits a requestAnimationFrame inside syncWindowSize;
// jsdom's rAF does not cooperate with fake timers, so route it through
// setTimeout(0), which advanceTimersByTimeAsync flushes.
function installRaf() {
  window.requestAnimationFrame = (cb) => setTimeout(() => cb(Date.now()), 0);
}

beforeEach(() => {
  vi.resetModules();
  vi.clearAllMocks();
  installTauri();
});

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

// Boots the widget module (whose own boot settles under real timers first),
// then arms a streaming take through the real showRecordingState path -- the
// same place production calls armFirstPartialWatchdog.
async function bootStreamingTake({ autoStopEnabled = true } = {}) {
  const store = await import('../../src/core/store.js');
  const voice = await import('../../src/voice/voice.js');
  const widget = await import('../../src/widget/widget.js');
  await new Promise((r) => setTimeout(r, 30));

  vi.useFakeTimers();
  installRaf();
  store.setState({
    config: {
      ai: { sttProvider: 'soniox' },
      voice: { autoStopEnabled, autoStopSeconds: 3 },
    },
    voice: { sttProvider: 'soniox', sttStreaming: true, ready: true },
  });
  voice.lastTakeUsedStreaming.mockReturnValue(true);
  await widget.ensureAutoStopEngine({ id: 's1' });
  const shown = widget.showRecordingState();
  await vi.advanceTimersByTimeAsync(0);
  await shown;
  return { store, voice, widget };
}

describe('first-partial watchdog', () => {
  it('a streaming take with no first partial stops through the auto-stop path at exactly 45s', async () => {
    const { voice } = await bootStreamingTake();

    await vi.advanceTimersByTimeAsync(44_999);
    expect(voice.stopRecording).not.toHaveBeenCalled();

    await vi.advanceTimersByTimeAsync(2);
    expect(voice.stopRecording).toHaveBeenCalledTimes(1);
  });

  it('the first partial clears the watchdog for the rest of the take', async () => {
    // autoStopEnabled: false isolates the clear: no transcript silence timer
    // is armed to stop the take instead, so ANY fire after the partial means
    // the watchdog survived it.
    const { voice, widget } = await bootStreamingTake({ autoStopEnabled: false });

    widget.noteTranscriptActivity();
    await vi.advanceTimersByTimeAsync(60_000);
    expect(voice.stopRecording).not.toHaveBeenCalled();
  });

  it('with auto-stop off, a partial in a later take still clears the watchdog', async () => {
    // Field bug 2026-10-16: the speech-seen flag was reset only when auto-stop
    // was on, so after the first take every streaming take was cut at 45 s
    // while the user was still talking and the text was arriving.
    const { voice, widget } = await bootStreamingTake({ autoStopEnabled: false });
    widget.noteTranscriptActivity();
    await widget.showIdleState();

    const again = widget.showRecordingState();
    await vi.advanceTimersByTimeAsync(0);
    await again;
    widget.noteTranscriptActivity();
    await vi.advanceTimersByTimeAsync(60_000);
    expect(voice.stopRecording).not.toHaveBeenCalled();
  });

  it('a cancelled take never fires its watchdog late and the next take re-arms cleanly', async () => {
    const { voice, widget } = await bootStreamingTake();

    await widget.showIdleState();
    await vi.advanceTimersByTimeAsync(60_000);
    expect(voice.stopRecording).not.toHaveBeenCalled();

    const again = widget.showRecordingState();
    await vi.advanceTimersByTimeAsync(0);
    await again;
    await vi.advanceTimersByTimeAsync(44_999);
    expect(voice.stopRecording).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(2);
    expect(voice.stopRecording).toHaveBeenCalledTimes(1);
  });

  it('a non-streaming take never arms the watchdog', async () => {
    const store = await import('../../src/core/store.js');
    const voice = await import('../../src/voice/voice.js');
    const widget = await import('../../src/widget/widget.js');
    await new Promise((r) => setTimeout(r, 30));
    vi.useFakeTimers();
    installRaf();
    store.setState({
      config: { ai: { sttProvider: 'groq' }, voice: { autoStopEnabled: true, autoStopSeconds: 3 } },
      voice: { sttProvider: 'groq', sttStreaming: false, ready: true },
    });
    voice.lastTakeUsedStreaming.mockReturnValue(false);
    await widget.ensureAutoStopEngine({ id: 's1' });
    const shown = widget.showRecordingState();
    await vi.advanceTimersByTimeAsync(0);
    await shown;

    await vi.advanceTimersByTimeAsync(60_000);
    expect(voice.stopRecording).not.toHaveBeenCalled();
  });
});
