import { describe, it, expect } from 'vitest';
import { readFileSync, existsSync } from 'node:fs';
import {
  createAutoStopGate,
  clampAutoStopSeconds,
  NOISE_WINDOW_MS,
  NOISE_PERCENTILE,
  NOISE_MARGIN,
  SILENCE_ABSOLUTE_FLOOR,
  MIN_SPEECH_MS,
  FRAME_SAMPLES,
  FRAME_RATE,
  FRAME_MS,
  DEFAULT_AUTO_STOP_SECONDS,
  MIN_AUTO_STOP_SECONDS,
  MAX_AUTO_STOP_SECONDS,
} from '../../src/audio/auto-stop.js';

const WORKLET = readFileSync('src/assets/worklets/auto-stop-worklet.js', 'utf8');
const VITE_CONFIG = readFileSync('vite.config.js', 'utf8');

// The AudioWorklet is a real static file (CSP keeps script-src 'self', so a
// blob: module would be blocked in the packaged exe) copied verbatim into
// dist. Its sample-rate/frame constants are a silent, hard-to-debug mismatch
// waiting to happen, so pin them to auto-stop.js's exports here.
describe('auto-stop static contract', () => {
  it('registers the processor name auto-stop.js loads', () => {
    expect(WORKLET).toContain("registerProcessor('bp-auto-stop-recorder'");
    expect(readFileSync('src/audio/auto-stop.js', 'utf8')).toContain("'bp-auto-stop-recorder'");
  });

  it('worklet frame rate and length match auto-stop.js exactly', () => {
    expect(WORKLET).toContain(`const TARGET_RATE = ${FRAME_RATE};`);
    expect(WORKLET).toContain(`const FRAME = ${FRAME_SAMPLES};`);
  });

  it('vite copies the worklet directory into dist', () => {
    expect(VITE_CONFIG).toContain('tamtama-worklets');
    expect(VITE_CONFIG).toContain("'dist', 'assets', 'worklets'");
  });

  it('the worklet module exists under src/assets/worklets/', () => {
    expect(existsSync('src/assets/worklets/auto-stop-worklet.js')).toBe(true);
  });

  it('stream-tap worklet constants and registration match contract', () => {
    const streamTapWorklet = readFileSync('src/assets/worklets/stream-tap-worklet.js', 'utf8');
    expect(existsSync('src/assets/worklets/stream-tap-worklet.js')).toBe(true);
    expect(streamTapWorklet).toContain(`const TARGET_RATE = ${FRAME_RATE};`);
    expect(streamTapWorklet).toContain(`const FRAME = ${FRAME_SAMPLES};`);
    expect(streamTapWorklet).toContain("registerProcessor('bp-stream-tap'");
    expect(readFileSync('src/audio/auto-stop.js', 'utf8')).toContain("'bp-stream-tap'");
  });
});

describe('auto-stop worklet resampler keeps time', () => {
  /**
   * Loads the worklet with stubbed AudioWorklet globals and drives process()
   * directly. The per-frame floor(FRAME * ratio) consumption shed ~0.2 input
   * samples per output frame at 44.1 kHz, so the frame count ran ahead of
   * elapsed audio. The fractional cursor must emit exactly
   * floor(totalInput / (FRAME * ratio)) frames.
   */
  function loadProcessor(sampleRate) {
    const registered = {};
    const scope = {
      registerProcessor: (name, cls) => { registered[name] = cls; },
    };
    const AudioWorkletProcessor = class {};
    const run = new Function(
      'sampleRate',
      'registerProcessor',
      'AudioWorkletProcessor',
      readFileSync('src/assets/worklets/auto-stop-worklet.js', 'utf8'),
    );
    run(sampleRate, scope.registerProcessor, AudioWorkletProcessor);
    const Processor = registered['bp-auto-stop-recorder'];
    if (!Processor) throw new Error('worklet did not register its processor');
    const processor = new Processor();
    const frames = [];
    processor.port = { postMessage: (msg) => frames.push(msg.frame) };
    return { processor, frames };
  }

  it('emits exactly the elapsed-time frame count at 44.1 kHz (no floor drift)', () => {
    const RATE = 44100;
    const { processor, frames } = loadProcessor(RATE);

    // 706 chunks of 14112 samples = 9,963,072 input samples.
    // 512 * (44100/16000) = 1411.2 input samples per output frame ->
    // floor(9,963,072 / 1411.2) = 7060 frames exactly. The floor-consuming
    // version needed only 1411 samples per frame and produced 7061 -- one
    // frame of timing the audio never contained, growing with take length.
    const CHUNK = 14112;
    const CHUNKS = 706;
    const chunk = new Float32Array(CHUNK);
    for (let i = 0; i < CHUNK; i++) chunk[i] = Math.sin((2 * Math.PI * 440 * i) / RATE) * 0.3;
    for (let c = 0; c < CHUNKS; c++) {
      processor.process([[chunk]]);
    }

    const due = Math.floor((CHUNK * CHUNKS) / (512 * (RATE / 16000)));
    expect(due).toBe(7060);
    expect(frames.length).toBe(due);
    expect(frames.every((f) => f instanceof Int16Array && f.length === 512)).toBe(true);
  });

  it('keeps the frame count exact at a whole-ratio rate too (48 kHz)', () => {
    const RATE = 48000;
    const { processor, frames } = loadProcessor(RATE);
    const CHUNK = 1536; // exactly one 512*3 frame
    const chunk = new Float32Array(CHUNK);
    for (let c = 0; c < 100; c++) processor.process([[chunk]]);
    expect(frames.length).toBe(100);
  });
});

describe('silence auto-stop gate', () => {
  // Realistic speech envelope: three voiced frames + one syllable dip per
  // four. The dip (0.05) is what the adaptive floor locks onto as the room.
  const SPEECH_PATTERN = [0.35, 0.3, 0.05, 0.32];

  function say(gate, frames) {
    let last;
    for (let i = 0; i < frames; i++) last = gate.onFrame(SPEECH_PATTERN[i % 4]);
    return last;
  }

  function feed(gate, level, frames) {
    let last;
    for (let i = 0; i < frames; i++) last = gate.onFrame(level);
    return last;
  }

  it('exposes the framing and adaptive-threshold constants the plan pins', () => {
    expect(MIN_SPEECH_MS).toBe(400);
    expect(FRAME_SAMPLES).toBe(512);
    expect(FRAME_RATE).toBe(16000);
    expect(FRAME_MS).toBeCloseTo(32, 6);
    expect(DEFAULT_AUTO_STOP_SECONDS).toBe(5);
    expect(MIN_AUTO_STOP_SECONDS).toBe(3);
    expect(MAX_AUTO_STOP_SECONDS).toBe(600);
    expect(NOISE_WINDOW_MS).toBe(5000);
    expect(NOISE_PERCENTILE).toBe(0.1);
    expect(NOISE_MARGIN).toBe(1.6);
    expect(SILENCE_ABSOLUTE_FLOOR).toBe(0.004);
  });

  it('THE BUG: a constant ambient hum above any fixed threshold still auto-stops', () => {
    // The original gate used a fixed 0.03 speech threshold while the mic stream
    // is raw (noiseSuppression/autoGainControl off), so a fan/A/C hum sitting
    // at 0.06 RMS counted as speech on EVERY frame and the take never
    // auto-stopped. The adaptive floor must learn the hum itself: after
    // speech with syllable dips, 0.06 becomes the noise floor, the threshold
    // rises above it, and the take fires on schedule.
    const gate = createAutoStopGate();
    say(gate, 40); // ~1.3 s of speech, arms, and seeds the window with dips
    expect(gate.isArmed()).toBe(true);

    let result;
    for (let i = 0; i < 156; i++) {
      result = feed(gate, 0.06, 1);
      expect(result.fired).toBe(false);
    }
    result = feed(gate, 0.06, 1); // 157 * 32 = 5024 ms >= 5000
    expect(result).toEqual({ fired: true });
    expect(gate.state().noiseFloor).toBeCloseTo(0.06, 6);
  });

  it('a quiet room behaves exactly as before', () => {
    const gate = createAutoStopGate();
    say(gate, 40);
    let result;
    for (let i = 0; i < 156; i++) {
      result = feed(gate, 0.001, 1);
      expect(result.fired).toBe(false);
    }
    expect(feed(gate, 0.001, 1)).toEqual({ fired: true });
  });

  it('never arms and never fires on pure ambient noise', () => {
    const gate = createAutoStopGate();
    // 19 s of nothing but the room hum: no speech excursion above 1.6x the
    // floor, so no arming (and no auto-stop of a take with no speech).
    feed(gate, 0.06, 600);
    expect(gate.isArmed()).toBe(false);
    expect(gate.state().fired).toBe(false);
  });

  it('never fires while unarmed, no matter how long the silence', () => {
    const gate = createAutoStopGate();
    for (let i = 0; i < 400; i++) {
      expect(gate.onFrame(0.0)).toEqual({ fired: false });
    }
    expect(gate.isArmed()).toBe(false);
  });

  it('hesitant speech accumulates toward arming across pauses', () => {
    const gate = createAutoStopGate();
    say(gate, 8); // 6 voiced frames = 192 ms < 400 ms
    expect(gate.isArmed()).toBe(false);
    feed(gate, 0.001, 20); // a mid-sentence hesitation
    say(gate, 8); // +192 ms = 384 ms cumulative... plus dip handling
    say(gate, 4); // one more burst crosses 400 ms of cumulative speech
    expect(gate.isArmed()).toBe(true);
  });

  it('fires after ceil(5000/32) = 157 continuous quiet frames, not one earlier', () => {
    const gate = createAutoStopGate(); // default 5 s
    say(gate, 40);

    let result;
    for (let i = 0; i < 156; i++) {
      result = gate.onFrame(0.0);
      expect(result.fired).toBe(false);
    }
    result = gate.onFrame(0.0); // 157 * 32 = 5024 ms >= 5000
    expect(result).toEqual({ fired: true });
  });

  it('fires on the exact frame when the window divides evenly (3200 ms)', () => {
    const gate = createAutoStopGate({ autoStopMs: 3200 }); // 100 frames exactly
    say(gate, 40);
    let result;
    for (let i = 0; i < 99; i++) {
      result = gate.onFrame(0.0); // 99 * 32 = 3168 < 3200
      expect(result.fired).toBe(false);
    }
    result = gate.onFrame(0.0); // 100 * 32 = 3200 -> >= fires
    expect(result).toEqual({ fired: true });
  });

  it('a single voiced frame resets the whole silence run', () => {
    const gate = createAutoStopGate();
    say(gate, 40);
    feed(gate, 0.02, 50); // 1600 ms of quiet accumulating
    say(gate, 1); // speech resumes
    // The full 157-frame window must start over: 156 quiet frames are not enough.
    let result;
    for (let i = 0; i < 156; i++) {
      result = feed(gate, 0.02, 1);
      expect(result.fired).toBe(false);
    }
    result = feed(gate, 0.02, 1);
    expect(result.fired).toBe(true);
  });

  it('a louder room that gets noisier mid-take adapts and still fires', () => {
    // The fan kicks up a gear AFTER the lead-in: the hum rises from 0.05 to
    // 0.09. The sliding window must re-learn the new floor and the take must
    // still end (within the window's worth of extra time at worst).
    const gate = createAutoStopGate();
    feed(gate, 0.05, 40); // lead-in at the old level
    say(gate, 40); // speech
    let fired = false;
    for (let i = 0; i < 157 + 157 && !fired; i++) {
      fired = feed(gate, 0.09, 1).fired;
    }
    expect(fired).toBe(true);
  });

  it('is one-shot: after firing, no frame fires again until reset()', () => {
    const gate = createAutoStopGate({ autoStopMs: 3200 });
    say(gate, 40);
    feed(gate, 0.0, 100);
    expect(gate.onFrame(0.0)).toEqual({ fired: false });
    expect(gate.onFrame(0.35)).toEqual({ fired: false });
    feed(gate, 0.0, 200);
    expect(gate.isArmed()).toBe(false);

    // reset() restores a fresh take: the old window cannot leak into it.
    gate.reset();
    expect(gate.state().windowFill).toBe(0);
    // A fresh take of pure hum after reset never arms (window was cleared).
    feed(gate, 0.06, 200);
    expect(gate.isArmed()).toBe(false);
    // And a fresh spoken take still fires.
    say(gate, 40);
    let fired = false;
    for (let i = 0; i < 100; i++) fired = feed(gate, 0.0, 1).fired || fired;
    expect(fired).toBe(true);
  });

  it('reset clears an armed gate back to unarmed', () => {
    const gate = createAutoStopGate();
    say(gate, 40);
    gate.reset();
    for (let i = 0; i < 400; i++) {
      expect(gate.onFrame(0.0)).toEqual({ fired: false });
    }
  });

  it('a perfectly uniform tone never arms (documented limit)', () => {
    const gate = createAutoStopGate();
    feed(gate, 0.5, 400);
    expect(gate.isArmed()).toBe(false);
    expect(gate.state().fired).toBe(false);
  });
});

describe('clampAutoStopSeconds', () => {
  it.each([
    [undefined, 5],
    [null, 5],
    ['abc', 5],
    [0, 5],
    [-4, 5],
    [2, 3],
    [2.9, 3],
    [3, 3],
    [7.9, 7],
    [30, 30],
    [600, 600],
    [900, 600],
  ])('clamps %s to %s seconds', (input, expected) => {
    expect(clampAutoStopSeconds(input)).toBe(expected);
  });

  it('accepts numeric strings from the settings input', () => {
    expect(clampAutoStopSeconds('8')).toBe(8);
    expect(clampAutoStopSeconds('900')).toBe(600);
    expect(clampAutoStopSeconds('')).toBe(5);
  });
});
