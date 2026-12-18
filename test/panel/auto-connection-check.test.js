// 3.2: after a save the panel checks the saved settings on its own. A burst
// of saves runs one check, a pass is silent (pills only), a problem says so,
// and no key means no check result at all.
import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';

const DOM = `
  <span id="stt-conn-pill" class="pill muted"></span>
  <span id="text-conn-pill" class="pill muted"></span>
  <div id="toast-stack"></div>
`;

let result;
let calls;
let settings;

beforeEach(async () => {
  vi.resetModules();
  vi.useFakeTimers();
  calls = 0;
  document.body.innerHTML = DOM;
  globalThis.window = globalThis.window || {};
  window.__TAURI__ = {
    core: {
      invoke: async (cmd) => {
        if (cmd === 'auto_check_connection') {
          calls += 1;
          return result;
        }
        return null;
      },
    },
    event: { emit: async () => {}, listen: async () => () => {} },
  };
  const i18n = await import('../../src/i18n/index.js');
  i18n.setLocale('en');
  settings = await import('../../src/panel/views/settings.js');
});

afterEach(() => {
  vi.useRealTimers();
});

const toasts = () => [...document.querySelectorAll('#toast-stack .toast')];

async function settle() {
  await vi.advanceTimersByTimeAsync(settings.AUTO_CHECK_DELAY_MS);
}

describe('the automatic connection check after a save', () => {
  it('waits, then runs once for a burst of saves', async () => {
    result = { ok: true, sttOk: true, textOk: true, sttState: 'ok', textState: 'ok', errorCode: null, message: '' };
    settings.scheduleAutoConnectionCheck();
    settings.scheduleAutoConnectionCheck();
    await vi.advanceTimersByTimeAsync(settings.AUTO_CHECK_DELAY_MS - 1);
    expect(calls).toBe(0);
    settings.scheduleAutoConnectionCheck();
    await settle();
    expect(calls).toBe(1);
  });

  it('a pass turns the pills green without a toast', async () => {
    result = { ok: true, sttOk: true, textOk: true, sttState: 'ok', textState: 'ok', errorCode: null, message: '' };
    settings.scheduleAutoConnectionCheck();
    await settle();
    expect(document.getElementById('stt-conn-pill').className).toBe('pill ok');
    expect(document.getElementById('text-conn-pill').className).toBe('pill ok');
    expect(toasts()).toHaveLength(0);
  });

  it('a rejected key is red and announced', async () => {
    result = {
      ok: false,
      sttOk: false,
      textOk: false,
      sttState: 'rejected',
      textState: null,
      errorCode: 'key_rejected',
      message: 'STT: HTTP 401 (the API key was rejected)',
    };
    settings.scheduleAutoConnectionCheck();
    await settle();
    expect(document.getElementById('stt-conn-pill').className).toBe('pill rec');
    // The text service was never reached: its pill is left alone.
    expect(document.getElementById('text-conn-pill').className).toBe('pill muted');
    expect(toasts().map((t) => t.classList.contains('error'))).toEqual([true]);
  });

  it('an unverified key is orange', async () => {
    result = {
      ok: false,
      sttOk: false,
      textOk: false,
      sttState: 'unverified',
      textState: null,
      errorCode: 'not_verified',
      message: 'STT: HTTP 429 (the provider could not check the key)',
    };
    settings.scheduleAutoConnectionCheck();
    await settle();
    expect(document.getElementById('stt-conn-pill').className).toBe('pill warn');
    expect(toasts().map((t) => t.classList.contains('warning'))).toEqual([true]);
  });

  it('no key: nothing is painted or said', async () => {
    result = null;
    settings.scheduleAutoConnectionCheck();
    await settle();
    expect(calls).toBe(1);
    expect(document.getElementById('stt-conn-pill').className).toBe('pill muted');
    expect(toasts()).toHaveLength(0);
  });

  it('a failed IPC call stays quiet', async () => {
    window.__TAURI__.core.invoke = async () => {
      throw new Error('boom');
    };
    settings.scheduleAutoConnectionCheck();
    await settle();
    expect(toasts()).toHaveLength(0);
  });
});
