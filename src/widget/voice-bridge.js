/**
 * The widget side of the voice engine: the callbacks initVoice receives and how
 * each take event (stream, partial, transcribed, error, failure) paints the pill.
 */
import { localizeBackendMessage } from '../i18n/index.js';
import {
  initVoice,
  stopRecording,
  cancelTake,
  isTakeInProgress,
  lastTakeUsedStreaming,
} from '../voice/voice.js';
import { ws } from './state.js';
import { syncCancelHotkey } from './cancel-hotkey.js';
import { el } from '../core/dom.js';
import { armAutoStop, ensureAutoStopEngine } from './engine.js';
import { rewarmAudioStack } from './health.js';
import { getMeterAnalyser, startAudioMetering } from './metering.js';
import {
  armFirstPartialWatchdog,
  armTranscriptAutoStop,
  bumpStartGeneration,
  noteTranscriptActivity,
} from './recording.js';
import {
  getProcessingStepLabel,
  showDoneState,
  showErrorBadge,
  showIdleState,
  showPermissionDeniedState,
  showProcessingState,
} from './view.js';
import { syncWindowSize } from './window-size.js';

// Exact backend error strings (src-tauri/src) mapped to i18n keys by the
// shared table in i18n.js (F16-19). Unmatched messages fall through verbatim
// (dev/local strings).
export function localizeBackendError(msg) {
  return localizeBackendMessage(msg);
}

/** Hands the voice engine the widget's callbacks: take events become pill states. */
export function initVoiceBridge() {
  initVoice({
    onDeliveryBusy: (busy) => {
      ws.deliveryBusy = busy;
      syncCancelHotkey();
    },
    getAudioEngine: () => ws.autoStopEngine,
    // F-78: a take that failed to start on an audio fault rebuilds the stack
    // (the stream-tap load is retried under a fresh URL) for the next take.
    onAudioStartFailed: () => {
      rewarmAudioStack('start-failed').catch(() => {});
    },
    // F16-25: hand voice.js the shared creation promise so the stream tap waits
    // for the engine instead of reading a still-null slot.
    ensureAudioEngine: () => ensureAutoStopEngine(),
    onStream: (stream) => {
      // Always stash, even before currentState is 'recording' -- the gate below
      // exists because this can fire at any point in the start sequence.
      ws.widgetActiveStream = stream;
      const recording = ws.currentState === 'recording';
      ensureAutoStopEngine(stream).then(async (engine) => {
        // The engine exists only now. On a cold mic showRecordingState has
        // already run and found no stream to meter or arm (the engine cannot
        // be created without one), so this is the only place either happens.
        // A warm mic fires onStream before 'recording': there
        // showRecordingState meters and arms, and this must not arm twice.
        if (!engine || ws.currentState !== 'recording') return;
        startAudioMetering(getMeterAnalyser());
        // Mirror showRecordingState's F14-01 branch: a streaming take must
        // not also arm the DSP gate (its early fire is the field bug).
        if (recording && lastTakeUsedStreaming()) {
          armTranscriptAutoStop();
          armFirstPartialWatchdog();
        } else if (recording) {
          await armAutoStop();
        }
      }).catch(() => {});
    },
    onTranscribed: ({ text }) => {
      if (text) {
        const words = text.trim().split(/\s+/).filter(Boolean).length;
        showDoneState(words);
      } else {
        showIdleState();
      }
    },
    onPartial: (text) => {
      if (ws.currentState !== 'recording') return;
      const timerVal = el('timer-val');
      if (!timerVal) return;
      const trimmed = (text || '').trim();
      if (!trimmed) return;
      // A live transcript update is the streaming take's "still talking"
      // signal — it (re)starts the configured silence countdown (F14-01).
      noteTranscriptActivity();

      const words = trimmed.split(/\s+/);
      const slice = words.slice(-8).join(' ');
      timerVal.textContent = slice;
      ws.partialActive = true;
      syncWindowSize('recording');

      if (ws.partialTimeoutTimer) {
        clearTimeout(ws.partialTimeoutTimer);
      }
      ws.partialTimeoutTimer = setTimeout(() => {
        ws.partialTimeoutTimer = null;
        ws.partialActive = false;
        if (ws.currentState === 'recording') {
          const elapsed = Math.floor((Date.now() - ws.recordingStartAt) / 1000);
          const m = Math.floor(elapsed / 60);
          const s = String(elapsed % 60).padStart(2, '0');
          timerVal.textContent = `${m}:${s}`;
          syncWindowSize('recording');
        }
      }, 1500);
    },
    // D2 (H3 review): a real delivery failure (paste and typed fallback both
    // failed) reaches the pill here, not through the notice echo. A live take
    // owns the pill: the badge is skipped so the take is neither ended nor
    // disturbed and the message waits for the next idle pill (review N-04);
    // the control panel's toast still reports it at once.
    onDeliveryFailed: (message) => {
      if (isTakeInProgress()) {
        ws.deferredFailure = message;
        return;
      }
      showErrorBadge(message);
    },
    onError: (err) => {
      if (err?.message === 'permission_denied' || err?.name === 'NotAllowedError') {
        showPermissionDeniedState();
      } else {
        // A-029: an error badge clears every watchdog, so an error mid-take
        // must end the take first — no hot mic can survive under a badge.
        if (isTakeInProgress()) {
          bumpStartGeneration();
          const outcome = stopRecording();
          if (outcome !== 'stopped') cancelTake('error');
        }
        showErrorBadge(localizeBackendError(err?.message));
      }
    },
    // A-029: the dead-stream breaker hands the take over here instead of just
    // badging: a normal stop runs the finish path, whose backend salvage
    // (A-028) still delivers the words the user watched appear.
    onStreamDied: async () => {
      bumpStartGeneration();
      const res = stopRecording();
      if (res === 'stopped') {
        await showProcessingState(getProcessingStepLabel());
      } else {
        await cancelTake('stream-died');
        await showIdleState();
      }
    },
  });
}
