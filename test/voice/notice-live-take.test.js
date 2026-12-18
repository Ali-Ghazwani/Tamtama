import { describe, it, expect, beforeEach, vi } from 'vitest';

// Hostile B3: a non-success notice arriving while a take is live must end
// the take before badging — the same A-029 invariant onError enforces. The
// notice surface used to badge straight over the recording, clearing every
// watchdog while the mic and streaming session stayed hot.

const voiceMocks = () => ({
  initVoice: () => {},
  startRecording: async () => {},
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
});

vi.mock('../../src/voice/voice.js', () => voiceMocks());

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
    <div id="widget-root" class="w recording"></div>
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
  const voice = await import('../../src/voice/voice.js');
  await new Promise((r) => setTimeout(r, 0));
  return { widget, voice };
}

describe('notice during a live take', () => {
  it('ends the take before badging an error notice', async () => {
    const { voice } = await bootWidget();
    voice.isTakeInProgress.mockReturnValue(true);

    const handler = eventHandlers['tamtama://notice'];
    expect(handler).toBeTypeOf('function');
    await handler({
      payload: { title: 'voice.failed', desc: '', variant: 'error' },
    });
    await new Promise((r) => setTimeout(r, 0));

    expect(
      voice.stopRecording,
      'a non-success notice over a live take must end the take first (A-029)',
    ).toHaveBeenCalled();
    expect(document.getElementById('widget-root').className).toContain('err');
  });

  it('does not touch the take for success notices', async () => {
    const { voice } = await bootWidget();
    const callsAfterBoot = voice.stopRecording.mock.calls.length;

    const handler = eventHandlers['tamtama://notice'];
    await handler({
      payload: { title: 'common.copied', desc: '', variant: 'success' },
    });
    await new Promise((r) => setTimeout(r, 0));

    expect(voice.stopRecording.mock.calls.length).toBe(callsAfterBoot);
    expect(document.getElementById('widget-root').className).not.toContain('err');
  });
});
