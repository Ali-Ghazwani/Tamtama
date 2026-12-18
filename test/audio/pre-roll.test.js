import { describe, it, expect } from 'vitest';
import { createPreRoll, PRE_ROLL_MAX_MS } from '../../src/audio/pre-roll.js';

// The pre-roll keeps the last ~1.5 s of stream-tap frames so the words spoken
// between the press and the moment the take arms its audio path reach the
// provider. Each frame is 512 samples at 16 kHz = 32 ms; a frame's timestamp
// is when it arrived, i.e. the END of the audio it holds.

function frame(tag) {
  const f = new Int16Array(512);
  f[0] = tag;
  return f;
}

function fill(ring, fromMs, toMs, stepMs = 32) {
  for (let t = fromMs; t <= toMs; t += stepMs) ring.push(frame(t), t);
}

describe('pre-roll ring', () => {
  it('caps at 1.5 s by default', () => {
    expect(PRE_ROLL_MAX_MS).toBe(1500);
  });

  it('keeps only frames that end within the last maxMs', () => {
    const ring = createPreRoll({ maxMs: 1500 });
    fill(ring, 0, 3008);
    const tags = ring.drainSince(-Infinity).map((f) => f[0]);
    // Newest frame ends at 3008; anything ending before 3008 - 1500 = 1508 is gone.
    expect(tags[0]).toBeGreaterThanOrEqual(1508);
    expect(tags[0]).toBeLessThan(1508 + 32);
    expect(tags[tags.length - 1]).toBe(3008);
  });

  it('drainSince returns frames ending at or after the cut, oldest first', () => {
    const ring = createPreRoll({ maxMs: 1500 });
    fill(ring, 1000, 2400);
    const tags = ring.drainSince(2000).map((f) => f[0]);
    expect(tags).toEqual([2024, 2056, 2088, 2120, 2152, 2184, 2216, 2248, 2280, 2312, 2344, 2376]);
  });

  it('a frame ending exactly at the cut is included', () => {
    const ring = createPreRoll({ maxMs: 1500 });
    ring.push(frame(1), 1968);
    ring.push(frame(2), 2000);
    expect(ring.drainSince(2000).map((f) => f[0])).toEqual([2]);
  });

  it('a drain empties the ring', () => {
    const ring = createPreRoll({ maxMs: 1500 });
    fill(ring, 0, 640);
    expect(ring.drainSince(0).length).toBeGreaterThan(0);
    expect(ring.drainSince(-Infinity)).toEqual([]);
  });

  it('bounds the frame count even when a backlog lands with one timestamp', () => {
    // A buffered MessagePort flushes its whole backlog in one tick: every
    // frame gets the same arrival time. The ring must still hold no more
    // than maxMs of audio (1500 / 32 -> 47 frames), keeping the newest.
    const ring = createPreRoll({ maxMs: 1500 });
    for (let i = 0; i < 300; i += 1) ring.push(frame(i), 5000);
    const tags = ring.drainSince(-Infinity).map((f) => f[0]);
    expect(tags).toHaveLength(47);
    expect(tags[0]).toBe(253);
    expect(tags[46]).toBe(299);
  });

  it('ignores empty or missing frames', () => {
    const ring = createPreRoll({ maxMs: 1500 });
    ring.push(null, 10);
    ring.push(new Int16Array(0), 20);
    expect(ring.drainSince(-Infinity)).toEqual([]);
  });

  it('clear() drops everything', () => {
    const ring = createPreRoll({ maxMs: 1500 });
    fill(ring, 0, 320);
    ring.clear();
    expect(ring.drainSince(-Infinity)).toEqual([]);
  });
});
