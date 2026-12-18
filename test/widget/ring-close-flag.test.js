import { test, expect } from 'vitest';
import { widgetFile } from './widget-source.js';

test('blur does not persist the displaced ring origin during ring close', () => {
  expect(widgetFile('view.js')).toContain('ws.ringClosePending = closingRing && !immediate;');
  expect(widgetFile('listeners.js')).toContain('if (!ws.ringClosePending) saveCurrentPosition();');
});
