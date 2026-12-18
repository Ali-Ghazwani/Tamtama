/**
 * Custom Context Menu Engine for Tamtama.
 * Supports Widget Menu, Control Panel Text Field Menu, and Empty Area Menu.
 */
import { t } from '../i18n/index.js';
import { api } from '../core/api.js';
import { DEFAULT_HOTKEY } from '../core/defaults.js';
import { errorToast } from './toast.js';
import { writeClipboardText } from '../core/clipboard.js';

/**
 * Insert `text` at the caret of an input/textarea/contenteditable. Mirrors what
 * a real paste would do without relying on document.execCommand('paste'), which
 * Chromium (and therefore WebView2) disables for non-extension contexts.
 */
function insertTextAtCaret(el, text) {
  const focusable = el || document.activeElement;
  if (
    focusable &&
    (focusable.tagName === 'INPUT' || focusable.tagName === 'TEXTAREA') &&
    typeof focusable.setRangeText === 'function'
  ) {
    focusable.focus();
    focusable.setRangeText(text, focusable.selectionStart, focusable.selectionEnd, 'end');
    focusable.dispatchEvent(new Event('input', { bubbles: true }));
    return;
  }
  if (focusable && focusable.isContentEditable) {
    document.execCommand?.('insertText', false, text);
    return;
  }
  if (focusable && typeof focusable.setRangeText === 'function') {
    focusable.setRangeText(text, focusable.selectionStart, focusable.selectionEnd, 'end');
  }
}

/** Read the clipboard and insert it into `el`. A denied read is visible. */
async function pasteClipboardInto(el) {
  let text;
  // Native IPC first, web clipboard as fallback -- the same order every other
  // clipboard caller in the app uses (voice.js, menu.js, recents.js). The web
  // path is permission-gated in WebView2 and shows its own prompt (L9: the app
  // no longer grants clipboard read silently).
  try {
    text = await api.readClipboard();
  } catch (_) {
    try {
      text = await navigator.clipboard.readText();
    } catch (_) {
      // A denied read must not be indistinguishable from a working paste --
      // the original C-5 complaint was a Paste item that silently did
      // nothing.
      errorToast(t('common.error'), t('menu.pasteDenied'));
      return;
    }
  }
  if (text) insertTextAtCaret(el, text);
}

/** Copy via the app's one clipboard writer; a failure is reported. */
async function copyTextToClipboard(text) {
  if (!(await writeClipboardText(text))) errorToast(t('common.copyFailed'));
}

export function normalizeLanguage(lang) {
  if (!lang) return 'auto';
  const l = String(lang).toLowerCase().trim();
  const primary = l.split(/[-_]/)[0];
  if (primary === 'msa' || primary === 'ar' || l === 'msa' || l === 'ar') return 'ar';
  if (primary === 'en' || l === 'en') return 'en';
  return 'auto';
}

/**
 * Creates and binds custom context menus with full keyboard accessibility.
 */
export function createContextMenu({
  target = document,
  getState = () => ({}),
  onAction = () => {},
  onOpen = () => {},
  onClose = () => {},
  replaceNativeOnInputs = false,
} = {}) {
  let activeMenuEl = null;
  let keydownHandler = null;
  let outsideClickHandler = null;
  let blurHandler = null;
  let previouslyFocusedEl = null;

  function hide() {
    if (!activeMenuEl) return;
    if (activeMenuEl.parentNode) {
      activeMenuEl.parentNode.removeChild(activeMenuEl);
    }
    activeMenuEl = null;

    if (keydownHandler) {
      document.removeEventListener('keydown', keydownHandler, true);
      keydownHandler = null;
    }
    if (outsideClickHandler) {
      document.removeEventListener('pointerdown', outsideClickHandler, true);
      outsideClickHandler = null;
    }
    if (blurHandler) {
      window.removeEventListener('blur', blurHandler);
      window.removeEventListener('resize', blurHandler);
      blurHandler = null;
    }

    if (previouslyFocusedEl && typeof previouslyFocusedEl.focus === 'function') {
      try {
        previouslyFocusedEl.focus();
      } catch (_) {}
      previouslyFocusedEl = null;
    }

    try {
      onClose();
    } catch (_) {}
  }

  function handleContextMenu(e) {
    // F16-59: a right-click can land on the .field .input CHROME (the wrapper's
    // padding or its inline buttons), not the <input> itself. Classifying by the
    // raw target dropped those clicks into the panel-empty menu (no Paste at
    // all), and a paste that did run targeted the wrapper -- insertTextAtCaret
    // then silently no-opped. Resolve the wrapper's own field control first.
    const chrome = e.target?.closest?.('.field .input');
    const targetEl = chrome?.querySelector?.('input, textarea, [contenteditable="true"], [contenteditable=""]')
      || e.target;
    const isInput =
      targetEl &&
      (targetEl.tagName === 'INPUT' ||
        targetEl.tagName === 'TEXTAREA' ||
        targetEl.isContentEditable ||
        targetEl.getAttribute?.('contenteditable') === 'true');

    if (isInput && !replaceNativeOnInputs) {
      return;
    }

    previouslyFocusedEl = document.activeElement;

    e.preventDefault();
    e.stopPropagation();

    hide();

    const state = getState() || {};
    const selectedText = window.getSelection ? window.getSelection()?.toString().trim() : '';

    const menuEl = document.createElement('div');
    menuEl.className = 'menu pop custom-context-menu';
    menuEl.setAttribute('role', 'menu');
    menuEl.setAttribute('aria-label', t('menu.contextMenuLabel'));

    let html;

    // The edit and panel menus are 200px wide. The widget has its own menu window.
    if (isInput && replaceNativeOnInputs) {
      menuEl.classList.add('menu-narrow');
      // Menu 2: Text fields edit menu
      html = `
        <button class="mi" role="menuitem" data-menu-action="cut">
          <svg class="icon"><use href="#i-cut"/></svg>
          <span class="lab">${t('menu.cut')}</span>
          <span class="sc">Ctrl+X</span>
        </button>
        <button class="mi" role="menuitem" data-menu-action="copy">
          <svg class="icon"><use href="#i-copy"/></svg>
          <span class="lab">${t('menu.copy')}</span>
          <span class="sc">Ctrl+C</span>
        </button>
        <button class="mi" role="menuitem" data-menu-action="paste">
          <svg class="icon"><use href="#i-paste"/></svg>
          <span class="lab">${t('menu.paste')}</span>
          <span class="sc">Ctrl+V</span>
        </button>
        <div class="sep" role="separator"></div>
        <button class="mi" role="menuitem" data-menu-action="select-all">
          <svg class="icon"><use href="#i-select"/></svg>
          <span class="lab">${t('menu.selectAll')}</span>
          <span class="sc">Ctrl+A</span>
        </button>
      `;
    } else {
      menuEl.classList.add('menu-narrow');
      // Menu 3: Control Panel Empty Area Menu

      // Mirror the live take state the way the tray menu does; main.js feeds
      // isRecording from the same tamtama://ptt mirroring the panel already
      // tracks. A static "Start recording" labelled a stop action mid-take.
      const panelRecording = Boolean(state.isRecording);
      html = `
        ${selectedText ? `
          <button class="mi" role="menuitem" data-menu-action="copy">
            <svg class="icon"><use href="#i-copy"/></svg>
            <span class="lab">${t('menu.copy')}</span>
            <span class="sc">Ctrl+C</span>
          </button>
          <div class="sep" role="separator"></div>
        ` : ''}
        <button class="mi" role="menuitem" data-menu-action="toggle-recording">
          <svg class="icon"><use href="#${panelRecording ? 'i-stop' : 'i-mic'}"/></svg>
          <span class="lab">${panelRecording ? t('menu.stopRecording') : t('menu.startRecording')}</span>
          <span class="sc" data-role="hotkey"></span>
        </button>
        <button class="mi" role="menuitem" data-menu-action="test-connections">
          <svg class="icon"><use href="#i-refresh"/></svg>
          <span class="lab">${t('menu.testConnections')}</span>
        </button>
        <div class="sep" role="separator"></div>
        <button class="mi" role="menuitem" data-menu-action="open-logs">
          <svg class="icon"><use href="#i-folder"/></svg>
          <span class="lab">${t('menu.openLogs')}</span>
        </button>
      `;
    }

    menuEl.innerHTML = html;
    const hotkeySlot = menuEl.querySelector('[data-role="hotkey"]');
    if (hotkeySlot) hotkeySlot.textContent = state.hotkey || DEFAULT_HOTKEY;
    document.body.appendChild(menuEl);
    activeMenuEl = menuEl;

    // Set initial position. F16-48: a keyboard-invoked menu (the Menu key /
    // Shift+F10 on a focused control) dispatches contextmenu with clientX/Y =
    // 0, which pinned the menu to the viewport corner. Anchor it to the focused
    // element instead; pointer invocations keep their own coordinates.
    const keyboardInvoked = e.clientX === 0 && e.clientY === 0;
    const anchorRect = keyboardInvoked
      ? (previouslyFocusedEl || e.target)?.getBoundingClientRect?.()
      : null;
    const x = keyboardInvoked ? (anchorRect?.left ?? 0) : (e.clientX || 0);
    const y = keyboardInvoked ? (anchorRect?.bottom ?? 0) : (e.clientY || 0);
    menuEl.style.top = `${y}px`;
    menuEl.style.left = `${x}px`;

    // Viewport bound adjustments
    requestAnimationFrame(() => {
      if (!activeMenuEl) return;
      const rect = activeMenuEl.getBoundingClientRect();
      const winW = window.innerWidth;
      const winH = window.innerHeight;

      if (rect.right > winW) {
        activeMenuEl.style.left = `${Math.max(8, winW - rect.width - 8)}px`;
      }
      if (rect.left < 8) {
        activeMenuEl.style.left = '8px';
      }
      if (rect.bottom > winH) {
        activeMenuEl.style.top = `${Math.max(8, winH - rect.height - 8)}px`;
      }
      if (rect.top < 8) {
        activeMenuEl.style.top = '8px';
      }
    });

    // Setup keyboard focus and navigation
    const items = Array.from(menuEl.querySelectorAll('.mi:not([aria-disabled="true"])'));
    if (items.length > 0) {
      items.forEach((it) => it.setAttribute('tabindex', '-1'));
      items[0].setAttribute('tabindex', '0');
      // Focus moves INTO the menu on open (WAI-ARIA menu pattern); leaving it
      // on the previously-focused element meant arrow keys only reached the
      // menu after the first press already moved focus somewhere else.
      items[0].focus();
    }

    // Item click handling
    menuEl.querySelectorAll('[data-menu-action]').forEach((item) => {
      item.addEventListener('click', (ev) => {
        ev.stopPropagation();
        if (item.getAttribute('aria-disabled') === 'true') return;
        const action = item.dataset.menuAction;
        const val = item.dataset.value;
        hide();

        if (action === 'copy' && selectedText) {
          copyTextToClipboard(selectedText);
        } else if (action === 'cut') {
          document.execCommand?.('cut');
        } else if (action === 'paste') {
          pasteClipboardInto(targetEl);
        } else if (action === 'select-all') {
          if (targetEl && typeof targetEl.select === 'function') {
            targetEl.select();
          } else {
            document.execCommand?.('selectAll');
          }
        }

        // F19: a rejected command used to vanish — the caller's optimistic
        // state just stood. Logged here; callers with a toast surface add
        // their own catch handling on top of onAction.
        Promise.resolve(onAction(action, val)).catch((e) => {
          console.warn('context-menu action failed:', action, e);
        });
      });
    });

    // Keyboard navigation (Arrow keys, Escape, numbers 1-4)
    keydownHandler = (ev) => {
      const activeItems = Array.from(menuEl.querySelectorAll('.mi:not([aria-disabled="true"])'));
      if (activeItems.length === 0) return;

      const currentIndex = activeItems.indexOf(document.activeElement);

      if (ev.key === 'ArrowDown') {
        ev.preventDefault();
        const nextIdx = (currentIndex + 1) % activeItems.length;
        activeItems[nextIdx].focus();
      } else if (ev.key === 'ArrowUp') {
        ev.preventDefault();
        const prevIdx = (currentIndex - 1 + activeItems.length) % activeItems.length;
        activeItems[prevIdx].focus();
      } else if (ev.key === 'Escape') {
        ev.preventDefault();
        hide();
      } else if (ev.key === 'Tab') {
        // The menu pattern dismisses on Tab; leaving the overlay open while
        // focus walks away strands it behind whatever comes next.
        ev.preventDefault();
        hide();
      } else if (['1', '2', '3', '4'].includes(ev.key)) {
        const modeMap = { '1': 'raw', '2': 'rewrite', '3': 'tech', '4': 'structured' };
        const modeVal = modeMap[ev.key];
        const modeItem = menuEl.querySelector(`[data-value="${modeVal}"]`);
        if (modeItem) {
          ev.preventDefault();
          modeItem.click();
        }
      }
    };
    document.addEventListener('keydown', keydownHandler, true);

    // Outside click dismissal
    outsideClickHandler = (ev) => {
      if (!activeMenuEl?.contains(ev.target)) {
        hide();
      }
    };
    document.addEventListener('pointerdown', outsideClickHandler, true);

    // Blur / resize dismissal
    blurHandler = () => {
      hide();
    };
    window.addEventListener('blur', blurHandler);
    window.addEventListener('resize', blurHandler);

    try {
      onOpen();
    } catch (_) {}
  }

  target.addEventListener('contextmenu', handleContextMenu);

  return {
    hide,
    destroy() {
      hide();
      target.removeEventListener('contextmenu', handleContextMenu);
    },
  };
}
