import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';
import { SILENCE_ABSOLUTE_FLOOR } from '../../src/audio/auto-stop.js';
import { SILENCE_ABSOLUTE_FLOOR as CANONICAL } from '../../src/audio/convert.js';

const AUTO_STOP = readFileSync('src/audio/auto-stop.js', 'utf8');

describe('the silence floor is defined once (F16-L3)', () => {
  it('auto-stop re-exports the canonical constant', () => {
    expect(SILENCE_ABSOLUTE_FLOOR).toBe(CANONICAL);
    expect(SILENCE_ABSOLUTE_FLOOR).toBe(0.004);
  });
  it('no second hand-written literal remains', () => {
    expect(AUTO_STOP).not.toMatch(/SILENCE_ABSOLUTE_FLOOR\s*=\s*0\.004/);
    expect(AUTO_STOP).toContain("from './convert.js'");
  });
});
