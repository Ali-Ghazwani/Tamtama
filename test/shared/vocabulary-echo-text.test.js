// Feature B (6.6): a take that is only the vocabulary read back fails with a
// fixed Rust message; the UI shows it in the user's language, and the
// control panel colours the toast by the notice's severity.
import { describe, it, expect, afterEach } from 'vitest';
import { readFileSync } from 'node:fs';
import { setLocale, localizeBackendMessage } from '../../src/i18n/index.js';
import { DICTIONARY } from '../../src/i18n/dictionary.js';
import { readRustSource } from '../helpers/source.js';

const VOICE_RS = readRustSource('src-tauri/src/voice.rs');
const HELD = VOICE_RS.match(/pub const VOCABULARY_ECHO_HELD: &str =\s*"([^"]+)"/)[1];

describe('the held-echo message', () => {
  afterEach(() => setLocale('en'));

  it('is translated in the Arabic UI', () => {
    setLocale('ar');
    expect(localizeBackendMessage(HELD)).toBe(DICTIONARY.ar['voice.vocabEchoHeld']);
  });

  it('reads the same in English', () => {
    setLocale('en');
    expect(localizeBackendMessage(HELD)).toBe(DICTIONARY.en['voice.vocabEchoHeld']);
    expect(DICTIONARY.en['voice.vocabEchoHeld']).toBe(HELD);
  });

  it('the panel toast takes the severity, the widget keeps the info variant', () => {
    const main = readFileSync('src/panel/main.js', 'utf8');
    expect(main).toContain("variant: payload.severity || payload.variant || 'info'");
    expect(VOICE_RS).toContain('"variant": "info", "severity": severity');
  });
});
