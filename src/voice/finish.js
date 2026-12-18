/**
 * Finishing a take after its recorder stopped: the streaming finish with its
 * salvage fallback, the upload path (WAV, speech gate, transcribe) and the
 * hand-off to delivery or command mode.
 */
import { t } from '../i18n/index.js';
import { api } from '../core/api.js';
import { blobToWav } from '../audio/convert.js';
import { uint8ArrayToBase64 } from '../audio/wav.js';
import { getState } from '../core/store.js';
import { sttProviderSupportsStreaming } from '../core/providers.js';
import { vs } from './state.js';
import { isSuperseded, reportSupersededFailure } from './carry.js';
import { runCommand } from './command.js';
import { deliverCarriedWhenIdle, deliverTake, keepSupersededResult } from './delivery.js';
import { logDelivery } from './notices.js';
import { refreshVoiceStatus } from './status.js';
import { COMMAND_MODE, isCommandTake } from './take-state.js';

const SILENT_RUN_WINDOW_MS = 60_000;

export async function onRecordingStopped() {
  const take = vs.generation;
  vs.pendingTakes.add(take);
  try {
    await finishStoppedTake();
  } finally {
    vs.pendingTakes.delete(take);
    // M8: this take ended without a delivery of its own (an error, nothing
    // heard): the text carried for it is pasted alone.
    deliverCarriedWhenIdle();
  }
}

async function finishStoppedTake() {
  const take = vs.generation;
  const takeLang = vs.lang;
  const takeMode = vs.mode;
  const recorded = new Blob(vs.chunks, { type: vs.recorder?.mimeType || 'audio/webm' });
  const lead = vs.recorder ? vs.uploadPreRoll.get(vs.recorder) : undefined;
  vs.lastRecordingEndedAt = performance.now();
  vs.recorder = null;
  vs.chunks = [];
  // F16-23: the take's routing decision has been consumed by the widget's
  // arming; a later read must not describe a take that is over.
  vs.lastTakeStreaming = false;

  // Stop accepting frames first, then flush. Do NOT disconnect the tap:
  // createStreamTap owns one persistent AudioWorkletNode for the window
  // (F9-01). disconnect() does not destroy the processor, and reconnecting
  // a new node each take leaked silence into later takes.
  const wasStreaming = vs.streamActive;
  // Flush the trailing partial batch BEFORE disarming the gate: onBatch drops
  // bytes when streamActive is false, so the old order silently discarded the
  // final ~80 ms of every streaming take (F16-01).
  if (vs.streamBatcher) {
    try { vs.streamBatcher.flush?.(); } catch (_) {}
    vs.streamBatcher = null;
  }
  vs.streamActive = false;
  vs.streamChunkFailures = 0;

  // A stop that landed while the stream handshake was still in flight waits
  // for it here — for a streaming provider there is no sync path to
  // fall back to (the sync upload route 404s by design).
  if (vs.streamStartPromise) {
    const pending = vs.streamStartPromise;
    vs.streamStartPromise = null;
    await pending.catch?.(() => {});
  }
  // The await above released every entry guard (recorder is null,
  // startingCount is back to 0), so a newer take may have armed its own
  // gate, batcher and session while it ran. Anything below touching shared
  // slots or finishing a session would land on THAT take — the superseded
  // handshake's own stale branch already cancelled this take's session.
  if (take !== vs.generation) return;
  // Captured at take stop, backend-truth first (voice_status), store as the
  // fallback when the status payload predates the field or its fetch failed:
  // a mid-take store refresh/miss must not flip a streaming take's routing, and
  // an empty store must not open the sync door (F7-01).
  const takeStreaming = vs.lastStatus?.sttStreaming
    ?? sttProviderSupportsStreaming(getState().config?.ai?.sttProvider);

  // If streaming was active, attempt stream finish first
  if (wasStreaming) {
    // F16-M2: capture THIS take's session before the await below. A newer
    // take can start (and claim the slot) while our finish is pending; the
    // finally must not wipe its live id.
    const finishedSessionId = vs.activeStreamId;
    try {
      // M10: no session means the handshake failed and its own error is
      // already on screen (or in streamStartError below). A finish with a
      // null id only produced a raw IPC type error on top of it.
      if (api.sttStreamFinish && finishedSessionId != null) {
        const isCommand = isCommandTake(take);
        const app = isCommand ? null : await vs.takeAppPromises.get(take);
        const appMode = isCommand ? COMMAND_MODE : app?.mode || takeMode;
        const res = await api.sttStreamFinish({
          mode: appMode,
          segment: takeLang,
          sessionId: finishedSessionId,
          ...(app?.style ? { style: app.style } : {}),
        });
        if (take !== vs.generation) {
          keepSupersededResult(take, res);
          return;
        }
        if (res?.transcript && isCommand) {
          await runCommand(take, res.transcript);
          return;
        }
        if (res?.transcript) {
          deliverTake(res.transcript, res.processed, take);
          vs.onTranscribed({
            transcript: res.transcript,
            processed: res.processed,
            text: (res.processed || res.transcript || '').trim(),
            mode: appMode,
          });
          return;
        }
      }
    } catch (streamErr) {
      logDelivery('deliver=fallback reason=stream');
      if (takeStreaming) {
        // Streaming provider: surface error directly
        if (take === vs.generation) {
          vs.onError(streamErr instanceof Error ? streamErr : new Error(String(streamErr)));
        } else {
          reportSupersededFailure(take, streamErr);
        }
        return;
      }
      // Non-streaming falls through to blobToWav sync path
    } finally {
      // F16-22: the session is consumed either way; a later cancel must not
      // address it again.
      // F16-M2: clear only if a newer take has not already claimed the slot.
      // The unconditional wipe nulled N+1's live id mid-take, and N+1's
      // finish then sent null against the backend's non-optional session id.
      if (vs.activeStreamId === finishedSessionId) vs.activeStreamId = null;
    }
  }

  // A streaming provider can NEVER take the sync path below:
  // it has no OpenAI-compatible upload route, so it would 404 on every take.
  if (takeStreaming) {
    if (take === vs.generation) {
      vs.onError(vs.streamStartError ?? new Error(t('widget.streamingFailed')));
    }
    vs.streamStartError = null;
    return;
  }
  vs.streamStartError = null;

  // Leave `stream` running. Stopping the tracks here is what made every
  // take after the first wait on a cold getUserMedia and drop the first words.
  if (take !== vs.generation) {
    return;
  }
  if (!recorded.size) {
    vs.onError(new Error(t('voice.empty')));
    return;
  }

  let clip;
  const mime = 'audio/wav';
  try {
    clip = await blobToWav(recorded, { lead });
    // M8: a take that a newer one replaced still goes to the backend; only a
    // cancelled one stops here.
    if (take !== vs.generation && !isSuperseded(take)) return;
    if (!clip?.hasSpeech) {
      if (take !== vs.generation) return;
      // The gate has twice been tuned wrongly against this microphone; when it
      // refuses a take the user believes was audible, the levels it decided
      // from tell a correct refusal from a mis-tuned one. They go to the log,
      // not the user's screen, where they read as noise.
      const s = clip?.speech;
      if (s) {
        logDelivery(`gate=refused level=${s.loudestWindow.toFixed(3)} floor=${s.noiseFloor.toFixed(3)} needs=${s.threshold.toFixed(3)}`);
      }
      // Two refusals in a row are rarely a quiet voice: name the mic.
      const now = Date.now();
      if (now - vs.lastSilentTakeAt > SILENT_RUN_WINDOW_MS) vs.silentTakesInRow = 0;
      vs.lastSilentTakeAt = now;
      vs.silentTakesInRow += 1;
      vs.onError(new Error(t(vs.silentTakesInRow >= 2 ? 'voice.emptyCheckMic' : 'voice.empty')));
      return;
    }
    vs.silentTakesInRow = 0;
  } catch (e) {
    if (take !== vs.generation) {
      reportSupersededFailure(take, new Error(t('voice.convertFailed', { error: e.message })));
      return;
    }
    vs.onError(new Error(t('voice.convertFailed', { error: e.message })));
    return;
  }
  await transcribe(clip, mime, take, takeLang, takeMode);
}

async function transcribe(blob, mime, take = vs.generation, takeLang = vs.lang, takeMode = vs.mode) {
  try {
    const arrayBuffer = await blob.arrayBuffer();
    const bytes = new Uint8Array(arrayBuffer);
    // Use chunked base64 to avoid huge JSON arrays that can OOM the webview or overflow the call stack
    const audio = uint8ArrayToBase64(bytes);
    // Feature A: the app's rule may switch the mode and add a style.
    const isCommand = isCommandTake(take);
    const app = isCommand ? null : await vs.takeAppPromises.get(take);
    const appMode = isCommand ? COMMAND_MODE : app?.mode || takeMode;
    const res = await api.transcribe(audio, mime, takeLang, appMode, ...(app?.style ? [app.style] : []));
    if (take !== vs.generation) {
      keepSupersededResult(take, res);
      return;
    }
    if (isCommand) {
      await runCommand(take, res.transcript);
      return;
    }
    deliverTake(res.transcript, res.processed, take);
    vs.onTranscribed({
      transcript: res.transcript,
      processed: res.processed,
      text: (res.processed || res.transcript || '').trim(),
      mode: appMode,
    });
  } catch (e) {
    if (take !== vs.generation) {
      reportSupersededFailure(take, e);
      return;
    }
    refreshVoiceStatus();
    vs.onError(e);
  }
}
