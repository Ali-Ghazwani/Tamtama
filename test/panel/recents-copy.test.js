import { describe, it, expect, beforeEach } from 'vitest';

// The Recents copy button said nothing either way, and when both the native
// write and the browser fallback failed it left an unhandled rejection. Every
// copy in the app now goes through one helper and says how it went.

const TAKES = [{ id: 'r1', text: 'hello there', transcript: 'hello there', mode: 'raw', timestamp: '10:00' }];

describe('copying a recent take', () => {
  let recents;
  let nativeFails;
  let browserFails;
  let written;

  beforeEach(async () => {
    const { vi } = await import('vitest');
    vi.resetModules();
    document.body.innerHTML = '<div id="recent-empty"></div><div id="recent-list"></div><div id="toast-stack"></div>';
    nativeFails = false;
    browserFails = false;
    written = [];
    window.__TAURI__ = {
      core: {
        invoke: async (cmd, args) => {
          if (cmd === 'write_clipboard') {
            if (nativeFails) throw new Error('clipboard busy');
            written.push(args.text);
          }
          return null;
        },
      },
      event: { emit: async () => {}, listen: async () => () => {} },
    };
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: {
        writeText: async (text) => {
          if (browserFails) throw new Error('denied');
          written.push(text);
        },
      },
    });
    const i18n = await import('../../src/i18n/index.js');
    i18n.setLocale('en');
    recents = await import('../../src/panel/recents.js');
    recents.applyRecentsFromConfig({ recents: TAKES });
  });

  const tick = () => new Promise((r) => setTimeout(r, 0));
  const copy = () => document.querySelector('#recent-list .btn-copy-recent').click();
  const toasts = () => [...document.querySelectorAll('#toast-stack .toast')];
  const kinds = () => toasts().map((n) => ['success', 'error', 'info'].find((v) => n.classList.contains(v)));

  it('copies and says so', async () => {
    copy();
    await tick();
    expect(written).toEqual(['hello there']);
    expect(kinds()).toEqual(['success']);
    expect(toasts()[0].textContent).toContain('Copied');
  });

  // R-37: no browser-clipboard fallback (no Win+V exclusion, no sanitizer).
  it('reports a failed native write instead of falling back to the browser clipboard', async () => {
    nativeFails = true;
    copy();
    await tick();
    expect(written).toEqual([]);
    expect(kinds()).toEqual(['error']);
  });

  it('reports a copy that failed both ways instead of throwing', async () => {
    nativeFails = true;
    browserFails = true;
    const unhandled = [];
    const onUnhandled = (e) => unhandled.push(e);
    process.on('unhandledRejection', onUnhandled);
    copy();
    await tick();
    await tick();
    process.off('unhandledRejection', onUnhandled);
    expect(unhandled).toHaveLength(0);
    expect(kinds()).toEqual(['error']);
    expect(toasts()[0].textContent).toContain('Could not copy');
  });
});
