// R-18: with the Interface size a real page zoom, a large size is a narrow
// CSS viewport. The rail turns into a top bar below 1000 px and rows stack
// below 640 px, so 175% and 200% no longer cut Voice & AI off.
import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';

function mediaBlock(css, query) {
  const start = css.indexOf(`@media (${query})`);
  expect(start).toBeGreaterThan(-1);
  let depth = 0;
  for (let i = css.indexOf('{', start); i < css.length; i++) {
    if (css[i] === '{') depth++;
    if (css[i] === '}' && --depth === 0) return css.slice(start, i + 1);
  }
  throw new Error('unclosed block');
}

describe('the panel reflows when the CSS viewport narrows', () => {
  it('below 1000 px the page list is a sideways-scrolling row', () => {
    const block = mediaBlock(readFileSync('src/styles/shell.css', 'utf8'), 'max-width: 1000px');
    expect(block).toMatch(/\.nav\{[^}]*flex-direction:row[^}]*overflow-x:auto/);
    // The footer holds the shortcut state and the language switch; it stays.
    expect(block).not.toMatch(/\.rail-foot\{[^}]*display:none/);
  });

  it('below 640 px a row stacks and the pipeline is one column', () => {
    const block = mediaBlock(readFileSync('src/styles/pages.css', 'utf8'), 'max-width: 640px');
    expect(block).toMatch(/\.row\{flex-wrap:wrap\}/);
    expect(block).toMatch(/\.row \.lbl\{flex-basis:100%\}/);
    expect(block).toMatch(/\.pipeline\{grid-template-columns:1fr\}/);
  });
});
