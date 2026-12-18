import { describe, it, expect, beforeEach, vi } from 'vitest';

// FS-306: bootWidget awaited waitForTauri() and ignored the boolean. With the
// bridge dead, every invoke and listen below was a no-op or a swallowed
// rejection -- the pill sat idle forever, silently. A dead bridge must paint
// the error badge and stop: nothing downstream can work without it.

const PANEL = `
  <div id="widget-root" class="w idle"></div>
  <div id="mic-ring"></div>
  <div id="widget-capsule"></div>
  <div id="widget-processing"></div>
  <div id="widget-done"></div>
  <div id="capsule-mic-btn"></div>
  <div id="capsule-cancel-btn"></div>
  <div id="proc-cancel-btn"></div>
  <div id="capsule-wave"></div>
  <div id="capsule-status"></div>
  <div id="timer-val"></div>
  <div id="widget-circle-btn"></div>
  <div id="widget-dock"></div>
  <button id="btn-mode-raw"></button><button id="btn-mode-rewrite"></button>
  <button id="btn-mode-tech"></button><button id="btn-mode-struct"></button>
  <button id="btn-open-settings"></button>
  <button id="btn-recorder-hotkey"></button><div id="voice-hotkey-display"></div>
`;

let configWarns;

beforeEach(() => {
  vi.resetModules();
  document.body.innerHTML = PANEL;
  globalThis.window = globalThis.window || {};
  delete window.__TAURI__;
  window.matchMedia =
    window.matchMedia ||
    (() => ({ matches: false, addListener() {}, removeListener() {} }));
  configWarns = vi
    .spyOn(console, 'warn')
    .mockImplementation(() => {})
    .mock.calls;
});

describe('the widget boot with a dead IPC bridge', () => {
  it('paints the error badge and never fetches the config', async () => {
    vi.useFakeTimers();
    try {
      await import('../../src/widget/widget.js');
      await vi.advanceTimersByTimeAsync(5_200);

      const status = document.getElementById('capsule-status');
      expect(status.textContent).toBe('Core is not available.');
      expect(status.className).toContain('err');
      expect(
        configWarns.some((args) => String(args[0]).includes('Could not load config')),
        'with a dead bridge the boot must not attempt the config fetch at all',
      ).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });
});
