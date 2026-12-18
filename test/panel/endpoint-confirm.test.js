import { describe, it, expect, vi, beforeEach } from 'vitest';

// F-02: the backend refuses to send a key to a host that is not a known
// provider until the user confirms it in a native dialog. The control panel
// asks, then saves again; a "No" saves nothing.

let calls;
let confirmAnswer;
let refusals;

function installTauri() {
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        calls.push([cmd, args]);
        if (cmd === 'update_config') {
          if (refusals.length) throw refusals.shift();
          return { ai: { sttBaseUrl: 'https://gw.example/v1' } };
        }
        if (cmd === 'confirm_ai_endpoint') return confirmAnswer;
        return {};
      },
    },
    event: { listen: async () => () => {}, emit: async () => {} },
  };
}

describe('saving settings that send a key to a new host', () => {
  beforeEach(() => {
    vi.resetModules();
    calls = [];
    installTauri();
  });

  it('asks once per refused slot, then saves', async () => {
    refusals = ['ENDPOINT_CONFIRM stt gw.example', 'ENDPOINT_CONFIRM text t.example'];
    confirmAnswer = true;
    const { saveConfigConfirmingEndpoints } = await import('../../src/panel/views/settings.js');
    const saved = await saveConfigConfirmingEndpoints({ ai: {} });
    expect(saved.ai.sttBaseUrl).toBe('https://gw.example/v1');
    expect(calls.map(([cmd]) => cmd)).toEqual([
      'update_config',
      'confirm_ai_endpoint',
      'update_config',
      'confirm_ai_endpoint',
      'update_config',
    ]);
    expect(calls[1][1]).toEqual({ slot: 'stt', host: 'gw.example' });
    expect(calls[3][1]).toEqual({ slot: 'text', host: 't.example' });
  });

  it('saves nothing when the user says no', async () => {
    refusals = ['ENDPOINT_CONFIRM stt gw.example'];
    confirmAnswer = false;
    const { setLocale } = await import('../../src/i18n/index.js');
    setLocale('en');
    const { saveConfigConfirmingEndpoints } = await import('../../src/panel/views/settings.js');
    await expect(saveConfigConfirmingEndpoints({ ai: {} })).rejects.toThrow(/gw\.example/);
    expect(calls.filter(([cmd]) => cmd === 'update_config')).toHaveLength(1);
  });

  it('passes any other error through untouched', async () => {
    refusals = ['The speech-to-text base URL must use https'];
    const { saveConfigConfirmingEndpoints } = await import('../../src/panel/views/settings.js');
    await expect(saveConfigConfirmingEndpoints({ ai: {} })).rejects.toThrow(
      'The speech-to-text base URL must use https',
    );
    expect(calls.some(([cmd]) => cmd === 'confirm_ai_endpoint')).toBe(false);
  });
});
