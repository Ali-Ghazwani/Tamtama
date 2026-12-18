import { readFileSync } from 'node:fs';
import { describe, it, expect } from 'vitest';
import { DEFAULT_HOTKEY } from '../../src/core/defaults.js';

// What the panel shows before its script runs must match the real defaults.
const INDEX = readFileSync('src/index.html', 'utf8');

describe('control panel markup before the script runs', () => {
  it('shows the default shortcut, not the old Ctrl + Alt + Space', () => {
    const keys = DEFAULT_HOTKEY.split(' + ').map((k) => `<kbd>${k}</kbd>`).join('');
    for (const id of ['overview-hotkey-kbd', 'recent-empty-hotkey-kbd']) {
      expect(INDEX, id).toContain(`<span class="kbd" id="${id}">${keys}</span>`);
    }
    expect(INDEX).not.toContain('<kbd>Ctrl</kbd><kbd>Alt</kbd><kbd>Space</kbd>');
  });

  it('names the rail language buttons for screen readers', () => {
    expect(INDEX).toMatch(/id="btn-lang-ar"[^>]*lang="ar"[^>]*aria-label="العربية"/);
    expect(INDEX).toMatch(/id="btn-lang-en"[^>]*lang="en"[^>]*aria-label="EN, English"/);
  });
});
