import { readFileSync, readdirSync, statSync, existsSync } from 'node:fs';
import { join } from 'node:path';

/**
 * The source text of a module that may be split into a thin facade `x.js`
 * plus a folder `x/` of cohesive parts. Source-pin tests use this so they keep
 * checking the same code after a module is split: the facade comes first, then
 * every `.js` file under `x/`, sorted by path.
 */
export function readModuleSource(file) {
  const parts = [readFileSync(file, 'utf8')];
  const dir = file.replace(/\.js$/, '');
  if (existsSync(dir) && statSync(dir).isDirectory()) {
    const walk = (d) =>
      readdirSync(d, { withFileTypes: true })
        .sort((a, b) => a.name.localeCompare(b.name))
        .flatMap((e) => (e.isDirectory() ? walk(join(d, e.name)) : e.name.endsWith('.js') ? [join(d, e.name)] : []));
    for (const f of walk(dir)) parts.push(readFileSync(f, 'utf8'));
  }
  return parts.join('\n');
}

/**
 * The source text of a Rust module that may be split into a root file `x.rs`
 * (or `x/mod.rs`) plus a folder of parts. Source-pin tests use this so they
 * keep checking the same code after a module is split. The parts come first
 * and the root last, like the Rust tests' own `MODULE_SOURCE`, so the root's
 * `#[cfg(test)]` tail is the final thing in the text. Test files are left out.
 */
export function readRustSource(file) {
  const isRootOfFolder = file.endsWith('/mod.rs');
  const dir = isRootOfFolder ? file.slice(0, -'/mod.rs'.length) : file.replace(/\.rs$/, '');
  const parts = [];
  if (existsSync(dir) && statSync(dir).isDirectory()) {
    const isTest = (n) => n === 'tests.rs' || n.endsWith('_tests.rs');
    const walk = (d) =>
      readdirSync(d, { withFileTypes: true })
        .sort((a, b) => a.name.localeCompare(b.name))
        .flatMap((e) =>
          e.isDirectory() ? walk(join(d, e.name)) : e.name.endsWith('.rs') && !isTest(e.name) && join(d, e.name) !== file ? [join(d, e.name)] : [],
        );
    for (const f of walk(dir)) parts.push(readFileSync(f, 'utf8'));
  }
  parts.push(readFileSync(file, 'utf8'));
  return parts.join('\n');
}
