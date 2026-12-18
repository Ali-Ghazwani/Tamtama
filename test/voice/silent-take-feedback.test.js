// A take the speech gate refuses showed raw gate numbers to the user
// ("level 0.012, floor ..."), and never pointed at the usual cause of repeated
// silence: a muted mic or the wrong Windows input device. The numbers now go
// to the log only, and a second silent take in a row names the mic.
import { describe, it, expect, beforeEach, vi } from 'vitest';

const gate = vi.hoisted(() => ({ hasSpeech: false }));
vi.mock('../../src/audio/convert.js', () => ({
  blobToWav: async () => {
    const out = new Blob(['wav'], { type: 'audio/wav' });
    out.hasSpeech = gate.hasSpeech;
    out.speech = { loudestWindow: 0.012, noiseFloor: 0.004, threshold: 0.02 };
    return out;
  },
}));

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
let voice;
let t;
let invoked;
let errors;

beforeEach(async () => {
  vi.resetModules();
  gate.hasSpeech = false;
  invoked = [];
  errors = [];
  document.body.innerHTML = '<button id="widget-circle-btn"></button><div id="toast-stack" hidden></div>';
  globalThis.window = globalThis.window || {};
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        invoked.push({ cmd, args });
        if (cmd === 'voice_status') {
          return { ready: true, reason: '', sttKeySet: true, textKeySet: true, sttStreaming: false };
        }
        if (cmd === 'get_config') return {};
        if (cmd === 'transcribe') return { transcript: 'hello', processed: '' };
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
      ai: { sttProvider: 'groq' },
      general: { autoPaste: false, autoEnter: false },
      voice: { sttStreaming: false, defaultMode: 'raw', defaultLang: 'en', autoCopy: false },
    },
  });
  ({ t } = await import('../../src/i18n/index.js'));
  voice = await import('../../src/voice/voice.js');
  await voice.refreshVoiceStatus();
  voice.initVoice({ onTranscribed: () => {}, onError: (e) => errors.push(e.message) });
});

async function take() {
  await voice.startRecording();
  voice.stopRecording();
  await tick(20);
}

describe('a take with no speech', () => {
  it('tells the user plainly and logs the gate numbers instead', async () => {
    await take();
    expect(errors).toEqual([t('voice.empty')]);
    const logged = invoked.filter((c) => c.cmd === 'debug_log').map((c) => c.args.line);
    expect(logged.some((l) => /gate=refused level=0\.012 floor=0\.004 needs=0\.020/.test(l)), logged.join('\n')).toBe(true);
  });

  it('names the mic on the second silent take in a row', async () => {
    await take();
    await take();
    expect(errors).toEqual([t('voice.empty'), t('voice.emptyCheckMic')]);
  });

  it('silent takes far apart are not a run', async () => {
    const now = vi.spyOn(Date, 'now');
    now.mockReturnValue(1_000_000);
    await take();
    // A day of streaming takes later (they never pass this gate), one more
    // silent upload take is a first refusal, not "again".
    now.mockReturnValue(1_000_000 + 8 * 3600 * 1000);
    await take();
    now.mockRestore();
    expect(errors).toEqual([t('voice.empty'), t('voice.empty')]);
  });

  it('a take with speech resets the run', async () => {
    await take();
    gate.hasSpeech = true;
    await take();
    gate.hasSpeech = false;
    await take();
    expect(errors).toEqual([t('voice.empty'), t('voice.empty')]);
  });
});
