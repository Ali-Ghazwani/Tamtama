import { describe, it, expect, beforeEach, vi } from 'vitest';

// H3: voice.js runs inside the widget and notify() sent its notice with
// emitTo(['main'], 'tamtama://notice'). Real Tauri registers a JS listen()
// with target `Any` and emit_to does NOT filter `Any` listeners, so the
// widget's own notice listener (error badge, ends a live take) heard it.
// This bus models those semantics: emitTo reaches every listener of the event
// name, whatever the target. Rust broadcasts (app.emit) use the same bus.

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

const toastMock = vi.fn();
vi.mock('../../src/components/toast.js', () => ({
  toast: (...a) => toastMock(...a),
  successToast: vi.fn(),
  errorToast: vi.fn(),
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

let listeners;

/** Rust `app.emit`: every listener of the name, every window. */
function rustBroadcast(event, payload) {
  listeners.filter((l) => l.event === event).forEach((l) => l.cb({ event, payload }));
}

const WIDGET_DOM = `
  <div id="widget-root" class="w recording"></div>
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

function installTauri(stackHtml) {
  listeners = [];
  document.body.innerHTML = WIDGET_DOM + stackHtml;
  globalThis.window = globalThis.window || {};
  window.__TAURI__ = {
    core: {
      invoke: async (cmd) => {
        if (cmd === 'voice_status') {
          return { ready: true, sttKeySet: true, textKeySet: true };
        }
        if (cmd === 'get_config') {
          return { general: { autoPaste: true, autoEnter: false, locale: 'en' }, voice: {}, ai: {} };
        }
        return null;
      },
    },
    event: {
      listen: async (event, cb) => {
        listeners.push({ event, cb });
        return () => {};
      },
      emit: async (event, payload) => rustBroadcast(event, payload),
      // Real Tauri: the target does not filter `Any` listeners.
      emitTo: async (_target, event, payload) => rustBroadcast(event, payload),
    },
  };
  window.matchMedia = window.matchMedia
    || (() => ({ matches: false, addListener() {}, removeListener() {} }));
}

async function boot() {
  const voiceActual = await vi.importActual('../../src/voice/voice.js');
  await import('../../src/widget/widget.js');
  await import('../../src/panel/main.js');
  await new Promise((r) => setTimeout(r, 0));
  const voiceMock = await import('../../src/voice/voice.js');
  return { voiceActual, voiceMock };
}

const tick = () => new Promise((r) => setTimeout(r, 0));
const root = () => document.getElementById('widget-root');

beforeEach(() => {
  vi.resetModules();
  toastMock.mockClear();
  navigator.mediaDevices = {
    getUserMedia: vi.fn(async () => {
      const e = new Error('denied');
      e.name = 'NotAllowedError';
      throw e;
    }),
  };
});

describe('a notice raised inside the widget (real Tauri Any delivery)', () => {
  beforeEach(() => installTauri('<div id="toast-stack" hidden></div>'));

  it('1: reaches the panel toast with the same title/desc/variant and never the widget handler', async () => {
    const { voiceActual, voiceMock } = await boot();
    voiceMock.isTakeInProgress.mockReturnValue(true);
    const stopsBefore = voiceMock.stopRecording.mock.calls.length;
    const cancelsBefore = voiceMock.cancelTake.mock.calls.length;

    // The real voice.js notify() with an ERROR variant (mic refused on start).
    await voiceActual.refreshVoiceStatus();
    await voiceActual.startRecording();
    await tick();

    expect(toastMock).toHaveBeenCalledTimes(1);
    expect(toastMock.mock.calls[0][0]).toMatchObject({
      title: expect.any(String),
      variant: 'error',
    });
    expect(root().className, 'no error badge from the widget hearing its own notice').not.toContain('err');
    expect(voiceMock.stopRecording.mock.calls.length, 'a live take must not be ended').toBe(stopsBefore);
    expect(voiceMock.cancelTake.mock.calls.length).toBe(cancelsBefore);
  });

  it('1/4: the copy confirmation is toasted exactly once, with its title and variant', async () => {
    const { voiceActual } = await boot();

    await voiceActual.copyTextToClipboard('hello');
    await tick();

    expect(toastMock).toHaveBeenCalledTimes(1);
    expect(toastMock.mock.calls[0][0]).toEqual({ title: 'Copied to clipboard!', desc: '', variant: 'success' });
    expect(root().className).not.toContain('err');
  });

  it('2: a Rust error notice still badges the widget, ends the live take, and toasts on the panel', async () => {
    const { voiceMock } = await boot();
    voiceMock.isTakeInProgress.mockReturnValue(true);

    rustBroadcast('tamtama://notice', { title: 'voice.failed', desc: 'd', variant: 'error' });
    await tick();

    expect(voiceMock.stopRecording).toHaveBeenCalled();
    expect(root().className).toContain('err');
    expect(toastMock).toHaveBeenCalledTimes(1);
    expect(toastMock.mock.calls[0][0]).toMatchObject({ variant: 'error', desc: expect.any(String) });
  });

  it('3: a Rust success notice leaves the widget alone and toasts on the panel', async () => {
    const { voiceMock } = await boot();
    voiceMock.isTakeInProgress.mockReturnValue(true);
    const stopsBefore = voiceMock.stopRecording.mock.calls.length;

    rustBroadcast('tamtama://notice', { title: 'common.copied', desc: '', variant: 'success' });
    await tick();

    expect(voiceMock.stopRecording.mock.calls.length).toBe(stopsBefore);
    expect(root().className).not.toContain('err');
    expect(toastMock).toHaveBeenCalledTimes(1);
    expect(toastMock.mock.calls[0][0]).toMatchObject({ variant: 'success' });
  });
});

describe('a notice raised where a toast stack is visible', () => {
  it('5: toasts locally and emits nothing', async () => {
    installTauri('<div id="toast-stack"></div>');
    const emitted = [];
    const orig = window.__TAURI__.event.emitTo;
    window.__TAURI__.event.emitTo = async (...a) => { emitted.push(a); return orig(...a); };
    const { voiceActual } = await boot();
    toastMock.mockClear();

    await voiceActual.copyTextToClipboard('hello');
    await tick();

    expect(emitted).toEqual([]);
    expect(toastMock).toHaveBeenCalledTimes(1);
    expect(toastMock.mock.calls[0][0]).toEqual({ title: 'Copied to clipboard!', desc: '', variant: 'success' });
  });
});

describe('feature B notices on the panel', () => {
  beforeEach(() => installTauri('<div id="toast-stack" hidden></div>'));

  it('a held echo toasts as an error on the panel and waits on the widget like any info notice', async () => {
    const { voiceMock } = await boot();
    voiceMock.isTakeInProgress.mockReturnValue(true);
    const stopsBefore = voiceMock.stopRecording.mock.calls.length;

    rustBroadcast('tamtama://notice', {
      title: 'voice.vocabEchoTitle',
      desc: 'voice.vocabEchoDesc',
      variant: 'info',
      severity: 'error',
    });
    await tick();

    expect(toastMock.mock.calls.at(-1)[0]).toMatchObject({ variant: 'error' });
    expect(voiceMock.stopRecording.mock.calls.length, 'R-10: the live take goes on').toBe(stopsBefore);
  });

  it('a learned rule is announced only when the stored config holds it', async () => {
    await boot();
    const invoke = window.__TAURI__.core.invoke;
    window.__TAURI__.core.invoke = async (cmd, args) => {
      if (cmd === 'get_config') {
        return { general: { locale: 'en' }, ai: {}, voice: { replacements: [{ from: 'reakt', to: 'React', enabled: true }] } };
      }
      return invoke(cmd, args);
    };
    toastMock.mockClear();

    rustBroadcast('tamtama://correction-learned', [
      { from: 'reakt', to: 'React', enabled: true },
      { from: 'forged', to: 'x', enabled: true },
    ]);
    await vi.waitFor(() => expect(toastMock).toHaveBeenCalledTimes(1));
    await tick();

    expect(toastMock).toHaveBeenCalledTimes(1);
    expect(toastMock.mock.calls[0][0].desc).toContain('"reakt" to "React"');
    expect(toastMock.mock.calls[0][0].action).toBeTruthy();
  });
});
