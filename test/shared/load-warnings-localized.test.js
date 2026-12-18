import { describe, it, expect, afterEach } from 'vitest';
import { setLocale, localizeBackendMessage, localizeLoadWarning } from '../../src/i18n/index.js';

// The messages Settings::new writes (src-tauri/src/config.rs).
const WARNINGS = [
  'These settings were written by a newer Tamtama (layout 9); anything that version added is ignored here and is lost on the next save.',
  'Some settings could not be read and kept their defaults: voice.hotkey. A sanitized copy of the previous settings (obsolete keys removed, plaintext API keys redacted) was written to config.json.bak.',
  'Some settings could not be read and kept their defaults: voice.hotkey. A sanitized copy of the previous settings (obsolete keys removed, plaintext API keys redacted) was written to config.json.bak (backup could not be written).',
  'The speech-to-text base URL had a query or fragment, which was removed.',
  'The text model base URL had a query or fragment, which was removed.',
  'The speech-to-text base URL was invalid or unsafe and was reset to the default.',
  'The text model base URL was invalid or unsafe and was reset to the default.',
  'The stored speech-to-text API key was saved for api.groq.com, but the settings now point elsewhere (changed outside the app), so it is not used. Re-enter the key or set the address back.',
  'The stored text model API key was saved for api.groq.com, but the settings now point elsewhere (changed outside the app), so it is not used. Re-enter the key or set the address back.',
  'One or more stored API keys could not be decrypted on this device and can be re-entered or reset.',
  'Config could not be parsed (expected value at line 1 column 1); using defaults. The previous file was saved with a .corrupt extension.',
  'Config could not be parsed (expected value at line 1 column 1); using defaults. The previous file was saved with a .corrupt extension (backup could not be written).',
  'Config could not be read (access denied); using defaults. Nothing has been overwritten yet.',
];

afterEach(() => setLocale('en'));

describe('settings load warnings', () => {
  it.each(WARNINGS)('has an Arabic form: %s', (warning) => {
    setLocale('ar');
    const out = localizeBackendMessage(warning);
    expect(out).not.toBe(warning);
    expect(out).toMatch(/[\u0600-\u06FF]/);
  });

  it.each(WARNINGS)('reads the same in English: %s', (warning) => {
    setLocale('en');
    expect(localizeBackendMessage(warning).replace(/[\u2066-\u2069]/g, '')).toBe(warning);
  });

  it('localizes each of several warnings on its own line', () => {
    setLocale('ar');
    const out = localizeLoadWarning(`${WARNINGS[3]}\n${WARNINGS[9]}`);
    expect(out).not.toContain('base URL had');
    expect(out).not.toContain('could not be decrypted');
  });
});
