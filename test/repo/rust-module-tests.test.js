import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';

describe('no Rust module is a zero-test island', () => {
  const FILES = [
    'src-tauri/src/tray.rs',
    'src-tauri/src/window/ring.rs',
    'src-tauri/src/window/winapi.rs',
  ];
  it.each(FILES)('%s carries a test block', (file) => {
    expect(readFileSync(file, 'utf8')).toContain('#[cfg(test)]');
  });
});
