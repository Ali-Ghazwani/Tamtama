import { describe, it, expect, beforeEach, vi } from 'vitest';

// Hostile C7-1: the F7-01b boot-failure heal fetches the config into the
// store but never applies voice.defaultMode/defaultLang to voice.js's
// module state — the first take after a broken boot dictated as raw/auto
// no matter what the config says. The contract: the healed config's mode
// and language reach voice state before the take starts.

vi.mock('../../src/voice/voice.js', () => ({
  initVoice: () => {},
  startRecording: vi.fn(async () => 'started'),
  stopRecording: vi.fn(() => 'stopped'),
  cancelTake: vi.fn(async () => {}),
  setVoiceMode: vi.fn(),
  setVoiceLanguage: vi.fn(),
  getVoiceMode: () => 'raw',
  isTakeInProgress: vi.fn(() => false),
  refreshVoiceStatus: async () => ({ ready: true }),
  warmMicrophone: async () => null,
  releaseMicrophone: vi.fn(),
  lastTakeUsedStreaming: () => false,
  setMicEndedHandler: () => {},
  hasLiveMic: () => true,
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

let eventHandlers;
let configReply;
let getConfigCalls;

function installTauri() {
  eventHandlers = {};
  getConfigCalls = 0;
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
  window.__TAURI__ = {
    core: {
      invoke: async (cmd) => {
        if (cmd === 'voice_status') return { ready: true };
        if (cmd === 'get_config') {
          // The broken boot: BOTH boot fetches (initial + retry) throw; the
          // take-time heal's fetch lands.
          getConfigCalls += 1;
          if (getConfigCalls <= 2) throw new Error('boot IPC miss');
          return configReply;
        }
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

beforeEach(async () => {
  vi.resetModules();
  configReply = {
    ai: { sttProvider: 'soniox' },
    voice: { defaultMode: 'rewrite', defaultLang: 'ar' },
  };
  installTauri();
  const store = await import('../../src/core/store.js');
  store.setState({ config: null });
});

describe('boot-failure heal applies mode and language', () => {
  it('applies the healed config to voice state before the take', async () => {
    await import('../../src/widget/widget.js');
    const voice = await import('../../src/voice/voice.js');
    await new Promise((r) => setTimeout(r, 0));

    const toggle = eventHandlers['widget-toggle-record'];
    await toggle({});
    await new Promise((r) => setTimeout(r, 0));

    expect(voice.setVoiceMode).toHaveBeenCalledWith('rewrite');
    expect(voice.setVoiceLanguage).toHaveBeenCalledWith('ar');
  });
});
