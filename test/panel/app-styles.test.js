// Feature A: the "Style per app" editor on the Appearance page.
import { describe, it, expect, beforeEach, vi } from 'vitest';

let view;
let store;
let invoked;
let saveReply;

const tick = () => new Promise((r) => setTimeout(r, 0));
const saves = () => invoked.filter((c) => c.cmd === 'update_config').map((c) => c.args.patch);

const RULES = [
  { enabled: true, exe: ['slack.exe'], style: 'work', mode: '', autoEnter: '' },
  { enabled: true, exe: ['*'], style: 'neutral', mode: '', autoEnter: '' },
];

async function setup(voice = {}) {
  vi.resetModules();
  invoked = [];
  saveReply = null;
  document.body.innerHTML = `
    <button id="sw-app-styles" role="switch" aria-checked="false"></button>
    <div id="app-rules"></div>
    <button id="btn-app-rule-add"></button>
    <button id="btn-app-rules-reset"></button>
    <datalist id="app-names-list"></datalist>
    <div id="toast-stack" hidden></div>`;
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        invoked.push({ cmd, args });
        if (cmd === 'update_config') {
          const v = args.patch.voice;
          return { voice: saveReply ?? { ...v, appRules: Array.isArray(v.appRules) ? v.appRules : RULES } };
        }
        if (cmd === 'seen_app_names') return ['code.exe', 'slack.exe'];
        return null;
      },
    },
    event: { listen: async () => () => {}, emit: async () => {}, emitTo: async () => {} },
  };
  store = await import('../../src/core/store.js');
  store.setState({ config: { voice: { appStylesEnabled: false, appRules: RULES, ...voice } } });
  view = await import('../../src/panel/views/app-styles.js');
  view.initAppStyles();
}

describe('parseApps', () => {
  it('lower-cases, trims and adds .exe', async () => {
    await setup();
    expect(view.parseApps(' Slack, outlook.EXE ,\n,code ')).toEqual(['slack.exe', 'outlook.exe', 'code.exe']);
  });

  it('keeps the catch-all as it is', async () => {
    await setup();
    expect(view.parseApps('*')).toEqual(['*']);
  });
});

describe('the rule list', () => {
  beforeEach(() => setup());

  it('shows one row per rule and names the catch-all', async () => {
    const { t } = await import('../../src/i18n/index.js');
    const rows = document.querySelectorAll('#app-rules .app-rule');
    expect(rows).toHaveLength(2);
    expect(document.getElementById('app-rule-apps-0').value).toBe('slack.exe');
    expect(rows[1].querySelector('input')).toBeNull();
    expect(t('appStyle.anyApp')).not.toBe('appStyle.anyApp');
    expect(rows[1].querySelector('b').textContent).toBe(t('appStyle.anyApp'));
  });

  it('marks the list off while the feature is off', () => {
    expect(document.getElementById('app-rules').hasAttribute('data-off')).toBe(true);
  });

  it('warns about the cost only for a mode that calls the text model', () => {
    expect(view.ruleCostsTextCall({ mode: '' })).toBe(false);
    expect(view.ruleCostsTextCall({ mode: 'raw' })).toBe(false);
    expect(view.ruleCostsTextCall({ mode: 'rewrite' })).toBe(true);
    expect(document.querySelector('.app-rule-cost')).toBeNull();
  });
});

describe('saving', () => {
  it('the switch saves the flag and the list turns on', async () => {
    await setup();
    document.getElementById('sw-app-styles').click();
    await tick();
    expect(saves()[0]).toEqual({ voice: { appStylesEnabled: true } });
    expect(document.getElementById('sw-app-styles').getAttribute('aria-checked')).toBe('true');
    expect(document.getElementById('app-rules').hasAttribute('data-off')).toBe(false);
  });

  it('editing the apps saves the parsed names', async () => {
    await setup();
    const input = document.getElementById('app-rule-apps-0');
    input.value = 'Slack, Teams';
    input.dispatchEvent(new Event('change'));
    await tick();
    expect(saves()[0].voice.appRules[0].exe).toEqual(['slack.exe', 'teams.exe']);
  });

  it('emptying the apps removes the rule', async () => {
    await setup();
    const input = document.getElementById('app-rule-apps-0');
    input.value = ' ';
    input.dispatchEvent(new Event('change'));
    await tick();
    expect(saves()[0].voice.appRules).toEqual([RULES[1]]);
  });

  it('a mode that calls the text model shows the cost warning after the save', async () => {
    await setup();
    const mode = document.getElementById('app-rule-mode-0');
    mode.value = 'rewrite';
    mode.dispatchEvent(new Event('change'));
    await tick();
    expect(saves()[0].voice.appRules[0].mode).toBe('rewrite');
    expect(document.querySelectorAll('.app-rule-cost')).toHaveLength(1);
  });

  it('a new rule goes before the catch-all', async () => {
    await setup();
    document.getElementById('btn-app-rule-add').click();
    await tick();
    const next = saves()[0].voice.appRules;
    expect(next).toHaveLength(3);
    expect(next[1].exe).toEqual(['notepad.exe']);
    expect(next[2].exe).toEqual(['*']);
  });

  it('reset sends the reset word, not null', async () => {
    await setup();
    document.getElementById('btn-app-rules-reset').click();
    await tick();
    expect(saves()[0]).toEqual({ voice: { appRules: 'default' } });
    expect(store.getState().config.voice.appRules).toEqual(RULES);
  });

  it('a failed save keeps the stored rules', async () => {
    await setup();
    window.__TAURI__.core.invoke = async () => { throw new Error('disk full'); };
    document.getElementById('btn-app-rule-add').click();
    await tick();
    await tick();
    expect(store.getState().config.voice.appRules).toEqual(RULES);
    expect(document.querySelectorAll('#app-rules .app-rule')).toHaveLength(2);
  });
});

describe('the app-name picker', () => {
  it('fills from the names seen this session on focus', async () => {
    await setup();
    document.getElementById('app-rule-apps-0').dispatchEvent(new Event('focus'));
    await tick();
    const values = [...document.querySelectorAll('#app-names-list option')].map((o) => o.value);
    expect(values).toEqual(['code.exe', 'slack.exe']);
  });
});
