/**
 * Keeping the audio stack alive between takes (A-026): the rewarm of mic,
 * engine and tap, the 30 s health poll with its back-off, the no-key release
 * and the prewarm at boot.
 */
import { getState } from '../core/store.js';
import {
  isTakeInProgress,
  refreshVoiceStatus,
  warmMicrophone,
  releaseMicrophone,
  setMicEndedHandler,
  hasLiveMic,
} from '../voice/voice.js';
import { ws } from './state.js';
import { ensureAutoStopEngine } from './engine.js';
import { webDebugLog } from './log.js';

/**
 * A-026 (field): the audio stack can die between takes without any code path
 * touching it — the 2026-09-23 log shows a healthy warmed stack at 22:32
 * (frames=1119, 73 chars) and a cold one five minutes later (frames=0, the
 * engine recreated mid-take, 5 chars), with no reload, no release call and no
 * error in between. Whatever the silent killer is (renderer recycle,
 * device sleep), the next take must not pay for it: rebuild mic + engine +
 * tap immediately and name the trigger in the log. Exported for the lifecycle
 * regression test, like ensureAutoStopEngine.
 */
export async function rewarmAudioStack(reason = 'unknown') {
  if (ws.rewarmInFlight) return false;
  // H1: the app opens the microphone for warming only on a KNOWN speech key.
  // This is the only place that warms it (boot, track-ended and every health
  // tick land here), so unknown fails closed everywhere. A take's own
  // getUserMedia does not come here, so starting a take is untouched.
  if (getState().voice?.sttKeySet !== true) {
    webDebugLog('rewarm=skip reason=' + reason + ' why=no-key');
    return false;
  }
  ws.rewarmInFlight = true;
  try {
    const ctxState = ws.autoStopEngine?.state?.();
    // HC-FRZ: a poisoned binding needs a release in both shapes — a closed
    // context (rebinding the same stream to the replacement is permanent
    // silence) and a healthy context fed pure digital silence for a minute
    // (the stream itself is dead; a FRESH acquisition on the same context
    // is a new first binding and the only cure).
    if (ctxState === 'closed' || reason === 'health-silence') {
      if (ctxState === 'closed') {
        ws.autoStopEngine = null;
        // F31: the cached analyser is a tap on THAT engine's context; a closed
        // context invalidates it and getMeterAnalyser must rebuild against the
        // replacement engine.
        ws.widgetAnalyser = null;
        ws.widgetAnalyserEngine = null;
      }
      releaseMicrophone();
    }
    const stream = await warmMicrophone();
    if (!stream) {
      webDebugLog(`rewarm=failed reason=${reason}`);
      return false;
    }
    ws.warmStream = stream;
    const engine = await ensureAutoStopEngine(stream);
    if (engine?.prepareStreamTap) {
      try {
        // F10: preload only. The old rewarm called createStreamTap(() => {}),
        // which rebinds the ONE persistent tap node's onmessage and replaced
        // voice.js's live take callback with a no-op — later streaming takes
        // then sent no audio while the UI kept recording.
        await engine.prepareStreamTap();
      } catch (_) {}
    }
    webDebugLog(`rewarm=ok reason=${reason} ctx=${engine?.state?.() || 'none'}`);
    return true;
  } finally {
    ws.rewarmInFlight = false;
  }
}

// Health back-off: a rewarm that cannot help (a muted device, a microphone
// that stays silent or keeps failing to open) must not reopen the mic every
// minute. After each health rewarm the next one waits 1, then 2, then at most
// 5 minutes. A poll that hears real audio resets it.
const HEALTH_BACKOFF_MS = [60_000, 120_000, 300_000];

function healthRewarm(reason) {
  const now = Date.now();
  if (now < ws.healthNextAt) {
    webDebugLog(`health=wait reason=${reason}`);
    return;
  }
  ws.healthNextAt = now + HEALTH_BACKOFF_MS[Math.min(ws.healthRewarms, HEALTH_BACKOFF_MS.length - 1)];
  ws.healthRewarms += 1;
  rewarmAudioStack(reason);
}

function warmMicMuted() {
  const tracks = ws.warmStream?.getAudioTracks?.() || [];
  return tracks.length > 0 && tracks.every((t) => t.readyState !== 'ended' && t.muted === true);
}

/**
 * H1 / F-58: no key, no open microphone. Releases a held warm stream when the
 * backend reports no speech key. A take in progress keeps its microphone; the
 * health poll releases it after the take.
 */
export function releaseWarmMicIfKeyGone(reason) {
  if (isTakeInProgress()) return false;
  if (getState().voice?.sttKeySet !== false || !hasLiveMic()) return false;
  webDebugLog(`health=release reason=${reason}`);
  releaseMicrophone();
  return true;
}

/** A-026: a dead stack often fires no event at all, so poll it too. */
export function bindAudioHealthWatch() {
  if (ws.audioHealthBound) return;
  ws.audioHealthBound = true;
  setMicEndedHandler(() => {
    rewarmAudioStack('track-ended');
  });
  window.setInterval(() => {
    // FS-303: the silence branch releases the microphone -- the same
    // primitive that stops a live take's tracks. The poll is a BETWEEN-takes
    // keeper; while a take owns the mic it must stand down.
    if (isTakeInProgress()) return;
    // Backend truth: true, false, or anything else while unknown.
    const keyState = getState().voice?.sttKeySet;
    if (keyState === false) {
      // H1: the key was removed while a warm stream is held -- release it
      // and stay closed on later ticks. The config event releases it at once
      // (F-58); this tick is the fallback, and the release after a take.
      releaseWarmMicIfKeyGone('no-key');
      return;
    }
    // Unknown fails closed: no rewarm on any branch, and a held mic is kept
    // (only a KNOWN false releases; a transient status failure must not drop
    // a keyed user's warm microphone).
    if (keyState !== true) return;
    const ctxState = ws.autoStopEngine?.state?.();
    if (!hasLiveMic()) {
      webDebugLog('health=dead reason=mic');
      healthRewarm('health-mic');
    } else if (ctxState === 'closed') {
      webDebugLog('health=dead reason=ctx');
      healthRewarm('health-ctx');
    } else if (!ws.autoStopEngine) {
      // A warm mic with no engine at all is the boot-time creation-failure
      // shape: nothing retried it while the mic stayed warm, so every take
      // hit the cold-engine race until restart.
      webDebugLog('health=dead reason=engine-missing');
      healthRewarm('health-engine');
    } else {
      const s = ws.autoStopEngine.stats?.();
      if (s && typeof s.frames === 'number' && typeof s.noiseFloor === 'number') {
        const advancing = s.frames > ws.silenceWatchFrames;
        ws.silenceWatchFrames = s.frames;
        if (advancing && s.noiseFloor < 0.0001) {
          ws.silenceStrikes += 1;
        } else {
          ws.silenceStrikes = 0;
          if (advancing) {
            ws.healthRewarms = 0;
            ws.healthNextAt = 0;
          }
        }
        if (ws.silenceStrikes >= 2) {
          ws.silenceStrikes = 0;
          if (warmMicMuted()) {
            // Windows reports the device itself as muted: a fresh stream from
            // it would be just as silent.
            webDebugLog('health=skip reason=muted');
          } else {
            webDebugLog('health=dead reason=silence');
            healthRewarm('health-silence');
          }
        }
      }
    }
  }, 30000);
}

// A-025 (field): permissions.query never reports "granted" under WebView2's
// page permission model — the app grants the mic at the WebView2 layer — so
// the F11-02 prewarm gate was dead code and take 1 started on a cold audio
// path (frames=0 in the log, the take's opening seconds lost). The gate is
// backend truth now: a set speech key means a configured install, whose
// origin the WebView2 permission handler auto-allows, so no Allow dialog can
// appear here. A fresh install still never opens the mic at boot. A-026:
// every skip is logged with its reason and a failed status fetch retries
// once — a silently-skipped prewarm is exactly how the dead gate hid for a
// month.
export async function prewarmAtBoot() {
  const status = await refreshVoiceStatus();
  if (typeof status?.sttKeySet !== 'boolean') {
    webDebugLog('warm=skip reason=status-failed');
    await new Promise((resolve) => setTimeout(resolve, 2000));
    const retry = await refreshVoiceStatus();
    if (typeof retry?.sttKeySet !== 'boolean') {
      webDebugLog('warm=skip reason=status-failed-final');
      return;
    }
    if (!retry.sttKeySet) {
      webDebugLog('warm=skip reason=no-key');
      return;
    }
    await rewarmAudioStack('boot');
    return;
  }
  if (!status.sttKeySet) {
    webDebugLog('warm=skip reason=no-key');
    return;
  }
  await rewarmAudioStack('boot');
}
