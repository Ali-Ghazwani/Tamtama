import { describe, it, expect, beforeEach, vi } from 'vitest';

// The enter quick-toggle lives in widget.js, whose module runs a full boot on
// import. Mock the heavy voice.js dep and the engine factory so importing
// widget.js does not require live media devices (same harness as
// widget-auto-stop.test.js).
vi.mock('../../src/voice/voice.js', () => ({
  initVoice: () => {},
  startRecording: async () => {},
  stopRecording: vi.fn(() => 'stopped'),
  cancelTake: async () => {},
  setVoiceMode: () => {},
  setVoiceLanguage: () => {},
  getVoiceMode: () => 'raw',
  isTakeInProgress: () => false,
  refreshVoiceStatus: async () => ({ ready: true }),
  warmMicrophone: async () => null,
  // F16-23: widget.js imports this from voice.js; the mock mirrors the surface.
  lastTakeUsedStreaming: () => false,
  // A-026: widget.js imports these from voice.js; the mock mirrors the surface.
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

let invoked;
let eventHandlers;
let configReply;

function installTauri() {
  invoked = [];
  eventHandlers = {};
  document.body.innerHTML = `
    <div id="widget-root" class="w idle"></div>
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
  globalThis.window = globalThis.window || {};
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        invoked.push({ cmd, args });
        if (cmd === 'voice_status') return { ready: true };
        if (cmd === 'get_config') return configReply;
        if (cmd === 'update_config') return configReply;
        return null;
      },
    },
    event: {
      listen: async (name, fn) => {
        eventHandlers[name] = fn;
        return () => {};
      },
      emit: async () => {},
    },
  };
  window.matchMedia = window.matchMedia
    || (() => ({ matches: false, addListener() {}, removeListener() {} }));
}

beforeEach(() => {
  vi.resetModules();
  configReply = { general: { autoPaste: true, autoEnter: false } };
  installTauri();
});

async function bootWidget() {
  const widget = await import('../../src/widget/widget.js');
  await new Promise((r) => setTimeout(r, 0));
  return widget;
}

describe('widget auto-enter quick toggle', () => {
  it('reflects a stored ON state on boot', async () => {
    const btn = document.getElementById('capsule-enter-btn');
    expect(btn.disabled).toBe(false);

    configReply = { general: { autoPaste: true, autoEnter: true } };
    await bootWidget();
    expect(btn.getAttribute('aria-pressed')).toBe('true');
  });

  it('reflects a stored OFF state on boot', async () => {
    const btn = document.getElementById('capsule-enter-btn');
    configReply = { general: { autoPaste: true, autoEnter: false } };
    await bootWidget();
    expect(btn.getAttribute('aria-pressed')).toBe('false');
  });

  it('is disabled with the copy-only tooltip when auto-paste is off', async () => {
    const btn = document.getElementById('capsule-enter-btn');
    configReply = { general: { autoPaste: false, autoEnter: true } };
    await bootWidget();
    // The stored state still shows, but the control cannot lie about a take
    // that would never deliver anything.
    expect(btn.getAttribute('aria-pressed')).toBe('true');
    expect(btn.disabled).toBe(true);
    expect(btn.title).not.toBe('');
  });

  it('persists a click immediately as general.autoEnter', async () => {
    configReply = { general: { autoPaste: true, autoEnter: true } };
    await bootWidget();
    const btn = document.getElementById('capsule-enter-btn');

    btn.click();
    await new Promise((r) => setTimeout(r, 0));

    expect(btn.getAttribute('aria-pressed')).toBe('false');
    const patch = invoked.find((c) => c.cmd === 'update_config')?.args?.patch;
    expect(patch?.general?.autoEnter).toBe(false);
    expect(invoked.some((c) => c.cmd === 'debug_log' && c.args?.line === 'autoenter=set false')).toBe(true);
  });

  it('reverts the flip when the save fails', async () => {
    configReply = { general: { autoPaste: true, autoEnter: false } };
    window.__TAURI__.core.invoke = async (cmd, args) => {
      if (cmd === 'update_config') throw new Error('disk write failed');
      invoked.push({ cmd, args });
      if (cmd === 'voice_status') return { ready: true };
      if (cmd === 'get_config') return configReply;
      return null;
    };
    await bootWidget();
    const btn = document.getElementById('capsule-enter-btn');
    expect(btn.getAttribute('aria-pressed')).toBe('false');

    btn.click();
    await new Promise((r) => setTimeout(r, 0));

    // The screen never claims a state the config does not hold.
    expect(btn.getAttribute('aria-pressed')).toBe('false');
    expect(invoked.some((c) => c.cmd === 'debug_log' && c.args?.line === 'autoenter=set failed')).toBe(true);
    // Review R-08: and says why, like a failed mode change.
    await new Promise((r) => setTimeout(r, 0));
    expect(document.documentElement.innerHTML).toContain('disk write failed');
  });

  it('re-syncs when a settings-page save broadcasts tamtama://config', async () => {
    const btn = document.getElementById('capsule-enter-btn');
    await bootWidget();
    expect(btn.getAttribute('aria-pressed')).toBe('false');

    configReply = { general: { autoPaste: true, autoEnter: true } };
    // api.js wraps handlers as (payload) => handler(payload.payload).
    await eventHandlers['tamtama://config']({ payload: null });

    expect(btn.getAttribute('aria-pressed')).toBe('true');
  });
});
