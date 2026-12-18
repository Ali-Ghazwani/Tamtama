/**
 * Starting and ending a take from the pill: the recording state and its
 * watchdogs (recording cap, first partial, transcript silence), the start
 * request with its retry, the pill-click toggle and the silence auto-stop
 * trigger.
 */
import { api, emit, emitTo } from '../core/api.js';
import { setState, getState } from '../core/store.js';
import { t, localizeBackendMessage } from '../i18n/index.js';
import {
  startRecording,
  stopRecording,
  cancelTake,
  setVoiceMode,
  setVoiceLanguage,
  isTakeInProgress,
  refreshVoiceStatus,
  lastTakeUsedStreaming,
} from '../voice/voice.js';
import { ws } from './state.js';
import { setWidgetState } from './cancel-hotkey.js';
import { syncEnterToggle } from './dock.js';
import { el } from '../core/dom.js';
import {
  armAutoStop,
  autoStopEnabled,
  autoStopSeconds,
  disarmAutoStop,
  ensureAutoStopEngine,
} from './engine.js';
import { webDebugLog } from './log.js';
import { getMeterAnalyser, startAudioMetering } from './metering.js';
import { clearFirstPartialWatchdog, clearTimers, clearTranscriptSilenceTimer } from './timers.js';
import {
  getProcessingStepLabel,
  setVisibility,
  showErrorBadge,
  showIdleState,
  showProcessingState,
  syncMicLabel,
} from './view.js';
import { syncWindowSize } from './window-size.js';

// F16-13: bound for "stream started but nothing came back". Generous on
// purpose: a user who is silent at take-start produces no partials either.
const FIRST_PARTIAL_TIMEOUT_MS = 45_000;

export const MAX_RECORDING_MS = 300000; // 5 minutes max recording limit

export function bumpStartGeneration() {
  ws.startGeneration += 1;
  return ws.startGeneration;
}

/** A take keeps capturing this long after a real release (last syllable). */
export const RELEASE_TAIL_MS = 200;

/**
 * @param {{ pressedAt?: number }} [opts] press time (performance.now()) the
 *   take's pre-roll is measured from.
 */
export async function requestStartRecording({ pressedAt, kind } = {}) {
  const token = bumpStartGeneration();
  // F7-01b heal: an empty store (boot-time IPC miss) used to mis-route the
  // provider; routing is backend-truth now (F7-01a), and this one fetch
  // restores mode/locale/enter-toggle for the take. Only on the rare broken
  // path — a healthy boot never pays it.
  if (!getState().config?.ai) {
    try {
      const healed = await api.config();
      setState({ config: healed });
      // Hostile C7-1: voice.js snapshotted mode/lang at initVoice — before
      // this heal could land — so the first take after a broken boot
      // dictated as raw/auto whatever the config said.
      setVoiceMode(healed?.voice?.defaultMode || 'raw');
      setVoiceLanguage(healed?.voice?.defaultLang || 'auto');
    } catch (_) {}
  }
  // F15-01: startRecording now REPORTS why it refused ('not-ready' / 'busy')
  // instead of returning undefined. A single awaited call + outcome check
  // replaces every timing guess (F13's statusKnown() guard included): if the
  // module's `ready` was stale when the take kicked off but the fresh status
  // says ready, we simply start again — the recording UI is only shown once
  // a recorder actually exists, so the phantom first press (log: `transcript
  // auto-stop armed` / `armed:` with NO `take:` line, twice in the field)
  // is structurally impossible.
  // FS-302: a stale loser used to walk away from its still-running
  // startRecording — a 'started' resolution then left a live take nobody
  // owned (the ghost take). Both stale gates now await the in-flight start
  // and stop what it actually started.
  const abandonStale = async (outcome) => {
    if (outcome === 'started' && isTakeInProgress()) {
      await stopRecording();
    }
    return 'stale';
  };
  const startPromise = startRecording({ pressedAt, kind });
  const status = await refreshVoiceStatus();
  if (token !== ws.startGeneration) {
    return abandonStale(await startPromise);
  }
  if (!status.ready) {
    await cancelTake('not-ready');
    // A-037: the reason is backend truth — "Live streaming is off..." needs its
    // own message, not the generic missing-key one.
    showErrorBadge(localizeBackendMessage(status.reason) || t('widget.missingKey'));
    await emit('tamtama://setup');
    api.showMain().catch(() => {});
    return 'not-ready';
  }
  let startOutcome = await startPromise;
  if (token !== ws.startGeneration) return abandonStale(startOutcome);
  if (startOutcome === 'not-ready' || startOutcome === 'busy') {
    // The stale-gate case: the fresh status above says ready, so one retry
    // now starts for real. Anything else still refusing is surfaced by the
    // not-ready branch on the NEXT press (its refresh will report it).
    startOutcome = await startRecording({ pressedAt, kind });
  }
  if (startOutcome === 'not-ready' || startOutcome === 'busy') {
    // F16-M4-01: while a take is genuinely in progress, painting the idle UI
    // here is what orphaned live takes in the field (the ghost take): the
    // pill showed idle over a running recording and every later press was
    // refused as busy. Whoever owns the take owns the screen.
    if (isTakeInProgress()) return 'busy';
    await showIdleState();
    return 'not-ready';
  }
  if (startOutcome !== 'started') {
    // 'aborted' / 'failed' / 'stale' / 'unavailable': the actor that caused
    // the refusal already owns the UI — the aborter set idle, onError already
    // showed (and auto-folds) the error badge. Painting the recording state
    // here used to stomp that error and leave a dead take ticking (F16-02).
    return startOutcome;
  }
  await showRecordingState();
  if (token !== ws.startGeneration) return 'stale';
  return 'started';
}

// F16-M4-01: the pill click is a TOGGLE, exactly like the hotkey (the ptt
// 'toggle' branch) and the tray menu. Calling requestStartRecording()
// unconditionally meant a click during an active take was refused 'busy' and
// the retry branch painted the idle UI over the live recording — the field
// "dead icon": the orphaned take kept the mic streaming with every bound
// disarmed, and every later press was refused until restart.
export async function handleRecordToggle(pressedAt) {
  if (isTakeInProgress()) {
    // F30: ending a take invalidates any in-flight requestStartRecording
    // token, so its stale checks after the awaits cannot paint the recording
    // UI back over this stop.
    bumpStartGeneration();
    const res = stopRecording({ tailMs: RELEASE_TAIL_MS });
    if (res === 'stopped') {
      await showProcessingState(getProcessingStepLabel());
    } else {
      await showIdleState();
    }
    // F16-M4 leftover: the tray/menu path announces the resulting state so
    // both mirrors track a take that did not come from the hotkey. The pill
    // click was the one entry point that stayed silent.
    // Hostile B4: Tauri's emit_to does NOT scope JS listeners registered
    // with EventTarget::Any — the emitting window receives its own event
    // too, so announcing on tamtama://ptt re-entered this window's own PTT
    // listener. The mirror event name is the structural fix.
    await emitTo(['main', 'menu'], 'tamtama://ptt-mirror', 'stop');
    return;
  }
  await requestStartRecording({ pressedAt });
  await emitTo(['main', 'menu'], 'tamtama://ptt-mirror', isTakeInProgress() ? 'start' : 'stop');
}

/**
 * Silence confirmed: stop the recording, exactly like the pill's stop button.
 * The trailing silence is trimmed downstream by blobToWav's adaptive
 * trimSilence pass, so nothing extra is needed here. Exported so the widget
 * test can drive it.
 */
export async function onAutoStopTrigger() {
  // F30: same token invalidation as every other stop path.
  bumpStartGeneration();
  const res = stopRecording();
  if (res === 'stopped') {
    await showProcessingState(getProcessingStepLabel());
  }
  // Hostile C7-2: auto-stop bypasses the toggle, so its end needs its own
  // mirror announcement.
  await emitTo(['main', 'menu'], 'tamtama://ptt-mirror', 'stop');
}
// The engine (engine.js) calls whatever is plugged in here when it confirms silence.
ws.autoStopTrigger = onAutoStopTrigger;

/**
 * F16-13: bounds "the stream started but nothing ever came back". A dead
 * WebSocket produces no partial, so `noteTranscriptActivity` never arms the
 * silence countdown and the take would hang to the 5-minute cap.
 */
export function armFirstPartialWatchdog() {
  clearFirstPartialWatchdog();
  ws.firstPartialTimer = setTimeout(async () => {
    ws.firstPartialTimer = null;
    if (ws.currentState !== 'recording') return;
    webDebugLog('first-partial watchdog fired: no transcript within 45s');
    await onAutoStopTrigger();
  }, FIRST_PARTIAL_TIMEOUT_MS);
}

/**
 * Arms the transcript-activity auto-stop (F14-01). The countdown only starts
 * once the first non-empty partial arrives and resets on every later one;
 * expiry follows the DSP gate's exact stop path. The DSP gate stays disarmed
 * for this take — its RMS threshold is deaf to soft trailing speech, which
 * made the configured seconds start ~2s before the user finished talking.
 */
export function armTranscriptAutoStop() {
  // Speech-seen flag resets per take, auto-stop on or off: the first-partial
  // watchdog is cleared only on the take's first partial, so a flag left over
  // from an earlier take cut every later streaming take at 45 s. The timer
  // itself is only scheduled by onPartial once transcript activity exists.
  ws.transcriptSpeechSeen = false;
  clearTranscriptSilenceTimer();
  const cfg = getState().config || {};
  if (!autoStopEnabled(cfg)) return;
  webDebugLog(`transcript auto-stop armed: ${autoStopSeconds(cfg) * 1000}ms`);
}

/** Called from onPartial: a live transcript update = the user is talking. */
export function noteTranscriptActivity() {
  if (ws.currentState !== 'recording') return;
  if (!ws.transcriptSpeechSeen) {
    ws.transcriptSpeechSeen = true;
    clearFirstPartialWatchdog(); // F16-13: the stream is alive.
  }
  clearTranscriptSilenceTimer();
  const cfg = getState().config || {};
  if (!autoStopEnabled(cfg)) return;
  const ms = autoStopSeconds(cfg) * 1000;
  ws.transcriptSilenceTimer = setTimeout(async () => {
    ws.transcriptSilenceTimer = null;
    if (ws.currentState !== 'recording') return;
    webDebugLog(`transcript auto-stop fired: partial_idle=${ms}ms`);
    await onAutoStopTrigger();
  }, ms);
}

export async function showRecordingState() {
  clearTimers();
  setWidgetState('recording');
  syncMicLabel();
  syncEnterToggle();

  setVisibility({
    rootClass: 'recording',
    showIds: ['widget-root', 'widget-capsule'],
    hideIds: ['mic-ring', 'widget-processing', 'widget-done'],
  });

  const timerVal = el('timer-val');
  if (timerVal) timerVal.textContent = '0:00';
  ws.recordingStartAt = Date.now();
  ws.recordingTimer = setInterval(() => {
    if (ws.partialActive) return;
    const elapsed = Math.floor((Date.now() - ws.recordingStartAt) / 1000);
    const m = Math.floor(elapsed / 60);
    const s = String(elapsed % 60).padStart(2, '0');
    if (timerVal) timerVal.textContent = `${m}:${s}`;
  }, 1000);

  const wave = el('capsule-wave');
  if (wave) wave.classList.remove('paused');

  // Ensure the shared persistent audio engine exists BEFORE anything taps the
  // stream this take, then meter and arm off it. A warm mic has already stashed
  // its stream here, so this creates the engine and both steps land. A cold mic
  // has no stream yet -- the engine cannot be created -- and this call resolves
  // null, leaving onStream to meter and arm once the device arrives.
  await ensureAutoStopEngine(ws.widgetActiveStream);
  // F11: a quick stop/cancel while the await above was pending must not have
  // this stale transition re-arm timers or repaint the recording size.
  if (ws.currentState !== 'recording') return;
  startAudioMetering(getMeterAnalyser());

  // Arm this take's auto-stop. Streaming takes (F14-01) count the configured
  // silence from the LAST live transcript update: the DSP gate's RMS
  // threshold is deaf to soft trailing speech, which started the countdown
  // ~2s before the user finished talking. Sync providers keep the DSP gate.
  if (lastTakeUsedStreaming()) {
    disarmAutoStop('streaming-take');
    armTranscriptAutoStop();
    armFirstPartialWatchdog();
  } else {
    await armAutoStop();
  }
  // F11: same staleness gate after the second await.
  if (ws.currentState !== 'recording') return;

  // Watchdog timeout to prevent getting permanently stuck if left recording
  ws.processingTimeoutTimer = setTimeout(async () => {
    if (ws.currentState === 'recording') {
      bumpStartGeneration();
      const outcome = stopRecording();
      if (outcome === 'stopped') {
        await showProcessingState(getProcessingStepLabel());
      } else {
        await showIdleState();
      }
    }
  }, MAX_RECORDING_MS);

  await syncWindowSize('recording').catch((e) => console.warn('syncWindowSize failed:', e));
}
