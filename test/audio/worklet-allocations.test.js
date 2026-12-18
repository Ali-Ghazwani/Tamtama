import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';

// F-76: process() runs about 375 times a second on the audio render thread.
// After construction it allocates only the Int16Array frame it transfers,
// never a Float32Array per render quantum.

function load(file, name, sampleRate, counter) {
  const registered = {};
  const Counted = new Proxy(Float32Array, {
    construct(target, args) {
      counter.count += 1;
      return new target(...args);
    },
  });
  const run = new Function(
    'sampleRate',
    'registerProcessor',
    'AudioWorkletProcessor',
    'Float32Array',
    readFileSync(file, 'utf8'),
  );
  run(sampleRate, (n, cls) => { registered[n] = cls; }, class { constructor() { this.port = { postMessage() {} }; } }, Counted);
  return registered[name];
}

describe('the worklets reuse their buffers', () => {
  for (const [file, name] of [
    ['src/assets/worklets/auto-stop-worklet.js', 'bp-auto-stop-recorder'],
    ['src/assets/worklets/stream-tap-worklet.js', 'bp-stream-tap'],
  ]) {
    for (const rate of [16000, 44100, 48000]) {
      it(`${name} at ${rate} Hz allocates no Float32Array per quantum`, () => {
        const counter = { count: 0 };
        const Processor = load(file, name, rate, counter);
        const proc = new Processor();
        let frames = 0;
        proc.port = { postMessage: () => { frames += 1; } };
        const quantum = new Float32Array(128).fill(0.25);
        const afterSetup = counter.count;
        for (let i = 0; i < 2000; i += 1) proc.process([[quantum]]);
        expect(counter.count - afterSetup).toBe(0);
        expect(frames).toBeGreaterThan(0);
      });
    }
  }
});
