import { describe, it, expect, beforeEach, vi, afterEach } from 'vitest';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';

const APPEARANCE_DOM = `
  <div id="theme-tiles"><button class="tile" data-theme-val="dark" aria-pressed="true"></button></div>
  <select id="cfg-locale-select"><option value="en" selected>en</option></select>
  <select id="cfg-ui-scale"><option value="1">100%</option></select>
  <button id="sw-auto-copy" aria-checked="true"></button>
  <button id="sw-auto-paste" aria-checked="true"></button>
  <button id="sw-auto-enter" aria-checked="true"></button>
  <button id="sw-start-windows" aria-checked="false"></button>
  <button id="sw-show-widget" aria-checked="true"></button>
  <div id="toast-stack"></div>
`;

let settings;
let store;
let invoked;

function setTauri() {
  invoked = [];
  globalThis.window = globalThis.window || {};
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        invoked.push({ cmd, args });
        if (cmd === 'get_config') return store.getState().config || {};
        if (cmd === 'is_widget_visible') return true;
        return {};
      },
    },
    event: { emit: async () => {} },
  };
}

beforeEach(async () => {
  vi.resetModules();
  settings = await import('../../src/panel/views/settings.js');
  store = await import('../../src/core/store.js');
  document.body.innerHTML = APPEARANCE_DOM;
  setTauri();
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe('auto-Enter settings', () => {
  it('the switch exists in the shipped markup, defaulting to off, right under auto-paste', () => {
    const html = readFileSync('src/index.html', 'utf8');
    expect(html).toContain('id="sw-auto-enter"');
    const dom = new JSDOM(html);
    const sw = dom.window.document.getElementById('sw-auto-enter');
    expect(sw.getAttribute('aria-checked')).toBe('false');
    // The row sits directly after the auto-paste row it extends, in the same
    // System card, so the two delivery options read as one group.
    const ids = [...sw.closest('.card').querySelectorAll('button.switch')].map((b) => b.id);
    expect(ids.indexOf('sw-auto-enter')).toBe(ids.indexOf('sw-auto-paste') + 1);
  });

  it('populates on only from an explicit true', () => {
    store.setState({ config: { general: { autoEnter: true }, voice: {} } });
    settings.populateFormValues();
    expect(document.getElementById('sw-auto-enter').getAttribute('aria-checked')).toBe('true');

    store.setState({ config: { general: { autoEnter: false }, voice: {} } });
    settings.populateFormValues();
    expect(document.getElementById('sw-auto-enter').getAttribute('aria-checked')).toBe('false');
  });

  it('an older config (no autoEnter key) populates as off', () => {
    // The inverse of autoPaste's missing-key rule: Enter acts on the user's
    // behalf (submits messages, runs commands), so absence must mean OFF.
    store.setState({ config: { general: {}, voice: {} } });
    settings.populateFormValues();
    expect(document.getElementById('sw-auto-enter').getAttribute('aria-checked')).toBe('false');
  });

  it('flipping the switch saves it at once', async () => {
    store.setState({ config: { general: { autoEnter: true }, voice: {} } });
    settings.populateFormValues();
    settings.initSettings();
    document.getElementById('sw-auto-enter').dispatchEvent(new Event('click'));
    await new Promise((r) => setTimeout(r, 0));

    const patch = invoked.find((c) => c.cmd === 'update_config')?.args?.patch;
    expect(patch).toEqual({ general: { autoEnter: false } });
    expect(store.getState().config.general.autoEnter).toBe(false);
  });

  it('a failed save puts the switch back', async () => {
    store.setState({ config: { general: { autoEnter: false }, voice: {} } });
    settings.populateFormValues();
    settings.initSettings();
    const base = window.__TAURI__.core.invoke;
    window.__TAURI__.core.invoke = async (cmd, args) => {
      if (cmd === 'update_config') throw new Error('disk full');
      return base(cmd, args);
    };
    document.getElementById('sw-auto-enter').dispatchEvent(new Event('click'));
    await new Promise((r) => setTimeout(r, 0));

    expect(document.getElementById('sw-auto-enter').getAttribute('aria-checked')).toBe('false');
    expect(store.getState().config.general.autoEnter).toBe(false);
  });
});
