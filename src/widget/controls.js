/**
 * DOM wiring of the pill's own controls: keyboard shortcuts, the capsule's
 * buttons, and the ring's mode buttons with their keyboard navigation.
 */
import { api, emitTo } from '../core/api.js';
import { errorText } from '../i18n/index.js';
import {
  stopRecording,
  cancelTake,
  setVoiceMode,
  getVoiceMode,
  isTakeInProgress,
} from '../voice/voice.js';
import { ws } from './state.js';
import { updateDockButtons } from './dock.js';
import { el } from '../core/dom.js';
import {
  getProcessingStepLabel,
  scheduleAutoFold,
  showErrorBadge,
  showExpandedState,
  showIdleState,
  showProcessingState,
} from './view.js';

async function handleModeSelect(selectedMode) {
  const previous = getVoiceMode();
  setVoiceMode(selectedMode);
  updateDockButtons();
  try {
    await api.saveConfig({ voice: { defaultMode: selectedMode } });
  } catch (err) {
    // Same rule as the tray and the control panel: a mode that was not saved
    // is not shown, and the user is told why.
    setVoiceMode(previous);
    updateDockButtons();
    if (!isTakeInProgress()) await showErrorBadge(errorText(err));
    return;
  }
  await showIdleState();
}

/** Keyboard handling of the pill itself: ring auto-fold reset, Shift+F10 and Escape. */
export function bindPillKeys() {
  // Any interaction with the open ring (moving the pointer, focusing a dock
  // button, pressing a key) resets its auto-fold timer. Bound once; each event
  // only does work while currentState is 'expanded'.
  if (!ws.autoFoldInteractionsBound) {
    ws.autoFoldInteractionsBound = true;
    const resetAutoFold = () => {
      if (ws.currentState === 'expanded') scheduleAutoFold();
    };
    window.addEventListener('pointermove', resetAutoFold);
    window.addEventListener('focusin', resetAutoFold);
    window.addEventListener('keydown', resetAutoFold);
  }

  window.addEventListener('keydown', async (e) => {
    if (e.key === 'F10' && e.shiftKey && ws.currentState === 'idle') {
      e.preventDefault();
      await showExpandedState();
      return;
    }
    if (e.key === 'Escape') {
      if (ws.currentState === 'recording' || ws.currentState === 'processing') {
        await cancelTake('escape');
        // Hostile C7-2: ends that bypass the toggle never announced the
        // mirror stop — the tray/panel labels kept saying "Stop recording"
        // over a dead take.
        await emitTo(['main', 'menu'], 'tamtama://ptt-mirror', 'stop');
        await showIdleState();
      } else if (ws.currentState === 'expanded') {
        await showIdleState();
      }
    }
  });
}

/** The recording capsule's stop, cancel and auto-Enter buttons and the processing cancel. */
export function bindCapsuleControls() {
  // Capsule stop and cancel buttons
  el('capsule-mic-btn')?.addEventListener('click', async () => {
    const outcome = stopRecording();
    if (outcome === 'stopped') {
      await showProcessingState(getProcessingStepLabel());
    } else {
      await showIdleState();
    }
  });

  el('capsule-cancel-btn')?.addEventListener('click', () => {
    cancelTake('cancel-button');
    showIdleState();
  });

  // Auto-Enter quick toggle: flip optimistically, then persist IMMEDIATELY.
  // An unsaved on-screen state is exactly the settings-page trap this
  // control exists to make impossible ("the switch showed ON but the disk
  // said OFF"), so
  // this control must never sit in a dirty state. A failed write reverts the
  // flip and says why, the same rule as the mode buttons (review R-08).
  el('capsule-enter-btn')?.addEventListener('click', async () => {
    const btn = el('capsule-enter-btn');
    if (!btn || btn.disabled) return;
    const next = btn.getAttribute('aria-pressed') !== 'true';
    btn.setAttribute('aria-pressed', String(next));
    api.debugLog?.(`autoenter=set ${next}`)?.catch?.(() => {});
    try {
      await api.saveConfig({ general: { autoEnter: next } });
    } catch (err) {
      btn.setAttribute('aria-pressed', String(!next));
      api.debugLog?.('autoenter=set failed')?.catch?.(() => {});
      if (!isTakeInProgress()) await showErrorBadge(errorText(err));
    }
  });

  el('proc-cancel-btn')?.addEventListener('click', () => {
    cancelTake('proc-cancel-button');
    showIdleState();
  });
}

/** The ring's mode buttons, its keyboard navigation and the settings button. */
export function bindDockControls() {
  // Ring keyboard navigation (arrows and numbers 1-4).
  const dockButtons = ['btn-mode-raw', 'btn-mode-rewrite', 'btn-mode-tech', 'btn-mode-struct', 'btn-open-settings']
    .map((id) => el(id))
    .filter(Boolean);

  dockButtons.forEach((btn, index) => {
    btn.addEventListener('keydown', (e) => {
      if (e.key === 'ArrowRight' || e.key === 'ArrowDown') {
        e.preventDefault();
        const next = dockButtons[(index + 1) % dockButtons.length];
        next.focus();
      } else if (e.key === 'ArrowLeft' || e.key === 'ArrowUp') {
        e.preventDefault();
        const prev = dockButtons[(index - 1 + dockButtons.length) % dockButtons.length];
        prev.focus();
      } else if (e.key === '1') {
        handleModeSelect('raw');
      } else if (e.key === '2') {
        handleModeSelect('rewrite');
      } else if (e.key === '3') {
        handleModeSelect('tech');
      } else if (e.key === '4') {
        handleModeSelect('structured');
      }
    });
  });

  // Dock mode buttons
  ['raw', 'rewrite', 'tech', 'structured'].forEach((m) => {
    const btnId = m === 'structured' ? 'btn-mode-struct' : `btn-mode-${m}`;
    el(btnId)?.addEventListener('click', () => handleModeSelect(m));
  });

  el('btn-open-settings')?.addEventListener('click', () => {
    api.showMain().catch(() => {});
    showIdleState();
  });
}
