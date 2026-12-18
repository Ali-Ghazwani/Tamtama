import { voiceSource } from './voice-source.js';
import { widgetFile } from '../widget/widget-source.js';
import { test, expect } from 'vitest';

test("the widget arms auto-stop from the take's real routing", () => {
  const voice = voiceSource();
  const widget = widgetFile('recording.js');
  expect(voice).toContain('lastTakeStreaming = providerIsStreaming;');
  expect(voice).toContain('export function lastTakeUsedStreaming()');
  const armStart = widget.indexOf("disarmAutoStop('streaming-take')");
  expect(armStart).toBeGreaterThan(-1);
  const armWindow = widget.slice(armStart - 200, armStart + 200);
  expect(armWindow).toContain('lastTakeUsedStreaming()');
});
