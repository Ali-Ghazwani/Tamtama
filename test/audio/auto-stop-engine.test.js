import { describe, it, expect, beforeEach, vi } from 'vitest';
import { readFileSync } from 'node:fs';
import { voiceSource } from '../voice/voice-source.js';
import { widgetFile } from '../widget/widget-source.js';
import {
  createAutoStopEngine,
  FRAME_SAMPLES,
} from '../../src/audio/auto-stop.js';

// Fakes standing in for the WebAudio surface the engine owns. Counting
// instances is the point: the regression these tests pin is that consecutive
// takes never construct a second AudioContext (Chromium delivers a
// getUserMedia stream only to the first binding context, and contexts created
// after that one closed receive silence).
class FakeAudioContext {
  constructor() {
    FakeAudioContext.instances.push(this);
    this.state = 'running';
    this.addModuleCalls = 0;
    this.audioWorklet = {
      addModule: async () => {
        this.addModuleCalls += 1;
      },
    };
    this.destination = {};
    this.resumeCalls = 0;
    this.closeCalls = 0;
  }
  createMediaStreamSource(stream) {
    const source = {
      stream,
      connectedTo: [],
      disconnect() {
        this.connectedTo = [];
      },
      connect(node) {
        this.connectedTo.push(node);
      },
    };
    FakeAudioContext.sources.push(source);
    return source;
  }
  createAnalyser() {
    return {
      fftSize: 0,
      connectedTo: [],
      connect(node) {
        this.connectedTo.push(node);
      },
    };
  }
  async resume() {
    this.resumeCalls += 1;
  }
  close() {
    this.closeCalls += 1;
  }
}
FakeAudioContext.instances = [];
FakeAudioContext.sources = [];

// Real MessagePort semantics: messages posted while no handler is set are
// buffered, and assigning onmessage starts the port and flushes the whole
// backlog in order. This is the mechanism behind the field boot incident --
// the prewarmed tap node buffered every idle frame since boot, and the first
// take's bind flushed it all as one burst.
function makeQueuingPort() {
  let handler = null;
  const queue = [];
  return {
    get onmessage() {
      return handler;
    },
    set onmessage(fn) {
      handler = fn;
      if (fn) {
        const backlog = queue.splice(0);
        for (const data of backlog) fn({ data });
      }
    },
    postMessage(data) {
      if (handler) handler({ data });
      else queue.push(data);
    },
  };
}

class FakeAudioWorkletNode {
  constructor(ctx, name) {
    FakeAudioWorkletNode.instances.push(this);
    this.context = ctx;
    this.name = name;
    this.port = makeQueuingPort();
    this.connectedTo = [];
  }
  connect(node) {
    this.connectedTo.push(node);
  }
  disconnect() {
    this.connectedTo = [];
  }
}
FakeAudioWorkletNode.instances = [];

beforeEach(() => {
  FakeAudioContext.instances = [];
  FakeAudioContext.sources = [];
  FakeAudioWorkletNode.instances = [];
  globalThis.window = globalThis.window || {};
  window.AudioContext = FakeAudioContext;
  window.AudioWorkletNode = FakeAudioWorkletNode;
});

/** A 512-sample Int16 frame at a constant RMS level. */
function frameAt(level) {
  const f = new Int16Array(FRAME_SAMPLES);
  const v = Math.max(-32768, Math.min(32767, Math.round(level * 32767)));
  f.fill(v);
  return f;
}

// Realistic speech envelope (see auto-stop-gate.test.js): three voiced frames
// + one syllable dip per four.
const SPEECH_PATTERN = [0.35, 0.3, 0.05, 0.32];

function makeEngineHarness() {
  const onTrigger = vi.fn();
  const onDebug = vi.fn();
  const stream = { id: 'stream-1' };
  return { onTrigger, onDebug, stream };
}

function port() {
  return FakeAudioWorkletNode.instances[0].port;
}

function feed(level) {
  port().onmessage({ data: { frame: frameAt(level) } });
}

function say(frames) {
  for (let i = 0; i < frames; i++) feed(SPEECH_PATTERN[i % 4]);
}

describe('auto-stop engine lifecycle', () => {
  it('one AudioContext across takes: created once, never closed, resumed on every arm', async () => {
    const { onTrigger, onDebug, stream } = makeEngineHarness();
    const engine = await createAutoStopEngine({ onTrigger, onDebug });
    engine.setStream(stream);

    // Take 1: arm, speech, silence -> fires.
    await engine.arm(3200);
    say(40);
    for (let i = 0; i < 99; i++) feed(0.0);
    feed(0.0); // 100th quiet frame = 3200 ms exactly
    expect(onTrigger).toHaveBeenCalledTimes(1);

    // Take 2 on the SAME engine: disarm, arm with different seconds, fire again.
    engine.disarm('processing');
    await engine.arm(5000);
    say(40);
    for (let i = 0; i < 157; i++) feed(0.0);
    expect(onTrigger).toHaveBeenCalledTimes(2);

    // THE regression: exactly one context for both takes, and it was never closed.
    expect(FakeAudioContext.instances.length).toBe(1);
    expect(FakeAudioContext.instances[0].closeCalls).toBe(0);
    expect(FakeAudioContext.instances[0].resumeCalls).toBeGreaterThanOrEqual(2);
  });

  it('logs a disarm line only when a take was armed', async () => {
    const { onTrigger, onDebug, stream } = makeEngineHarness();
    const engine = await createAutoStopEngine({ onTrigger, onDebug });
    engine.setStream(stream);
    const disarmLines = () => onDebug.mock.calls.filter(([l]) => String(l).startsWith('disarm'));

    engine.disarm('idle');
    engine.disarm('done');
    expect(disarmLines()).toHaveLength(0);

    await engine.arm(3200);
    engine.disarm('processing');
    engine.disarm('done');
    expect(disarmLines().map(([l]) => l.split(':')[0])).toEqual(['disarm (processing)']);
    expect(disarmLines()[0][0]).toContain('armed=true');
  });

  it('frames arriving while disarmed are counted but never fire', async () => {
    const { onTrigger, onDebug, stream } = makeEngineHarness();
    const engine = await createAutoStopEngine({ onTrigger, onDebug });
    engine.setStream(stream);

    // Never armed: speech + long silence must not trigger.
    say(40);
    for (let i = 0; i < 400; i++) feed(0.0);
    expect(onTrigger).not.toHaveBeenCalled();

    // Armed, then disarmed mid-take: silence after disarm must not trigger.
    await engine.arm(3200);
    say(40);
    engine.disarm('manual-stop');
    for (let i = 0; i < 400; i++) feed(0.0);
    expect(onTrigger).not.toHaveBeenCalled();
  });

  it('firing is one-shot per arm and the diagnostics carry the numbers', async () => {
    const { onTrigger, onDebug, stream } = makeEngineHarness();
    const engine = await createAutoStopEngine({ onTrigger, onDebug });
    engine.setStream(stream);

    await engine.arm(3200);
    say(40);
    for (let i = 0; i < 200; i++) feed(0.0);

    expect(onTrigger).toHaveBeenCalledTimes(1);
    const lines = onDebug.mock.calls.map((c) => String(c[0]));
    expect(lines.some((l) => l.startsWith('engine created:'))).toBe(true);
    expect(lines.some((l) => l.startsWith('armed: 3200ms'))).toBe(true);
    expect(lines.some((l) => l.startsWith('first frame:'))).toBe(true);
    expect(lines.some((l) => l.startsWith('fired:'))).toBe(true);
  });

  it('setStream rebinds on the SAME context and reconnects the taps', async () => {
    const { onTrigger, onDebug, stream } = makeEngineHarness();
    const engine = await createAutoStopEngine({ onTrigger, onDebug });
    engine.setStream(stream);
    const analyser = engine.createAnalyserTap();
    expect(analyser.fftSize).toBe(1024);

    const stream2 = { id: 'stream-2' };
    engine.setStream(stream2);

    // One context, two sources (one per stream), analyser moved to the new source.
    expect(FakeAudioContext.instances.length).toBe(1);
    expect(FakeAudioContext.sources.length).toBe(2);
    expect(FakeAudioContext.sources[0].connectedTo).toHaveLength(0);
    expect(FakeAudioContext.sources[1].connectedTo).toContain(analyser);
    expect(FakeAudioContext.instances[0].closeCalls).toBe(0);
  });

  it('createStreamTap reuses one AudioWorkletNode across takes', async () => {
    const { onTrigger, onDebug, stream } = makeEngineHarness();
    const engine = await createAutoStopEngine({ onTrigger, onDebug });
    engine.setStream(stream);

    const first = await engine.createStreamTap(() => {});
    const second = await engine.createStreamTap(() => {});
    const tapNodes = FakeAudioWorkletNode.instances.filter((n) => n.name === 'bp-stream-tap');
    expect(tapNodes).toHaveLength(1);
    expect(second).toBe(first);
  });

  it('prepareStreamTap starts the port so idle frames never buffer into the first take', async () => {
    const { onTrigger, onDebug, stream } = makeEngineHarness();
    const engine = await createAutoStopEngine({ onTrigger, onDebug });
    engine.setStream(stream);

    // The boot shape: the rewarm preloads the node long before any take, and
    // the worklet posts a frame every 32ms the whole time.
    await engine.prepareStreamTap();
    const tapNode = FakeAudioWorkletNode.instances.find((n) => n.name === 'bp-stream-tap');
    for (let i = 0; i < 300; i++) tapNode.port.postMessage({ frame: frameAt(0.05) });

    // The first take binds its callback; a buffered backlog arriving here is
    // the >200-sends/s burst that the chunk burst guard kills the take for.
    const received = [];
    await engine.createStreamTap((frame) => received.push(frame));
    tapNode.port.postMessage({ frame: frameAt(0.3) });

    expect(received).toHaveLength(1);
  });

  it('prepareStreamTap with an existing node never replaces the live take callback', async () => {
    const { onTrigger, onDebug, stream } = makeEngineHarness();
    const engine = await createAutoStopEngine({ onTrigger, onDebug });
    engine.setStream(stream);

    const received = [];
    await engine.createStreamTap((frame) => received.push(frame));

    await engine.prepareStreamTap();
    const tapNode = FakeAudioWorkletNode.instances.find((n) => n.name === 'bp-stream-tap');
    tapNode.port.postMessage({ frame: frameAt(0.3) });

    expect(received).toHaveLength(1);
  });

  it('a failed worklet load closes the (never-bound) context and throws', async () => {
    class BrokenContext extends FakeAudioContext {
      constructor() {
        super();
        this.audioWorklet = {
          addModule: async () => {
            throw new Error('module load failed');
          },
        };
      }
    }
    window.AudioContext = BrokenContext;
    const { onTrigger } = makeEngineHarness();
    await expect(createAutoStopEngine({ onTrigger })).rejects.toThrow('module load failed');
    expect(BrokenContext.instances[0].closeCalls).toBe(1);
  });

  it('preloads both worklet modules at creation; createStreamTap adds none', async () => {
    const { onTrigger, onDebug, stream: _stream } = makeEngineHarness();
    const engine = await createAutoStopEngine({ onTrigger, onDebug });
    // Both modules are loaded while the context is created, so the first take
    // never pays an addModule latency (it used to drop ~800ms of speech).
    expect(FakeAudioContext.instances[0].addModuleCalls).toBe(2);

    await engine.createStreamTap(() => {});
    expect(FakeAudioContext.instances[0].addModuleCalls).toBe(2);
    expect(onDebug.mock.calls.map((c) => String(c[0])).some((l) => l.startsWith('stream-tap preload failed'))).toBe(false);
  });

  it('a failed stream-tap preload does not kill the engine and is retried lazily', async () => {
    class TaplessContext extends FakeAudioContext {
      constructor() {
        super();
        const inner = this.audioWorklet;
        this.audioWorklet = {
          addModule: async (url) => {
            this.addModuleCalls += 1;
            if (String(url).includes('stream-tap')) {
              throw new Error('tap module failed');
            }
            await inner.addModule(url);
          },
        };
      }
    }
    window.AudioContext = TaplessContext;
    const { onTrigger, onDebug, stream: _stream } = makeEngineHarness();
    const engine = await createAutoStopEngine({ onTrigger, onDebug });
    // The engine survived the preload failure and logged it.
    expect(onDebug.mock.calls.map((c) => String(c[0])).some((l) => l.startsWith('stream-tap preload failed'))).toBe(true);
    // Lazy retry on tap creation still fails (no cache clear) but the node
    // contract is what the next test pins; here we only assert survival.
    await expect(engine.createStreamTap(() => {})).rejects.toThrow('tap module failed');
    expect(TaplessContext.instances[0].closeCalls).toBe(0);
  });

  it('F-78: each retry asks for the module under a fresh URL and can recover', async () => {
    // Blink caches a failed addModule per URL on its context, so a retry with
    // the same URL would fail again without a fetch.
    const urls = [];
    let tapFailuresLeft = 2;
    class FlakyContext extends FakeAudioContext {
      constructor() {
        super();
        const inner = this.audioWorklet;
        this.audioWorklet = {
          addModule: async (url) => {
            this.addModuleCalls += 1;
            if (String(url).includes('stream-tap')) {
              urls.push(String(url));
              if (tapFailuresLeft > 0) {
                tapFailuresLeft -= 1;
                throw new Error('tap module failed');
              }
            }
            await inner.addModule(url);
          },
        };
      }
    }
    window.AudioContext = FlakyContext;
    const { onTrigger, onDebug } = makeEngineHarness();
    const engine = await createAutoStopEngine({ onTrigger, onDebug });
    await expect(engine.prepareStreamTap()).rejects.toThrow('tap module failed');
    await engine.createStreamTap(() => {});
    expect(urls).toHaveLength(3);
    expect(new Set(urls).size).toBe(3);
    expect(urls[0]).not.toContain('retry=');
    expect(urls[1]).toContain('retry=1');
    expect(urls[2]).toContain('retry=2');
  });

  it('F-78: a take that fails to start on an audio fault rebuilds the stack', () => {
    const voiceSrc = voiceSource();
    const widgetSrc = widgetFile('voice-bridge.js');
    expect(voiceSrc).toMatch(/onAudioStartFailed\?\.\(\)/);
    expect(widgetSrc).toMatch(/onAudioStartFailed: \(\) => \{\s*rewarmAudioStack\('start-failed'\)/);
  });
});

describe('debug_log wiring (field diagnostics)', () => {
  it('registers the command and grants it to the widget window only', () => {
    const mainRs = readFileSync('src-tauri/src/main.rs', 'utf8');
    expect(mainRs).toContain('fn debug_log(line: String)');
    expect(mainRs).toContain('log::info(&format!("[web] {}", bounded_web_line(&line)))');
    const handler = mainRs.split('.invoke_handler(tauri::generate_handler![')[1] || '';
    expect(handler.slice(0, handler.indexOf('])'))).toContain('debug_log');

    const widgetCap = readFileSync('src-tauri/capabilities/widget.json', 'utf8');
    expect(widgetCap).toContain('allow-debug-log');
    for (const other of ['main.json', 'menu.json', 'default.json']) {
      expect(readFileSync(`src-tauri/capabilities/${other}`, 'utf8')).not.toContain('allow-debug-log');
    }
    expect(readFileSync('src/core/api.js', 'utf8')).toContain("invoke('debug_log'");
  });
});

describe('engine stats for the health poll (HC-FRZ, field 2026-09-26)', () => {
  it('exposes the live frame count and noise floor', async () => {
    const { onTrigger, onDebug, stream } = makeEngineHarness();
    const engine = await createAutoStopEngine({ onTrigger, onDebug });
    engine.setStream(stream);

    expect(engine.stats().frames).toBe(0);
    expect(typeof engine.stats().noiseFloor).toBe('number');

    for (let i = 0; i < 5; i += 1) feed(0.2);
    const after = engine.stats();
    expect(after.frames).toBe(5);
    expect(after.noiseFloor).toBeGreaterThan(0);

    for (let i = 0; i < 50; i += 1) feed(0);
    const silenced = engine.stats();
    expect(silenced.frames).toBe(55);
    expect(
      silenced.noiseFloor,
      'pure digital silence for minutes is the dead-binding signature the health poll must see',
    ).toBeLessThan(0.0001);
  });
});

describe('stream-tap pre-roll (first-word capture)', () => {
  function tagged(tag) {
    const f = new Int16Array(FRAME_SAMPLES);
    f[0] = tag;
    return f;
  }

  it('keeps idle tap frames so a take can recover the audio before its press', async () => {
    let clock = 0;
    const { onTrigger, onDebug, stream } = makeEngineHarness();
    const engine = await createAutoStopEngine({ onTrigger, onDebug, now: () => clock });
    engine.setStream(stream);
    await engine.prepareStreamTap();
    const tapNode = FakeAudioWorkletNode.instances.find((n) => n.name === 'bp-stream-tap');
    for (let i = 0; i < 40; i += 1) {
      clock = i * 32;
      tapNode.port.postMessage({ frame: tagged(i) });
    }
    // Frames ending at or after 1000 ms: 1024 (i=32) .. 1248 (i=39).
    expect(engine.drainPreRoll(1000).map((f) => f[0])).toEqual([32, 33, 34, 35, 36, 37, 38, 39]);
    expect(engine.drainPreRoll(-Infinity)).toEqual([]);
  });

  it('still forwards frames to the live take callback', async () => {
    let clock = 0;
    const { onTrigger, onDebug, stream } = makeEngineHarness();
    const engine = await createAutoStopEngine({ onTrigger, onDebug, now: () => clock });
    engine.setStream(stream);
    const received = [];
    await engine.createStreamTap((frame) => received.push(frame[0]));
    const tapNode = FakeAudioWorkletNode.instances.find((n) => n.name === 'bp-stream-tap');
    clock = 100;
    tapNode.port.postMessage({ frame: tagged(5) });
    expect(received).toEqual([5]);
    expect(engine.drainPreRoll(0).map((f) => f[0])).toEqual([5]);
  });

  it('a boot backlog fills the ring with at most 1.5 s, never the take', async () => {
    const { onTrigger, onDebug, stream } = makeEngineHarness();
    const engine = await createAutoStopEngine({ onTrigger, onDebug, now: () => 50 });
    engine.setStream(stream);
    // Node created without a handler yet: the queuing port buffers.
    await engine.createStreamTap(() => {});
    const tapNode = FakeAudioWorkletNode.instances.find((n) => n.name === 'bp-stream-tap');
    tapNode.port.onmessage = null;
    for (let i = 0; i < 300; i += 1) tapNode.port.postMessage({ frame: tagged(i) });
    const received = [];
    await engine.createStreamTap((frame) => received.push(frame));
    expect(received).toHaveLength(0);
    expect(engine.drainPreRoll(-Infinity)).toHaveLength(47);
  });
});
