import { describe, it, expect, vi } from 'vitest';
import { readFileSync } from 'node:fs';
import { readModuleSource, readRustSource } from '../helpers/source.js';
import { widgetSource } from '../widget/widget-source.js';

const VOICE_RS = readRustSource('src-tauri/src/voice.rs');
const MAIN_JS = readFileSync('src/panel/main.js', 'utf8');
const WIDGET_JS = widgetSource();
const RECENTS_JS = readFileSync('src/panel/recents.js', 'utf8');
const SETTINGS_JS = readModuleSource('src/panel/views/settings.js');
const I18N = readFileSync('src/i18n/dictionary.js', 'utf8');
const INDEX = readFileSync('src/index.html', 'utf8');
const CONFIG_RS = readRustSource('src-tauri/src/config.rs');
const TAURI_CONF = readFileSync('src-tauri/tauri.conf.json', 'utf8');
const SHELL_CSS = readFileSync('src/styles/shell.css', 'utf8');
const PAGES_CSS = readFileSync('src/styles/pages.css', 'utf8');
const MAIN_RS = readFileSync('src-tauri/src/main.rs', 'utf8');

describe('transcription-completed is delivered once per window', () => {
  // Tauri 2 delivery, learned the hard way (two identical Recent entries 17ms
  // apart on a real install): `emit_to` cannot narrow delivery to a JS
  // listener registered without an explicit target. `event/listener.rs`:
  //   *target == EventTarget::Any || filter...unwrap_or(true)
  // The Any arm short-circuits before the filter runs, and `api.js` calls
  // `listen(event, handler)` with no target, i.e. Any. So EVERY emit reaches
  // EVERY Any listener regardless of the target named. Neither
  // `WebviewWindow::emit`, nor `emit_to(label)`, nor
  // `emit_to(EventTarget::webview_window(label))` fixed it -- the loop did.
  // One emit is the whole fix.
  const fnBody = () => {
    const m = VOICE_RS.match(/fn emit_transcription_completed[\s\S]*?\n\}/);
    return m ? m[0] : '';
  };

  it('emits exactly once, so a single take cannot land twice', () => {
    const body = fnBody();
    expect(body).not.toBe('');
    const emits = body.match(/\.emit(_to)?\(/g) || [];
    expect(emits.length, `expected 1 emit, found ${emits.length}`).toBe(1);
  });

  it('never loops over window labels', () => {
    // Two iterations delivered the event twice to the control panel, because
    // the per-target filter is bypassed for Any listeners.
    const body = fnBody();
    expect(body).not.toMatch(/for\s+label\s+in/);
    expect(body).not.toMatch(/\["main",\s*"menu"\]/);
  });

  it('uses the app-wide emit, which reaches only webviews that registered a handler', () => {
    // The widget is kept out by having no listener for this event, not by
    // targeting. Assert that stays true.
    const body = fnBody();
    expect(body).toMatch(/app\.emit\(/);
    expect(WIDGET_JS).not.toMatch(/transcription-completed/);
  });
});

describe('control-panel interface size uses zoom, not nested font calc', () => {
  const TOKENS = readFileSync('src/styles/tokens.css', 'utf8');
  const INDEX = readFileSync('src/index.html', 'utf8');
  const WIDGET = readFileSync('src/widget.html', 'utf8');
  const MENU = readFileSync('src/menu.html', 'utf8');
  const I18N = readFileSync('src/i18n/dictionary.js', 'utf8');

  it('marks only the control panel as app-shell', () => {
    expect(INDEX).toMatch(/<html[^>]*class="app-shell"/);
    expect(WIDGET).not.toMatch(/app-shell/);
    expect(MENU).not.toMatch(/app-shell/);
  });

  it('leaves the zoom to the webview (R-18) and keeps --fs-* as design pixels', () => {
    expect(TOKENS).not.toMatch(/zoom\s*:/);
    expect(readFileSync('src-tauri/src/window/mod.rs', 'utf8')).toMatch(/main\.set_zoom\(main_zoom_factor\(ui_scale\)\)/);
    expect(TOKENS).toMatch(/--fs-md:\s*14px/);
    expect(TOKENS).not.toMatch(/--fs-md:\s*calc\(/);
  });

  it('does not describe auto-paste as off by default', () => {
    // Scoped to the auto-paste strings themselves. The guard was a blanket
    // "no 'Off by default' anywhere" regex, but auto-Enter legitimately IS off
    // by default and says so; auto-paste alone must never be described as off.
    const pasteHelp = I18N.match(/'set\.autoPasteHelp':.*/g) ?? [];
    expect(pasteHelp.length).toBeGreaterThan(0);
    for (const line of pasteHelp) {
      expect(line).not.toMatch(/Off by default/);
      expect(line).not.toMatch(/مُعطَّل افتراضيًا/);
    }
    const pasteSwitch = INDEX.match(/<button[^>]*id="sw-auto-paste"[^>]*>/);
    expect(pasteSwitch?.[0]).toMatch(/aria-checked="true"/);
    expect(CONFIG_RS).toMatch(/auto_paste_migrated/);
    expect(CONFIG_RS).toMatch(/auto_paste:\s*true/);
  });

  it('does not describe interface size as text-only', () => {
    expect(I18N).not.toMatch(/Scales text/);
  });
});

describe('recents persist in config.json', () => {
  it('appends the list in Rust at the emit site and hydrates it on boot', () => {
    // HSA-009: no webview writes recents anymore -- the append happens at the
    // single Rust emit site, so a forged completion event has no persist to
    // ride. The panel only refetches and renders.
    expect(RECENTS_JS).not.toMatch(/saveConfig/);
    expect(RECENTS_JS).not.toMatch(/addRecentDictation/);
    expect(MAIN_JS).not.toMatch(/addRecentDictation/);
    expect(MAIN_JS).toMatch(/hydrateRecents\(cfg\)/);
    expect(CONFIG_RS).toMatch(/pub recents:\s*Vec<RecentItem>/);
    expect(CONFIG_RS).toMatch(/fn sanitize_recents/);
    expect(CONFIG_RS).toMatch(/fn append_recent/);
    expect(VOICE_RS).toMatch(/fn recent_item_from/);
  });

  it('does not claim transcripts are session-only', () => {
    expect(I18N).not.toMatch(/stay in memory for this session/);
    expect(I18N).not.toMatch(/خلال هذه الجلسة فقط/);
    expect(INDEX).not.toMatch(/stay in memory for this session/);
    expect(I18N).toMatch(/are kept on this computer — the last 20/);
    expect(I18N).toMatch(/بدون الصوت/);
  });

  it('a forged transcription-completed event renders nothing and persists nothing', async () => {
    // Any webview can fire `tamtama://transcription-completed`. The control
    // panel used to launder the payload straight into config.json via
    // saveConfig({recents}); now it may only refetch the backend-owned list
    // and render that. Forged payload text must never reach the DOM or a
    // write, and the refetch must happen (that is how real takes appear).
    vi.resetModules();
    const calls = [];
    const handlers = {};
    document.body.innerHTML = '<div id="recent-empty"></div><div id="recent-list"></div>';
    globalThis.window = globalThis.window || {};
    const rustOwnedRecents = () => ({
      recents: [{
        id: 'rust-1',
        text: 'backend truth take',
        transcript: 'backend truth take',
        mode: 'raw',
        timestamp: '2026-09-27T10:00:00Z',
      }],
      general: { locale: 'en', theme: 'dark', uiScale: 1.25 },
      voice: { hotkey: 'Ctrl + Alt + Space', defaultMode: 'raw', defaultLang: 'auto' },
      ai: {},
    });
    window.__TAURI__ = {
      core: {
        invoke: async (cmd, args) => {
          calls.push({ cmd, args });
          if (cmd === 'get_config') return rustOwnedRecents();
          if (cmd === 'update_config') return args?.patch || {};
          return {};
        },
      },
      event: {
        listen: async (name, handler) => {
          handlers[name] = handler;
          return () => {};
        },
      },
    };

    await import('../../src/panel/main.js');
    await vi.waitFor(() => {
      expect(handlers['tamtama://transcription-completed']).toBeTruthy();
    });
    const getConfigCalls = () => calls.filter((c) => c.cmd === 'get_config').length;

    handlers['tamtama://transcription-completed']({
      payload: { transcript: 'FORGED INJECTION', processed: 'FORGED INJECTION', mode: 'rewrite' },
    });

    await vi.waitFor(() => {
      expect(getConfigCalls()).toBeGreaterThan(1);
    });
    expect(
      calls.filter((c) => c.cmd === 'update_config' && c.args?.patch?.recents),
      'no webview may write the recents list, from any event'
    ).toEqual([]);
    expect(document.querySelector('.r-txt')?.textContent).toBe('backend truth take');
    expect(document.body.textContent).not.toContain('FORGED INJECTION');
  });

  it('clips a long hydrated entry to 4000 characters (Rust already clips at the append)', async () => {
    // The authoritative 4000-char cap moved to sanitize_recents in Rust; the
    // hydrate-side clip stays as defense for a hand-edited config file.
    vi.resetModules();
    document.body.innerHTML = '<div id="recent-empty"></div><div id="recent-list"></div>';
    globalThis.window = globalThis.window || {};
    window.__TAURI__ = {
      core: { invoke: async () => ({}) },
      event: { listen: async () => () => {} },
    };
    const { applyRecentsFromConfig } = await import('../../src/panel/recents.js');
    applyRecentsFromConfig({ recents: [{ id: 'long', text: 'أ'.repeat(5001), transcript: 'أ'.repeat(5001), mode: 'raw', timestamp: '10:00' }] });
    const txt = document.querySelector('.r-txt');
    expect([...txt.textContent]).toHaveLength(4000);
  });

  it('formats an RFC 3339 timestamp for display but passes legacy strings through', async () => {
    // Rust appends RFC 3339 (UTC) so the entry is locale-independent data;
    // the display time is formatted at draw time, in the panel's current
    // locale. Legacy preformatted
    // timestamps from older installs must render byte-for-byte unchanged.
    vi.resetModules();
    document.body.innerHTML = '<div id="recent-empty"></div><div id="recent-list"></div>';
    globalThis.window = globalThis.window || {};
    window.__TAURI__ = {
      core: { invoke: async () => ({}) },
      event: { listen: async () => () => {} },
    };
    const { applyRecentsFromConfig } = await import('../../src/panel/recents.js');
    applyRecentsFromConfig({
      recents: [
        { id: 'iso', text: 'iso take', transcript: 'iso take', mode: 'raw', timestamp: '2026-09-27T14:30:00Z' },
        { id: 'legacy', text: 'legacy take', transcript: 'legacy take', mode: 'raw', timestamp: '05:45 م' },
      ],
    });
    const stamps = [...document.querySelectorAll('.r-meta .mono')].map((s) => s.textContent);
    expect(stamps[0], 'an ISO entry renders a formatted wall-clock time, not the raw RFC 3339 string').toMatch(/^\d{1,2}:\d{2}/);
    expect(stamps[0]).not.toContain('2026');
    expect(stamps[1]).toBe('05:45 م');
  });

  it('draws the time and mode label in the language active when the list is drawn', async () => {
    // The panel hydrates recents before the saved language is applied, and a
    // language switch redraws the list. A time formatted once at hydrate stayed
    // English in an Arabic panel ("PM 12:42 · As-is").
    vi.resetModules();
    document.body.innerHTML = '<div id="recent-empty"></div><div id="recent-list"></div>';
    globalThis.window = globalThis.window || {};
    window.__TAURI__ = {
      core: { invoke: async () => ({}) },
      event: { listen: async () => () => {} },
    };
    const { setLocale } = await import('../../src/i18n/index.js');
    const { applyRecentsFromConfig, renderRecents } = await import('../../src/panel/recents.js');
    setLocale('en');
    const iso = '2026-09-27T14:30:00Z';
    applyRecentsFromConfig({ recents: [{ id: 'iso', text: 'take', transcript: 'take', mode: 'raw', timestamp: iso }] });
    setLocale('ar');
    renderRecents();
    const arTime = new Date(iso).toLocaleTimeString('ar-u-nu-latn', { hour: '2-digit', minute: '2-digit' });
    const meta = [...document.querySelectorAll('.r-meta span')].map((s) => s.textContent);
    expect(meta[0]).toBe(arTime);
    expect(meta).toContain('كما هو');
    setLocale('en');
  });

  it('setLocale announces the change, and the panel redraws recents on it', async () => {
    vi.resetModules();
    const { setLocale, LOCALE_CHANGED_EVENT } = await import('../../src/i18n/index.js');
    expect(typeof LOCALE_CHANGED_EVENT).toBe('string');
    const seen = [];
    const onChange = (e) => seen.push(e.detail?.locale);
    document.addEventListener(LOCALE_CHANGED_EVENT, onChange);
    setLocale('ar');
    setLocale('en');
    document.removeEventListener(LOCALE_CHANGED_EVENT, onChange);
    expect(seen).toEqual(['ar', 'en']);
    expect(MAIN_JS).toMatch(/addEventListener\(LOCALE_CHANGED_EVENT,\s*renderRecents\)/);
  });

  it('clears the Overview list when settings are reset', async () => {
    vi.resetModules();
    document.body.innerHTML = `
      <div id="recent-empty"></div>
      <div id="recent-list"></div>
      <button id="btn-reset-settings"></button>
    `;
    vi.stubGlobal('confirm', () => true);
    globalThis.window = globalThis.window || {};
    window.__TAURI__ = {
      core: {
        invoke: async (cmd) => {
          if (cmd === 'get_config') {
            return {
              recents: [{ id: 'seed', text: 'saved take', transcript: 'saved take', mode: 'raw', timestamp: '10:00' }],
              general: { locale: 'en', theme: 'dark', autoPaste: true },
              voice: {},
              ai: {},
            };
          }
          if (cmd === 'reset_config') {
            return {
              recents: [],
              general: { locale: 'en', theme: 'dark', autoPaste: true },
              voice: {},
              ai: {},
            };
          }
          return {};
        },
      },
      event: { listen: async () => () => {} },
    };

    await import('../../src/panel/main.js');
    await vi.waitFor(() => {
      expect(document.querySelector('.r-txt')?.textContent).toBe('saved take');
    });

    document.getElementById('btn-reset-settings').click();
    await vi.waitFor(() => {
      expect(document.querySelector('.r-txt')).toBeNull();
      expect(document.getElementById('recent-empty').style.display).not.toBe('none');
    });
  });

  it('a missing confirm refuses the reset instead of wiping both keys', async () => {
    // The guard used to read `typeof confirm === 'function' && !confirm(...)`,
    // so an absent/stubbed-out confirm skipped the confirmation and ran the
    // irreversible reset (both API keys deleted) without asking.
    vi.resetModules();
    const calls = [];
    document.body.innerHTML = `
      <div id="recent-empty"></div>
      <div id="recent-list"></div>
      <button id="btn-reset-settings"></button>
    `;
    vi.stubGlobal('confirm', undefined);
    globalThis.window = globalThis.window || {};
    window.__TAURI__ = {
      core: {
        invoke: async (cmd) => {
          calls.push({ cmd });
          if (cmd === 'get_config') {
            return { recents: [], general: { locale: 'en' }, voice: {}, ai: {} };
          }
          return {};
        },
      },
      event: { listen: async () => () => {} },
    };

    await import('../../src/panel/main.js');
    await vi.waitFor(() => {
      expect(document.getElementById('btn-reset-settings')).toBeTruthy();
    });

    document.getElementById('btn-reset-settings').click();
    await new Promise((r) => setTimeout(r, 20));
    expect(calls.some((c) => c.cmd === 'reset_config')).toBe(false);
  });

  it('a failed clear_recents shows the error and the list that is still stored', async () => {
    vi.resetModules();
    document.body.innerHTML = `
      <div id="recent-empty"></div>
      <div id="recent-list"></div>
      <button id="btn-clear-recents"></button>
      <div id="toast-stack"></div>
    `;
    globalThis.window = globalThis.window || {};
    window.__TAURI__ = {
      core: {
        invoke: async (cmd) => {
          if (cmd === 'get_config') {
            return {
              recents: [{ id: 'seed', text: 'saved take', transcript: 'saved take', mode: 'raw', timestamp: '10:00' }],
              general: { locale: 'en', theme: 'dark', autoPaste: true },
              voice: {},
              ai: {},
            };
          }
          if (cmd === 'clear_recents') throw new Error('disk is full');
          return {};
        },
      },
      event: { listen: async () => () => {} },
    };

    await import('../../src/panel/main.js');
    await vi.waitFor(() => {
      expect(document.querySelector('.r-txt')?.textContent).toBe('saved take');
    });
    document.getElementById('btn-clear-recents').click();
    document.getElementById('btn-clear-recents').click();
    await vi.waitFor(() => {
      expect(document.body.textContent).toContain('Could not clear the recent list');
    });
    expect(document.querySelector('.r-txt')?.textContent).toBe('saved take');
  });

  it('Clear button empties the list via clear_recents (not a settings reset)', async () => {
    vi.resetModules();
    const calls = [];
    document.body.innerHTML = `
      <div id="recent-empty"></div>
      <div id="recent-list"></div>
      <button id="btn-clear-recents"></button>
    `;
    globalThis.window = globalThis.window || {};
    window.__TAURI__ = {
      core: {
        invoke: async (cmd) => {
          calls.push({ cmd });
          if (cmd === 'get_config') {
            return {
              recents: [{ id: 'seed', text: 'saved take', transcript: 'saved take', mode: 'raw', timestamp: '10:00' }],
              general: { locale: 'en', theme: 'dark', autoPaste: true },
              voice: {},
              ai: {},
            };
          }
          if (cmd === 'clear_recents') return null;
          return {};
        },
      },
      event: { listen: async () => () => {} },
    };

    await import('../../src/panel/main.js');
    await vi.waitFor(() => {
      expect(document.querySelector('.r-txt')?.textContent).toBe('saved take');
    });

    // Two clicks: the first arms the destructive confirm (and must not clear
    // anything yet), the second purges via clear_recents.
    document.getElementById('btn-clear-recents').click();
    expect(document.querySelector('.r-txt')?.textContent).toBe('saved take');
    expect(document.getElementById('btn-clear-recents').dataset.armed).toBe('1');
    document.getElementById('btn-clear-recents').click();
    await vi.waitFor(() => {
      expect(document.querySelector('.r-txt')).toBeNull();
    });
    expect(calls.some((c) => c.cmd === 'clear_recents')).toBe(true);
    // Purge text must not go through the nuke-everything reset path.
    expect(calls.some((c) => c.cmd === 'reset_config')).toBe(false);
  });

  it('beginRecentsReset empties the rendered list with no JS persist left to drop', async () => {
    // The epoch/persistTail fencing existed to kill an in-flight JS
    // saveConfig; with persistence Rust-side (HSA-009) there is nothing to
    // fence -- the reset path only needs to clear the rendered view before
    // reset_config's empty list lands.
    vi.resetModules();
    const calls = [];
    document.body.innerHTML = '<div id="recent-empty"></div><div id="recent-list"></div>';
    globalThis.window = globalThis.window || {};
    window.__TAURI__ = {
      core: {
        invoke: async (cmd, args) => {
          calls.push({ cmd, args });
          return args?.patch || {};
        },
      },
    };

    const recents = await import('../../src/panel/recents.js');
    recents.applyRecentsFromConfig({ recents: [{ id: 'seed', text: 'keep me', transcript: 'keep me', mode: 'raw', timestamp: '10:00' }] });
    expect(document.querySelector('.r-txt')?.textContent).toBe('keep me');
    await recents.beginRecentsReset();
    await Promise.resolve();
    const recentsSaves = calls.filter((c) => c.cmd === 'update_config' && Array.isArray(c.args?.patch?.recents));
    expect(recentsSaves).toEqual([]);
    expect(document.querySelector('.r-txt')).toBeNull();
  });

  it('renders a script-like transcript as text, not HTML', async () => {
    vi.resetModules();
    document.body.innerHTML = '<div id="recent-empty"></div><div id="recent-list"></div>';
    globalThis.window = globalThis.window || {};
    window.__TAURI__ = {
      core: {
        invoke: async (cmd, args) => {
          if (cmd === 'get_config') return { recents: [], general: { locale: 'en' }, voice: {}, ai: {} };
          return args?.patch || {};
        },
      },
      event: { listen: async () => () => {} },
    };
    await import('../../src/panel/main.js');
    const { applyRecentsFromConfig } = await import('../../src/panel/recents.js');
    applyRecentsFromConfig({ recents: [{ id: 'x', text: '<img src=x onerror=alert(1)>', transcript: '<img src=x onerror=alert(1)>', mode: 'raw', timestamp: '10:00' }] });
    const txt = document.querySelector('.r-txt');
    expect(txt.querySelector('img')).toBeNull();
    expect(txt.textContent).toBe('<img src=x onerror=alert(1)>');
  });

  it('hydrateRecents survives a corrupt recents array by keeping only entry objects', async () => {
    vi.resetModules();
    document.body.innerHTML = '<div id="recent-empty"></div><div id="recent-list"></div>';
    globalThis.window = globalThis.window || {};
    window.__TAURI__ = {
      core: { invoke: async () => ({}) },
      event: { listen: async () => () => {} },
    };
    const { hydrateRecents, renderRecents } = await import('../../src/panel/recents.js');

    expect(() =>
      hydrateRecents({ recents: [null, 'garbage', 42, [], { transcript: 'real entry', mode: 'raw' }] })
    ).not.toThrow();
    renderRecents();
    const rows = document.querySelectorAll('.r-txt');
    expect(rows.length).toBe(1);
    expect(rows[0].textContent).toBe('real entry');

    expect(() => hydrateRecents({ recents: [undefined, 'x'] })).not.toThrow();
  });

  it('reset settings clears recents before reset_config so a persist cannot restore them', () => {
    const resetHandler = SETTINGS_JS.slice(SETTINGS_JS.indexOf("el('btn-reset-settings')"));
    const body = resetHandler.slice(0, resetHandler.indexOf('function bindSwitch'));
    expect(body.indexOf('beginRecentsReset')).toBeGreaterThan(-1);
    expect(body.indexOf('beginRecentsReset')).toBeLessThan(body.indexOf('resetSettings'));
    expect(body).toMatch(/applyRecentsFromConfig/);
    expect(MAIN_JS).toMatch(/RECENTS_SYNC_EVENT/);
  });
});

describe('control panel stacks below 1000px', () => {
  it('lowers the window minWidth so the mockup breakpoint can fire', () => {
    expect(TAURI_CONF).toMatch(/"minWidth":\s*800/);
    expect(TAURI_CONF).not.toMatch(/"minWidth":\s*1000/);
    expect(TAURI_CONF).toMatch(/"width":\s*1180/);
  });

  it('applies the mockup 1000px stacking rules', () => {
    expect(SHELL_CSS).toMatch(/@media\s*\(max-width:\s*1000px\)/);
    expect(SHELL_CSS).toMatch(/grid-template-columns:\s*1fr/);
    expect(PAGES_CSS).toMatch(/@media\s*\(max-width:\s*1000px\)/);
    expect(PAGES_CSS).toMatch(/\.pipeline\s*\{\s*grid-template-columns:\s*1fr 1fr/);
    expect(PAGES_CSS).toMatch(/\.form-grid\s*\{\s*grid-template-columns:\s*1fr/);
  });
});

describe('audio IPC and heap wording', () => {
  it('does not pin V8 old-space to 128 MB', () => {
    const args = MAIN_RS.match(/const WEBVIEW_ARGS[\s\S]*?;/)?.[0] || '';
    expect(args).not.toMatch(/max-old-space-size/);
  });
});
