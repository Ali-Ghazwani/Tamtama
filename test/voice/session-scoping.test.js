import { readFileSync } from 'node:fs';
import { voiceSource } from './voice-source.js';
import { test, expect } from 'vitest';

test('cancel and finish carry the session id', () => {
  const api = readFileSync('src/core/api.js', 'utf8');
  const voice = voiceSource();
  expect(api).toContain('sessionId');
  expect(voice).toContain("includes('A stream is already active')");
  expect(voice).toContain('api.sttStreamCancel?.(vs.activeStreamId)');
  // F16-M2: the finish path captures THIS take's id before the await and sends
  // the captured id, so a newer take claiming the slot cannot change what this
  // take finishes (and the finally clears only its own).
  expect(voice).toContain('const finishedSessionId = vs.activeStreamId;');
  expect(voice).toContain('sessionId: finishedSessionId');
});
