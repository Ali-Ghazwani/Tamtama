import { describe, it, expect, beforeEach, vi } from 'vitest';

// The boot prewarm logged only "warm=skip reason=status-failed"; the backend's
// reason was swallowed by refreshVoiceStatus. It is now written to the log.

let logged;

beforeEach(() => {
  vi.resetModules();
  logged = [];
  globalThis.window = globalThis.window || {};
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        if (cmd === 'debug_log') {
          logged.push(args.line);
          return null;
        }
        if (cmd === 'voice_status') throw 'backend exploded';
        return null;
      },
    },
    event: { listen: async () => () => {} },
  };
});

describe('refreshVoiceStatus failure', () => {
  it('logs the backend error and still reports not ready', async () => {
    const voice = await import('../../src/voice/voice.js');
    const status = await voice.refreshVoiceStatus();
    expect(status.ready).toBe(false);
    expect(logged).toContain('voice status failed: backend exploded');
  });
});
