// L14: getUserMedia gets a deadline, and a stream that arrives late is
// stopped rather than leaked.
import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { getUserMediaWithin } from '../../src/audio/mic-access.js';

let resolveGum;
let rejectGum;

beforeEach(() => {
  vi.useFakeTimers();
  navigator.mediaDevices = {
    getUserMedia: () => new Promise((res, rej) => { resolveGum = res; rejectGum = rej; }),
  };
});

afterEach(() => {
  vi.useRealTimers();
});

const fakeStream = () => {
  const track = { stop: vi.fn() };
  return { track, stream: { getTracks: () => [track] } };
};

describe('getUserMediaWithin', () => {
  it('passes a prompt answer through', async () => {
    const { stream } = fakeStream();
    const p = getUserMediaWithin({ audio: true }, 'late', 1000);
    resolveGum(stream);
    await expect(p).resolves.toBe(stream);
  });

  it('passes a refusal through', async () => {
    const p = getUserMediaWithin({ audio: true }, 'late', 1000);
    const err = Object.assign(new Error('no'), { name: 'NotAllowedError' });
    rejectGum(err);
    await expect(p).rejects.toBe(err);
  });

  it('gives up at the deadline and stops a stream that arrives after it', async () => {
    const { stream, track } = fakeStream();
    const p = getUserMediaWithin({ audio: true }, 'The microphone did not respond in time.', 1000);
    const outcome = expect(p).rejects.toMatchObject({ name: 'TimeoutError', message: 'The microphone did not respond in time.' });
    await vi.advanceTimersByTimeAsync(1000);
    await outcome;
    resolveGum(stream);
    await vi.advanceTimersByTimeAsync(0);
    expect(track.stop).toHaveBeenCalledTimes(1);
  });
});
