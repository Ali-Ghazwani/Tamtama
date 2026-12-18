// DSS-06: the paste route asks the backend whether the target is a console
// and writes the (possibly single-line) answer to the clipboard. These tests
// pin the JS side of that flow: which text reaches the clipboard, the order
// of the IPC calls, the fail-safe fallback, and that auto-Enter is untouched.
import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { CLIPBOARD_RESTORE_DELAY_MS } from '../../src/voice/voice.js';
import { fakeSnapshots } from './fake-clipboard.js';

const PANEL = `
  <button id="widget-circle-btn"></button>
  <div id="toast-stack" hidden></div>
`;

let voice;
let invoked;
let transcript;
let handlers;
let clipboard;
let snapshots;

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

beforeEach(async () => {
  vi.resetModules();
  invoked = [];
  handlers = {};
  clipboard = 'prior clipboard';
  // 2.4: Rust's snapshot and sequence-checked restore, modelled.
  snapshots = fakeSnapshots(() => clipboard, (v) => { clipboard = v; });
  transcript = 'line one\nline two';
  document.body.innerHTML = PANEL;
  globalThis.window = globalThis.window || {};
  globalThis.AudioContext = FakeAudioContext;
  window.AudioContext = FakeAudioContext;
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        invoked.push({ cmd, args });
        if (handlers[cmd]) return handlers[cmd](args);
        if (cmd === 'voice_status') {
          return { ready: true, reason: '', sttKeySet: true, textKeySet: true, onboarded: true };
        }
        if (cmd === 'transcribe') return { transcript, processed: '' };
        if (cmd === 'get_config') return {};
        if (cmd === 'read_clipboard') return clipboard;
        if (cmd === 'write_clipboard') {
          clipboard = args.text;
          snapshots.recordWrite(args);
          return null;
        }
        if (snapshots.handles(cmd)) return snapshots.run(cmd, args);
        return null;
      },
    },
    event: { listen: async () => () => {} },
  };
  navigator.mediaDevices = { getUserMedia: async () => ({ getTracks: () => [] }) };
  globalThis.MediaRecorder = FakeMediaRecorder;
  if (!Blob.prototype.arrayBuffer) {
    Blob.prototype.arrayBuffer = function arrayBuffer() { return Promise.resolve(new ArrayBuffer(4)); };
  }
  voice = await import('../../src/voice/voice.js');
  voice.initVoice({});
  await voice.refreshVoiceStatus();
});

afterEach(() => {
  vi.restoreAllMocks();
});

async function runTake(general, voiceCfg = { autoCopy: false }) {
  const store = await import('../../src/core/store.js');
  store.setState({ config: { general, voice: voiceCfg } });
  voice.initVoice({});
  await voice.startRecording();
  voice.stopRecording();
  await new Promise((r) => setTimeout(r, CLIPBOARD_RESTORE_DELAY_MS + 250));
}

const idx = (cmd, pick = () => true) => invoked.findIndex((i) => i.cmd === cmd && pick(i));

describe('paste route asks the backend for the target-safe text', () => {
  it('writes the text paste_text_for_target returns, before inject_paste', async () => {
    handlers.paste_text_for_target = () => 'a b';

    await runTake({ autoPaste: true });

    const ask = idx('paste_text_for_target');
    expect(ask).toBeGreaterThan(-1);
    expect(invoked[ask].args).toEqual({ text: 'line one\nline two' });
    const write = idx('write_clipboard', (i) => i.args?.text === 'a b');
    expect(write).toBeGreaterThan(ask);
    const paste = idx('inject_paste');
    expect(paste).toBeGreaterThan(write);
    // The raw multi-line transcript never reaches the clipboard on this route.
    expect(idx('write_clipboard', (i) => i.args?.text.includes('\n'))).toBe(-1);
  });

  it('falls back to a single line when the command rejects (fail safe)', async () => {
    handlers.paste_text_for_target = () => {
      throw new Error('ipc unavailable');
    };

    await runTake({ autoPaste: true });

    expect(idx('write_clipboard', (i) => i.args?.text === 'line one line two')).toBeGreaterThan(-1);
    expect(idx('write_clipboard', (i) => i.args?.text.includes('\n'))).toBe(-1);
    expect(idx('inject_paste')).toBeGreaterThan(-1);
  });

  it('the fallback merges CRLF and blank lines into single spaces', async () => {
    transcript = 'one\r\n\r\ntwo \n  three';
    handlers.paste_text_for_target = () => {
      throw new Error('ipc unavailable');
    };

    await runTake({ autoPaste: true });

    expect(idx('write_clipboard', (i) => i.args?.text === 'one two three')).toBeGreaterThan(-1);
  });

  it('treats a non-string answer as a failed call and still pastes one line', async () => {
    handlers.paste_text_for_target = () => null;

    await runTake({ autoPaste: true });

    expect(idx('write_clipboard', (i) => i.args?.text === 'line one line two')).toBeGreaterThan(-1);
    expect(idx('inject_paste')).toBeGreaterThan(-1);
  });

  it('keeps auto-Enter after the paste', async () => {
    handlers.paste_text_for_target = () => 'a b';

    await runTake({ autoPaste: true, autoEnter: true });

    const paste = idx('inject_paste');
    expect(paste).toBeGreaterThan(-1);
    expect(invoked.filter((i) => i.cmd === 'inject_enter').length).toBe(1);
    expect(idx('inject_enter')).toBeGreaterThan(paste);
  });

  it('restores the prior clipboard when it still holds the pasted text', async () => {
    handlers.paste_text_for_target = () => 'a b';

    await runTake({ autoPaste: true }, { autoCopy: false });

    const writes = invoked.filter((i) => i.cmd === 'write_clipboard').map((i) => i.args.text);
    // 2.4: the restore is Rust's own write, not a second write_clipboard.
    expect(writes).toEqual(['a b']);
    expect(invoked.filter((i) => i.cmd === 'clipboard_restore').length).toBe(1);
    expect(clipboard).toBe('prior clipboard');
  });

  it('does not ask the backend when auto-paste is off', async () => {
    await runTake({ autoPaste: false }, { autoCopy: true });

    expect(idx('paste_text_for_target')).toBe(-1);
    expect(idx('inject_paste')).toBe(-1);
  });

  it('still takes the typed fallback with the original text when inject_paste fails', async () => {
    handlers.paste_text_for_target = () => 'a b';
    handlers.inject_paste = () => {
      throw new Error('Paste injection failed');
    };

    await runTake({ autoPaste: true });

    expect(
      idx('inject_text', (i) => i.args?.text === 'line one\nline two'),
    ).toBeGreaterThan(-1);
  });
});
