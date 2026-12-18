import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';
import { voiceSource } from '../voice/voice-source.js';
import { widgetSource } from '../widget/widget-source.js';
import { isAutoPasteEnabled } from '../../src/core/defaults.js';

// F-75: one reader of general.autoPaste for every window. The widget used to
// read "=== true", so a config without the field was on in the panel and in
// delivery but off on the pill.
describe('auto-paste has one reader', () => {
  it('treats a missing field as on and only false as off', () => {
    expect(isAutoPasteEnabled(undefined)).toBe(true);
    expect(isAutoPasteEnabled({})).toBe(true);
    expect(isAutoPasteEnabled({ autoPaste: true })).toBe(true);
    expect(isAutoPasteEnabled({ autoPaste: false })).toBe(false);
  });

  it('is the only way the renderer reads the flag', () => {
    const sources = {
      'src/voice/*.js': voiceSource(),
      'src/widget/*.js': widgetSource(),
      'src/panel/views/settings.js': readFileSync('src/panel/views/settings.js', 'utf8'),
    };
    for (const [file, src] of Object.entries(sources)) {
      expect(src, file).not.toMatch(/\.autoPaste\s*[!=]==/);
      expect(src, file).toMatch(/isAutoPasteEnabled/);
    }
  });
});
