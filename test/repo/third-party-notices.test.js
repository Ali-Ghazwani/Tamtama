import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';

const NOTICES = readFileSync('THIRD-PARTY-NOTICES.md', 'utf8');
const LOCK = readFileSync('src-tauri/Cargo.lock', 'utf8');

describe('THIRD-PARTY-NOTICES stays in sync with the lockfile (built-graph scope)', () => {
  it('every inventory row names a name+version that exists in Cargo.lock', () => {
    const locked = new Set();
    for (const block of LOCK.split('[[package]]')) {
      const name = block.match(/^name = "([^"]+)"/m)?.[1];
      const version = block.match(/^version = "([^"]+)"/m)?.[1];
      if (name && version) locked.add(`${name}@${version}`);
    }
    const inventory = NOTICES.split('### Full crate inventory')[1];
    const rows = [...inventory.matchAll(/^\| `([a-zA-Z0-9_.-]+)` \| ([^ |]+) \| .+ \|$/gm)];
    expect(rows.length, 'parsed inventory rows').toBeGreaterThan(300);
    for (const [, name, version] of rows) {
      expect(locked, `${name}@${version} must exist in Cargo.lock`).toContain(`${name}@${version}`);
    }
  });

  it('the built-graph inventory omits the never-compiled rustls TLS family', () => {
    // Cargo.lock still RESOLVES these (feature-gated in tauri), but the built
    // forward graph never compiles them — a row for any of them means the
    // inventory regressed to the full metadata resolve.
    for (const name of ['rustls', 'rustls-webpki', 'ring', 'untrusted', 'hyper-rustls', 'tokio-rustls']) {
      expect(NOTICES, `no ${name} inventory row`).not.toMatch(new RegExp(`^\\| \`${name}\` \\|`, 'm'));
    }
  });
});

describe('the npm license enumeration is not false', () => {
  it('names MPL-2.0 and BlueOak instead of claiming an "only" list', () => {
    // The npm sections live above the Rust table. The heading is NUMBERED --
    // `## Rust crates` alone matches nothing and would silently slice the
    // whole file, letting the Rust section's own MPL heading satisfy the
    // assertion (F17-L3 C1).
    const npm = NOTICES.split('## 4. Rust crates')[0];
    expect(npm).toContain('MPL-2.0');
    expect(npm).toContain('BlueOak-1.0.0');
    expect(npm).not.toMatch(/MIT-0\s+only/);
  });
});

describe('the reqwest footnote and CODEOWNERS stay honest', () => {
  it('the footnote no longer names syn as a reqwest dependent', () => {
    expect(NOTICES).not.toContain('dev-dependency of `syn`');
    expect(NOTICES).toContain('optional (feature-gated, disabled)');
  });
  it('CODEOWNERS carries no replace-me comment and no false second-eyes claim', () => {
    const owners = readFileSync('.github/CODEOWNERS', 'utf8');
    expect(owners).not.toContain('Replace `@Ali-Ghazwani`');
    expect(owners).not.toContain('get a second set of eyes');
    expect(owners).toContain('* @Ali-Ghazwani');
  });
});

describe('the windows-core comment matches the lockfile', () => {
  it('claims two live versions and the iana-time-zone orphan, not three', () => {
    const toml = readFileSync('src-tauri/Cargo.toml', 'utf8');
    const comment = toml.slice(toml.indexOf('`windows-core` 0.61.2'), toml.indexOf('windows-core = "0.61.2"'));
    expect(comment).toContain('TWO versions');
    expect(comment).toContain('iana-time-zone');
    expect(comment).not.toContain('three versions');
    const cores = LOCK.match(/name = "windows-core"/g)?.length ?? 0;
    expect(comment).toContain(cores === 3 ? 'third lock entry' : `${cores} lock entries`);
  });
});

describe('the stated crate total equals the distribution table', () => {
  const headline = () => Number(NOTICES.match(/(\d+) crates make up the Windows build/)?.[1]);

  it('the headline number is the sum of every distribution row', () => {
    const stated = headline();
    expect(stated, 'the headline crate count').toBeGreaterThan(0);
    const table = NOTICES.split('| Count | License |')[1].split('\n\n')[0];
    let sum = 0;
    for (const row of table.split('\n')) {
      const cells = row.split('|').map((c) => c.trim()).filter(Boolean);
      if (cells.length < 2 || cells[0].startsWith('-')) continue;
      if (cells[0] === '2 each') sum += 2 * cells[1].split(' · ').length;
      else if (cells[0] === '1 each') sum += cells[1].split(' · ').length;
      else sum += Number(cells[0]);
    }
    expect(sum, 'the distribution table sum').toBe(stated);
  });

  it('the inventory lists headline minus one rows: every third-party crate, never the app crate', () => {
    const stated = headline();
    expect(stated, 'the headline crate count').toBeGreaterThan(0);
    const inventory = NOTICES.split('### Full crate inventory')[1];
    const rows = inventory.match(/^\| `[a-zA-Z0-9_.-]+`/gm)?.length ?? 0;
    expect(rows, 'inventory rows').toBe(stated - 1);
    expect(inventory).not.toMatch(/^\| `tamtama`/m);
  });
});

describe('crates without a licence file still carry their upstream notice (R-25)', () => {
  // MIT and BSD-3-Clause require the copyright line to travel with the
  // binary; the crate sources omit it, so the upstream repository text is
  // reproduced instead.
  const section = () => NOTICES.split('### Crates without a licence file in their source')[1] ?? '';

  it.each([
    ['alloc-stdlib@0.2.4', 'Copyright (c) 2016 Dropbox, Inc.'],
    ['selectors@0.36.1', 'Mozilla Public License Version 2.0'],
    ['tauri-plugin@2.6.3', 'Copyright (c) 2017 - Present Tauri Apps Contributors'],
    ['unic-common@0.9.0', 'Copyright 2017 The UNIC Project developers.'],
    ['webview2-com@0.38.2', 'Copyright (c) 2021 Bill Avery'],
  ])('%s has its upstream notice', (crate, notice) => {
    expect(section()).toContain(crate);
    expect(section()).toContain(notice);
  });
});
