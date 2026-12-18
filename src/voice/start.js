/**
 * Starting a take: the recorder, the app rule of the target window, the
 * streaming-or-upload routing decision and the pre-roll.
 */
import { t } from '../i18n/index.js';
import { api } from '../core/api.js';
import { int16FramesToFloat32 } from '../audio/wav.js';
import { getState } from '../core/store.js';
import { sttProviderSupportsStreaming } from '../core/providers.js';
import { vs } from './state.js';
import { beginCommand } from './command.js';
import { deliverCarriedWhenIdle } from './delivery.js';
import { onRecordingStopped } from './finish.js';
import { ensureLiveStream } from './mic.js';
import { logDelivery, notify } from './notices.js';
import { endTailNow } from './stop.js';
import { startStreamingTake } from './stream.js';
import { COMMAND_MODE, markDockRecording, resetDock, VOICE_MODES } from './take-state.js';

// Audio kept from before the press: the pre-roll starts this long before it.
const PRE_ROLL_LEAD_MS = 300;

/** Feature A: the part of a `capture_take_target` reply a take keeps. */
function appOfTarget(target) {
  if (!target || typeof target !== 'object') return null;
  const app = {
    style: typeof target.style === 'string' ? target.style : null,
    mode: VOICE_MODES.includes(target.mode) ? target.mode : null,
    autoEnter: typeof target.autoEnter === 'boolean' ? target.autoEnter : null,
  };
  return app.style || app.mode || app.autoEnter !== null ? app : null;
}

/**
 * @param {{ pressedAt?: number }} [opts] `pressedAt` is the press time on the
 *   performance.now() clock; the take opens with the audio from
 *   PRE_ROLL_LEAD_MS before it.
 */
export async function startRecording({ pressedAt, kind } = {}) {
  const calledAt = performance.now();
  // R-05: a press inside the previous take's release tail ends that tail now
  // -- the take keeps what it recorded -- and starts the new take, instead of
  // being refused as busy while the user speaks.
  if (vs.tailTimer && vs.recorder && vs.startingCount === 0 && !vs.tailEndWait) {
    const wait = await endTailNow();
    if (wait.cancelled) return 'aborted';
  }
  // A start that is still winding down after being aborted (stopped before
  // its getUserMedia resolved) must not block the next press from starting
  // a fresh take -- only a start that has NOT been disowned yet should.
  if (vs.recorder || (vs.startingCount > 0 && !vs.abortStart)) return 'busy';
  // Feature A: `capture_take_target` also resolves the app's rule now, so
  // the take keeps it whatever app a later take starts in.
  const capturedTake = api.captureTakeTarget
    ? Promise.resolve(api.captureTakeTarget()).catch(() => null)
    : null;
  const capturedTarget = capturedTake
    ? capturedTake.then((target) => (typeof target?.hwnd === 'number' ? target.hwnd : null))
    : api.captureActiveTarget
      ? Promise.resolve(api.captureActiveTarget()).catch(() => null)
      : Promise.resolve(null);
  const capturedApp = capturedTake ? capturedTake.then(appOfTarget) : Promise.resolve(null);
  if (!vs.ready) {
    // F15-01: REPORT the refusal instead of returning undefined. A stale
    // `ready=false` (the boot voice_status raced or failed) made this call
    // silently early-return while requestStartRecording went on to arm the
    // recording UI -- the phantom first press (log: `transcript auto-stop
    // armed` / `armed:` with NO `take:` line, twice in the field).
    return 'not-ready';
  }
  vs.startingCount += 1;
  vs.abortStart = false;
  vs.generation += 1;
  vs.takeTargets.set(vs.generation, capturedTarget);
  vs.takeAppPromises.set(vs.generation, capturedApp);
  if (kind === COMMAND_MODE) beginCommand(vs.generation);
  const appTake = vs.generation;
  capturedApp.then((app) => {
    if (app && vs.takeAppPromises.has(appTake)) vs.takeApps.set(appTake, app);
  });
  for (const old of vs.takeTargets.keys()) {
    if (old < vs.generation - 20) {
      vs.takeTargets.delete(old);
      vs.takeAppPromises.delete(old);
      vs.takeApps.delete(old);
      vs.takeKinds.delete(old);
      vs.commandStarts.delete(old);
    }
  }
  // FS-307: the epoch bump alone strands the PREVIOUS take's typed fallback
  // -- its generation stays valid and it keeps typing into the target. A new
  // take cancels any in-flight injection, the same call shape as cancelTake.
  api.cancelInjection?.().catch?.(() => {});
  const currentGen = vs.generation;
  try {
    // Kept local until this call is confirmed to still be current: two starts
    // can be in flight together (an aborted one winding down, a fresh one
    // taking over), and the shared `stream`/`recorder` belong to whichever is
    // current -- an earlier attempt resolving later must not overwrite them.
    const acquiredStream = await ensureLiveStream();
    if (vs.abortStart || currentGen !== vs.generation) {
      const wasExplicitCancel = vs.explicitCancel;
      vs.explicitCancel = false;
      // The capture stays warm for the next press. A superseded attempt
      // must not stop tracks that a newer take (or the idle warm stream)
      // is using.
      if (!vs.recorder && vs.startingCount <= 1 && !wasExplicitCancel && !vs.abortStart) {
        vs.onError(new Error(t('voice.failed', { error: t('voice.startAborted') })));
      }
      return 'aborted';
    }
    vs.stream = acquiredStream;
    vs.onStream(vs.stream);
    vs.chunks = [];
    const freshRecorder = new MediaRecorder(vs.stream);
    freshRecorder.ondataavailable = (e) => e.data.size && vs.chunks.push(e.data);
    // Belt-and-braces for F16-03: if the slot no longer holds THIS recorder
    // when the deferred onstop fires, a newer take owns the slot — do nothing.
    freshRecorder.onstop = () => {
      if (vs.recorder !== freshRecorder) return;
      onRecordingStopped();
    };
    freshRecorder.start();
    vs.takeStartedAt = Date.now();
    vs.recorder = freshRecorder;
    markDockRecording();

    // Streaming accelerator (M3): start backend stream session if configured and supported.
    // Provider truth comes from voice_status (backend config), not the store —
    // F7-01: an empty store must never route a streaming take into sync.
    const cfg = getState().config;
    const sttProvider = vs.lastStatus?.sttProvider || cfg?.ai?.sttProvider;
    const providerIsStreaming = vs.lastStatus?.sttStreaming ?? sttProviderSupportsStreaming(sttProvider);
    logDelivery(`take: streaming=${providerIsStreaming ? 1 : 0} provider=${sttProvider || 'unknown'} cfg=${cfg?.ai ? 1 : 0}`);
    // F16-23: record the routing decision where it is MADE; the widget must
    // arm its stop machinery from this, not from a concurrent store read.
    vs.lastTakeStreaming = providerIsStreaming;
    const preRollSince = Math.max(
      (typeof pressedAt === 'number' ? pressedAt : calledAt) - PRE_ROLL_LEAD_MS,
      vs.lastRecordingEndedAt,
    );
    if (vs.lastTakeStreaming) {
      return await startStreamingTake({ currentGen, preRollSince, providerIsStreaming });
    }
    // H-07: an upload take opens with the same pre-roll as a streaming one.
    // No await since recorder.start(), so the ring holds nothing the recorder
    // also has. A cold mic has no engine yet and gets no pre-roll.
    const uploadFrames = vs.getAudioEngine()?.drainPreRoll?.(preRollSince) || [];
    if (uploadFrames.length) vs.uploadPreRoll.set(freshRecorder, int16FramesToFloat32(uploadFrames));
    logDelivery(`preroll frames=${uploadFrames.length}`);
    return 'started';
  } catch (err) {
    // getUserMedia may have succeeded before MediaRecorder threw; without this
    // the microphone stays open with no way to reach it again. Only touch the
    // shared stream/recorder -- and only report the failure -- while this
    // call is still the current attempt (currentGen === generation cannot
    // hold once a newer start or a cancel has bumped generation past it); a
    // superseded attempt's own acquiredStream, if any, was already released
    // above before the shared assignment ever happened.
    if (currentGen === vs.generation) {
      vs.stream?.getTracks().forEach((tr) => tr.stop());
      vs.stream = null;
      vs.recorder = null;
      resetDock();
      // F19: only a real permission/device refusal is "microphone denied" —
      // any other throw (a failed worklet load, an engine crash) used to be
      // reported as a denial the user could not act on. resetDock is
      // unconditional: the optimistic '.rec' class landed before the throw.
      const startErr = err instanceof Error ? err : new Error(String(err));
      const micRefusal = ['NotAllowedError', 'NotFoundError', 'NotReadableError']
        .includes(startErr?.name);
      if (micRefusal) {
        vs.onError(startErr);
        notify(t('voice.micDenied'), '', 'error');
      } else {
        vs.onError(new Error(t('voice.startFailed', { error: `\u2066${startErr.message}\u2069` })));
        notify(t('voice.startFailed', { error: `\u2066${startErr.message}\u2069` }), '', 'error');
        // F-78: a failed worklet load or engine fault fails this take; the
        // audio stack is rebuilt now so the next take does not hit it again.
        try { vs.onAudioStartFailed?.(); } catch (_) {}
      }
      return 'failed';
    }
    return 'aborted';
  } finally {
    vs.startingCount -= 1;
    // R-02: text carried for this start waits while it is in progress. A start
    // that stood down (cancelled, superseded, failed) never delivers it, so
    // hand it over now; with a live recorder this is a no-op.
    deliverCarriedWhenIdle();
  }
}
