import { describe, it, expect, afterEach } from 'vitest';
import { waitForTauri } from '../../src/core/api.js';

// F7-01b: Tauri injects window.__TAURI__ via an init script, and a page module
// can win that race on a cold webview (tauri-apps/tauri#1142 class). The
// widget's boot waits on this helper so a lost race can't silently boot with
// an empty config store.
describe('waitForTauri bridges the injection race', () => {
  afterEach(() => {
    delete window.__TAURI__;
  });

  it('resolves true immediately when the bridge is already present', async () => {
    window.__TAURI__ = { core: { invoke: () => {} }, event: { listen: () => {} } };
    await expect(waitForTauri(1000)).resolves.toBe(true);
  });

  it('resolves false after the timeout when the bridge never arrives', async () => {
    delete window.__TAURI__;
    const started = Date.now();
    await expect(waitForTauri(80, 10)).resolves.toBe(false);
    expect(Date.now() - started).toBeGreaterThanOrEqual(75);
  });

  it('resolves true when the bridge lands mid-wait', async () => {
    delete window.__TAURI__;
    setTimeout(() => {
      window.__TAURI__ = { core: { invoke: () => {} }, event: { listen: () => {} } };
    }, 30);
    await expect(waitForTauri(2000, 10)).resolves.toBe(true);
  });

  it('reports false when only invoke arrived without the event API', async () => {
    delete window.__TAURI__;
    window.__TAURI__ = { core: { invoke: () => {} } };
    await expect(waitForTauri(80, 10)).resolves.toBe(false);
  });
});
