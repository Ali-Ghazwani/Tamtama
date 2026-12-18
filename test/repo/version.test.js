import { readFileSync } from 'node:fs';
import { describe, it, expect } from 'vitest';

describe('product version is single-sourced', () => {
  it('the three manifests agree on the product version', () => {
    const pkg = JSON.parse(readFileSync('package.json', 'utf8'));
    const cargo = readFileSync('src-tauri/Cargo.toml', 'utf8');
    const conf = JSON.parse(readFileSync('src-tauri/tauri.conf.json', 'utf8'));
    const cargoVersion = cargo.match(/^version\s*=\s*"([^"]+)"/m)?.[1];
    expect(cargoVersion, 'Cargo.toml version').toBe(pkg.version);
    expect(conf.version, 'tauri.conf.json version').toBe(pkg.version);
  });

  it('the lockfile root matches package.json', () => {
    // The lock root used to drift at 0.0.1 while package.json said 0.0.2 --
    // tooling reading the lockfile root reported the wrong product version.
    // `npm install --package-lock-only` re-syncs it; this pins it.
    const pkg = JSON.parse(readFileSync('package.json', 'utf8'));
    const lock = JSON.parse(readFileSync('package-lock.json', 'utf8'));
    expect(lock.version, 'package-lock.json root version').toBe(pkg.version);
    expect(lock.packages?.['']?.version, 'lockfile root package entry').toBe(pkg.version);
  });

  it('injects the version from package.json at build time, not in UI sources', () => {
    // The UI must not hardcode the version in 4+ places (i18n ar/en, settings,
    // index.html) that can silently drift from the manifests.
    const vite = readFileSync('vite.config.js', 'utf8');
    expect(vite).toMatch(/__APP_VERSION__/);
    expect(vite).toMatch(/package\.json/);
  });

  it('does not hardcode the product version or a stale build date in the UI', () => {
    const i18n = readFileSync('src/i18n/dictionary.js', 'utf8');
    const settings = readFileSync('src/panel/views/settings.js', 'utf8');
    const index = readFileSync('src/index.html', 'utf8');
    expect(i18n).not.toMatch(/Tamtama v1\.0\.0/);
    expect(settings).not.toMatch(/Tamtama v1\.0\.0/);
    expect(index).not.toMatch(/>1\.0\.0 \(build 2026\.08\.26\)/);
  });

  it('does not leave an unsubstituted version placeholder in a string literal', () => {
    // Vite's define substitutes identifiers in expression position, not the
    // contents of string literals, so `'...${__APP_VERSION__}...'` survives
    // into the built bundle verbatim. The negative assertions above pass on
    // such a broken placeholder; this positive assertion catches it.
    const i18n = readFileSync('src/i18n/dictionary.js', 'utf8');
    expect(i18n).not.toMatch(/\$\{__APP_/);
  });
});
