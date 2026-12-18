/**
 * Hotkey recording, the command hotkey, and the hotkey-health banner.
 */
import { getState, setState } from '../../../core/store.js';
import { DEFAULT_HOTKEY } from '../../../core/defaults.js';
import { isSameHotkey, isReservedHotkey } from '../../../core/hotkey-rules.js';
import { t } from '../../../i18n/index.js';
import { saveVoicePatch } from '../replacements.js';
import { api } from '../../../core/api.js';
import { toast } from '../../../components/toast.js';
import { el } from '../../../core/dom.js';
import { setVoiceDirty } from './dirty.js';
import { syncModeKeyWarning } from './provider-ui.js';

let isRecordingHotkey = false;

function normalizeKeyCode(code) {
  if (!code) return '';
  if (code.startsWith('Key')) return code.slice(3).toUpperCase();
  if (code.startsWith('Digit')) return code.slice(5);
  if (code.startsWith('Numpad')) return code; // keep "Numpad*" verbatim
  if (/^F\d+$/i.test(code)) return code.toUpperCase();
  const map = {
    Space: 'Space',
    Semicolon: ';',
    Equal: '=',
    Comma: ',',
    Minus: '-',
    Period: '.',
    Slash: '/',
    Backquote: '`',
    BracketLeft: '[',
    BracketRight: ']',
    Quote: "'",
    Backslash: '\\',
    Enter: 'Enter',
    Tab: 'Tab',
    Backspace: 'Backspace',
    Delete: 'Delete',
    Insert: 'Insert',
    Home: 'Home',
    End: 'End',
    PageUp: 'PageUp',
    PageDown: 'PageDown',
    ArrowUp: 'ArrowUp',
    ArrowDown: 'ArrowDown',
    ArrowLeft: 'ArrowLeft',
    ArrowRight: 'ArrowRight',
  };
  return map[code] || code;
}

/**
 * Records one shortcut into `displayId`. The defaults are the dictation
 * shortcut's; feature C passes its own display, saved value and save.
 * `conflict(combo)` names the i18n key of a refusal, or null.
 */
export function startHotkeyRecording(opts = {}) {
  const {
    displayId = 'voice-hotkey-display',
    buttonId = 'btn-recorder-hotkey',
    savedValue = () => getState().config?.voice?.hotkey || DEFAULT_HOTKEY,
    onRecorded = () => setVoiceDirty(true),
    conflict = (combo) =>
      isSameHotkey(combo, getState().config?.voice?.commandHotkey) ? 'command.sameAsCommand' : null,
  } = opts instanceof Event ? {} : opts;
  if (isRecordingHotkey) return;
  isRecordingHotkey = true;
  // F19: a hint written into the display ("needs a modifier", "more than
  // Shift") used to survive cleanup — only the pristine "Press combination"
  // text was restored — and the save then read the hint as the hotkey.
  // Anything short of a real recorded combination restores the saved one.
  let recordedCombo = null;

  const disp = el(displayId);
  if (disp) disp.textContent = t('set.pressCombination');

  const onKeydown = (e) => {
    e.preventDefault();
    e.stopPropagation();

    if (e.key === 'Escape' || e.code === 'Escape') {
      cleanup();
      return;
    }

    const modifiers = [];
    if (e.ctrlKey) modifiers.push('Ctrl');
    if (e.altKey) modifiers.push('Alt');
    if (e.shiftKey) modifiers.push('Shift');
    if (e.metaKey) modifiers.push('Win');

    if (
      [
        'ControlLeft',
        'ControlRight',
        'AltLeft',
        'AltRight',
        'ShiftLeft',
        'ShiftRight',
        'MetaLeft',
        'MetaRight',
        'OSLeft',
        'OSRight',
      ].includes(e.code) ||
      ['Control', 'Alt', 'Shift', 'Meta'].includes(e.key)
    ) {
      return; // Wait for the non-modifier key
    }

    if (modifiers.length === 0) {
      // Require at least one modifier key (Ctrl, Alt, Shift, or Win).
      // F16-52: SAY so -- the old silent return left the "Press combination..."
      // hint up, which read as a dead control.
      if (disp) disp.textContent = t('set.hotkeyNeedsModifier');
      return;
    }

    if (modifiers.length === 1 && modifiers[0] === 'Shift') {
      // A global shortcut intercepts every keystroke system-wide before any
      // app sees it -- Shift alone would swallow every capitalised
      // character and symbol the user ever types anywhere. Same rule
      // main.rs::register_voice_hotkey enforces backend-side.
      if (disp) disp.textContent = t('set.hotkeyNeedsMoreThanShift');
      return;
    }

    const keyName = normalizeKeyCode(e.code);
    if (!keyName) return;
    const combo = [...modifiers, keyName].join(' + ');

    if (isReservedHotkey(combo)) {
      // M33: copy, paste, undo, save, close window. Same rule as
      // main.rs::register_voice_hotkey.
      if (disp) disp.textContent = t('set.hotkeyReserved');
      return;
    }
    const clash = conflict(combo);
    if (clash) {
      if (disp) disp.textContent = t(clash);
      return;
    }

    recordedCombo = combo;
    if (disp) disp.textContent = combo;
    cleanup();
    onRecorded(combo);
  };

  const cleanup = () => {
    isRecordingHotkey = false;
    window.removeEventListener('keydown', onKeydown, true);
    window.removeEventListener('blur', cleanup);
    document.removeEventListener('pointerdown', onPointerDown, true);
    if (!recordedCombo && disp) {
      disp.textContent = savedValue();
    }
  };

  // The listener is capture-phase and calls preventDefault on everything, so
  // leaving it attached swallowed every keystroke in the app. Clicking away or
  // losing focus has to end the capture, not just Escape or a completed combo.
  const onPointerDown = (e) => {
    if (!e.target.closest(`#${buttonId}`)) cleanup();
  };

  window.addEventListener('keydown', onKeydown, true);
  window.addEventListener('blur', cleanup);
  document.addEventListener('pointerdown', onPointerDown, true);
}

/** Feature C: the command shortcut row (Voice page). Saved on its own. */
export function renderCommandHotkey() {
  const hotkey = getState().config?.voice?.commandHotkey || '';
  const disp = el('voice-command-hotkey-display');
  if (disp && !isRecordingHotkey) disp.textContent = hotkey || t('command.off');
  const clear = el('btn-clear-command-hotkey');
  if (clear) clear.hidden = !hotkey;
  const health = el('command-hotkey-health');
  if (health) health.hidden = !hotkey || getState().voice?.commandHotkeyOk !== false;
}

async function saveCommandHotkey(commandHotkey) {
  await saveVoicePatch({ commandHotkey });
  renderCommandHotkey();
  refreshHotkeyHealth();
}

export function initCommandHotkey() {
  el('btn-recorder-command-hotkey')?.addEventListener('click', () =>
    startHotkeyRecording({
      displayId: 'voice-command-hotkey-display',
      buttonId: 'btn-recorder-command-hotkey',
      savedValue: () => getState().config?.voice?.commandHotkey || t('command.off'),
      onRecorded: (combo) => saveCommandHotkey(combo),
      conflict: (combo) =>
        isSameHotkey(combo, getState().config?.voice?.hotkey || DEFAULT_HOTKEY)
          ? 'command.sameAsDictation'
          : null,
    }),
  );
  el('btn-clear-command-hotkey')?.addEventListener('click', () => saveCommandHotkey(''));
}

/**
 * Renders a hotkey string as one <kbd> per key part. `hotkey` is persisted
 * config -- update_config validates only the two base URLs, so nothing stops
 * an out-of-band config.json from putting markup in voice.hotkey. Building
 * elements directly keeps this the same textContent-only path every other
 * dynamic string in the app already goes through.
 */
export function renderHotkeyKbd(container, hotkey) {
  if (!container) return;
  container.textContent = '';
  hotkey.split('+').forEach((part) => {
    const kbd = document.createElement('kbd');
    kbd.textContent = part.trim();
    container.appendChild(kbd);
  });
}

/**
 * Reflects whether Windows actually granted the push-to-talk shortcut.
 * Registration failure used to be discarded, so the rail claimed the shortcut
 * was active while push-to-talk was dead.
 */
let replacedNoticeShown = false;

export async function refreshHotkeyHealth() {
  const statusLine = el('rail-status');
  const led = el('rail-status-led');
  const text = el('rail-status-text');
  const changeBtn = el('rail-shortcut-change');
  if (!led || !text) return;
  let ok;
  let status;
  try {
    status = await api.voiceStatus();
    ok = status?.hotkeyOk !== false;
  } catch (_) {
    // Unknown is not "active": say so instead of leaving the default claim.
    text.dataset.i18n = 'dash.shortcutUnknown';
    text.textContent = t('dash.shortcutUnknown');
    if (statusLine) statusLine.classList.remove('error');
    led.style.background = 'var(--text-3)';
    led.style.boxShadow = 'none';
    return;
  }
  setState({ voice: status });
  syncModeKeyWarning();
  renderCommandHotkey();
  const key = ok ? 'dash.shortcutActive' : 'dash.shortcutBlocked';
  // F-68: say once per session that the app moved off a taken default.
  if (ok && status?.hotkeyReplacedFrom && !replacedNoticeShown) {
    replacedNoticeShown = true;
    toast({
      title: t('dash.shortcutReplaced', {
        from: status.hotkeyReplacedFrom,
        to: status.hotkey || DEFAULT_HOTKEY,
      }),
      timeout: 12000,
    });
  }
  text.dataset.i18n = key;
  text.textContent = t(key);
  if (statusLine) statusLine.classList.toggle('error', !ok);
  led.style.background = ok ? 'var(--ok)' : 'var(--rec)';
  led.style.boxShadow = ok ? '0 0 0 3px var(--ok-soft)' : '0 0 0 3px var(--rec-soft)';
  if (changeBtn) {
    changeBtn.style.display = ok ? 'none' : 'inline-flex';
  }
}
