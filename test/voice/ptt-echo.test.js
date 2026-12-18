import { readFileSync } from 'node:fs';
import { widgetSource } from '../widget/widget-source.js';
import { describe, it, expect, beforeEach, vi } from 'vitest';

const WIDGET = widgetSource();
const MAIN = readFileSync('src/panel/main.js', 'utf8');
const MENU = readFileSync('src/menu/menu.js', 'utf8');

// Hostile B4: Tauri's emit_to cannot filter JS listeners registered with
// EventTarget::Any — every webview, INCLUDING THE EMITTER, receives the
// event (tauri 2.11.5 manager::emit_filter + listener match_any_or_filter;
// the repo documents the same leak at src-tauri/src/window/mod.rs). The
// widget's own 'tamtama://ptt' announcements therefore re-entered the
// widget's own PTT listener. The contract: the widget announces on a mirror
// event name its own PTT listener never consumes; the mirrors subscribe to
// both names (the Rust hotkey broadcast and the widget's announcements).

let emitted;
let emittedTo;
let eventHandlers;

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
      emit: async (event, payload) => { emitted.push({ event, payload }); },
      // Tauri-realistic emit_to: delivery is NOT scoped for JS Any-target
      // listeners — the emitting window's own handler for the event name
      // fires too. This is exactly the leak the mirror name must survive.
      emitTo: async (targets, event, payload) => {
        emittedTo.push({ targets, event, payload });
        const handler = eventHandlers[event];
        if (handler) await handler({ payload });
      },
    },
  };
  window.matchMedia = window.matchMedia
    || (() => ({ matches: false, addListener() {}, removeListener() {} }));
}

beforeEach(() => {
  vi.resetModules();
  emitted = [];
  emittedTo = [];
  installTauri();
});

describe('the widget does not answer its own PTT announcements', () => {
  it('a mirror announcement must not re-enter the widget PTT listener', async () => {
    await import('../../src/widget/widget.js');
    const voice = await import('../../src/voice/voice.js');
    await new Promise((r) => setTimeout(r, 0));

    const toggle = eventHandlers['widget-toggle-record'];
    expect(toggle).toBeTypeOf('function');
    voice.isTakeInProgress.mockReturnValue(false);
    await toggle({});
    await new Promise((r) => setTimeout(r, 0));

    expect(
      voice.startRecording.mock.calls.length,
      'the announcement re-entering the ptt listener started the take twice',
    ).toBe(1);
    expect(emittedTo.length).toBe(2);
    expect(emittedTo.every((e) => e.event === 'tamtama://ptt-mirror')).toBe(true);
    expect(new Set(emittedTo.map((e) => e.payload)).size).toBe(1);
  });

  it('the widget announces on the mirror name only — never on its own ptt event', () => {
    const announcements = [...WIDGET.matchAll(/emitTo\(\[?'main', 'menu'\]?[^)]*'tamtama:\/\/ptt-mirror'[^)]*\)/g)];
    // Toggle (start/stop), widget-toggle-record, Escape-cancel, global
    // Escape-cancel (R-08), auto-stop.
    expect(announcements.length).toBe(6);
    const pttAnnouncements = [...WIDGET.matchAll(/emitTo\([^)]*'tamtama:\/\/ptt'[^)]*\)/g)];
    expect(pttAnnouncements.length).toBe(0);
    expect(WIDGET).not.toContain("emit('tamtama://ptt'");
  });

  it('the mirrors subscribe to both the hotkey event and the mirror event', () => {
    expect(MAIN).toContain("listen('tamtama://ptt'");
    expect(MAIN).toContain("listen('tamtama://ptt-mirror'");
    expect(MENU).toContain("listen('tamtama://ptt'");
    expect(MENU).toContain("listen('tamtama://ptt-mirror'");
  });

  it('emitTo is a silent no-op without the bridge', async () => {
    delete window.__TAURI__;
    const { emitTo } = await import('../../src/core/api.js');
    await expect(emitTo(['main'], 'x', 1)).resolves.toBeUndefined();
  });
});
