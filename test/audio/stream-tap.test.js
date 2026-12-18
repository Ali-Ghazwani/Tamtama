import { describe, it, expect, vi } from 'vitest';
import { createStreamBatcher, BATCH_FRAME_THRESHOLD, BATCH_TIME_THRESHOLD_MS } from '../../src/audio/stream-tap.js';

describe('stream-tap batcher', () => {
  it('accumulates frames and flushes when reaching the 6-frame threshold', () => {
    const batches = [];
    const batcher = createStreamBatcher({
      onBatch: (b) => batches.push(b),
      now: () => 1000,
    });

    const frame = new Int16Array(512);
    frame[0] = 1234;

    for (let i = 0; i < BATCH_FRAME_THRESHOLD - 1; i += 1) {
      const res = batcher.push(frame);
      expect(res).toBeNull();
      expect(batcher.pendingFrames).toBe(i + 1);
    }
    expect(batches.length).toBe(0);

    const flushed = batcher.push(frame);
    expect(flushed).toBeInstanceOf(Uint8Array);
    expect(flushed.length).toBe(6 * 512 * 2);
    expect(batches.length).toBe(1);
    expect(batcher.pendingFrames).toBe(0);
  });

  it('flushes when wall-time threshold (150 ms) is exceeded before 6 frames', () => {
    expect(BATCH_TIME_THRESHOLD_MS).toBe(150);
    let currentTime = 1000;
    const batches = [];
    const batcher = createStreamBatcher({
      onBatch: (b) => batches.push(b),
      now: () => currentTime,
    });

    const frame = new Int16Array(512);

    // Frame 1 at t=1000
    batcher.push(frame);
    expect(batcher.pendingFrames).toBe(1);

    // Frame 2 at t=1100 (elapsed 100 ms < 150 ms)
    currentTime = 1100;
    batcher.push(frame);
    expect(batcher.pendingFrames).toBe(2);
    expect(batches.length).toBe(0);

    // Frame 3 at t=1160 (elapsed 160 ms >= 150 ms) -> triggers flush
    currentTime = 1160;
    const flushed = batcher.push(frame);
    expect(flushed).not.toBeNull();
    expect(flushed.length).toBe(3 * 512 * 2);
    expect(batches.length).toBe(1);
    expect(batcher.pendingFrames).toBe(0);
  });

  it('flush() mid-take flushes pending frames immediately', () => {
    const batches = [];
    const batcher = createStreamBatcher({
      onBatch: (b) => batches.push(b),
      now: () => 1000,
    });

    const frame = new Int16Array(100);
    batcher.push(frame);
    batcher.push(frame);
    expect(batcher.pendingFrames).toBe(2);

    const flushed = batcher.flush();
    expect(flushed).not.toBeNull();
    expect(flushed.length).toBe(2 * 100 * 2);
    expect(batcher.pendingFrames).toBe(0);

    // Subsequent flush on empty returns null
    expect(batcher.flush()).toBeNull();
  });

  it('reset() clears pending frames without emitting', () => {
    const onBatch = vi.fn();
    const batcher = createStreamBatcher({
      onBatch,
      now: () => 1000,
    });

    const frame = new Int16Array(100);
    batcher.push(frame);
    batcher.push(frame);
    expect(batcher.pendingFrames).toBe(2);

    batcher.reset();
    expect(batcher.pendingFrames).toBe(0);
    expect(onBatch).not.toHaveBeenCalled();
    expect(batcher.flush()).toBeNull();
  });
});
