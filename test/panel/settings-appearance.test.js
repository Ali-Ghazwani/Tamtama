import { describe, it, expect, beforeEach, vi } from 'vitest';

const setAutostart = vi.fn();
const saveConfig = vi.fn();

vi.mock('../../src/core/api.js', () => ({
  api: {
    setAutostart: (...args) => setAutostart(...args),
    saveConfig: (...args) => saveConfig(...args),
  },
}));

vi.mock('../../src/core/theme.js', () => ({ applyTheme: vi.fn() }));

const { setStartWithWindows } = await import('../../src/panel/views/settings.js');
const { getState, setState } = await import('../../src/core/store.js');

// The Appearance page saves each change at once. "Start with Windows" keeps
// its own order: Windows first, then the file, and a failed file write undoes
// the OS side, so the registry and config.json never disagree.
function renderSwitch(checked) {
  document.body.innerHTML = `
    <button id="sw-start-windows" aria-checked="${checked}"></button>
    <div id="toast-stack"></div>
  `;
}

describe('Start with Windows saves at once', () => {
  beforeEach(() => {
    setAutostart.mockReset();
    saveConfig.mockReset();
    setState({ config: { general: { autostart: false, theme: 'dark', locale: 'ar' }, voice: {} } });
  });

  it('stores the value only after the OS accepted it', async () => {
    renderSwitch(false);
    setAutostart.mockResolvedValue(undefined);
    saveConfig.mockResolvedValue({});

    await expect(setStartWithWindows(true)).resolves.toBe(true);

    expect(setAutostart).toHaveBeenCalledWith(true);
    expect(saveConfig).toHaveBeenCalledWith({ general: { autostart: true } });
    expect(setAutostart.mock.invocationCallOrder[0]).toBeLessThan(saveConfig.mock.invocationCallOrder[0]);
    expect(getState().config.general.autostart).toBe(true);
    expect(document.getElementById('sw-start-windows').getAttribute('aria-checked')).toBe('true');
  });

  it('a refused OS change writes nothing and puts the switch back', async () => {
    renderSwitch(false);
    setAutostart.mockRejectedValue(new Error('access denied'));

    await expect(setStartWithWindows(true)).resolves.toBe(false);

    expect(saveConfig).not.toHaveBeenCalled();
    expect(getState().config.general.autostart).toBe(false);
    expect(document.getElementById('sw-start-windows').getAttribute('aria-checked')).toBe('false');
  });

  it('does nothing when the value did not change', async () => {
    renderSwitch(false);
    await setStartWithWindows(false);
    expect(setAutostart).not.toHaveBeenCalled();
    expect(saveConfig).not.toHaveBeenCalled();
  });

  it('rolls back the OS registration when the config save fails', async () => {
    renderSwitch(false);
    setAutostart.mockResolvedValue(undefined);
    saveConfig.mockRejectedValue(new Error('network down'));

    await expect(setStartWithWindows(true)).resolves.toBe(false);

    expect(setAutostart).toHaveBeenNthCalledWith(1, true);
    expect(setAutostart).toHaveBeenNthCalledWith(2, false);
    expect(getState().config.general.autostart).toBe(false);
    expect(document.getElementById('sw-start-windows').getAttribute('aria-checked')).toBe('false');
  });

  it('covers UI-scale range 0.8 to 2.0 and populates stored values correctly (L-18)', async () => {
    const { readFileSync } = await import('node:fs');
    const indexHtml = readFileSync('src/index.html', 'utf8');
    const selectMatch = indexHtml.match(/<select id="cfg-ui-scale"[^>]*>([\s\S]*?)<\/select>/);
    expect(selectMatch).not.toBeNull();
    const selectHtml = selectMatch[1];
    expect(selectHtml).toContain('value="0.8"');
    expect(selectHtml).toContain('value="2"');

    const { populateFormValues } = await import('../../src/panel/views/settings.js');
    setState({ config: { general: { uiScale: 0.8, theme: 'dark', locale: 'en' }, voice: {}, ai: {} } });
    document.body.innerHTML = `
      <div id="theme-tiles"><button class="tile" data-theme-val="dark"></button></div>
      <select id="cfg-locale-select"><option value="en">en</option></select>
      <select id="cfg-ui-scale">
        <option value="0.8">80%</option>
        <option value="1">100%</option>
        <option value="2">200%</option>
      </select>
      <button id="sw-auto-copy"></button>
      <button id="sw-start-windows"></button>
      <button id="sw-auto-paste"></button>
      <button id="sw-show-widget"></button>
    `;
    populateFormValues();
    expect(document.getElementById('cfg-ui-scale').value).toBe('0.8');
  });
});
