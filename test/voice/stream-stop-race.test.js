import { describe, it, expect, beforeEach, vi } from 'vitest';

// Hostile seed 2: a stop that lands while the stream handshake is pending
// awaits it inside onRecordingStopped AFTER the entry guards were released
// (recorder nulled, startingCount back to 0). A rapid re-press starts a new
// take whose armed gate and session id are then stomped/read by the OLD
// resumption: streamActive = false kills the new take's audio, and the
// finish goes out addressed to the NEW take's session. The contract pinned
// here: a superseded take's stop must never finish a session it does not
// own, and must not disarm a newer armed take.

const PANEL = `
  <button id="widget-circle-btn"></button>
  <div id="toast-stack" hidden></div>
`;

let voice;
let invoked;
let voiceStatus;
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
    this.ondataavailable?.({ data: new Blob(['audio-data'], { type: 'audio/webm' }) });
    this.onstop?.();
  }
}

class FakeAudioContext {
  async decodeAudioData() {
    const sampleRate = 16000;
    const length = 16000 * 0.5;
    const channelData = new Float32Array(length).fill(0.2);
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
  invoked = [];
  recorders = [];
  voiceStatus = { ready: true, reason: '', sttKeySet: true, textKeySet: true };
  document.body.innerHTML = PANEL;

  globalThis.window = globalThis.window || {};
  const FakeCtx = FakeAudioContext;
  globalThis.AudioContext = FakeCtx;
  window.AudioContext = FakeCtx;

  let releaseStart1;
  let startCalls = 0;
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        invoked.push({ cmd, args });
        if (cmd === 'voice_status') return voiceStatus;
        if (cmd === 'get_config') return {};
        if (cmd === 'stt_stream_start') {
          startCalls += 1;
          if (startCalls === 1) {
            return new Promise((resolve) => { releaseStart1 = resolve; });
          }
          return `S-${startCalls}`;
        }
        if (cmd === 'stt_stream_chunk') return null;
        if (cmd === 'stt_stream_finish') return { transcript: 'finished', processed: '' };
        if (cmd === 'stt_stream_cancel') return null;
        if (cmd === 'transcribe') return { transcript: 'sync transcript', processed: '' };
        return null;
      },
    },
    event: {
      listen: async () => () => {},
      emit: async () => {},
    },
  };

  globalThis.releaseTakeOneHandshake = () => releaseStart1?.('S-1');

  globalThis.MediaRecorder = FakeMediaRecorder;
  navigator.mediaDevices = {
    getUserMedia: async () => ({
      getTracks: () => [{ readyState: 'live', stop: () => {} }],
    }),
  };

  const store = await import('../../src/core/store.js');
  store.setState({
    config: {
      ai: { sttProvider: 'soniox' },
      voice: { sttStreaming: true, defaultMode: 'raw', defaultLang: 'en' },
    },
  });

  voice = await import('../../src/voice/voice.js');
  await voice.refreshVoiceStatus();
});

describe('stop during a pending stream handshake, then a rapid re-press', () => {
  it('never finishes the newer take\'s session from the superseded stop', async () => {
    voice.initVoice({
      onTranscribed: vi.fn(),
      onError: vi.fn(),
    });

    const first = await voice.startRecording();
    expect(first).toBe('started');

    // A real hold: past TAP_MS so the stop takes the normal path whose
    // onRecordingStopped awaits the still-pending handshake.
    await new Promise((r) => setTimeout(r, 320));
    const stopped = voice.stopRecording();
    expect(stopped).toBe('stopped');

    // The rapid re-press: the entry guards are open (recorder nulled before
    // the await), so take 2 arms and its handshake claims its own session.
    const second = await voice.startRecording();
    expect(second).toBe('started');
    await new Promise((r) => setTimeout(r, 20));

    // Take 1's handshake settles now, resuming the OLD onRecordingStopped.
    globalThis.releaseTakeOneHandshake();
    await new Promise((r) => setTimeout(r, 20));

    // Take 2 is still recording: no finish may have been sent on its behalf.
    const finishes = invoked.filter((c) => c.cmd === 'stt_stream_finish');
    expect(
      finishes,
      'a superseded take\'s stop must not finish any session while the newer take is live',
    ).toEqual([]);

    // Positive control: take 2's own stop still finishes its own session.
    voice.stopRecording();
    await new Promise((r) => setTimeout(r, 20));
    const afterStop = invoked.filter((c) => c.cmd === 'stt_stream_finish');
    expect(afterStop.length).toBe(1);
    expect(afterStop[0].args?.sessionId).toBe('S-2');
  });
});
