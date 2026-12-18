import { describe, it, expect, beforeEach } from 'vitest';
import { t, setLocale, DICTIONARY } from '../../src/i18n/index.js';

describe('i18n t()', () => {
  it('interpolates {param} placeholders from its second argument', () => {
    // Use a known key that carries a placeholder. 'voice.failed' is used with
    // {error} in voice.js; verify against the real dictionary shape.
    const value = t('common.error', {});
    expect(typeof value).toBe('string');
    // A placeholder-bearing key: confirm substitution on whichever key has one.
    // Find one from the dictionary to stay source-of-truth, not guessed.
    const keysWithParams = Object.values(DICTIONARY.en)
      .filter((s) => typeof s === 'string' && s.includes('{'))
      .map((s) => s);
    if (keysWithParams.length) {
      const k = Object.keys(DICTIONARY.en).find((key) => DICTIONARY.en[key].includes('{'));
      const rendered = t(k, { error: 'boom' });
      expect(rendered).not.toContain('{error}');
      expect(rendered).toContain('boom');
    }
    expect(keysWithParams.length).toBeGreaterThan(0);
  });

  it('falls back to the key itself when neither locale has it', () => {
    expect(t('no.such.key.anywhere')).toBe('no.such.key.anywhere');
  });

  it('falls back to English when the current locale lacks the key', () => {
    // setLocale('ar') then ask for a key that exists in en but not ar. The
    // dictionaries are kept at 100% key parity, so a real key that qualifies
    // never exists -- the old find() always returned undefined and the
    // assertion below never ran (a silent no-op test). Borrow a key
    // temporarily instead so the fallback path is actually exercised.
    const enOnly = 'test.__english_only__';
    DICTIONARY.en[enOnly] = 'English only';
    try {
      setLocale('ar');
      expect(t(enOnly)).toBe('English only');
    } finally {
      delete DICTIONARY.en[enOnly];
      setLocale('en');
    }
  });
});

describe('setLocale', () => {
  beforeEach(() => { document.body.innerHTML = ''; });

  it('switches the dictionary used by subsequent t() calls', () => {
    setLocale('en');
    expect(t('common.save')).toBe(DICTIONARY.en['common.save']);
    setLocale('ar');
    expect(t('common.save')).toBe(DICTIONARY.ar['common.save']);
  });

  it('sets the document lang and dir attributes', () => {
    setLocale('en');
    expect(document.documentElement.lang).toBe('en');
    expect(document.documentElement.dir).toBe('ltr');
    setLocale('ar');
    expect(document.documentElement.lang).toBe('ar');
    expect(document.documentElement.dir).toBe('rtl');
  });

  it('stamps textContent of [data-i18n] elements (applyI18n)', () => {
    setLocale('en');
    document.body.innerHTML = `<span data-i18n="common.save"></span>`;
    setLocale('ar');
    expect(document.querySelector('[data-i18n="common.save"]').textContent).toBe(DICTIONARY.ar['common.save']);
  });

  it('falls back to English when given an unknown locale', () => {
    setLocale('fr');
    expect(document.documentElement.lang).toBe('en');
    expect(document.documentElement.dir).toBe('ltr');
    expect(t('common.save')).toBe(DICTIONARY.en['common.save']);
  });
});

describe('count-aware plurals', () => {
  // English says "1 word" / "5 words"; Arabic needs the CLDR categories
  // one/two/few/many/other ("كلمة واحدة", "كلمتان", "5 كلمات", "11 كلمة").
  it('selects the Arabic form for one, two, few and many', () => {
    setLocale('ar');
    expect(t('widget.capturedWords', { words: 1, count: 1 })).toBe('تم · كلمة واحدة');
    expect(t('widget.capturedWords', { words: 2, count: 2 })).toBe('تم · كلمتان');
    expect(t('widget.capturedWords', { words: 5, count: 5 })).toBe('تم · 5 كلمات');
    expect(t('widget.capturedWords', { words: 11, count: 11 })).toBe('تم · 11 كلمة');
    expect(t('widget.copiedWords', { words: 3, count: 3 })).toBe('تم النسخ · 3 كلمات');
    setLocale('en');
  });

  it('selects the English form for one and other', () => {
    setLocale('en');
    expect(t('widget.capturedWords', { words: 1, count: 1 })).toBe('Done · 1 word');
    expect(t('widget.capturedWords', { words: 4, count: 4 })).toBe('Done · 4 words');
    expect(t('widget.copiedWords', { words: 1, count: 1 })).toBe('Copied · 1 word');
    expect(t('widget.copiedWords', { words: 9, count: 9 })).toBe('Copied · 9 words');
  });

  it('keeps the base key for callers that pass no count', () => {
    setLocale('en');
    expect(t('widget.capturedWords', { words: 4 })).toBe('Done · 4 words');
    expect(t('widget.copiedWords', { words: 4 })).toBe('Copied · 4 words');
  });

  it('every count key ships all five CLDR forms in both locales', () => {
    // The ar/en parity test in i18n-coverage.test.js compares key SETS, so a
    // locale-specific form would fail it -- all five exist in both, and the
    // forms English never selects mirror the plural text.
    for (const locale of ['ar', 'en']) {
      for (const base of ['widget.capturedWords', 'widget.copiedWords']) {
        for (const form of ['one', 'two', 'few', 'many', 'other']) {
          expect(DICTIONARY[locale][`${base}_${form}`], `${locale} ${base}_${form}`).toBeDefined();
        }
      }
    }
  });
});

// R-36: values went through replaceAll as replacement strings, so `$&` was
// expanded, and a value holding `{b}` was itself substituted on the next pass.
describe('t() inserts parameter values literally (R-36)', () => {
  it('neither expands $ patterns nor re-substitutes placeholders inside values', () => {
    expect(t('{a} and {b}', { a: '{b}', b: '$& $1 $$' })).toBe('{b} and $& $1 $$');
  });
});
