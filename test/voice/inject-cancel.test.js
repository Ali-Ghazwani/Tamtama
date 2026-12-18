import { readFileSync } from 'node:fs';
import { voiceFile } from './voice-source.js';
import { widgetSource } from '../widget/widget-source.js';
import { test, expect, vi, beforeEach } from 'vitest';

// F16-17 wired Escape→cancel_injection, but gated it on the 'processing'
// state; delivery runs while the widget already shows done/idle (FA-03), so
// the gate never matched an in-flight injection. These tests pin the
// end-to-end hatch: the widget's Escape gate, cancelTake's forwarding, and
// the api.js wiring.

const invocations = [];

vi.mock('../../src/voice/voice.js', () => ({
  initVoice: () => {},
  startRecording: vi.fn(async () => 'started'),
  stopRecording: vi.fn(() => 'stopped'),
  cancelTake: async () => {},
  setVoiceMode: () => {},
  setVoiceLanguage: () => {},
  getVoiceMode: () => 'raw',
  isTakeInProgress: () => false,
  invalidateDelivery: () => {},
  refreshVoiceStatus: async () => ({ ready: true }),
  warmMicrophone: async () => null,
  lastTakeUsedStreaming: () => false,
  // A-026: widget.js imports these from voice.js; the mock mirrors the surface.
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

function installTauri() {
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
    event: {
      listen: async () => () => {},
      emit: async () => {},
    },
  };
  window.matchMedia =
    window.matchMedia ||
    (() => ({ matches: false, addListener() {}, removeListener() {} }));
}

beforeEach(() => {
  vi.resetModules();
  invocations.length = 0;
  installTauri();
});

test('cancel_injection is wired through api.js and the widget', () => {
  const api = readFileSync('src/core/api.js', 'utf8');
  const widget = widgetSource();
  expect(api).toContain("cancelInjection: () => invoke('cancel_injection')");
  expect(widget).toContain('cancelInjection');
});

test('cancelTake forwards the cancel to the injection route', () => {
  const voice = voiceFile('stop.js');
  const start = voice.indexOf('export async function cancelTake');
  const body = voice.slice(start, voice.indexOf('\n}', start));
  expect(body).toContain('api.cancelInjection?.()');
});

test('Escape cancels an in-flight delivery in the done and idle states', async () => {
  const widget = await import('../../src/widget/widget.js');
  await new Promise((r) => setTimeout(r, 0));

  // done: the state a take lands in the instant setTranscript runs — the
  // exact moment the old 'processing' gate went blind.
  await widget.showDoneState(2);
  window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
  expect(invocations).toContain('cancel_injection');

  // idle: showDoneState auto-folds here after 2 s, and a delivery can still
  // be typing.
  await widget.showIdleState();
  window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
  expect(invocations.filter((c) => c === 'cancel_injection').length).toBe(2);
});
