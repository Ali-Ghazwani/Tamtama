/**
 * The engine's one shared, mutable state. Every voice module reads and
 * writes it through this single object (`vs`) instead of keeping its own
 * copy, so there is exactly one instance per module load.
 */
export const vs = {
  // --- Limits owned by voice.js ---
  // F-10: the longest take the typed fallback may type; set by voice.js (which
  // owns the cap, mirroring window/inject.rs) and 0 -- typing refused -- until then.
  maxTypedTextChars: 0,

  // --- Settings of the next take ---
  lang: 'auto',
  mode: 'raw',

  // --- Host handlers (set by initVoice) ---
  onTranscribed: () => {},
  onError: () => {},
  // D2 (H3 review): a delivery failure paints the widget pill through this direct
  // route. The notice echo is no longer used for it (see notify()).
  onDeliveryFailed: () => {},
  onStream: () => {},
  onPartial: () => {},
  onStreamDied: null,
  // R-08: told when a delivery (paste/type/Enter) starts or ends, so the
  // widget can hold the global Escape through it.
  onDeliveryBusy: null,
  onAudioStartFailed: null,
  getAudioEngine: () => null,
  // F16-25: the (possibly still creating) shared engine's promise. The stream
  // tap must not be bound from the slot before creation has settled.
  ensureAudioEngine: null,

  // --- Backend status ---
  ready: false,
  // Last voice_status payload (F7-01) — BACKEND truth about the provider. Take
  // routing (streaming vs sync) reads THIS, never the config store: a boot-time
  // IPC miss used to leave the store without ai.sttProvider, which skipped
  // streaming AND both streaming sync-guards in one move, routing a streaming take
  // into the sync command (field F7-01).
  lastStatus: null,

  // --- Microphone and recorder ---
  stream: null,
  acquirePromise: null,
  // F28: bumped by releaseMicrophone(). A getUserMedia that was still pending
  // when the release ran must be discarded when it resolves, not resurrected
  // behind the caller's back.
  acquireEpoch: 0,
  // A-026: fired when the live mic's tracks end out from under us (renderer
  // recycle, device sleep, preemption) so the widget can rebuild the audio
  // stack before the next take starts cold.
  micEndedHandler: () => {},
  recorder: null,
  chunks: [],
  // Wall-clock start of the current take's recorder (0 while none). Read only
  // while a stream handshake is pending, so it always describes the recorder
  // that armed that handshake — the graze test in stopRecording.
  takeStartedAt: 0,
  // When the last recorder stopped (performance.now()). A pre-roll never reaches
  // back past it, so a quick next press does not repeat the earlier take's end.
  lastRecordingEndedAt: -Infinity,
  // H-07: an upload take's pre-roll (16 kHz Float32), keyed by its recorder and
  // put in front of the recording when the take is converted to WAV.
  uploadPreRoll: new WeakMap(),
  // Pending release tail (stopRecording({ tailMs })): the take keeps streaming
  // until it fires. Cleared by cancelTake and by a plain stop.
  tailTimer: null,
  // A start waiting for the previous take's tail to end (R-05). A tap, a stop
  // or a cancel in that window marks it `cancelled`, so the start stands down
  // instead of opening a take after the key is already up (review N-02, N-03).
  tailEndWait: null,

  // --- The streaming route of the current take ---
  // F16-23: the routing decision of the CURRENT (or last) take, recorded where
  // it is made. The widget arms its stop machinery from this instead of
  // re-deriving streaming-ness from a store read that can disagree.
  lastTakeStreaming: false,
  streamActive: false,
  streamBatcher: null,
  // F16-13: consecutive sttStreamChunk rejections for THIS take. A stream whose
  // chunks all fail is dead; without this the take hangs to the 5-minute cap.
  streamChunkFailures: 0,
  // A-029: the breaker must fire ONCE per take. While the salvage finish runs
  // (up to ~25 s against a wedged loop) every further chunk still fails; a
  // second fire would cancel the in-flight finish and lose the salvaged text.
  streamDiedFired: false,
  // HC-FRZ: rolling one-second window counting chunk sends for the burst guard.
  chunkBurstWindow: 0,
  chunkBurstCount: 0,
  // F16-22: the backend session id THIS take started. Cancel and finish are
  // scoped to it so a superseded take cannot touch a newer session.
  activeStreamId: null,
  // In-flight stt_stream_start handshake. A stop that lands while it is still
  // pending (a tap, a quick release) must WAIT for it in onRecordingStopped
  // instead of falling through to the sync path.
  streamStartPromise: null,
  // F16-M5: which handshake currently owns `streamStartPromise`. The late
  // clears compare against it (the activeStreamId compare-and-clear idiom),
  // so a superseded connect cannot null a newer take's pending slot.
  streamStartToken: null,
  // The start failure already surfaced to the user by the handshake itself.
  streamStartError: null,

  // --- Take lifecycle: ids, supersede and carry (M8) ---
  generation: 0,
  // M8: a new take used to make the take still being transcribed "stale", so its
  // text was never pasted. Now that text is carried and pasted in front of the
  // newer take's text.
  // - `cancelledUpTo`: every take whose id is <= this was cancelled by the user
  //   (Escape, the cancel button). A take that is not current and is above it was
  //   only superseded by a newer take.
  // - `pendingTakes`: takes whose audio is with the backend.
  // - `carried`: texts of superseded takes, oldest first, waiting for delivery.
  // - `lastDelivery`: the paste in flight, so a late text never races it.
  cancelledUpTo: 0,
  pendingTakes: new Set(),
  carried: [],
  lastDelivery: Promise.resolve(),
  abortStart: false,
  // Set only by cancelTake(), not stopRecording(). Both bump abortStart; this
  // flag is kept so a deliberate Escape can be distinguished from a stop if a
  // future path needs it. Neither should surface an error badge when the start
  // never got a recorder -- the pill is already idle. A real getUserMedia
  // failure still reports through the catch. Read once and cleared by the
  // abort branch in startRecording().
  explicitCancel: false,
  // Count, not a flag: a start that has been aborted (stop pressed before its
  // getUserMedia resolved) does not finish winding down before a fresh start
  // can begin -- both are briefly "starting" at once, and each call's own
  // `finally` must only retire its own attempt, not whichever one happens to
  // resolve first.
  startingCount: 0,
  deliveriesInFlight: 0,
  // R-03: the window each take started in, as a promise of its handle (null when
  // unknown). Auto-Enter must go into that window, not into whichever window the
  // latest key press captured.
  takeTargets: new Map(),
  // Feature A: what each take's app rule gives it ({ style, mode, autoEnter }),
  // resolved when the take started; null when the feature is off or no rule
  // applies. The promise is for the transcribe call, the value for delivery.
  takeAppPromises: new Map(),
  takeApps: new Map(),
  // Feature C: the takes the command shortcut started, and whether each one's
  // `command_begin` accepted the target.
  takeKinds: new Map(),
  commandStarts: new Map(),

  // --- Upload takes the speech gate refused ---
  // Upload takes the speech gate refused in a row; a take with speech resets it,
  // and so does a minute without a refusal (streaming takes never reach this
  // gate, so they cannot reset it themselves).
  silentTakesInRow: 0,
  lastSilentTakeAt: 0,
};
