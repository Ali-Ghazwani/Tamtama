import { describe, it, expect, beforeEach, vi } from 'vitest';

// Hostile C5: onPartial's resize was a permanent no-op — syncWindowSize
// deduped on the state STRING ('recording' never changes mid-take), and the
// single measurement happened once with the timer text '0:00'. A streaming
// partial wider than that first measurement clipped against the window edge
// with no ellipsis. The contract: the dedupe key includes the measured
// content width, so a genuinely wider partial re-applies the bounds while
// identical measurements stay free (F16-63's guarantee).

const initVoiceCalls = [];

vi.mock('../../src/voice/voice.js', () => ({
  initVoice: vi.fn((handlers) => {
    initVoiceCalls.push(handlers);
  }),
  startRecording: vi.fn(async () => 'started'),
  stopRecording: vi.fn(() => 'stopped'),
  cancelTake: vi.fn(async () => {}),
  setVoiceMode: () => {},
  setVoiceLanguage: () => {},
  getVoiceMode: () => 'raw',
  isTakeInProgress: vi.fn(() => false),
  refreshVoiceStatus: async () => ({ ready: true }),
  warmMicrophone: async () => null,
  releaseMicrophone: vi.fn(),
  lastTakeUsedStreaming: () => true,
  setMicEndedHandler: () => {},
  hasLiveMic: () => true,
  isTap: (downAt, upAt) => upAt - downAt < 300,
  // H-02: the tap filter cancels only the take its own press started.
  currentTakeId: () => 0,
  cancelTapTake: vi.fn(async () => 'cancelled'),
}));

vi.mock('../../src/audio/auto-stop.js', async (importOriginal) => {
  const actual = await importOriginal();
  return {
    ...actual,
    createAutoStopEngine: vi.fn(async () => ({
      setStream: vi.fn(),
      arm: vi.fn(async () => {}),
      disarm: vi.fn(),
      stop: vi.fn(),
      createAnalyserTap: vi.fn(() => ({ fftSize: 1024 })),
    })),
  };
});

let eventHandlers;
let invocations;
let scrollWidthNow;

function installTauri() {
  eventHandlers = {};
  invocations = [];
  scrollWidthNow = 120;
  document.body.innerHTML = `
    <div id="widget-root" class="w idle"></div>
    <div id="mic-ring"></div><div id="widget-capsule"></div>
    <div id="widget-processing"></div><div id="widget-done"></div>
    <div id="capsule-mic-btn"></div><div id="capsule-cancel-btn"></div>
    <button id="capsule-enter-btn" aria-pressed="false"></button>
    <div id="proc-cancel-btn"></div><div id="capsule-wave"></div>
    <div id="capsule-status"></div><div id="timer-val"></div>
    <div id="widget-circle-btn"></div><div id="widget-dock"></div>
    <button id="btn-mode-raw"></button><button id="btn-mode-rewrite"></button>
    <button id="btn-mode-tech"></button><button id="btn-mode-struct"></button>
    <button id="btn-open-settings"></button>
    <button id="btn-recorder-hotkey"></button><div id="voice-hotkey-display"></div>
  `;
  const root = document.getElementById('widget-root');
  Object.defineProperty(root, 'scrollWidth', { get: () => scrollWidthNow });
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        invocations.push({ cmd, args });
        if (cmd === 'voice_status') return { ready: true };
        if (cmd === 'get_config') return { general: {} };
        return null;
      },
    },
    event: {
      listen: async (name, fn) => {
        eventHandlers[name] = fn;
        return () => {};
      },
      emit: async () => {},
      emitTo: async () => {},
    },
  };
  window.matchMedia = window.matchMedia
    || (() => ({ matches: false, addListener() {}, removeListener() {} }));
}

beforeEach(() => {
  vi.resetModules();
  initVoiceCalls.length = 0;
  installTauri();
});

describe('onPartial resize follows the measured content', () => {
  it('a wider partial re-applies the window bounds', async () => {
    await import('../../src/widget/widget.js');
    await new Promise((r) => setTimeout(r, 0));
    const handlers = initVoiceCalls[0];
    expect(handlers?.onPartial).toBeTypeOf('function');

    const voice = await import('../../src/voice/voice.js');
    voice.isTakeInProgress.mockReturnValue(true);
    await eventHandlers['tamtama://ptt']({ payload: 'down' });
    await new Promise((r) => setTimeout(r, 50));

    invocations.length = 0;
    scrollWidthNow = 300;
    await handlers.onPartial('short text');
    await new Promise((r) => setTimeout(r, 50));
    const firstWidths = invocations
      .filter((i) => i.cmd === 'set_widget_bounds')
      .map((i) => i.args?.width);

    scrollWidthNow = 700;
    await handlers.onPartial('a much longer streaming partial that exceeds the first measurement');
    await new Promise((r) => setTimeout(r, 50));
    const secondWidths = invocations
      .filter((i) => i.cmd === 'set_widget_bounds')
      .map((i) => i.args?.width);

    expect(firstWidths.length).toBe(1);
    expect(
      secondWidths.length,
      'a wider partial must trigger a fresh resize instead of being deduped away by the state string',
    ).toBe(2);
    expect(Math.max(...secondWidths)).toBeGreaterThan(Math.max(...firstWidths));
  });
});
