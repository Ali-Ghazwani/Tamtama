import { describe, it, expect } from 'vitest';
import { isReservedHotkey } from '../../src/core/hotkey-rules.js';
import { readModuleSource } from '../helpers/source.js';

describe('reserved global hotkeys', () => {
  it('refuses the system shortcuts and nothing else', () => {
    for (const combo of ['Ctrl + C', 'Ctrl + V', 'Ctrl + X', 'Ctrl + Z', 'Ctrl + A', 'Ctrl + S', 'Alt + F4', 'Alt + Tab', 'ctrl+c']) {
      expect(isReservedHotkey(combo), combo).toBe(true);
    }
    for (const combo of ['Ctrl + Alt + Space', 'Ctrl + Alt + C', 'Ctrl + Shift + V', 'Alt + C', 'Ctrl + F4', 'Win + C', '']) {
      expect(isReservedHotkey(combo), combo).toBe(false);
    }
  });

  it('the recorder checks the list before it accepts a combination', () => {
    const src = readModuleSource('src/panel/views/settings.js');
    const check = src.indexOf('isReservedHotkey(combo)');
    expect(check).toBeGreaterThan(-1);
    expect(check).toBeLessThan(src.indexOf('recordedCombo = combo;'));
  });
});
