import { describe, it, expect } from 'vitest';
import { TARGET_SAMPLE_RATE, downmixToMono, encodeWavPcm16 } from '../../src/audio/wav.js';

const tag = (view, offset) => String.fromCharCode(
  view.getUint8(offset), view.getUint8(offset + 1), view.getUint8(offset + 2), view.getUint8(offset + 3),
);

const wav = (samples, rate = TARGET_SAMPLE_RATE) =>
  new DataView(encodeWavPcm16(Float32Array.from(samples), rate));

describe('WAV encoding for ASR providers', () => {
  it('writes a canonical 44-byte RIFF/WAVE header', () => {
    const v = wav([0, 0, 0, 0]);
    expect(tag(v, 0)).toBe('RIFF');
    expect(tag(v, 8)).toBe('WAVE');
    expect(tag(v, 12)).toBe('fmt ');
    expect(tag(v, 36)).toBe('data');
    expect(v.getUint32(16, true)).toBe(16);
    expect(v.getUint16(20, true)).toBe(1);
  });

  it('declares 16-bit mono at the requested rate (16kHz)', () => {
    const v = wav([0], TARGET_SAMPLE_RATE);
    expect(v.getUint16(22, true)).toBe(1);
    expect(v.getUint32(24, true)).toBe(TARGET_SAMPLE_RATE);
    expect(v.getUint32(28, true)).toBe(TARGET_SAMPLE_RATE * 2);
    expect(v.getUint16(32, true)).toBe(2);
    expect(v.getUint16(34, true)).toBe(16);
  });

  it('sizes both chunks from the sample count', () => {
    const n = 10;
    const buf = encodeWavPcm16(new Float32Array(n), TARGET_SAMPLE_RATE);
    const v = new DataView(buf);
    expect(buf.byteLength).toBe(44 + n * 2);
    expect(v.getUint32(4, true)).toBe(36 + n * 2);
    expect(v.getUint32(40, true)).toBe(n * 2);
  });

  it('scales floats to signed 16-bit across full range', () => {
    const v = wav([0, 0.5, -1, 1, -0.5]);
    expect([0, 1, 2, 3, 4].map((i) => v.getInt16(44 + i * 2, true)))
      .toEqual([0, 16384, -32768, 32767, -16384]);
  });

  it('clamps out-of-range samples instead of wrapping', () => {
    const v = wav([2, -2, 1.0001, -1.0001]);
    expect([0, 1, 2, 3].map((i) => v.getInt16(44 + i * 2, true)))
      .toEqual([32767, -32768, 32767, -32768]);
  });
});

describe('channel downmix', () => {
  it('averages channels rather than summing them', () => {
    expect([...downmixToMono([Float32Array.from([1, 1]), Float32Array.from([-1, -1])])]).toEqual([0, 0]);
    expect(downmixToMono([Float32Array.from([0.2]), Float32Array.from([0.6])])[0]).toBeCloseTo(0.4, 6);
  });

  it('passes a mono recording straight through', () => {
    const mono = Float32Array.from([0.1, -0.2, 0.3]);
    expect([...downmixToMono([mono])]).toEqual([...mono]);
  });

  it('survives an empty recording without throwing', () => {
    expect(downmixToMono([]).length).toBe(0);
    expect(downmixToMono([new Float32Array(0)]).length).toBe(0);
  });
});
