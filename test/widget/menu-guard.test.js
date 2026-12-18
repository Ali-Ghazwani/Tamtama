import { readFileSync } from 'node:fs';
import { test, expect } from 'vitest';

// The panel's set-mode menu handler was dead code and is gone (8.4); the
// guard it carried now covers every re-populate the panel still does.
test('no re-populate in the panel wipes staged edits', () => {
  const src = readFileSync('src/panel/main.js', 'utf8');
  expect(src).not.toContain("action === 'set-mode'");
  // Every populateFormValues() call must sit on a guarded line; a bare call
  // must fail even though a guarded line also matches the bare substring
  // (F16-M verification: the old count-only check did not).
  const callLines = src
    .split('\n')
    .filter((line) => line.includes('populateFormValues();'));
  expect(callLines.length).toBeGreaterThan(0);
  for (const line of callLines) {
    expect(line).toContain('if (!hasUnsavedChanges()) populateFormValues();');
  }
});
