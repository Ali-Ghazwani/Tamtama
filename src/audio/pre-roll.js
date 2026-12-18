/**
 * Pre-roll ring for the streaming tap.
 *
 * The stream-tap worklet runs for the window's lifetime, but a take only
 * starts forwarding frames once its audio path is armed — after the press
 * event, the click (which fires on mouse-UP) and the engine bind. Words
 * spoken in that window used to be thrown away. The ring keeps the newest
 * `maxMs` of frames so the take can open with the audio from just before the
 * press.
 *
 * Timestamps are arrival times, i.e. the END of the audio a frame holds.
 */

export const PRE_ROLL_MAX_MS = 1500;
/** One stream-tap frame: 512 samples at 16 kHz. */
const PRE_ROLL_FRAME_MS = 32;

export function createPreRoll({ maxMs = PRE_ROLL_MAX_MS, frameMs = PRE_ROLL_FRAME_MS } = {}) {
  // A buffered MessagePort can flush a whole backlog with one timestamp, so
  // the time bound alone cannot cap memory or audio length.
  const maxFrames = Math.ceil(maxMs / frameMs);
  let entries = [];

  function push(frame, ts) {
    if (!frame || frame.length === 0) return;
    entries.push({ frame, ts });
    const oldest = ts - maxMs;
    let drop = Math.max(0, entries.length - maxFrames);
    while (drop < entries.length && entries[drop].ts < oldest) drop += 1;
    if (drop > 0) entries = entries.slice(drop);
  }

  function drainSince(since) {
    const out = entries.filter((e) => e.ts >= since).map((e) => e.frame);
    entries = [];
    return out;
  }

  function clear() {
    entries = [];
  }

  return { push, drainSince, clear };
}
