/**
 * Ending a take: the stop with its release tail, the cancels (Escape, the
 * cancel button, a tap) and the teardown of the stream and recorder they
 * share.
 */
import { api } from '../core/api.js';
import { vs } from './state.js';
import { deliverCarriedWhenIdle } from './delivery.js';
import { logDelivery } from './notices.js';
import { isCommandTake, resetDock, TAP_MS } from './take-state.js';

/**
 * @param {{ tailMs?: number }} [opts] `tailMs` keeps the take recording
 *   that long after a real release, so the last syllable is not clipped.
 *   H-07: upload takes get the tail too; a streaming take whose stream
 *   already died does not.
 */
export function stopRecording({ tailMs = 0 } = {}) {
  // N-02: the key went up while its start still waits for the previous
  // take's tail to end -- that start must not open a take now.
  if (cancelTailEndWait()) return 'aborted';
  // F16-M5: a stop while the stream handshake is still connecting is the
  // accidental quick-press case — abort silently (the IIFE's stale branch
  // cancels the session) instead of finishing a sub-second take that would
  // only yield the "couldn't hear that clearly" error.
  // That contract covered only the graze. A HOLD that outlasted a slow or
  // busy-retrying handshake had real speech buffered on the backend's
  // pending session; aborting it there discarded the whole take with no
  // error, no toast, no log — the user spoke and nothing happened. Only a
  // genuine graze (the recorder younger than TAP_MS) keeps the silent
  // abort; a real hold falls through to the normal stop, whose
  // onRecordingStopped already awaits the pending handshake and finishes.
  const handshakePending = Boolean(vs.streamStartPromise);
  if (vs.startingCount > 0 || handshakePending) {
    // Hostile C7-3: a REAL hold is a hold wherever the start currently
    // sits — the old `!handshakePending` disjunct silently aborted holds
    // released while the engine/tap bind was still pending (the recorder
    // already existed and was capturing). Only a missing recorder (the
    // pre-capture getUserMedia window) or a genuine graze keeps the abort.
    const graze = Boolean(vs.recorder)
      && vs.takeStartedAt > 0
      && Date.now() - vs.takeStartedAt < TAP_MS;
    if (!vs.recorder || graze) {
      vs.abortStart = true;
      vs.generation += 1;
      return 'aborted';
    }
  }
  if (!vs.recorder) return 'idle';
  if (vs.tailTimer) {
    // Already stopping. A tailed stop never extends the tail; a plain stop
    // (auto-stop, cap, menu) ends the take now.
    if (tailMs > 0) return 'stopped';
    clearTimeout(vs.tailTimer);
    vs.tailTimer = null;
  }
  resetDock();
  if (vs.startingCount > 0) {
    // Hostile C7-3: the start is still between the recorder's creation and
    // its own return (engine/tap bind). Mark it aborted so its post-await
    // gate stands down instead of arming a session for a take that is
    // already over — the stop below delivers what the recorder captured.
    vs.abortStart = true;
  }
  if (tailMs > 0 && vs.startingCount === 0 && (vs.streamActive || !vs.lastTakeStreaming)) {
    const tailed = vs.recorder;
    vs.tailTimer = setTimeout(() => {
      vs.tailTimer = null;
      // cancelTake (or a newer take) owns the slot now: nothing to stop.
      if (vs.recorder === tailed && tailed.state !== 'inactive') tailed.stop();
    }, tailMs);
    return 'stopped';
  }
  // A second stop press in the window between recorder.stop() and the onstop
  // event finds state already 'inactive'; MediaRecorder throws
  // InvalidStateError there, and the uncaught throw would surface from a
  // keyup handler.
  if (vs.recorder.state !== 'inactive') vs.recorder.stop();
  return 'stopped';
}

/**
 * Stops a tailed recorder now and resolves with the wait record once its stop
 * has been handled (the slot is free again), once a cancel ends the wait, or
 * after a bound in case the stop event never comes.
 */
export function endTailNow() {
  clearTimeout(vs.tailTimer);
  vs.tailTimer = null;
  const wait = { cancelled: false, finish: () => {} };
  const tailed = vs.recorder;
  if (!tailed || tailed.state === 'inactive') return Promise.resolve(wait);
  vs.tailEndWait = wait;
  return new Promise((resolve) => {
    const timer = setTimeout(() => wait.finish(), 1000);
    wait.finish = () => {
      clearTimeout(timer);
      if (vs.tailEndWait === wait) vs.tailEndWait = null;
      resolve(wait);
    };
    const handled = tailed.onstop;
    tailed.onstop = (...args) => {
      try {
        handled?.(...args);
      } finally {
        wait.finish();
      }
    };
    try {
      tailed.stop();
    } catch (_) {
      wait.finish();
    }
  });
}

/** Stands down a start that waits for a tail to end (N-02, N-03). */
function cancelTailEndWait() {
  if (!vs.tailEndWait) return false;
  vs.tailEndWait.cancelled = true;
  return true;
}

/**
 * B5: Escape during delivery (widget done/idle, nothing recording) has no
 * take to cancel, but the in-flight setTranscript still holds a `take`
 * token. Bumping `generation` kills it at its next guard, so the auto-Enter
 * that follows the paste is never sent. The backend epoch is bumped by the
 * caller's cancel_injection.
 */
export function invalidateDelivery() {
  vs.generation += 1;
  vs.cancelledUpTo = vs.generation;
  vs.carried = [];
}

/**
 * `reason` is a fixed token naming who cancelled (`escape`, `cancel-button`,
 * ...): a cancelled take otherwise leaves no line in the log, so it could not
 * be told apart from a take that failed silently.
 */
export async function cancelTake(reason = 'unspecified') {
  logDelivery(`cancel reason=${reason}`);
  if (isCommandTake(vs.generation)) api.commandCancel?.()?.catch?.(() => {});
  // N-03: a start waiting on a tail ends now too, not after the 1 s bound.
  if (cancelTailEndWait()) vs.tailEndWait.finish();
  if (vs.tailTimer) {
    clearTimeout(vs.tailTimer);
    vs.tailTimer = null;
  }
  vs.abortStart = true;
  vs.explicitCancel = true;
  vs.generation += 1;
  // M8: a cancel also drops the text of earlier takes that was waiting to be
  // pasted with this one (a finished take is still in Recents).
  vs.cancelledUpTo = vs.generation;
  vs.carried = [];

  // FA-03: a take can be cancelled while the PREVIOUS take's transcript is
  // still mid-delivery (typed route, up to ~10 minutes of keystrokes) — the
  // injection belongs to the take being cancelled, so it dies with it. With
  // the FA-02 epoch this is safe to send unconditionally: an injection queued
  // after this cancel is unaffected.
  api.cancelInjection?.().catch?.(() => {});
  // M9: a cancel during "Transcribing" must also stop the backend from saving
  // the text to Recents. Epoch-based, so unconditional is safe: a transcription
  // that starts after this call is unaffected.
  api.cancelTranscription?.().catch?.(() => {});
  tearDownCurrentTake();
}

/**
 * H-02: the hotkey tap filter. A press shorter than TAP_MS cancels the take
 * that press started -- and only that one. An earlier take that is still
 * being transcribed or delivered keeps going: its text is carried (M8) and
 * pasted once nothing else is running, and the backend still saves it to
 * Recents. `sinceId` is currentTakeId() read before the press started its
 * take; when no newer take exists (the press was refused 'busy' inside an
 * earlier take's release tail) nothing is cancelled and 'none' is returned.
 */
export async function cancelTapTake(sinceId) {
  // N-02: the tap's start is still waiting for the previous tail to end.
  if (vs.generation <= sinceId) {
    if (!cancelTailEndWait()) return 'none';
    logDelivery('cancel reason=tap');
    return 'cancelled';
  }
  logDelivery('cancel reason=tap');
  if (isCommandTake(vs.generation)) api.commandCancel?.()?.catch?.(() => {});
  vs.abortStart = true;
  vs.explicitCancel = true;
  vs.generation += 1;
  tearDownCurrentTake();
  deliverCarriedWhenIdle();
  return 'cancelled';
}

/** Stops the current take's stream and recorder; shared by both cancels. */
function tearDownCurrentTake() {
  if (vs.streamActive) {
    vs.streamActive = false;
    api.sttStreamCancel?.(vs.activeStreamId)?.catch?.(() => {});
  }
  vs.activeStreamId = null;
  vs.streamStartPromise = null;
  vs.streamStartError = null;
  if (vs.streamBatcher) {
    try { vs.streamBatcher.reset?.(); } catch (_) {}
    vs.streamBatcher = null;
  }
  vs.streamChunkFailures = 0;

  if (vs.recorder) {
    const stopping = vs.recorder;
    vs.recorder = null;
    try {
      stopping.ondataavailable = null;
    } catch (_) {}
    try {
      stopping.onstop = null;
    } catch (_) {}
    try {
      stopping.stop();
    } catch (_) {}
    // Belt beside startRecording's own reset: stop() flushes the encoder and
    // fires dataavailable asynchronously, so the cancelled chunks must not
    // sit around for even the microscopic window before the next take.
    vs.chunks = [];
  }
  // Keep `stream` live. Cancel is not a reason to recapture the device.
  resetDock();
  // F16-23: a cancelled take's routing must not leak into the next arming.
  vs.lastTakeStreaming = false;
}
