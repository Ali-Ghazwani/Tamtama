import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';
import {
  KEY_SENTINEL,
  KEY_CLEAR,
  setKeyField,
  readKeyField,
} from '../../src/panel/views/settings.js';
import { DICTIONARY } from '../../src/i18n/index.js';

const INDEX_HTML = readFileSync('src/index.html', 'utf8');

describe('settings API key input handling', () => {
  it('untouched stored empty returns KEY_SENTINEL', () => {
    const input = document.createElement('input');
    setKeyField(input, KEY_SENTINEL);

    expect(input.value).toBe('');
    expect(input.dataset.stored).toBe('true');
    expect(readKeyField(input)).toBe(KEY_SENTINEL);
  });

  it('after input that empties the field, returns ""', () => {
    const input = document.createElement('input');
    setKeyField(input, KEY_SENTINEL);

    // User types or edits the field
    input.value = '';
    input.dataset.stored = 'false';
    input.dispatchEvent(new Event('input'));

    expect(readKeyField(input)).toBe('');
  });

  it('returns custom entered key value', () => {
    const input = document.createElement('input');
    setKeyField(input, KEY_SENTINEL);

    input.value = 'gsk_custom_secret';
    input.dataset.stored = 'false';

    expect(readKeyField(input)).toBe('gsk_custom_secret');
  });

  it('trims a pasted key (Q-08)', () => {
    const input = document.createElement('input');
    setKeyField(input, KEY_SENTINEL);
    input.value = ' gsk_pasted\n';
    expect(readKeyField(input)).toBe('gsk_pasted');
    input.value = '   ';
    expect(readKeyField(input)).toBe(KEY_SENTINEL);
  });

  it('returns KEY_CLEAR when field is explicitly cleared', () => {
    const input = document.createElement('input');
    setKeyField(input, KEY_SENTINEL);

    input.value = '';
    input.dataset.stored = 'clear';

    expect(readKeyField(input)).toBe(KEY_CLEAR);
  });

  it('clicking .btn-clear-key sets KEY_CLEAR through the live listener', async () => {
    document.body.innerHTML = `
      <input id="cfg-stt-key" />
      <button type="button" class="btn-clear-key" data-target="cfg-stt-key"></button>
    `;
    const { initSettings, readKeyField, KEY_CLEAR: clear } = await import('../../src/panel/views/settings.js');
    initSettings();
    document.querySelector('.btn-clear-key').click();
    expect(readKeyField(document.getElementById('cfg-stt-key'))).toBe(clear);
  });

  it('typing into a stored-key field then deleting back to empty stays unchanged, not deleted', async () => {
    document.body.innerHTML = `<input id="cfg-stt-key" />`;
    const settings = await import('../../src/panel/views/settings.js');
    const store = await import('../../src/core/store.js');
    store.setState({ config: { ai: { sttApiKey: settings.KEY_SENTINEL } } });

    settings.initSettings();
    const input = document.getElementById('cfg-stt-key');
    expect(input.dataset.stored).toBe('true');
    expect(settings.readKeyField(input)).toBe(settings.KEY_SENTINEL);

    // User checks the field, types a character out of habit, then deletes it.
    input.value = 'x';
    input.dispatchEvent(new Event('input'));
    expect(input.dataset.stored).toBe('false');

    input.value = '';
    input.dispatchEvent(new Event('input'));

    // Must read back as "unchanged" -- a bare "" here would be sent to the
    // backend as a real new key and silently delete the stored one on save.
    expect(input.dataset.stored).toBe('true');
    expect(settings.readKeyField(input)).toBe(settings.KEY_SENTINEL);
  });

  it('clearing then typing then deleting preserves the stored key', async () => {
    document.body.innerHTML = `
      <input id="cfg-stt-key" />
      <button type="button" class="btn-clear-key" data-target="cfg-stt-key"></button>
    `;
    const settings = await import('../../src/panel/views/settings.js');
    const store = await import('../../src/core/store.js');
    store.setState({ config: { ai: { sttApiKey: settings.KEY_SENTINEL } } });

    settings.initSettings();
    const input = document.getElementById('cfg-stt-key');
    document.querySelector('.btn-clear-key').click();
    expect(settings.readKeyField(input)).toBe(settings.KEY_CLEAR);

    // User pressed Clear, started typing a replacement, then deleted it. This
    // must NOT stay armed for deletion: typing is a decision to re-enter a
    // key, and deleting it back to empty reads as "unchanged". Returning a
    // bare '' here would be sent as a real new key and silently wipe the
    // stored key on save — the L1 data-loss defect.
    input.value = 'gsk_new';
    input.dispatchEvent(new Event('input'));
    expect(input.dataset.explicitlyCleared).toBe('false');
    input.value = '';
    input.dispatchEvent(new Event('input'));

    expect(settings.readKeyField(input)).toBe(settings.KEY_SENTINEL);
    // And a genuine Clear (no typing) still arms deletion.
    document.querySelector('.btn-clear-key').click();
    expect(settings.readKeyField(input)).toBe(settings.KEY_CLEAR);
  });
});

describe('hotkey display escaping', () => {
  it('renders the configured hotkey as text, not markup, even if it contains HTML', async () => {
    document.body.innerHTML = `
      <span id="overview-hotkey-kbd"></span>
      <span id="recent-empty-hotkey-kbd"></span>
    `;
    const settings = await import('../../src/panel/views/settings.js');
    const store = await import('../../src/core/store.js');
    // voice.hotkey is persisted config -- update_config validates only the
    // two base URLs, so an out-of-band config.json can put anything here.
    store.setState({
      config: { voice: { hotkey: '<img src=x onerror=alert(1)> + Space' } },
    });

    settings.updateOverviewPipeline();

    const overview = document.getElementById('overview-hotkey-kbd');
    expect(overview.innerHTML).not.toContain('<img');
    expect(overview.querySelectorAll('kbd')).toHaveLength(2);
    expect(overview.textContent).toBe('<img src=x onerror=alert(1)>Space');

    const recent = document.getElementById('recent-empty-hotkey-kbd');
    expect(recent.textContent).toBe('<img src=x onerror=alert(1)>Space');
  });

  it('updates all hotkey kbd displays including recents empty state when hotkey changes', async () => {
    document.body.innerHTML = `
      <span id="overview-hotkey-kbd"><kbd>Ctrl</kbd><kbd>Alt</kbd><kbd>Space</kbd></span>
      <span id="recent-empty-hotkey-kbd"><kbd>Ctrl</kbd><kbd>Alt</kbd><kbd>Space</kbd></span>
    `;
    const settings = await import('../../src/panel/views/settings.js');
    const store = await import('../../src/core/store.js');
    store.setState({
      config: { voice: { hotkey: 'Alt + C' } },
    });

    settings.updateOverviewPipeline();

    expect(document.getElementById('overview-hotkey-kbd').textContent).toBe('AltC');
    expect(document.getElementById('recent-empty-hotkey-kbd').textContent).toBe('AltC');
  });
});

describe('overview headline reflects the key state', () => {
  it('does not claim everything is connected while the STT key is missing', async () => {
    document.body.innerHTML = `
      <p id="overview-subtitle" data-i18n="dash.overviewSubtitle">Everything is connected.</p>
    `;
    const settings = await import('../../src/panel/views/settings.js');
    const store = await import('../../src/core/store.js');
    const p = document.getElementById('overview-subtitle');

    // Keyless first run: the headline must send the user to the setup surface.
    store.setState({ config: { ai: {} } });
    settings.updateOverviewPipeline();
    expect(p.getAttribute('data-i18n')).toBe('dash.overviewNeedsKey');
    expect([
      DICTIONARY.en['dash.overviewNeedsKey'],
      DICTIONARY.ar['dash.overviewNeedsKey'],
    ]).toContain(p.textContent);

    // A configured key restores the normal subtitle.
    store.setState({ config: { ai: { sttApiKey: 'gsk_configured' } } });
    settings.updateOverviewPipeline();
    expect(p.getAttribute('data-i18n')).toBe('dash.overviewSubtitle');
  });
});

describe('savebar discard scoping', () => {
  const SAVEBARS_DOM = `
    <div id="savebar-voice"><span class="msg"></span><button class="btn-save"></button><button class="btn-discard"></button></div>
    <select id="cfg-stt-provider"><option value="groq" selected>Groq</option></select>
    <input id="cfg-stt-model" />
    <input id="cfg-stt-url" />
    <input id="cfg-stt-key" />
    <select id="cfg-text-provider"><option value="groq" selected>Groq</option></select>
    <input id="cfg-text-model" />
    <input id="cfg-text-url" />
    <input id="cfg-text-key" />
    <div id="seg-spoken-lang"><button data-val="auto" aria-pressed="true"></button></div>
    <div id="seg-default-mode">
      <button data-val="raw" aria-pressed="true"></button>
      <button data-val="rewrite" aria-pressed="false"></button>
    </div>
    <div id="seg-record-mode"><button data-val="hold" aria-pressed="true"></button></div>
    <span id="voice-hotkey-display">Ctrl + Alt + Space</span>
    <div id="theme-tiles">
      <button class="tile" data-theme-val="dark" aria-pressed="true"></button>
      <button class="tile" data-theme-val="light" aria-pressed="false"></button>
    </div>
    <select id="cfg-locale-select"><option value="ar" selected>ar</option><option value="en">en</option></select>
  `;

  it('discarding Voice & AI resets voiceModeEdited so a later unrelated save omits defaultMode', async () => {
    document.body.innerHTML = SAVEBARS_DOM;
    const settings = await import('../../src/panel/views/settings.js');
    const store = await import('../../src/core/store.js');
    const invoked = [];
    globalThis.window = globalThis.window || {};
    window.__TAURI__ = {
      core: { invoke: async (cmd, args) => { invoked.push({ cmd, args }); return {}; } },
    };
    store.setState({ config: { ai: {}, voice: { defaultMode: 'raw' } } });

    settings.initSettings();

    // Stage a mode edit, then change their mind.
    document.querySelector('#seg-default-mode button[data-val="rewrite"]').click();
    document.querySelector('#savebar-voice .btn-discard').click();

    // A later save, for a completely unrelated reason.
    const modelInput = document.getElementById('cfg-stt-model');
    modelInput.value = 'whisper-large-v3';
    modelInput.dispatchEvent(new Event('input'));
    document.querySelector('#savebar-voice .btn-save').click();
    await new Promise((r) => setTimeout(r, 0));

    const saveCall = invoked.find((c) => c.cmd === 'update_config');
    expect(saveCall).toBeDefined();
    // A stale, already-discarded mode edit must not ride along on an
    // unrelated save -- it would silently revert a mode set from the widget
    // in the meantime.
    expect(saveCall.args.patch.voice.defaultMode).toBeUndefined();
  });

  // R-28: the behaviour behind settings-cross-window.test.js's source checks.
  it('an unrelated save leaves the spoken language and empty base URLs alone', async () => {
    document.body.innerHTML = SAVEBARS_DOM;
    const settings = await import('../../src/panel/views/settings.js');
    const store = await import('../../src/core/store.js');
    const invoked = [];
    globalThis.window = globalThis.window || {};
    window.__TAURI__ = {
      core: { invoke: async (cmd, args) => { invoked.push({ cmd, args }); return {}; } },
    };
    store.setState({ config: { ai: { sttBaseUrl: '', textBaseUrl: '' }, voice: { defaultLang: 'ar' } } });

    settings.initSettings();
    const modelInput = document.getElementById('cfg-stt-model');
    modelInput.value = 'whisper-large-v3';
    modelInput.dispatchEvent(new Event('input'));
    document.getElementById('cfg-stt-url').value = '  ';
    document.getElementById('cfg-text-url').value = '';
    document.querySelector('#savebar-voice .btn-save').click();
    await new Promise((r) => setTimeout(r, 0));

    const patch = invoked.find((c) => c.cmd === 'update_config')?.args?.patch;
    expect(patch).toBeDefined();
    // Written from this window only when edited here: the widget may have
    // set a newer language in the meantime.
    expect(patch.voice?.defaultLang).toBeUndefined();
    // No silent provider default fills an empty URL.
    expect(patch.ai.sttBaseUrl).toBe('');
    expect(patch.ai.textBaseUrl).toBe('');
  });

  it('an Appearance change (saved at once) does not wipe a staged, unsaved Voice & AI edit', async () => {
    document.body.innerHTML = SAVEBARS_DOM;
    const settings = await import('../../src/panel/views/settings.js');
    const store = await import('../../src/core/store.js');
    globalThis.window = globalThis.window || {};
    window.__TAURI__ = { core: { invoke: async () => ({}) } };
    store.setState({
      config: {
        ai: { sttApiKey: settings.KEY_SENTINEL },
        general: { theme: 'dark', locale: 'ar' },
      },
    });

    settings.initSettings();

    // Stage a new key on Voice & AI (dirty, unsaved).
    const keyInput = document.getElementById('cfg-stt-key');
    keyInput.value = 'gsk_new_key';
    keyInput.dispatchEvent(new Event('input'));

    // Appearance has no savebar (review R-09): a theme tile saves at once.
    expect(document.querySelector('#savebar-appearance')).toBeNull();
    document.querySelector('.tile[data-theme-val="light"]').click();
    await new Promise((r) => setTimeout(r, 0));

    // The Voice & AI page was never touched by that save -- the pasted key is
    // still there and still waits for its own Save.
    expect(keyInput.value).toBe('gsk_new_key');
    expect(settings.hasUnsavedChanges()).toBe(true);
  });
});

describe('rail theme toggle', () => {
  it('a tile saves at once, and the rail cycles on from the theme now in effect', async () => {
    document.body.innerHTML = `
      <button id="rail-theme-toggle"></button>
      <div id="theme-tiles">
        <button class="tile" data-theme-val="system" aria-pressed="false"></button>
        <button class="tile" data-theme-val="light" aria-pressed="false"></button>
        <button class="tile" data-theme-val="dark" aria-pressed="false"></button>
      </div>
    `;
    const settings = await import('../../src/panel/views/settings.js');
    const store = await import('../../src/core/store.js');
    const saved = [];
    globalThis.window = globalThis.window || {};
    window.__TAURI__ = {
      core: {
        invoke: async (cmd, args) => {
          if (cmd === 'update_config') saved.push(args.patch);
          return {};
        },
      },
    };
    store.setState({ config: { general: { theme: 'dark' } } });
    settings.initSettings();

    document.querySelector('.tile[data-theme-val="light"]').click();
    await new Promise((r) => setTimeout(r, 0));
    expect(saved).toEqual([{ general: { theme: 'light' } }]);
    expect(store.getState().config.general.theme).toBe('light');

    document.getElementById('rail-theme-toggle').click();
    await new Promise((r) => setTimeout(r, 0));

    const pressed = document.querySelector('#theme-tiles .tile[aria-pressed="true"]');
    expect(pressed.dataset.themeVal).toBe('dark');
    expect(saved.at(-1)).toEqual({ general: { theme: 'dark' } });
  });
});

describe('load-warning toast deduplication', () => {
  it('does not re-show the same load warning on a second call before it is acknowledged', async () => {
    document.body.innerHTML = '<div id="toast-stack"></div>';
    const settings = await import('../../src/panel/views/settings.js');
    const store = await import('../../src/core/store.js');
    globalThis.window = globalThis.window || {};
    // acknowledgeLoadWarning never resolves here -- simulating the race
    // where a second call arrives before the backend ack lands.
    window.__TAURI__ = { core: { invoke: () => new Promise(() => {}) } };
    store.setState({ config: { loadWarning: 'Some settings could not be read.' } });

    settings.displayLoadWarning();
    settings.displayLoadWarning();

    // However the toast is structured, the warning text must appear once.
    const occurrences = document.getElementById('toast-stack').textContent.split('Some settings could not be read.').length - 1;
    expect(occurrences).toBe(1);
  });
});

describe('saveVoiceAiSettings key clearing', () => {
  it('updates store config with redacted backend response so cleared key is not stored as literal sentinel string', async () => {
    document.body.innerHTML = `
      <select id="cfg-stt-provider"><option value="groq" selected>Groq</option></select>
      <input id="cfg-stt-model" value="whisper-large-v3" />
      <input id="cfg-stt-url" value="https://api.groq.com/openai/v1" />
      <input id="cfg-stt-key" />
      <button id="stt-conn-pill" class="pill muted"></button>
      <select id="cfg-text-provider"><option value="groq" selected>Groq</option></select>
      <input id="cfg-text-model" value="llama-3.3-70b-versatile" />
      <input id="cfg-text-url" value="https://api.groq.com/openai/v1" />
      <input id="cfg-text-key" />
      <div id="savebar-voice"><span class="msg"></span><button class="btn-save"></button><button class="btn-discard"></button></div>
    `;

    const settings = await import('../../src/panel/views/settings.js');
    const store = await import('../../src/core/store.js');

    store.setState({
      config: {
        ai: {
          sttApiKey: settings.KEY_SENTINEL,
          sttProvider: 'groq',
          sttModel: 'whisper-large-v3',
          sttBaseUrl: 'https://api.groq.com/openai/v1',
        },
      },
    });

    globalThis.window = globalThis.window || {};
    window.__TAURI__ = {
      core: {
        invoke: async (cmd) => {
          if (cmd === 'update_config') {
            // Backend update_config returns redacted config where deleted key is empty string
            return {
              ai: {
                sttProvider: 'groq',
                sttModel: 'whisper-large-v3',
                sttBaseUrl: 'https://api.groq.com/openai/v1',
                sttApiKey: '',
                textProvider: 'groq',
                textModel: 'llama-3.3-70b-versatile',
                textBaseUrl: 'https://api.groq.com/openai/v1',
                textApiKey: '',
              },
              voice: { defaultLang: 'auto', recordingMode: 'hold', hotkey: 'Ctrl + Alt + Space' },
            };
          }
          return {};
        },
      },
    };

    settings.initSettings();

    // Explicitly clear key
    const sttKeyInput = document.getElementById('cfg-stt-key');
    sttKeyInput.dataset.stored = 'clear';
    sttKeyInput.value = '';

    await settings.saveVoiceAiSettings();

    expect(store.getState().config.ai.sttApiKey).toBe('');
    expect(document.getElementById('stt-conn-pill').querySelector('[data-i18n="set.notConfigured"]')).not.toBeNull();
  });
});

describe('connection pill reflects the staged key, not just saved config', () => {
  const KEY_DOM = `
    <input id="cfg-stt-key" />
    <button type="button" class="btn-clear-key" data-target="cfg-stt-key"></button>
    <span class="pill" id="stt-conn-pill"></span>
    <input id="cfg-text-key" />
    <span class="pill" id="text-conn-pill"></span>
  `;

  /** The i18n key, not the rendered text -- the default locale is Arabic. */
  const pillKey = (id) => document.querySelector(`#${id} [data-i18n]`)?.dataset?.i18n;

  it('clearing a key flips its own pill immediately, before any save', async () => {
    document.body.innerHTML = KEY_DOM;
    const settings = await import('../../src/panel/views/settings.js');
    const store = await import('../../src/core/store.js');
    globalThis.window = globalThis.window || {};
    window.__TAURI__ = { core: { invoke: async () => ({}) } };
    store.setState({
      config: { ai: { sttApiKey: settings.KEY_SENTINEL, textApiKey: settings.KEY_SENTINEL } },
    });

    settings.initSettings();
    expect(pillKey('stt-conn-pill')).toBe('set.configured');

    document.querySelector('.btn-clear-key[data-target="cfg-stt-key"]').click();

    // The pill used to render only inside populateVoiceFormValues, so it kept
    // asserting "Configured" beside a visibly emptied field until a save.
    expect(pillKey('stt-conn-pill')).toBe('set.notConfigured');
    // ...and only that key's pill moves.
    expect(pillKey('text-conn-pill')).toBe('set.configured');
  });

  it('typing a replacement key flips the pill back', async () => {
    document.body.innerHTML = KEY_DOM;
    const settings = await import('../../src/panel/views/settings.js');
    const store = await import('../../src/core/store.js');
    globalThis.window = globalThis.window || {};
    window.__TAURI__ = { core: { invoke: async () => ({}) } };
    store.setState({ config: { ai: { sttApiKey: '', textApiKey: '' } } });

    settings.initSettings();
    expect(pillKey('stt-conn-pill')).toBe('set.notConfigured');

    const input = document.getElementById('cfg-stt-key');
    input.value = 'gsk_brand_new';
    input.dispatchEvent(new Event('input'));

    expect(pillKey('stt-conn-pill')).toBe('set.configured');
  });

  it('records Numpad keys verbatim and displays correctly', async () => {
    document.body.innerHTML = `
      <button id="btn-recorder-hotkey">
        <span id="voice-hotkey-display">Ctrl + Alt + Space</span>
      </button>
    `;
    const settings = await import('../../src/panel/views/settings.js');
    const store = await import('../../src/core/store.js');
    store.setState({ config: { voice: { hotkey: 'Ctrl + Alt + Space' } } });

    settings.initSettings();
    document.getElementById('btn-recorder-hotkey').click();

    window.dispatchEvent(
      new KeyboardEvent('keydown', {
        code: 'Numpad4',
        key: '4',
        ctrlKey: true,
        bubbles: true,
        cancelable: true,
      })
    );

    expect(document.getElementById('voice-hotkey-display').textContent).toBe('Ctrl + Numpad4');
  });

  it('explains a bare key during capture instead of silently ignoring it', async () => {
    document.body.innerHTML = `
      <button id="btn-recorder-hotkey">
        <span id="voice-hotkey-display">Ctrl + Alt + Space</span>
      </button>
    `;
    const settings = await import('../../src/panel/views/settings.js');
    const store = await import('../../src/core/store.js');
    store.setState({ config: { voice: { hotkey: 'Ctrl + Alt + Space' } } });

    settings.initSettings();
    document.getElementById('btn-recorder-hotkey').click();

    // A bare letter carries no modifier, so the shortcut is refused -- and the
    // refusal must be visible: the same silent `return` used to leave the
    // "Press combination..." hint up as if nothing had happened.
    window.dispatchEvent(
      new KeyboardEvent('keydown', {
        code: 'KeyA',
        key: 'a',
        bubbles: true,
        cancelable: true,
      })
    );

    const shown = document.getElementById('voice-hotkey-display').textContent;
    const expected = [
      DICTIONARY.en['set.hotkeyNeedsModifier'],
      DICTIONARY.ar['set.hotkeyNeedsModifier'],
    ];
    expect(expected).toContain(shown);
  });

  it('the capture announces itself and names the escape hatch', () => {
    // role="status" is suppressed inside a <button> (children-presentational),
    // so the live region is on the button itself.
    const btn = INDEX_HTML.match(/<button[^>]*id="btn-recorder-hotkey"[^>]*>/)?.[0] || '';
    expect(btn).not.toBe('');
    expect(btn).toContain('aria-live="polite"');
    // The capture hint must say Esc cancels.
    expect(DICTIONARY.en['set.pressCombination']).toContain('Esc');
    expect(DICTIONARY.ar['set.pressCombination']).toContain('Esc');
  });
});
