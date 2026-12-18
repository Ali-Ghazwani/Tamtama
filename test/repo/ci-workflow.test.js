import { readFileSync } from 'node:fs';
import { test, expect } from 'vitest';

const read = (name) => readFileSync(`.github/workflows/${name}`, 'utf8').replace(/\r\n/g, '\n');
const ci = read('ci.yml');
const rel = read('release.yml');

// The `run:` lines and `uses:` refs of a workflow, in order.
function steps(yml) {
  return [...yml.matchAll(/^\s+(?:- )?(?:run|uses): (.+)$/gm)].map((m) => m[1].trim());
}

const usesOf = (yml) => [...yml.matchAll(/uses: ([^\s@]+)@(\S+)/g)].map((m) => ({ name: m[1], ref: m[2] }));

test('CI runs on every push and pull request with a read-only token', () => {
  expect(ci).toMatch(/^on:\n {2}push:\n {4}branches: \["\*\*"\]\n {2}pull_request:/m);
  expect(ci).toMatch(/^permissions:\n {2}contents: read$/m);
  expect(ci).not.toContain('contents: write');
});

test('CI runs every gate the release build runs, except the installer', () => {
  const build = rel.slice(rel.indexOf('\n  build:\n'), rel.indexOf('\n  publish:\n'));
  const gates = steps(build).filter((s) => /^(npm|cargo|python) /.test(s) && !s.includes('tauri:build'));
  expect(gates.length).toBeGreaterThan(8);
  const ciSteps = steps(ci);
  for (const gate of gates) expect(ciSteps, gate).toContain(gate);
  expect(ciSteps).toContain('npm audit --audit-level=high');
  expect(ciSteps).not.toContain('npm run tauri:build');
  for (const name of ['cargo-audit', 'cargo-deny', 'secret-scan']) {
    expect(ci, name).toContain(`\n  ${name}:\n`);
  }
});

test('CI also runs the release-profile, accessibility and real clipboard smoke tests', () => {
  const ciSteps = steps(ci);
  expect(ciSteps).toContain('cargo test --locked --release --manifest-path src-tauri/Cargo.toml');
  expect(ciSteps).toContain('npm run test:e2e');
  const smoke = ci.slice(ci.indexOf('Real clipboard smoke tests'));
  expect(smoke).toMatch(/TAMTAMA_WIN32_SMOKE: "1"/);
  expect(smoke).toMatch(/run: cargo test --locked .* win32_ -- --test-threads=1/);
});

test('every action in both workflows is pinned to a full commit SHA', () => {
  for (const yml of [ci, rel]) {
    const uses = usesOf(yml);
    expect(uses.length).toBeGreaterThan(3);
    for (const u of uses) expect(u.ref, u.name).toMatch(/^[0-9a-f]{40}$/);
  }
});

test('both workflows pin each action to the same commit', () => {
  const pinned = new Map(usesOf(rel).map((u) => [u.name, u.ref]));
  for (const u of usesOf(ci)) {
    if (pinned.has(u.name)) expect(u.ref, u.name).toBe(pinned.get(u.name));
  }
});

// M38: these commits are the node20 releases replaced on 2026-10-25.
test('no workflow still pins a node20 release of an action', () => {
  const node20 = [
    '11d5960a326750d5838078e36cf38b85af677262',
    '49933ea5288caeca8642d1e84afbd3f7d6820020',
    'ea165f8d65b6e75b540449e92b4886f43607fa02',
    'd3f86a106a0bac45b974a628896c90dbdf5c8093',
    '3bb12739c298aeb8a4eeaf626c5b8d85266b0e65',
    '69366f33c96575abad1ee0dba8212993eecbe998',
  ];
  for (const yml of [ci, rel]) for (const sha of node20) expect(yml).not.toContain(sha);
});
