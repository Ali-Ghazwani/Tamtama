// R-14: "Test connection" showed a green toast when both services failed,
// and a green one when one of two failed. The toast and the pills now follow
// the backend's verdict: red for a failure, orange when nothing could be
// checked (a rate limit, a timeout, a 5xx), green only when all passed.
import { describe, it, expect, beforeEach, vi } from 'vitest';

const DOM = `
  <button id="btn-test-connections"></button>
  <div id="test-connections-status"></div>
  <span id="stt-conn-pill"></span>
  <span id="text-conn-pill"></span>
  <button id="btn-test-stt"></button>
  <div id="test-stt-status"></div>
  <button id="btn-test-text"></button>
  <div id="test-text-status"></div>
  <div id="toast-stack"></div>
`;

let result;

beforeEach(async () => {
  vi.resetModules();
  document.body.innerHTML = DOM;
  globalThis.window = globalThis.window || {};
  window.__TAURI__ = {
    core: {
      invoke: async (cmd) => {
        if (cmd === 'test_connection' || cmd === 'test_service_connection') return result;
        if (cmd === 'get_config') return {};
        return null;
      },
    },
    event: { emit: async () => {}, listen: async () => () => {} },
  };
  const i18n = await import('../../src/i18n/index.js');
  i18n.setLocale('en');
});

const toastVariants = () =>
  [...document.querySelectorAll('#toast-stack .toast')].map((t) =>
    ['success', 'error', 'warning', 'info'].find((v) => t.classList.contains(v)),
  );

function failure(overrides) {
  return {
    ok: false,
    message: 'STT: HTTP 401 (the API key was rejected)',
    sttOk: false,
    textOk: false,
    sttState: 'rejected',
    textState: null,
    errorCode: 'key_rejected',
    ...overrides,
  };
}

describe('the connection test toast follows the verdict', () => {
  it('both services failed: red, not green', async () => {
    result = failure({ textState: 'failed' });
    const settings = await import('../../src/panel/views/settings.js');
    await settings.runConnectionTest();
    expect(toastVariants()).toEqual(['error']);
    expect(document.getElementById('stt-conn-pill').className).toBe('pill rec');
  });

  it('one of two failed: red, and the passing pill stays green', async () => {
    result = failure({ textOk: true, textState: 'ok' });
    const settings = await import('../../src/panel/views/settings.js');
    await settings.runConnectionTest();
    expect(toastVariants()).toEqual(['error']);
    expect(document.getElementById('text-conn-pill').className).toBe('pill ok');
  });

  it('nothing could be checked: orange toast and pill', async () => {
    result = failure({
      message: 'STT: HTTP 429 (the provider could not check the key)',
      sttState: 'unverified',
      errorCode: 'not_verified',
    });
    const settings = await import('../../src/panel/views/settings.js');
    await settings.runConnectionTest();
    expect(toastVariants()).toEqual(['warning']);
    expect(document.getElementById('stt-conn-pill').className).toBe('pill warn');
  });

  it('all passed: green', async () => {
    result = {
      ok: true,
      message: 'Connected successfully — 3 models available.',
      sttOk: true,
      textOk: true,
      sttState: 'ok',
      textState: 'ok',
      errorCode: null,
    };
    const settings = await import('../../src/panel/views/settings.js');
    await settings.runConnectionTest();
    expect(toastVariants()).toEqual(['success']);
  });

  it('a joined result is translated part by part', async () => {
    const i18n = await import('../../src/i18n/index.js');
    i18n.setLocale('ar');
    const out = i18n.localizeBackendMessage(
      'STT connection failed: HTTP 401 (the API key was rejected) | '
        + 'Text transformation connection failed: HTTP 503 (the provider could not check the key)',
    );
    expect(out).toContain('رُفض مفتاح API');
    expect(out).toContain('تعذّر على المزوّد التحقق من المفتاح');
    expect(out).toContain(' | ');
    expect(out).not.toMatch(/connection failed/);

    const full = i18n.localizeBackendMessage(
      'Connected to Speech (STT) successfully. | Text LLM: HTTP 401 (the API key was rejected)',
    );
    expect(full).toContain('النموذج النصي');
    expect(full).toContain('رُفض مفتاح API');
    expect(full).not.toMatch(/Text LLM|Connected/);
  });

  it('the single-service tests use the same colours', async () => {
    result = failure({ sttState: 'unverified', errorCode: 'not_verified' });
    const settings = await import('../../src/panel/views/settings.js');
    await settings.runSttTest();
    expect(toastVariants()).toEqual(['warning']);
    expect(document.getElementById('stt-conn-pill').className).toBe('pill warn');

    document.getElementById('toast-stack').innerHTML = '';
    result = failure({ sttState: null, textState: 'rejected' });
    await settings.runTextTest();
    expect(toastVariants()).toEqual(['error']);
    expect(document.getElementById('text-conn-pill').className).toBe('pill rec');
  });
});
