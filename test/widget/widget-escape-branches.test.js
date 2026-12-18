// B5/R2: the widget's Escape handler has two branches when it is not recording
// or expanded. A live take is cancelled as a whole (cancelTake); with nothing
// in progress only the in-flight delivery is invalidated. Both always forward
// cancel_injection to the backend.
import { test, expect, vi, beforeEach, afterEach } from 'vitest';

const invocations = [];
const spies = vi.hoisted(() => ({
  inProgress: false,
  cancelTake: vi.fn(async () => {}),
  invalidateDelivery: vi.fn(),
}));

vi.mock('../../src/voice/voice.js', () => ({
  initVoice: () => {},
  startRecording: vi.fn(async () => 'started'),
  stopRecording: vi.fn(() => 'stopped'),
  cancelTake: spies.cancelTake,
  invalidateDelivery: spies.invalidateDelivery,
  setVoiceMode: () => {},
  setVoiceLanguage: () => {},
  getVoiceMode: () => 'raw',
  isTakeInProgress: () => spies.inProgress,
  refreshVoiceStatus: async () => ({ ready: true }),
  warmMicrophone: async () => null,
  lastTakeUsedStreaming: () => false,
  setMicEndedHandler: () => {},
  hasLiveMic: () => true,
  isTap: (downAt, upAt) => upAt - downAt < 300,
}));

const PANEL = `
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


// Each test imports a fresh widget module, which adds its own window
// listeners. They are removed after each test so one Escape reaches one handler.
const added = [];
const realAdd = window.addEventListener.bind(window);
window.addEventListener = (type, fn, opts) => {
  added.push([type, fn, opts]);
  return realAdd(type, fn, opts);
};

afterEach(() => {
  for (const [type, fn, opts] of added.splice(0)) window.removeEventListener(type, fn, opts);
});

beforeEach(() => {
  vi.resetModules();
  invocations.length = 0;
  spies.inProgress = false;
  spies.cancelTake.mockClear();
  spies.invalidateDelivery.mockClear();
  document.body.innerHTML = PANEL;
  globalThis.window = globalThis.window || {};
  window.__TAURI__ = {
    core: {
      invoke: async (cmd) => {
        invocations.push(cmd);
        if (cmd === 'voice_status') return { ready: true };
        if (cmd === 'get_config') return { general: {} };
        return null;
      },
    },
    event: { listen: async () => () => {}, emit: async () => {} },
  };
  window.matchMedia =
    window.matchMedia || (() => ({ matches: false, addListener() {}, removeListener() {} }));
});

const escape = () => window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));

test('#15 Escape with a take in progress cancels the take and returns the pill to idle', async () => {
  const widget = await import('../../src/widget/widget.js');
  await new Promise((r) => setTimeout(r, 0));
  await widget.showDoneState(2);
  spies.inProgress = true;
  escape();
  await new Promise((r) => setTimeout(r, 20));
  expect(spies.cancelTake).toHaveBeenCalledTimes(1);
  expect(spies.invalidateDelivery).not.toHaveBeenCalled();
  expect(invocations.filter((c) => c === 'cancel_injection')).toHaveLength(1);
  expect(document.getElementById('widget-root').className).toContain('idle');
});

test('#16 Escape with no take in progress only invalidates the delivery', async () => {
  const widget = await import('../../src/widget/widget.js');
  await new Promise((r) => setTimeout(r, 0));
  await widget.showDoneState(2);
  spies.inProgress = false;
  escape();
  await new Promise((r) => setTimeout(r, 20));
  expect(spies.invalidateDelivery).toHaveBeenCalledTimes(1);
  expect(spies.cancelTake).not.toHaveBeenCalled();
  expect(invocations.filter((c) => c === 'cancel_injection')).toHaveLength(1);
});
