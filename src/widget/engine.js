/**
 * The one shared silence auto-stop engine of the window: created at most once,
 * armed and disarmed per take, never closed. The expiry callback is plugged in
 * by recording.js (state.autoStopTrigger) so this module stays below the pill's
 * state transitions.
 */
import { getState } from '../core/store.js';
import { createAutoStopEngine, clampAutoStopSeconds } from '../audio/auto-stop.js';
import { ws } from './state.js';
import { webDebugLog } from './log.js';

/** Whether the silence auto-stop is switched on. Pure + testable. */
export function autoStopEnabled(cfg) {
  return Boolean(cfg?.voice?.autoStopEnabled !== false);
}

/**
 * Configured seconds of silence before auto-stop, clamped to the supported
 * range. Pure + testable; protects against a hand-edited config.json.
 */
export function autoStopSeconds(cfg) {
  return clampAutoStopSeconds(cfg?.voice?.autoStopSeconds);
}

/**
 * Returns the engine, creating it at most once (concurrent callers share one
 * in-flight promise; a failed creation clears it so the next stream retries
 * instead of latching the feature off for the whole session).
 * Exported for the lifecycle regression test.
 */
export function ensureAutoStopEngine(stream) {
  if (ws.autoStopEngine) {
    ws.autoStopEngine.setStream(stream);
    return Promise.resolve(ws.autoStopEngine);
  }
  // A take starting while creation is still in flight must JOIN it — the
  // early null return here meant the take-time tap bind found no engine,
  // skipped, and the whole take recorded zero audio for the backend
  // (first take after a fresh install or a failed engine creation).
  if (ws.autoStopEnginePromise) {
    return ws.autoStopEnginePromise;
  }
  if (!stream || typeof window === 'undefined') {
    return Promise.resolve(null);
  }
  if (!ws.autoStopEnginePromise) {
    ws.autoStopEnginePromise = createAutoStopEngine({
      onTrigger: ws.autoStopTrigger,
      onDebug: webDebugLog,
    })
      .then((engine) => {
        ws.autoStopEngine = engine;
        engine.setStream(stream);
        return engine;
      })
      .catch((err) => {
        console.warn('Silence auto-stop engine failed to start:', err);
        webDebugLog(`engine creation failed: ${err?.message || err}`);
        return null;
      })
      .finally(() => {
        ws.autoStopEnginePromise = null;
      });
  }
  return ws.autoStopEnginePromise;
}

/** Arms the engine for a new take with the currently configured seconds. */
export async function armAutoStop() {
  const cfg = getState().config || {};
  if (!autoStopEnabled(cfg)) return;
  const engine = await ensureAutoStopEngine(ws.widgetActiveStream);
  if (!engine) return;
  await engine.arm(autoStopSeconds(cfg) * 1000);
}

/** Ends the take for the engine; frames are ignored until the next arm. */
export function disarmAutoStop(reason = '') {
  if (ws.autoStopEngine) {
    try {
      ws.autoStopEngine.disarm(reason);
    } catch (_) {}
  }
}
