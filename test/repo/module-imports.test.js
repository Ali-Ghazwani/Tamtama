import { describe, it, expect } from 'vitest';
import { readFileSync, readdirSync } from 'fs';
import { resolve, join, relative } from 'path';

const UI = resolve(process.cwd(), 'src');
const API = join(UI, 'core', 'api.js');

function jsFiles(dir) {
  const out = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) out.push(...jsFiles(full));
    else if (entry.name.endsWith('.js')) out.push(full);
  }
  return out;
}

/** Function names api.js exports, e.g. invoke, emit, listen. */
const apiExports = [
  ...readFileSync(API, 'utf8').matchAll(/export\s+(?:async\s+)?function\s+([\w$]+)/g),
].map((m) => m[1]);

/** Names bound by a named import in this file. */
function namedImports(src) {
  const names = new Set();
  for (const m of src.matchAll(/import\s*\{([^}]*)\}\s*from/g)) {
    for (const part of m[1].split(',')) {
      const n = part.trim().split(/\s+as\s+/).pop().trim();
      if (n) names.add(n);
    }
  }
  return names;
}

// menu.js called emit() with no import for it — a plain ReferenceError that broke
// Start recording, Mode and Reset position in the tray menu. Nothing caught it
// at the time (no linter, no test loaded menu.js); this test pins every api.js
// helper, next to eslint's no-undef and test/widget/menu.test.js.
describe('api helpers are imported where they are called', () => {
  const targets = jsFiles(UI).filter((f) => f !== API);

  it('finds the helpers to check', () => {
    expect(apiExports).toContain('emit');
    expect(apiExports.length).toBeGreaterThan(1);
  });

  it.each(targets.map((f) => [relative(UI, f), f]))('%s', (_name, file) => {
    const src = readFileSync(file, 'utf8');
    const imported = namedImports(src);
    const missing = apiExports.filter((fn) => {
      const called = new RegExp('(?<![\\w$.])' + fn + '\\s*\\(').test(src);
      return called && !imported.has(fn);
    });
    expect(missing, `called without importing: ${missing.join(', ')}`).toEqual([]);
  });
});
