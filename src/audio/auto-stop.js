/**
 * Silence auto-stop for Tamtama.
 *
 * Splits into two deliberately-separate layers:
 *
 * - `createAutoStopGate` is the pure, deterministic engine that decides when a
 *   take is over: after enough cumulative speech has been heard, N seconds of
 *   continuous quiet end the recording. It is the TDD target: no I/O, no SDKs,
 *   no timers, and it cannot misbehave in a test harness.
 *
 * - `createAutoStopEngine` is the thin adapter that points a real MediaStream
 *   at the auto-stop AudioWorklet and forwards the trigger outward. It reuses
 *   the stream it is handed -- it never calls getUserMedia itself -- so the
 *   push-to-talk pipeline stays the single owner of the microphone.
 *
 * Design notes:
 *
 * - The "is this frame speech?" threshold is ADAPTIVE, not fixed. The mic
 *   stream is deliberately raw (MIC_CONSTRAINTS disables noiseSuppression
 *   and autoGainControl for STT fidelity), so a fan or an A/C hum the user
 *   no longer notices can sit above any fixed constant — with the original
 *   fixed 0.03, such a room reset the silence run on every frame and the
 *   take never auto-stopped. The gate instead tracks the sliding 10th
 *   percentile of recent frame RMS (the room's own noise floor) and calls a
 *   frame voiced only when it is >= NOISE_MARGIN x that floor — the same
 *   relative logic blobToWav's measureSpeech applies post-hoc, made online.
 *   A frame below 1.6x the bottom decile of the last 5 s is, by definition,
 *   not an energy excursion: 5 s of nothing but such frames is silence.
 * - The timer only ARMS after `MIN_SPEECH_MS` of cumulative speech, so a
 *   hesitation before the first word never cuts the take, and a take that
 *   never contains speech is never auto-stopped (it would be rejected by the
 *   speech gate anyway).
 * - Any single voiced frame resets the silence run. The failure direction is
 *   deliberately safe: a transient click can only make the recording run
 *   LONGER, never truncate speech.
 * - Known limit: a perfectly uniform energy (an unmodulated tone) keeps the
 *   floor at its own level, so it never arms and never fires — real speech
 *   always has syllable dips, which is what the floor locks onto.
 * - After the auto-stop, the existing adaptive `trimSilence` pass in
 *   convert.js already cuts the trailing silence down to ~100 ms before
 *   the audio reaches the STT API, so the tolerated dead air costs nothing.
 */

import { SILENCE_ABSOLUTE_FLOOR } from './convert.js';
import { createPreRoll } from './pre-roll.js';

// F16-L3: single source of truth -- the floor used to be hand-duplicated here
// (0.004 in both files); a future tweak to one and not the other would have
// silently desynced the online gate from measureSpeech's post-hoc gate.
// Re-exported so existing importers (tests, callers) keep working.
export { SILENCE_ABSOLUTE_FLOOR };

export const MIN_SPEECH_MS = 400; // cumulative speech before the timer arms
export const FRAME_SAMPLES = 512; // AudioWorklet frame length
export const FRAME_RATE = 16000; // worklet sample rate
export const DEFAULT_AUTO_STOP_SECONDS = 5;
export const MIN_AUTO_STOP_SECONDS = 3;
export const MAX_AUTO_STOP_SECONDS = 600;

// Adaptive-threshold constants — same philosophy (and floor constant) as
// measureSpeech's SILENCE_ABSOLUTE_FLOOR / SPEECH_NOISE_MARGIN in
// convert.js, applied online instead of post-hoc.
export const NOISE_WINDOW_MS = 5000; // RMS history the floor is computed over
export const NOISE_PERCENTILE = 0.1; // bottom decile = the room's noise floor
export const NOISE_MARGIN = 1.6; // a frame must be this x the floor to be speech
// SILENCE_ABSOLUTE_FLOOR now lives in convert.js (see the import above).

/** Milliseconds one worklet frame represents (32 ms at 16 kHz / 512). */
export const FRAME_MS = (FRAME_SAMPLES / FRAME_RATE) * 1000;

// Static AudioWorklet module, copied verbatim into dist by the
// tamtama-worklets plugin. Its TARGET_RATE/FRAME constants must match the
// exports above -- test/audio/auto-stop-gate.test.js pins that contract.
const WORKLET_PATH = 'assets/worklets/auto-stop-worklet.js';
const STREAM_TAP_WORKLET_PATH = 'assets/worklets/stream-tap-worklet.js';

/**
 * Clamps a user-supplied seconds value into the supported range. Anything that
 * is not a positive finite number falls back to the default. Shared by the
 * settings form and the widget's config read so a hand-edited config.json can
 * never reach the watcher out of range.
 *
 * @param {unknown} value
 * @returns {number} integer seconds in [MIN_AUTO_STOP_SECONDS, MAX_AUTO_STOP_SECONDS]
 */
export function clampAutoStopSeconds(value) {
  const n = Number(value);
  const base = Number.isFinite(n) && n > 0 ? n : DEFAULT_AUTO_STOP_SECONDS;
  return Math.min(
    MAX_AUTO_STOP_SECONDS,
    Math.max(MIN_AUTO_STOP_SECONDS, Math.floor(base)),
  );
}

/**
 * Pure, deterministic silence gate with an adaptive noise floor.
 *
 * Lifecycle: unarmed -> (cumulative speech >= minSpeechMs) -> armed ->
 * fire on continuous quiet >= autoStopMs -> inert until reset().
 *
 * @param {{ autoStopMs?: number, minSpeechMs?: number, windowMs?: number,
 *           percentile?: number, margin?: number, absFloor?: number }} opts
 */
export function createAutoStopGate({
  autoStopMs = DEFAULT_AUTO_STOP_SECONDS * 1000,
  minSpeechMs = MIN_SPEECH_MS,
  windowMs = NOISE_WINDOW_MS,
  percentile = NOISE_PERCENTILE,
  margin = NOISE_MARGIN,
  absFloor = SILENCE_ABSOLUTE_FLOOR,
} = {}) {
  const capacity = Math.max(1, Math.round(windowMs / FRAME_MS));
  const rmsWindow = new Float32Array(capacity);
  let windowFill = 0;
  let windowNext = 0;

  let speechMs = 0; // cumulative voiced audio this take
  let silenceMs = 0; // continuous quiet since the last voiced frame
  let fired = false;
  let lastFloor = 0;
  let lastThreshold = absFloor;

  /** Pushes one frame RMS into the sliding window (oldest falls out). */
  function pushRms(rms) {
    rmsWindow[windowNext] = rms;
    windowNext = (windowNext + 1) % capacity;
    if (windowFill < capacity) windowFill += 1;
  }

  /** Bottom-`percentile` of the window = the current room noise floor. */
  function noiseFloor() {
    if (windowFill === 0) return 0;
    // capacity is ~156 frames at 32 ms; copy+sort per frame is trivial and
    // keeps the estimate exact (an EMA would smear over the window).
    const sorted = Array.from(rmsWindow.subarray(0, windowFill)).sort((a, b) => a - b);
    const idx = Math.min(windowFill - 1, Math.floor(windowFill * percentile));
    return sorted[idx];
  }

  return {
    onFrame(rms) {
      if (fired) return { fired: false };

      pushRms(rms);
      const floor = noiseFloor();
      const threshold = Math.max(absFloor, floor * margin);
      lastFloor = floor;
      lastThreshold = threshold;

      if (rms >= threshold) {
        speechMs += FRAME_MS;
        silenceMs = 0;
        return { fired: false };
      }

      // Quiet only counts once speech has actually happened; the run measures
      // silence AFTER the last voiced frame, not the lead-in before it.
      if (speechMs >= minSpeechMs) {
        silenceMs += FRAME_MS;
        if (silenceMs >= autoStopMs) {
          fired = true;
          return { fired: true };
        }
      }
      return { fired: false };
    },

    reset() {
      windowFill = 0;
      windowNext = 0;
      speechMs = 0;
      silenceMs = 0;
      fired = false;
      lastFloor = 0;
      lastThreshold = absFloor;
    },

    isArmed() {
      return !fired && speechMs >= minSpeechMs;
    },

    /** Diagnostic snapshot for logging; never used by the decision itself. */
    state() {
      return {
        armed: this.isArmed(),
        fired,
        speechMs,
        silenceMs,
        noiseFloor: lastFloor,
        threshold: lastThreshold,
        windowFill,
      };
    },
  };
}

/** Int16 -> RMS in [0,1], matching `sqrt(mean((v/32768)^2))`. */
function rmsOfFrame(frame) {
  if (!frame || frame.length === 0) return 0;
  let sumSq = 0;
  for (let i = 0; i < frame.length; i++) {
    const v = frame[i] / 32768;
    sumSq += v * v;
  }
  return Math.sqrt(sumSq / frame.length);
}

/**
 * The persistent silence auto-stop engine.
 *
 * One AudioContext for the whole window lifetime, one source node per mic
 * stream, one worklet. Takes do NOT create or close anything: they call
 * `arm(ms)` / `disarm()`. This is deliberate and load-bearing: Chromium only
 * delivers a getUserMedia stream's audio to the FIRST context that binds it,
 * and after any context that bound the stream is closed, later contexts
 * receive silence (MDN: create one AudioContext and reuse it; WebAudio spec
 * issue #1202; Chromium issue 41012832). The pre-release per-take
 * create-and-close watchers hit exactly that: take 1 auto-stopped, takes 2+
 * never did.
 *
 * The context is therefore never closed here -- `stop()` only unbinds the
 * current stream node (e.g. the mic was re-plugged); `setStream()` rebinds on
 * the SAME context.
 *
 * @param {object} opt
 * @param {() => void} opt.onTrigger            Called once per arm on silence.
 * @param {(line: string) => void} [opt.onDebug] Numeric/status diagnostics.
 * @param {() => number} [opt.now]             Clock for pre-roll timestamps (ms).
 * @returns {Promise<AutoStopEngine>}
 */
export async function createAutoStopEngine({
  onTrigger,
  onDebug = () => {},
  now = () => performance.now(),
}) {
  const Ctx = window.AudioContext || window.webkitAudioContext;
  if (!Ctx) {
    throw new Error('AudioContext is not available');
  }
  const audioContext = new Ctx();
  // Declared before the construction try: the stream-tap preload below flips
  // streamTapLoaded, and a declaration after the try would be a TDZ crash.
  let source = null;
  let boundStream = null;
  const taps = []; // extra nodes (the widget's level analyser) fed by the source
  let streamTapNode = null;
  let streamTapLoaded = false;
  let streamTapLoadFailures = 0;
  // F-78: Blink remembers a failed addModule for a URL on its context, so a
  // retry with the same URL fails again without fetching. Each retry asks for
  // the module under a fresh query string, which is a new module request.
  const loadStreamTapModule = async () => {
    if (streamTapLoaded) return;
    const tapUrl = new URL(STREAM_TAP_WORKLET_PATH, document.baseURI);
    if (streamTapLoadFailures > 0) tapUrl.searchParams.set('retry', String(streamTapLoadFailures));
    try {
      await audioContext.audioWorklet.addModule(tapUrl.href);
      streamTapLoaded = true;
    } catch (e) {
      streamTapLoadFailures += 1;
      throw e;
    }
  };
  // Every tap frame lands in the pre-roll ring first, take or no take, so a
  // take can open with the audio from just before its press.
  const preRoll = createPreRoll();
  let tapCallback = () => {};
  const onTapMessage = (event) => {
    const frame = event.data?.frame;
    if (!frame) return;
    preRoll.push(frame, now());
    tapCallback(frame);
  };
  try {
    const workletUrl = new URL(WORKLET_PATH, document.baseURI).href;
    await audioContext.audioWorklet.addModule(workletUrl);
    // Preload the stream-tap module too (F11-02): loading it lazily on the
    // first take dropped ~800ms of speech and stretched the handshake window
    // a fast stop could race. MDN's worklet guide loads modules at context
    // creation, before capture is needed.
    try {
      await loadStreamTapModule();
    } catch (e) {
      // Streaming stays degraded (createStreamTap retries the load); the
      // auto-stop engine itself must survive this failure.
      onDebug(`stream-tap preload failed: ${e?.message || e}`);
    }
  } catch (e) {
    // Nothing ever bound to the stream on this failed context, so closing it
    // cannot starve later ones.
    audioContext.close?.();
    throw e;
  }

  const worklet = new window.AudioWorkletNode(audioContext, 'bp-auto-stop-recorder');
  // The worklet only keeps pumping while connected to an output; the running
  // source is enough, with the destination kept silent.
  worklet.connect(audioContext.destination);

  let gate = createAutoStopGate();
  let armed = false;
  let framesSeen = 0;
  let firstFrameLogged = false;
  // HC-FRZ: an ALWAYS-ON floor for the between-takes health poll — the
  // take gate only updates while armed, so a virgin/post-take gate cannot
  // answer "is the mic delivering digital silence right now". Tracks the
  // minimum recent level with a rise escape so a cured binding re-seeds
  // instead of striking forever on a stale zero.
  let idleFloor = null;

  onDebug(`engine created: ctx.state=${audioContext.state}`);

  worklet.port.onmessage = (event) => {
    const frame = event.data?.frame;
    if (!frame) return;
    framesSeen += 1;
    const idleRms = rmsOfFrame(frame);
    if (idleFloor === null || idleRms < idleFloor) {
      idleFloor = idleRms;
    } else if (idleRms > idleFloor * 4) {
      idleFloor = idleRms * 0.5;
    }
    if (!firstFrameLogged) {
      firstFrameLogged = true;
      onDebug(`first frame: ctx.state=${audioContext.state} frames=${framesSeen}`);
    }
    if (!armed) return;
    const res = gate.onFrame(rmsOfFrame(frame));
    if (res?.fired) {
      // One shot per arm: inert until the next arm(), even though the
      // engine itself keeps running.
      armed = false;
      const s = gate.state();
      onDebug(
        `fired: speech=${Math.round(s.speechMs)}ms `
          + `floor=${s.noiseFloor.toFixed(4)} threshold=${s.threshold.toFixed(4)} `
          + `frames=${framesSeen}`
      );
      onTrigger();
    }
  };

  return {
    /** The live AudioContext state, for health checks between takes. */
    state() {
      return audioContext.state;
    },

    /**
     * HC-FRZ (field 2026-09-26): the health poll's dead-binding signal.
     * Frames advancing while the noise floor sits at absolute zero for
     * minutes is pure digital silence — a poisoned stream binding that no
     * other check sees (the context is healthy, the mic is "live").
     */
    stats() {
      return {
        frames: framesSeen,
        noiseFloor: idleFloor ?? 0,
      };
    },

    /** Binds `stream` to the persistent context (idempotent per stream). */
    setStream(stream) {
      if (!stream || boundStream === stream) return;
      if (source) {
        try {
          source.disconnect();
        } catch (_) {}
      }
      source = audioContext.createMediaStreamSource(stream);
      source.connect(worklet);
      for (const tap of taps) {
        try {
          source.connect(tap);
        } catch (_) {}
      }
      boundStream = stream;
      onDebug(`stream bound: ctx.state=${audioContext.state}`);
    },

    /** Starts a fresh take: new gate, new window, defensive resume(). */
    async arm(autoStopMs = DEFAULT_AUTO_STOP_SECONDS * 1000) {
      gate = createAutoStopGate({ autoStopMs });
      armed = true;
      framesSeen = 0;
      firstFrameLogged = false;
      try {
        await audioContext.resume?.();
      } catch (_) {}
      // A disarm() that landed during the resume await must not be followed
      // by an "armed:" line -- the debug log would then claim the opposite of
      // the live state.
      if (!armed) return;
      onDebug(`armed: ${Math.round(autoStopMs)}ms ctx.state=${audioContext.state}`);
    },

    /** Ends the take. Frames keep arriving but are ignored until the next arm. */
    disarm(reason = '') {
      // The widget disarms on every state change, armed or not. With auto-stop
      // off nothing is ever armed, and the line was pure noise (4 zero-valued
      // lines per take, ~30% of the field log).
      if (!armed) {
        gate.reset();
        return;
      }
      const s = gate.state();
      onDebug(
        `disarm${reason ? ` (${reason})` : ''}: armed=${armed} frames=${framesSeen} `
          + `speech=${Math.round(s.speechMs)}ms silence=${Math.round(s.silenceMs)}ms `
          + `floor=${s.noiseFloor.toFixed(4)} threshold=${s.threshold.toFixed(4)}`
      );
      armed = false;
      gate.reset();
    },

    isArmed() {
      return armed;
    },

    /**
     * A level-meter tap (AnalyserNode) fed by the same persistent source, so
     * the widget metering stops churning its own AudioContexts too. Survives
     * stream rebinding.
     */
    createAnalyserTap() {
      const analyser = audioContext.createAnalyser();
      analyser.fftSize = 1024;
      taps.push(analyser);
      if (source) {
        try {
          source.connect(analyser);
        } catch (_) {}
      }
      return analyser;
    },

    /**
     * A streaming audio tap (bp-stream-tap AudioWorkletNode) fed by the same
     * persistent source on the same AudioContext (D-4). ONE node for the
     * window lifetime — creating a new one per take leaked processors that
     * `disconnect()` does not destroy (field F9-01; MDN AudioNode.disconnect).
     *
     * @param {(frame: Int16Array) => void} onFrame
     */
    async createStreamTap(onFrame) {
      await loadStreamTapModule();
      if (!streamTapNode) {
        streamTapNode = new window.AudioWorkletNode(audioContext, 'bp-stream-tap');
        streamTapNode.connect(audioContext.destination);
        taps.push(streamTapNode);
        if (source) {
          try {
            source.connect(streamTapNode);
          } catch (_) {}
        }
      }
      // Handler first, callback second: a backlog flushed by starting the
      // port fills the ring, never the take (the boot-burst incident).
      streamTapNode.port.onmessage = onTapMessage;
      tapCallback = onFrame;
      return streamTapNode;
    },

    /**
     * Pre-roll frames that ended at or after `since` (same clock as `now`),
     * oldest first. Empties the ring.
     *
     * @param {number} since
     * @returns {Int16Array[]}
     */
    drainPreRoll(since) {
      return preRoll.drainSince(since);
    },

    /**
     * Preload-only variant of createStreamTap for the health rewarm: loads
     * the module and creates the persistent node WITHOUT touching
     * port.onmessage, so a rewarm between takes cannot replace the live
     * take callback with a no-op.
     */
    async prepareStreamTap() {
      await loadStreamTapModule();
      if (!streamTapNode) {
        streamTapNode = new window.AudioWorkletNode(audioContext, 'bp-stream-tap');
        streamTapNode.connect(audioContext.destination);
        streamTapNode.port.onmessage = onTapMessage;
        taps.push(streamTapNode);
        if (source) {
          try {
            source.connect(streamTapNode);
          } catch (_) {}
        }
      }
      return streamTapNode;
    },

    /**
     * Unbinds the stream. The context stays open for the window's lifetime,
     * and so does the worklet: its port handler and its destination
     * connection are load-bearing for every future setStream() rebind (a
     * re-plugged mic), so this only detaches the source node. The handler
     * already ignores frames while disarmed.
     */
    stop() {
      if (source) {
        try {
          source.disconnect();
        } catch (_) {}
      }
      source = null;
      boundStream = null;
      armed = false;
      gate.reset();
      onDebug('engine stopped (stream unbound; context stays open)');
    },
  };
}
