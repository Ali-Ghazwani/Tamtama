// Feature C: a take started by the command shortcut is an instruction. Its
// text goes to `command_apply`, never into the target as dictation.
import { describe, it, expect, vi } from 'vitest';

let voice;
let invoked;
let errors;
let transcribed;
let begin;
let apply;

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
const calls = (cmd) => invoked.filter((c) => c.cmd === cmd);

async function setup() {
  vi.resetModules();
  invoked = [];
  errors = [];
  transcribed = [];
  document.body.innerHTML = '<button id="widget-circle-btn"></button><div id="toast-stack" hidden></div>';
  globalThis.window = globalThis.window || {};
  let session = 0;
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        invoked.push({ cmd, args });
        if (cmd === 'voice_status') {
          return { ready: true, reason: '', sttKeySet: true, textKeySet: true, onboarded: true, sttStreaming: true };
        }
        if (cmd === 'get_config') return {};
        if (cmd === 'capture_take_target') return { hwnd: 7, style: 'email', mode: 'rewrite', autoEnter: true };
        if (cmd === 'stt_stream_start') { session += 1; return session; }
        if (cmd === 'stt_stream_finish') return { transcript: 'make it shorter', processed: '' };
        if (cmd === 'command_begin') return begin();
        if (cmd === 'command_apply') return apply(args);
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
      general: { autoPaste: true, autoEnter: true },
      voice: { defaultMode: 'rewrite', defaultLang: 'en', autoCopy: false },
    },
  });
  voice = await import('../../src/voice/voice.js');
  await voice.refreshVoiceStatus();
  voice.initVoice({
    onError: (e) => errors.push(e.message),
    onTranscribed: (r) => transcribed.push(r),
  });
}

async function oneTake(kind) {
  expect(await voice.startRecording({ kind })).toBe('started');
  await tick();
  voice.stopRecording();
  await tick(1200);
}

describe('command takes (feature C)', () => {
  it('the instruction is transcribed as a command and applied, never pasted', async () => {
    begin = async () => null;
    apply = async () => ({ kind: 'replaced', text: 'Short.' });
    await setup();
    await oneTake('command');
    const finish = calls('stt_stream_finish')[0].args;
    expect(finish.mode).toBe('command');
    expect('style' in finish).toBe(false);
    expect(calls('command_apply').map((c) => c.args)).toEqual([{ instruction: 'make it shorter' }]);
    expect(calls('inject_paste')).toHaveLength(0);
    expect(calls('inject_enter')).toHaveLength(0);
    expect(calls('write_clipboard')).toHaveLength(0);
    expect(transcribed.at(-1)).toMatchObject({ text: 'Short.', mode: 'command' });
    expect(errors).toEqual([]);
  });

  it('a refused target ends the take with its reason and applies nothing', async () => {
    begin = async () => { throw new Error('Commands do not work in a terminal.'); };
    apply = async () => ({ kind: 'replaced', text: 'x' });
    await setup();
    // The refusal lands while the mic is still opening: the start stands down.
    expect(['started', 'aborted']).toContain(await voice.startRecording({ kind: 'command' }));
    await tick(50);
    expect(errors).toEqual(['Commands do not work in a terminal.']);
    expect(voice.isTakeInProgress()).toBe(false);
    expect(calls('command_cancel')).toHaveLength(1);
    await tick(1200);
    expect(calls('command_apply')).toHaveLength(0);
  });

  it('an answer is announced and nothing is typed', async () => {
    begin = async () => null;
    apply = async () => ({ kind: 'answered', text: 'It means hello.' });
    await setup();
    await oneTake('command');
    expect(calls('inject_paste')).toHaveLength(0);
    expect(transcribed.at(-1)).toMatchObject({ text: 'It means hello.' });
  });

  it('a failed command reaches onError', async () => {
    begin = async () => null;
    apply = async () => { throw new Error('The selection changed, so nothing was replaced. The result is on the clipboard.'); };
    await setup();
    await oneTake('command');
    expect(errors).toEqual(['The selection changed, so nothing was replaced. The result is on the clipboard.']);
  });

  it('a dictation take still goes through its app rule', async () => {
    begin = async () => null;
    apply = async () => ({ kind: 'replaced', text: 'x' });
    await setup();
    await oneTake();
    expect(calls('stt_stream_finish')[0].args.mode).toBe('rewrite');
    expect(calls('command_begin')).toHaveLength(0);
    expect(calls('command_apply')).toHaveLength(0);
  });

  it('a cancelled command take tells Rust to drop it', async () => {
    begin = async () => null;
    apply = async () => ({ kind: 'replaced', text: 'x' });
    await setup();
    expect(await voice.startRecording({ kind: 'command' })).toBe('started');
    await tick();
    await voice.cancelTake('escape');
    expect(calls('command_cancel')).toHaveLength(1);
    await tick(1200);
    expect(calls('command_apply')).toHaveLength(0);
  });
});
