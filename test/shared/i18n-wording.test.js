// R-21: wrong-meaning Arabic, mixed terms for the same thing, Title Case and
// UK spelling in the English, and "{n} موديل متاح" for every count.
import { describe, it, expect, beforeEach } from 'vitest';
import { DICTIONARY } from '../../src/i18n/dictionary.js';
import { setLocale, localizeBackendMessage } from '../../src/i18n/index.js';

const ar = Object.entries(DICTIONARY.ar);
const en = Object.entries(DICTIONARY.en);
const hits = (entries, re) => entries.filter(([, v]) => re.test(v)).map(([k]) => k);

describe('Arabic meaning (R-21, audit section 6)', () => {
  it.each([
    ['voice.endpointLive', 'تفريغ نصي مباشر'],
    ['voice.noTargetCopied', 'لم يُعثَر على نافذة'],
    ['set.recordToggle', 'تبديل'],
    ['set.recordHold', 'ضغط مستمر'],
    ['set.interfaceSizeHelp', 'يغيّر حجم'],
    ['dash.overviewNeedsKey', 'غير مضبوط'],
    ['voice.translationNeedsKeyDesc', 'ولم تتم الترجمة'],
    ['voice.spokenLanguageHelp', 'إليها'],
    ['set.discard', 'تجاهل'],
  ])('%s says "%s"', (key, text) => {
    expect(DICTIONARY.ar[key]).toContain(text);
  });

  it('no wrong forms remain', () => {
    expect(hits(ar, /لم أُترجم|تُعثر|غير مُعد|يكبّر|تأكد أن/)).toEqual([]);
  });
});

describe('one term for each thing (R-21)', () => {
  it.each([
    ['مزود without its shadda', /مزود/],
    ['موديل for model', /موديل/],
    ['ويندوز for Windows', /ويندوز/],
    ['الواجهة البرمجية for API', /الواجهة البرمجية/],
  ])('Arabic has no %s', (_, re) => {
    expect(hits(ar, re)).toEqual([]);
  });

  it('English says "recording", not "take"', () => {
    expect(hits(en, /\b(a|new|this|every|shorter|the) take\b|mid-take/i)).toEqual([]);
  });

  it('English uses US spelling', () => {
    expect(hits(en, /cancelled|recognis|behaviour|colour/i)).toEqual([]);
  });

  it('short English labels are in sentence case', () => {
    for (const key of ['set.recordHold', 'set.shortcut', 'dash.testMic', 'dash.floatingWidget', 'menu.copy', 'set.notConfigured', 'dash.notReady']) {
      const words = DICTIONARY.en[key].split(/\s+/).slice(1);
      const caps = words.filter((w) => /^[A-Z][a-z]/.test(w) && !['API', 'Windows'].includes(w));
      expect(caps, `${key}: ${DICTIONARY.en[key]}`).toEqual([]);
    }
  });
});

describe('model counts take the right plural (R-21)', () => {
  const COUNT_KEYS = ['test.okCount', 'test.sttOkCount', 'test.sttModelMissingCount', 'test.textOkCount', 'test.textModelMissingCount'];
  const FORMS = ['zero', 'one', 'two', 'few', 'many', 'other'];

  it('every count key has all six forms in both languages', () => {
    for (const key of COUNT_KEYS) {
      for (const form of FORMS) {
        expect(DICTIONARY.ar[`${key}_${form}`], `ar ${key}_${form}`).toBeTruthy();
        expect(DICTIONARY.en[`${key}_${form}`], `en ${key}_${form}`).toBeTruthy();
      }
    }
  });

  describe('a backend count picks its form', () => {
    beforeEach(() => setLocale('ar'));

    it.each([
      [1, 'نموذج واحد'],
      [2, 'نموذجان'],
      [5, '5 نماذج'],
      [11, '11 نموذجًا'],
    ])('%i models', (n, text) => {
      expect(localizeBackendMessage(`STT connected successfully (${n} models available)`)).toContain(text);
    });

    it('English says "1 model"', () => {
      setLocale('en');
      expect(localizeBackendMessage('Text model connected successfully (1 models available)')).toContain('1 model available');
    });
  });
});
