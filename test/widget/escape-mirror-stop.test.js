import { describe, it, expect, beforeEach, vi } from 'vitest';

// Hostile C7-2: a widget-initiated take announces 'start' to the mirrors,
// but ends that bypass the toggle (Escape-cancel, silence auto-stop) never
// announce 'stop' — the tray menu and panel context menu keep labelling
// "Stop recording" over a dead take until the next PTT event. The contract:
// every take end announces the mirror stop.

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
let emittedTo;
let invoked;

function installTauri() {
  eventHandlers = {};
  emittedTo = [];
  invoked = [];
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
      invoke: async (cmd, args) => {
        invoked.push({ cmd, args });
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
      emitTo: async (target, event, payload) => {
        emittedTo.push({ target, event, payload });
      },
    },
  };
  window.matchMedia = window.matchMedia
    || (() => ({ matches: false, addListener() {}, removeListener() {} }));
}

beforeEach(() => {
  vi.resetModules();
  installTauri();
});

describe('every take end announces the mirror stop', () => {
  it('Escape-cancel of a live take tells the mirrors stop', async () => {
    await import('../../src/widget/widget.js');
    const voice = await import('../../src/voice/voice.js');
    await new Promise((r) => setTimeout(r, 0));

    voice.isTakeInProgress.mockReturnValue(true);
    await eventHandlers['tamtama://ptt']({ payload: 'down' });
    await new Promise((r) => setTimeout(r, 50));

    emittedTo.length = 0;
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    await new Promise((r) => setTimeout(r, 20));

    const stops = emittedTo.filter(
      (e) => e.event === 'tamtama://ptt-mirror' && e.payload === 'stop',
    );
    expect(stops.length).toBeGreaterThanOrEqual(1);
  });

  it('Escape and the cancel button name themselves as the cancel reason', async () => {
    await import('../../src/widget/widget.js');
    const voice = await import('../../src/voice/voice.js');
    await new Promise((r) => setTimeout(r, 0));

    voice.isTakeInProgress.mockReturnValue(true);
    await eventHandlers['tamtama://ptt']({ payload: 'down' });
    await new Promise((r) => setTimeout(r, 50));

    voice.cancelTake.mockClear();
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    await new Promise((r) => setTimeout(r, 20));
    expect(voice.cancelTake).toHaveBeenCalledWith('escape');

    voice.cancelTake.mockClear();
    document.getElementById('capsule-cancel-btn').click();
    await new Promise((r) => setTimeout(r, 20));
    expect(voice.cancelTake).toHaveBeenCalledWith('cancel-button');
  });

  // R-28: the behaviour behind widget.test.js's cancel-button source check.
  it('the cancel button discards the take instead of sending it', async () => {
    await import('../../src/widget/widget.js');
    const voice = await import('../../src/voice/voice.js');
    await new Promise((r) => setTimeout(r, 0));

    voice.isTakeInProgress.mockReturnValue(true);
    await eventHandlers['tamtama://ptt']({ payload: 'down' });
    await new Promise((r) => setTimeout(r, 50));

    voice.stopRecording.mockClear();
    voice.cancelTake.mockClear();
    document.getElementById('capsule-cancel-btn').click();
    await new Promise((r) => setTimeout(r, 20));
    expect(voice.cancelTake).toHaveBeenCalledTimes(1);
    expect(voice.stopRecording).not.toHaveBeenCalled();
    expect(document.getElementById('widget-root').className).toContain('idle');
  });

  // R-28: the behaviour behind widget.test.js's "Reset position leaves a
  // running take alone" source check.
  it('Reset position waits while a take runs, and resets when idle', async () => {
    await import('../../src/widget/widget.js');
    const voice = await import('../../src/voice/voice.js');
    await new Promise((r) => setTimeout(r, 0));

    voice.isTakeInProgress.mockReturnValue(true);
    await eventHandlers['tamtama://ptt']({ payload: 'down' });
    await new Promise((r) => setTimeout(r, 50));
    const recording = document.getElementById('widget-root').className;
    invoked.length = 0;
    await eventHandlers['widget-reset-pos']({});
    expect(invoked.some((c) => c.cmd === 'update_config' || c.cmd === 'set_widget_bounds')).toBe(false);
    expect(document.getElementById('widget-root').className).toBe(recording);

    voice.isTakeInProgress.mockReturnValue(false);
    await eventHandlers['widget-reset-pos']({});
    const save = invoked.find((c) => c.cmd === 'update_config');
    expect(save?.args?.patch).toEqual({ general: { widgetX: -1, widgetY: -1 } });
    expect(document.getElementById('widget-root').className).toContain('idle');
  });

  it('auto-stop of a live take tells the mirrors stop', async () => {
    const widget = await import('../../src/widget/widget.js');
    const voice = await import('../../src/voice/voice.js');
    await new Promise((r) => setTimeout(r, 0));

    voice.isTakeInProgress.mockReturnValue(true);
    emittedTo.length = 0;
    await widget.onAutoStopTrigger();
    await new Promise((r) => setTimeout(r, 20));

    const stops = emittedTo.filter(
      (e) => e.event === 'tamtama://ptt-mirror' && e.payload === 'stop',
    );
    expect(stops.length).toBeGreaterThanOrEqual(1);
  });
});
