import { describe, it, expect, beforeEach, vi } from 'vitest';

// Hostile C1: in hold mode, the key release ('up') can arrive AFTER the take
// already ended (auto-stop, 5-min cap, dead-stream breaker, or pill click).
// That late 'up' found no take, took the idle repaint branch, and painted
// idle over the processing state — clearing the processing watchdog that
// bounds a hung finish. The contract: a late 'up' during processing leaves
// the processing state (and its timer) alone.

vi.mock('../../src/voice/voice.js', () => ({
  initVoice: () => {},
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
  lastTakeUsedStreaming: () => false,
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

function installTauri() {
  eventHandlers = {};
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
  installTauri();
});

describe('late hold-mode up after the take ended', () => {
  it('leaves the processing state and its watchdog alone', async () => {
    const widget = await import('../../src/widget/widget.js');
    const voice = await import('../../src/voice/voice.js');
    await new Promise((r) => setTimeout(r, 0));

    const ptt = eventHandlers['tamtama://ptt'];
    await ptt({ payload: 'down' });
    await new Promise((r) => setTimeout(r, 0));

    voice.isTakeInProgress.mockReturnValue(true);
    await widget.onAutoStopTrigger();
    await new Promise((r) => setTimeout(r, 0));
    expect(document.getElementById('widget-root').className).toContain('processing');

    voice.isTakeInProgress.mockReturnValue(false);
    voice.stopRecording.mockReturnValue('idle');
    await new Promise((r) => setTimeout(r, 400));
    await ptt({ payload: 'up' });
    await new Promise((r) => setTimeout(r, 0));

    expect(
      document.getElementById('widget-root').className,
      'a late key release must not repaint idle over the processing state',
    ).toContain('processing');
  });
});
