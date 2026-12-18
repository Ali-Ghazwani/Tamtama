import { describe, it, expect } from 'vitest';
import { readFileSync, existsSync } from 'fs';
import { resolve } from 'path';

const STYLES_DIR = resolve(process.cwd(), 'src/styles');
const read = (name) => readFileSync(resolve(STYLES_DIR, name), 'utf8');

const ENTRY = read('../styles.css');
const FONTS = read('fonts.css');
const TOKENS = read('tokens.css');

/** Families that have an @font-face rule in fonts.css. */
function declaredFamilies(css) {
  return new Set(
    [...css.matchAll(/@font-face\s*\{[^}]*font-family:\s*['"]([^'"]+)['"]/g)].map((m) => m[1])
  );
}

/** Quoted family names in a font stack, in order. */
function familiesInStack(value) {
  return [...value.matchAll(/"([^"]+)"/g)].map((m) => m[1]);
}

// A font that fails to load raises no error and breaks no test -- it just renders
// in a different face. Both halves of this shipped broken: fonts.css was written
// but never imported, and a family was named in the tokens that had no file at all.
describe('font loading', () => {
  it('imports fonts.css, and does so before the tokens that reference the families', () => {
    expect(ENTRY).toMatch(/@import\s+['"]\.\/styles\/fonts\.css['"]/);
    expect(ENTRY.indexOf('fonts.css')).toBeLessThan(ENTRY.indexOf('tokens.css'));
  });

  it('points every @font-face at a file that exists', () => {
    const urls = [...FONTS.matchAll(/url\(['"]([^'"]+)['"]\)/g)].map((m) => m[1]);
    expect(urls.length).toBeGreaterThan(0);
    for (const url of urls) {
      const abs = resolve(STYLES_DIR, url);
      expect(existsSync(abs), `${url} is referenced but missing`).toBe(true);
    }
  });

  it('declares a face for the first family of every UI font stack', () => {
    const declared = declaredFamilies(FONTS);
    const stacks = [...TOKENS.matchAll(/--font-(?:ui|mono):([^;}\n]+)/g)].map((m) => m[1]);
    expect(stacks.length).toBeGreaterThan(0);
    for (const stack of stacks) {
      const first = familiesInStack(stack)[0];
      expect(first, `no quoted family in stack: ${stack.trim()}`).toBeTruthy();
      expect(
        declared.has(first),
        `"${first}" is the primary face of a font stack but has no @font-face — it will fall back silently`
      ).toBe(true);
    }
  });

  it('covers both Arabic and Latin ranges for the UI face', () => {
    const ranges = [...FONTS.matchAll(/unicode-range:([^;]+);/g)].map((m) => m[1]);
    expect(ranges.some((r) => /U\+0600/i.test(r)), 'no Arabic unicode-range').toBe(true);
    expect(ranges.some((r) => /U\+0000-00FF/i.test(r)), 'no Latin unicode-range').toBe(true);
  });
});

describe('package.json does not ship unused font/npm packages', () => {
  const pkg = JSON.parse(readFileSync(resolve(process.cwd(), 'package.json'), 'utf8'));

  it('does not depend on @fontsource (faces are vendored in src/assets/fonts)', () => {
    expect(pkg.dependencies?.['@fontsource/ibm-plex-mono']).toBeUndefined();
    expect(pkg.dependencies?.['@fontsource/ibm-plex-sans-arabic']).toBeUndefined();
    expect(pkg.devDependencies?.['@fontsource/ibm-plex-mono']).toBeUndefined();
    expect(pkg.devDependencies?.['@fontsource/ibm-plex-sans-arabic']).toBeUndefined();
  });

  it('does not depend on unused fast-check', () => {
    expect(pkg.dependencies?.['fast-check']).toBeUndefined();
    expect(pkg.devDependencies?.['fast-check']).toBeUndefined();
  });
});
