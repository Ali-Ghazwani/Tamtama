// 4.10: English sentences inside the Arabic UI -- a start abort showed
// "aborted", the About card's values were fixed English, and the streaming
// providers' key and connection failures reached the user untranslated.
import { describe, it, expect, beforeEach } from 'vitest';
import { readFileSync } from 'node:fs';
import { voiceSource } from '../voice/voice-source.js';
import { DICTIONARY } from '../../src/i18n/dictionary.js';
import { setLocale, localizeBackendMessage } from '../../src/i18n/index.js';

describe('English inside the Arabic UI (4.10)', () => {
  beforeEach(() => setLocale('ar'));

  it.each([
    'Soniox rejected the API key (unauthenticated): Invalid credentials. Request ID: req-1.',
    'Streaming error from AssemblyAI (1008): Invalid API key',
    'Streaming error from Soniox (unknown_error).',
    'Soniox usage limit reached (limit_exceeded).',
    'The Soniox model is not available (model_not_available).',
    'Soniox refused the request (a long technical terms list can cause this) (invalid_request).',
    'AssemblyAI closed the connection before the session began.',
    'Speechmatics closed the connection before recognition started (1008: bad key).',
    'Failed to connect to AssemblyAI WebSocket within 10s.',
    'AssemblyAI did not start the session within 10s.',
    'Speechmatics did not start recognition within 15s.',
  ])('%s is translated', (msg) => {
    const out = localizeBackendMessage(msg);
    expect(out).not.toBe(msg);
    expect(out).toMatch(/[؀-ۿ]/);
    expect(out).not.toMatch(/rejected the API key|Streaming error from|closed the connection|did not start|Failed to connect|usage limit|not available|refused the request/);
  });

  it('a start abort is not reported as "aborted"', () => {
    expect(voiceSource()).not.toMatch(/error: 'aborted'/);
    expect(DICTIONARY.ar['voice.startAborted']).toBeTruthy();
  });

  it('the About card values are translated', () => {
    const html = readFileSync('src/index.html', 'utf8');
    expect(html).toMatch(/<dd[^>]*data-i18n="dash\.runtimeValue"/);
    expect(html).toMatch(/<dd[^>]*data-i18n="dash\.licenseValue"/);
  });

  it('Arabic messages do not name the Text slot in English', () => {
    const bad = Object.entries(DICTIONARY.ar).filter(([, v]) => /مفتاح Text|مفتاح STT/.test(v));
    expect(bad).toEqual([]);
  });
});
