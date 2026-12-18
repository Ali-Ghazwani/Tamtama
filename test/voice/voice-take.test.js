import { describe, it, expect, beforeEach, vi, afterEach } from 'vitest';
import { CLIPBOARD_RESTORE_DELAY_MS } from '../../src/voice/voice.js';
import { fakeSnapshots } from './fake-clipboard.js';

const PANEL = `
  <button id="widget-circle-btn"></button>
  <div id="toast-stack" hidden></div>
`;

let voice;
let invoked;
let voiceStatus;
let transcribeImpl;
let listeners;
let recorders;

class FakeMediaRecorder {
  constructor() {
    this.mimeType = 'audio/webm';
    this.state = 'inactive';
    recorders.push(this);
  }

  start() { this.state = 'recording'; }

  stop() {
    this.state = 'inactive';
    this.ondataavailable?.({ data: new Blob(['x'], { type: 'audio/webm' }) });
    this.onstop?.();
  }
}

let fakeAudioAmplitude = 0.4;

class FakeAudioContext {
  async decodeAudioData() {
    const sampleRate = 16000;
    const length = 16000 * 0.5;
    const channelData = new Float32Array(length);
    for (let i = 0; i < length; i++) {
      channelData[i] = Math.sin((2 * Math.PI * 440 * i) / sampleRate) * fakeAudioAmplitude;
    }
    return {
      numberOfChannels: 1,
      sampleRate,
      getChannelData: () => channelData,
    };
  }
  close() {}
}

beforeEach(async () => {
  vi.resetModules();
  fakeAudioAmplitude = 0.4;
  invoked = [];
  recorders = [];
  listeners = {};
  voiceStatus = { ready: true, reason: '', sttKeySet: true, textKeySet: true, onboarded: true };
  transcribeImpl = async () => ({ transcript: 'hello world', processed: '' });
  document.body.innerHTML = PANEL;

  globalThis.window = globalThis.window || {};
  globalThis.AudioContext = FakeAudioContext;
  window.AudioContext = FakeAudioContext;
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        invoked.push({ cmd, args });
        if (cmd === 'voice_status') return voiceStatus;
        if (cmd === 'transcribe') return transcribeImpl(args);
        if (cmd === 'get_config') return {};
        return null;
      },
    },
    event: {
      listen: async (name, fn) => { listeners[name] = fn; return () => {}; },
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

describe('push-to-talk state transitions', () => {
  it('distinguishes a tap from a hold', () => {
    expect(voice.isTap(100, 250)).toBe(true);
    expect(voice.isTap(100, 500)).toBe(false);
    expect(voice.isTap(100, 400, 300)).toBe(false);
  });

  it('starts and stops recording correctly', async () => {
    voice.initVoice();
    await voice.startRecording();
    expect(recorders.length).toBe(1);
    expect(recorders[0].state).toBe('recording');
    expect(document.getElementById('widget-circle-btn').classList.contains('rec')).toBe(true);

    voice.stopRecording();
    expect(recorders[0].state).toBe('inactive');
    expect(document.getElementById('widget-circle-btn').classList.contains('rec')).toBe(false);
  });

  it('cancels take on cancelTake()', async () => {
    voice.initVoice();
    await voice.startRecording();
    await voice.cancelTake();
    expect(document.getElementById('widget-circle-btn').classList.contains('rec')).toBe(false);
  });

  it('triggers inject_paste IPC when general.autoPaste is enabled', async () => {
    const store = await import('../../src/core/store.js');
    store.setState({ config: { general: { autoPaste: true }, voice: { autoCopy: true } } });

    voice.initVoice({});
    await voice.startRecording();
    voice.stopRecording();

    // Allow async tasks for transcribe and setTranscript to resolve
    await new Promise((r) => setTimeout(r, CLIPBOARD_RESTORE_DELAY_MS + 200));

    expect(invoked.some((i) => i.cmd === 'inject_paste')).toBe(true);
  });

  it('attempts paste before injectText on autoPaste', async () => {
    const store = await import('../../src/core/store.js');
    store.setState({ config: { general: { autoPaste: true }, voice: { autoCopy: false } } });

    window.__TAURI__.core.invoke = async (cmd, args) => {
      invoked.push({ cmd, args });
      if (cmd === 'voice_status') return voiceStatus;
      if (cmd === 'transcribe') return transcribeImpl(args);
      if (cmd === 'get_config') return {};
      if (cmd === 'read_clipboard') return 'prior_marker';
      return null;
    };

    voice.initVoice({});
    await voice.startRecording();
    voice.stopRecording();

    await new Promise((r) => setTimeout(r, CLIPBOARD_RESTORE_DELAY_MS + 200));

    // Must attempt paste (write_clipboard then inject_paste) without calling inject_text
    const writeIdx = invoked.findIndex((i) => i.cmd === 'write_clipboard' && i.args?.text === 'hello world');
    const pasteIdx = invoked.findIndex((i) => i.cmd === 'inject_paste');
    expect(writeIdx).toBeGreaterThan(-1);
    expect(pasteIdx).toBeGreaterThan(writeIdx);
    expect(invoked.some((i) => i.cmd === 'inject_text')).toBe(false);
  });

  it('restores clipboard when autoCopy is false and retains text when true', async () => {
    const store = await import('../../src/core/store.js');

    // Case 1: autoCopy is false -> snapshot restored after delay. The mock
    // clipboard is stateful because the restore (Rust, modelled here) puts
    // the snapshot back only when the clipboard still holds the transcript
    // it wrote.
    invoked.length = 0;
    store.setState({ config: { general: { autoPaste: true }, voice: { autoCopy: false } } });
    let clipboardText = 'prior_content';
    // 2.4: Rust's snapshot and sequence-checked restore, modelled.
    const snapshots = fakeSnapshots(() => clipboardText, (v) => { clipboardText = v; });
    window.__TAURI__.core.invoke = async (cmd, args) => {
      invoked.push({ cmd, args });
      if (cmd === 'voice_status') return voiceStatus;
      if (cmd === 'transcribe') return transcribeImpl(args);
      if (cmd === 'get_config') return {};
      if (cmd === 'read_clipboard') return clipboardText;
      if (snapshots.handles(cmd)) return snapshots.run(cmd, args);
      if (cmd === 'write_clipboard') {
        clipboardText = args?.text ?? clipboardText;
        snapshots.recordWrite(args);
      }
      return null;
    };

    voice.initVoice({});
    await voice.startRecording();
    voice.stopRecording();

    await new Promise((r) => setTimeout(r, CLIPBOARD_RESTORE_DELAY_MS + 200));
    const postDelayWrites = invoked.filter((i) => i.cmd === 'write_clipboard');
    // 2.4: the restore is Rust's own write, not a second write_clipboard.
    expect(postDelayWrites.length).toBe(1);
    expect(postDelayWrites[0].args?.text).toBe('hello world');
    expect(clipboardText).toBe('prior_content');

    // Case 2: autoCopy is true -> transcript retained, no restore call
    invoked.length = 0;
    store.setState({ config: { general: { autoPaste: true }, voice: { autoCopy: true } } });
    await voice.startRecording();
    voice.stopRecording();
    await new Promise((r) => setTimeout(r, CLIPBOARD_RESTORE_DELAY_MS + 200));

    const writesAutoCopy = invoked.filter((i) => i.cmd === 'write_clipboard');
    expect(writesAutoCopy.every((w) => w.args?.text === 'hello world')).toBe(true);
    expect(writesAutoCopy.some((w) => w.args?.text === 'prior_content')).toBe(false);
  });

  it('safely falls back to injectText when inject_paste fails', async () => {
    const store = await import('../../src/core/store.js');
    store.setState({ config: { general: { autoPaste: true }, voice: { autoCopy: false } } });

    // Mock inject_paste to throw an error
    window.__TAURI__.core.invoke = async (cmd, args) => {
      invoked.push({ cmd, args });
      if (cmd === 'voice_status') return voiceStatus;
      if (cmd === 'transcribe') return transcribeImpl(args);
      if (cmd === 'get_config') return {};
      if (cmd === 'read_clipboard') return null;
      if (cmd === 'inject_paste') throw new Error('Paste injection failed');
      return null;
    };

    voice.initVoice({});
    await voice.startRecording();
    voice.stopRecording();

    await new Promise((r) => setTimeout(r, CLIPBOARD_RESTORE_DELAY_MS + 200));

    // Must have attempted paste first, then fallen back to inject_text
    expect(invoked.some((i) => i.cmd === 'inject_paste')).toBe(true);
    expect(invoked.some((i) => i.cmd === 'inject_text' && i.args?.text === 'hello world')).toBe(true);
  });

  it('does not type-inject when the backend refuses for lack of a paste target', async () => {
    const store = await import('../../src/core/store.js');
    store.setState({ config: { general: { autoPaste: true }, voice: { autoCopy: false } } });

    window.__TAURI__.core.invoke = async (cmd, args) => {
      invoked.push({ cmd, args });
      if (cmd === 'voice_status') return voiceStatus;
      if (cmd === 'transcribe') return transcribeImpl(args);
      if (cmd === 'get_config') return {};
      if (cmd === 'read_clipboard') return null;
      if (cmd === 'inject_paste') {
        throw new Error('No reliable paste target - the text was left on the clipboard.');
      }
      return null;
    };

    voice.initVoice({});
    await voice.startRecording();
    voice.stopRecording();

    await new Promise((r) => setTimeout(r, CLIPBOARD_RESTORE_DELAY_MS + 200));

    expect(invoked.some((i) => i.cmd === 'inject_paste')).toBe(true);
    expect(invoked.some((i) => i.cmd === 'inject_text')).toBe(false);
  });

  it('fires inject_enter once after a successful paste when general.autoEnter is on', async () => {
    const store = await import('../../src/core/store.js');
    store.setState({ config: { general: { autoPaste: true, autoEnter: true }, voice: { autoCopy: true } } });

    voice.initVoice({});
    await voice.startRecording();
    voice.stopRecording();

    await new Promise((r) => setTimeout(r, CLIPBOARD_RESTORE_DELAY_MS + 200));

    const enters = invoked.filter((i) => i.cmd === 'inject_enter');
    expect(enters.length).toBe(1);
    const pasteIdx = invoked.findIndex((i) => i.cmd === 'inject_paste');
    expect(pasteIdx).toBeGreaterThan(-1);
    expect(invoked.findIndex((i) => i.cmd === 'inject_enter')).toBeGreaterThan(pasteIdx);
  });

  it('never injects enter when the option is off or the config predates it', async () => {
    const store = await import('../../src/core/store.js');
    // No autoEnter key at all: an older config must behave exactly like OFF.
    store.setState({ config: { general: { autoPaste: true }, voice: { autoCopy: true } } });

    voice.initVoice({});
    await voice.startRecording();
    voice.stopRecording();

    await new Promise((r) => setTimeout(r, CLIPBOARD_RESTORE_DELAY_MS + 200));

    expect(invoked.some((i) => i.cmd === 'inject_paste')).toBe(true);
    expect(invoked.some((i) => i.cmd === 'inject_enter')).toBe(false);
  });

  it('never injects enter in copy-only mode: nothing was delivered, so nothing may be submitted', async () => {
    const store = await import('../../src/core/store.js');
    store.setState({ config: { general: { autoPaste: false, autoEnter: true }, voice: { autoCopy: true } } });

    voice.initVoice({});
    await voice.startRecording();
    voice.stopRecording();

    await new Promise((r) => setTimeout(r, CLIPBOARD_RESTORE_DELAY_MS + 200));

    expect(invoked.some((i) => i.cmd === 'inject_paste')).toBe(false);
    expect(invoked.some((i) => i.cmd === 'inject_enter')).toBe(false);
  });

  it('fires inject_enter after the typed fallback when the paste route fails', async () => {
    const store = await import('../../src/core/store.js');
    store.setState({ config: { general: { autoPaste: true, autoEnter: true }, voice: { autoCopy: true } } });

    window.__TAURI__.core.invoke = async (cmd, args) => {
      invoked.push({ cmd, args });
      if (cmd === 'voice_status') return voiceStatus;
      if (cmd === 'transcribe') return transcribeImpl(args);
      if (cmd === 'get_config') return {};
      if (cmd === 'read_clipboard') return null;
      if (cmd === 'inject_paste') throw new Error('Paste injection failed');
      return null;
    };

    voice.initVoice({});
    await voice.startRecording();
    voice.stopRecording();

    await new Promise((r) => setTimeout(r, CLIPBOARD_RESTORE_DELAY_MS + 200));

    const textIdx = invoked.findIndex((i) => i.cmd === 'inject_text' && i.args?.text === 'hello world');
    const enterIdx = invoked.findIndex((i) => i.cmd === 'inject_enter');
    expect(textIdx).toBeGreaterThan(-1);
    expect(enterIdx).toBeGreaterThan(textIdx);
  });

  it('skips inject_enter when the backend refuses the paste outright', async () => {
    const store = await import('../../src/core/store.js');
    store.setState({ config: { general: { autoPaste: true, autoEnter: true }, voice: { autoCopy: false } } });

    window.__TAURI__.core.invoke = async (cmd, args) => {
      invoked.push({ cmd, args });
      if (cmd === 'voice_status') return voiceStatus;
      if (cmd === 'transcribe') return transcribeImpl(args);
      if (cmd === 'get_config') return {};
      if (cmd === 'read_clipboard') return null;
      if (cmd === 'inject_paste') {
        throw new Error('No reliable paste target - the text was left on the clipboard.');
      }
      return null;
    };

    voice.initVoice({});
    await voice.startRecording();
    voice.stopRecording();

    await new Promise((r) => setTimeout(r, CLIPBOARD_RESTORE_DELAY_MS + 200));

    expect(invoked.some((i) => i.cmd === 'inject_paste')).toBe(true);
    expect(invoked.some((i) => i.cmd === 'inject_text')).toBe(false);
    expect(invoked.some((i) => i.cmd === 'inject_enter')).toBe(false);
  });

  it('an inject_enter failure never reruns delivery as the typed fallback', async () => {
    const store = await import('../../src/core/store.js');
    store.setState({ config: { general: { autoPaste: true, autoEnter: true }, voice: { autoCopy: false } } });

    let clipboardText = 'prior_content';
    // 2.4: Rust's snapshot and sequence-checked restore, modelled.
    const snapshots = fakeSnapshots(() => clipboardText, (v) => { clipboardText = v; });
    window.__TAURI__.core.invoke = async (cmd, args) => {
      invoked.push({ cmd, args });
      if (cmd === 'voice_status') return voiceStatus;
      if (cmd === 'transcribe') return transcribeImpl(args);
      if (cmd === 'get_config') return {};
      if (cmd === 'read_clipboard') return clipboardText;
      if (snapshots.handles(cmd)) return snapshots.run(cmd, args);
      if (cmd === 'write_clipboard') {
        clipboardText = args?.text ?? clipboardText;
        snapshots.recordWrite(args);
      }
      if (cmd === 'inject_enter') throw new Error('Enter injection failed');
      return null;
    };

    voice.initVoice({});
    await voice.startRecording();
    voice.stopRecording();

    await new Promise((r) => setTimeout(r, CLIPBOARD_RESTORE_DELAY_MS + 200));

    // The text was delivered by the paste; an Enter hiccup must not retype it,
    // and the clipboard restore must still run to completion.
    expect(invoked.some((i) => i.cmd === 'inject_text')).toBe(false);
    expect(invoked.some((i) => i.cmd === 'clipboard_restore')).toBe(true);
    expect(clipboardText).toBe('prior_content');
  });

  it('does not inject enter after a cancelled take', async () => {
    const store = await import('../../src/core/store.js');
    store.setState({ config: { general: { autoPaste: true, autoEnter: true }, voice: { autoCopy: true } } });

    let resolveTranscribe;
    transcribeImpl = () => new Promise((resolve) => { resolveTranscribe = resolve; });

    voice.initVoice({});
    await voice.startRecording();
    voice.stopRecording();

    // Cancel while the transcribe IPC is in flight -- cancelling earlier
    // simply aborts before transcribe, and the interesting guard is the one
    // in setTranscript refusing to deliver a superseded take.
    await vi.waitFor(() => expect(invoked.some((i) => i.cmd === 'transcribe')).toBe(true));
    await voice.cancelTake();
    resolveTranscribe({ transcript: 'hello world', processed: '' });
    await new Promise((r) => setTimeout(r, 150));

    expect(invoked.some((i) => i.cmd === 'inject_paste')).toBe(false);
    expect(invoked.some((i) => i.cmd === 'inject_enter')).toBe(false);
  });

  it('F28 contract: a stop during the streaming handshake aborts silently and the winding-down start cleans up its own recorder', async () => {
    voiceStatus.sttProvider = 'soniox';
    voiceStatus.sttStreaming = true;
    let resolveStart;
    window.__TAURI__.core.invoke = async (cmd, args) => {
      invoked.push({ cmd, args });
      if (cmd === 'voice_status') return voiceStatus;
      if (cmd === 'get_config') return {};
      if (cmd === 'stt_stream_start') {
        return new Promise((res) => { resolveStart = () => res(null); });
      }
      if (cmd === 'stt_stream_cancel') return null;
      return null;
    };
    voice.initVoice({});
    await voice.refreshVoiceStatus();

    const starting = voice.startRecording();
    await new Promise((r) => setTimeout(r, 0)); // recorder up, handshake pending
    expect(voice.stopRecording()).toBe('aborted');
    resolveStart();
    await starting;
    await new Promise((r) => setTimeout(r, 20));

    // The superseded attempt stopped ITS OWN recorder and freed the session —
    // no orphaned take, no sync fallback (already pinned in
    // voice-streaming.test.js; asserted here for the same interleaving).
    expect(recorders[0].state).toBe('inactive');
    expect(invoked.some((c) => c.cmd === 'stt_stream_cancel')).toBe(true);
    expect(invoked.some((c) => c.cmd === 'transcribe')).toBe(false);
  });

  it('a stale clipboard write rolls back only when the clipboard still holds this take', async () => {
    const store = await import('../../src/core/store.js');
    store.setState({ config: { general: { autoPaste: false }, voice: { autoCopy: true } } });
    let clipboardText = 'prior_content';
    let allowRead = false;
    let resolveWrite;
    invoked.length = 0;
    window.__TAURI__.core.invoke = async (cmd, args) => {
      invoked.push({ cmd, args });
      if (cmd === 'voice_status') return voiceStatus;
      if (cmd === 'transcribe') return transcribeImpl(args);
      if (cmd === 'get_config') return {};
      if (cmd === 'read_clipboard') return allowRead ? 'newer_take_value' : clipboardText;
      if (cmd === 'write_clipboard') {
        if (args?.text === 'hello world') {
          await new Promise((r) => { resolveWrite = r; });
        }
        clipboardText = args?.text ?? clipboardText;
        return null;
      }
      return null;
    };

    voice.initVoice({});
    await voice.startRecording();
    voice.stopRecording();

    // Wait until the take's clipboard write is parked inside write_clipboard,
    // then cancel while it is in flight.
    await vi.waitFor(() =>
      expect(invoked.some((i) => i.cmd === 'write_clipboard' && i.args?.text === 'hello world')).toBe(true)
    );

    await voice.cancelTake();
    allowRead = true;
    resolveWrite();
    await new Promise((r) => setTimeout(r, CLIPBOARD_RESTORE_DELAY_MS + 200));

    const writes = invoked.filter((i) => i.cmd === 'write_clipboard');
    expect(writes.some((w) => w.args?.text === 'hello world')).toBe(true);
    expect(
      writes.some((w) => w.args?.text === 'prior_content'),
      'the rollback must not clobber the value a newer take wrote'
    ).toBe(false);
  });

  it('a config without an autoPaste key still auto-pastes (product default on)', async () => {
    const store = await import('../../src/core/store.js');
    store.setState({ config: { general: {}, voice: { autoCopy: false } } });
    invoked.length = 0;

    voice.initVoice({});
    await voice.startRecording();
    voice.stopRecording();
    await new Promise((r) => setTimeout(r, CLIPBOARD_RESTORE_DELAY_MS + 200));

    expect(invoked.some((i) => i.cmd === 'inject_paste')).toBe(true);
  });

  it('a pending mic acquisition that resolves after releaseMicrophone is discarded', async () => {
    let resolveGum;
    navigator.mediaDevices.getUserMedia = () => new Promise((r) => { resolveGum = r; });
    const warming = voice.warmMicrophone();
    voice.releaseMicrophone();
    const stop = vi.fn();
    resolveGum({ getTracks: () => [{ stop }] });
    const warmed = await warming;
    expect(warmed).toBe(null);
    expect(stop).toHaveBeenCalled();
  });

  it('converts large audio buffers to base64 without stack overflow', async () => {
    // 256KB buffer - would crash String.fromCharCode(...bytes) with Maximum call stack size exceeded
    const largeBuffer = new Uint8Array(256 * 1024);
    for (let i = 0; i < largeBuffer.length; i++) {
      largeBuffer[i] = i % 256;
    }
    const { uint8ArrayToBase64 } = await import('../../src/audio/wav.js');
    const b64 = uint8ArrayToBase64(largeBuffer);
    expect(typeof b64).toBe('string');
    expect(b64.length).toBeGreaterThan(0);
    // Verify roundtrip decoding
    const decodedBinary = atob(b64);
    expect(decodedBinary.length).toBe(largeBuffer.length);
    expect(decodedBinary.charCodeAt(0)).toBe(0);
    expect(decodedBinary.charCodeAt(255)).toBe(255);
    expect(decodedBinary.charCodeAt(256)).toBe(0);
  });

  it('invokes native write_clipboard when copying transcription text', async () => {
    await voice.copyTextToClipboard('Hello Native Clipboard');
    expect(invoked.some((i) => i.cmd === 'write_clipboard' && i.args?.text === 'Hello Native Clipboard')).toBe(true);
  });

  it('captures active target window on startRecording', async () => {
    await voice.startRecording();
    expect(invoked.some((i) => i.cmd === 'capture_take_target')).toBe(true);
  });

  it('gates silent audio before sending transcribe IPC and delivers voiced audio', async () => {
    voice.initVoice({});

    // Case 1: Silent take (amplitude 0.001) -> transcribe IPC is never invoked
    fakeAudioAmplitude = 0.001;
    invoked.length = 0;
    await voice.startRecording();
    voice.stopRecording();
    await new Promise((r) => setTimeout(r, CLIPBOARD_RESTORE_DELAY_MS + 200));

    expect(invoked.filter((i) => i.cmd === 'transcribe').length).toBe(0);

    // Case 2: Voiced take (amplitude 0.4) -> transcribe IPC is invoked exactly once
    fakeAudioAmplitude = 0.4;
    invoked.length = 0;
    await voice.startRecording();
    voice.stopRecording();
    await new Promise((r) => setTimeout(r, CLIPBOARD_RESTORE_DELAY_MS + 200));

    expect(invoked.filter((i) => i.cmd === 'transcribe').length).toBe(1);
  });
});

describe('delivery diagnostics (debug_log lines)', () => {
  // The original "Enter never presses" report was only answerable by
  // reading the user's config.json by hand. These content-free flags make the
  // next report answerable from the rolling log itself. Privacy: no line may
  // ever carry transcript text.
  const debugLines = () =>
    invoked.filter((i) => i.cmd === 'debug_log').map((i) => i.args?.line);

  async function takeWith(config, invokeOverrides = {}) {
    const store = await import('../../src/core/store.js');
    store.setState({ config });
    window.__TAURI__.core.invoke = async (cmd, args) => {
      invoked.push({ cmd, args });
      if (cmd === 'voice_status') return voiceStatus;
      if (cmd === 'transcribe') return transcribeImpl(args);
      if (cmd === 'get_config') return {};
      if (cmd === 'read_clipboard') return null;
      if (invokeOverrides[cmd]) return invokeOverrides[cmd](args);
      return null;
    };
    voice.initVoice({});
    await voice.startRecording();
    voice.stopRecording();
    await new Promise((r) => setTimeout(r, CLIPBOARD_RESTORE_DELAY_MS + 200));
  }

  it('logs deliver=paste ok then autoenter=on when the setting is on', async () => {
    await takeWith(
      { general: { autoPaste: true, autoEnter: true }, voice: { autoCopy: true } },
    );
    const lines = debugLines();
    expect(lines).toContain('deliver=paste ok');
    expect(lines).toContain('autoenter=on');
    expect(lines.indexOf('autoenter=on')).toBeGreaterThan(lines.indexOf('deliver=paste ok'));
  });

  it('logs autoenter=off and never fires enter when the setting is off', async () => {
    await takeWith(
      { general: { autoPaste: true }, voice: { autoCopy: true } },
    );
    const lines = debugLines();
    expect(lines).toContain('autoenter=off');
    expect(lines).not.toContain('autoenter=on');
    expect(invoked.some((i) => i.cmd === 'inject_enter')).toBe(false);
  });

  it('logs deliver=skipped:no-target on a refused paste and types nothing', async () => {
    await takeWith(
      { general: { autoPaste: true, autoEnter: true }, voice: { autoCopy: false } },
      { inject_paste: () => { throw new Error('No reliable paste target - the text was left on the clipboard.'); } },
    );
    const lines = debugLines();
    expect(lines).toContain('deliver=skipped:no-target');
    expect(lines).not.toContain('deliver=paste ok');
    expect(invoked.some((i) => i.cmd === 'inject_enter')).toBe(false);
  });

  it('F-05: an elevated target is reported, nothing is typed and no Enter is sent', async () => {
    await takeWith(
      { general: { autoPaste: true, autoEnter: true }, voice: { autoCopy: false } },
      {
        inject_paste: () => {
          throw new Error(
            'The target app runs as administrator, so Windows blocks keystrokes from Tamtama - the text was left on the clipboard.',
          );
        },
      },
    );
    const lines = debugLines();
    expect(lines).toContain('deliver=skipped:elevated');
    expect(lines).not.toContain('deliver=paste ok');
    expect(invoked.some((i) => i.cmd === 'inject_text')).toBe(false);
    expect(invoked.some((i) => i.cmd === 'inject_enter')).toBe(false);
  });

  it('logs autoenter=failed without rerunning delivery when enter rejects', async () => {
    await takeWith(
      { general: { autoPaste: true, autoEnter: true }, voice: { autoCopy: false } },
      { inject_enter: () => { throw new Error('Enter injection failed'); } },
    );
    const lines = debugLines();
    expect(lines).toContain('deliver=paste ok');
    expect(lines).toContain('autoenter=failed');
    expect(lines).not.toContain('deliver=typed ok');
    expect(invoked.some((i) => i.cmd === 'inject_text')).toBe(false);
  });

  it('debug lines are content-free: no dictated text ever reaches the log', async () => {
    await takeWith(
      { general: { autoPaste: true, autoEnter: true }, voice: { autoCopy: true } },
    );
    for (const line of debugLines()) {
      expect(line).not.toContain('hello world');
      expect(line.length).toBeLessThanOrEqual(64);
    }
  });
});
