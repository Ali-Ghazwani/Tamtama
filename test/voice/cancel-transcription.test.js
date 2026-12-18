// M9: cancelling a take must also tell the backend, so the text of a take that
// was cancelled while "Transcribing" is not filed under Recents. The backend
// compares an epoch, so the call is unconditional and safe for later takes.
import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';

let voice;
let invoked;

beforeEach(async () => {
  vi.resetModules();
  invoked = [];
  document.body.innerHTML = '<div id="toast-stack" hidden></div>';
  window.matchMedia =
    window.matchMedia || (() => ({ matches: false, addListener() {}, removeListener() {} }));
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        invoked.push({ cmd, args });
        if (cmd === 'voice_status') {
          return { ready: true, reason: '', sttKeySet: true, textKeySet: true, onboarded: true };
        }
        return null;
      },
    },
    event: { listen: async () => () => {}, emit: async () => {}, emitTo: async () => {} },
  };
  voice = await import('../../src/voice/voice.js');
  voice.initVoice({});
});

afterEach(() => {
  vi.restoreAllMocks();
});

const count = (cmd) => invoked.filter((i) => i.cmd === cmd).length;

describe('cancelling a take tells the backend', () => {
  it('sends cancel_transcription once per cancel, even with nothing recording', async () => {
    await voice.cancelTake();
    expect(count('cancel_transcription')).toBe(1);
    await voice.cancelTake();
    expect(count('cancel_transcription')).toBe(2);
  });

  it('logs who cancelled the take, so a cancelled take is in the log', async () => {
    const lines = () => invoked.filter((i) => i.cmd === 'debug_log').map((i) => i.args.line);
    await voice.cancelTake('escape');
    expect(lines()).toContain('cancel reason=escape');
    await voice.cancelTake();
    expect(lines()).toContain('cancel reason=unspecified');
    expect(await voice.cancelTapTake(-1)).toBe('cancelled');
    expect(lines()).toContain('cancel reason=tap');
  });

  it('a rejected cancel call never breaks the cancel', async () => {
    window.__TAURI__.core.invoke = async (cmd) => {
      invoked.push({ cmd });
      if (cmd === 'cancel_transcription') throw new Error('backend gone');
      return null;
    };
    await expect(voice.cancelTake()).resolves.not.toThrow();
    expect(count('cancel_transcription')).toBe(1);
  });
});
