// H-02 (hostile audit 2026-10-15): a short tap while an earlier take is still
// being transcribed used to cancel EVERY take -- the earlier take's text was
// dropped, the backend was told not to save it to Recents, and nothing told
// the user. The tap now cancels only the take it started.
// H-11: a new take that starts while the earlier take's paste is still being
// prepared no longer drops that text; it is carried like an M8 text.
import { describe, it, expect, beforeEach, vi } from 'vitest';

let voice;
let invoked;
let finishResults;
let resolvers;
let clipboardReadGate;
let foreground;

class FakeMediaRecorder {
  constructor() {
    this.mimeType = 'audio/webm';
    this.state = 'inactive';
  }

  start() { this.state = 'recording'; }

  stop() {
    this.state = 'inactive';
    this.ondataavailable?.({ data: new Blob(['audio-data'], { type: 'audio/webm' }) });
    this.onstop?.();
  }
}

const tick = (ms = 0) => new Promise((r) => setTimeout(r, ms));
const pasted = () => invoked
  .filter((c) => c.cmd === 'paste_text_for_target')
  .map((c) => c.args?.text)
  .filter((text) => typeof text === 'string');

beforeEach(async () => {
  vi.resetModules();
  invoked = [];
  resolvers = [];
  finishResults = [];
  clipboardReadGate = null;
  foreground = 0x10;
  document.body.innerHTML = '<button id="widget-circle-btn"></button><div id="toast-stack" hidden></div>';

  globalThis.window = globalThis.window || {};
  let startCount = 0;
  let finishCount = 0;
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        invoked.push({ cmd, args });
        if (cmd === 'voice_status') {
          return { ready: true, reason: '', sttKeySet: true, textKeySet: true, onboarded: true, sttStreaming: true };
        }
        if (cmd === 'get_config') return {};
        if (cmd === 'capture_take_target') return { hwnd: foreground };
        if (cmd === 'stt_stream_start') { startCount += 1; return startCount; }
        // 2.4: a delivery's first clipboard step is the Rust snapshot.
        if (cmd === 'clipboard_snapshot') {
          if (clipboardReadGate) await clipboardReadGate;
          return { id: 1, complete: true };
        }
        if (cmd === 'paste_text_for_target') return args?.text;
        if (cmd === 'inject_paste') return 'done';
        if (cmd === 'stt_stream_finish') {
          const plan = finishResults[finishCount];
          const index = finishCount;
          finishCount += 1;
          if (plan?.hold) {
            return new Promise((res) => { resolvers[index] = () => res(plan.result); });
          }
          return plan?.result ?? { transcript: '', processed: '' };
        }
        return null;
      },
    },
    event: { listen: async () => () => {}, emit: async () => {}, emitTo: async () => {} },
  };

  globalThis.MediaRecorder = FakeMediaRecorder;
  navigator.mediaDevices = {
    getUserMedia: async () => ({ getTracks: () => [{ readyState: 'live', stop: () => {} }] }),
  };

  const store = await import('../../src/core/store.js');
  store.setState({
    config: {
      ai: { sttProvider: 'soniox' },
      general: { autoPaste: true, autoEnter: false },
      voice: { sttStreaming: true, defaultMode: 'raw', defaultLang: 'en', autoCopy: false },
    },
  });

  voice = await import('../../src/voice/voice.js');
  await voice.refreshVoiceStatus();
});

describe('a tap while an earlier take is transcribing (H-02)', () => {
  it('cancels only the tapped take; the earlier text is still pasted', async () => {
    finishResults = [{ hold: true, result: { transcript: 'first sentence', processed: '' } }];
    const errors = [];
    voice.initVoice({ onError: (e) => errors.push(e), onTranscribed: () => {} });

    expect(await voice.startRecording()).toBe('started');
    await tick();
    voice.stopRecording(); // take 1 is now "Transcribing"
    await tick();

    const beforeTap = voice.currentTakeId();
    expect(await voice.startRecording()).toBe('started'); // the tap's down
    await tick();
    expect(await voice.cancelTapTake(beforeTap)).toBe('cancelled'); // the tap's up

    resolvers[0]();
    await tick(700);

    expect(pasted()).toContain('first sentence');
    expect(invoked.some((c) => c.cmd === 'cancel_transcription')).toBe(false);
    expect(errors).toHaveLength(0);
  });

  it('does nothing when the press did not start a take of its own', async () => {
    voice.initVoice({ onError: () => {}, onTranscribed: () => {} });
    expect(await voice.startRecording()).toBe('started');
    await tick();
    const beforeTap = voice.currentTakeId();
    // The re-press inside the release tail is refused 'busy': no new take.
    expect(await voice.startRecording()).toBe('busy');
    expect(await voice.cancelTapTake(beforeTap)).toBe('none');
    expect(voice.isTakeInProgress()).toBe(true);
  });
});

describe('a new take while the earlier paste is being prepared (H-11)', () => {
  it('carries the earlier text instead of dropping it', async () => {
    finishResults = [
      { result: { transcript: 'first sentence', processed: '' } },
      { result: { transcript: 'second sentence', processed: '' } },
    ];
    voice.initVoice({ onError: () => {}, onTranscribed: () => {} });

    let release;
    clipboardReadGate = new Promise((r) => { release = r; });
    expect(await voice.startRecording()).toBe('started');
    await tick();
    voice.stopRecording();
    await tick(100); // take 1's paste now waits on the clipboard read

    expect(await voice.startRecording()).toBe('started'); // take 2 starts
    release();
    clipboardReadGate = null;
    await tick(20);
    voice.stopRecording();
    await tick(800);

    expect(pasted()).toContain('first sentence second sentence');
  });
});

describe('auto-Enter follows the window of the delivered take (review R-03)', () => {
  const enterTargets = () => invoked.filter((c) => c.cmd === 'inject_enter').map((c) => c.args?.target);

  it('a tap in another window does not move the earlier take\'s Enter there', async () => {
    const store = await import('../../src/core/store.js');
    store.setState({ config: { ...store.getState().config, general: { autoPaste: true, autoEnter: true } } });
    finishResults = [{ hold: true, result: { transcript: 'first sentence', processed: '' } }];
    voice.initVoice({ onError: () => {}, onTranscribed: () => {} });

    foreground = 0x10; // window A
    expect(await voice.startRecording()).toBe('started');
    await tick();
    voice.stopRecording();
    await tick();

    foreground = 0x20; // the user moved to window B and taps
    const beforeTap = voice.currentTakeId();
    expect(await voice.startRecording()).toBe('started');
    await tick();
    expect(await voice.cancelTapTake(beforeTap)).toBe('cancelled');

    resolvers[0]();
    await tick(700);

    expect(pasted()).toContain('first sentence');
    expect(enterTargets()).toEqual([0x10]);
  });

  it('a press refused as busy does not capture a window', async () => {
    voice.initVoice({ onError: () => {}, onTranscribed: () => {} });
    expect(await voice.startRecording()).toBe('started');
    const captures = () => invoked.filter((c) => c.cmd === 'capture_take_target').length;
    expect(captures()).toBe(1);
    expect(await voice.startRecording()).toBe('busy');
    expect(captures()).toBe(1);
  });
});

describe('carried text when the newer take never starts (review R-02)', () => {
  it('is pasted on its own once the cancelled start stands down', async () => {
    finishResults = [{ hold: true, result: { transcript: 'first sentence', processed: '' } }];
    const track = { readyState: 'live', stop: () => {} };
    let releaseMic = null;
    navigator.mediaDevices = {
      getUserMedia: async () => {
        if (releaseMic === null) return { getTracks: () => [track] };
        await new Promise((r) => { releaseMic = r; });
        return { getTracks: () => [{ readyState: 'live', stop: () => {} }] };
      },
    };
    voice.initVoice({ onError: () => {}, onTranscribed: () => {} });

    expect(await voice.startRecording()).toBe('started');
    await tick();
    voice.stopRecording(); // take 1 is transcribing
    await tick();

    track.readyState = 'ended'; // the next take has to open the mic again
    releaseMic = () => {};
    const beforeTap = voice.currentTakeId();
    const tapStart = voice.startRecording(); // waits on getUserMedia
    await tick();
    resolvers[0](); // take 1's text arrives while take 2 is starting: carried
    await tick(50);
    expect(await voice.cancelTapTake(beforeTap)).toBe('cancelled');
    releaseMic();
    expect(await tapStart).toBe('aborted');
    await tick(700);

    expect(pasted()).toContain('first sentence');
  });
});

describe('an earlier take that fails after a newer one started (review R-06)', () => {
  it('is reported instead of dropped silently', async () => {
    finishResults = [{ hold: true, result: Promise.reject(new Error('provider timed out')) }];
    finishResults[0].result.catch(() => {});
    const failures = [];
    const errors = [];
    voice.initVoice({
      onError: (e) => errors.push(e),
      onTranscribed: () => {},
      onDeliveryFailed: (msg) => failures.push(msg),
    });

    expect(await voice.startRecording()).toBe('started');
    await tick();
    voice.stopRecording(); // take 1 is transcribing
    await tick();
    const beforeTap = voice.currentTakeId();
    expect(await voice.startRecording()).toBe('started');
    await tick();
    expect(await voice.cancelTapTake(beforeTap)).toBe('cancelled');

    resolvers[0](); // take 1's finish rejects
    await tick(50);

    expect(errors).toHaveLength(0);
    expect(failures).toHaveLength(1);
    expect(failures[0]).toContain('provider timed out');
  });
});

describe('joined text handed over again keeps all its windows (review N-01)', () => {
  it('text from windows A and B gets no Enter, even when a take in B delivers it', async () => {
    const store = await import('../../src/core/store.js');
    store.setState({ config: { ...store.getState().config, general: { autoPaste: true, autoEnter: true } } });
    finishResults = [
      { hold: true, result: { transcript: 'one', processed: '' } },
      { result: { transcript: 'two', processed: '' } },
      { result: { transcript: 'three', processed: '' } },
    ];
    voice.initVoice({ onError: () => {}, onTranscribed: () => {} });

    foreground = 0x10; // take 1 in A
    expect(await voice.startRecording()).toBe('started');
    await tick();
    voice.stopRecording();
    await tick();

    foreground = 0x20; // take 2 in B
    expect(await voice.startRecording()).toBe('started');
    await tick();
    resolvers[0](); // take 1's text is carried for take 2
    await tick(20);
    let release;
    clipboardReadGate = new Promise((r) => { release = r; });
    voice.stopRecording(); // "one two" waits on the clipboard read
    await tick(100);

    expect(await voice.startRecording()).toBe('started'); // take 3, also in B
    release();
    clipboardReadGate = null;
    await tick(20);
    voice.stopRecording();
    await tick(900);

    expect(pasted()).toContain('one two three');
    const enters = invoked.filter((c) => c.cmd === 'inject_enter').map((c) => c.args?.target);
    expect(enters).toEqual([0]);
  });
});
