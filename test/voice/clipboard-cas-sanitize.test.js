import { describe, it, expect, beforeEach, vi } from 'vitest';
import { fakeSnapshots } from './fake-clipboard.js';

// Hostile C4: the Rust write path sanitizes clipboard text (CRLF/CR -> LF,
// control bytes dropped) but the JS compare-and-swap restores compared the
// read-back against the RAW text — any transcript whose sanitization is not
// an identity made the restore conclude the user had copied something else,
// so the pre-take clipboard was silently eaten. The contract: the restore
// compares against the sanitized form the backend actually stores.

const PANEL = `
  <button id="widget-circle-btn"></button>
  <div id="toast-stack" hidden></div>
`;

let voice;
let invoked;
let voiceStatus;
let clipboardStore;
let clipboardWrites;
let transcriptResult;
let snapshots;

class FakeMediaRecorder {
  constructor() { this.mimeType = 'audio/webm'; this.state = 'inactive'; }
  start() { this.state = 'recording'; }
  stop() {
    this.state = 'inactive';
    this.ondataavailable?.({ data: new Blob(['audio-data'], { type: 'audio/webm' }) });
    this.onstop?.();
  }
}

class FakeAudioContext {
  async decodeAudioData() {
    const channelData = new Float32Array(16000 * 0.5).fill(0.2);
    return { numberOfChannels: 1, sampleRate: 16000, getChannelData: () => channelData };
  }
  close() {}
}

// Models the Rust write_clipboard command's stored form. The Rust side KEEPS
// tab (pinned by the inject.rs sanitize parity tests); this mirror must stay
// aligned with that contract, NOT with the JS sanitizer under test -- a
// mirror that copied the JS bug would mask exactly the divergence the
// compare-and-swap exists to catch.
function sanitizeLikeRust(text) {
  return String(text)
    .replace(/\r\n/g, '\n')
    .replace(/\r/g, '\n')
    // eslint-disable-next-line no-control-regex
    .replace(/[\u0000-\u0008\u000B-\u001F\u007F-\u009F]/g, '')
    .replace(/[\u2028\u2029\u202A-\u202E\u2066-\u2069\u{E0000}-\u{E007F}]/gu, '');
}

beforeEach(async () => {
  vi.resetModules();
  invoked = [];
  clipboardStore = 'prior';
  clipboardWrites = [];
  // 2.4: the restore is Rust's (snapshot + sequence number), modelled here.
  snapshots = fakeSnapshots(() => clipboardStore, (v) => { clipboardStore = v; });
  transcriptResult = { transcript: 'line one\r\nline two', processed: '' };
  voiceStatus = { ready: true, reason: '', sttKeySet: true, textKeySet: true };
  document.body.innerHTML = PANEL;

  globalThis.window = globalThis.window || {};
  const FakeCtx = FakeAudioContext;
  globalThis.AudioContext = FakeCtx;
  window.AudioContext = FakeCtx;
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        invoked.push({ cmd, args });
        if (cmd === 'voice_status') return voiceStatus;
        if (cmd === 'get_config') return {};
        if (cmd === 'write_clipboard') {
          const stored = sanitizeLikeRust(args?.text ?? '');
          clipboardWrites.push(stored);
          clipboardStore = stored;
          snapshots.recordWrite(args);
          return null;
        }
        if (snapshots.handles(cmd)) return snapshots.run(cmd, args);
        if (cmd === 'read_clipboard') return clipboardStore;
        if (cmd === 'inject_paste') return null;
        // DSS-06: a non-console target gets the text back unchanged.
        if (cmd === 'paste_text_for_target') return args?.text;
        if (cmd === 'transcribe') {
          return transcriptResult;
        }
        return null;
      },
    },
    event: { listen: async () => () => {}, emit: async () => {} },
  };

  globalThis.MediaRecorder = FakeMediaRecorder;
  navigator.mediaDevices = {
    getUserMedia: async () => ({
      getTracks: () => [{ readyState: 'live', stop: () => {} }],
    }),
  };

  const store = await import('../../src/core/store.js');
  store.setState({
    config: {
      ai: { sttProvider: 'groq', sttModel: 'whisper-large-v3-turbo' },
      general: { autoPaste: true, autoCopy: false, autoEnter: false },
      voice: { sttStreaming: true, defaultMode: 'raw', defaultLang: 'en' },
    },
  });

  voice = await import('../../src/voice/voice.js');
  await voice.refreshVoiceStatus();
});

const restoreRan = () =>
  vi.waitFor(() => expect(invoked.some((c) => c.cmd === 'clipboard_restore')).toBe(true), { timeout: 5000 });

describe('clipboard restore compare-and-swap vs the sanitized write', () => {
  it('restores the pre-take clipboard for a transcript containing CRLF', async () => {
    voice.initVoice({ onTranscribed: vi.fn(), onError: vi.fn() });
    await voice.startRecording();
    await new Promise((r) => setTimeout(r, 20));
    voice.stopRecording();
    // L28: wait for the restore call itself, not a fixed 700 ms.
    await restoreRan();

    const wrote = clipboardWrites;
    expect(wrote.length).toBeGreaterThanOrEqual(1);
    expect(wrote[0]).toBe('line one\nline two');
    expect(
      clipboardStore,
      'the restore must land: the read-back equals the SANITIZED transcript, so the pre-take clipboard is not eaten',
    ).toBe('prior');
  });

  it('restores the pre-take clipboard for a tab-bearing transcript', async () => {
    // The Rust write path stores the tab (inject.rs pins it); the JS
    // compare-and-swap used a class that stripped it, so every tab-bearing
    // transcript looked like "the user copied something else" and the
    // pre-take clipboard was eaten.
    transcriptResult = { transcript: 'line one\tline two', processed: '' };
    voice.initVoice({ onTranscribed: vi.fn(), onError: vi.fn() });
    await voice.startRecording();
    await new Promise((r) => setTimeout(r, 20));
    voice.stopRecording();
    await restoreRan();

    expect(clipboardStore, 'the tab must not make the restore bail').toBe('prior');
  });
});
