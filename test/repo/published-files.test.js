import { readFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { describe, it, expect } from 'vitest';

// The repository and the installer are both public. This guards what each one
// carries: local-only notes, agent files, secrets and build output stay out of
// git, and the installer ships only the app and its license texts.

const gitList = spawnSync('git', ['ls-files', '-z'], { encoding: 'utf8' });
const TRACKED = gitList.status === 0 ? gitList.stdout.split('\0').filter(Boolean) : null;

const GITIGNORE = readFileSync('.gitignore', 'utf8');
const TAURI_CONF = JSON.parse(readFileSync('src-tauri/tauri.conf.json', 'utf8'));
const VITE_CONFIG = readFileSync('vite.config.js', 'utf8');

// Kept on the maintainer's machine only; never part of the public tree.
const LOCAL_ONLY = ['/design/', '/docs/adr/', '/docs/architecture.md', '/docs/design-parity.md'];

const FORBIDDEN = [
  [/^design\//, 'local design notes'],
  [/^docs\/adr\//, 'local decision records'],
  [/^docs\/architecture\.md$/, 'local architecture notes'],
  [/^docs\/design-parity\.md$/, 'local design-parity notes'],
  [/(^|\/)\.claude\//, 'agent session files'],
  [/(^|\/)(CLAUDE|AGENTS)\.md$/i, 'agent instructions'],
  [/(^|\/)\.env(\.(?!example$|template$|sample$)[^/]+)?$/, 'environment secrets'],
  [/\.(pem|key|pfx|p12)$/i, 'keys or certificates'],
  [/(^|\/)config\.json$/, 'local app config with sealed keys'],
  [/\.(log|exe|pdb)$/i, 'logs or binaries'],
  [/(^|\/)(dist|coverage|node_modules|target|test-results|playwright-report)\//, 'build or test output'],
];

describe('only public files are published', () => {
  it.skipIf(TRACKED === null)('tracks no local-only, agent, secret or build file', () => {
    expect(TRACKED.length).toBeGreaterThan(0);
    const leaks = [];
    for (const path of TRACKED) {
      for (const [pattern, why] of FORBIDDEN) {
        if (pattern.test(path)) leaks.push(`${path} (${why})`);
      }
    }
    expect(leaks, 'these files must not be committed').toEqual([]);
  });

  it('keeps the local-only notes ignored, so a stray `git add .` cannot publish them', () => {
    const rules = GITIGNORE.split(/\r?\n/).map((line) => line.trim());
    for (const entry of [...LOCAL_ONLY, '.claude/', '.env', 'config.json']) {
      expect(rules, `.gitignore must list ${entry}`).toContain(entry);
    }
  });

  it('bundles only the license texts next to the app', () => {
    const shipped = Object.values(TAURI_CONF.bundle.resources || {}).sort();
    expect(shipped).toEqual(['LICENSE', 'OFL.txt', 'THIRD-PARTY-NOTICES.md']);
  });

  it('builds the frontend without source maps', () => {
    expect(VITE_CONFIG).toMatch(/sourcemap:\s*false/);
  });
});
