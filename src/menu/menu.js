/**
 * Tamtama — Frameless Menu Window Controller
 */
import { api, listen, waitForTauri } from '../core/api.js';
import { DEFAULT_HOTKEY } from '../core/defaults.js';
import { setLocale, t } from '../i18n/index.js';
import { applyTheme } from '../core/theme.js';
import { installBrowserZoomBlock } from '../core/disable-browser-zoom.js';
import { writeClipboardText } from '../core/clipboard.js';

const menuState = {
  isRecording: false,
  activeMode: 'raw',
  alwaysOnTop: true,
  lastResult: '',
  isWidgetHidden: false,
};
// Index of the currently-focused menu item. renderMenu rebuilds the DOM on
// every PTT/config/transcription event, and unconditionally re-focusing item 1
// discarded arrow-key navigation in progress. Restore this index instead.
let menuNavIndex = 0;

function renderMenu() {
  const container = document.getElementById('menu-container');
  if (!container) return;

  const { isRecording, activeMode, lastResult, isWidgetHidden } = menuState;

  const hotkeyDisplay = menuState.hotkey || DEFAULT_HOTKEY;
  container.innerHTML = `
    <div class="menu" role="menu" aria-label="${t('menu.trayMenuLabel')}">
      <button class="mi" role="menuitem" data-action="toggle-recording">
        <svg class="icon"><use href="#${isRecording ? 'i-stop' : 'i-mic'}"/></svg>
        <span class="lab">${isRecording ? t('menu.stopRecording') : t('menu.startRecording')}</span>
        <span class="sc" data-role="hotkey"></span>
      </button>
${isRecording ? `
      <button class="mi" role="menuitem" data-action="cancel-take">
        <svg class="icon"><use href="#i-x"/></svg>
        <span class="lab">${t('menu.cancelRecording')}</span>
        <span class="sc">Esc</span>
      </button>
` : ''}
      <button class="mi" role="menuitem" data-action="copy-last" ${!lastResult ? 'aria-disabled="true"' : ''}>
        <svg class="icon"><use href="#i-copy"/></svg>
        <span class="lab">${t('menu.copyLastResult')}</span>
      </button>

      <div class="sep" role="separator"></div>
      <div class="hd" role="presentation" data-i18n="menu.mode">${t('menu.mode')}</div>

      <button class="mi" role="menuitemradio" aria-checked="${String(activeMode === 'raw')}" data-action="set-mode" data-mode="raw">
        <span class="dot"></span>
        <span class="lab">${t('menu.modeRaw')}</span>
        <span class="sc">1</span>
      </button>
      <button class="mi" role="menuitemradio" aria-checked="${String(activeMode === 'rewrite')}" data-action="set-mode" data-mode="rewrite">
        <span class="dot"></span>
        <span class="lab">${t('menu.modeRewrite')}</span>
        <span class="sc">2</span>
      </button>
      <button class="mi" role="menuitemradio" aria-checked="${String(activeMode === 'tech')}" data-action="set-mode" data-mode="tech">
        <span class="dot"></span>
        <span class="lab">${t('menu.modeTech')}</span>
        <span class="sc">3</span>
      </button>
      <button class="mi" role="menuitemradio" aria-checked="${String(activeMode === 'structured')}" data-action="set-mode" data-mode="structured">
        <span class="dot"></span>
        <span class="lab">${t('menu.modeStruct')}</span>
        <span class="sc">4</span>
      </button>

      <div class="sep" role="separator"></div>

      <button class="mi" role="menuitem" data-action="open-main">
        <svg class="icon"><use href="#i-window"/></svg>
        <span class="lab">${t('menu.openSettings')}</span>
      </button>

      <button class="mi" role="menuitem" data-action="reset-position">
        <svg class="icon"><use href="#i-move"/></svg>
        <span class="lab">${t('menu.resetPosition')}</span>
      </button>

      ${isWidgetHidden ? `
        <button class="mi" role="menuitem" data-action="show-widget">
          <svg class="icon"><use href="#i-eye"/></svg>
          <span class="lab">${t('menu.showWidget')}</span>
        </button>
      ` : `
        <button class="mi" role="menuitem" data-action="hide-widget">
          <svg class="icon"><use href="#i-eyeoff"/></svg>
          <span class="lab">${t('menu.hideWidget')}</span>
        </button>
      `}

      <div class="sep" role="separator"></div>

      <button class="mi danger" role="menuitem" data-action="quit">
        <svg class="icon"><use href="#i-power"/></svg>
        <span class="lab">${t('menu.quit')}</span>
      </button>
    </div>
  `;

  const hotkeySlot = container.querySelector('[data-action="toggle-recording"] [data-role="hotkey"]');
  if (hotkeySlot) hotkeySlot.textContent = hotkeyDisplay;

  // Restore keyboard focus to the previously-navigated item rather than
  // re-focusing item 1 on every render (which discarded arrow-key navigation).
  const items = Array.from(container.querySelectorAll('.mi:not([aria-disabled="true"])'));
  const activeIndex = Math.min(menuNavIndex, Math.max(items.length - 1, 0));
  if (items[activeIndex]) items[activeIndex].focus();

  // Attach keyboard navigation
  items.forEach((item, index) => {
    item.addEventListener('keydown', (e) => {
      if (e.key === 'ArrowDown') {
        e.preventDefault();
        menuNavIndex = (index + 1) % items.length;
        items[menuNavIndex].focus();
      } else if (e.key === 'ArrowUp') {
        e.preventDefault();
        menuNavIndex = (index - 1 + items.length) % items.length;
        items[menuNavIndex].focus();
      } else if (e.key === 'Escape') {
        e.preventDefault();
        api.hideMenu().catch(() => {});
      } else if (['1', '2', '3', '4'].includes(e.key)) {
        // The shortcut badges the mode items advertise have to do what they
        // say -- the widget ring and the panel context menu wire them already.
        const modeMap = { '1': 'raw', '2': 'rewrite', '3': 'tech', '4': 'structured' };
        const modeItem = container.querySelector(`[data-mode="${modeMap[e.key]}"]`);
        if (modeItem) {
          e.preventDefault();
          modeItem.click();
        }
      }
    });

    item.addEventListener('click', () => {
      const action = item.dataset.action;
      const mode = item.dataset.mode;
      handleAction(action, mode).catch(async (e) => {
        // F19: a failed command used to vanish while the radio kept the
        // optimistic value. Restore the stored truth; the menu window has
        // no toast surface (its capabilities deny emit), so the console
        // carries the reason.
        console.warn('menu action failed:', action, e);
        if (action === 'set-mode') {
          try {
            const cfg = await api.config();
            menuState.activeMode = cfg?.voice?.defaultMode || 'raw';
            renderMenu();
          } catch (_) {}
        } else if (action === 'hide-widget' || action === 'show-widget') {
          // Same rule for the widget item: show the real window state.
          try {
            const visible = await api.isWidgetVisible();
            if (typeof visible === 'boolean') menuState.isWidgetHidden = !visible;
            renderMenu();
          } catch (_) {}
        }
      });
    });
  });
}

async function handleAction(action, mode) {
  if (action === 'toggle-recording') {
    await api.menuToggleRecord();
  } else if (action === 'cancel-take') {
    await api.menuCancelTake();
  } else if (action === 'copy-last' && menuState.lastResult) {
    // Best effort -- the menu closes regardless.
    await writeClipboardText(menuState.lastResult);
  } else if (action === 'set-mode' && mode) {
    menuState.activeMode = mode;
    await api.menuSetMode(mode);
  } else if (action === 'open-main') {
    await api.showMain();
  } else if (action === 'reset-position') {
    await api.menuResetPosition();
  } else if (action === 'hide-widget') {
    menuState.isWidgetHidden = true;
    await api.hideWidget();
  } else if (action === 'show-widget') {
    menuState.isWidgetHidden = false;
    await api.showWidget();
  } else if (action === 'quit') {
    await api.exitApp();
  }
  await api.hideMenu();
}

// Global escape to close
installBrowserZoomBlock(window);

document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') {
    api.hideMenu().catch(() => {});
  }
});

// Suppress default context menu
document.addEventListener('contextmenu', (e) => e.preventDefault());

// Initialize
(async () => {
  if (!(await waitForTauri())) {
    console.warn('Tamtama core is not available; the menu starts with defaults.');
  }
  try {
    const cfg = await api.config();
    if (cfg?.general?.locale) setLocale(cfg.general.locale);
    if (cfg?.voice?.hotkey) menuState.hotkey = cfg.voice.hotkey;
    // Without this the mode radio shows "As-is" checked forever, regardless
    // of the real mode or of changes made from the widget, until the user
    // happens to pick a mode from this menu itself.
    if (cfg?.voice?.defaultMode) menuState.activeMode = cfg.voice.defaultMode;
    applyTheme(cfg?.general?.theme || 'dark');
  } catch (_) {}

  try {
    // Without this "Hide widget" is offered even when the widget is already
    // hidden, on every first open after launch.
    const visible = await api.isWidgetVisible?.();
    if (typeof visible === 'boolean') menuState.isWidgetHidden = !visible;
  } catch (_) {}

  await listen('tamtama://locale', (event) => {
    if (event?.locale) {
      setLocale(event.locale);
      renderMenu();
    }
  });

  // The hotkey shown here is read once at boot above; without this it goes
  // stale the moment the user rebinds it in Settings.
  await listen('tamtama://config', async () => {
    try {
      const cfg = await api.config();
      if (cfg?.voice?.hotkey) menuState.hotkey = cfg.voice.hotkey;
      if (cfg?.voice?.defaultMode) menuState.activeMode = cfg.voice.defaultMode;
      // The stored locale is the truth; the locale event above is only the
      // fast path, so a missed event can no longer leave this menu behind.
      if (cfg?.general?.locale) setLocale(cfg.general.locale);
      applyTheme(cfg?.general?.theme || 'dark');
      renderMenu();
    } catch (_) {}
  });

  // Shown or hidden from any window: the Hide/Show item follows at once.
  await listen('tamtama://widget-visibility', (event) => {
    const visible = event?.payload ?? event;
    if (typeof visible !== 'boolean') return;
    menuState.isWidgetHidden = !visible;
    renderMenu();
  });

  // Approximates recording state from the same signal the widget itself
  // reacts to. Not perfect -- a denied permission still reports "down" here
  // -- but it replaces a label that was wrong unconditionally (always
  // "Start recording", even mid-dictation, while the button it labels
  // actually stops the recording) with one that is right in the common case.
  const mirrorPtt = (event) => {
    const payload = event?.payload ?? event;
    const dir = typeof payload === 'string' ? payload : payload?.state || payload;
    if (dir === 'start' || dir === 'down') {
      menuState.isRecording = true;
    } else if (dir === 'stop' || dir === 'up') {
      menuState.isRecording = false;
    } else if (dir === 'toggle') {
      menuState.isRecording = !menuState.isRecording;
    } else {
      return;
    }
    renderMenu();
  };
  await listen('tamtama://ptt', mirrorPtt);
  // Hostile B4: the widget announces its own takes on the mirror name — its
  // ptt event cannot be reused because emit_to reaches the emitter too.
  await listen('tamtama://ptt-mirror', mirrorPtt);

  // Enables "Copy last result" (permanently disabled otherwise) and clears
  // the recording flag once a take actually finishes.
  await listen('tamtama://transcription-completed', (event) => {
    const data = event?.payload ?? event;
    menuState.isRecording = false;
    menuState.lastResult = data?.processed || data?.transcript || menuState.lastResult;
    renderMenu();
  });

  renderMenu();
})();
