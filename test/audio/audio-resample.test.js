import { describe, it, expect } from 'vitest';
import { TARGET_SAMPLE_RATE, resampleTo, resampleToAsync } from '../../src/audio/wav.js';

describe('resampleTo', () => {
  it('returns the input untouched when the rates already match', () => {
    const input = Float32Array.from([0, 0.5, -0.5, 1]);
    expect(resampleTo(input, TARGET_SAMPLE_RATE, TARGET_SAMPLE_RATE)).toBe(input);
  });

  it('shrinks a 48kHz buffer to a third of its length', () => {
    const seconds = 2;
    const input = new Float32Array(48000 * seconds);
    const out = resampleTo(input, 48000, TARGET_SAMPLE_RATE);
    expect(out.length).toBe(TARGET_SAMPLE_RATE * seconds);
  });

  it('keeps the signal shape across the rate change', () => {
    // One full sine period at 48kHz; the peak must survive the downsample.
    const from = 48000;
    const input = Float32Array.from({ length: from }, (_, i) =>
      Math.sin((2 * Math.PI * i) / from));
    const out = resampleTo(input, from, TARGET_SAMPLE_RATE);

    expect(out.length).toBe(TARGET_SAMPLE_RATE);
    expect(Math.max(...out)).toBeCloseTo(1, 2);
    expect(Math.min(...out)).toBeCloseTo(-1, 2);
    expect(out[0]).toBeCloseTo(0, 5);
  });

  it('is a no-op on empty input or a missing rate', () => {
    const empty = new Float32Array(0);
    expect(resampleTo(empty, 48000, TARGET_SAMPLE_RATE)).toBe(empty);
    const some = Float32Array.from([1, 2, 3]);
    expect(resampleTo(some, 0, TARGET_SAMPLE_RATE)).toBe(some);
    expect(resampleTo(some, 48000, 0)).toBe(some);
  });

  it('suppresses aliasing fold-down of a 12kHz tone at 48->16kHz', () => {
    // A 12 kHz sine wave at 48 kHz has a normalized frequency of 0.5 (Nyquist).
    // Without anti-aliasing, decimation to 16 kHz folds it to 4 kHz at full amplitude (1.0).
    // With a moving-average low-pass filter (window=3), the fold-down amplitude is attenuated to ~0.33.
    const fromRate = 48000;
    const toRate = TARGET_SAMPLE_RATE;
    const durationSec = 0.1;
    const input = Float32Array.from(
      { length: Math.floor(fromRate * durationSec) },
      (_, i) => Math.sin((2 * Math.PI * 12000 * i) / fromRate)
    );

    const out = resampleTo(input, fromRate, toRate);
    const maxAmp = Math.max(...out.map(Math.abs));
    expect(maxAmp).toBeLessThanOrEqual(0.35);
  });
});

describe('resampleToAsync', () => {
  function tone(rate, hz, seconds, amp = 0.5) {
    const n = Math.round(rate * seconds);
    const out = new Float32Array(n);
    for (let i = 0; i < n; i++) out[i] = Math.sin((2 * Math.PI * hz * i) / rate) * amp;
    return out;
  }

  it('produces identical output to resampleTo on a 48k->16k decimation', async () => {
    const src = tone(48000, 440, 0.5);
    const sync = resampleTo(src, 48000, TARGET_SAMPLE_RATE);
    const async = await resampleToAsync(src, 48000, TARGET_SAMPLE_RATE);
    expect(async.length).toBe(sync.length);
    for (let i = 0; i < sync.length; i++) expect(async[i]).toBeCloseTo(sync[i], 6);
  });

  it('is a no-op when no decimation is needed (short-circuit)', async () => {
    const src = tone(TARGET_SAMPLE_RATE, 440, 0.2);
    expect(await resampleToAsync(src, TARGET_SAMPLE_RATE, TARGET_SAMPLE_RATE)).toBe(src);
  });

  it('suppresses aliasing fold-down of a 12kHz tone the same way resampleTo does', async () => {
    const src = tone(48000, 12000, 0.1);
    const async = await resampleToAsync(src, 48000, TARGET_SAMPLE_RATE);
    const maxAmp = Math.max(...async.map(Math.abs));
    expect(maxAmp).toBeLessThanOrEqual(0.35);
  });
});
