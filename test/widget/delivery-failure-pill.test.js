import { describe, it, expect, beforeEach, vi } from 'vitest';

// H1/H3 rework (review D2): the widget turns a delivery failure into the pill's
// error badge through the onDeliveryFailed callback it passes to voice.js. The
// badge must never end or disturb a take that is live. voice.js is mocked here
// so the callback can be captured and called directly.

let takeLive;
let stopRecordingSpy;

vi.mock('../../src/voice/voice.js', () => ({
  initVoice: vi.fn(),
  startRecording: vi.fn(async () => 'started'),
  stopRecording: vi.fn(() => 'stopped'),
  cancelTake: vi.fn(async () => {}),
  setVoiceMode: () => {},
  setVoiceLanguage: () => {},
  getVoiceMode: () => 'raw',
  isTakeInProgress: vi.fn(() => takeLive),
  refreshVoiceStatus: async () => ({ ready: true }),
  warmMicrophone: async () => null,
  releaseMicrophone: vi.fn(),
  lastTakeUsedStreaming: () => false,
  setMicEndedHandler: () => {},
  hasLiveMic: () => false,
  isTap: (downAt, upAt) => upAt - downAt < 300,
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

const WIDGET_DOM = `
  <div id="widget-root" class="w done"></div>
  <div id="mic-ring"></div>
  <div id="widget-capsule"></div>
  <div id="widget-processing"></div>
  <div id="widget-done"></div>
  <div id="capsule-mic-btn"></div>
  <div id="capsule-cancel-btn"></div>
  <button id="capsule-enter-btn" aria-pressed="false"></button>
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

let onDeliveryFailed;

beforeEach(async () => {
  vi.resetModules();
  takeLive = false;
  document.body.innerHTML = WIDGET_DOM;
  globalThis.window = globalThis.window || {};
  window.__TAURI__ = {
    core: {
      invoke: async (cmd) => {
        if (cmd === 'voice_status') return { ready: true, sttKeySet: true };
        if (cmd === 'get_config') return { general: { autoPaste: true, autoEnter: false } };
        return null;
      },
    },
    event: {
      listen: async () => () => {},
      emit: async () => {},
      emitTo: async () => {},
    },
  };
  window.matchMedia = window.matchMedia
    || (() => ({ matches: false, addListener() {}, removeListener() {} }));
  await import('../../src/widget/widget.js');
  const voice = await import('../../src/voice/voice.js');
  stopRecordingSpy = voice.stopRecording;
  await new Promise((r) => setTimeout(r, 0));
  const init = voice.initVoice.mock.calls.at(-1)?.[0] ?? {};
  onDeliveryFailed = init.onDeliveryFailed;
});

const root = () => document.getElementById('widget-root');
const FAILED = 'Failed to insert text into active app';

describe('the pill shows a delivery failure without touching a live take', () => {
  it('19: the failure paints the pill with the error badge, not the done state', () => {
    expect(onDeliveryFailed, 'widget must hand voice.js a delivery-failure callback').toBeTypeOf('function');

    onDeliveryFailed(FAILED);

    expect(root().className).toContain('err');
    expect(root().className).not.toContain('done');
  });

  it('20: a failure that lands while a new take is live neither ends nor badges the take', () => {
    takeLive = true;

    onDeliveryFailed(FAILED);

    expect(stopRecordingSpy, 'a live take must not be ended by a delivery failure').not.toHaveBeenCalled();
    expect(root().className).not.toContain('err');
  });
});

describe('a failure held back during a live take (review N-04)', () => {
  it('21: is shown once the pill goes idle again', async () => {
    takeLive = true;
    onDeliveryFailed(FAILED);
    expect(root().className).not.toContain('err');

    takeLive = false;
    const widget = await import('../../src/widget/widget.js');
    await widget.showIdleState({ immediate: true });
    expect(root().className).toContain('err');

    // Shown once: the next idle is a plain idle.
    await widget.showIdleState({ immediate: true });
    expect(root().className).not.toContain('err');
  });
});
