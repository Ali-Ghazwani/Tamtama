import { describe, it, expect, afterEach } from 'vitest';
import { blobToWav } from '../../src/audio/convert.js';
import { TARGET_SAMPLE_RATE } from '../../src/audio/wav.js';

// a full pipeline run exercises decode -> downmix -> measureSpeech -> trim ->
// normalize -> encodeWavPcm16, the same path production uses. Give the stub
// contexts a real speech buffer so hasSpeech is true and rate expectations hold.
function speech(rate, seconds = 1) {
  const n = Math.round(rate * seconds);
  const data = new Float32Array(n);
  for (let i = 0; i < n; i++) data[i] = Math.sin((2 * Math.PI * 440 * i) / rate) * 0.3;
  return data;
}

function stubContext(rate) {
  return {
    decodeAudioData: async () => ({
      numberOfChannels: 1,
      sampleRate: rate,
      getChannelData: () => speech(rate),
    }),
    close() {},
  };
}

function install(online, onClose) {
  const prevOffline = globalThis.window?.OfflineAudioContext;
  const prevAudio = globalThis.window?.AudioContext;
  globalThis.window = globalThis.window || {};
  if (online) window.OfflineAudioContext = function OfflineAudioContext() { return stubContext(TARGET_SAMPLE_RATE); };
  if (onClose) window.AudioContext = function AudioContext() { return stubContext(TARGET_SAMPLE_RATE); };
  return () => {
    window.OfflineAudioContext = prevOffline;
    window.AudioContext = prevAudio;
  };
}

describe('blobToWav decode path', () => {
  afterEach(() => { delete globalThis.window?.OfflineAudioContext; });

  it('prefers an OfflineAudioContext that honours 16 kHz (no 48k fallback FIR)', async () => {
    const restore = install(true);
    const blob = await blobToWav({ arrayBuffer: async () => new ArrayBuffer(8) });
    expect(blob.hasSpeech).toBe(true);
    // 1 second of mono 16-bit PCM at 16 kHz = 44-byte header + 16000*2 bytes.
    // A 48 kHz decode (the fallback path) would be three times this size, so
    // this proves the decode came back at 16 kHz and resampleTo short-circuited,
    // keeping the 97-tap anti-alias FIR cold.
    expect(blob.size).toBe(44 + TARGET_SAMPLE_RATE * 2);
    restore();
  });

  it('falls back to AudioContext when OfflineAudioContext is absent (existing behaviour)', async () => {
    const restore = install(null, true);
    const blob = await blobToWav({ arrayBuffer: async () => new ArrayBuffer(8) });
    expect(blob.hasSpeech).toBe(true);
    restore();
  });

  it('falls back when the OfflineAudioContext constructor throws', async () => {
    const prevOffline = globalThis.window?.OfflineAudioContext;
    const prevAudio = globalThis.window?.AudioContext;
    globalThis.window = globalThis.window || {};
    window.OfflineAudioContext = function OfflineAudioContext() { throw new Error('nope'); };
    window.AudioContext = function AudioContext() { return stubContext(TARGET_SAMPLE_RATE); };
    const blob = await blobToWav({ arrayBuffer: async () => new ArrayBuffer(8) });
    expect(blob.hasSpeech).toBe(true);
    window.OfflineAudioContext = prevOffline;
    window.AudioContext = prevAudio;
  });

  it('encodes a 48 kHz fallback decode as 16 kHz WAV (uses resampled, not raw mono)', async () => {
    // The existing fallback tests stub AudioContext at 16 kHz, so they stay
    // green even when blobToWav throws the FIR result away and encodes `mono`
    // under a 16 kHz header. This is the path that actually fires the FIR.
    const DEVICE_RATE = 48000;
    const prevOffline = globalThis.window?.OfflineAudioContext;
    const prevAudio = globalThis.window?.AudioContext;
    globalThis.window = globalThis.window || {};
    delete window.OfflineAudioContext;
    window.AudioContext = function AudioContext() { return stubContext(DEVICE_RATE); };
    try {
      const blob = await blobToWav({ arrayBuffer: async () => new ArrayBuffer(8) });
      expect(blob.hasSpeech).toBe(true);
      // 1 s of continuous tone survives trimSilence; PCM must be the resampled
      // 16 kHz length, not the 48 kHz source (which is three times larger).
      // jsdom's Blob has no arrayBuffer(); size is the same proof the 16 kHz
      // happy-path test already uses.
      expect(blob.size).toBe(44 + TARGET_SAMPLE_RATE * 2);
      expect(blob.size).not.toBe(44 + DEVICE_RATE * 2);
    } finally {
      window.OfflineAudioContext = prevOffline;
      window.AudioContext = prevAudio;
    }
  });
});
