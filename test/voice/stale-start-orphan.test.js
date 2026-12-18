import { describe, it, expect, beforeEach, vi } from 'vitest';

// FS-302: two overlapping requestStartRecording calls. The loser of the
// generation race used to `return 'stale'` while its startRecording promise
// was still in flight -- dropped, not awaited. When that promise resolved
// 'started', a take came up that nobody owned: the loser walked away, the
// winner was managing its own attempt, and the ghost take kept the mic and
// the pill until something else stopped it. The loser must await its
// in-flight start and stop the take if it actually started.

let takeLive;

vi.mock('../../src/voice/voice.js', () => ({
  initVoice: () => {},
  startRecording: vi.fn(() => new Promise((resolve) => deferredStarts.push(resolve))),
  stopRecording: vi.fn(() => 'stopped'),
  cancelTake: vi.fn(async () => {}),
  setVoiceMode: () => {},
  setVoiceLanguage: () => {},
  getVoiceMode: () => 'raw',
  isTakeInProgress: vi.fn(() => takeLive),
  refreshVoiceStatus: async () => ({ ready: true }),
  warmMicrophone: vi.fn(async () => null),
  releaseMicrophone: vi.fn(),
  lastTakeUsedStreaming: () => false,
  setMicEndedHandler: () => {},
  hasLiveMic: () => true,
  isTap: (downAt, upAt) => upAt - downAt < 300,
}));

vi.mock('../../src/audio/auto-stop.js', () => ({
  createAutoStopEngine: vi.fn(async () => ({
    setStream: vi.fn(),
    arm: vi.fn(async () => {}),
    disarm: vi.fn(),
    stop: vi.fn(),
    state: () => 'running',
    createAnalyserTap: vi.fn(() => ({ fftSize: 1024 })),
  })),
  clampAutoStopSeconds: (s) => s,
}));

const deferredStarts = [];

beforeEach(async () => {
  vi.resetModules();
  vi.clearAllMocks();
  deferredStarts.length = 0;
  takeLive = false;
  globalThis.window = globalThis.window || {};
  window.__TAURI__ = {
    core: {
      invoke: async (cmd) => {
        if (cmd === 'voice_status') return { ready: true };
        if (cmd === 'get_config') return { general: {} };
        return null;
      },
    },
    event: { listen: async () => () => {}, emit: async () => {} },
  };
  window.matchMedia =
    window.matchMedia ||
    (() => ({ matches: false, addListener() {}, removeListener() {} }));
  document.body.innerHTML = `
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
  window.requestAnimationFrame = (cb) => setTimeout(() => cb(Date.now()), 0);
  const store = await import('../../src/core/store.js');
  store.setState({
    config: {
      ai: { sttProvider: 'soniox' },
      voice: { sttStreaming: true, defaultMode: 'raw', defaultLang: 'en' },
    },
  });
});

const flush = () => new Promise((r) => setTimeout(r, 0));

describe('the losing side of a start-generation race', () => {
  it('stops the orphan its dropped start actually started', async () => {
    const voice = await import('../../src/voice/voice.js');
    const widget = await import('../../src/widget/widget.js');
    await flush();

    const loser = widget.requestStartRecording();
    await flush();
    const winner = widget.requestStartRecording();
    await flush();

    expect(deferredStarts.length).toBe(2);
    takeLive = true;
    deferredStarts[0]('started');
    deferredStarts[1]('busy');
    await loser;
    await flush();
    deferredStarts[2]('busy');
    await winner;
    await flush();

    expect(
      voice.stopRecording,
      "a stale start that resolved 'started' is a live orphan take; its caller must stop it",
    ).toHaveBeenCalledTimes(1);
  });

  it('leaves nothing to stop when its start never began', async () => {
    const voice = await import('../../src/voice/voice.js');
    const widget = await import('../../src/widget/widget.js');
    await flush();

    const loser = widget.requestStartRecording();
    await flush();
    const winner = widget.requestStartRecording();
    await flush();

    deferredStarts[0]('busy');
    deferredStarts[1]('started');
    takeLive = true;
    await loser;
    await winner;
    await flush();

    expect(voice.stopRecording).not.toHaveBeenCalled();
  });
});
