import { describe, it, expect, beforeEach, vi, afterEach } from 'vitest';
import { readFileSync } from 'node:fs';

const DOM = `
  <select id="cfg-locale-select"><option value="en" selected>en</option></select>
  <button id="sw-save-recents" aria-checked="true"></button>
  <div id="toast-stack"></div>
`;

let settings;
let store;

beforeEach(async () => {
  vi.resetModules();
  settings = await import('../../src/panel/views/settings.js');
  store = await import('../../src/core/store.js');
  document.body.innerHTML = DOM;
});

afterEach(() => {
  vi.restoreAllMocks();
});

const checked = () => document.getElementById('sw-save-recents').getAttribute('aria-checked');

describe('keep recent dictations', () => {
  it('ships switched on', () => {
    const page = new DOMParser().parseFromString(readFileSync('src/index.html', 'utf8'), 'text/html');
    expect(page.getElementById('sw-save-recents').getAttribute('aria-checked')).toBe('true');
  });

  it('is off only for an explicit false', () => {
    store.setState({ config: { general: { saveRecents: false }, voice: {} } });
    settings.populateFormValues();
    expect(checked()).toBe('false');

    store.setState({ config: { general: {}, voice: {} } });
    settings.populateFormValues();
    expect(checked()).toBe('true');
  });

  it('says the text is not kept when nothing receives or stores it', () => {
    expect(settings.resolveOutputLabel(false, false, true)).toBe('dash.outputRecentOnly');
    expect(settings.resolveOutputLabel(false, false, false)).toBe('dash.outputNowhere');
    expect(settings.resolveOutputLabel(true, false, false)).toBe('dash.outputPaste');
  });
});
