import { readFileSync } from 'node:fs';
import { test, expect } from 'vitest';

// F-31: the Privacy page said transcripts "are never sent to a server" (the
// text goes to the text provider in Rewrite/Technical/Structured modes and for
// translation, PRIVACY.md and SECURITY.md say so), titled the page "complete
// security" in Arabic, and said audio is "streamed" for upload providers too.
test('the privacy copy makes no claim the product does not keep', async () => {
  const { DICTIONARY } = await import('../../src/i18n/dictionary.js');
  const html = readFileSync('src/index.html', 'utf8');
  for (const locale of ['ar', 'en']) {
    const d = DICTIONARY[locale];
    expect(d['dash.privacyTitle']).not.toContain('التام');
    expect(d['dash.privacyTranscriptsBody']).not.toMatch(/never sent to a server|لا تُرسل إلى أي خادم/);
    expect(d['dash.privacyAudioBody']).not.toMatch(/streamed straight|مباشرةً إلى/);
  }
  expect(DICTIONARY.en['dash.privacyTranscriptsBody']).toContain('text provider');
  expect(DICTIONARY.ar['dash.privacyTranscriptsBody']).toContain('مزوّد النص');
  expect(html).not.toContain('never sent to a server');
  expect(html).not.toContain('streamed straight');
});
