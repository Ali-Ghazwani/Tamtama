import { describe, it, expect } from 'vitest';
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { DICTIONARY } from '../../src/i18n/index.js';

const HTML_FILES = ['src/index.html', 'src/widget.html', 'src/menu.html'];

/** Every data-i18n* attribute value across the three window entry points. */
function keysFromHtml() {
  const found = new Map();
  for (const file of HTML_FILES) {
    const source = readFileSync(file, 'utf8');
    for (const m of source.matchAll(/data-i18n(?:-[a-z]+)?="([^"]+)"/g)) {
      if (!found.has(m[1])) found.set(m[1], file);
    }
  }
  return found;
}

function jsFilesUnder(dir) {
  return readdirSync(dir).flatMap((entry) => {
    const full = join(dir, entry);
    if (statSync(full).isDirectory()) return jsFilesUnder(full);
    return full.endsWith('.js') ? [full] : [];
  });
}

/** Every t('...') / t("...") literal in the UI sources. The i18n engine and its dictionary are skipped. */
function keysFromJs() {
  const found = new Map();
  for (const file of jsFilesUnder('src')) {
    if (file.endsWith('i18n.js') || file.endsWith('dictionary.js')) continue;
    const source = readFileSync(file, 'utf8');
    for (const m of source.matchAll(/\bt\(\s*'([^']+)'|\bt\(\s*"([^"]+)"/g)) {
      const key = m[1] ?? m[2];
      if (!found.has(key)) found.set(key, file);
    }
  }
  return found;
}

describe('i18n coverage', () => {
  // t() falls back to the raw key and applyI18n assigns it to textContent,
  // so a missing key renders literally as "dash.pipeline" in the UI.
  for (const locale of ['ar', 'en']) {
    it(`resolves every markup key in "${locale}"`, () => {
      const missing = [...keysFromHtml()]
        .filter(([key]) => !(key in DICTIONARY[locale]))
        .map(([key, file]) => `${key} (${file})`);
      expect(missing).toEqual([]);
    });

    it(`resolves every t() key in "${locale}"`, () => {
      const missing = [...keysFromJs()]
        .filter(([key]) => !(key in DICTIONARY[locale]))
        .map(([key, file]) => `${key} (${file})`);
      expect(missing).toEqual([]);
    });
  }

  it('keeps the ar and en dictionaries in sync', () => {
    const ar = Object.keys(DICTIONARY.ar).sort();
    const en = Object.keys(DICTIONARY.en).sort();
    expect(ar).toEqual(en);
  });

  it('does not define duplicate keys in i18n source', () => {
    const src = readFileSync('src/i18n/dictionary.js', 'utf8');
    const arBlock = src.slice(src.indexOf('ar: {'), src.indexOf('en: {'));
    const enBlock = src.slice(src.indexOf('en: {'));
    const getKeys = (block) => [...block.matchAll(/'([^']+)':/g)].map((m) => m[1]);
    const arKeys = getKeys(arBlock);
    const enKeys = getKeys(enBlock);
    const findDuplicates = (arr) => arr.filter((item, index) => arr.indexOf(item) !== index);
    expect(findDuplicates(arKeys)).toEqual([]);
    expect(findDuplicates(enKeys)).toEqual([]);
  });
});
