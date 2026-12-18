import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';

const DENY = readFileSync('src-tauri/deny.toml', 'utf8');
// cargo-audit reads src-tauri/.cargo/audit.toml, never deny.toml; the two
// audit-only advisories live there (deny's Windows target never sees them).
const AUDIT = readFileSync('src-tauri/.cargo/audit.toml', 'utf8');

describe('advisory tolerances are justified in-repo', () => {
  it('audit.toml lists and justifies the two audit-only advisories', () => {
    expect(AUDIT).toContain('"RUSTSEC-2024-0370"');
    expect(AUDIT).toContain('"RUSTSEC-2024-0429"');
    expect(AUDIT).toContain('unmaintained, build-time only');
    expect(AUDIT).toContain('Linux-graph-only');
  });

  it('every ignored advisory carries a dated review marker', () => {
    // cargo-deny has no expiry field for ignores, so the expiry lives as a
    // dated comment beside each entry: a new ignore without one fails here,
    // and a stale date is at least visible at a glance.
    for (const file of [DENY, AUDIT]) {
      const lines = file.split('\n');
      for (const [i, line] of lines.entries()) {
        for (const m of line.matchAll(/"(RUSTSEC-\d{4}-\d{4})"/g)) {
          const window = lines.slice(Math.max(0, i - 15), i).join('\n');
          expect(
            window,
            `${m[1]} ignore lacks a '# reviewed: YYYY-MM-DD' marker`
          ).toMatch(/#\s*reviewed:\s*\d{4}-\d{2}-\d{2}/);
        }
      }
    }
  });
});
