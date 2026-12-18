/**
 * Everything the widget hears from outside it: the PTT hotkeys, the tray and
 * panel commands, the global Escape, config and locale changes, and pipeline
 * notices.
 */
import { api, listen, emitTo } from '../core/api.js';
import { setState } from '../core/store.js';
import { setLocale, applyI18n, t } from '../i18n/index.js';
import { applyTheme } from '../core/theme.js';
import {
  stopRecording,
  cancelTake,
  setVoiceMode,
  setVoiceLanguage,
  isTakeInProgress,
  invalidateDelivery,
  isTap,
  refreshVoiceStatus,
  currentTakeId,
  cancelTapTake,
} from '../voice/voice.js';
import { ws } from './state.js';
import { syncEnterToggle, updateDockButtons } from './dock.js';
import { releaseWarmMicIfKeyGone } from './health.js';
import { bumpStartGeneration, RELEASE_TAIL_MS, requestStartRecording } from './recording.js';
import {
  getProcessingStepLabel,
  showErrorBadge,
  showIdleState,
  showProcessingState,
} from './view.js';
import { IDLE_SIZE, saveWidgetPosition, syncWindowSize } from './window-size.js';

/** Everything the widget hears from outside it: the PTT hotkeys, other windows, and the backend. */
export async function bindBackendListeners() {
  // Listen for backend PTT events
  let pttDownAt = 0;
  // H-02: the take id before this press, so a tap cancels only its own take.
  let pttDownTakeId = 0;
  // Feature C: the command shortcut runs the same press/release machine; its
  // take is a command (`kind`).
  const onPtt = (kind) => async (event) => {
    const payload = event?.payload ?? event;
    const dir = typeof payload === 'string' ? payload : payload?.state || payload;
    if (dir === 'toggle') {
      // isRecordingNow() is false for the whole getUserMedia await -- a quick
      // stop press in that window would otherwise be routed back into
      // starting again, leaving the mic open with no way to reach it.
      if (isTakeInProgress()) {
        const res = stopRecording({ tailMs: RELEASE_TAIL_MS });
        if (res === 'stopped') {
          await showProcessingState(getProcessingStepLabel());
        } else if (ws.currentState !== 'processing') {
          await showIdleState();
        }
      } else {
        await requestStartRecording({ pressedAt: performance.now(), kind });
      }
      return;
    }
    if (dir === 'start' || dir === 'down') {
      pttDownAt = Date.now();
      pttDownTakeId = currentTakeId();
      await requestStartRecording({ pressedAt: performance.now(), kind });
    } else if (dir === 'stop' || dir === 'up') {
      bumpStartGeneration();
      // F19: a sub-300ms hold is an accidental graze — the take it started
      // captured nothing meaningful, and running the full start→stop cycle
      // for it only surfaced the "couldn't hear that clearly" error. Cancel
      // it silently; a quick stop during the connect window keeps its own
      // silent-abort contract inside stopRecording.
      // H-02: only the take this press started is cancelled. An earlier take
      // still transcribing (or inside its release tail) is left alone.
      if (pttDownAt && isTakeInProgress() && isTap(pttDownAt, Date.now())) {
        pttDownAt = 0;
        if ((await cancelTapTake(pttDownTakeId)) === 'cancelled') {
          await showIdleState();
          return;
        }
      }
      pttDownAt = 0;
      const res = stopRecording({ tailMs: RELEASE_TAIL_MS });
      if (res === 'stopped') {
        await showProcessingState(getProcessingStepLabel());
      } else if (ws.currentState !== 'processing') {
        // Hostile C1: a late 'up' (auto-stop / cap / breaker already ended
        // the take) must not repaint idle over the processing state — that
        // repaint clears the very watchdog bounding the hung finish.
        await showIdleState();
      }
    }
  };
  await listen('tamtama://ptt', onPtt(undefined));
  await listen('tamtama://ptt-command', onPtt('command'));

  // IPC Event listeners from other windows / menus
  await listen('widget-toggle-record', async () => {
    if (isTakeInProgress()) {
      const res = stopRecording();
      if (res === 'stopped') {
        await showProcessingState(getProcessingStepLabel());
      } else {
        await showIdleState();
      }
    } else {
      await requestStartRecording();
    }
    // Tray / panel start never emits PTT; menu and the control-panel
    // context menu only mirror the PTT events. Announce the resulting
    // state so those labels track a take that did not come from the hotkey.
    // Hostile B4: the mirror name — see handleRecordToggle.
    await emitTo(['main', 'menu'], 'tamtama://ptt-mirror', isTakeInProgress() ? 'start' : 'stop');
  });

  await listen('mode-changed', (event) => {
    if (event?.mode) {
      setVoiceMode(event.mode);
      updateDockButtons();
    }
  });

  const saveCurrentPosition = async () => {
    try {
      await saveWidgetPosition();
    } catch (_) {}
  };

  window.addEventListener('blur', () => {
    // A blur while the ring is open (the user clicked into another app) is
    // the one close path pointerdown-outside cannot see -- that listener
    // only observes clicks landing inside our own window.
    if (ws.currentState === 'expanded') {
      showIdleState();
    }
    if (!ws.ringClosePending) saveCurrentPosition(); // F16-24
  });

  // F16-17/FA-03: Escape stops a long typed injection at the next chunk. A
  // take at the 500k-character cap is ~10 minutes of keystrokes; without this
  // the only way out was to let it finish. The old gate demanded the
  // 'processing' state, but delivery runs while the widget already shows
  // done/idle (setTranscript is unawaited and onTranscribed flips the state
  // synchronously), so the gate never matched an in-flight injection. Any
  // state that does not carry its own Escape behavior — recording cancels
  // the take, expanded closes the panel — can host a delivery. A cancel with
  // nothing in flight is harmless, and the FA-02 epoch keeps it cancelled.
  const escapeDelivery = async () => {
    api.cancelInjection?.();
    // A-029: an error badge folds to idle over a still-live take — Escape
    // must reach it here, because the recording-state gate above misses it.
    if (isTakeInProgress()) {
      await cancelTake('escape-badge');
      await showIdleState();
    } else {
      // B5: nothing recording, but a delivery may be mid-flight; its Enter
      // must not follow a paste the user just cancelled.
      invalidateDelivery();
    }
  };
  window.addEventListener('keydown', async (e) => {
    if (e.key === 'Escape' && ws.currentState !== 'recording' && ws.currentState !== 'expanded') {
      await escapeDelivery();
    }
  });

  // R-08: the global Escape (registered by Rust while a take is live).
  await listen('tamtama://cancel-take', async () => {
    if (ws.currentState === 'recording' || ws.currentState === 'processing') {
      await cancelTake('escape-global');
      await emitTo(['main', 'menu'], 'tamtama://ptt-mirror', 'stop');
      await showIdleState();
      return;
    }
    await escapeDelivery();
  });

  await listen('widget-reset-pos', async () => {
    // M12: during a take the pill is the only sign of a live microphone, and
    // the idle repaint below would also disarm auto-stop. Leave the take alone.
    if (isTakeInProgress()) return;
    try {
      await api.saveConfig({ general: { widgetX: -1, widgetY: -1 } });
      if (api.setWidgetBounds) {
        await api.setWidgetBounds(IDLE_SIZE, IDLE_SIZE, false, 50, 50);
      } else {
        await api.setWidgetSize(IDLE_SIZE, IDLE_SIZE);
      }
    } catch (_) {
      await syncWindowSize('idle').catch((e) => console.warn('syncWindowSize failed:', e));
    }
    showIdleState();
  });

  await listen('tamtama://locale', (event) => {
    const nextLocale = event?.locale || 'en';
    setLocale(nextLocale);
    applyI18n();
  });

  await listen('tamtama://config', async () => {
    try {
      const cfg = await api.config();
      setState({ config: cfg });
      applyTheme(cfg?.general?.theme || 'dark');
      setLocale(cfg?.general?.locale || 'en');
      applyI18n();
      // L-1: the user's spoken-language and default-mode selections must reach
      // the recorder on the next take. The config listener used to repaint
      // theme/locale only, so a change on the Settings page was invisible to
      // the recorder until the app restarted. setVoiceLanguage/setVoiceMode
      // feed voice.js's module state, which transcribe() reads; updateDockButtons
      // keeps the ring's pressed state in agreement with the new mode.
      setVoiceLanguage(cfg?.voice?.defaultLang || 'auto');
      setVoiceMode(cfg?.voice?.defaultMode || 'raw');
      updateDockButtons();
      // A settings-page save of autoEnter/autoPaste must reach the pill's
      // toggle on the next paint, same rule as the mode/language sync above.
      syncEnterToggle();
      // F-58: a save that removed the speech key closes the microphone now,
      // not on the next 30 s health tick.
      await refreshVoiceStatus();
      releaseWarmMicIfKeyGone('key-removed');
    } catch (_) {}
  });

  // A-031: the point-of-use surface for pipeline notices. The control panel's
  // toast is invisible during dictation; a delivered-as-spoken degrade or a
  // partial delivery (A-028) must be visible on the pill itself. Rust notices
  // carry i18n keys; frontend notices carry pre-localised literals — t()
  // passes literals through, so one path serves both.
  // A success notice is the pill's own done state announcing itself again;
  // routing it into showErrorBadge painted every "Copied to clipboard!" red
  // and tore down the meter/timers of whatever take was live. The done
  // capsule plus the control panel's toast already carry it. Everything
  // else — Rust's info-variant pipeline degradations included (A-031) —
  // still lands on the pill's only message surface.
  await listen('tamtama://notice', (event) => {
    const payload = event?.payload ?? event;
    if (!payload?.title) return;
    if (payload.variant === 'success') return;
    // R-10: an info notice is about an EARLIER take (every Rust notice is
    // info). Ending the live take over it cut or cancelled the user's next
    // dictation; it waits for idle instead, like a superseded failure.
    if (payload.variant === 'info' && isTakeInProgress()) {
      ws.deferredFailure ??= t(payload.title);
      return;
    }
    // A-029 parity with onError: the badge clears every watchdog, so a
    // non-success notice landing on a live take must end the take first —
    // no hot mic can survive under a badge (a previous take's slow delivery
    // failure used to tear down the NEXT take's UI over a hot recorder).
    if (isTakeInProgress()) {
      bumpStartGeneration();
      const outcome = stopRecording();
      if (outcome !== 'stopped') cancelTake('notice');
    }
    showErrorBadge(t(payload.title));
  });
}
