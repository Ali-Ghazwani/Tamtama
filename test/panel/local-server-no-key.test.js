// R-43: a server on this machine runs without a key, so the Overview must
// not call the speech stage "not ready" for a local URL with no key.
import { describe, it, expect } from 'vitest';
import { isLoopbackUrl, resolveSttPillState } from '../../src/panel/views/settings.js';

describe('a local server needs no key', () => {
  it('recognises the loopback spellings and nothing else', () => {
    for (const url of ['http://localhost:8080/v1', 'http://127.0.0.1:11434', 'http://[::1]:9000/v1', 'http://LOCALHOST']) {
      expect(isLoopbackUrl(url)).toBe(true);
    }
    for (const url of ['https://api.groq.com/openai/v1', 'http://localhost.evil.example', 'http://128.0.0.1', '', 'not a url']) {
      expect(isLoopbackUrl(url)).toBe(false);
    }
  });

  it('a keyless local speech server is ready; a keyless remote one is not', () => {
    expect(resolveSttPillState({ sttApiKey: '', sttBaseUrl: 'http://localhost:8080/v1', sttProvider: 'custom' }).class).toBe('pill ok');
    expect(resolveSttPillState({ sttApiKey: '', sttBaseUrl: 'https://gw.example/v1' }).class).toBe('pill muted');
  });
});
