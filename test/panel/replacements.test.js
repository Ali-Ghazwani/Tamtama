// Feature B: the Corrections editor on the Voice & AI page.
import { describe, it, expect, vi } from 'vitest';

let view;
let store;
let invoked;

const tick = () => new Promise((r) => setTimeout(r, 0));
const saves = () => invoked.filter((c) => c.cmd === 'update_config').map((c) => c.args.patch);

const RULES = [
  { from: 'github', to: 'GitHub', enabled: true },
  { from: 'سوبابيس', to: 'Supabase', enabled: true },
];

async function setup(voice = {}) {
  vi.resetModules();
  invoked = [];
  document.body.innerHTML = `
    <input id="repl-new-from"><input id="repl-new-to"><button id="btn-repl-add"></button>
    <div id="repl-list"></div><span id="repl-empty"></span>
    <button id="sw-repl-loose" role="switch"></button>
    <button id="sw-repl-prefixes" role="switch"></button>
    <button id="sw-vocab-llm" role="switch"></button>
    <button id="sw-auto-learn" role="switch"></button>
    <div id="toast-stack" hidden></div>`;
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        invoked.push({ cmd, args });
        if (cmd === 'update_config') return { voice: { ...store.getState().config.voice, ...args.patch.voice } };
        return null;
      },
    },
    event: { listen: async () => () => {}, emit: async () => {}, emitTo: async () => {} },
  };
  store = await import('../../src/core/store.js');
  store.setState({ config: { voice: { replacements: RULES, ...voice } } });
  view = await import('../../src/panel/views/replacements.js');
  view.initReplacements();
}

describe('the corrections list', () => {
  it('shows one row per rule and hides the empty note', async () => {
    await setup();
    expect(document.querySelectorAll('#repl-list .repl-row')).toHaveLength(2);
    expect(document.getElementById('repl-from-1').value).toBe('سوبابيس');
    expect(document.getElementById('repl-to-1').value).toBe('Supabase');
    expect(document.getElementById('repl-empty').hidden).toBe(true);
  });

  it('shows the empty note with no rules', async () => {
    await setup({ replacements: [] });
    expect(document.getElementById('repl-empty').hidden).toBe(false);
  });

  it('paints the letter switches from the config, loose on by default', async () => {
    await setup();
    expect(document.getElementById('sw-repl-loose').getAttribute('aria-checked')).toBe('true');
    expect(document.getElementById('sw-repl-prefixes').getAttribute('aria-checked')).toBe('false');
  });
});

describe('saving corrections', () => {
  it('adds a new rule first and clears the fields', async () => {
    await setup();
    document.getElementById('repl-new-from').value = ' next js ';
    document.getElementById('repl-new-to').value = 'Next.js';
    document.getElementById('btn-repl-add').click();
    await tick();
    expect(saves()[0].voice.replacements[0]).toEqual({ from: 'next js', to: 'Next.js', enabled: true });
    expect(saves()[0].voice.replacements).toHaveLength(3);
    expect(document.getElementById('repl-new-from').value).toBe('');
  });

  it('a new rule for the same heard word replaces the old one', async () => {
    await setup();
    await view.addReplacement('GitHub', 'Github Inc');
    const next = saves()[0].voice.replacements;
    expect(next).toHaveLength(2);
    expect(next[0]).toEqual({ from: 'GitHub', to: 'Github Inc', enabled: true });
  });

  it('an empty heard field saves nothing', async () => {
    await setup();
    document.getElementById('btn-repl-add').click();
    await tick();
    expect(saves()).toHaveLength(0);
  });

  it('emptying the heard side of a row removes it', async () => {
    await setup();
    const input = document.getElementById('repl-from-0');
    input.value = '  ';
    input.dispatchEvent(new Event('change'));
    await tick();
    expect(saves()[0].voice.replacements).toEqual([RULES[1]]);
  });

  it('the row switch turns one rule off', async () => {
    await setup();
    document.querySelector('#repl-list .repl-row .switch').click();
    await tick();
    expect(saves()[0].voice.replacements[0].enabled).toBe(false);
  });

  it('remove drops the rule', async () => {
    await setup();
    document.querySelectorAll('#repl-list .repl-row .btn')[1].click();
    await tick();
    expect(saves()[0].voice.replacements).toEqual([RULES[0]]);
  });

  it('sending the terms to the text model is off by default and saves its own leaf', async () => {
    await setup();
    const sw = document.getElementById('sw-vocab-llm');
    expect(sw.getAttribute('aria-checked')).toBe('false');
    sw.click();
    await tick();
    expect(saves()).toEqual([{ voice: { vocabularyToTextModel: true } }]);
    expect(sw.getAttribute('aria-checked')).toBe('true');
  });

  it('learning from other apps is off by default and saves its own leaf', async () => {
    await setup();
    const sw = document.getElementById('sw-auto-learn');
    expect(sw.getAttribute('aria-checked')).toBe('false');
    sw.click();
    await tick();
    expect(saves()).toEqual([{ voice: { autoLearn: true } }]);
    expect(sw.getAttribute('aria-checked')).toBe('true');
  });

  it('the letter switches save their own leaf', async () => {
    await setup();
    document.getElementById('sw-repl-loose').click();
    await tick();
    document.getElementById('sw-repl-prefixes').click();
    await tick();
    expect(saves()).toEqual([
      { voice: { replaceLooseLetters: false } },
      { voice: { replaceArabicPrefixes: true } },
    ]);
  });
});
