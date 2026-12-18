import { describe, it, expect } from 'vitest';
import { suggestTerms, foldWord } from '../../src/panel/vocab-suggest.js';

// Correct-and-learn (product decision 2026-10): after the user fixes a recent
// take inside Tamtama, the Latin words they typed become vocabulary
// suggestions. Nothing is added without a click; this module only proposes.

describe('suggestTerms', () => {
  it('suggests a Latin word that replaced a misheard Arabic one', () => {
    expect(suggestTerms('أضف سوبابيس للمشروع', 'أضف Supabase للمشروع', [])).toEqual(['Supabase']);
  });

  it('suggests the joined spelling when two words became one', () => {
    expect(suggestTerms('استخدم fast api هنا', 'استخدم FastAPI هنا', [])).toEqual(['FastAPI']);
  });

  it('drops a suggestion that is already in the vocabulary', () => {
    expect(suggestTerms('افتح ملف ريد مي', 'افتح ملف README', ['README'])).toEqual([]);
  });

  it('suggests nothing when only Arabic words were reordered', () => {
    expect(suggestTerms('السلام عليكم', 'وعليكم السلام', [])).toEqual([]);
  });

  it('suggests nothing when the text did not change', () => {
    expect(suggestTerms('نص', 'نص', [])).toEqual([]);
  });

  it('caps the list at 5, in order of appearance', () => {
    const before = 'a1 م a2 م a3 م a4 م a5 م a6 م a7';
    const after = 'B1 م B2 م B3 م B4 م B5 م B6 م B7';
    expect(suggestTerms(before, after, [])).toEqual(['B1', 'B2', 'B3', 'B4', 'B5']);
  });

  it('keeps dotted names and strips the sentence period around them', () => {
    expect(suggestTerms('use next js.', 'use Next.js.', [])).toEqual(['Next.js']);
  });

  it('matches the vocabulary case-insensitively', () => {
    expect(suggestTerms('أضف api', 'أضف API', ['api'])).toEqual([]);
  });

  it('keeps tokens such as C# and shadcn/ui whole', () => {
    expect(suggestTerms('اكتب سي شارب و شاد سي ان', 'اكتب C# و shadcn/ui', [])).toEqual([
      'C#',
      'shadcn/ui',
    ]);
  });

  it('strips edge punctuation, Latin and Arabic, from each token', () => {
    expect(suggestTerms('جرب (سوبابيس)، الآن', 'جرب (Supabase)، الآن', [])).toEqual(['Supabase']);
    expect(suggestTerms('هل هذا ريأكت؟', 'هل هذا React؟', [])).toEqual(['React']);
    expect(suggestTerms('قال "فيو" هنا', 'قال "Vue." هنا', [])).toEqual(['Vue']);
  });

  it('suggests an inserted Latin word, not only replacements', () => {
    expect(suggestTerms('افتح الملف', 'افتح الملف Cursor', [])).toEqual(['Cursor']);
  });

  it('keeps a replaced run of up to three words whole', () => {
    expect(suggestTerms('افتح كلود كود الآن', 'افتح Claude Code Pro الآن', [])).toEqual([
      'Claude Code Pro',
    ]);
  });

  it('skips a rewritten stretch longer than three words', () => {
    expect(
      suggestTerms('قابلت سامي أمس', 'قابلت Sam Altman and Greg Brockman أمس', []),
    ).toEqual([]);
  });

  it('ignores a changed run without a Latin letter', () => {
    expect(suggestTerms('عندي 5 ملفات', 'عندي 7 ملفات', [])).toEqual([]);
  });

  it('trims leading and trailing non-Latin words off a mixed run', () => {
    expect(suggestTerms('افتح سوبابيس', 'افتح الان Supabase', [])).toEqual(['Supabase']);
  });

  it('splits two terms joined by an Arabic word into two suggestions', () => {
    expect(suggestTerms('أضف سوبابيس وفاست أبي آي للمشروع', 'أضف Supabase و FastAPI للمشروع', [])).toEqual([
      'Supabase',
      'FastAPI',
    ]);
  });

  it('finds a short Latin term inside a long rewritten Arabic stretch', () => {
    expect(
      suggestTerms('قابلت صديقي أمس في المقهى القديم', 'التقيت بزميلي اليوم في مكتب Notion الجديد', []),
    ).toEqual(['Notion']);
  });

  it('drops repeats within one correction, case-insensitively', () => {
    expect(suggestTerms('سوبابيس و سوبابيس', 'Supabase و supabase', [])).toEqual(['Supabase']);
  });

  it('drops a term over 100 characters', () => {
    const long = 'x'.repeat(101);
    expect(suggestTerms('نص قديم', `نص ${long}`, [])).toEqual([]);
    const ok = 'x'.repeat(100);
    expect(suggestTerms('نص قديم', `نص ${ok}`, [])).toEqual([ok]);
  });

  it('copes with empty and missing input', () => {
    expect(suggestTerms('', '', [])).toEqual([]);
    expect(suggestTerms('', 'Supabase', [])).toEqual(['Supabase']);
    expect(suggestTerms(undefined, undefined, undefined)).toEqual([]);
    expect(suggestTerms('نص', 'نص Vite', undefined)).toEqual(['Vite']);
  });

  it('treats whitespace runs and newlines as separators', () => {
    expect(suggestTerms('افتح\n  سوبابيس', 'افتح \t Supabase\n', [])).toEqual(['Supabase']);
  });
});

// DSS-04: the correction text is user-sized. The diff table and the edge trim
// must stay cheap however much is pasted.
describe('suggestTerms on hostile input sizes', () => {
  const timed = (fn) => {
    const start = performance.now();
    const result = fn();
    return { result, ms: performance.now() - start };
  };

  it('returns quickly and suggests nothing for 100,000 characters of words', () => {
    const before = Array.from({ length: 50000 }, (_, i) => `ab${i}`).join(' ');
    const after = Array.from({ length: 50000 }, (_, i) => `cd${i}`).join(' ');
    expect(before.length + after.length).toBeGreaterThan(100000);
    const { result, ms } = timed(() => suggestTerms(before, after, []));
    expect(result).toEqual([]);
    expect(ms).toBeLessThan(1000);
  });

  it('refuses a side with more than 1000 tokens, accepts exactly 1000', () => {
    const words = (n, p) => Array.from({ length: n }, (_, i) => `${p}${i}`).join(' ');
    expect(suggestTerms('نص', `${words(1001, 'w')} Supabase`, [])).toEqual([]);
    expect(suggestTerms(words(1001, 'w'), 'نص Supabase', [])).toEqual([]);
    // 999 Arabic filler tokens + one new term = 1000 tokens on the after side.
    expect(suggestTerms('نص', `${Array(999).fill('م').join(' ')} Supabase`, [])).toEqual(['Supabase']);
  });

  it('trims a 50,000-character punctuation run before a letter without hanging', () => {
    const noise = '.'.repeat(50000);
    const { result, ms } = timed(() => suggestTerms('نص', `نص ${noise}Vite`, []));
    expect(ms).toBeLessThan(1000);
    expect(result).toEqual(['Vite']);
  });

  it('trims a 50,000-character punctuation run after a letter without hanging', () => {
    const noise = '!'.repeat(50000);
    const { result, ms } = timed(() => suggestTerms('نص', `نص Vite${noise}`, []));
    expect(ms).toBeLessThan(1000);
    expect(result).toEqual(['Vite']);
  });

  it('keeps a 50,000-character inner punctuation run between letters, without hanging', () => {
    const token = `V${'.'.repeat(50000)}V`;
    const { result, ms } = timed(() => suggestTerms('نص', `نص ${token}`, []));
    expect(ms).toBeLessThan(1000);
    // Kept whole by the trim, then dropped by the 100-character term cap.
    expect(result).toEqual([]);
  });

  it('a token of only punctuation vanishes', () => {
    expect(suggestTerms('نص', `نص ${'.'.repeat(50000)}`, [])).toEqual([]);
  });

  it('trims every character of the edge set, and only those, at both ends', () => {
    const edge = '.,،؛:!?؟"\'()“”‘’';
    expect(suggestTerms('نص', `نص ${edge}Vite${edge}`, [])).toEqual(['Vite']);
    // Inner punctuation and non-edge symbols stay: C#, a-b, 'x', @scope/pkg.
    expect(suggestTerms('نص', 'نص @scope/pkg', [])).toEqual(['@scope/pkg']);
    expect(suggestTerms('نص', 'نص -Vite-', [])).toEqual(['-Vite-']);
    expect(suggestTerms('نص', 'نص (a.b)', [])).toEqual(['a.b']);
  });
});

describe('Arabic fixes (feature B, #16)', () => {
  it('proposes an Arabic word that replaced one misheard word', () => {
    expect(suggestTerms('قابلت عبد الرحمن وسلمى أمس', 'قابلت عبد الرحمن وسلمي أمس', [])).toEqual([]);
    expect(suggestTerms('اتصلت بشركة ارامكو اليوم', 'اتصلت بشركة أرامكو اليوم', [])).toEqual([]);
    expect(suggestTerms('اتصلت بشركة ارمكو اليوم', 'اتصلت بشركة أرامكو اليوم', [])).toEqual(['أرامكو']);
  });

  it('never proposes a common or short Arabic word', () => {
    expect(suggestTerms('ذهبت في البيت اليوم', 'ذهبت إلى البيت اليوم', [])).toEqual([]);
    expect(suggestTerms('قال لي شيئا جميلا', 'قال لك شيئا جميلا', [])).toEqual([]);
  });

  it('skips a word already in the vocabulary, folded', () => {
    expect(suggestTerms('اتصلت بشركة ارمكو اليوم', 'اتصلت بشركة أرامكو اليوم', ['ارامكو'])).toEqual([]);
  });

  it('comes after the Latin terms of the same edit', () => {
    expect(suggestTerms('افتح سوبابيس مع ارمكو الآن', 'افتح Supabase مع أرامكو الآن', [])).toEqual([
      'Supabase',
      'أرامكو',
    ]);
  });

  it('folds the way replace.rs does', () => {
    expect(foldWord('مُحَمَّـد')).toBe('محمد');
    expect(foldWord('إلى')).toBe('الي');
    expect(foldWord('مدرسة')).toBe('مدرسه');
    expect(foldWord('GitHub')).toBe('github');
  });
});
