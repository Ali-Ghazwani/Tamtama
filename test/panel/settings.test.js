import { describe, it, expect } from 'vitest';
import { STT_PRESETS } from '../../src/core/providers.js';
import { connectionFieldOk } from '../../src/panel/views/settings.js';
import { APP_DEFAULT_TEXT_MODEL } from '../../src/core/defaults.js';
import { readFileSync } from 'node:fs';
import { readModuleSource, readRustSource } from '../helpers/source.js';

const SETTINGS_JS = readModuleSource('src/panel/views/settings.js');

describe('settings panel', () => {
  describe('STT and Text model sanity check', () => {
    it('ensures OpenAI in STT_PRESETS uses whisper-1', () => {
      const openaiStt = STT_PRESETS.find((p) => p.id === 'openai');
      expect(openaiStt).toBeDefined();
      expect(openaiStt.model).toBe('whisper-1');
    });
  });

  describe('pipeline status helpers', () => {
    it('resolveOutputLabel reflects auto-paste setting', async () => {
      const { resolveOutputLabel, resolveMicPillState, isAutoPasteEnabled } = await import('../../src/panel/views/settings.js');
      // The paste puts the user's clipboard back afterwards, so a paste does
      // not leave the text there; only auto-copy does.
      expect(resolveOutputLabel(true, false)).toBe('dash.outputPaste');
      expect(resolveOutputLabel(true, true)).toBe('dash.outputClipboardPaste');
      expect(resolveOutputLabel(false, true)).toBe('dash.outputClipboard');
      expect(resolveOutputLabel(false, false)).toBe('dash.outputRecentOnly');
      expect(isAutoPasteEnabled(undefined)).toBe(true);
      expect(isAutoPasteEnabled({})).toBe(true);
      expect(isAutoPasteEnabled({ autoPaste: false })).toBe(false);
      expect(resolveMicPillState([], 'denied')).toEqual({ class: 'pill rec' });
    });

    it('resolveMicPillState maps permission and labeled devices', async () => {
      const { resolveMicPillState } = await import('../../src/panel/views/settings.js');
      expect(resolveMicPillState([], 'prompt')).toEqual({ class: 'pill muted' });
      expect(resolveMicPillState(
        [{ kind: 'audioinput', label: 'Headset Mic' }],
        'granted',
      )).toEqual({ class: 'pill ok' });
      expect(resolveMicPillState([], 'denied')).toEqual({ class: 'pill rec' });
    });

    it('resolveMicPillKey never uses dash.notReady for the microphone stage', async () => {
      const { resolveMicPillState, resolveMicPillKey } = await import('../../src/panel/views/settings.js');
      expect(resolveMicPillKey('prompt', resolveMicPillState([], 'prompt'))).toBe('dash.micAllow');
      expect(resolveMicPillKey(
        'granted',
        resolveMicPillState([{ kind: 'audioinput', label: 'Mic' }], 'granted'),
      )).toBe('dash.ready');
      expect(resolveMicPillKey('denied', resolveMicPillState([], 'denied'))).toBe('dash.micDenied');
      expect(resolveMicPillKey('prompt', resolveMicPillState([], 'prompt'))).not.toBe('dash.notReady');
    });

    it('resolveSttPillState puts API Key Needed on Speech, not the microphone', async () => {
      const { resolveSttPillState, KEY_SENTINEL } = await import('../../src/panel/views/settings.js');
      expect(resolveSttPillState({})).toEqual({ class: 'pill muted', key: 'dash.notReady' });
      expect(resolveSttPillState({ sttApiKey: '' })).toEqual({ class: 'pill muted', key: 'dash.notReady' });
      expect(resolveSttPillState({ sttApiKey: '   ' })).toEqual({ class: 'pill muted', key: 'dash.notReady' });
      expect(resolveSttPillState({ sttApiKey: KEY_SENTINEL, sttProvider: 'groq' })).toEqual({
        class: 'pill ok',
        key: null,
        provider: 'groq',
      });
      expect(resolveSttPillState({ sttApiKey: 'gsk_live', sttProvider: 'openai' })).toEqual({
        class: 'pill ok',
        key: null,
        provider: 'openai',
      });
    });

    it('never interpolates ai.sttProvider into an innerHTML template (XSS)', () => {
      // ai.sttProvider comes straight from config.json via get_config with no
      // server-side validation against the known provider list -- unlike
      // stt_base_url, which Rust's validate_base_url does check. A
      // hand-edited (or otherwise untrusted) config value must never be
      // interpolated into an innerHTML template literal, or a string like
      // "<img src=x onerror=...>" becomes markup/script inside the Tauri
      // webview, which has IPC access to the whole backend command surface.
      expect(SETTINGS_JS).not.toMatch(/\.innerHTML = `[^`]*\$\{sttState\.provider\}[^`]*`/);
    });
  });

  describe('text model defaults', () => {
    it('aligns frontend default with canonical preset', () => {
      expect(APP_DEFAULT_TEXT_MODEL).toBe('openai/gpt-oss-120b');
    });

    it('does not fall back to Groq preset on the save path', () => {
      expect(SETTINGS_JS).not.toMatch(/textModel\s*=.*llama-3\.3-70b-versatile/);
    });

    it('uses updateConnectionTestButtonsState in runConnectionTest, runSttTest, and runTextTest finally blocks', () => {
      expect(SETTINGS_JS).toMatch(/runConnectionTest[\s\S]*?finally\s*\{[\s\S]*?updateConnectionTestButtonsState\(\);/);
      expect(SETTINGS_JS).toMatch(/runSttTest[\s\S]*?finally\s*\{[\s\S]*?updateConnectionTestButtonsState\(\);/);
      expect(SETTINGS_JS).toMatch(/runTextTest[\s\S]*?finally\s*\{[\s\S]*?updateConnectionTestButtonsState\(\);/);
    });

    it('anchors runSttTest and runTextTest finally to their function bodies', () => {
      expect(SETTINGS_JS).toMatch(
        /export async function runSttTest\([\s\S]*?finally\s*\{\s*updateConnectionTestButtonsState\(\);/,
      );
      expect(SETTINGS_JS).toMatch(
        /export async function runTextTest\([\s\S]*?finally\s*\{\s*updateConnectionTestButtonsState\(\);/,
      );
    });

    it('omits defaultMode from Voice and AI save unless the mode control was edited', () => {
      expect(SETTINGS_JS).toMatch(/if \(voiceModeEdited\) \{\s*patch\.voice\.defaultMode = mode;/);
    });

    it('refreshes API key placeholders on locale change', () => {
      expect(SETTINGS_JS).toMatch(/applyI18n\(\);\s*refreshKeyPlaceholders\(\);/);
    });

    it('writes latency into state so overview pipeline can unhide it', () => {
      expect(SETTINGS_JS).toMatch(/setState\(\{ sttLatency: Number\(res\.sttLatency\) \}\)/);
    });
  });

  describe('connectionFieldOk', () => {
    it('returns false for empty or partial responses', () => {
      expect(connectionFieldOk({}, 'sttOk')).toBe(false);
      expect(connectionFieldOk({ ok: true }, 'sttOk')).toBe(false);
    });

    it('returns true only when the requested field is explicitly true', () => {
      expect(connectionFieldOk({ sttOk: true }, 'sttOk')).toBe(true);
      expect(connectionFieldOk({ sttOk: false }, 'sttOk')).toBe(false);
    });
  });

  describe('Datalist population and STT guards', () => {
    it('populates datalist with capped options', async () => {
      const { populateModelDatalist } = await import('../../src/panel/views/settings.js');
      document.body.innerHTML = '<datalist id="test-list"></datalist>';
      const models = Array.from({ length: 150 }, (_, i) => `model-${i}`);
      populateModelDatalist('test-list', models, 100);
      const datalist = document.getElementById('test-list');
      expect(datalist.children.length).toBe(100);
      expect(datalist.children[0].value).toBe('model-0');
      expect(datalist.children[99].value).toBe('model-99');
    });
  });
});

describe('UI scale is the page zoom set in Rust (R-18)', () => {
  it('Rust applies the saved size at startup and after every save', () => {
    // config.json is hand-editable; the clamp in `main_zoom_factor` keeps an
    // absurd value from making Settings unreachable (window/tests.rs).
    const config = readRustSource('src-tauri/src/config.rs');
    expect(config.match(/crate::window::apply_main_zoom\(&app,/g)).toHaveLength(2);
    expect(readFileSync('src-tauri/src/main.rs', 'utf8')).toContain('window::apply_main_zoom(app.handle(),');
  });

  it('the page has no CSS zoom of its own', () => {
    expect(readFileSync('src/styles/tokens.css', 'utf8')).not.toMatch(/--ui-scale|zoom\s*:/);
  });
});

describe('UI scale control is reachable from Appearance', () => {
  const APPEARANCE_DOM = `
    <div id="savebar-appearance"><span class="msg"></span><button class="btn-save"></button><button class="btn-discard"></button></div>
    <div id="theme-tiles"><button class="tile" data-theme-val="dark" aria-pressed="true"></button></div>
    <select id="cfg-locale-select"><option value="en" selected>en</option></select>
    <select id="cfg-ui-scale">
      <option value="1">100%</option>
      <option value="1.25">125%</option>
      <option value="1.5">150%</option>
    </select>
    <button id="sw-auto-copy" aria-checked="false"></button>
    <button id="sw-auto-paste" aria-checked="false"></button>
    <button id="sw-auto-enter" aria-checked="false"></button>
    <button id="sw-start-windows" aria-checked="false"></button>
  `;

  it('the control exists in the shipped markup, not just the config field', () => {
    // The backend has carried general.uiScale since day one; for a long time
    // nothing read it and no control could set it, so the setting was inert.
    expect(readFileSync('src/index.html', 'utf8')).toContain('id="cfg-ui-scale"');
  });

  it('syncs from config and applies + persists the choice immediately', async () => {
    document.body.innerHTML = APPEARANCE_DOM;
    const settings = await import('../../src/panel/views/settings.js');
    const store = await import('../../src/core/store.js');
    const invoked = [];
    globalThis.window = globalThis.window || {};
    window.__TAURI__ = {
      core: { invoke: async (cmd, args) => { invoked.push({ cmd, args }); return {}; } },
      event: { emit: async () => {} },
    };
    store.setState({ config: { general: { uiScale: 1.25, theme: 'dark', locale: 'en' }, voice: {}, ai: {} } });

    settings.initSettings();
    const sel = document.getElementById('cfg-ui-scale');
    expect(sel.value).toBe('1.25');

    sel.value = '1.5';
    sel.dispatchEvent(new Event('change'));
    await new Promise((r) => setTimeout(r, 0));

    // Persisted without the savebar — a zoom change must never depend on the
    // user finding Save before closing. Rust applies it after the save (R-18).
    expect(document.documentElement.style.getPropertyValue('--ui-scale')).toBe('');
    const patch = invoked.find((c) => c.cmd === 'update_config')?.args?.patch;
    expect(patch.general.uiScale).toBe(1.5);
    expect(store.getState().config.general.uiScale).toBe(1.5);
  });

  it('a failed persistence reverts the select', async () => {
    document.body.innerHTML = APPEARANCE_DOM + '<div id="toast-stack"></div>';
    const settings = await import('../../src/panel/views/settings.js');
    const store = await import('../../src/core/store.js');
    globalThis.window = globalThis.window || {};
    window.__TAURI__ = {
      core: {
        invoke: async (cmd) => {
          if (cmd === 'get_config') return store.getState().config || {};
          if (cmd === 'update_config') throw new Error('disk full');
          return {};
        },
      },
      event: { emit: async () => {} },
    };
    store.setState({ config: { general: { uiScale: 1, theme: 'dark', locale: 'en' }, voice: {}, ai: {} } });

    settings.initSettings();
    const sel = document.getElementById('cfg-ui-scale');
    sel.value = '1.5';
    sel.dispatchEvent(new Event('change'));
    await new Promise((r) => setTimeout(r, 0));

    expect(sel.value).toBe('1');
    expect(store.getState().config.general.uiScale).toBe(1);
  });
});
