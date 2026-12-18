import { readFileSync } from 'node:fs';
import { test, expect } from 'vitest';

// M44: comments are dropped (whole-line ones and ` # ...` tails), so a gate
// that only appears in a comment cannot satisfy a check.
const rel = readFileSync('.github/workflows/release.yml', 'utf8')
  .replace(/\r\n/g, '\n')
  .split('\n')
  .filter((line) => !/^\s*#/.test(line))
  .map((line) => line.replace(/\s+#\s.*$/, ''))
  .join('\n');

test('a gate written only in a comment does not count', () => {
  expect(rel).not.toMatch(/^\s*#/m);
  expect(rel).not.toContain('Releases ship from the tip of main only');
  expect(rel).not.toContain('# v7.0.1');
});

// The top-level job named `name`, up to the next top-level job.
function job(name) {
  const start = rel.indexOf(`\n  ${name}:\n`);
  expect(start, `job ${name}`).toBeGreaterThan(-1);
  const rest = rel.slice(start + 1);
  const next = rest.slice(1).search(/\n {2}[a-z][\w-]*:\n/);
  return next === -1 ? rest : rest.slice(0, next + 1);
}

test('release workflow duplicates the audit gate jobs', () => {
  for (const name of ['cargo-audit', 'cargo-deny', 'secret-scan']) job(name);
  expect(job('build')).toContain('needs: [on-main, cargo-audit, cargo-deny, secret-scan]');
});

// Release policy: a v* tag builds only when its commit is on main.
test('release builds only a tag whose commit is on main', () => {
  const check = job('on-main');
  expect(check).toContain('fetch-depth: 0');
  expect(check).toContain('git merge-base --is-ancestor "$GITHUB_SHA" origin/main');
  expect(check).toContain('exit 1');
});

// R-03: an older commit on main is refused too; the tag must be main's tip.
test('release builds only a tag on the tip of main', () => {
  const check = job('on-main');
  expect(check).toContain('"$(git rev-parse origin/main)"');
  expect(check).toMatch(/if \[ "\$GITHUB_SHA" != "\$\(git rev-parse origin\/main\)" \]; then/);
});

// The build runs repository code, so it must not hold a token that can write
// a release; only the publish job, which runs no repository code, can.
test('only the publish job can write to the repository', () => {
  const build = job('build');
  expect(build).toContain('contents: read');
  expect(build).not.toContain('contents: write');
  const publish = job('publish');
  expect(publish).toContain('contents: write');
  expect(publish).toContain('needs: [build]');
  expect(publish).not.toMatch(/npm |cargo |actions\/checkout/);
  expect(publish).toContain('sha256sum -c -');
  expect(publish).toContain('draft: true');
  expect(rel.match(/contents: write/g)).toHaveLength(1);
});

// The tag build repeats the gates that only the real runtime catches.
test('release runs the accessibility, release-profile and clipboard gates', () => {
  const build = job('build');
  expect(build).toContain('run: npm run test:e2e');
  expect(build).toContain('cargo test --locked --release --manifest-path src-tauri/Cargo.toml');
  expect(build).toContain('TAMTAMA_WIN32_SMOKE: "1"');
});
