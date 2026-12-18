import { voiceFile } from '../voice/voice-source.js';
import { widgetFile } from '../widget/widget-source.js';
import { test, expect } from 'vitest';

test('stream tap binding awaits engine creation', () => {
  const src = voiceFile('stream.js');
  // F16-M5: the arming block (engine ensure + slot read + tap bind) now
  // precedes the connect IIFE, so the slice ends where the IIFE opens.
  const start = src.indexOf('export async function startStreamingTake');
  const end = src.indexOf('vs.streamStartPromise = (async', start);
  const arming = src.slice(start, end);
  const ensureIdx = arming.indexOf('await vs.ensureAudioEngine');
  const slotIdx = arming.indexOf('const engine = vs.getAudioEngine()');
  expect(ensureIdx).toBeGreaterThan(-1);
  expect(slotIdx).toBeGreaterThan(ensureIdx);
  const widget = widgetFile('voice-bridge.js');
  expect(widget).toContain('ensureAudioEngine: () => ensureAutoStopEngine()');
});
