/**
 * Turns a MediaRecorder recording into 16kHz PCM WAV with gain normalisation
 * and voice-activity silence gating.
 */
import { TARGET_SAMPLE_RATE, downmixToMono, encodeWavPcm16, resampleTo, firTapsFor, FIR_ASYNC_COST_LIMIT, resampleToAsync } from './wav.js';

function openContext() {
  const Ctor = typeof window !== 'undefined'
    ? (window.AudioContext || window.webkitAudioContext)
    : (typeof globalThis !== 'undefined' ? (globalThis.AudioContext || globalThis.webkitAudioContext) : undefined);
  if (!Ctor) return null;
  try {
    return new Ctor({ sampleRate: TARGET_SAMPLE_RATE });
  } catch {
    return new Ctor();
  }
}

/**
 * Preferred decode context: an OfflineAudioContext constructed at the target
 * rate. When the engine honours it, decodeAudioData resamples to exactly
 * TARGET_SAMPLE_RATE off the main thread, decode comes back at 16 kHz, and
 * the 97-tap anti-alias FIR in resampleTo short-circuits (fromRate ===
 * toRate). The plain AudioContext path is the fallback for engines without
 * OfflineAudioContext or that reject the sample-rate argument.
 */
function openDecodeContext() {
  const Offline = typeof window !== 'undefined'
    ? (window.OfflineAudioContext || window.webkitOfflineAudioContext)
    : (typeof globalThis !== 'undefined' ? (globalThis.OfflineAudioContext || globalThis.webkitOfflineAudioContext) : undefined);
  if (Offline) {
    try {
      return new Offline(1, 1, TARGET_SAMPLE_RATE);
    } catch (_) { /* fall through to the plain context */ }
  }
  return openContext();
}

/**
 * Normalises audio gain.
 * If peak < 0.5, applies scalar gain to bring peak to 0.9, capped at 8x.
 * Guards peak == 0 (zero / silent buffer left untouched to avoid Infinity/NaN).
 */
export function normalizeGain(samples) {
  if (!samples || !samples.length) return samples;
  let peak = 0;
  for (let i = 0; i < samples.length; i++) {
    const abs = Math.abs(samples[i]);
    if (abs > peak) peak = abs;
  }
  if (peak === 0 || peak >= 0.5) {
    return samples;
  }
  const targetPeak = 0.9;
  const gain = Math.min(targetPeak / peak, 8.0);
  const out = new Float32Array(samples.length);
  for (let i = 0; i < samples.length; i++) {
    out[i] = Math.max(-1, Math.min(1, samples[i] * gain));
  }
  return out;
}

/**
 * Lowest window RMS that is ever treated as speech, whatever the noise floor.
 * Guards against a take that is digital silence plus dither.
 */
export const SILENCE_ABSOLUTE_FLOOR = 0.004;

/** How far above the take's own noise floor a window must sit to count as speech. */
export const SPEECH_NOISE_MARGIN = 1.6;

/**
 * Window RMS that counts as speech regardless of the measured floor.
 *
 * The relative threshold assumes the take contains some silence to measure
 * against. A take that is loud from the first sample to the last has no such
 * region, so its 5th percentile lands inside the speech and the relative
 * threshold climbs above every window in the take -- rejecting audio that is
 * obviously someone talking. Capping the threshold here keeps that case
 * working without letting steady room noise through: noise this loud is rare,
 * and 0.08 RMS is far above the floor of any usable microphone.
 */
const SPEECH_ABSOLUTE_RMS = 0.08;

/**
 * Measures a take and decides whether it contains speech.
 *
 * The threshold is derived from THIS take's own noise floor, not from a fixed
 * number. Two earlier versions used absolute thresholds (0.015 RMS, then a
 * p95-to-median ratio) and both rejected real quiet speech in the field: with
 * autoGainControl disabled, a room whose noise floor sits close to the
 * speaker's quiet level makes any fixed threshold either deaf or useless. The
 * floor is taken at the 5th percentile of window RMS, which lands in the
 * lead-in silence every push-to-talk take has.
 *
 * Returns the numbers it decided from so a rejection can be explained rather
 * than just asserted.
 */
export function measureSpeech(samples, sampleRate = TARGET_SAMPLE_RATE, minVoicedMs = 300) {
  const empty = { voiced: false, noiseFloor: 0, threshold: 0, loudestWindow: 0, voicedWindows: 0, requiredWindows: 0 };
  if (!samples || samples.length === 0) return empty;
  const windowSize = Math.floor(sampleRate * 0.02); // 20 ms
  if (windowSize <= 0 || samples.length < windowSize) return empty;

  const windows = [];
  for (let i = 0; i + windowSize <= samples.length; i += windowSize) {
    let sumSq = 0;
    for (let j = 0; j < windowSize; j++) {
      const v = samples[i + j];
      sumSq += v * v;
    }
    windows.push(Math.sqrt(sumSq / windowSize));
  }
  if (windows.length === 0) return empty;

  const sorted = [...windows].sort((a, b) => a - b);
  const noiseFloor = sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * 0.05))];
  const relative = Math.max(SILENCE_ABSOLUTE_FLOOR, noiseFloor * SPEECH_NOISE_MARGIN);
  const threshold = Math.min(relative, SPEECH_ABSOLUTE_RMS);
  const loudestWindow = sorted[sorted.length - 1];

  const windowMs = (windowSize / sampleRate) * 1000;
  const requiredWindows = Math.ceil(minVoicedMs / windowMs);
  const voicedWindows = windows.filter((v) => v >= threshold).length;

  return {
    voiced: voicedWindows >= requiredWindows,
    noiseFloor,
    threshold,
    loudestWindow,
    voicedWindows,
    requiredWindows,
  };
}

/**
 * True when the take contains at least `minVoicedMs` of audio standing clear of
 * its own noise floor. Silence and steady room noise both fail: with no speech
 * present the loudest windows are the noise floor itself, which by construction
 * cannot clear a threshold derived from it.
 */
export function hasSpeech(samples, sampleRate = TARGET_SAMPLE_RATE, minVoicedMs = 300) {
  return measureSpeech(samples, sampleRate, minVoicedMs).voiced;
}

/**
 * Drops leading and trailing windows below the speech threshold,
 * retaining ~100 ms of padding before the first and after the last voiced window.
 * This prevents initial silence from poisoning Whisper's first-window language detection.
 */
export function trimSilence(samples, sampleRate = TARGET_SAMPLE_RATE, threshold = 0.015, paddingMs = 100) {
  if (!samples || samples.length === 0) return samples;
  const windowSize = Math.floor(sampleRate * 0.02); // 20 ms window
  if (windowSize <= 0 || samples.length < windowSize) return samples;

  let firstVoicedWindow = -1;
  let lastVoicedWindow = -1;
  const totalWindows = Math.floor(samples.length / windowSize);

  for (let w = 0; w < totalWindows; w++) {
    const offset = w * windowSize;
    let sumSq = 0;
    for (let i = 0; i < windowSize; i++) {
      const s = samples[offset + i];
      sumSq += s * s;
    }
    const rms = Math.sqrt(sumSq / windowSize);
    if (rms >= threshold) {
      if (firstVoicedWindow === -1) {
        firstVoicedWindow = w;
      }
      lastVoicedWindow = w;
    }
  }

  if (firstVoicedWindow === -1 || lastVoicedWindow === -1) {
    return samples;
  }

  const paddingSamples = Math.floor((paddingMs / 1000) * sampleRate);
  const startSample = Math.max(0, firstVoicedWindow * windowSize - paddingSamples);
  const endSample = Math.min(samples.length, (lastVoicedWindow + 1) * windowSize + paddingSamples);

  return samples.slice(startSample, endSample);
}

function concatSamples(a, b) {
  const out = new Float32Array(a.length + b.length);
  out.set(a, 0);
  out.set(b, a.length);
  return out;
}

/**
 * @param {Blob} blob The MediaRecorder recording.
 * @param {{ lead?: Float32Array }} [opts] `lead` is 16 kHz audio from before
 *   the recorder started (the pre-roll). It goes in front of the recording
 *   before the speech gate, so the gate and the trim see the whole take.
 */
export async function blobToWav(blob, { lead } = {}) {
  const ctx = openDecodeContext();
  if (!ctx) {
    throw new Error('AudioContext not available');
  }
  try {
    const decoded = await ctx.decodeAudioData(await blob.arrayBuffer());
    const channels = Array.from({ length: decoded.numberOfChannels }, (_, i) => decoded.getChannelData(i));
    // openContext asks for TARGET_SAMPLE_RATE but silently falls back to the
    // device rate, so the decoded buffer is not necessarily at the rate we want.
    const mono = downmixToMono(channels);
    const ratio = decoded.sampleRate / TARGET_SAMPLE_RATE;
    // Cost guard for the true 48 kHz fallback: taps x samples is the FIR's
    // multiply-accumulate count. Below the limit the synchronous path is
    // cheaper than an async round-trip; above it the convolution must yield
    // or the UI freezes for seconds on a long take.
    const recordedSamples = (ratio > 1 && mono.length * firTapsFor(ratio) > FIR_ASYNC_COST_LIMIT)
      ? await resampleToAsync(mono, decoded.sampleRate, TARGET_SAMPLE_RATE)
      : resampleTo(mono, decoded.sampleRate, TARGET_SAMPLE_RATE);
    const resampled = (lead && lead.length) ? concatSamples(lead, recordedSamples) : recordedSamples;
    // Order matters, and it is not interchangeable. hasSpeech decides from the
    // ratio of loud windows to quiet ones, so it needs the silence to measure
    // against; trimSilence deletes exactly that silence. Running the gate on the
    // trimmed buffer pushed the median up into the speech itself, collapsed the
    // ratio, and silently rejected every take quieter than ~0.12 peak while all
    // unit tests stayed green -- they fed hasSpeech an untrimmed buffer that
    // production never produced. Gate on the untrimmed resampled buffer; trim
    // only what is uploaded. Using `mono` here after a 48 kHz decode encoded
    // device-rate samples under a 16 kHz WAV header (speech stretched ~3x)
    // and treated 320-sample windows as 20 ms when they were ~6.7 ms.
    const speech = measureSpeech(resampled, TARGET_SAMPLE_RATE);
    const voiced = speech.voiced;
    // Trim with the threshold the gate itself derived from this take. The old
    // fixed 0.015 disagreed with the adaptive gate in both directions: quiet
    // speech the gate had just accepted was trimmed away at the edges, and a
    // noisy take whose floor sat above 0.015 was never trimmed at all.
    const trimmed = trimSilence(resampled, TARGET_SAMPLE_RATE, speech.threshold);
    const normalized = normalizeGain(trimmed);
    const wav = encodeWavPcm16(normalized, TARGET_SAMPLE_RATE);
    const resultBlob = new Blob([wav], { type: 'audio/wav' });
    resultBlob.hasSpeech = voiced;
    resultBlob.speech = speech;
    return resultBlob;
  } finally {
    ctx.close?.();
  }
}
