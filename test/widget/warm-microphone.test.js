import { describe, it, expect, vi, beforeEach } from 'vitest';

const invocations = [];

async function loadVoiceModule() {
  return import('../../src/voice/voice.js');
}

function installTauriBridge() {
  invocations.length = 0;
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        invocations.push({ cmd, args });
        return null;
      },
    },
    event: { listen: async () => () => {} },
  };
}

function installMicrophone({ stream, error } = {}) {
  navigator.mediaDevices = {
    getUserMedia: vi.fn(() => {
      if (error) return Promise.reject(error);
      return Promise.resolve(stream);
    }),
  };
}

function fakeLiveStream(overrides = {}) {
  const track = {
    kind: 'audio',
    readyState: 'live',
    getSettings: () => ({
      echoCancellation: false,
      autoGainControl: false,
      noiseSuppression: false,
    }),
    applyConstraints: vi.fn(() => Promise.resolve()),
    stop: vi.fn(),
    ...overrides,
  };
  return {
    stream: { getTracks: () => [track], getAudioTracks: () => [track] },
    track,
  };
}

const warmLines = () =>
  invocations.filter((i) => i.cmd === 'debug_log').map((i) => i.args?.line);

beforeEach(() => {
  vi.resetModules();
  installTauriBridge();
});

describe('warmMicrophone', () => {
  it('re-asserts the raw-mic constraints after a cold acquisition and logs the warm', async () => {
    const { stream, track } = fakeLiveStream();
    installMicrophone({ stream });
    const voice = await loadVoiceModule();

    const warmed = await voice.warmMicrophone();

    expect(warmed).toBe(stream);
    expect(navigator.mediaDevices.getUserMedia).toHaveBeenCalledWith({
      audio: {
        echoCancellation: false,
        autoGainControl: false,
        noiseSuppression: false,
      },
    });
    expect(track.applyConstraints).toHaveBeenCalledWith({
      echoCancellation: false,
      autoGainControl: false,
      noiseSuppression: false,
    });
    const lines = warmLines();
    expect(lines).toContain('warm=ok');
    expect(lines).toContain('warm ec=0 agc=0 ns=0');
  });

  it('logs the settled settings even when the platform kept a processor on', async () => {
    const { stream, track } = fakeLiveStream({
      getSettings: () => ({
        echoCancellation: true,
        autoGainControl: false,
        noiseSuppression: true,
      }),
    });
    installMicrophone({ stream });
    const voice = await loadVoiceModule();

    await voice.warmMicrophone();

    expect(track.applyConstraints).toHaveBeenCalled();
    expect(warmLines()).toContain('warm ec=1 agc=0 ns=1');
  });

  it('reports a failed warm in the log instead of swallowing it', async () => {
    installMicrophone({ error: new DOMException('denied', 'NotAllowedError') });
    const voice = await loadVoiceModule();

    const warmed = await voice.warmMicrophone();

    expect(warmed).toBeNull();
    expect(warmLines()).toContain('warm=failed');
  });
});
