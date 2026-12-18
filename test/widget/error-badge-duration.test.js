// A long error (a provider's reason, a translated HTTP failure) folded back
// to idle after a fixed 2.5 s, too short to read. The badge now stays longer
// for a longer message; a short one keeps the old 2.5 s.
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

afterEach(() => vi.useRealTimers());

const rootClass = () => document.getElementById('widget-root').className;

test('a short error folds back to idle after 2.5 s', async () => {
  const widget = await import('../../src/widget/widget.js');
  await new Promise((r) => setTimeout(r, 0));
  vi.useFakeTimers();
  widget.showErrorBadge('Mic denied');
  await vi.advanceTimersByTimeAsync(100);
  expect(rootClass()).toContain('err');
  await vi.advanceTimersByTimeAsync(2500);
  expect(rootClass()).not.toContain('err');
});

test('a long error stays readable for longer, and still folds back', async () => {
  const widget = await import('../../src/widget/widget.js');
  await new Promise((r) => setTimeout(r, 0));
  vi.useFakeTimers();
  const long = 'Speech-to-Text error from api.groq.com (HTTP 503): the service is overloaded, please retry later';
  widget.showErrorBadge(long);
  await vi.advanceTimersByTimeAsync(2600);
  expect(rootClass(), 'still showing after 2.6 s').toContain('err');
  // The pill truncates it; the whole reason is on hover.
  expect(document.getElementById('capsule-status').title).toBe(long);
  await vi.advanceTimersByTimeAsync(6000);
  expect(rootClass(), 'folded back by 8.6 s').not.toContain('err');
  expect(document.getElementById('capsule-status').title).toBe('');
});

test('a take started under the badge does not keep the old error on hover', async () => {
  const widget = await import('../../src/widget/widget.js');
  await new Promise((r) => setTimeout(r, 0));
  vi.useFakeTimers();
  widget.showErrorBadge('Speech-to-Text request to api.groq.com failed (HTTP 500).');
  await vi.advanceTimersByTimeAsync(500);
  widget.showProcessingState('Transcribing');
  await vi.advanceTimersByTimeAsync(100);
  expect(document.getElementById('capsule-status').title).toBe('');
});
