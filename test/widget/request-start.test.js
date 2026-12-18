import { describe, it, expect, beforeEach, vi } from 'vitest';

// R-28: the behaviour behind widget.test.js's requestStartRecording source
// checks (the missing-key press and the start that is retried once).

const s = vi.hoisted(() => ({ starts: [], status: null }));

vi.mock('../../src/voice/voice.js', () => ({
  initVoice: () => {},
  startRecording: vi.fn(async () => s.starts.shift() ?? 'started'),
  stopRecording: vi.fn(() => 'stopped'),
  cancelTake: vi.fn(async () => {}),
  setVoiceMode: () => {},
  setVoiceLanguage: () => {},
  getVoiceMode: () => 'raw',
  isTakeInProgress: vi.fn(() => false),
  refreshVoiceStatus: vi.fn(async () => s.status),
  warmMicrophone: vi.fn(async () => null),
  releaseMicrophone: vi.fn(),
  lastTakeUsedStreaming: () => false,
  setMicEndedHandler: () => {},
  hasLiveMic: () => true,
  isTap: (downAt, upAt) => upAt - downAt < 300,
}));

let invoked;
let emitted;

beforeEach(() => {
  vi.resetModules();
  vi.clearAllMocks();
  invoked = [];
  emitted = [];
  s.starts = [];
  s.status = { ready: true, sttKeySet: true };
  document.body.innerHTML = `
    <div id="widget-root" class="w idle"></div>
    <div id="mic-ring"></div><div id="widget-capsule"></div>
    <div id="widget-processing"></div><div id="widget-done"></div>
    <div id="capsule-mic-btn"></div><div id="capsule-cancel-btn"></div>
    <button id="capsule-enter-btn" aria-pressed="false"></button>
    <div id="proc-cancel-btn"></div><div id="capsule-wave"></div>
    <div id="capsule-status"></div><div id="timer-val"></div>
    <div id="widget-circle-btn"></div><div id="widget-dock"></div>
  `;
  globalThis.window = globalThis.window || {};
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        invoked.push({ cmd, args });
        if (cmd === 'get_config') return { ai: {}, general: {}, voice: {} };
        return null;
      },
    },
    event: {
      listen: async () => () => {},
      emit: async (event) => {
        emitted.push(event);
      },
      emitTo: async () => {},
    },
  };
  window.matchMedia = window.matchMedia
    || (() => ({ matches: false, addListener() {}, removeListener() {} }));
});

async function load() {
  const store = await import('../../src/core/store.js');
  store.setState({ config: { ai: { sttProvider: 'groq' }, general: {}, voice: {} } });
  const widget = await import('../../src/widget/widget.js');
  const voice = await import('../../src/voice/voice.js');
  await new Promise((r) => setTimeout(r, 0));
  return { widget, voice };
}

describe('requestStartRecording', () => {
  it('with no key it cancels, opens the control panel and keeps the warm microphone', async () => {
    const { widget, voice } = await load();
    s.status = { ready: false, sttKeySet: false, reason: '' };
    s.starts = ['not-ready'];
    await expect(widget.requestStartRecording()).resolves.toBe('not-ready');
    expect(voice.cancelTake).toHaveBeenCalledWith('not-ready');
    expect(emitted).toContain('tamtama://setup');
    expect(invoked.some((c) => c.cmd === 'show_main')).toBe(true);
    expect(voice.releaseMicrophone).not.toHaveBeenCalled();
    expect(document.getElementById('widget-root').className).not.toContain('recording');
  });

  it('a start refused on stale state is retried once when the status says ready', async () => {
    const { widget, voice } = await load();
    s.starts = ['not-ready', 'started'];
    await expect(widget.requestStartRecording()).resolves.toBe('started');
    expect(voice.startRecording).toHaveBeenCalledTimes(2);
  });

  it('two refusals end idle, never in a recording state', async () => {
    const { widget, voice } = await load();
    s.starts = ['busy', 'busy'];
    await expect(widget.requestStartRecording()).resolves.toBe('not-ready');
    expect(voice.startRecording).toHaveBeenCalledTimes(2);
    expect(document.getElementById('widget-root').className).toContain('idle');
  });

  it('the start does not wait for the status refresh', async () => {
    const { widget, voice } = await load();
    let release;
    voice.refreshVoiceStatus.mockImplementationOnce(
      () => new Promise((r) => { release = () => r({ ready: true, sttKeySet: true }); }),
    );
    const pending = widget.requestStartRecording();
    await new Promise((r) => setTimeout(r, 0));
    expect(voice.startRecording).toHaveBeenCalledTimes(1);
    release();
    await expect(pending).resolves.toBe('started');
  });
});
