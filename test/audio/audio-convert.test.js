import { describe, it, expect } from 'vitest';
import { normalizeGain, hasSpeech, measureSpeech, trimSilence, blobToWav } from '../../src/audio/convert.js';
import { voiceSource } from '../voice/voice-source.js';

// L28: seeded noise (mulberry32), so a failure reproduces on the next run.
let seed = 0x5eed;
function random() {
  seed = (seed + 0x6d2b79f5) | 0;
  let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
}

describe('audio gain normalisation', () => {
  it('amplifies quiet buffer to target peak 0.9 capped at 8x', () => {
    // Peak = 0.2 -> target 0.9 requires 4.5x gain (< 8x cap)
    const quiet = Float32Array.from([0.1, -0.2, 0.05]);
    const normed = normalizeGain(quiet);
    let max = 0;
    for (let i = 0; i < normed.length; i++) {
      const abs = Math.abs(normed[i]);
      if (abs > max) max = abs;
    }
    expect(max).toBeCloseTo(0.9, 4);

    // Very quiet: Peak = 0.01 -> 8x cap limits peak to 0.08, not 0.9
    const veryQuiet = Float32Array.from([0.01, -0.005]);
    const capped = normalizeGain(veryQuiet);
    let cappedMax = 0;
    for (let i = 0; i < capped.length; i++) {
      const abs = Math.abs(capped[i]);
      if (abs > cappedMax) cappedMax = abs;
    }
    expect(cappedMax).toBeCloseTo(0.08, 4);
  });

  it('leaves loud buffer untouched when peak >= 0.5', () => {
    const loud = Float32Array.from([0.6, -0.7, 0.4]);
    const out = normalizeGain(loud);
    expect([...out]).toEqual([...loud]);
  });

  it('leaves all-zero buffer unchanged without producing NaN or Infinity', () => {
    const zero = Float32Array.from([0, 0, 0, 0]);
    const out = normalizeGain(zero);
    expect([...out]).toEqual([0, 0, 0, 0]);
    for (let i = 0; i < out.length; i++) {
      expect(Number.isFinite(out[i])).toBe(true);
    }
  });
});

describe('silence gating before API call', () => {
  it('rejects zero-amplitude and ambient silence buffers', () => {
    const zero = new Float32Array(16000); // 1 sec of pure silence
    expect(hasSpeech(zero)).toBe(false);

    // Low energy ambient mic hiss (RMS < 0.01)
    const noise = new Float32Array(16000);
    for (let i = 0; i < noise.length; i++) {
      noise[i] = (random() * 2 - 1) * 0.005;
    }
    expect(hasSpeech(noise)).toBe(false);
  });

  it('rejects short unvoiced clicks < 300 ms even if loud', () => {
    const shortClick = new Float32Array(16000);
    // 50 ms click (800 samples at 16kHz)
    for (let i = 1000; i < 1800; i++) {
      shortClick[i] = 0.8;
    }
    expect(hasSpeech(shortClick)).toBe(false);
  });

  it('accepts voiced audio with energy >= 300 ms', () => {
    const voiced = new Float32Array(16000);
    // 400 ms voiced tone
    for (let i = 1000; i < 1000 + 16000 * 0.4; i++) {
      voiced[i] = Math.sin((2 * Math.PI * 440 * i) / 16000) * 0.3;
    }
    expect(hasSpeech(voiced)).toBe(true);
  });

  it('rejects flat low-level noise even when clearing absolute RMS threshold', () => {
    // 1.5s of steady noise: every window has RMS ~0.020 (clearing 0.015 floor, but flat p95/med ratio ~1.0)
    const flatNoise = new Float32Array(24000);
    for (let i = 0; i < flatNoise.length; i++) {
      // Deterministic square-ish alternating noise with constant RMS
      flatNoise[i] = (i % 2 === 0 ? 1 : -1) * 0.020;
    }
    expect(hasSpeech(flatNoise)).toBe(false);
  });

  it('accepts quiet peaky speech with pauses', () => {
    // 1.5s total: 0.5s silence floor, 0.5s quiet speech bursts (RMS ~0.025 > 0.015), 0.5s silence floor
    const quietSpeech = new Float32Array(24000);
    // Baseline floor
    for (let i = 0; i < quietSpeech.length; i++) {
      quietSpeech[i] = (random() * 2 - 1) * 0.002;
    }
    // 500ms of quiet speech
    for (let i = 8000; i < 16000; i++) {
      quietSpeech[i] = Math.sin((2 * Math.PI * 440 * i) / 16000) * 0.035;
    }
    expect(hasSpeech(quietSpeech)).toBe(true);
  });
});

describe('WAV conversion for providers', () => {
  it('converts to WAV unconditionally without requiresWav check in voice.js', () => {
    const voiceSrc = voiceSource();
    expect(voiceSrc.includes('requiresWav(')).toBe(false);
    expect(voiceSrc.includes('blobToWav(')).toBe(true);
  });
});

describe('silence trimming', () => {
  it('trims leading and trailing silence while keeping ~100ms padding', () => {
    const sampleRate = 16000;
    // 1000ms silence + 400ms voiced tone + 1000ms silence (total 2400ms = 38400 samples)
    const buffer = new Float32Array(sampleRate * 2.4);
    for (let i = 0; i < buffer.length; i++) {
      buffer[i] = (random() * 2 - 1) * 0.001;
    }
    const voiceStart = sampleRate * 1.0;
    const voiceEnd = sampleRate * 1.4;
    for (let i = voiceStart; i < voiceEnd; i++) {
      buffer[i] = Math.sin((2 * Math.PI * 440 * i) / sampleRate) * 0.4;
    }

    const trimmed = trimSilence(buffer, sampleRate, 0.015, 100);
    // Trimmed buffer should be around 400ms + 2*100ms padding = 600ms (~9600 samples)
    expect(trimmed.length).toBeLessThan(buffer.length * 0.5);
    expect(trimmed.length).toBeGreaterThanOrEqual(sampleRate * 0.5);
    expect(trimmed.length).toBeLessThanOrEqual(sampleRate * 0.7);
  });

  it('returns buffer untouched if no voiced window found', () => {
    const pureSilence = new Float32Array(16000);
    const result = trimSilence(pureSilence, 16000, 0.015, 100);
    expect(result.length).toBe(pureSilence.length);
  });
});


// G-2: these exercise blobToWav's REAL pipeline order, not hasSpeech in isolation.
// The unit tests above feed hasSpeech an untrimmed buffer; production fed it a
// trimmed one, and trimming removes exactly the silence the dynamic-range test
// measures against. Speech quieter than ~0.12 peak was silently rejected while
// every unit test stayed green. Assert the composed behaviour, not the parts.
describe('production pipeline: blobToWav gating', () => {
  const RATE = 16000;

  function speechBuffer(seconds, amplitude, leadSec = 0.4, tailSec = 0.4) {
    const total = Math.round((leadSec + seconds + tailSec) * RATE);
    const buf = new Float32Array(total);
    for (let i = 0; i < total; i++) buf[i] = Math.sin(i * 0.9) * 0.002; // mic floor
    const start = Math.round(leadSec * RATE);
    const end = start + Math.round(seconds * RATE);
    for (let i = start; i < end; i++) {
      const envelope = Math.abs(Math.sin((2 * Math.PI * 2.5 * i) / RATE)); // word/pause shape
      buf[i] = Math.sin((2 * Math.PI * 440 * i) / RATE) * amplitude * envelope;
    }
    return buf;
  }

  async function runPipeline(samples) {
    class StubAudioContext {
      async decodeAudioData() {
        return { numberOfChannels: 1, sampleRate: RATE, getChannelData: () => samples };
      }
      close() {}
    }
    const prev = globalThis.window?.AudioContext;
    globalThis.window = globalThis.window || {};
    window.AudioContext = StubAudioContext;
    try {
      // jsdom's Blob has no arrayBuffer(); blobToWav only needs that one method,
      // and the stubbed decodeAudioData ignores the bytes anyway.
      const out = await blobToWav({ arrayBuffer: async () => new ArrayBuffer(8) });
      return out.hasSpeech;
    } finally {
      window.AudioContext = prev;
    }
  }

  it('accepts quiet speech at 0.03 peak through the full pipeline', async () => {
    expect(await runPipeline(speechBuffer(3, 0.03))).toBe(true);
  });

  it('accepts quiet speech at 0.07 peak through the full pipeline', async () => {
    expect(await runPipeline(speechBuffer(3, 0.07))).toBe(true);
  });

  it('accepts normal-volume speech at 0.25 peak through the full pipeline', async () => {
    expect(await runPipeline(speechBuffer(3, 0.25))).toBe(true);
  });

  it('still rejects flat steady noise through the full pipeline', async () => {
    const flat = new Float32Array(RATE * 3);
    for (let i = 0; i < flat.length; i++) flat[i] = (i % 2 === 0 ? 1 : -1) * 0.02;
    expect(await runPipeline(flat)).toBe(false);
  });

  it('still rejects pure silence through the full pipeline', async () => {
    expect(await runPipeline(new Float32Array(RATE * 3))).toBe(false);
  });
});

// The gate was twice tuned on ABSOLUTE thresholds and twice rejected this
// user's real quiet speech in the field. Their microphone runs with
// autoGainControl disabled and sits in a room whose noise floor is close to
// their quiet speaking level, so no fixed number can separate the two. These
// cases pin the property that matters: the decision must be made RELATIVE to
// the noise floor measured in the same take.
// The gate accepts quiet speech via its adaptive threshold; the trim that
// follows must use the SAME threshold, or it cuts head/tail speech the gate
// just accepted. With the old fixed 0.015, speech at ~0.011 RMS never counted
// as a voiced window, trimSilence found none, and the FULL buffer (silence
// included) was what got uploaded.
describe('blobToWav trims with the gate\'s own threshold', () => {
  const RATE = 16000;

  it('keeps quiet gated speech and drops the silence around it', async () => {
    // 0.5s floor (0.001 noise) + 0.8s quiet speech (peak 0.016, RMS ~0.011)
    // + 0.5s floor. Adaptive threshold lands near 0.004; the fixed 0.015 the
    // trim used to hard-code would treat the speech itself as silence.
    const buf = new Float32Array(Math.round(RATE * 1.8));
    for (let i = 0; i < buf.length; i++) buf[i] = (random() * 2 - 1) * 0.001;
    const start = Math.round(RATE * 0.5);
    const end = start + Math.round(RATE * 0.8);
    for (let i = start; i < end; i++) {
      const env = Math.abs(Math.sin((2 * Math.PI * 2.5 * i) / RATE));
      buf[i] = Math.sin((2 * Math.PI * 440 * i) / RATE) * 0.016 * env;
    }

    const info = measureSpeech(buf, RATE);
    expect(info.voiced).toBe(true);
    expect(info.threshold).toBeLessThan(0.011);

    class StubAudioContext {
      async decodeAudioData() {
        return { numberOfChannels: 1, sampleRate: RATE, getChannelData: () => buf };
      }
      close() {}
    }
    const prev = globalThis.window?.AudioContext;
    globalThis.window = globalThis.window || {};
    window.AudioContext = StubAudioContext;
    try {
      const out = await blobToWav({ arrayBuffer: async () => new ArrayBuffer(8) });
      expect(out.hasSpeech).toBe(true);
      const samples = (out.size - 44) / 2;
      // Speech (~0.8s) plus ~0.2s of padding: materially shorter than the
      // full 1.8s take the fixed-threshold trim used to upload...
      expect(samples).toBeLessThan(RATE * 1.3);
      // ...and the quiet speech itself survives the trim.
      expect(samples).toBeGreaterThan(RATE * 0.7);
    } finally {
      window.AudioContext = prev;
    }
  });
});

describe('speech gate calibrates against the noise floor of each take', () => {
  const RATE = 16000;

  function take(seconds, speechAmp, floorAmp, lead = 0.5, tail = 0.5) {
    const total = Math.round((lead + seconds + tail) * RATE);
    const buf = new Float32Array(total);
    for (let i = 0; i < total; i++) buf[i] = (Math.sin(i * 2.1) + Math.sin(i * 0.37)) * 0.5 * floorAmp;
    const start = Math.round(lead * RATE);
    const end = start + Math.round(seconds * RATE);
    for (let i = start; i < end; i++) {
      buf[i] += Math.sin((2 * Math.PI * 440 * i) / RATE) * speechAmp * Math.abs(Math.sin((2 * Math.PI * 2.5 * i) / RATE));
    }
    return buf;
  }

  it('accepts quiet speech sitting just above a NOISY floor (the reported failure)', () => {
    expect(hasSpeech(take(3, 0.035, 0.02))).toBe(true);
  });

  it('accepts very quiet speech above a quiet floor', () => {
    expect(hasSpeech(take(3, 0.015, 0.002))).toBe(true);
  });

  it('accepts normal speech over a noisy floor', () => {
    expect(hasSpeech(take(3, 0.25, 0.02))).toBe(true);
  });

  it('rejects a noisy room with no speech in it', () => {
    expect(hasSpeech(take(0, 0, 0.02))).toBe(false);
  });

  it('rejects a quiet room with no speech in it', () => {
    expect(hasSpeech(take(0, 0, 0.002))).toBe(false);
  });

  it('reports the numbers it decided from', () => {
    const info = measureSpeech(take(3, 0.035, 0.02));
    expect(info.voiced).toBe(true);
    expect(info.noiseFloor).toBeGreaterThan(0);
    expect(info.threshold).toBeGreaterThan(info.noiseFloor);
    expect(info.loudestWindow).toBeGreaterThan(info.threshold);
  });
});
