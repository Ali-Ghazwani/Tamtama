import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';
import * as csstree from 'css-tree';

// The browser's own `[hidden]{display:none}` is the weakest rule there is: any
// author rule that sets `display` wins over it. `.row{display:flex}`,
// `.btn{display:inline-flex}`, `.row .lbl span{display:block}` and `.w` all
// did, so `el.hidden = true` left the Discard button, the language and key
// warnings and the pre-boot widget on screen. jsdom forces `hidden` to
// display:none itself, so the cascade is checked on the stylesheet source.

// Every page loads styles.css, which @imports the rest in order.
function loadedCss() {
  const root = readFileSync('src/styles.css', 'utf8');
  const files = [...root.matchAll(/@import '\.\/(styles\/[^']+)'/g)].map((m) => m[1]);
  return files.map((file) => ({ file, css: readFileSync(`src/${file}`, 'utf8') }));
}

function displayRules() {
  const rules = [];
  for (const { file, css } of loadedCss()) {
    csstree.walk(csstree.parse(css), {
      visit: 'Rule',
      enter(node) {
        const selector = csstree.generate(node.prelude);
        node.block.children.forEach((decl) => {
          if (decl.type !== 'Declaration' || decl.property !== 'display') return;
          rules.push({
            file,
            selector,
            value: csstree.generate(decl.value).trim(),
            important: Boolean(decl.important),
          });
        });
      },
    });
  }
  return rules;
}

describe('the hidden attribute always hides', () => {
  const rules = displayRules();

  it('every page has one global [hidden]{display:none !important}', () => {
    const global = rules.filter((r) => r.selector === '[hidden]');
    expect(global).toEqual([
      expect.objectContaining({ value: 'none', important: true }),
    ]);
    const html = ['src/index.html', 'src/widget.html', 'src/menu.html'];
    for (const page of html) {
      expect(readFileSync(page, 'utf8'), page).toContain('href="./styles.css"');
    }
  });

  it('no other rule sets display with !important, so nothing outranks it', () => {
    const rivals = rules.filter((r) => r.important && r.selector !== '[hidden]');
    expect(rivals).toEqual([]);
  });

  it('no per-component copies of the rule remain', () => {
    const copies = rules.filter((r) => r.selector !== '[hidden]' && /\[hidden\]/.test(r.selector));
    expect(copies).toEqual([]);
  });
});
