// H-07: the pre-roll of an upload take goes in front of the recording before
// the speech gate and the trim, so the first word spoken before the recorder
// started reaches the provider.
import { describe, it, expect, afterEach } from 'vitest';
import { blobToWav } from '../../src/audio/convert.js';
import { TARGET_SAMPLE_RATE, int16FramesToFloat32 } from '../../src/audio/wav.js';

function tone(seconds, amplitude = 0.3) {
  const n = Math.round(TARGET_SAMPLE_RATE * seconds);
  const data = new Float32Array(n);
  for (let i = 0; i < n; i++) data[i] = Math.sin((2 * Math.PI * 440 * i) / TARGET_SAMPLE_RATE) * amplitude;
  return data;
}

function installContext(samples) {
  const prev = window.OfflineAudioContext;
  window.OfflineAudioContext = function OfflineAudioContext() {
    return {
      decodeAudioData: async () => ({
        numberOfChannels: 1,
        sampleRate: TARGET_SAMPLE_RATE,
        getChannelData: () => samples,
      }),
      close() {},
    };
  };
  return () => { window.OfflineAudioContext = prev; };
}

const recording = { arrayBuffer: async () => new ArrayBuffer(8) };

describe('int16FramesToFloat32', () => {
  it('joins frames oldest first and scales to [-1, 1]', () => {
    const out = int16FramesToFloat32([Int16Array.of(16384, -32768), Int16Array.of(0, 8192)]);
    expect(Array.from(out)).toEqual([0.5, -1, 0, 0.25]);
  });

  it('returns an empty buffer for no frames', () => {
    expect(int16FramesToFloat32([]).length).toBe(0);
    expect(int16FramesToFloat32(undefined).length).toBe(0);
  });
});

describe('blobToWav with a lead', () => {
  let restore = () => {};
  afterEach(() => restore());

  it('puts the lead in front of the recording', async () => {
    restore = installContext(tone(1));
    const plain = await blobToWav(recording);
    const withLead = await blobToWav(recording, { lead: tone(0.3) });
    expect(plain.hasSpeech).toBe(true);
    // 0.3 s of voiced lead at 16 kHz, 16-bit: 4800 samples = 9600 bytes more.
    expect(withLead.size - plain.size).toBe(0.3 * TARGET_SAMPLE_RATE * 2);
  });

  it('an empty lead changes nothing', async () => {
    restore = installContext(tone(1));
    const plain = await blobToWav(recording);
    const withLead = await blobToWav(recording, { lead: new Float32Array(0) });
    expect(withLead.size).toBe(plain.size);
  });
});
