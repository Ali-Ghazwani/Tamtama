// 2.4 / R-54: the paste route keeps the whole clipboard in Rust and asks
// Rust to put it back. These pin the renderer's side of that contract: the
// write is tied to the snapshot, a partial restore is announced, a snapshot
// that will not be restored is freed, and auto-copy takes no paste snapshot.
import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { CLIPBOARD_RESTORE_DELAY_MS } from '../../src/voice/voice.js';
import { fakeSnapshots } from './fake-clipboard.js';

const PANEL = `
  <button id="widget-circle-btn"></button>
  <div id="toast-stack" hidden></div>
`;

let voice;
let invoked;
let handlers;
let notices;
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
    const length = 16000 * 0.5;
    const channelData = new Float32Array(length).fill(0.2);
    return { numberOfChannels: 1, sampleRate: 16000, getChannelData: () => channelData };
  }
  close() {}
}

beforeEach(async () => {
  vi.resetModules();
  invoked = [];
  handlers = {};
  notices = [];
  clipboard = 'OLD';
  snapshots = fakeSnapshots(() => clipboard, (v) => { clipboard = v; });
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
        if (cmd === 'transcribe') return { transcript: 'hello world', processed: '' };
        if (cmd === 'get_config') return {};
        if (cmd === 'paste_text_for_target') return args?.text;
        if (cmd === 'inject_paste') return 'done';
        if (cmd === 'write_clipboard') {
          clipboard = args.text;
          snapshots.recordWrite(args);
          return null;
        }
        if (snapshots.handles(cmd)) return snapshots.run(cmd, args);
        return null;
      },
    },
    event: {
      listen: async () => () => {},
      emit: async () => {},
      emitTo: async (_target, name, payload) => {
        if (name === 'tamtama://panel-notice') notices.push(payload);
      },
    },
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

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const calls = (cmd) => invoked.filter((i) => i.cmd === cmd);

async function configure(general, voiceCfg = { autoCopy: false }) {
  const store = await import('../../src/core/store.js');
  store.setState({ config: { general, voice: voiceCfg } });
}

async function takeOnce() {
  await voice.startRecording();
  voice.stopRecording();
  await sleep(CLIPBOARD_RESTORE_DELAY_MS + 250);
}

describe('the paste route and the Rust clipboard snapshot', () => {
  it('ties the dictation write to the snapshot and restores it', async () => {
    await configure({ autoPaste: true, autoEnter: false });
    await takeOnce();

    const snapshotId = 1;
    expect(calls('write_clipboard')[0].args).toEqual({ text: 'hello world', snapshot: snapshotId });
    expect(calls('clipboard_restore').map((c) => c.args)).toEqual([{ id: snapshotId }]);
    expect(clipboard).toBe('OLD');
    expect(notices).toEqual([]);
  });

  it('announces a partial restore', async () => {
    await configure({ autoPaste: true, autoEnter: false });
    handlers.clipboard_restore = (args) => {
      snapshots.run('clipboard_restore', args);
      return 'partial';
    };
    await takeOnce();

    expect(notices).toHaveLength(1);
    expect(notices[0].title).toBe('Clipboard partly restored');
  });

  it('says so when the clipboard could not be kept before the paste', async () => {
    await configure({ autoPaste: true, autoEnter: false });
    handlers.clipboard_snapshot = () => {
      throw new Error('Failed to open Windows clipboard');
    };
    await takeOnce();

    expect(calls('clipboard_restore')).toHaveLength(0);
    expect(notices).toHaveLength(1);
    expect(notices[0].title).toBe('Clipboard was replaced');
    expect(notices[0].desc).toMatch(/could not keep the clipboard/);
  });

  it('frees the snapshot when the text stays on the clipboard (no target)', async () => {
    await configure({ autoPaste: true, autoEnter: false });
    handlers.inject_paste = () => {
      throw new Error('No reliable paste target window; the text was left on the clipboard.');
    };
    await takeOnce();

    expect(calls('clipboard_restore')).toHaveLength(0);
    expect(calls('clipboard_discard').map((c) => c.args)).toEqual([{ id: 1 }]);
    expect(snapshots.snapshots.size).toBe(0);
    expect(clipboard).toBe('hello world');
  });

  it('with auto-copy on the paste route takes no snapshot of its own', async () => {
    await configure({ autoPaste: true, autoEnter: false }, { autoCopy: true });
    await takeOnce();

    // One snapshot: the auto-copy write's, freed once the copy stands.
    expect(calls('clipboard_snapshot')).toHaveLength(1);
    expect(calls('clipboard_restore')).toHaveLength(0);
    expect(snapshots.snapshots.size).toBe(0);
    expect(clipboard).toBe('hello world');
  });
});
