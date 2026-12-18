// R-32: a take longer than the 4000-character Recents cap was saved cut with
// no sign of it. The kept text now ends with an ellipsis and the row says so.
import { describe, it, expect, beforeEach, vi } from 'vitest';

const DOM = '<div id="recent-empty"></div><div id="recent-list"></div><div id="toast-stack"></div>';

describe('a cut take in Recents', () => {
  let recents;

  beforeEach(async () => {
    vi.resetModules();
    document.body.innerHTML = DOM;
    window.__TAURI__ = {
      core: { invoke: async () => null },
      event: { emit: async () => {}, listen: async () => () => {} },
    };
    const i18n = await import('../../src/i18n/index.js');
    i18n.setLocale('en');
    recents = await import('../../src/panel/recents.js');
  });

  const rows = () => [...document.querySelectorAll('#recent-list .r-item')];

  it('a long take ends with an ellipsis and its row says it was cut', () => {
    const long = 'ب'.repeat(5000);
    recents.applyRecentsFromConfig({
      recents: [
        { id: 'long', text: long, transcript: long, mode: 'raw', timestamp: '10:00' },
        { id: 'short', text: 'hi', transcript: 'hi', mode: 'raw', timestamp: '09:00' },
      ],
    });
    const [cut, whole] = rows();
    const text = cut.querySelector('.r-txt').textContent;
    expect([...text]).toHaveLength(4000);
    expect(text.endsWith('\u2026')).toBe(true);
    expect(cut.querySelector('.r-cut')?.textContent).toBe('Only the first 4,000 characters were kept');
    expect(whole.querySelector('.r-cut')).toBeNull();
  });

  it('a take Rust already marked keeps its mark', () => {
    recents.applyRecentsFromConfig({
      recents: [{ id: 'm', text: 'x\u2026', transcript: 'x', mode: 'raw', timestamp: '10:00', truncated: true }],
    });
    expect(rows()[0].querySelector('.r-cut')).not.toBeNull();
  });
});
