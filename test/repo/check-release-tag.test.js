import { readFileSync } from 'node:fs';
import { test, expect } from 'vitest';
import { checkReleaseTag } from '../../scripts/check-release-tag.mjs';

test('tag v0.0.1 matches version 0.0.1', () => {
  expect(checkReleaseTag('v0.0.1', '0.0.1')).toEqual({ ok: true });
});

test('tag v0.0.2 does not match version 0.0.1 and the message names both', () => {
  const r = checkReleaseTag('v0.0.2', '0.0.1');
  expect(r.ok).toBe(false);
  expect(r.message).toContain('v0.0.2');
  expect(r.message).toContain('v0.0.1');
});

test('tag without the v prefix fails', () => {
  expect(checkReleaseTag('0.0.1', '0.0.1').ok).toBe(false);
});

test('missing tag or version fails', () => {
  expect(checkReleaseTag(undefined, '0.0.1').ok).toBe(false);
  expect(checkReleaseTag('', '0.0.1').ok).toBe(false);
  expect(checkReleaseTag('v0.0.1', undefined).ok).toBe(false);
});

test('no partial or case-insensitive matching', () => {
  expect(checkReleaseTag('v0.0.10', '0.0.1').ok).toBe(false);
  expect(checkReleaseTag('v0.0.1-rc1', '0.0.1').ok).toBe(false);
  expect(checkReleaseTag('V0.0.1', '0.0.1').ok).toBe(false);
  expect(checkReleaseTag(' v0.0.1', '0.0.1').ok).toBe(false);
});

test('release.yml runs the tag check before the Tauri build, as a real step command', () => {
  const lines = readFileSync('.github/workflows/release.yml', 'utf8').split(/\r?\n/);
  const runs = lines
    .map((l, i) => ({ l: l.trim(), i }))
    .filter(({ l }) => l.startsWith('run:'));
  const check = runs.findIndex(({ l }) => l === 'run: node scripts/check-release-tag.mjs');
  const build = runs.findIndex(({ l }) => l === 'run: npm run tauri:build');
  expect(check).toBeGreaterThanOrEqual(0);
  expect(build).toBeGreaterThanOrEqual(0);
  expect(check).toBeLessThan(build);
  // Before any build work: it must be the first run step of the build job.
  const installIdx = runs.findIndex(({ l }) => l === 'run: npm ci');
  expect(check).toBeLessThan(installIdx);
});
