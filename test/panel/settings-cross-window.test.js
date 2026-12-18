import { describe, it, expect } from 'vitest';
import { readModuleSource } from '../helpers/source.js';

const SETTINGS = readModuleSource('src/panel/views/settings.js');

describe('staged settings never revert another window change', () => {
  it('defaultLang is only written when the user edited it here', () => {
    expect(SETTINGS).toContain('if (voiceLangEdited) {');
    expect(SETTINGS).toContain("voiceLangEdited = true;");
    const unconditional = SETTINGS.match(/voice:\s*\{[^}]*defaultLang/s);
    expect(unconditional).toBeNull();
  });

  it('an empty base URL stays empty — no silent Groq substitution', () => {
    expect(SETTINGS).not.toContain('|| GROQ_BASE_URL');
    expect(SETTINGS).not.toContain("const GROQ_BASE_URL");
    expect(SETTINGS).toMatch(/sttBaseUrl = el\('cfg-stt-url'\)\?\.value\?\.trim\(\) \|\| ''/);
    expect(SETTINGS).toMatch(/textBaseUrl = el\('cfg-text-url'\)\?\.value\?\.trim\(\) \|\| ''/);
  });

  // The F19 "preset values are assigned unconditionally" pin moved to a
  // behavioral test: test/panel/provider-switch-restores-endpoint.test.js.

  it('Appearance has no staged state: every control commits through one helper', () => {
    expect(SETTINGS).not.toContain('setAppearanceDirty');
    expect(SETTINGS).not.toContain('saveAppearanceSettings');
    const commit = SETTINGS.split('const commitSetting =')[1] || '';
    const commitBody = commit.slice(0, commit.indexOf('\n  };'));
    expect(commitBody).toContain('api.saveConfig(patch)');
    expect(commitBody).toContain('revert()');
    const switchLocale = SETTINGS.split('const switchLocale =')[1] || '';
    const localeBody = switchLocale.slice(0, switchLocale.indexOf('\n  };'));
    expect(localeBody).toContain('commitSetting({ general: { locale: next } }');
    expect(localeBody).toContain("'tamtama://locale'");
  });

  it('the hotkey recorder never leaves a hint in the display', () => {
    expect(SETTINGS).toContain('let recordedCombo = null;');
    expect(SETTINGS).toContain('recordedCombo = combo;');
    expect(SETTINGS).toMatch(/if \(!recordedCombo && disp\)/);
    expect(SETTINGS).not.toContain("disp.textContent === t('set.pressCombination')");
  });
});
