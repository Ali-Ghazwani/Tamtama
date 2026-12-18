import { readFileSync, existsSync, readdirSync } from 'node:fs';
import { describe, it, expect } from 'vitest';

const NOTICES_PATH = 'THIRD-PARTY-NOTICES.md';
const OFL_PATH = 'src/assets/fonts/OFL.txt';
const FONT_DIR = 'src/assets/fonts';

const NOTICES = existsSync(NOTICES_PATH) ? readFileSync(NOTICES_PATH, 'utf8') : '';
const TAURI_CONF = JSON.parse(readFileSync('src-tauri/tauri.conf.json', 'utf8'));
const README = readFileSync('README.md', 'utf8');
const PKG = JSON.parse(readFileSync('package.json', 'utf8'));

describe('open-source licensing is disclosed, not just true', () => {
  // The fonts are redistributed inside the installer. OFL-1.1 clause 2 makes
  // the license text a condition of that redistribution, not a courtesy:
  // "provided that each copy contains the above copyright notice and this
  // license". Shipping the woff2 files without it is the one licensing
  // obligation this project can actually breach.
  it('ships the OFL text with the fonts it covers, not merely keeps it in the repo', () => {
    expect(existsSync(OFL_PATH), `${OFL_PATH} must exist`).toBe(true);
    // Existing in the source tree is not shipping. Vite emits only assets the
    // UI references, and nothing references OFL.txt, so it never reached the
    // built bundle -- the fonts shipped without their license until this was
    // added to bundle.resources. Assert the delivery, not the file.
    const shipped = Object.entries(TAURI_CONF.bundle.resources || {});
    expect(
      shipped.some(([src, dst]) => src.endsWith('OFL.txt') && dst.endsWith('OFL.txt')),
      'OFL.txt must be listed in bundle.resources or it does not reach the user',
    ).toBe(true);
    const ofl = readFileSync(OFL_PATH, 'utf8');
    expect(ofl).toMatch(/SIL OPEN FONT LICENSE Version 1\.1/i);
    expect(ofl).toMatch(/IBM Corp/);
    expect(ofl).toMatch(/Reserved Font Name/);
    // Clause 2 is the one that makes this file mandatory; keep it verbatim.
    expect(ofl).toMatch(/each copy\s+contains the above copyright notice and this license/);
  });

  it('covers every shipped font file in the notices', () => {
    const fonts = readdirSync(FONT_DIR).filter((f) => f.endsWith('.woff2'));
    expect(fonts.length).toBeGreaterThan(0);
    // Every family that ships must be named. The notices list families with a
    // brace pattern rather than 12 literal filenames, so match on family.
    const families = new Set(
      fonts.map((f) => f.replace(/-(latin|latin-ext|arabic)-\d+-normal\.woff2$/, '')),
    );
    for (const family of families) {
      expect(NOTICES, `notices must name ${family}`).toContain(family);
    }
  });

  it('names the strongest copyleft in the graph so it cannot go unnoticed', () => {
    // MPL-2.0 is file-level copyleft. Used unmodified there is no disclosure
    // duty, but a future contributor patching one of these files would incur
    // one, so the crates are named rather than folded into a count.
    for (const crate of [
      'cssparser',
      'cssparser-macros',
      'dtoa-short',
      'option-ext',
      'selectors',
    ]) {
      expect(NOTICES).toContain(crate);
    }
    expect(NOTICES).toMatch(/MPL-2\.0/);
  });

  it('credits the Feather icon set', () => {
    expect(NOTICES).toMatch(/Feather Icons/);
    expect(NOTICES).toMatch(/Cole Bemis/);
  });

  it('ships zero runtime npm dependencies', () => {
    // The runtime bundle ships zero runtime npm dependencies. The sherpa-onnx
    // KWS engine vendored in 1.0.x was removed with the stop word (2026-09-03)
    // (replaced by pure-DSP silence endpointing), so the notices must no
    // longer name any vendored engine. (Apache-2.0 still appears below for
    // build/test tooling, which is not redistributed.)
    const deps = PKG.dependencies ? Object.keys(PKG.dependencies) : [];
    expect(deps).toEqual([]);
    expect(NOTICES).not.toContain('sherpa');
  });

  it('installs the license and the notices next to the executable', () => {
    const bundle = TAURI_CONF.bundle;
    expect(bundle.license).toBe('MIT');
    expect(bundle.licenseFile).toBe('../LICENSE');
    expect(bundle.copyright).toMatch(/Ali Ghazwani/);
    const resources = bundle.resources || {};
    expect(Object.values(resources)).toContain('THIRD-PARTY-NOTICES.md');
    expect(Object.values(resources)).toContain('LICENSE');
  });

  it('points at the notices from the README and the About page', () => {
    expect(README).toContain('THIRD-PARTY-NOTICES.md');
    expect(README).toMatch(/SIL Open Font License/);
    const index = readFileSync('src/index.html', 'utf8');
    expect(index).toMatch(/data-i18n="dash\.thirdParty"/);
  });
});
