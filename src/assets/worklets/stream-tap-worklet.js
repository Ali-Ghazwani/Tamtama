// AudioWorklet recorder for the real-time streaming audio tap (src/audio/stream-tap.js).
//
// Shipped as a real static file rather than a Blob URL because the app CSP
// keeps script-src 'self' -- a blob: worklet module would be blocked in the
// packaged exe. Vite copies this directory verbatim into dist/assets/worklets/
// (see the tamtama-worklets plugin in vite.config.js), and auto-stop.js loads
// it with audioWorklet.addModule(new URL(..., baseURI)).
//
// These two numbers MUST match FRAME_RATE / FRAME_SAMPLES in auto-stop.js;
// test/audio/auto-stop-gate.test.js pins that contract.
const TARGET_RATE = 16000;
const FRAME = 512;

// Anti-alias kernel, mirrored from src/audio/wav.js (designLowPassFir /
// firTapsFor) because a worklet module cannot import from the app bundle.
// test/audio/stream-tap-antialias.test.js pins the two designs equal. Plain
// linear interpolation folded everything above 8 kHz back into the speech
// band, right on top of fricatives (س ش ص ث ف).
const FIR_TAPS_PER_RATIO = 32;

function firTapsFor(ratio) {
  return Math.max(15, 2 * Math.round((FIR_TAPS_PER_RATIO * ratio) / 2) + 1);
}

function designLowPassFir(normalizedCutoff, taps) {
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

function toInt16(f) {
  const s = Math.max(-1, Math.min(1, f));
  return s < 0 ? s * 0x8000 : s * 0x7fff;
}

class StreamTapRecorderProcessor extends AudioWorkletProcessor {
  constructor() {
    super();
    this.ratio = sampleRate / TARGET_RATE;
    // Upsampling invents no new frequencies; only decimation needs the guard.
    this.kernel = this.ratio > 1
      ? designLowPassFir(0.5 / this.ratio, firTapsFor(this.ratio))
      : new Float64Array([1]);
    this.mid = (this.kernel.length - 1) / 2;
    // `mid` samples of silent history so the first output has a full window;
    // `pos` is the fractional input index of the next output sample.
    // F-76: one buffer for the life of the processor; `len` is how much of it
    // holds samples. process() runs ~375 times a second and no longer
    // allocates a concatenation and a slice each time.
    this.buf = new Float32Array(Math.ceil((FRAME + 2) * this.ratio) + 2 * this.mid + 1024);
    this.len = this.mid;
    this.pos = this.mid;
  }

  // Low-passed input at integer index i (needs i - mid .. i + mid in buf).
  filtered(i) {
    const { buf, kernel, mid } = this;
    let acc = 0;
    for (let k = 0; k < kernel.length; k += 1) acc += kernel[k] * buf[i - mid + k];
    return acc;
  }

  process(inputs) {
    const input = inputs[0] && inputs[0][0];
    if (!input) return true;

    // Carry the unconsumed tail (plus the kernel's history) across render
    // quanta so the filter and the frames stay continuous.
    if (this.len + input.length > this.buf.length) {
      const grown = new Float32Array((this.len + input.length) * 2);
      grown.set(this.buf.subarray(0, this.len));
      this.buf = grown;
    }
    this.buf.set(input, this.len);
    this.len += input.length;

    const { ratio, mid } = this;
    // A frame is ready once its last output's right neighbour has its full
    // look-ahead window in the buffer.
    while (Math.floor(this.pos + (FRAME - 1) * ratio) + 1 + mid < this.len) {
      const frame = new Int16Array(FRAME);
      for (let i = 0; i < FRAME; i += 1) {
        const p = this.pos + i * ratio;
        const i0 = Math.floor(p);
        const frac = p - i0;
        const a = this.filtered(i0);
        const v = frac === 0 ? a : a * (1 - frac) + this.filtered(i0 + 1) * frac;
        frame[i] = toInt16(v);
      }
      this.pos += FRAME * ratio;
      this.port.postMessage({ frame }, [frame.buffer]);
    }

    const cut = Math.max(0, Math.floor(this.pos) - mid);
    if (cut > 0) {
      this.buf.copyWithin(0, cut, this.len);
      this.len -= cut;
      this.pos -= cut;
    }
    return true;
  }
}

registerProcessor('bp-stream-tap', StreamTapRecorderProcessor);
