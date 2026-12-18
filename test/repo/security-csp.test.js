import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';

const SECURITY = readFileSync('SECURITY.md', 'utf8');
const CONF = JSON.parse(readFileSync('src-tauri/tauri.conf.json', 'utf8'));
const CSP = CONF.app.security.csp;

describe('SECURITY.md justifies every CSP deviation', () => {
  it('has the section, and every non-self directive token is justified', () => {
    expect(SECURITY).toContain('## Content Security Policy');
    for (const token of ['blob:', "'unsafe-inline'", 'data:', 'ipc:']) {
      expect(CSP, `tauri.conf.json CSP must still contain ${token}`).toContain(token);
      expect(SECURITY, `SECURITY.md must justify ${token}`).toContain(token);
    }
  });
  it('the hardened extras are credited', () => {
    for (const token of ["object-src 'none'", "frame-ancestors 'none'"]) {
      expect(CSP).toContain(token);
      expect(SECURITY).toContain(token);
    }
  });
});

// H6: the old checks only looked for four tokens, so a new `connect-src *`, an
// `unsafe-eval` or a dropped directive passed. Parse the policy and compare
// every directive and source exactly.
function parseCsp(policy) {
  const directives = new Map();
  for (const part of policy.split(';')) {
    const [name, ...sources] = part.trim().split(/\s+/);
    if (!name) continue;
    expect(directives.has(name), `duplicate directive ${name}`).toBe(false);
    directives.set(name, sources);
  }
  return directives;
}

describe('the CSP is exactly the audited policy', () => {
  it('has exactly these directives with exactly these sources', () => {
    const expected = {
      'default-src': ["'self'"],
      'script-src': ["'self'"],
      'worker-src': ["'self'", 'blob:'],
      'style-src': ["'self'", "'unsafe-inline'"],
      'img-src': ["'self'", 'data:', 'blob:'],
      'media-src': ["'self'", 'blob:'],
      'connect-src': ["'self'", 'ipc:', 'http://ipc.localhost'],
      'object-src': ["'none'"],
      'base-uri': ["'self'"],
      'form-action': ["'none'"],
      'frame-ancestors': ["'none'"],
    };
    expect(Object.fromEntries(parseCsp(CSP))).toEqual(expected);
  });

  it('allows no wildcard, scheme-wide network source or script eval', () => {
    for (const [name, sources] of parseCsp(CSP)) {
      for (const source of sources) {
        expect(source, `${name}`).not.toBe('*');
        expect(source, `${name}`).not.toMatch(/^(https?|wss?|ftp):$/);
        expect(source, `${name}`).not.toBe("'unsafe-eval'");
        expect(source, `${name}`).not.toBe("'wasm-unsafe-eval'");
      }
    }
    expect(parseCsp(CSP).get('script-src')).toEqual(["'self'"]);
  });
});
