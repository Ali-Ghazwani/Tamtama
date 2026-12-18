// B5: a cancel must stop the auto-Enter that follows a paste or a typed
// delivery. The backend now reports a cancelled injection as the distinct
// outcome 'cancelled' (anything else is a normal completion); the renderer
// must not press Enter, log success or fall back to typing on it, and Escape
// during delivery (widget idle/done, no recording) must invalidate the take.
import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { CLIPBOARD_RESTORE_DELAY_MS } from '../../src/voice/voice.js';
import { fakeSnapshots } from './fake-clipboard.js';

const PANEL = `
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
let notices;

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
  notices = [];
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
const count = (cmd) => invoked.filter((i) => i.cmd === cmd).length;
const logs = () => invoked.filter((i) => i.cmd === 'debug_log').map((i) => i.args?.line);

async function configure(general) {
  const store = await import('../../src/core/store.js');
  store.setState({ config: { general, voice: { autoCopy: false } } });
}

async function takeOnce() {
  await voice.startRecording();
  voice.stopRecording();
  await sleep(CLIPBOARD_RESTORE_DELAY_MS + 250);
}

async function waitFor(pred) {
  for (let i = 0; i < 200 && !pred(); i += 1) await sleep(10);
}

describe('a cancelled delivery never presses Enter', () => {
  it('#1 paste done + autoEnter on: inject_enter runs exactly once', async () => {
    await configure({ autoPaste: true, autoEnter: true });
    handlers.inject_paste = () => 'done';
    await takeOnce();
    expect(count('inject_enter')).toBe(1);
    expect(logs()).toContain('deliver=paste ok');
  });

  it('#2 paste reported cancelled: no Enter, no success log, no typed fallback', async () => {
    await configure({ autoPaste: true, autoEnter: true });
    handlers.inject_paste = () => 'cancelled';
    await takeOnce();
    expect(count('inject_paste')).toBe(1);
    expect(count('inject_enter')).toBe(0);
    expect(count('inject_text')).toBe(0);
    expect(logs()).not.toContain('deliver=paste ok');
    expect(logs()).not.toContain('autoenter=on');
    expect(logs()).toContain('deliver=paste cancelled');
  });

  it('#5 Enter reported cancelled: never retried and never retyped', async () => {
    await configure({ autoPaste: true, autoEnter: true });
    handlers.inject_paste = () => 'done';
    handlers.inject_enter = () => 'cancelled';
    await takeOnce();
    expect(count('inject_enter')).toBe(1);
    expect(count('inject_text')).toBe(0);
    expect(logs()).not.toContain('autoenter=failed');
    expect(logs()).toContain('autoenter=cancelled');
  });

  it('#5b Enter reported cancelled after a typed delivery is logged, not retried', async () => {
    await configure({ autoPaste: true, autoEnter: true });
    handlers.inject_paste = () => {
      throw new Error('Paste injection failed');
    };
    handlers.inject_text = () => 'done';
    handlers.inject_enter = () => 'cancelled';
    await takeOnce();
    expect(count('inject_enter')).toBe(1);
    expect(logs()).toContain('autoenter=cancelled');
    expect(logs()).not.toContain('autoenter=failed');
  });

  it('#6 typed fallback reported cancelled: no Enter', async () => {
    await configure({ autoPaste: true, autoEnter: true });
    handlers.inject_paste = () => {
      throw new Error('Paste injection failed');
    };
    handlers.inject_text = () => 'cancelled';
    await takeOnce();
    expect(count('inject_text')).toBe(1);
    expect(count('inject_enter')).toBe(0);
    expect(logs()).not.toContain('deliver=typed ok');
    expect(logs()).toContain('deliver=typed cancelled');
  });

  it('#6b typed fallback done: Enter follows', async () => {
    await configure({ autoPaste: true, autoEnter: true });
    handlers.inject_paste = () => {
      throw new Error('Paste injection failed');
    };
    handlers.inject_text = () => 'done';
    await takeOnce();
    expect(count('inject_enter')).toBe(1);
    expect(logs()).toContain('deliver=typed ok');
  });

  it('#7 autoEnter off: inject_enter is never invoked', async () => {
    await configure({ autoPaste: true, autoEnter: false });
    handlers.inject_paste = () => 'done';
    await takeOnce();
    expect(count('inject_paste')).toBe(1);
    expect(count('inject_enter')).toBe(0);
  });

  it('#8 a cancelled take does not poison the next one', async () => {
    await configure({ autoPaste: true, autoEnter: true });
    let n = 0;
    handlers.inject_paste = () => {
      n += 1;
      return n === 1 ? 'cancelled' : 'done';
    };
    await takeOnce();
    expect(count('inject_enter')).toBe(0);
    await takeOnce();
    expect(count('inject_paste')).toBe(2);
    expect(count('inject_enter')).toBe(1);
  });

  it('#3 Escape during delivery (widget idle, no recording) stops the Enter', async () => {
    await import('../../src/widget/widget.js');
    await sleep(50);
    // widget.js loads the (empty) config on import; configure afterwards.
    await configure({ autoPaste: true, autoEnter: true });
    let release;
    const gate = new Promise((r) => {
      release = r;
    });
    handlers.inject_paste = () => gate;
    await voice.startRecording();
    voice.stopRecording();
    await waitFor(() => count('inject_paste') > 0);
    expect(count('inject_paste')).toBe(1);
    expect(voice.isTakeInProgress()).toBe(false);

    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    expect(count('cancel_injection')).toBeGreaterThan(0);
    release('done');
    await sleep(CLIPBOARD_RESTORE_DELAY_MS + 250);

    expect(count('inject_enter')).toBe(0);
    expect(logs()).not.toContain('autoenter=on');
  });

  it('Escape with no delivery in flight leaves the next take working', async () => {
    await import('../../src/widget/widget.js');
    await sleep(50);
    // widget.js loads the (empty) config on import; configure afterwards.
    await configure({ autoPaste: true, autoEnter: true });
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    handlers.inject_paste = () => 'done';
    await takeOnce();
    expect(count('inject_enter')).toBe(1);
  });
});

describe('a cancelled paste still restores the prior clipboard (compare-and-swap)', () => {
  let clipboard;
  let writes;
  let snapshots;

  // 2.4: Rust keeps the pre-take clipboard (clipboard_snapshot) and puts it
  // back only while the clipboard still holds the take's write
  // (clipboard_restore compares the sequence number; a changed value models
  // it). `snapshotImpl` replaces the snapshot, e.g. with one that fails.
  function wireClipboard(snapshotImpl) {
    clipboard = 'OLD';
    writes = [];
    snapshots = fakeSnapshots(() => clipboard, (v) => { clipboard = v; });
    handlers.read_clipboard = () => clipboard;
    handlers.clipboard_snapshot = snapshotImpl || (() => snapshots.run('clipboard_snapshot'));
    handlers.clipboard_restore = (args) => snapshots.run('clipboard_restore', args);
    handlers.clipboard_discard = (args) => snapshots.run('clipboard_discard', args);
    handlers.write_clipboard = (args) => {
      writes.push(args.text);
      clipboard = args.text;
      snapshots.recordWrite(args);
      return null;
    };
  }

  // Starts a take whose inject_paste stays pending until `release` is called.
  async function pendingPaste() {
    let release;
    const gate = new Promise((r) => {
      release = r;
    });
    handlers.inject_paste = () => gate;
    await voice.startRecording();
    voice.stopRecording();
    await waitFor(() => count('inject_paste') > 0);
    expect(count('inject_paste')).toBe(1);
    return release;
  }

  it('#10 Escape during delivery, paste done: the prior clipboard comes back, no Enter', async () => {
    await import('../../src/widget/widget.js');
    await sleep(50);
    await configure({ autoPaste: true, autoEnter: true });
    wireClipboard();
    const release = await pendingPaste();
    expect(clipboard).toBe('hello world');

    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    release('done');
    await sleep(CLIPBOARD_RESTORE_DELAY_MS + 250);

    expect(clipboard).toBe('OLD');
    expect(count('inject_enter')).toBe(0);
  });

  it('#11 the user copied something meanwhile: it is left alone, no Enter', async () => {
    await import('../../src/widget/widget.js');
    await sleep(50);
    await configure({ autoPaste: true, autoEnter: true });
    wireClipboard();
    const release = await pendingPaste();

    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    clipboard = 'USER COPY';
    release('done');
    await sleep(CLIPBOARD_RESTORE_DELAY_MS + 250);

    expect(clipboard).toBe('USER COPY');
    expect(writes).toEqual(['hello world']);
    expect(count('inject_enter')).toBe(0);
  });

  it('#12 paste reported cancelled: restored, no Enter, no typed fallback', async () => {
    await configure({ autoPaste: true, autoEnter: true });
    wireClipboard();
    handlers.inject_paste = () => 'cancelled';
    await takeOnce();

    expect(clipboard).toBe('OLD');
    expect(count('inject_enter')).toBe(0);
    expect(count('inject_text')).toBe(0);
  });

  it('#13 cancelTake() after the clipboard write, before the paste resolves', async () => {
    await configure({ autoPaste: true, autoEnter: true });
    wireClipboard();
    const release = await pendingPaste();
    expect(clipboard).toBe('hello world');

    await voice.cancelTake();
    release('done');
    await sleep(CLIPBOARD_RESTORE_DELAY_MS + 250);

    expect(clipboard).toBe('OLD');
    expect(count('inject_enter')).toBe(0);
  });

  it('#13b cancelTake() while the paste call is pending and then fails still restores', async () => {
    await configure({ autoPaste: true, autoEnter: true });
    wireClipboard();
    let fail;
    const gate = new Promise((_, rej) => {
      fail = rej;
    });
    handlers.inject_paste = () => gate;
    await voice.startRecording();
    voice.stopRecording();
    await waitFor(() => count('inject_paste') > 0);
    await voice.cancelTake();
    fail(new Error('Paste injection failed'));
    await sleep(CLIPBOARD_RESTORE_DELAY_MS + 250);

    expect(clipboard).toBe('OLD');
    expect(count('inject_text')).toBe(0);
    expect(count('inject_enter')).toBe(0);
  });

  it('#14 no prior clipboard snapshot: a cancel writes nothing back and does not throw', async () => {
    await configure({ autoPaste: true, autoEnter: true });
    wireClipboard(() => {
      throw new Error('clipboard unreadable');
    });
    handlers.inject_paste = () => 'cancelled';
    await takeOnce();

    expect(writes).toEqual(['hello world']);
    expect(count('inject_enter')).toBe(0);
  });

  it('#14b no prior snapshot: the cancel path asks for no restore', async () => {
    await configure({ autoPaste: true, autoEnter: true });
    wireClipboard(() => {
      throw new Error('clipboard unreadable');
    });
    handlers.inject_paste = () => 'cancelled';
    await takeOnce();
    expect(count('clipboard_snapshot')).toBe(1);
    expect(count('clipboard_restore')).toBe(0);
  });

  it('prior known but the clipboard text unreadable at rollback: still restored (Rust compares the sequence number)', async () => {
    await configure({ autoPaste: true, autoEnter: true });
    wireClipboard();
    handlers.read_clipboard = () => {
      throw new Error('clipboard unreadable');
    };
    handlers.inject_paste = () => 'cancelled';
    await takeOnce();
    expect(clipboard).toBe('OLD');
  });

  it('clipboard text unreadable at the end of the hold (no cancel): the prior clipboard is still restored', async () => {
    await configure({ autoPaste: true, autoEnter: false });
    wireClipboard();
    handlers.read_clipboard = () => {
      throw new Error('clipboard unreadable');
    };
    handlers.inject_paste = () => 'done';
    await takeOnce();
    expect(clipboard).toBe('OLD');
  });

  it('no prior snapshot and no cancel: the user is told, nothing is restored', async () => {
    await configure({ autoPaste: true, autoEnter: false });
    wireClipboard(() => {
      throw new Error('clipboard unreadable');
    });
    handlers.inject_paste = () => 'done';
    await takeOnce();
    expect(count('clipboard_restore')).toBe(0);
    expect(writes).toEqual(['hello world']);
  });

  it('a cancel before the dictation was ever written leaves the clipboard untouched', async () => {
    await configure({ autoPaste: true, autoEnter: true });
    wireClipboard();
    let calls = 0;
    handlers.write_clipboard = (args) => {
      calls += 1;
      if (calls === 1) {
        // The dictation write fails while a cancel lands.
        return voice.cancelTake().then(() => {
          throw new Error('write failed');
        });
      }
      writes.push(args.text);
      clipboard = args.text;
      snapshots.recordWrite(args);
      return null;
    };
    await takeOnce();
    expect(writes).toEqual([]);
    expect(clipboard).toBe('OLD');
    expect(count('inject_paste')).toBe(0);
    expect(count('inject_text')).toBe(0);
  });

  it('a cancel landing while the dictation is being written rolls it back before any paste', async () => {
    await configure({ autoPaste: true, autoEnter: true });
    wireClipboard();
    handlers.write_clipboard = async (args) => {
      writes.push(args.text);
      clipboard = args.text;
      snapshots.recordWrite(args);
      if (writes.length === 1) await voice.cancelTake();
      return null;
    };
    await takeOnce();
    expect(count('inject_paste')).toBe(0);
    expect(count('inject_enter')).toBe(0);
    expect(clipboard).toBe('OLD');
  });

  it('#24 a paste reported cancelled is rolled back at once (Ctrl+V never went out)', async () => {
    await configure({ autoPaste: true, autoEnter: true });
    wireClipboard();
    const release = await pendingPaste();
    release('cancelled');
    await sleep(100);
    expect(clipboard).toBe('OLD');
    expect(count('inject_enter')).toBe(0);
  });

  it('#21/#22 Escape then "done": the dictation stays through the hold, then the prior clipboard returns', async () => {
    await import('../../src/widget/widget.js');
    await sleep(50);
    await configure({ autoPaste: true, autoEnter: true });
    wireClipboard();
    const release = await pendingPaste();
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    release('done');
    await sleep(CLIPBOARD_RESTORE_DELAY_MS - 150);
    expect(clipboard).toBe('hello world');
    expect(writes).toEqual(['hello world']);
    expect(count('inject_enter')).toBe(0);
    await sleep(300);
    expect(clipboard).toBe('OLD');
    expect(count('inject_enter')).toBe(0);
  });

  it('#23 Escape then "done" and the user copies during the hold: the copy is left alone', async () => {
    await import('../../src/widget/widget.js');
    await sleep(50);
    await configure({ autoPaste: true, autoEnter: true });
    wireClipboard();
    const release = await pendingPaste();
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    release('done');
    await sleep(100);
    clipboard = 'USER COPY';
    await sleep(CLIPBOARD_RESTORE_DELAY_MS + 250);
    expect(clipboard).toBe('USER COPY');
    expect(writes).toEqual(['hello world']);
  });

  it('#25 a cancel before inject_paste was invoked restores at once', async () => {
    await configure({ autoPaste: true, autoEnter: true });
    wireClipboard();
    handlers.write_clipboard = async (args) => {
      writes.push(args.text);
      clipboard = args.text;
      snapshots.recordWrite(args);
      if (writes.length === 1) await voice.cancelTake();
      return null;
    };
    await voice.startRecording();
    voice.stopRecording();
    await sleep(250);
    expect(clipboard).toBe('OLD');
    expect(count('inject_paste')).toBe(0);
  });

  it('#26 Escape, then a new take starts, then the old paste resolves: the old take does nothing more', async () => {
    await import('../../src/widget/widget.js');
    await sleep(50);
    await configure({ autoPaste: true, autoEnter: true });
    wireClipboard();
    const release = await pendingPaste();
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    await voice.startRecording(); // the new take: left recording, it delivers nothing
    release('done');
    await sleep(CLIPBOARD_RESTORE_DELAY_MS + 250);
    expect(count('inject_enter')).toBe(0);
    expect(logs()).not.toContain('deliver=paste ok');
    expect(voice.isTakeInProgress()).toBe(true);
  });

  it('#27 paste error, typed fallback cancelled: the dictation comes off the clipboard after the hold', async () => {
    await configure({ autoPaste: true, autoEnter: true });
    wireClipboard();
    handlers.inject_paste = () => {
      throw new Error('Paste injection failed');
    };
    handlers.inject_text = () => 'cancelled';
    await voice.startRecording();
    voice.stopRecording();
    await waitFor(() => count('inject_text') > 0);
    await sleep(150);
    expect(clipboard).toBe('hello world');
    await sleep(CLIPBOARD_RESTORE_DELAY_MS + 100);
    expect(clipboard).toBe('OLD');
    expect(count('inject_enter')).toBe(0);
  });

  it('#27b typed fallback cancelled while the user copies meanwhile: the copy is left alone', async () => {
    await configure({ autoPaste: true, autoEnter: true });
    wireClipboard();
    handlers.inject_paste = () => {
      throw new Error('Paste injection failed');
    };
    handlers.inject_text = () => 'cancelled';
    await voice.startRecording();
    voice.stopRecording();
    await waitFor(() => count('inject_text') > 0);
    clipboard = 'USER COPY';
    await sleep(CLIPBOARD_RESTORE_DELAY_MS + 250);
    expect(clipboard).toBe('USER COPY');
  });

  it('#28 typed fallback done: Enter follows, then the prior clipboard comes back (H-09)', async () => {
    await configure({ autoPaste: true, autoEnter: true });
    wireClipboard();
    handlers.inject_paste = () => {
      throw new Error('Paste injection failed');
    };
    handlers.inject_text = () => 'done';
    await takeOnce();
    expect(count('inject_enter')).toBe(1);
    await waitFor(() => clipboard === 'OLD');
    expect(clipboard).toBe('OLD');
  });

  it('a cancel during the hold window restores the prior clipboard', async () => {
    await configure({ autoPaste: true, autoEnter: false });
    wireClipboard();
    handlers.inject_paste = () => 'done';
    await voice.startRecording();
    voice.stopRecording();
    await waitFor(() => count('inject_paste') > 0);
    await sleep(CLIPBOARD_RESTORE_DELAY_MS / 4);
    expect(clipboard).toBe('hello world');
    await voice.cancelTake();
    await sleep(CLIPBOARD_RESTORE_DELAY_MS + 250);
    expect(clipboard).toBe('OLD');
  });

  it('a cancel during the end-of-hold restore does not clobber a copy made meanwhile', async () => {
    await configure({ autoPaste: true, autoEnter: false });
    wireClipboard();
    let restores = 0;
    let releaseRead;
    const readGate = new Promise((r) => {
      releaseRead = r;
    });
    // The end-of-hold restore is slow; Rust checks the sequence number only
    // when it runs, after the user's copy.
    handlers.clipboard_restore = (args) => {
      restores += 1;
      return readGate.then(() => snapshots.run('clipboard_restore', args));
    };
    handlers.inject_paste = () => 'done';
    await voice.startRecording();
    voice.stopRecording();
    await waitFor(() => restores >= 1);
    await voice.cancelTake();
    clipboard = 'USER COPY';
    releaseRead();
    await sleep(300);
    expect(clipboard).toBe('USER COPY');
    expect(writes).toEqual(['hello world']);
  });

  it('no prior snapshot: a cancel during the hold window raises no clipboard notice', async () => {
    await configure({ autoPaste: true, autoEnter: false });
    wireClipboard(() => {
      throw new Error('clipboard unreadable');
    });
    handlers.inject_paste = () => 'done';
    await voice.startRecording();
    voice.stopRecording();
    await waitFor(() => count('inject_paste') > 0);
    await sleep(CLIPBOARD_RESTORE_DELAY_MS / 4);
    await voice.cancelTake();
    await sleep(CLIPBOARD_RESTORE_DELAY_MS + 250);
    expect(notices).toEqual([]);
  });

  it('no prior snapshot and no cancel: the user gets one clipboard notice', async () => {
    await configure({ autoPaste: true, autoEnter: false });
    wireClipboard(() => {
      throw new Error('clipboard unreadable');
    });
    handlers.inject_paste = () => 'done';
    await takeOnce();
    expect(notices.length).toBe(1);
  });

  it('with auto-copy on and no cancel the pasted text is not rolled back', async () => {
    const store = await import('../../src/core/store.js');
    store.setState({ config: { general: { autoPaste: true, autoEnter: false }, voice: { autoCopy: true } } });
    wireClipboard();
    handlers.paste_text_for_target = () => 'FLAT';
    handlers.inject_paste = () => 'done';
    await takeOnce();
    expect(clipboard).toBe('FLAT');
  });

  it('an older config without a voice section still rolls a cancelled paste back', async () => {
    const store = await import('../../src/core/store.js');
    store.setState({ config: { general: { autoPaste: true, autoEnter: true } } });
    wireClipboard();
    handlers.inject_paste = () => 'cancelled';
    await takeOnce();
    expect(clipboard).toBe('OLD');
  });

  it('an older config without a voice section still restores after a normal paste', async () => {
    const store = await import('../../src/core/store.js');
    store.setState({ config: { general: { autoPaste: true, autoEnter: false } } });
    wireClipboard();
    handlers.inject_paste = () => 'done';
    await takeOnce();
    expect(clipboard).toBe('OLD');
  });

  it('a normal paste takes one snapshot and asks for one restore', async () => {
    await configure({ autoPaste: true, autoEnter: false });
    wireClipboard();
    handlers.inject_paste = () => 'done';
    await takeOnce();
    expect(count('clipboard_snapshot')).toBe(1);
    expect(count('clipboard_restore')).toBe(1);
    expect(count('read_clipboard')).toBe(0);
    expect(clipboard).toBe('OLD');
  });

  it('before any config is loaded a cancelled paste is still rolled back', async () => {
    const store = await import('../../src/core/store.js');
    store.setState({ config: undefined });
    wireClipboard();
    handlers.inject_paste = () => 'cancelled';
    await takeOnce();
    expect(clipboard).toBe('OLD');
  });

  it('before any config is loaded a normal paste still restores the clipboard', async () => {
    const store = await import('../../src/core/store.js');
    store.setState({ config: undefined });
    wireClipboard();
    handlers.inject_paste = () => 'done';
    await takeOnce();
    expect(clipboard).toBe('OLD');
  });

  it('with auto-copy on a cancelled paste leaves the pasted text, not the older clipboard', async () => {
    const store = await import('../../src/core/store.js');
    store.setState({ config: { general: { autoPaste: true, autoEnter: true }, voice: { autoCopy: true } } });
    wireClipboard();
    handlers.paste_text_for_target = () => 'FLAT';
    handlers.inject_paste = () => 'cancelled';
    await takeOnce();
    expect(clipboard).toBe('FLAT');
  });

  it('with auto-copy on the dictation stays on the clipboard after a cancel', async () => {
    const store = await import('../../src/core/store.js');
    store.setState({ config: { general: { autoPaste: true, autoEnter: true }, voice: { autoCopy: true } } });
    wireClipboard();
    handlers.inject_paste = () => 'cancelled';
    await takeOnce();

    expect(clipboard).toBe('hello world');
    expect(count('inject_enter')).toBe(0);
  });
});
