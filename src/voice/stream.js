/**
 * The streaming route of a take (M3): arms the audio path into a batcher, binds
 * the stream tap, and opens the backend session in the background while the
 * recording UI is already live. Also owns the chunk burst guard and the
 * dead-stream breaker that run on every batch.
 */
import { api } from '../core/api.js';
import { uint8ArrayToBase64 } from '../audio/wav.js';
import { createStreamBatcher } from '../audio/stream-tap.js';
import { vs } from './state.js';
import { logDelivery } from './notices.js';
import { resetDock } from './take-state.js';

function encodePreRoll(frames) {
  if (!frames || frames.length === 0) return null;
  let total = 0;
  for (const f of frames) total += f.byteLength;
  const bytes = new Uint8Array(total);
  let offset = 0;
  for (const f of frames) {
    bytes.set(new Uint8Array(f.buffer, f.byteOffset, f.byteLength), offset);
    offset += f.byteLength;
  }
  return uint8ArrayToBase64(bytes);
}

/**
 * The streaming half of startRecording, run once the recorder is live and the
 * take was routed to a streaming provider. Resolves with startRecording's
 * outcome ('started', 'stale' or 'unavailable'); a throw lands in
 * startRecording's own catch, as it did when this code was inline there.
 *
 * @param {{ currentGen: number, preRollSince: number, providerIsStreaming: boolean }} take
 *   the take's id, the performance.now() time its pre-roll reaches back to, and
 *   whether the provider is streaming-only (no upload fallback).
 */
export async function startStreamingTake({ currentGen, preRollSince, providerIsStreaming }) {
  vs.streamStartError = null;
  if (!api.sttStreamStart) return 'unavailable';
  // This attempt's own recorder, captured before any await: by the time
  // the arming below lands, the shared slot may already belong to a
  // newer take (cancel + restart inside the connect window).
  const thisRecorder = vs.recorder;
  // F16-M5: arm the audio path BEFORE the connect. The backend reserves
  // the session before connecting and buffers chunks that arrive during
  // the connect window (StreamSession::pending_rx), so speech started
  // while connecting is delivered instead of dropped — and the
  // connect's ~1 s no longer gates the recording UI. The connect runs
  // in the background IIFE below; a late failure surfaces through
  // onError exactly like every mid-take failure.
  vs.streamChunkFailures = 0;
  vs.streamDiedFired = false;
  vs.chunkBurstWindow = 0;
  vs.chunkBurstCount = 0;
  // R-06: THIS take's session id. The shared activeStreamId still holds
  // the previous take's id while that take's finish is pending, and the
  // backend silently drops chunks addressed to it -- the first words of
  // a back-to-back take were lost. Null until this take's handshake
  // lands (the backend routes it to the active reservation).
  let takeSessionId = null;
  const myBatcher = createStreamBatcher({
    onBatch: (bytes) => {
      if (!vs.streamActive) return;
      // HC-FRZ (field 2026-09-26): real audio batch-flushes ~5 sends per
      // second; a renderer-side runaway measured in the thousands froze
      // the whole machine. Past 200 in a rolling second the take dies
      // through the stream-death path instead of flooding the machine.
      const nowMs = Date.now();
      if (nowMs - vs.chunkBurstWindow >= 1000) {
        vs.chunkBurstWindow = nowMs;
        vs.chunkBurstCount = 0;
      }
      vs.chunkBurstCount += 1;
      if (vs.chunkBurstCount > 200) {
        if (vs.streamDiedFired) return;
        vs.streamDiedFired = true;
        vs.streamActive = false;
        // R-51: release the backend session before handing off. With
        // streamActive already false the stop below takes the batch
        // path, never the streaming finish, so the slot stayed reserved
        // until the backend watchdog (180 s).
        api.sttStreamCancel?.(takeSessionId)?.catch?.(() => {});
        if (vs.activeStreamId === takeSessionId) vs.activeStreamId = null;
        if (currentGen === vs.generation) {
          logDelivery('deliver=burst-guard');
          if (vs.onStreamDied) {
            vs.onStreamDied();
            return;
          }
          vs.onError(new Error('The speech stream stopped accepting audio.'));
        }
        vs.streamStartPromise = null;
        vs.streamStartError = null;
        vs.streamBatcher = null;
        if (vs.recorder) {
          const stopping = vs.recorder;
          vs.recorder = null;
          stopping.ondataavailable = null;
          stopping.onstop = null;
          try { stopping.stop(); } catch (_) {}
          vs.chunks = [];
        }
        resetDock();
        return;
      }
      try {
        const b64 = uint8ArrayToBase64(bytes);
        // null during the connect window (no session yet — the backend
        // routes to the active reservation), the owning take's id after
        // the handshake: a trailing chunk of a finished take must not
        // land in the next take's stream.
        const p = api.sttStreamChunk?.(b64, takeSessionId);
        if (p && typeof p.then === 'function') {
          // F16-13: a stream whose chunks all error is dead; surface it
          // after 5 consecutive failures instead of swallowing forever.
          // F16-M5: while the handshake is still connecting there may
          // be no session yet (a busy-retry window) — chunk errors then
          // belong to the handshake, not the breaker.
          p.then(() => { vs.streamChunkFailures = 0; }).catch(() => {
            if (vs.streamStartPromise || vs.streamDiedFired) return;
            vs.streamChunkFailures += 1;
            if (vs.streamChunkFailures >= 5 && vs.streamActive) {
              vs.streamChunkFailures = 0;
              vs.streamDiedFired = true;
              // A-029: a dead stream must end its take, not just badge it
              // and leave a hot mic with every watchdog disarmed. The
              // widget handler stops the take through the normal path —
              // streamActive stays true so onRecordingStopped routes to
              // the streaming finish, whose backend salvage (A-028) still
              // delivers the words the user watched appear.
              if (currentGen !== vs.generation) return;
              logDelivery('deliver=stream-died reason=chunks');
              if (vs.onStreamDied) {
                vs.onStreamDied();
                return;
              }
              // No handler wired: tear the take down by hand, mirroring
              // cancelTake's stream cleanup.
              vs.onError(new Error('The speech stream stopped accepting audio.'));
              vs.streamActive = false;
              api.sttStreamCancel?.(takeSessionId)?.catch?.(() => {});
              if (vs.activeStreamId === takeSessionId) vs.activeStreamId = null;
              vs.streamStartPromise = null;
              vs.streamStartError = null;
              if (vs.streamBatcher) {
                try { vs.streamBatcher.reset?.(); } catch (_) {}
                vs.streamBatcher = null;
              }
              if (vs.recorder) {
                const stopping = vs.recorder;
                vs.recorder = null;
                stopping.ondataavailable = null;
                stopping.onstop = null;
                try { stopping.stop(); } catch (_) {}
                vs.chunks = [];
              }
              resetDock();
            }
          });
        }
      } catch (_) {}
    },
  });
  vs.streamBatcher = myBatcher;
  // F16-25: read the slot only after creation has settled; a first take
  // whose WS connect beats addModule used to find a null engine and
  // silently send zero audio.
  if (vs.ensureAudioEngine) {
    try { await vs.ensureAudioEngine(); } catch (_) {}
  }
  const engine = vs.getAudioEngine();
  if (engine?.createStreamTap) {
    // Bind the persistent tap BEFORE arming streamActive so frames
    // that arrive during addModule are not dropped (F9-01). The node
    // itself lives in the engine; this only (re)binds the callback.
    await engine.createStreamTap((frame) => {
      if (vs.streamActive && vs.streamBatcher) {
        vs.streamBatcher.push(frame);
      }
    });
  }
  // Hostile C7-3: a real hold released during this await took the
  // normal stop; the start must stand down instead of arming a session
  // for a take that is already over.
  if (vs.abortStart || currentGen !== vs.generation) {
    // Superseded while the tap bound (a cold first-take addModule can
    // take seconds, and the auto-stop firing inside that window is
    // exactly what abandoned the first take — field F11-01). No
    // backend session exists yet — the connect IIFE below never ran —
    // so cleanup is local only, mirroring cancelTake.
    // F16-M5: mirror the original tap-bound stale branch, which always
    // freed the session it had just started. There is no session id yet,
    // so the cancel carries a null id (DSS-02: the backend then cancels
    // only a session still in its handshake, never a running one) — kept
    // so this path's contract stays what F11-01 pins.
    api.sttStreamCancel?.(null)?.catch?.(() => {});
    if (thisRecorder && thisRecorder.state !== 'inactive') {
      // Superseded: strip the handlers BEFORE stop() so this
      // recorder's deferred onstop cannot re-enter
      // onRecordingStopped under the NEW generation (F16-03) —
      // this mirrors what cancelTake already does.
      thisRecorder.ondataavailable = null;
      thisRecorder.onstop = null;
      try { thisRecorder.stop(); } catch (_) {}
    }
    if (vs.recorder === thisRecorder) {
      vs.recorder = null;
      vs.chunks = [];
      resetDock();
    }
    if (vs.streamBatcher === myBatcher) vs.streamBatcher = null;
    return 'stale';
  }
  // Pre-roll: the words spoken between the press and this point. It rides
  // inside stt_stream_start so the backend queues it ahead of every live
  // chunk; a separate chunk could reach the backend before the session
  // is reserved and be dropped.
  const preRollFrames = engine?.drainPreRoll?.(preRollSince) || [];
  const preRoll = encodePreRoll(preRollFrames);
  logDelivery(`preroll frames=${preRollFrames.length}`);
  vs.streamActive = true;
  // F16-M5: this attempt's handshake identity. The shared slot is assigned
  // only once this initializer returns, so the token is claimed on the
  // next statement — before any await below can resume — and every late
  // clear compares against it (the `activeStreamId === mySessionId`
  // compare-and-clear idiom), so a superseded connect can never null a
  // newer take's pending slot.
  const myConnect = {};
  vs.streamStartToken = myConnect;
  vs.streamStartPromise = (async () => {
    try {
      // F16-22: a superseded take's session may still be draining; retry a
      // "busy" refusal briefly instead of failing the new take outright.
      let startErr = null;
      // F16-M3: the started id lives in a LOCAL. Assigning the shared slot
      // straight from the await let a superseded handshake whose start
      // resolved late clobber whatever newer take had already claimed it
      // (F16-M2-05). The slot is claimed only while this take is current.
      let mySessionId = null;
      // DSS-02: a take cancelled (or superseded) while it waits out a busy
      // refusal must not ask again -- the next attempt would reserve a
      // session and ship this take's pre-roll to the provider. Stopping
      // here is the stale outcome below, not a failure: no error is
      // thrown, and there is no session of ours to cancel (every attempt
      // was refused).
      let abandoned = false;
      for (let attempt = 0; attempt < 8; attempt += 1) {
        if (vs.abortStart || currentGen !== vs.generation) {
          abandoned = true;
          startErr = null;
          break;
        }
        try {
          mySessionId = await api.sttStreamStart(preRoll);
          startErr = null;
          break;
        } catch (err) {
          startErr = err;
          if (!String(err?.message || err).includes('A stream is already active')) throw err;
          await new Promise((resolve) => setTimeout(resolve, 250));
          if (vs.abortStart || currentGen !== vs.generation) {
            abandoned = true;
            startErr = null;
            break;
          }
        }
      }
      if (startErr) throw startErr;
      if (abandoned || currentGen !== vs.generation) {
        // Superseded while the handshake ran: cancel THIS attempt's backend
        // session and stop only THIS attempt's recorder. Reaching through
        // the shared slot used to stop the next take's recorder and null it
        // out from under its owner (fifth-pass F5-06). The generation is
        // the whole test now -- the old `!recorder` clause stood in for
        // "our recorder is already gone", but the slot holding a newer
        // take's recorder is precisely what must not be touched.
        if (!abandoned) api.sttStreamCancel?.(mySessionId)?.catch?.(() => {});
        // F16-M3: compare-and-clear only — a newer take may own the slot.
        if (vs.activeStreamId === mySessionId) vs.activeStreamId = null;
        if (thisRecorder && thisRecorder.state !== 'inactive') {
          // Superseded: strip the handlers BEFORE stop() so this
          // recorder's deferred onstop cannot re-enter
          // onRecordingStopped under the NEW generation (F16-03) —
          // this mirrors what cancelTake already does.
          thisRecorder.ondataavailable = null;
          thisRecorder.onstop = null;
          try { thisRecorder.stop(); } catch (_) {}
        }
        if (vs.recorder === thisRecorder) {
          vs.recorder = null;
          vs.chunks = [];
          resetDock();
        }
        // F16-M5: this take also owns the armed batcher/gate; clear both
        // only if a newer take has not re-armed them.
        if (vs.streamBatcher === myBatcher) {
          vs.streamBatcher = null;
          vs.streamActive = false;
        }
        if (vs.streamStartToken === myConnect) vs.streamStartPromise = null;
        return 'stale';
      }
      // F16-M3: claim the shared slot only now that this take is current.
      vs.activeStreamId = mySessionId;
      takeSessionId = mySessionId;
      if (vs.streamStartToken === myConnect) vs.streamStartPromise = null;
      return 'started';
    } catch (err) {
      // F16-M3: a LATE failure of a superseded start must not disarm a
      // newer armed take (streamActive), kill its batcher, or poison its
      // error surface with this take's message. Reset shared state only
      // while this take is still current.
      if (currentGen === vs.generation) {
        vs.streamActive = false;
        vs.streamBatcher = null;
      }
      if (providerIsStreaming) {
        // Streaming provider: no sync fallback exists. Surface the
        // failure ONCE here; onRecordingStopped must never fall through
        // to the sync upload path (it 404s by design). F16-M5: the UI
        // may already be in the recording state (it painted on the
        // optimistic 'started'); onError replaces it with the error
        // badge exactly like every mid-take failure.
        if (currentGen === vs.generation) {
          vs.streamStartError = err instanceof Error ? err : new Error(String(err));
        }
        if (currentGen === vs.generation) {
          if (vs.recorder && vs.recorder.state !== 'inactive') {
            try { vs.recorder.stop(); } catch (_) {}
          }
          vs.recorder = null;
          vs.chunks = [];
          resetDock();
          vs.onError(vs.streamStartError);
        }
        if (vs.streamStartToken === myConnect) vs.streamStartPromise = null;
        return 'failed';
      }
      // Other providers fall back silently to the MediaRecorder sync path
      logDelivery('deliver=fallback reason=stream-start');
      if (vs.streamStartToken === myConnect) vs.streamStartPromise = null;
      return 'failed';
    }
  })();
  // F16-M5: optimistic and honest — the recorder is live, the audio
  // path is armed and flowing to the backend's connect-window buffer.
  // The connect's own fate arrives asynchronously (onError on failure);
  // it no longer delays the recording UI by the connect time.
  return 'started';
}
