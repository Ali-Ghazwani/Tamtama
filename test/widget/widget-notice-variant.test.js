import { describe, it, expect, beforeEach, vi } from 'vitest';

// The notice listener lives in widget.js, whose module runs a full boot on
// import. Mock the heavy voice.js dep and the engine factory so importing
// widget.js does not require live media devices (same harness as
// widget-enter-toggle.test.js).
vi.mock('../../src/voice/voice.js', () => ({
  initVoice: () => {},
  startRecording: async () => {},
  stopRecording: vi.fn(() => 'stopped'),
  cancelTake: async () => {},
  setVoiceMode: () => {},
  setVoiceLanguage: () => {},
  getVoiceMode: () => 'raw',
  isTakeInProgress: vi.fn(() => false),
  refreshVoiceStatus: async () => ({ ready: true }),
  warmMicrophone: async () => null,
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

function installTauri() {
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
      invoke: async (cmd) => {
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

async function fireNotice(payload) {
  const handler = eventHandlers['tamtama://notice'];
  expect(handler, 'notice listener must be registered at boot').toBeTypeOf('function');
  await handler({ payload });
  await new Promise((r) => setTimeout(r, 0));
}

describe('widget routes pipeline notices by variant', () => {
  it('a success notice never paints the error badge', async () => {
    await bootWidget();
    await fireNotice({ title: 'Copied to clipboard!', desc: '', variant: 'success' });
    expect(document.getElementById('widget-root').className).not.toContain('err');
    expect(document.getElementById('capsule-status').className).not.toContain('err');
  });

  it('an error notice still shows the badge', async () => {
    await bootWidget();
    await fireNotice({ title: 'Paste failed', desc: '', variant: 'error' });
    expect(document.getElementById('widget-root').className).toContain('err');
    expect(document.getElementById('capsule-status').textContent).toBe('Paste failed');
  });

  it("a Rust info-variant degrade still shows the badge", async () => {
    await bootWidget();
    await fireNotice({ title: 'voice.transformFailedTitle', desc: '', variant: 'info' });
    expect(document.getElementById('widget-root').className).toContain('err');
  });

  // R-10: take N's info notice (e.g. "not translated") landed on take N+1
  // while it recorded and stopped or cancelled it.
  it('an info notice during a live take leaves the take running (R-10)', async () => {
    const voice = await import('../../src/voice/voice.js');
    const widget = await bootWidget();
    voice.stopRecording.mockClear();
    voice.isTakeInProgress.mockReturnValue(true);
    try {
      await fireNotice({ title: 'voice.transformFailedTitle', desc: '', variant: 'info' });
      expect(voice.stopRecording).not.toHaveBeenCalled();
      expect(document.getElementById('widget-root').className).not.toContain('err');
    } finally {
      voice.isTakeInProgress.mockReturnValue(false);
    }
    // Shown once the take is over.
    await widget.showIdleState({ immediate: true });
    expect(document.getElementById('widget-root').className).toContain('err');
  });

  it('a success notice after an error does not repaint over the badge', async () => {
    await bootWidget();
    await fireNotice({ title: 'Paste failed', desc: '', variant: 'error' });
    await fireNotice({ title: 'Copied to clipboard!', desc: '', variant: 'success' });
    expect(document.getElementById('widget-root').className).toContain('err');
    expect(document.getElementById('capsule-status').textContent).toBe('Paste failed');
  });
});
