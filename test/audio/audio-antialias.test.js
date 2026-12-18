import { describe, it, expect } from 'vitest';
import { TARGET_SAMPLE_RATE, resampleTo, designLowPassFir } from '../../src/audio/wav.js';

const FROM = 48000;

/** Amplitude of `freq` in `signal`, by single-bin DFT. */
function amplitudeAt(signal, freq, rate) {
  let re = 0;
  let im = 0;
  for (let i = 0; i < signal.length; i += 1) {
    const w = (2 * Math.PI * freq * i) / rate;
    re += signal[i] * Math.cos(w);
    im -= signal[i] * Math.sin(w);
  }
  return (2 * Math.hypot(re, im)) / signal.length;
}

function tone(freq, rate, samples) {
  return Float32Array.from({ length: samples }, (_, i) => Math.sin((2 * Math.PI * freq * i) / rate));
}

describe('anti-aliasing on the 48kHz -> 16kHz fallback path', () => {
  // Without a low-pass these folded in at full amplitude: a 12kHz tone landed on
  // 4kHz at 1.0, directly on top of speech. A 3-tap moving average only reached
  // 0.33. Anything above the 8kHz output Nyquist must be in the stopband.
  it.each([
    [14000, 2000],
    [12000, 4000],
    [10000, 6000],
  ])('folds %ikHz down to %iHz below -60dB', (toneHz, foldHz) => {
    const out = resampleTo(tone(toneHz, FROM, FROM), FROM, TARGET_SAMPLE_RATE);
    expect(amplitudeAt(out, foldHz, TARGET_SAMPLE_RATE)).toBeLessThan(0.001);
  });

  // The moving average bought its attenuation by eating the top of the speech
  // band as well -- 6kHz came through at 0.80. The passband has to stay flat.
  it.each([300, 1000, 3000, 6000])('passes %iHz through at unity gain', (freq) => {
    const out = resampleTo(tone(freq, FROM, FROM), FROM, TARGET_SAMPLE_RATE);
    expect(amplitudeAt(out, freq, TARGET_SAMPLE_RATE)).toBeCloseTo(1, 2);
  });

  it('does not filter when upsampling', () => {
    const out = resampleTo(tone(1000, 16000, 16000), 16000, 48000);
    expect(out.length).toBe(48000);
    // Interpolation invents no frequencies, so no guard filter runs. The ~1%
    // shortfall is linear interpolation chording across 16 samples per period,
    // not attenuation -- a low-pass here would cost far more than that.
    expect(amplitudeAt(out, 1000, 48000)).toBeGreaterThan(0.98);
  });

  it('leaves a buffer shorter than the kernel alone rather than smearing it', () => {
    const short = Float32Array.from([1, -1, 1, -1, 1, -1]);
    const out = resampleTo(short, FROM, TARGET_SAMPLE_RATE);
    expect(out.length).toBe(2);
    expect(Number.isFinite(out[0])).toBe(true);
  });
});

describe('designLowPassFir', () => {
  it('has unity gain at DC', () => {
    const kernel = designLowPassFir(1 / 6, 97);
    expect(kernel.reduce((a, b) => a + b, 0)).toBeCloseTo(1, 10);
  });

  it('is symmetric, so the filter adds no phase distortion', () => {
    const kernel = designLowPassFir(1 / 6, 97);
    for (let i = 0; i < kernel.length; i += 1) {
      expect(kernel[i]).toBeCloseTo(kernel[kernel.length - 1 - i], 12);
    }
  });
});
