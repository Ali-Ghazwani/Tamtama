import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { readFileSync } from 'node:fs';

const WIDGET_HTML = readFileSync('src/widget.html', 'utf8');

class FakeMediaRecorder {
  constructor() {
    this.mimeType = 'audio/webm';
    this.state = 'inactive';
  }
  start() {
    this.state = 'recording';
  }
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
    return {
      numberOfChannels: 1,
      sampleRate,
      getChannelData: () => channelData,
    };
  }
  close() {}
}

let listeners;
let transcribeCalls;
/** Mutable config both `get_config` and the boot read from, so a fired config
 *  listener sees the changed value without a restart. */
let cfg;

function currentConfig() {
  return cfg;
}

function bootTauri() {
  globalThis.window = globalThis.window || {};
  globalThis.AudioContext = FakeAudioContext;
  window.AudioContext = FakeAudioContext;
  listeners = {};
  transcribeCalls = [];
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        if (cmd === 'transcribe') {
          transcribeCalls.push(args);
          return { transcript: 'say something', processed: '' };
        }
        if (cmd === 'get_config') return currentConfig();
        if (cmd === 'voice_status') {
          return { ready: true, reason: '', sttKeySet: true, textKeySet: true, onboarded: true, hotkeyOk: true };
        }
        return null;
      },
    },
    event: {
      listen: async (name, fn) => {
        listeners[name] = listeners[name] || [];
        listeners[name].push(fn);
        return () => {};
      },
    },
  };
  navigator.mediaDevices = { getUserMedia: async () => ({ getTracks: () => [] }) };
  globalThis.MediaRecorder = FakeMediaRecorder;
  if (!Blob.prototype.arrayBuffer) {
    Blob.prototype.arrayBuffer = function arrayBuffer() {
      return Promise.resolve(new ArrayBuffer(4));
    };
  }
}

beforeEach(async () => {
  vi.resetModules();
  document.body.innerHTML = WIDGET_HTML;
  document.documentElement.dir = 'ltr';
  cfg = {
    general: { locale: 'en', theme: 'dark', autoPaste: false },
    voice: { defaultLang: 'ar', defaultMode: 'raw', recordingMode: 'hold', hotkey: 'Ctrl+Alt+Space' },
    ai: {},
  };
  bootTauri();
});

afterEach(() => {
  vi.restoreAllMocks();
});

async function bootWidgetAndAwaitConfigListener() {
  // The widget auto-boots on import (readyState != 'loading' in jsdom) and its
  // async bootWidget registers two tamtama://config listeners in order:
  //   initVoice (a status refresh) then the boot listener that applies
  //   setVoiceLanguage/setVoiceMode/updateDockButtons. Wait until BOTH are
  //   registered so firing below reaches the recorder-facing one.
  await import('../../src/widget/widget.js');
  await vi.waitFor(() =>
    expect((listeners['tamtama://config'] || []).length).toBeGreaterThanOrEqual(2)
  );
}

async function driveOneTake() {
  const voice = await import('../../src/voice/voice.js');
  await voice.refreshVoiceStatus();
  await voice.startRecording();
  voice.stopRecording();
  // Allow the transcribe IPC (async base64 + invoke) to run and land.
  await new Promise((r) => setTimeout(r, 150));
}

/** api.js wraps every listen handler as (payload) => handler(payload.payload),
 *  so a fired listener must receive an event-shaped object. Fire every
 *  registered handler so the outcome never depends on registration order. */
function fire(eventName) {
  const fns = listeners[eventName] || [];
  return Promise.all(fns.map((fn) => fn({ payload: {} })));
}

describe('spoken-language control reaches the recorder (L-1)', () => {
  it('applies a config defaultLang change to the next take', async () => {
    await bootWidgetAndAwaitConfigListener();

    // Boot reported defaultLang 'ar'; change it without restarting the app.
    cfg = { ...cfg, voice: { ...cfg.voice, defaultLang: 'en' } };
    await fire('tamtama://config');

    await driveOneTake();

    expect(transcribeCalls.length).toBeGreaterThan(0);
    // transcribe(audio, mime, segment, mode) -> invoke('transcribe', { args: {...} })
    expect(transcribeCalls[0].args.segment).toBe('en');
  });

  it('applies a config defaultMode change to the next take', async () => {
    await bootWidgetAndAwaitConfigListener();

    cfg = { ...cfg, voice: { ...cfg.voice, defaultMode: 'rewrite' } };
    await fire('tamtama://config');

    await driveOneTake();

    expect(transcribeCalls.length).toBeGreaterThan(0);
    expect(transcribeCalls[0].args.mode).toBe('rewrite');
  });
});
