import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';
import { designLowPassFir, firTapsFor } from '../../src/audio/wav.js';

// The streaming tap decimates the device rate (48 / 44.1 kHz) to 16 kHz.
// Plain linear interpolation folds everything above 8 kHz back into the
// speech band (a 12 kHz hiss lands at 4 kHz, right on top of fricatives).
// The tap must low-pass before it decimates, with the same windowed-sinc
// design the sync path already uses (audio/wav.js).

const WORKLET = 'src/assets/worklets/stream-tap-worklet.js';

function loadProcessor(sampleRate) {
  const registered = {};
  const AudioWorkletProcessor = class {};
  const run = new Function(
    'sampleRate',
    'registerProcessor',
    'AudioWorkletProcessor',
    `${readFileSync(WORKLET, 'utf8')}\nreturn typeof designLowPassFir === 'function' ? designLowPassFir : null;`,
  );
  const design = run(sampleRate, (name, cls) => { registered[name] = cls; }, AudioWorkletProcessor);
  const Processor = registered['bp-stream-tap'];
  if (!Processor) throw new Error('worklet did not register its processor');
  const processor = new Processor();
  const frames = [];
  processor.port = { postMessage: (msg) => frames.push(msg.frame) };
  return { processor, frames, design };
}

function sine(freq, rate, seconds, amp) {
  const n = Math.round(rate * seconds);
  const out = new Float32Array(n);
  for (let i = 0; i < n; i += 1) out[i] = amp * Math.sin((2 * Math.PI * freq * i) / rate);
  return out;
}

function feed(processor, signal, quantum = 128) {
  for (let i = 0; i < signal.length; i += quantum) {
    processor.process([[signal.subarray(i, Math.min(i + quantum, signal.length))]]);
  }
}

function rms(samples) {
  let acc = 0;
  for (const s of samples) acc += s * s;
  return Math.sqrt(acc / samples.length);
}

function joined(frames) {
  const out = new Float32Array(frames.length * 512);
  frames.forEach((f, k) => {
    for (let i = 0; i < 512; i += 1) out[k * 512 + i] = f[i] / 32768;
  });
  return out;
}

// Skip the filter's warm-up (the kernel spans ~2 ms) before measuring.
const settled = (samples) => samples.subarray(512);
const db = (ratio) => 20 * Math.log10(ratio);

describe('stream-tap worklet anti-alias resampler', () => {
  it('passes a 1 kHz tone at 48 kHz within 0.5 dB', () => {
    const { processor, frames } = loadProcessor(48000);
    const input = sine(1000, 48000, 1, 0.5);
    feed(processor, input);
    const out = settled(joined(frames));
    expect(Math.abs(db(rms(out) / rms(input)))).toBeLessThan(0.5);
  });

  it('suppresses a 12 kHz tone at 48 kHz by at least 40 dB', () => {
    const { processor, frames } = loadProcessor(48000);
    const input = sine(12000, 48000, 1, 0.5);
    feed(processor, input);
    const out = settled(joined(frames));
    expect(db(rms(out) / rms(input))).toBeLessThan(-40);
  });

  it('suppresses a 12 kHz tone at 44.1 kHz by at least 40 dB', () => {
    const { processor, frames } = loadProcessor(44100);
    const input = sine(12000, 44100, 1, 0.5);
    feed(processor, input);
    const out = settled(joined(frames));
    expect(db(rms(out) / rms(input))).toBeLessThan(-40);
  });

  it('keeps time: 512-sample frames, exactly the elapsed-time count at 44.1 kHz', () => {
    const { processor, frames } = loadProcessor(44100);
    const input = sine(440, 44100, 2, 0.3);
    feed(processor, input);
    // floor(total input / (512 * 44100 / 16000)) frames, minus at most one
    // frame still waiting for the kernel's look-ahead samples.
    const expected = Math.floor(input.length / (512 * (44100 / 16000)));
    expect(frames.every((f) => f.length === 512)).toBe(true);
    expect(frames.length).toBeGreaterThanOrEqual(expected - 1);
    expect(frames.length).toBeLessThanOrEqual(expected);
  });

  it('is continuous across render quanta (no seam at frame boundaries)', () => {
    // Same tone fed in 128-sample quanta and in one block must produce the
    // same frames: filter history carries over between process() calls.
    const input = sine(1000, 48000, 0.5, 0.5);
    const a = loadProcessor(48000);
    feed(a.processor, input, 128);
    const b = loadProcessor(48000);
    feed(b.processor, input, input.length);
    expect(a.frames.length).toBe(b.frames.length);
    for (let k = 0; k < a.frames.length; k += 1) {
      for (let i = 0; i < 512; i += 1) {
        expect(Math.abs(a.frames[k][i] - b.frames[k][i])).toBeLessThanOrEqual(1);
      }
    }
  });

  it('clamps full-scale input into Int16 without wrapping', () => {
    const { processor, frames } = loadProcessor(48000);
    const input = new Float32Array(48000).fill(1.5);
    feed(processor, input);
    const last = frames[frames.length - 1];
    expect(Math.min(...last)).toBe(32767);
  });

  it('uses the same kernel design as the sync path', () => {
    const { design } = loadProcessor(48000);
    expect(design).toBeTypeOf('function');
    const ratio = 48000 / 16000;
    const ours = design(0.5 / ratio, firTapsFor(ratio));
    const theirs = designLowPassFir(0.5 / ratio, firTapsFor(ratio));
    expect(Array.from(ours)).toEqual(Array.from(theirs));
  });
});
