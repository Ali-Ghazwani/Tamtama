// 4.11: only the speech key said how it is stored; the text key, which is
// sealed the same way, said nothing. Both now carry the note, and a screen
// reader hears it with the field.
import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';

const HTML = readFileSync('src/index.html', 'utf8');

describe('the key storage note (4.11)', () => {
  for (const slot of ['stt', 'text']) {
    it(`the ${slot} key field describes itself with it`, () => {
      const input = new RegExp(`<input[^>]*id="cfg-${slot}-key"[^>]*>`).exec(HTML)[0];
      expect(input).toMatch(new RegExp(`aria-describedby="cfg-${slot}-key-note"`));
      expect(HTML).toMatch(new RegExp(`<div class="hint" id="cfg-${slot}-key-note" data-i18n="set.dpapiNote">`));
    });
  }
});
