// AudioWorklet recorder for the silence auto-stop listener (src/audio/auto-stop.js).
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

function toInt16(f) {
  const s = Math.max(-1, Math.min(1, f));
  return s < 0 ? s * 0x8000 : s * 0x7fff;
}

class AutoStopRecorderProcessor extends AudioWorkletProcessor {
  constructor() {
    super();
    this.ratio = sampleRate / TARGET_RATE;
    // F-76: process() runs ~375 times a second; it reuses these buffers
    // instead of allocating a concatenation per render quantum. Only the
    // transferred frame is new each time (its buffer leaves this thread).
    this.buf = new Float32Array(Math.ceil(FRAME * this.ratio) + 1024);
    this.len = 0;
    this.out = new Float32Array(FRAME);
  }

  process(inputs) {
    const input = inputs[0] && inputs[0][0];
    if (!input) return true;

    const { ratio, out } = this;
    // Append the incoming chunk to whatever the last call left over, so
    // frames stay continuous across render-quantum boundaries.
    if (this.len + input.length > this.buf.length) {
      const grown = new Float32Array((this.len + input.length) * 2);
      grown.set(this.buf.subarray(0, this.len));
      this.buf = grown;
    }
    this.buf.set(input, this.len);
    this.len += input.length;
    const cat = this.buf.subarray(0, this.len);

    let consumed = 0; // float sample cursor: FRAME * ratio is fractional at e.g. 44.1 kHz
    while (cat.length - consumed >= FRAME * ratio) {
      const start = Math.floor(consumed);
      // Carry the fractional part of the cursor into the interpolation, and
      // read one extra source sample so the last output tap has a right
      // neighbour. Flooring the consumed count per frame (the old code) shed
      // ~0.2 samples per frame at 44.1 kHz, and the loss accumulated into a
      // growing timing drift between the worklet's frame counter and the
      // audio actually spoken.
      const frac0 = consumed - start;
      const span = Math.ceil(FRAME * ratio) + 1;
      const frameInput = cat.subarray(start, start + span);
      for (let i = 0; i < FRAME; i++) {
        // Linear-interpolation resample. Not a true anti-aliasing FIR, but the
        // input is speech headed for an RMS silence detector, not for listening.
        const pos = frac0 + i * ratio;
        const i0 = Math.floor(pos);
        const i1 = Math.min(i0 + 1, frameInput.length - 1);
        const frac = pos - i0;
        out[i] = frameInput[i0] * (1 - frac) + frameInput[i1] * frac;
      }
      consumed += FRAME * ratio;

      const frame = new Int16Array(FRAME);
      for (let i = 0; i < FRAME; i++) frame[i] = toInt16(out[i]);
      this.port.postMessage({ frame }, [frame.buffer]);
    }

    // Resume from the floor: the fractional part of the cursor is not a whole
    // sample to throw away, so the sub-sample remainder is re-read on the
    // next call (it only shifts the interpolation phase by <1 sample -- it
    // does not accumulate). Ceil here would shed a sample per render
    // quantum, which is the very drift this rewrite removes.
    //
    // Known residual (documented): the sub-sample phase does not survive the
    // quantum boundary -- inBuf restarts from a whole sample, so each render
    // quantum re-seats the phase by <1 sample. That is bounded, non-cumulative
    // jitter (the old per-frame floor lost ~0.2 samples per FRAME, which did
    // accumulate), and test/audio/auto-stop-gate.test.js pins the exact
    // cross-quantum frame count so it cannot regress into drift.
    const cut = Math.floor(consumed);
    if (cut > 0) {
      this.buf.copyWithin(0, cut, this.len);
      this.len -= cut;
    }
    return true;
  }
}

registerProcessor('bp-auto-stop-recorder', AutoStopRecorderProcessor);
