import { describe, it, expect } from 'vitest';
import { isSameHotkey } from '../../src/core/hotkey-rules.js';

describe('isSameHotkey (feature C)', () => {
  it('ignores order, case and spacing', () => {
    expect(isSameHotkey('Win + Alt + Space', 'alt+win+space')).toBe(true);
    expect(isSameHotkey('Ctrl + Alt + K', 'Ctrl + Alt + J')).toBe(false);
  });

  it('an empty shortcut matches nothing', () => {
    expect(isSameHotkey('', '')).toBe(false);
    expect(isSameHotkey(undefined, 'Ctrl + K')).toBe(false);
  });
});
