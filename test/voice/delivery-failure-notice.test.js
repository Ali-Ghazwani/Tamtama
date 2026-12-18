import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { fakeSnapshots } from './fake-clipboard.js';

// H1/H3 rework (review D2): a real delivery failure (paste failed and the typed
// fallback failed) used to reach the widget's pill through the self-echoed
// tamtama://notice. After the H3 split it reached only the panel, so the pill
// stayed in the done state. The renderer now reports the failure to the widget
// through a DIRECT callback (onDeliveryFailed), and the panel still gets its
// toast on tamtama://panel-notice. This file runs the real voice.js delivery
// path on a bus with real Tauri `Any` delivery.

const CLIPBOARD_RESTORE_DELAY_MS = 150;
// voice.pasteFailed (English locale).
const FAILED_TEXT = 'Could not insert text into the active app.';

const PANEL = `
  <div id="widget-root"></div>
  <div id="widget-capsule"></div>
  <div id="widget-processing"></div>
  <div id="widget-done"></div>
  <div id="capsule-mic-btn"></div>
  <div id="capsule-cancel-btn"></div>
  <div id="proc-cancel-btn"></div>
  <div id="capsule-wave"></div>
  <div id="capsule-status"></div>
  <div id="timer-val"></div>
  <button id="widget-circle-btn"></button>
  <div id="widget-dock"></div>
  <button id="btn-mode-raw"></button><button id="btn-mode-rewrite"></button>
  <button id="btn-mode-tech"></button><button id="btn-mode-struct"></button>
  <button id="btn-open-settings"></button>
  <button id="btn-recorder-hotkey"></button><div id="voice-hotkey-display"></div>
  <div id="toast-stack" hidden></div>
`;

let voice;
let invoked;
let handlers;
// Tauri event bus: `listeners` is every JS listen() registration (target Any).
let listeners;
let panelNotices;

class FakeMediaRecorder {
  constructor() {
    this.mimeType = 'audio/webm';
    this.state = 'inactive';
  }
  start() { this.state = 'recording'; }
  stop() {
    this.state = 'inactive';
    this.ondataavailable?.({ data: new Blob(['x'], { type: 'audio/webm' }) });
    this.onstop?.();
  }
}

class FakeAudioContext {
  async decodeAudioData() {
    const sampleRate = 16000;
    const length = 16000 * 0.5;
    const channelData = new Float32Array(length);
    for (let i = 0; i < length; i++) {
      channelData[i] = Math.sin((2 * Math.PI * 440 * i) / sampleRate) * 0.4;
    }
    return { numberOfChannels: 1, sampleRate, getChannelData: () => channelData };
  }
  close() {}
}

/** Real Tauri Any semantics: emit_to ignores the target and reaches every listener. */
function anyBroadcast(name, payload) {
  listeners.filter((l) => l.name === name).forEach((l) => l.cb({ event: name, payload }));
}

beforeEach(async () => {
  vi.resetModules();
  invoked = [];
  handlers = {};
  listeners = [];
  panelNotices = [];
  document.body.innerHTML = PANEL;
  globalThis.window = globalThis.window || {};
  globalThis.AudioContext = FakeAudioContext;
  window.AudioContext = FakeAudioContext;
  window.matchMedia =
    window.matchMedia || (() => ({ matches: false, addListener() {}, removeListener() {} }));
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        invoked.push({ cmd, args });
        if (handlers[cmd]) return handlers[cmd](args);
        if (cmd === 'voice_status') {
          return { ready: true, reason: '', sttKeySet: true, textKeySet: true, onboarded: true };
        }
        if (cmd === 'transcribe') return { transcript: 'hello world', processed: '' };
        if (cmd === 'get_config') return {};
        if (cmd === 'read_clipboard') return 'prior';
        return null;
      },
    },
    event: {
      listen: async (name, cb) => {
        listeners.push({ name, cb });
        return () => {};
      },
      emit: async (name, payload) => anyBroadcast(name, payload),
      emitTo: async (_target, name, payload) => {
        if (name === 'tamtama://panel-notice') panelNotices.push(payload);
        anyBroadcast(name, payload);
      },
    },
  };
  navigator.mediaDevices = { getUserMedia: async () => ({ getTracks: () => [] }) };
  globalThis.MediaRecorder = FakeMediaRecorder;
  if (!Blob.prototype.arrayBuffer) {
    Blob.prototype.arrayBuffer = function arrayBuffer() { return Promise.resolve(new ArrayBuffer(4)); };
  }
  voice = await import('../../src/voice/voice.js');
  await voice.refreshVoiceStatus();
});

afterEach(() => {
  vi.restoreAllMocks();
});

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const count = (cmd) => invoked.filter((i) => i.cmd === cmd).length;
const logs = () => invoked.filter((i) => i.cmd === 'debug_log').map((i) => i.args?.line);
async function waitFor(pred) {
  for (let i = 0; i < 200 && !pred(); i += 1) await sleep(10);
}

async function configure(general) {
  const store = await import('../../src/core/store.js');
  store.setState({ config: { general, voice: { autoCopy: false } } });
}

function paste_and_typing_fail() {
  handlers.inject_paste = () => {
    throw new Error('Paste injection failed');
  };
  handlers.inject_text = () => {
    throw new Error('Typing failed');
  };
}

/** One take to delivery; resolves once the delivery path has settled. */
async function takeOnce(untilLog) {
  await voice.startRecording();
  voice.stopRecording();
  await waitFor(() => (untilLog ? logs().includes(untilLog) : count('inject_text') > 0));
  await sleep(CLIPBOARD_RESTORE_DELAY_MS + 250);
}

describe('a delivery failure reaches the pill by a direct callback', () => {
  it('19: paste and typed fallback both fail -> onDeliveryFailed once, panel notice emitted once', async () => {
    await configure({ autoPaste: true, autoEnter: false });
    paste_and_typing_fail();
    const onDeliveryFailed = vi.fn();
    voice.initVoice({ onDeliveryFailed });

    await takeOnce();

    expect(onDeliveryFailed).toHaveBeenCalledTimes(1);
    expect(onDeliveryFailed).toHaveBeenCalledWith(FAILED_TEXT);
    expect(panelNotices).toHaveLength(1);
    expect(panelNotices[0]).toEqual({ title: 'Error', desc: FAILED_TEXT, variant: 'error' });
  });

  it('21: the failure reaches the panel and the widget notice handler is NOT invoked (Any bus)', async () => {
    await configure({ autoPaste: true, autoEnter: false });
    paste_and_typing_fail();
    voice.initVoice({ onDeliveryFailed: vi.fn() });
    const widgetNoticeHandler = vi.fn();
    listeners.push({ name: 'tamtama://notice', cb: widgetNoticeHandler });

    await takeOnce();

    expect(panelNotices).toHaveLength(1);
    expect(
      widgetNoticeHandler,
      'a renderer notice must not reach the widget notice listener (H3)',
    ).not.toHaveBeenCalled();
  });

  it('22: the clipboard-used info notice raises no pill callback, only the panel notice', async () => {
    await configure({ autoPaste: true, autoEnter: false });
    handlers.inject_paste = () => 'done';
    handlers.read_clipboard = () => null;
    const onDeliveryFailed = vi.fn();
    voice.initVoice({ onDeliveryFailed });

    await takeOnce('deliver=paste ok');
    await waitFor(() => panelNotices.length > 0);

    expect(onDeliveryFailed).not.toHaveBeenCalled();
    expect(panelNotices.some((n) => n.variant === 'info')).toBe(true);
  });

  it('F-10: a take too long to type stays on the clipboard instead', async () => {
    await configure({ autoPaste: true, autoEnter: false });
    const long = 'word '.repeat(4001).trim();
    handlers.transcribe = () => ({ transcript: long, processed: '' });
    handlers.inject_paste = () => {
      throw new Error('Paste injection failed');
    };
    const onDeliveryFailed = vi.fn();
    voice.initVoice({ onDeliveryFailed });

    await takeOnce('deliver=skipped:too-long-to-type');

    expect(count('inject_text')).toBe(0);
    const writes = invoked.filter((i) => i.cmd === 'write_clipboard').map((i) => i.args.text);
    expect(writes.at(-1)).toBe(long);
    // H-08: the pill says where the text is; the panel is usually hidden.
    expect(onDeliveryFailed).toHaveBeenCalledWith('The text is too long to type; it is on your clipboard.');
    expect(panelNotices.some((n) => n.variant === 'success')).toBe(false);
  });

  it('H-08: no reliable paste target -> the pill is told the text is on the clipboard', async () => {
    await configure({ autoPaste: true, autoEnter: true });
    handlers.inject_paste = () => {
      throw new Error('No reliable paste target window; the text was left on the clipboard.');
    };
    const onDeliveryFailed = vi.fn();
    voice.initVoice({ onDeliveryFailed });

    await takeOnce('deliver=skipped:no-target');

    expect(onDeliveryFailed).toHaveBeenCalledTimes(1);
    expect(onDeliveryFailed.mock.calls[0][0]).toMatch(/clipboard/i);
    expect(count('inject_text')).toBe(0);
    expect(count('inject_enter')).toBe(0);
    expect(panelNotices.some((n) => n.variant === 'success')).toBe(false);
  });

  it('H-09: after the typed fallback the prior clipboard is put back', async () => {
    await configure({ autoPaste: true, autoEnter: false });
    let clipboard = 'prior';
    // 2.4: Rust's snapshot and sequence-checked restore, modelled.
    const snapshots = fakeSnapshots(() => clipboard, (v) => { clipboard = v; });
    handlers.read_clipboard = () => clipboard;
    handlers.write_clipboard = (args) => { clipboard = args.text; snapshots.recordWrite(args); return null; };
    for (const cmd of ['clipboard_snapshot', 'clipboard_restore', 'clipboard_discard']) {
      handlers[cmd] = (args) => snapshots.run(cmd, args);
    }
    handlers.inject_paste = () => {
      throw new Error('Paste injection failed');
    };
    handlers.inject_text = () => 'done';
    voice.initVoice({ onDeliveryFailed: vi.fn() });

    await takeOnce('deliver=typed ok');
    await waitFor(() => clipboard === 'prior');

    expect(clipboard).toBe('prior');
  });

  it('H-13: keys sent and then cancelled -> no Enter, no typed fallback, clipboard restored after the hold', async () => {
    await configure({ autoPaste: true, autoEnter: true });
    let clipboard = 'prior';
    // 2.4: Rust's snapshot and sequence-checked restore, modelled.
    const snapshots = fakeSnapshots(() => clipboard, (v) => { clipboard = v; });
    handlers.read_clipboard = () => clipboard;
    handlers.write_clipboard = (args) => { clipboard = args.text; snapshots.recordWrite(args); return null; };
    for (const cmd of ['clipboard_snapshot', 'clipboard_restore', 'clipboard_discard']) {
      handlers[cmd] = (args) => snapshots.run(cmd, args);
    }
    handlers.inject_paste = () => 'sent_cancelled';
    const onDeliveryFailed = vi.fn();
    voice.initVoice({ onDeliveryFailed });

    await takeOnce('deliver=paste sent-cancelled');
    await waitFor(() => clipboard === 'prior');

    expect(count('inject_enter')).toBe(0);
    expect(count('inject_text')).toBe(0);
    expect(onDeliveryFailed).not.toHaveBeenCalled();
    expect(clipboard).toBe('prior');
  });

  it('23: a cancelled paste is not a failure -> no pill callback', async () => {
    await configure({ autoPaste: true, autoEnter: false });
    handlers.inject_paste = () => 'cancelled';
    const onDeliveryFailed = vi.fn();
    voice.initVoice({ onDeliveryFailed });

    await takeOnce('deliver=paste cancelled');

    expect(count('inject_text')).toBe(0);
    expect(onDeliveryFailed).not.toHaveBeenCalled();
    expect(panelNotices.some((n) => n.variant === 'error')).toBe(false);
  });
});
