/**
 * Batcher for streaming audio frames.
 *
 * Collects Int16Array frames from the AudioWorklet stream tap, and flushes
 * concatenated bytes (Uint8Array) when either:
 * - >= 6 frames have accumulated (~192 ms at 512 samples @ 16 kHz), OR
 * - >= 150 ms wall time has passed since the first frame in the current batch.
 */

export const BATCH_FRAME_THRESHOLD = 6;
export const BATCH_TIME_THRESHOLD_MS = 150;

export function createStreamBatcher({ onBatch, now = () => Date.now() }) {
  let frames = [];
  let firstFrameTime = null;

  function flush() {
    if (frames.length === 0) return null;
    let totalSamples = 0;
    for (const f of frames) {
      totalSamples += f.length;
    }

    const bytes = new Uint8Array(totalSamples * 2);
    let offset = 0;
    for (const f of frames) {
      const byteView = new Uint8Array(f.buffer, f.byteOffset, f.byteLength);
      bytes.set(byteView, offset);
      offset += f.byteLength;
    }

    frames = [];
    firstFrameTime = null;

    if (onBatch) {
      onBatch(bytes);
    }
    return bytes;
  }

  function push(frame) {
    if (!frame || frame.length === 0) return null;
    const currentTime = now();
    if (frames.length === 0) {
      firstFrameTime = currentTime;
    }
    frames.push(frame);

    const elapsed = currentTime - (firstFrameTime ?? currentTime);
    if (frames.length >= BATCH_FRAME_THRESHOLD || elapsed >= BATCH_TIME_THRESHOLD_MS) {
      return flush();
    }
    return null;
  }

  function reset() {
    frames = [];
    firstFrameTime = null;
  }

  return {
    push,
    flush,
    reset,
    get pendingFrames() {
      return frames.length;
    },
  };
}
