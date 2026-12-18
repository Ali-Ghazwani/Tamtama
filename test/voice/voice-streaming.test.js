import { describe, it, expect, beforeEach, vi } from 'vitest';

const PANEL = `
  <button id="widget-circle-btn"></button>
  <div id="toast-stack" hidden></div>
`;

let voice;
let invoked;
let voiceStatus;
let listeners;
let recorders;

class FakeMediaRecorder {
  constructor() {
    this.mimeType = 'audio/webm';
    this.state = 'inactive';
    recorders.push(this);
  }

  start() { this.state = 'recording'; }

  stop()
  {
    this.state = 'inactive';
    this.ondataavailable?.({ data: new Blob(['audio-data'], { type: 'audio/webm' }) });
    this.onstop?.();
  }
}

class FakeAudioContext {
  async decodeAudioData() {
    const sampleRate = 16000;
    const length = 16000 * 0.5;
    const channelData = new Float32Array(length).fill(0.2);
    return {
      numberOfChannels: 1,
      sampleRate,
      getChannelData: () => channelData,
    };
  }
  close() {}
}

beforeEach(async () => {
  vi.resetModules();
  invoked = [];
  recorders = [];
  listeners = {};
  voiceStatus = { ready: true, reason: '', sttKeySet: true, textKeySet: true, onboarded: true };
  document.body.innerHTML = PANEL;

  globalThis.window = globalThis.window || {};
  globalThis.AudioContext = FakeAudioContext;
  window.AudioContext = FakeAudioContext;
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        invoked.push({ cmd, args });
        if (cmd === 'voice_status') return voiceStatus;
        if (cmd === 'get_config') return {};
        if (cmd === 'stt_stream_start') return 1; // the backend returns a u64 session id
        if (cmd === 'stt_stream_chunk') return null;
        if (cmd === 'stt_stream_finish') {
          return { transcript: 'stream transcript', processed: '' };
        }
        if (cmd === 'stt_stream_cancel') return null;
        if (cmd === 'transcribe') {
          return { transcript: 'sync transcript', processed: '' };
        }
        return null;
      },
    },
    event: {
      listen: async (name, fn) => { listeners[name] = fn; return () => {}; },
      emit: async () => {},
    },
  };

  globalThis.MediaRecorder = FakeMediaRecorder;
  navigator.mediaDevices = {
    getUserMedia: async () => ({
      getTracks: () => [{ readyState: 'live', stop: () => {} }],
    }),
  };

  const store = await import('../../src/core/store.js');
  store.setState({
    config: {
      ai: { sttProvider: 'soniox' },
      voice: { sttStreaming: true, defaultMode: 'raw', defaultLang: 'en' },
    },
  });

  voice = await import('../../src/voice/voice.js');
  await voice.refreshVoiceStatus();
});

describe('voice real-time streaming lifecycle', () => {
  it('starts stream session when provider supports streaming and sttStreaming is enabled', async () => {
    let transcribedResult = null;
    voice.initVoice({
      onTranscribed: (res) => { transcribedResult = res; },
    });

    await voice.startRecording();
    // F16-M5 (plan D6): startRecording now returns optimistically, before the
    // background connect claims its session — let that claim land first, as
    // the pre-F16-M5 contract guaranteed implicitly.
    await new Promise((r) => setTimeout(r, 0));
    expect(voice.isRecordingNow()).toBe(true);

    const startCall = invoked.find((call) => call.cmd === 'stt_stream_start');
    expect(startCall).toBeDefined();

    voice.stopRecording();
    await new Promise((r) => setTimeout(r, 20));

    const finishCall = invoked.find((call) => call.cmd === 'stt_stream_finish');
    expect(finishCall).toBeDefined();
    expect(transcribedResult?.transcript).toBe('stream transcript');

    const syncCall = invoked.find((call) => call.cmd === 'transcribe');
    expect(syncCall).toBeUndefined();
  });

  it('cancels stream session on cancelTake', async () => {
    voice.initVoice({});
    await voice.startRecording();
    expect(invoked.some((c) => c.cmd === 'stt_stream_start')).toBe(true);

    await voice.cancelTake();
    expect(invoked.some((c) => c.cmd === 'stt_stream_cancel')).toBe(true);
    expect(voice.isRecordingNow()).toBe(false);
  });

  // R-28: the behaviour behind session-scoping.test.js and inject-cancel.test.js.
  it('the cancel names the session the backend started', async () => {
    voice.initVoice({});
    await voice.startRecording();
    await voice.cancelTake();
    await vi.waitFor(() =>
      expect(invoked.some((c) => c.cmd === 'stt_stream_cancel' && c.args.sessionId === 1)).toBe(true),
    );
    // A cancel inside the handshake carries null (DSS-02: only a session still
    // connecting); once the id is known, that session is cancelled by its id.
    const ids = invoked.filter((c) => c.cmd === 'stt_stream_cancel').map((c) => c.args.sessionId);
    expect(ids.every((id) => id === null || id === 1)).toBe(true);
  });

  it('a cancel with no take still stops a delivery in flight, once', async () => {
    voice.initVoice({});
    await voice.cancelTake();
    expect(invoked.filter((c) => c.cmd === 'cancel_injection')).toHaveLength(1);
    expect(invoked.some((c) => c.cmd === 'stt_stream_cancel')).toBe(false);
  });

  // R-28: the behaviour behind voice-bar.test.js's H1 title. The key gate is
  // the widget's (health-watch-no-key.test.js); voice.js opens what it is asked.
  it('warmMicrophone opens the microphone even when voice is not ready', async () => {
    voiceStatus = { ready: false, reason: 'no-key', sttKeySet: false, textKeySet: false, onboarded: true };
    const spy = vi.spyOn(navigator.mediaDevices, 'getUserMedia');
    await voice.refreshVoiceStatus();
    await voice.warmMicrophone();
    expect(spy).toHaveBeenCalledTimes(1);
  });

  it('a stored sttStreaming: false no longer stops streaming (R-46)', async () => {
    const store = await import('../../src/core/store.js');
    store.setState({
      config: {
        ai: { sttProvider: 'soniox' },
        voice: { sttStreaming: false },
      },
    });

    voice.initVoice({});
    await voice.startRecording();

    expect(invoked.some((c) => c.cmd === 'stt_stream_start')).toBe(true);
    voice.stopRecording();
  });

  it('surfaces error directly when soniox stream fails to start (no sync fallback)', async () => {
    window.__TAURI__.core.invoke = async (cmd, args) => {
      invoked.push({ cmd, args });
      if (cmd === 'voice_status') return voiceStatus;
      if (cmd === 'get_config') return {};
      if (cmd === 'stt_stream_start') {
        throw new Error('Connection failed');
      }
      return null;
    };

    let reportedError = null;
    voice.initVoice({
      onError: (err) => { reportedError = err; },
    });

    // F16-M5: the take starts optimistically (recorder live, audio armed);
    // the connect failure surfaces asynchronously through onError, exactly
    // like a mid-take failure.
    expect(await voice.startRecording()).toBe('started');
    await new Promise((r) => setTimeout(r, 20));
    expect(reportedError).toBeDefined();
    expect(reportedError.message).toContain('Connection failed');
    expect(voice.isRecordingNow()).toBe(false);

    // The failed take must never reach the sync upload route (Soniox has
    // none — it would 404 by design).
    voice.stopRecording();
    await new Promise((r) => setTimeout(r, 20));
    expect(invoked.some((c) => c.cmd === 'transcribe')).toBe(false);
  });

  it('never falls back to sync when the stop lands during the handshake', async () => {
    let resolveStart;
    window.__TAURI__.core.invoke = async (cmd, args) => {
      invoked.push({ cmd, args });
      if (cmd === 'voice_status') return voiceStatus;
      if (cmd === 'get_config') return {};
      if (cmd === 'stt_stream_start') {
        return new Promise((res) => { resolveStart = () => res(1); });
      }
      if (cmd === 'stt_stream_cancel') return null;
      return null;
    };

    const errors = [];
    voice.initVoice({ onError: (e) => { errors.push(e); } });

    const starting = voice.startRecording();
    await new Promise((r) => setTimeout(r, 0)); // recorder up, handshake pending
    expect(voice.stopRecording()).toBe('aborted');
    resolveStart();
    const startOutcome = await starting;
    await new Promise((r) => setTimeout(r, 20)); // let onstop settle

    expect(invoked.some((c) => c.cmd === 'transcribe')).toBe(false);
    expect(invoked.some((c) => c.cmd === 'stt_stream_cancel')).toBe(true);
    // F16-02/F16-03 contract: a deliberate stop during the handshake is
    // silent — no error badge (the old spurious 'streaming failed' badge
    // after a deliberate stop was F16-03), no sync fallback (F5-08). The
    // stop below lands within TAP_MS of the recorder start, so it pins the
    // GRAZE arm of the contract; a real hold is pinned by the test after
    // this one.
    expect(errors).toHaveLength(0);
    // And the aborted start reports its outcome honestly (F16-M5/D2: the
    // optimistic contract — the connect no longer gates the return value, so
    // the superseded attempt reports 'started'; the abort itself stays silent
    // and its own session is cancelled above).
    expect(startOutcome).toBe('started');
    expect(recorders[0].state).toBe('inactive');
  });

  it('a hold that outlasts the handshake finishes the take instead of vanishing', async () => {
    let resolveStart;
    window.__TAURI__.core.invoke = async (cmd, args) => {
      invoked.push({ cmd, args });
      if (cmd === 'voice_status') return voiceStatus;
      if (cmd === 'get_config') return {};
      if (cmd === 'stt_stream_start') {
        return new Promise((res) => { resolveStart = () => res(1); });
      }
      if (cmd === 'stt_stream_finish') {
        return { transcript: 'buffered speech survives', processed: '' };
      }
      if (cmd === 'stt_stream_cancel') return null;
      return null;
    };

    const errors = [];
    let transcribed = null;
    voice.initVoice({
      onError: (e) => { errors.push(e); },
      onTranscribed: (res) => { transcribed = res; },
    });

    const starting = voice.startRecording();
    await new Promise((r) => setTimeout(r, 0)); // recorder up, handshake pending
    // The user has been holding and speaking past the graze window while the
    // handshake is still pending.
    const realNow = Date.now();
    const nowSpy = vi.spyOn(Date, 'now').mockImplementation(() => realNow + 600);
    const stopOutcome = voice.stopRecording();
    nowSpy.mockRestore();
    expect(stopOutcome).toBe('stopped');

    resolveStart();
    await starting;
    await new Promise((r) => setTimeout(r, 20));

    const finishCall = invoked.find((c) => c.cmd === 'stt_stream_finish');
    expect(finishCall).toBeDefined();
    expect(transcribed?.transcript).toBe('buffered speech survives');
    expect(invoked.some((c) => c.cmd === 'stt_stream_cancel')).toBe(false);
    expect(errors).toHaveLength(0);
    expect(recorders[0].state).toBe('inactive');
  });

  it('a handshake that fails after the stop of a real hold surfaces its error', async () => {
    let rejectStart;
    window.__TAURI__.core.invoke = async (cmd, args) => {
      invoked.push({ cmd, args });
      if (cmd === 'voice_status') return voiceStatus;
      if (cmd === 'get_config') return {};
      if (cmd === 'stt_stream_start') {
        return new Promise((_res, rej) => { rejectStart = () => rej(new Error('connect refused')); });
      }
      if (cmd === 'stt_stream_cancel') return null;
      return null;
    };

    const errors = [];
    voice.initVoice({ onError: (e) => { errors.push(e); } });

    const starting = voice.startRecording();
    await new Promise((r) => setTimeout(r, 0)); // recorder up, handshake pending
    const realNow = Date.now();
    const nowSpy = vi.spyOn(Date, 'now').mockImplementation(() => realNow + 600);
    expect(voice.stopRecording()).toBe('stopped');
    nowSpy.mockRestore();

    rejectStart();
    await starting;
    await new Promise((r) => setTimeout(r, 20));

    // The take is dead, never silent. The handshake's own catch surfaces the
    // error and the stopped take's streaming branch re-asserts it (idempotent
    // badge paint) — both carry the provider's reason.
    expect(errors.length).toBeGreaterThanOrEqual(1);
    // M10: with no session there is nothing to finish; a finish with a null
    // id used to add a raw IPC type error on top of the real one.
    expect(invoked.some((c) => c.cmd === 'stt_stream_finish')).toBe(false);
    for (const e of errors) expect(e.message).toContain('connect refused');
  });

  it('a superseded handshake never stops the next take recorder', async () => {
    // Take A's handshake is in flight; the user cancels A and starts B before
    // it lands. A's cleanup used to stop and null the SHARED recorder -- which
    // by then belonged to B -- so B died silently (fifth-pass F5-06).
    const starters = [];
    window.__TAURI__.core.invoke = async (cmd, args) => {
      invoked.push({ cmd, args });
      if (cmd === 'voice_status') return voiceStatus;
      if (cmd === 'get_config') return {};
      if (cmd === 'stt_stream_start') {
        return new Promise((res) => { starters.push(() => res(null)); });
      }
      if (cmd === 'stt_stream_cancel') return null;
      return null;
    };

    const errors = [];
    voice.initVoice({ onError: (e) => { errors.push(e); } });

    const takeA = voice.startRecording();
    await new Promise((r) => setTimeout(r, 0)); // A's recorder up, handshake pending
    await voice.cancelTake(); // A is cancelled; the slot is free for B
    voice.startRecording(); // B -- not awaited: its handshake stays pending on purpose
    await new Promise((r) => setTimeout(r, 0)); // B's recorder up

    expect(recorders).toHaveLength(2);
    expect(starters).toHaveLength(2);

    starters[0](); // A's handshake resolves late
    await takeA;
    await new Promise((r) => setTimeout(r, 20)); // let A's cleanup settle

    expect(recorders[1].state).toBe('recording');
    expect(errors).toHaveLength(0);
    // F16-M5 (plan D3): A's late stale cleanup must not null B's PENDING
    // handshake slot — the compare-and-clear guard exists for exactly this
    // interleaving. If it cleared B's slot, this stop would finish a take
    // whose session id is still null (a 'stream finish' against no session)
    // instead of aborting B's still-connecting take.
    expect(voice.stopRecording()).toBe('aborted');
  });

  it('routes a soniox take off voice_status truth even when the config store is empty', async () => {
    // The field failure: a boot-time IPC miss left the store without ai.*,
    // streaming never started, both sync-guards read undefined, and the take
    // hit invoke('transcribe') — which refused it with the streaming-only
    // error. Provider routing must come from voice_status (backend truth),
    // never from the store.
    const store = await import('../../src/core/store.js');
    store.setState({ config: {} }); // EMPTY store — the broken boot state
    voiceStatus = {
      ready: true, reason: '', sttKeySet: true, textKeySet: true, onboarded: true,
      sttProvider: 'soniox', sttStreaming: true,
    };
    window.__TAURI__.core.invoke = async (cmd, args) => {
      invoked.push({ cmd, args });
      if (cmd === 'voice_status') return voiceStatus;
      if (cmd === 'get_config') return {};
      if (cmd === 'stt_stream_start') return 1; // the backend returns a u64 session id
      if (cmd === 'stt_stream_finish') {
        throw new Error('Streaming error from Soniox (overloaded).');
      }
      if (cmd === 'stt_stream_cancel') return null;
      return null;
    };

    const errors = [];
    voice.initVoice({ onError: (e) => { errors.push(e); } });
    await voice.refreshVoiceStatus(); // seeds the backend-truth status

    await voice.startRecording();
    expect(invoked.some((c) => c.cmd === 'stt_stream_start')).toBe(true);

    // F16-M5 (plan D6): let the background connect claim its session before
    // the stop, as the pre-F16-M5 contract guaranteed implicitly.
    await new Promise((r) => setTimeout(r, 0));
    voice.stopRecording();
    await new Promise((r) => setTimeout(r, 20));

    // Never the sync route; the stream error surfaces honestly.
    expect(invoked.some((c) => c.cmd === 'transcribe')).toBe(false);
    expect(errors).toHaveLength(1);
    expect(errors[0].message).toContain('Streaming error from Soniox');
  });

  it('a stop landing while the stream tap binds cannot orphan the recorder', async () => {
    // Field F11-01: the first take's cold createStreamTap (addModule) can take
    // seconds; the auto-stop (or a manual stop) landing inside that window
    // bumped the generation, the post-tap stale check returned 'stale' with NO
    // cleanup, and the recorder was orphaned — still "recording", onstop never
    // fired — so every later press was swallowed until the app restarted.
    let resolveTap;
    const tapPromise = new Promise((res) => { resolveTap = () => res({}); });
    const fakeEngine = { createStreamTap: () => tapPromise };

    voice.initVoice({
      getAudioEngine: () => fakeEngine,
      onError: () => {},
    });

    const starting = voice.startRecording();
    await new Promise((r) => setTimeout(r, 0)); // recorder up, tap still pending
    expect(recorders).toHaveLength(1);

    // A stop now lands while startingCount is still 1 → 'aborted'.
    expect(voice.stopRecording()).toBe('aborted');
    resolveTap();
    await starting;
    await new Promise((r) => setTimeout(r, 20)); // let cleanup + onstop settle

    // The recorder was stopped, not orphaned; the backend session was freed.
    expect(recorders[0].state).toBe('inactive');
    expect(voice.isRecordingNow()).toBe(false);
    expect(invoked.some((c) => c.cmd === 'stt_stream_cancel')).toBe(true);

    // No brick: the very next take creates a fresh recorder and stream.
    await voice.startRecording();
    expect(recorders).toHaveLength(2);
    expect(recorders[1].state).toBe('recording');
    expect(voice.isRecordingNow()).toBe(true);
    voice.stopRecording();
  });

  it('a mid-take store change cannot flip a soniox take into the sync route', async () => {
    const store = await import('../../src/core/store.js');
    voiceStatus = {
      ready: true, reason: '', sttKeySet: true, textKeySet: true, onboarded: true,
      sttProvider: 'soniox', sttStreaming: true,
    };
    window.__TAURI__.core.invoke = async (cmd, args) => {
      invoked.push({ cmd, args });
      if (cmd === 'voice_status') return voiceStatus;
      if (cmd === 'get_config') return {};
      if (cmd === 'stt_stream_start') return 1; // the backend returns a u64 session id
      if (cmd === 'stt_stream_finish') {
        throw new Error('Soniox WebSocket closed unexpectedly.');
      }
      return null;
    };

    const errors = [];
    voice.initVoice({ onError: (e) => { errors.push(e); } });
    await voice.refreshVoiceStatus();
    store.setState({ config: { ai: { sttProvider: 'soniox' }, voice: { sttStreaming: true } } });

    await voice.startRecording();
    // F16-M5 (plan D6): the optimistic start returns before the connect has
    // claimed its session; let that claim land first.
    await new Promise((r) => setTimeout(r, 0));
    // The store is swapped mid-take (stale broadcast, partial heal) — routing
    // was captured at the take from voice_status and must not follow the store.
    store.setState({ config: { ai: { sttProvider: 'groq' } } });

    voice.stopRecording();
    await new Promise((r) => setTimeout(r, 20));

    expect(invoked.some((c) => c.cmd === 'transcribe')).toBe(false);
    expect(errors).toHaveLength(1);
  });

  it('routes any streaming provider according to voice_status.sttStreaming without hardcoded soniox checks', async () => {
    const store = await import('../../src/core/store.js');
    store.setState({ config: {} });
    voiceStatus = {
      ready: true, reason: '', sttKeySet: true, textKeySet: true, onboarded: true,
      sttProvider: 'custom-streaming', sttStreaming: true,
    };
    window.__TAURI__.core.invoke = async (cmd, args) => {
      invoked.push({ cmd, args });
      if (cmd === 'voice_status') return voiceStatus;
      if (cmd === 'get_config') return {};
      if (cmd === 'stt_stream_start') return 1; // the backend returns a u64 session id
      if (cmd === 'stt_stream_finish') return { transcript: 'custom stream text', processed: '' };
      return null;
    };

    let result = null;
    voice.initVoice({ onTranscribed: (res) => { result = res; } });
    await voice.refreshVoiceStatus();

    await voice.startRecording();
    expect(invoked.some((c) => c.cmd === 'stt_stream_start')).toBe(true);

    // F16-M5 (plan D6): let the background connect claim its session first.
    await new Promise((r) => setTimeout(r, 0));
    voice.stopRecording();
    await new Promise((r) => setTimeout(r, 20));

    expect(invoked.some((c) => c.cmd === 'transcribe')).toBe(false);
    expect(invoked.some((c) => c.cmd === 'stt_stream_finish')).toBe(true);
    expect(result?.transcript).toBe('custom stream text');
  });

  it('voice.js contains no hardcoded provider strings for streaming routing', async () => {
    const { voiceSource } = await import('./voice-source.js');
    const voiceSrc = voiceSource();
    expect(voiceSrc).not.toContain("'soniox'");
    expect(voiceSrc).not.toContain('"soniox"');
  });

  it('surfaces a streaming-only error instead of sync when the stream never armed', async () => {
    const store = await import('../../src/core/store.js');
    store.setState({
      config: {
        ai: { sttProvider: 'soniox' },
        voice: { defaultMode: 'raw', defaultLang: 'en' },
      },
    });

    // The take starts as an upload take, then the backend switches to a
    // streaming provider before it stops: the stream was never armed.
    voiceStatus = { ...voiceStatus, sttStreaming: false };
    await voice.refreshVoiceStatus();
    const errors = [];
    voice.initVoice({ onError: (e) => { errors.push(e); } });
    await voice.startRecording();
    voiceStatus = { ...voiceStatus, sttStreaming: true };
    await voice.refreshVoiceStatus();
    voice.stopRecording();
    await new Promise((r) => setTimeout(r, 20));

    expect(invoked.some((c) => c.cmd === 'transcribe')).toBe(false);
    expect(errors).toHaveLength(1);
    expect(errors[0].message).toContain('nothing was transcribed');
  });

  it('forwards partial transcription events to handlers.onPartial', async () => {
    let partialText = '';
    voice.initVoice({
      onPartial: (txt) => { partialText = txt; },
    });

    await voice.startRecording();
    expect(listeners['tamtama://stt-partial']).toBeDefined();

    listeners['tamtama://stt-partial']({ payload: { text: 'live partial preview' } });
    expect(partialText).toBe('live partial preview');

    voice.stopRecording();
  });

  it('sends the trailing partial batch to the stream before finishing', async () => {
    // Arrange: start a streaming take, push 3 frames through the tap (fewer than
    // the batcher's 6-frame flush threshold), then stop. The batch should be
    // flushed before streamActive is cleared so the final bytes reach sttStreamChunk.
    const chunkCalls = [];
    window.__TAURI__.core.invoke = async (cmd, args) => {
      if (cmd === 'stt_stream_chunk') {
        chunkCalls.push(args.audio);
      }
      if (cmd === 'voice_status') return voiceStatus;
      if (cmd === 'get_config') return {};
      if (cmd === 'stt_stream_start') return 1; // the backend returns a u64 session id
      if (cmd === 'stt_stream_finish') return { transcript: 'test', processed: '' };
      if (cmd === 'stt_stream_cancel') return null;
      return null;
    };

    let tapCallback = null;
    const fakeEngine = {
      createStreamTap: async (cb) => {
        // Capture the tap callback to push frames manually. (The old
        // `voice._tapCallback = cb` wrote to a frozen ESM namespace and
        // threw, so the tap was never bound and the test tested nothing.)
        tapCallback = cb;
        return {};
      },
    };

    voice.initVoice({ getAudioEngine: () => fakeEngine });
    await voice.startRecording();
    await new Promise((r) => setTimeout(r, 0));

    // Push 3 frames (below the 6-frame flush threshold). Int16Array, the type
    // the worklet posts and the batcher assumes (2 bytes/sample): Float32
    // frames overflow its output buffer and throw, which the flush swallows.
    const frame = new Int16Array(160).fill(1000);
    for (let i = 0; i < 3; i += 1) {
      tapCallback?.(frame);
    }

    // Stop the take
    voice.stopRecording();
    await new Promise((r) => setTimeout(r, 50));

    // Assert: sttStreamChunk was called with the trailing frames' bytes
    // (the flush must have delivered them before streamActive went false)
    expect(chunkCalls.length).toBeGreaterThan(0);
    // On the parent commit the flush is a no-op (streamActive already false),
    // so sttStreamChunk never receives those bytes and this test FAILS.
  });

  it('a pending finish does not wipe the next take\'s session id (F16-M2)', async () => {
    let startCount = 0;
    let resolveFirstFinish;
    const finishes = [];
    window.__TAURI__.core.invoke = async (cmd, args) => {
      invoked.push({ cmd, args });
      if (cmd === 'voice_status') return voiceStatus;
      if (cmd === 'get_config') return {};
      if (cmd === 'stt_stream_start') { startCount += 1; return startCount; }
      if (cmd === 'stt_stream_chunk') return null;
      if (cmd === 'stt_stream_cancel') return null;
      if (cmd === 'stt_stream_finish') {
        finishes.push(args);
        if (finishes.length === 1) {
          return new Promise((res) => {
            resolveFirstFinish = () => res({ transcript: 'A', processed: '' });
          });
        }
        return { transcript: 'B', processed: '' };
      }
      return null;
    };

    voice.initVoice({ onTranscribed: () => {} });

    // Take A: started and stopped; its finish hangs pending.
    await voice.startRecording();
    // F16-M5 (plan D6): the session is claimed one microtask after the
    // optimistic return; the stop must not land inside that window.
    await new Promise((r) => setTimeout(r, 0));
    voice.stopRecording();
    await new Promise((r) => setTimeout(r, 0));
    expect(finishes).toHaveLength(1);
    expect(finishes[0].sessionId).toBe(1);

    // Take B starts while A's finish is pending (isTakeInProgress() is false
    // during A's processing) and claims the session slot with id 2.
    expect(await voice.startRecording()).toBe('started');

    // A's finish lands: its finally must NOT null B's live session id.
    resolveFirstFinish();
    await new Promise((r) => setTimeout(r, 10));

    // Take B stops: its finish must carry B's own session id, not null.
    voice.stopRecording();
    await new Promise((r) => setTimeout(r, 10));
    expect(finishes).toHaveLength(2);
    expect(finishes[1].sessionId).toBe(2);
  });

  it('a late-resolving superseded start cannot clobber the next take\'s session id (F16-M3, F16-M2-05)', async () => {
    const starters = [];
    let startCount = 0;
    const finishes = [];
    window.__TAURI__.core.invoke = async (cmd, args) => {
      invoked.push({ cmd, args });
      if (cmd === 'voice_status') return voiceStatus;
      if (cmd === 'get_config') return {};
      if (cmd === 'stt_stream_start') {
        startCount += 1;
        const id = startCount;
        if (id === 1) return new Promise((res) => { starters.push(() => res(id)); });
        return id;
      }
      if (cmd === 'stt_stream_chunk') return null;
      if (cmd === 'stt_stream_cancel') return null;
      if (cmd === 'stt_stream_finish') {
        finishes.push(args);
        return { transcript: 'B', processed: '' };
      }
      return null;
    };

    voice.initVoice({ onTranscribed: () => {} });

    // Take A: its start hangs pending. cancelTake frees the recorder slot
    // immediately, letting B start while A's start is still resolving.
    const takeA = voice.startRecording();
    await new Promise((r) => setTimeout(r, 0));
    await voice.cancelTake();
    expect(await voice.startRecording()).toBe('started'); // B claims the slot (id 2)

    // A's start resolves late. On the parent, A's assignment clobbers B's id
    // and the stale branch then nulls the slot; B's finish sends null.
    starters[0]();
    await takeA;
    await new Promise((r) => setTimeout(r, 10));

    voice.stopRecording(); // stop B
    await new Promise((r) => setTimeout(r, 10));
    expect(finishes).toHaveLength(1);
    expect(finishes[0].sessionId).toBe(2);
  });

  it('a late stale cleanup cannot null the next take\'s stream batcher (F16-M3)', async () => {
    const chunkCalls = [];
    let startCount = 0;
    let tapCount = 0;
    let resolveFirstTap;
    const taps = [];
    window.__TAURI__.core.invoke = async (cmd, args) => {
      invoked.push({ cmd, args });
      if (cmd === 'voice_status') return voiceStatus;
      if (cmd === 'get_config') return {};
      if (cmd === 'stt_stream_start') { startCount += 1; return startCount; }
      if (cmd === 'stt_stream_chunk') { chunkCalls.push(args.audio); return null; }
      if (cmd === 'stt_stream_cancel') return null;
      if (cmd === 'stt_stream_finish') return { transcript: 'B', processed: '' };
      return null;
    };
    const engine = {
      createStreamTap: async (cb) => {
        tapCount += 1;
        taps.push(cb);
        // A's tap hangs; every later tap binds immediately.
        if (tapCount === 1) return new Promise((res) => { resolveFirstTap = () => res({}); });
        return {};
      },
    };

    voice.initVoice({ getAudioEngine: () => engine, onTranscribed: () => {} });

    // A resolves its start but hangs binding the tap; cancel frees the
    // recorder; B starts, binds its own tap and goes live.
    const takeA = voice.startRecording();
    await new Promise((r) => setTimeout(r, 0));
    await voice.cancelTake();
    expect(await voice.startRecording()).toBe('started');

    const frame = new Int16Array(160).fill(1000);
    // 6 frames reaches the batcher's flush threshold (stream-tap.js: 6 frames
    // or 150 ms), so the first batch is provably delivered before A's cleanup.
    for (let i = 0; i < 6; i += 1) taps[1]?.(frame);
    await new Promise((r) => setTimeout(r, 0));
    const before = chunkCalls.length;
    expect(before).toBeGreaterThan(0);

    // A's tap lands -> A's stale cleanup. On the parent it nulls B's batcher
    // unconditionally; B's frames then never reach sttStreamChunk.
    resolveFirstTap();
    await takeA;
    await new Promise((r) => setTimeout(r, 10));

    for (let i = 0; i < 6; i += 1) taps[1]?.(frame);
    await new Promise((r) => setTimeout(r, 0));
    expect(chunkCalls.length).toBeGreaterThan(before);
  });

  it('a late-failing superseded start cannot disarm the next armed take (F16-M3)', async () => {
    let startCount = 0;
    let rejectFirst;
    const finishes = [];
    const errors = [];
    window.__TAURI__.core.invoke = async (cmd, args) => {
      invoked.push({ cmd, args });
      if (cmd === 'voice_status') return voiceStatus;
      if (cmd === 'get_config') return {};
      if (cmd === 'stt_stream_start') {
        startCount += 1;
        if (startCount === 1) {
          return new Promise((_res, rej) => { rejectFirst = () => rej(new Error('late boom')); });
        }
        return startCount;
      }
      if (cmd === 'stt_stream_chunk') return null;
      if (cmd === 'stt_stream_cancel') return null;
      if (cmd === 'stt_stream_finish') {
        finishes.push(args);
        return { transcript: 'B', processed: '' };
      }
      return null;
    };

    voice.initVoice({ onError: (e) => { errors.push(e); }, onTranscribed: () => {} });

    // A's start will FAIL late; B arms fully in the meantime.
    const takeA = voice.startRecording();
    await new Promise((r) => setTimeout(r, 0));
    await voice.cancelTake();
    expect(await voice.startRecording()).toBe('started');

    rejectFirst();
    // F16-M5: the take starts optimistically, so A resolves 'started' even
    // though its connect fails; the failure belongs to a superseded take
    // and must stay completely silent (M3's generation-gated catch).
    expect(await takeA).toBe('started');
    await new Promise((r) => setTimeout(r, 10));

    // B must be unaffected: its stop finishes its own session.
    voice.stopRecording();
    await new Promise((r) => setTimeout(r, 10));
    expect(finishes).toHaveLength(1);
    expect(finishes[0].sessionId).toBe(2);
    expect(errors).toHaveLength(0); // B never sees A's 'late boom'
  });

  it('the take is live before the stream handshake completes (F16-M5)', async () => {
    let resolveStart;
    window.__TAURI__.core.invoke = async (cmd, args) => {
      invoked.push({ cmd, args });
      if (cmd === 'voice_status') return voiceStatus;
      if (cmd === 'get_config') return {};
      if (cmd === 'stt_stream_start') {
        return new Promise((res) => { resolveStart = () => res(1); });
      }
      if (cmd === 'stt_stream_chunk') return null;
      if (cmd === 'stt_stream_cancel') return null;
      if (cmd === 'stt_stream_finish') return { transcript: 'ok', processed: '' };
      return null;
    };
    voice.initVoice({ onTranscribed: () => {} });

    // Parent: startRecording awaited the handshake and never resolved here.
    const outcome = await Promise.race([
      voice.startRecording(),
      new Promise((r) => setTimeout(() => r('STILL-STARTING'), 100)),
    ]);
    expect(outcome).toBe('started');
    expect(resolveStart).toBeInstanceOf(Function); // the connect is genuinely still pending

    resolveStart();
    await new Promise((r) => setTimeout(r, 10));
  });

  it('audio frames reach the stream during the connect window (F16-M5)', async () => {
    let resolveStart;
    const chunkCalls = [];
    window.__TAURI__.core.invoke = async (cmd, args) => {
      invoked.push({ cmd, args });
      if (cmd === 'voice_status') return voiceStatus;
      if (cmd === 'get_config') return {};
      if (cmd === 'stt_stream_start') {
        return new Promise((res) => { resolveStart = () => res(1); });
      }
      if (cmd === 'stt_stream_chunk') { chunkCalls.push(args.audio); return null; }
      if (cmd === 'stt_stream_cancel') return null;
      return null;
    };
    let tapCallback = null;
    const engine = { createStreamTap: async (cb) => { tapCallback = cb; return {}; } };
    voice.initVoice({ getAudioEngine: () => engine, onTranscribed: () => {} });

    // Not awaited: on the parent, startRecording stays pending on the
    // handshake and the tap is never bound -- tapCallback stays null.
    const started = voice.startRecording();
    await new Promise((r) => setTimeout(r, 20));

    const frame = new Int16Array(160).fill(1000);
    for (let i = 0; i < 6; i += 1) tapCallback?.(frame); // 6 frames = one batch
    await new Promise((r) => setTimeout(r, 20));

    // Still connecting — yet the batch must already be at the backend's
    // connect-window buffer.
    expect(chunkCalls.length).toBeGreaterThan(0);
    expect(resolveStart).toBeInstanceOf(Function);

    resolveStart();
    await started;
  });

  it('a quick second press while still connecting aborts silently (F16-M5 guard)', async () => {
    let resolveStart;
    window.__TAURI__.core.invoke = async (cmd, args) => {
      invoked.push({ cmd, args });
      if (cmd === 'voice_status') return voiceStatus;
      if (cmd === 'get_config') return {};
      if (cmd === 'stt_stream_start') {
        return new Promise((res) => { resolveStart = () => res(1); });
      }
      if (cmd === 'stt_stream_chunk') return null;
      if (cmd === 'stt_stream_cancel') return null;
      return null;
    };
    voice.initVoice({ onTranscribed: () => {} });

    const started = voice.startRecording();
    await new Promise((r) => setTimeout(r, 10));
    expect(voice.stopRecording()).toBe('aborted'); // never finishes a sub-second take
    resolveStart();
    // F16-M5 (plan D2): the take reports optimistically — the connect no
    // longer gates startRecording's outcome — while the abort stays silent
    // and the superseded attempt frees its own backend session.
    expect(await started).toBe('started');
    await new Promise((r) => setTimeout(r, 10));
    expect(invoked.some((c) => c.cmd === 'stt_stream_cancel')).toBe(true);
  });
});

describe('dead-stream breaker ends the take', () => {
  let tapCallback;

  async function startDeadStreamTake({ onStreamDied, onError, onTranscribed, finishHandler }) {
    window.__TAURI__.core.invoke = async (cmd, args) => {
      invoked.push({ cmd, args });
      if (cmd === 'voice_status') return voiceStatus;
      if (cmd === 'get_config') return {};
      if (cmd === 'stt_stream_start') return 41;
      if (cmd === 'stt_stream_chunk') throw new Error('Stream task has stopped.');
      if (cmd === 'stt_stream_cancel') return null;
      if (cmd === 'stt_stream_finish') {
        if (finishHandler) return finishHandler();
        return { transcript: 'salvaged', processed: '' };
      }
      return null;
    };
    const engine = { createStreamTap: async (cb) => { tapCallback = cb; return {}; } };
    voice.initVoice({ getAudioEngine: () => engine, onStreamDied, onError, onTranscribed });
    await voice.startRecording();
    await new Promise((r) => setTimeout(r, 10));
  }

  async function pushFiveFailingBatches() {
    const frame = new Int16Array(160).fill(1000);
    for (let batch = 0; batch < 5; batch += 1) {
      for (let i = 0; i < 6; i += 1) tapCallback?.(frame);
      await new Promise((r) => setTimeout(r, 20));
    }
    await new Promise((r) => setTimeout(r, 20));
  }

  it('hands the take to onStreamDied instead of badging over a hot mic', async () => {
    let died = 0;
    let errors = 0;
    await startDeadStreamTake({ onStreamDied: () => { died += 1; }, onError: () => { errors += 1; } });
    await pushFiveFailingBatches();

    expect(died).toBe(1);
    expect(errors).toBe(0);
    expect(invoked.some((c) => c.cmd === 'stt_stream_cancel')).toBe(false);

    // The widget's handler stops the take; the finish path (backend salvage,
    // A-028) then delivers instead of hanging on the wedged loop.
    voice.stopRecording();
    await new Promise((r) => setTimeout(r, 20));
    expect(invoked.some((c) => c.cmd === 'stt_stream_finish')).toBe(true);
  });

  it('logs why the stream died, so the end of the take is in the log', async () => {
    await startDeadStreamTake({ onStreamDied: () => {}, onError: () => {} });
    await pushFiveFailingBatches();

    const lines = invoked.filter((c) => c.cmd === 'debug_log').map((c) => c.args.line);
    expect(lines).toContain('deliver=stream-died reason=chunks');
  });

  it('without a handler it tears the take down by hand', async () => {
    let errors = [];
    await startDeadStreamTake({ onError: (e) => errors.push(e) });
    await pushFiveFailingBatches();

    expect(errors.length).toBe(1);
    expect(errors[0].message).toContain('stopped accepting audio');
    expect(invoked.some((c) => c.cmd === 'stt_stream_cancel')).toBe(true);
    expect(voice.isRecordingNow()).toBe(false);
  });

  it('fires exactly once while the salvage finish is still running', async () => {
    let resolveFinish;
    const finishHandler = () => new Promise((res) => {
      resolveFinish = () => res({ transcript: 'salvaged', processed: '' });
    });
    let died = 0;
    let transcribed = null;
    await startDeadStreamTake({
      onStreamDied: () => { died += 1; voice.stopRecording(); },
      onError: () => {},
      onTranscribed: (r) => { transcribed = r; },
      finishHandler,
    });
    await pushFiveFailingBatches();

    voice.stopRecording();
    await new Promise((r) => setTimeout(r, 10));
    // The wedged finish is pending; more chunks keep failing — the breaker
    // must not re-fire and cancel the salvage in flight.
    const frame = new Int16Array(160).fill(1000);
    for (let round = 0; round < 3; round += 1) {
      for (let i = 0; i < 6; i += 1) tapCallback?.(frame);
      await new Promise((r) => setTimeout(r, 20));
    }
    expect(died).toBe(1);
    expect(invoked.some((c) => c.cmd === 'stt_stream_cancel')).toBe(false);

    resolveFinish();
    await new Promise((r) => setTimeout(r, 20));
    expect(transcribed?.text).toBe('salvaged');
  });

  it('an engine failure is reported as a start failure, not a mic denial', async () => {
    let reported = null;
    window.__TAURI__.core.invoke = async (cmd, args) => {
      invoked.push({ cmd, args });
      if (cmd === 'voice_status') return voiceStatus;
      if (cmd === 'get_config') return {};
      return null;
    };
    globalThis.MediaRecorder = class {
      constructor() { throw new Error('worklet blew up'); }
    };
    const engine = { createStreamTap: async () => ({}) };
    voice.initVoice({
      getAudioEngine: () => engine,
      onError: (e) => { reported = e; },
      onTranscribed: () => {},
    });

    await voice.startRecording();
    await new Promise((r) => setTimeout(r, 10));

    expect(reported).toBeTruthy();
    expect(reported.message).toContain('Could not start recording');
    expect(reported.message).not.toContain('microphone');
    expect(voice.isRecordingNow()).toBe(false);
  });
});
