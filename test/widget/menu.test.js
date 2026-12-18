import { describe, it, expect, beforeEach, vi } from 'vitest';
import { readFileSync } from 'node:fs';

const MENU_CSS = readFileSync('src/styles/menu.css', 'utf8');

/**
 * menu.js is a self-executing IIFE with no exports -- it is driven entirely
 * through window.__TAURI__ and observed through the rendered #menu-container
 * DOM, the same way the real tray window drives and observes it.
 */

let listeners;
let invoked;
let emitted;
let configResponse;
let visibleResponse;

function fireEvent(name, payload) {
  return listeners[name]?.({ payload });
}

beforeEach(() => {
  vi.resetModules();
  document.body.innerHTML = '<div id="menu-container"></div>';
  listeners = {};
  invoked = [];
  emitted = [];
  configResponse = { general: { locale: 'en' }, voice: { hotkey: 'Ctrl + Alt + Space', defaultMode: 'raw' } };
  visibleResponse = true;

  globalThis.window = globalThis.window || {};
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        invoked.push({ cmd, args });
        if (cmd === 'get_config') return configResponse;
        if (cmd === 'is_widget_visible') return visibleResponse;
        return null;
      },
    },
    event: {
      listen: async (name, fn) => {
        listeners[name] = fn;
        return () => {};
      },
      emit: async (name, payload) => {
        emitted.push({ name, payload });
      },
    },
  };
});

async function bootMenu() {
  await import('../../src/menu/menu.js');
  // The boot IIFE awaits get_config, is_widget_visible and two listen()
  // registrations before its first render -- flush the microtask queue.
  await new Promise((r) => setTimeout(r, 0));
  await new Promise((r) => setTimeout(r, 0));
}

describe('tray menu live state', () => {
  it('seeds the mode radio from voice.defaultMode instead of always showing As-is', async () => {
    configResponse.voice.defaultMode = 'rewrite';
    await bootMenu();

    const rewriteBtn = document.querySelector('[data-action="set-mode"][data-mode="rewrite"]');
    const rawBtn = document.querySelector('[data-action="set-mode"][data-mode="raw"]');
    expect(rewriteBtn.getAttribute('aria-checked')).toBe('true');
    expect(rawBtn.getAttribute('aria-checked')).toBe('false');
  });

  it('seeds "Hide widget" vs "Show widget" from the real window state, not always hidden', async () => {
    visibleResponse = false; // widget is already hidden
    await bootMenu();

    expect(document.querySelector('[data-action="show-widget"]')).not.toBeNull();
    expect(document.querySelector('[data-action="hide-widget"]')).toBeNull();
  });

  it('tracks recording state from tamtama://ptt instead of always saying "Start recording"', async () => {
    await bootMenu();
    expect(document.querySelector('[data-action="toggle-recording"] .lab').textContent).toMatch(/start/i);

    fireEvent('tamtama://ptt', 'down');
    expect(document.querySelector('[data-action="toggle-recording"] .lab').textContent).toMatch(/stop/i);

    fireEvent('tamtama://ptt', 'up');
    expect(document.querySelector('[data-action="toggle-recording"] .lab').textContent).toMatch(/start/i);
  });

  it('enables "Copy last result" once a transcription actually completes', async () => {
    await bootMenu();
    expect(document.querySelector('[data-action="copy-last"]').hasAttribute('aria-disabled')).toBe(true);

    fireEvent('tamtama://transcription-completed', { transcript: 'hello world', processed: '' });

    const copyBtn = document.querySelector('[data-action="copy-last"]');
    expect(copyBtn.hasAttribute('aria-disabled')).toBe(false);
  });

  it('refreshes the displayed hotkey after a rebind, via tamtama://config', async () => {
    await bootMenu();
    expect(document.querySelector('[data-action="toggle-recording"] .sc').textContent).toBe('Ctrl + Alt + Space');

    configResponse = { general: { locale: 'en' }, voice: { hotkey: 'Ctrl + L', defaultMode: 'raw' } };
    await fireEvent('tamtama://config', undefined);
    await new Promise((r) => setTimeout(r, 0));

    expect(document.querySelector('[data-action="toggle-recording"] .sc').textContent).toBe('Ctrl + L');
  });

  it('renders a hostile hotkey as text, not markup', async () => {
    configResponse.voice.hotkey = '<img src=x onerror=alert(1)>';
    await bootMenu();

    const slot = document.querySelector('[data-action="toggle-recording"] .sc');
    expect(slot.textContent).toBe('<img src=x onerror=alert(1)>');
    expect(slot.querySelector('img')).toBeNull();
    expect(slot.innerHTML).not.toContain('<img');
  });

  it('preserves keyboard focus across menu re-renders (C-10)', async () => {
    await bootMenu();
    const first = document.querySelector('[data-action="toggle-recording"]');
    expect(document.activeElement).toBe(first);
    first.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
    const focusId =
      document.activeElement.getAttribute('data-action') ||
      document.activeElement.getAttribute('data-mode');
    expect(document.activeElement).not.toBe(first);
    // A re-render (triggered by a config event) must not reset focus to item 1.
    // The DOM is rebuilt, so compare by identity, not element reference.
    await fireEvent('tamtama://config', undefined);
    await new Promise((r) => setTimeout(r, 0));
    const after =
      document.activeElement.getAttribute('data-action') ||
      document.activeElement.getAttribute('data-mode');
    expect(after).toBe(focusId);
  });

  it('reaches widget behaviour through scoped commands, not raw event emits (S-1)', async () => {
    await bootMenu();

    document.querySelector('[data-action="toggle-recording"]').click();
    document.querySelector('[data-action="set-mode"][data-mode="rewrite"]').click();
    document.querySelector('[data-action="reset-position"]').click();
    // flush the async handlers
    await new Promise((r) => setTimeout(r, 0));
    await new Promise((r) => setTimeout(r, 0));

    expect(invoked.some((c) => c.cmd === 'menu_toggle_record')).toBe(true);
    expect(invoked.some((c) => c.cmd === 'menu_set_mode' && c.args?.mode === 'rewrite')).toBe(true);
    expect(invoked.some((c) => c.cmd === 'menu_reset_widget_position')).toBe(true);
    // The menu must not fire the app-wide events that used to let it reach the
    // widget's privileged grants -- it may only request them via the menu-*
    // commands the menu.json capability grants it.
    expect(emitted.map((e) => e.name)).not.toContain('widget-toggle-record');
    expect(emitted.map((e) => e.name)).not.toContain('mode-changed');
    expect(emitted.map((e) => e.name)).not.toContain('widget-reset-pos');
  });

  it('applies the configured theme on boot and after config events', async () => {
    configResponse.general.theme = 'light';
    await bootMenu();
    expect(document.documentElement.dataset.theme).toBe('light');

    configResponse = {
      general: { locale: 'en', theme: 'dark' },
      voice: { hotkey: 'Ctrl + Alt + Space', defaultMode: 'raw' },
    };
    await fireEvent('tamtama://config', undefined);
    await new Promise((r) => setTimeout(r, 0));
    expect(document.documentElement.dataset.theme).toBe('dark');
  });
});

describe('tray menu rows cannot clip their label', () => {
  // The menu window is a fixed 240px (tauri.conf.json) with min-width:232px and
  // 4px padding; a row is icon + label + the shortcut badge (real default
  // "Ctrl + Alt + Space" ≈ 119px at 11px mono). `.lab{flex:1}` alone cannot
  // shrink below its min-content width, so "recording" overflowed the row and
  // `body.menu-body{overflow:hidden}` clipped the tail. min-width:0 is what
  // makes the flex item shrinkable; the ellipsis keeps the text readable.
  it('the label shrinks with an ellipsis instead of overflowing', () => {
    const rule = MENU_CSS.match(/\.mi\s*\.lab\s*\{([^}]*)\}/)?.[1] || '';
    expect(rule).not.toBe('');
    expect(rule).toMatch(/min-width:\s*0/);
    expect(rule).toMatch(/overflow:\s*hidden/);
    expect(rule).toMatch(/text-overflow:\s*ellipsis/);
    expect(rule).toMatch(/white-space:\s*nowrap/);
  });
});

// Plan 2.2: a take can be cancelled from the tray, not only stopped.
describe('tray menu cancel (2.2)', () => {
  it('offers "Cancel recording" only while recording, and it cancels the take', async () => {
    await bootMenu();
    expect(document.querySelector('[data-action="cancel-take"]')).toBeNull();

    await fireEvent('tamtama://ptt', 'down');
    const cancel = document.querySelector('[data-action="cancel-take"]');
    expect(cancel).not.toBeNull();
    expect(cancel.textContent).toContain('Cancel recording');

    cancel.click();
    await new Promise((r) => setTimeout(r, 0));
    expect(invoked.map((c) => c.cmd)).toContain('menu_cancel_take');

    await fireEvent('tamtama://ptt', 'up');
    expect(document.querySelector('[data-action="cancel-take"]')).toBeNull();
  });
});
