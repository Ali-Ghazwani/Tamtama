import { describe, it, expect, beforeEach, vi } from 'vitest';

// R-37: when the native write failed, the browser clipboard took the raw
// text with no sanitizer and no Win+V history exclusion, and the caller
// reported success. The native command is now the only writer; a failure is
// reported as one.
describe('writeClipboardText (R-37)', () => {
  let browserWrite;

  beforeEach(() => {
    vi.resetModules();
    browserWrite = vi.fn(async () => {});
    Object.defineProperty(globalThis.navigator, 'clipboard', {
      value: { writeText: browserWrite },
      configurable: true,
    });
  });

  it('reports a failed native write instead of falling back to the browser clipboard', async () => {
    window.__TAURI__ = {
      core: { invoke: async () => { throw new Error('denied'); } },
      event: { listen: async () => () => {}, emit: async () => {} },
    };
    const { writeClipboardText } = await import('../../src/core/clipboard.js');
    expect(await writeClipboardText('secret text')).toBe(false);
    expect(browserWrite).not.toHaveBeenCalled();
  });

  it('writes through the native command', async () => {
    const calls = [];
    window.__TAURI__ = {
      core: { invoke: async (cmd, args) => { calls.push({ cmd, args }); return null; } },
      event: { listen: async () => () => {}, emit: async () => {} },
    };
    const { writeClipboardText } = await import('../../src/core/clipboard.js');
    expect(await writeClipboardText('hello')).toBe(true);
    expect(calls.map((c) => c.cmd)).toEqual(['write_clipboard']);
  });
});
