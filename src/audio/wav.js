/**
 * PCM WAV encoding for voice input — pure, DOM-free, unit-testable under jsdom.
 */

export const TARGET_SAMPLE_RATE = 16000;

export function downmixToMono(channels) {
  if (!channels.length) return new Float32Array(0);
  if (channels.length === 1) return channels[0];
  const frames = channels[0].length;
  const out = new Float32Array(frames);
  for (let i = 0; i < frames; i += 1) {
    let sum = 0;
    for (const channel of channels) sum += channel[i];
    out[i] = sum / channels.length;
  }
  return out;
}

// Linear-interpolation resample to toRate, anti-aliased.
//
// blobToWav asks for a 16kHz AudioContext but falls back to the device rate when
// the constructor rejects that, and it then encoded at whatever rate came back.
// At the common 48kHz that tripled the PCM buffer, the WAV and the base64
// payload for no gain -- the speech model resamples to 16kHz anyway -- and
// pushed long dictations toward the webview's 128MB heap cap.
//
// Decimating on its own is not enough: linear interpolation is not a low-pass,
// so at the 3:1 ratio a 12kHz tone folded onto 4kHz at full amplitude, right on
// top of speech. A 3-tap moving average only took that to 0.33 while already
// costing 2dB at 6kHz. Everything above the output Nyquist has to be in the
// stopband of a real filter before the samples are thrown away.

/** Taps per unit of decimation ratio. 3:1 gives a 97-tap kernel. */
const FIR_TAPS_PER_RATIO = 32;

/**
 * Convolves with `kernel`, extending the signal anti-symmetrically past both
 * ends (`2*s[0] - s[n]`). Clamping or zero-padding would put a step at the
 * boundary and smear it back into the first output samples; reflecting through
 * the endpoint keeps a signal that starts at a zero crossing starting there.
 */
function convolveReflected(samples, kernel) {
  const len = samples.length;
  const taps = kernel.length;
  const pad = (taps - 1) >> 1;
  const out = new Float32Array(len);
  for (let i = 0; i < len; i += 1) {
    let acc = 0;
    for (let k = 0; k < taps; k += 1) {
      const idx = i + k - pad;
      let value;
      if (idx < 0) {
        value = 2 * samples[0] - samples[-idx];
      } else if (idx >= len) {
        value = 2 * samples[len - 1] - samples[2 * len - 2 - idx];
      } else {
        value = samples[idx];
      }
      acc += value * kernel[k];
    }
    out[i] = acc;
  }
  return out;
}

/**
 * Blackman-windowed sinc low-pass, normalised to unity gain at DC.
 * `normalizedCutoff` is the -6dB point as a fraction of the sample rate.
 */
export function designLowPassFir(normalizedCutoff, taps) {
  const kernel = new Float64Array(taps);
  const mid = (taps - 1) / 2;
  let sum = 0;
  for (let i = 0; i < taps; i += 1) {
    const n = i - mid;
    const sinc = n === 0
      ? 2 * normalizedCutoff
      : Math.sin(2 * Math.PI * normalizedCutoff * n) / (Math.PI * n);
    const window = 0.42
      - 0.5 * Math.cos((2 * Math.PI * i) / (taps - 1))
      + 0.08 * Math.cos((4 * Math.PI * i) / (taps - 1));
    kernel[i] = sinc * window;
    sum += kernel[i];
  }
  for (let i = 0; i < taps; i += 1) kernel[i] /= sum;
  return kernel;
}

function antiAliasForDecimation(samples, ratio) {
  const taps = Math.max(15, 2 * Math.round((FIR_TAPS_PER_RATIO * ratio) / 2) + 1);
  // A kernel longer than the signal has no support to work with; a buffer that
  // short carries no speech either.
  if (taps > samples.length) return samples;
  return convolveReflected(samples, designLowPassFir(0.5 / ratio, taps));
}

export function resampleTo(samples, fromRate, toRate) {
  if (!samples.length || fromRate === toRate || !fromRate || !toRate) return samples;
  const ratio = fromRate / toRate;
  // Upsampling needs no guard here -- interpolation invents no new frequencies.
  const source = ratio > 1 ? antiAliasForDecimation(samples, ratio) : samples;
  const frames = Math.max(1, Math.round(source.length / ratio));
  const out = new Float32Array(frames);
  for (let i = 0; i < frames; i += 1) {
    const pos = i * ratio;
    const left = Math.floor(pos);
    const right = Math.min(left + 1, source.length - 1);
    const t = pos - left;
    out[i] = source[left] * (1 - t) + source[right] * t;
  }
  return out;
}

/** Taps for an anti-alias kernel at a decimation ratio (3:1 -> 97 taps). */
export function firTapsFor(ratio) {
  return Math.max(15, 2 * Math.round((FIR_TAPS_PER_RATIO * ratio) / 2) + 1);
}

/** Above this many multiply-accumulates the FIR convolution yields to the
 * event loop instead of blocking the webview main thread. */
export const FIR_ASYNC_COST_LIMIT = 4_000_000;

/**
 * Exactly the same math as resampleTo, but the anti-alias convolution for a
 * decimation runs in ~2M-sample slices that yield to the event loop between
 * slices, so a multi-second FIR (the true 48 kHz fallback on a 5-minute take)
 * cannot freeze the widget's UI. Output is identical to the sync path.
 */
export async function resampleToAsync(samples, fromRate, toRate) {
  if (!samples.length || fromRate === toRate || !fromRate || !toRate) return samples;
  const ratio = fromRate / toRate;
  const yieldLoop = () => new Promise((r) => setTimeout(r, 0));
  if (ratio > 1) {
    const taps = firTapsFor(ratio);
    const kernel = designLowPassFir(0.5 / ratio, taps);
    const len = samples.length;
    const pad = (taps - 1) >> 1;
    const filtered = new Float32Array(len);
    const SLICE = 1 << 21; // ~2M samples per slice before yielding
    for (let start = 0; start < len; start += SLICE) {
      const end = Math.min(len, start + SLICE);
      for (let i = start; i < end; i += 1) {
        let acc = 0;
        for (let k = 0; k < taps; k += 1) {
          const idx = i + k - pad;
          let value;
          if (idx < 0) value = 2 * samples[0] - samples[-idx];
          else if (idx >= len) value = 2 * samples[len - 1] - samples[2 * len - 2 - idx];
          else value = samples[idx];
          acc += value * kernel[k];
        }
        filtered[i] = acc;
      }
      if (end < len) await yieldLoop();
    }
    const frames = Math.max(1, Math.round(filtered.length / ratio));
    const out = new Float32Array(frames);
    for (let i = 0; i < frames; i += 1) {
      const pos = i * ratio;
      const left = Math.floor(pos);
      const right = Math.min(left + 1, filtered.length - 1);
      const t = pos - left;
      out[i] = filtered[left] * (1 - t) + filtered[right] * t;
    }
    return out;
  }
  // Upsampling: same linear interpolation as the sync path, no guard needed.
  const frames = Math.max(1, Math.round(samples.length / ratio));
  const out = new Float32Array(frames);
  for (let i = 0; i < frames; i += 1) {
    const pos = i * ratio;
    const left = Math.floor(pos);
    const right = Math.min(left + 1, samples.length - 1);
    const t = pos - left;
    out[i] = samples[left] * (1 - t) + samples[right] * t;
  }
  return out;
}

function toPcm16(sample) {
  const clamped = Math.max(-1, Math.min(1, sample));
  return Math.round(clamped < 0 ? clamped * 0x8000 : clamped * 0x7fff);
}

export function encodeWavPcm16(samples, sampleRate) {
  const bytes = samples.length * 2;
  const buffer = new ArrayBuffer(44 + bytes);
  const view = new DataView(buffer);
  const ascii = (offset, text) => {
    for (let i = 0; i < text.length; i += 1) view.setUint8(offset + i, text.charCodeAt(i));
  };

  ascii(0, 'RIFF');
  view.setUint32(4, 36 + bytes, true);
  ascii(8, 'WAVE');
  ascii(12, 'fmt ');
  view.setUint32(16, 16, true);            // fmt chunk length
  view.setUint16(20, 1, true);             // uncompressed PCM
  view.setUint16(22, 1, true);             // mono
  view.setUint32(24, sampleRate, true);
  view.setUint32(28, sampleRate * 2, true); // byte rate = rate * blockAlign
  view.setUint16(32, 2, true);             // block align
  view.setUint16(34, 16, true);            // bits per sample
  ascii(36, 'data');
  view.setUint32(40, bytes, true);

  for (let i = 0; i < samples.length; i += 1) {
    view.setInt16(44 + i * 2, toPcm16(samples[i]), true);
  }
  return buffer;
}

/**
 * Joins 16 kHz Int16 frames (the stream tap's format) into one Float32 buffer
 * in [-1, 1], oldest first. Used to put the pre-roll in front of an upload take.
 */
export function int16FramesToFloat32(frames) {
  if (!frames || frames.length === 0) return new Float32Array(0);
  let total = 0;
  for (const f of frames) total += f.length;
  const out = new Float32Array(total);
  let offset = 0;
  for (const f of frames) {
    for (let i = 0; i < f.length; i += 1) out[offset + i] = f[i] / 0x8000;
    offset += f.length;
  }
  return out;
}

export function uint8ArrayToBase64(bytes, chunkSize = 8192) {
  let binary = '';
  const len = bytes.byteLength;
  for (let i = 0; i < len; i += chunkSize) {
    const chunk = bytes.subarray(i, Math.min(i + chunkSize, len));
    binary += String.fromCharCode.apply(null, chunk);
  }
  return btoa(binary);
}
