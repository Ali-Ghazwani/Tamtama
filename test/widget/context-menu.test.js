import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { createContextMenu, normalizeLanguage } from '../../src/components/context-menu.js';

describe('Custom Glassmorphism Context Menu', () => {
  let container;
  let menuManager;

  beforeEach(() => {
    container = document.createElement('div');
    container.id = 'app-root';
    document.body.appendChild(container);
  });

  afterEach(() => {
    if (menuManager && menuManager.destroy) {
      menuManager.destroy();
    }
    document.body.innerHTML = '';
    document.body.classList.remove('widget-body');
    vi.restoreAllMocks();
  });

  it('normalizes language keys (sa is not Arabic, msa/ar-SA are)', () => {
    expect(normalizeLanguage('sa')).toBe('auto');
    expect(normalizeLanguage('fu')).toBe('auto');
    expect(normalizeLanguage('msa')).toBe('ar');
    expect(normalizeLanguage('ar')).toBe('ar');
    expect(normalizeLanguage('ar-SA')).toBe('ar');
    expect(normalizeLanguage('en')).toBe('en');
    expect(normalizeLanguage('auto')).toBe('auto');
    expect(normalizeLanguage(null)).toBe('auto');
  });

  it('intercepts contextmenu event and renders custom menu DOM', () => {
    const onAction = vi.fn();
    menuManager = createContextMenu({
      target: container,
      getState: () => ({
        isRecording: false,
        activeMode: 'rewrite',
        activeLang: 'ar',
        alwaysOnTop: true,
      }),
      onAction,
    });

    const evt = new MouseEvent('contextmenu', {
      bubbles: true,
      cancelable: true,
      clientX: 100,
      clientY: 150,
    });
    container.dispatchEvent(evt);

    expect(evt.defaultPrevented).toBe(true);
    const menuEl = document.querySelector('.custom-context-menu');
    expect(menuEl).not.toBeNull();
    expect(menuEl.style.top).toBe('150px');
    expect(menuEl.style.left).toBe('100px');
  });

  it('opens at the focused element for a keyboard-invoked menu', () => {
    menuManager = createContextMenu({
      target: container,
      getState: () => ({}),
      onAction: vi.fn(),
    });

    // The Menu key / Shift+F10 dispatches contextmenu with clientX/Y = 0, so
    // the menu used to open at the viewport corner (then clamp to 8,8) instead
    // of at the control the user is on. jsdom reports a zero rect, so the
    // element's geometry is stubbed.
    const btn = document.createElement('button');
    btn.id = 'kb-target';
    container.appendChild(btn);
    btn.getBoundingClientRect = () => ({
      left: 120, top: 220, right: 300, bottom: 240, width: 180, height: 20, x: 120, y: 220,
    });
    btn.focus();
    expect(document.activeElement).toBe(btn);

    const evt = new MouseEvent('contextmenu', {
      bubbles: true,
      cancelable: true,
      clientX: 0,
      clientY: 0,
    });
    btn.dispatchEvent(evt);

    const menuEl = document.querySelector('.custom-context-menu');
    expect(menuEl).not.toBeNull();
    expect(menuEl.style.left).toBe('120px');
    expect(menuEl.style.top).toBe('240px');
  });

  it('does not suppress contextmenu when right-clicking on input or textarea', () => {
    menuManager = createContextMenu({
      target: container,
      getState: () => ({}),
      onAction: vi.fn(),
    });

    const input = document.createElement('input');
    input.type = 'text';
    container.appendChild(input);

    const evt = new MouseEvent('contextmenu', {
      bubbles: true,
      cancelable: true,
      clientX: 50,
      clientY: 50,
    });
    input.dispatchEvent(evt);

    expect(evt.defaultPrevented).toBe(false);
    expect(document.querySelector('.custom-context-menu')).toBeNull();
  });

  it('treats a click on the field input chrome as the field itself', () => {
    menuManager = createContextMenu({
      target: container,
      replaceNativeOnInputs: true,
      getState: () => ({}),
      onAction: vi.fn(),
    });

    // Every field control ships wrapped: the <input> lives inside
    // <div class="field"><div class="input">…</div></div>, and that wrapper
    // carries 10px of padding plus 24px inline buttons (~84px of chrome), so a
    // right-click regularly lands on the WRAPPER. Classifying by tagName put
    // those clicks in the panel-empty menu, which has no Paste at all.
    container.innerHTML = `
      <div class="field">
        <label for="f59">Label</label>
        <div class="input" id="chrome59"><input id="f59" type="text" value="x"></div>
      </div>
    `;
    const chrome = container.querySelector('#chrome59');
    expect(chrome).not.toBeNull();

    const evt = new MouseEvent('contextmenu', {
      bubbles: true,
      cancelable: true,
      clientX: 50,
      clientY: 50,
    });
    chrome.dispatchEvent(evt);

    const actions = [...document.querySelectorAll('.custom-context-menu [data-menu-action]')]
      .map((b) => b.dataset.menuAction);
    expect(actions).toContain('paste');
    expect(actions).toContain('copy');
  });

  it('dispatches actions on menu item click and closes menu', () => {
    const onAction = vi.fn();
    menuManager = createContextMenu({
      target: container,
      getState: () => ({
        isRecording: false,
        activeMode: 'rewrite',
        activeLang: 'ar',
        alwaysOnTop: false,
      }),
      onAction,
    });

    container.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));

    const recordItem = document.querySelector('[data-menu-action="toggle-recording"]');
    expect(recordItem).not.toBeNull();
    recordItem.click();

    expect(onAction).toHaveBeenCalledWith('toggle-recording', undefined);
    expect(document.querySelector('.custom-context-menu')).toBeNull();
  });

  it('panel menu labels Stop recording while a take is live', () => {
    // The empty-area menu used to hard-code "Start recording" even mid-take,
    // labelling a stop action as a start.
    menuManager = createContextMenu({
      target: container,
      getState: () => ({ isRecording: true }),
      onAction: vi.fn(),
    });

    container.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
    const label = document.querySelector('[data-menu-action="toggle-recording"] .lab');
    expect(label.textContent).toMatch(/stop/i);
  });

  it('closes menu on Escape key press or click outside', () => {
    menuManager = createContextMenu({
      target: container,
      getState: () => ({}),
      onAction: vi.fn(),
    });

    container.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
    expect(document.querySelector('.custom-context-menu')).not.toBeNull();

    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    expect(document.querySelector('.custom-context-menu')).toBeNull();
  });

  it('includes copy item when text is selected', () => {
    vi.spyOn(window, 'getSelection').mockReturnValue({
      toString: () => 'Selected transcript text',
    });

    menuManager = createContextMenu({
      target: container,
      getState: () => ({}),
      onAction: vi.fn(),
    });

    container.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
    const copyItem = document.querySelector('[data-menu-action="copy"]');
    expect(copyItem).not.toBeNull();
  });

  it('renders a hostile hotkey as text, not markup', () => {
    menuManager = createContextMenu({
      target: container,
      getState: () => ({
        hotkey: '<img src=x onerror=alert(1)>',
      }),
      onAction: vi.fn(),
    });

    container.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
    const slot = document.querySelector('[data-menu-action="toggle-recording"] .sc');
    expect(slot.textContent).toBe('<img src=x onerror=alert(1)>');
    expect(slot.querySelector('img')).toBeNull();
    expect(slot.innerHTML).not.toContain('<img');
  });

  it('paste reads the async clipboard and inserts at the caret (C-5)', async () => {
    // document.execCommand('paste') is inert in Chromium/WebView2, so the item
    // did nothing. It must read the clipboard and insert at the caret instead.
    const readText = vi.fn().mockResolvedValue('pasted text');
    Object.defineProperty(globalThis.navigator, 'clipboard', {
      value: { readText },
      configurable: true,
    });

    menuManager = createContextMenu({
      target: container,
      getState: () => ({}),
      onAction: vi.fn(),
      replaceNativeOnInputs: true,
    });

    const input = document.createElement('textarea');
    input.value = 'hello world';
    input.setSelectionRange(0, 0);
    container.appendChild(input);
    input.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));

    const pasteItem = document.querySelector('[data-menu-action="paste"]');
    expect(pasteItem).not.toBeNull();
    pasteItem.click();
    await vi.waitFor(() => expect(readText).toHaveBeenCalled());
    expect(input.value).toBe('pasted texthello world');
  });

  it('shows a visible failure when the clipboard read is denied', async () => {
    // A denied read must not be indistinguishable from a working paste (the
    // original C-5 complaint was a Paste item that silently did nothing).
    const stack = document.createElement('div');
    stack.id = 'toast-stack';
    document.body.appendChild(stack);
    const readText = vi
      .fn()
      .mockRejectedValue(new DOMException('denied', 'NotAllowedError'));
    Object.defineProperty(globalThis.navigator, 'clipboard', {
      value: { readText },
      configurable: true,
    });

    menuManager = createContextMenu({
      target: container,
      getState: () => ({}),
      onAction: vi.fn(),
      replaceNativeOnInputs: true,
    });

    const input = document.createElement('textarea');
    input.value = 'hello';
    container.appendChild(input);
    input.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));

    document.querySelector('[data-menu-action="paste"]').click();
    await vi.waitFor(() => expect(readText).toHaveBeenCalled());
    const errorToastEl = document.querySelector('.toast.error');
    expect(errorToastEl, 'a denied read must surface as an error toast').not.toBeNull();
    expect(input.value).toBe('hello');
  });
});
