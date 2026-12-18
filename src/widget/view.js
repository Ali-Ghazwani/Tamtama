/**
 * The pill's visual states: idle, expanded (the ring), processing, done, error
 * and permission-denied. Each one clears the previous state's timers, sets the
 * state, paints the DOM and sizes the window.
 */
import { getState } from '../core/store.js';
import { t } from '../i18n/index.js';
import { cancelTake, getVoiceMode, isTakeInProgress } from '../voice/voice.js';
import { ws } from './state.js';
import { setWidgetState } from './cancel-hotkey.js';
import { updateDockButtons } from './dock.js';
import { el } from '../core/dom.js';
import { disarmAutoStop } from './engine.js';
import { stopAudioMetering } from './metering.js';
import { clearTimers } from './timers.js';
import { syncWindowSize } from './window-size.js';

const RING_CLOSE_MS = 220; // matches .ring's close transition (widget.css)

export const MAX_PROCESSING_MS = 120000; // headroom after the recording ends, not a hard cap

/** Processing watchdog: at least MAX_PROCESSING_MS, plus the take's own length. */
export function processingBudgetMs(recordedMs) {
  const elapsed = Number.isFinite(recordedMs) && recordedMs > 0 ? recordedMs : 0;
  return elapsed + MAX_PROCESSING_MS;
}

export async function showPermissionDeniedState() {
  clearTimers();
  setWidgetState('err');
  stopAudioMetering();
  // A take never started (or died at permission); end it for the engine too.
  disarmAutoStop('permission-denied');
  syncMicLabel();

  const timerVal = el('timer-val');
  if (timerVal) timerVal.textContent = t('widget.permissionDenied');

  setVisibility({
    rootClass: 'err',
    showIds: ['widget-root', 'widget-capsule'],
    hideIds: ['mic-ring', 'widget-processing', 'widget-done'],
  });

  const wave = el('capsule-wave');
  if (wave) wave.classList.add('paused');

  await syncWindowSize('recording').catch((e) => console.warn('syncWindowSize failed:', e));

  // Stored in the shared auto-fold slot, not a throwaway local: clearTimers()
  // (run at the top of every state transition, including a second call to
  // this same function) can then cancel it. Left unstored, a second
  // permission-denied display raised before the first one's 1600ms elapsed
  // was torn down by the first timer instead of running its own full delay.
  ws.autoFoldTimer = setTimeout(async () => {
    if (ws.currentState === 'err') {
      await showIdleState();
    }
  }, 1600);
}

export function setVisibility({ rootClass, showIds, hideIds }) {
  const root = el('widget-root');
  if (root) root.className = `w ${rootClass}`;

  showIds.forEach((id) => {
    const element = el(id);
    if (element) {
      element.style.display = '';
      element.hidden = false;
    }
  });

  hideIds.forEach((id) => {
    const element = el(id);
    if (element) {
      element.style.display = 'none';
      element.hidden = true;
    }
  });
}

export function getProcessingStepLabel() {
  const mode = getVoiceMode();
  if (mode === 'raw') {
    return t('voice.transcribing');
  }
  if (mode === 'tech') {
    return t('voice.processingTech');
  }
  if (mode === 'structured') {
    return t('voice.processingStruct');
  }
  return t('voice.rewriting');
}

/** (Re)arms the expanded-state auto-fold. Resetting the timer on interaction
 *  stops the 4s watchdog from collapsing the ring under the user's cursor while
 *  they are still reading or selecting a mode. */
export function scheduleAutoFold(ms = 4000) {
  clearTimeout(ws.autoFoldTimer);
  ws.autoFoldTimer = setTimeout(() => {
    if (ws.currentState === 'expanded') {
      showIdleState();
    }
  }, ms);
}

/** Reflects the take state on the round mic button's accessible name, so a
 *  screen reader announces the action the button will actually perform. */
export function syncMicLabel() {
  const btn = el('widget-circle-btn');
  if (!btn) return;
  const recording = ws.currentState === 'recording';
  const key = recording ? 'a11y.stopRecording' : 'a11y.startRecording';
  btn.setAttribute('data-i18n-aria', key);
  btn.setAttribute('aria-label', t(key));
}

/**
 * @param {{ immediate?: boolean }} [opts] `immediate: true` skips the ring's
 *   close bounce and restores the window right away instead of ~220ms later.
 *   Used when something else needs the restore to have already happened --
 *   starting an OS-level drag, for one: that restore sets the widget's exact
 *   pre-ring origin, and a drag already in flight when it lands 220ms late
 *   would get yanked back to that origin mid-gesture.
 */
export async function showIdleState({ immediate = false } = {}) {
  if (ws.deferredFailure && !isTakeInProgress()) {
    const message = ws.deferredFailure;
    ws.deferredFailure = null;
    return showErrorBadge(message);
  }
  stopAudioMetering();
  clearTimers();
  const closingRing = ws.currentState === 'expanded';
  setWidgetState('idle');
  // F16-24: while the ring-close restore is in flight, the window origin is
  // still the displaced ring origin; the blur handler must not persist it.
  ws.ringClosePending = closingRing && !immediate;
  syncMicLabel();
  disarmAutoStop('idle');

  el('mic-ring')?.classList.remove('open');
  if (closingRing && !immediate) {
    // Let the ring's own close bounce (the unpublished mic-ring design brief, step 19) finish
    // before the window shrinks back to the idle size. Shrinking immediately
    // would clip the ring mid-animation instead of letting it visibly
    // collapse.
    await new Promise((resolve) => setTimeout(resolve, RING_CLOSE_MS));
    if (ws.currentState !== 'idle') {
      // Something newer -- a fresh recording, another transition -- took
      // over while the bounce played out. That transition's own visibility
      // and window-size calls are the current truth; finishing this stale
      // one would stomp them (e.g. hiding an already-live recording).
      ws.ringClosePending = false;
      return;
    }
  }

  setVisibility({
    rootClass: 'idle',
    showIds: ['mic-ring'],
    hideIds: ['widget-root', 'widget-capsule', 'widget-processing', 'widget-done'],
  });

  await syncWindowSize('idle').catch((e) => console.warn('syncWindowSize failed:', e));
  ws.ringClosePending = false;
}

export async function showExpandedState() {
  stopAudioMetering();
  clearTimers();
  setWidgetState('expanded');

  setVisibility({
    // 'widget-circle-btn' is redundant here -- it is a permanent child of
    // #mic-ring, shown whenever the container is -- but kept explicit so the
    // mic button being visible through the ring-open transition (it used to
    // disappear when the old dock expanded) stays a readable guarantee
    // rather than an inference from DOM nesting.
    rootClass: 'expanded',
    showIds: ['mic-ring', 'widget-circle-btn'],
    hideIds: ['widget-root', 'widget-capsule', 'widget-processing', 'widget-done'],
  });

  updateDockButtons();
  // Grow the window to the ring's size before blooming it open, so the
  // 220ms bounce plays over an already-correct window rather than being
  // clipped by a still-shrinking one.
  await syncWindowSize('expanded').catch((e) => console.warn('syncWindowSize failed:', e));
  await new Promise((resolve) => requestAnimationFrame(() => resolve()));
  el('mic-ring')?.classList.add('open');

  const currentMode = getVoiceMode();
  const activeBtnId = currentMode === 'structured' ? 'btn-mode-struct' : `btn-mode-${currentMode}`;
  el(activeBtnId)?.focus();
  syncMicLabel();

  // Auto-fold back to idle after 4 seconds -- reset by any interaction so the
  // ring does not collapse mid-selection.
  scheduleAutoFold();
}

export async function showProcessingState(label) {
  stopAudioMetering();
  clearTimers();
  setWidgetState('processing');
  syncMicLabel();
  disarmAutoStop('processing');

  const textLabel = label || getProcessingStepLabel();

  setVisibility({
    rootClass: 'processing',
    showIds: ['widget-root', 'widget-processing'],
    hideIds: ['mic-ring', 'widget-capsule', 'widget-done'],
  });

  const statusTxt = el('capsule-status');
  if (statusTxt) {
    statusTxt.textContent = textLabel;
    // Reset here rather than relying on the error state's deferred restore,
    // which clearTimers() cancels whenever a new state starts before it
    // folds -- and with it the error's hover title.
    statusTxt.className = 'txt capsule-status';
    statusTxt.removeAttribute('title');
  }

  // Generous watchdog: a 5-minute take plus STT/LLM cannot finish inside the
  // 2-minute constant. Scale by how long this take actually ran.
  const recordedMs = ws.recordingStartAt ? Date.now() - ws.recordingStartAt : 0;
  ws.processingTimeoutTimer = setTimeout(() => {
    if (ws.currentState === 'processing') {
      cancelTake('processing-timeout');
      showErrorBadge(t('widget.failed'));
    }
  }, processingBudgetMs(recordedMs));

  await syncWindowSize('processing').catch((e) => console.warn('syncWindowSize failed:', e));
}

export async function showDoneState(wordCount = 0) {
  stopAudioMetering();
  clearTimers();
  setWidgetState('done');
  syncMicLabel();
  // Defensive: processing already disarmed the engine; this exit makes the
  // disarm unconditional.
  disarmAutoStop('done');

  setVisibility({
    rootClass: 'done',
    showIds: ['widget-root', 'widget-done'],
    hideIds: ['mic-ring', 'widget-capsule', 'widget-processing'],
  });

  const doneTxt = el('done-text');
  if (doneTxt) {
    const cfg = getState().config || {};
    const autoCopy = cfg.voice?.autoCopy === true;
    const legacy = cfg.voice?.legacyCopiedAnnouncement === true;
    const announceCopied = legacy || autoCopy;
    if (wordCount > 0) {
      // F16-53: `count` opts into the plural form -- "1 word" / "كلمة واحدة"
      // instead of the uncounted "1 words" / "1 كلمات".
      doneTxt.textContent = announceCopied
        ? t('widget.copiedWords', { words: wordCount, count: wordCount })
        : t('widget.capturedWords', { words: wordCount, count: wordCount });
    } else {
      doneTxt.textContent = announceCopied ? t('widget.copiedCompact') : t('widget.capturedCompact');
    }
  }

  await syncWindowSize('done').catch((e) => console.warn('syncWindowSize failed:', e));

  ws.autoFoldTimer = setTimeout(async () => {
    if (ws.currentState === 'done') {
      await showIdleState();
    }
  }, 2000);
}

// A fixed 2.5 s was too short to read a provider's reason. The badge stays
// about 60 ms per character, between 2.5 s and 8 s; recording still starts
// at once from the error state.
const ERROR_BADGE_MIN_MS = 2500;

const ERROR_BADGE_MAX_MS = 8000;

function errorBadgeMs(text) {
  const ms = 1500 + 60 * String(text || '').length;
  return Math.min(ERROR_BADGE_MAX_MS, Math.max(ERROR_BADGE_MIN_MS, ms));
}

export async function showErrorBadge(errorMsg) {
  stopAudioMetering();
  clearTimers();
  setWidgetState('err');
  syncMicLabel();
  disarmAutoStop('error');

  setVisibility({
    rootClass: 'err',
    showIds: ['widget-root', 'widget-processing'],
    hideIds: ['mic-ring', 'widget-capsule', 'widget-done'],
  });

  const statusTxt = el('capsule-status');
  if (statusTxt) {
    statusTxt.textContent = errorMsg || t('widget.failed');
    statusTxt.className = 'txt err';
    // The pill cuts a long reason with an ellipsis; hovering shows all of it.
    statusTxt.title = statusTxt.textContent;
  }

  await syncWindowSize('err').catch((e) => console.warn('syncWindowSize failed:', e));

  ws.autoFoldTimer = setTimeout(async () => {
    // Its siblings (showDoneState, showPermissionDeniedState) guard their
    // own auto-fold on currentState; this one did not, so it could force an
    // idle transition regardless of whatever happened in the seconds since --
    // including a fresh recording already in progress.
    if (ws.currentState !== 'err') return;
    if (statusTxt) {
      statusTxt.className = 'txt capsule-status';
      statusTxt.removeAttribute('title');
    }
    await showIdleState();
  }, errorBadgeMs(statusTxt?.textContent));
}
