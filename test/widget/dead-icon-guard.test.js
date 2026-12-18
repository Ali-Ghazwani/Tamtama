import { test, expect } from 'vitest';
import { widgetFile, widgetFunction, widgetSource } from './widget-source.js';

const recording = widgetFile('recording.js');
const icon = widgetFile('icon.js');

test('the pill click toggles and never paints idle over a live take (F16-M4)', () => {
  expect(recording).toContain('async function handleRecordToggle(pressedAt)');
  const helper = recording.slice(
    recording.indexOf('async function handleRecordToggle(pressedAt)'),
    recording.indexOf('async function handleRecordToggle(pressedAt)') + 500,
  );
  expect(helper).toContain('if (isTakeInProgress())');
  const clickStart = icon.indexOf("circleBtn.addEventListener('click'");
  expect(clickStart).toBeGreaterThan(-1);
  const clickBody = icon.slice(clickStart, icon.indexOf('contextmenu', clickStart));
  expect(clickBody).toContain('await handleRecordToggle(pressedAt);');
  expect(clickBody).not.toContain('await requestStartRecording();');
  const fn = widgetFunction('recording.js', 'export async function requestStartRecording');
  expect(fn).toContain('if (isTakeInProgress()) return');
});

test('the drag threshold is the named 8px constant (F16-M4)', () => {
  expect(icon).toContain('const DRAG_START_THRESHOLD_PX = 8;');
  expect(icon).toContain('Math.hypot(dx, dy) > DRAG_START_THRESHOLD_PX');
  expect(widgetSource()).not.toMatch(/Math\.hypot\(dx,\s*dy\)\s*>\s*4/);
});
