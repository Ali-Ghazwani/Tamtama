/**
 * The widget's one shared, mutable state. Every widget module reads and writes
 * it through this single object (`ws`) instead of keeping its own copy, so there
 * is exactly one instance per module load.
 */
export const ws = {
  // F16-63: onPartial asks for a resize on EVERY partial (10+ Hz is possible),
  // and asking for the state already on the window costs a requestAnimationFrame,
  // a forced layout and a window IPC to re-set identical bounds. Only a real
  // change applies -- and the state is never deferred, so no transition can be
  // lost (unlike a time-window throttle, which would also hide a real change).
  // Hostile C5: for the measured pill states the key carries the measured
  // content width — the state string alone made every per-partial resize a
  // permanent no-op, so a partial wider than the one "0:00"-era measurement
  // clipped against the window edge.
  appliedWindowState: null,
  currentState: 'idle', // 'idle' | 'expanded' | 'recording' | 'processing' | 'done' | 'err'
  // R-08: the widget never holds keyboard focus (WS_EX_NOACTIVATE), so its own
  // keydown listener misses Escape while the user works elsewhere. Rust holds a
  // global Escape while a take records, processes or delivers; the widget asks
  // for it with a lease Rust lets lapse on its own.
  deliveryBusy: false,
  cancelHotkeyArmed: null,
  cancelHotkeyRenewTimer: null,
  // A replaced take's failure that arrived while a newer take owned the pill;
  // shown on the next idle pill (review N-04).
  deferredFailure: null,
  // F16-24: true while a ring-close restore is in flight. The window origin is
  // still the displaced ring origin until it lands, so a blur fired in that
  // window must not persist it.
  ringClosePending: false,
  autoFoldTimer: null,
  autoFoldInteractionsBound: false,
  recordingTimer: null,
  recordingStartAt: 0,
  partialTimeoutTimer: null,
  partialActive: false,
  startGeneration: 0,
  // F14-01: when a take streams, the auto-stop counts the configured silence
  // from the LAST transcript activity (a live partial update), not from the
  // last loud audio frame — the DSP gate is deaf to soft trailing speech
  // (field F14), the streaming server is not.
  transcriptSilenceTimer: null,
  transcriptSpeechSeen: false,
  // F16-13: armed when a streaming take starts; the take is bounded even when no
  // partial ever arrives (dead WebSocket), instead of hanging to the 5-min cap.
  firstPartialTimer: null,
  longPressTimer: null,
  longPressed: false,
  // performance.now() of the icon's last left-button press (null once used).
  iconPressedAt: null,
  processingTimeoutTimer: null,
  widgetAnalyser: null, // persistent level-meter tap on the shared engine
  widgetAnalyserEngine: null, // F31: the engine instance the analyser was built from
  widgetMeterAnimId: null,
  widgetLevelHistory: new Array(10).fill(0),
  widgetLastPushTime: 0,
  // The live stream stashed by onStream. The widget listens onStream even before
  // currentState is 'recording' (a warm mic resolves ensureLiveStream in one
  // microtask, well before the voice_status IPC returns), so gating metering on
  // currentState alone left the level meter dead on every take after the first.
  widgetActiveStream: null,
  // Silence auto-stop ENGINE: one AudioContext for the whole window, one source
  // per mic stream, one worklet. Takes arm/disarm it; nothing is created or
  // closed per take. This is load-bearing: Chromium delivers a getUserMedia
  // stream's audio only to the first context that binds it, and once a binding
  // context is closed, later contexts receive silence (MDN "create one
  // AudioContext and reuse it"; WebAudio spec issue #1202; Chromium issue
  // 41012832). The pre-release per-take create-and-close watchers hit exactly
  // that: take 1 auto-stopped, takes 2+ never did. The engine's context is
  // therefore NEVER closed; a creation failure just retries on the next stream.
  autoStopEngine: null,
  autoStopEnginePromise: null,
  // What the engine calls when it confirms silence: plugged in by recording.js,
  // which owns the stop-and-show-processing flow, so the engine module does not
  // depend on the pill's state transitions.
  autoStopTrigger: null,
  rewarmInFlight: false,
  // The stream the last successful rewarm acquired; the health poll reads its
  // track's `muted` flag.
  warmStream: null,
  audioHealthBound: false,
  // HC-FRZ: consecutive 30 s polls that saw frames advancing on an
  // absolutely-zero noise floor. Two strikes (60 s of pure digital silence
  // with a live mic) is a poisoned stream binding, not a quiet room.
  silenceStrikes: 0,
  silenceWatchFrames: -1,
  healthRewarms: 0,
  healthNextAt: 0,
};
