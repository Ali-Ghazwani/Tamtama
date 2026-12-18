import { readFileSync } from 'node:fs';
import { test, expect } from 'vitest';

test('SECURITY.md documents the withGlobalTauri bridge', () => {
  const sec = readFileSync('SECURITY.md', 'utf8');
  expect(sec).toContain('withGlobalTauri');
  expect(sec).toContain('__TAURI__');
});

test('SECURITY.md discloses the HTTP proxy policy', () => {
  const sec = readFileSync('SECURITY.md', 'utf8');
  expect(sec).toContain('HTTPS_PROXY');
  expect(sec).toContain('system proxy');
  expect(sec).toContain('WebSocket connections do not use a proxy');
});
