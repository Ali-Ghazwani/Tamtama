import { describe, it, expect, beforeEach, vi } from 'vitest';

// The pill click is a TOGGLE (F16-M4): a click while a take is in progress
// must STOP it — never be refused 'busy' with the idle UI painted over the
// live recording (the field "dead icon": the orphaned take kept the mic
// streaming and refused every later press until restart).

const take = vi.hoisted(() => ({ inProgress: false, id: 0 }));
let emitted = [];
let pttListeners = {};

vi.mock('../../src/voice/voice.js', () => ({
  initVoice: () => {},
  // Model the real contract: a successful start leaves a take in progress, and
  // a stop ends it -- handleRecordToggle mirrors that state on tamtama://ptt.
  startRecording: vi.fn(async () => { take.inProgress = true; take.id += 1; return 'started'; }),
  stopRecording: vi.fn(() => { take.inProgress = false; return 'stopped'; }),
  cancelTake: vi.fn(async () => { take.inProgress = false; }),
  setVoiceMode: () => {},
  setVoiceLanguage: () => {},
  getVoiceMode: () => 'raw',
  isTakeInProgress: () => take.inProgress,
  refreshVoiceStatus: async () => ({ ready: true }),
  warmMicrophone: async () => null,
  lastTakeUsedStreaming: () => false,
  // A-026: widget.js imports these from voice.js; the mock mirrors the surface.
  setMicEndedHandler: () => {},
  hasLiveMic: () => true,
  isTap: (downAt, upAt) => upAt - downAt < 300,
  // H-02: a tap cancels only the take its own press started.
  currentTakeId: () => take.id,
  cancelTapTake: vi.fn(async (since) => {
    if (take.id <= since) return 'none';
    take.inProgress = false;
    return 'cancelled';
  }),
}));

const PANEL = `
  <div id="widget-root" class="w idle"></div>
  <div id="mic-ring"></div>
  <div id="widget-capsule"></div>
  <div id="widget-processing"></div>
  <div id="widget-done"></div>
  <div id="capsule-mic-btn"></div>
  <div id="capsule-cancel-btn"></div>
  <div id="proc-cancel-btn"></div>
  <div id="capsule-wave"></div>
  <div id="capsule-status"></div>
  <div id="timer-val"></div>
  <div id="widget-circle-btn"></div>
  <div id="widget-dock"></div>
  <button id="btn-mode-raw"></button><button id="btn-mode-rewrite"></button>
  <button id="btn-mode-tech"></button><button id="btn-mode-struct"></button>
  <button id="btn-open-settings"></button>
  <button id="btn-recorder-hotkey"></button><div id="voice-hotkey-display"></div>
`;

function installTauri() {
  document.body.innerHTML = PANEL;
  globalThis.window = globalThis.window || {};
  pttListeners = {};
  window.__TAURI__ = {
    core: {
      invoke: async (cmd) => {
        if (cmd === 'voice_status') return { ready: true };
        if (cmd === 'get_config') return { general: {} };
        return null;
      },
    },
    event: {
      listen: async (name, fn) => { pttListeners[name] = fn; return () => {}; },
      emit: async (name, payload) => { emitted.push({ name, payload }); },
      // A-039: the widget announces to the mirrors via emitTo; recording both
      // shapes keeps this test honest about which one fired.
      emitTo: async (target, name, payload) => { emitted.push({ name, payload, target }); },
    },
  };
  window.matchMedia =
    window.matchMedia ||
    (() => ({ matches: false, addListener() {}, removeListener() {} }));
}

beforeEach(() => {
  vi.resetModules();
  vi.clearAllMocks();
  take.inProgress = false;
  emitted = [];
  installTauri();
});

async function bootWidget() {
  const widget = await import('../../src/widget/widget.js');
  await new Promise((r) => setTimeout(r, 0));
  return widget;
}

describe('pill click toggle semantics (F16-M4)', () => {
  it('a click while a take is in progress stops it instead of starting over', async () => {
    await bootWidget();
    const voice = await import('../../src/voice/voice.js');
    const btn = document.getElementById('widget-circle-btn');
    expect(btn).toBeTruthy();

    // First click (idle): starts exactly one take.
    btn.click();
    await new Promise((r) => setTimeout(r, 50));
    expect(voice.startRecording).toHaveBeenCalledTimes(1);
    expect(voice.stopRecording).not.toHaveBeenCalled();

    // Second click while the take is live: must STOP it. On the parent the
    // click re-requested a start (startRecording x2, stopRecording x0) and
    // the busy branch painted idle over the live take.
    take.inProgress = true;
    btn.click();
    await new Promise((r) => setTimeout(r, 50));
    expect(voice.stopRecording).toHaveBeenCalledTimes(1);
    expect(voice.startRecording).toHaveBeenCalledTimes(1);
  });

  it('mirrors a pill-initiated take on the ptt-mirror event like the tray/menu path (F16-M4 leftover, hostile B4)', async () => {
    // The tray and the panel both mirror the PTT events to render "Stop
    // recording" while a take is live. The pill was the one entry point that
    // never announced, so both mirrors stayed blind to pill takes.
    // Hostile B4: the announcement rides the MIRROR event name — emit_to
    // reaches the emitting window too, so the widget must never announce on
    // the event its own PTT listener consumes.
    await bootWidget();
    const btn = document.getElementById('widget-circle-btn');

    btn.click(); // start
    await new Promise((r) => setTimeout(r, 50));
    take.inProgress = true;
    btn.click(); // stop
    await new Promise((r) => setTimeout(r, 50));

    // One announcement goes to BOTH mirrors (main + menu), so dedupe the
    // payload sequence per announcement.
    const ptt = [...new Set(emitted.filter((e) => e.name === 'tamtama://ptt-mirror').map((e) => e.payload))];
    expect(ptt).toEqual(['start', 'stop']);
    expect(
      emitted.filter((e) => e.name === 'tamtama://ptt'),
      'the widget must not emit on its own ptt event at all',
    ).toEqual([]);
    const targeted = emitted.filter((e) => e.name === 'tamtama://ptt-mirror' && e.target);
    expect(targeted.every((e) => e.target === 'main' || e.target === 'menu')).toBe(true);
  });

  it('a sub-300ms hold cancels its take silently (F19 tap filter)', async () => {
    await bootWidget();
    const voice = await import('../../src/voice/voice.js');

    // Hotkey down starts the take; the graze up lands inside the tap window.
    await pttListeners['tamtama://ptt']({ payload: 'down' });
    await new Promise((r) => setTimeout(r, 20));
    expect(take.inProgress).toBe(true);

    await pttListeners['tamtama://ptt']({ payload: 'up' });
    await new Promise((r) => setTimeout(r, 20));

    expect(voice.cancelTapTake).toHaveBeenCalledTimes(1);
    expect(voice.cancelTake).not.toHaveBeenCalled();
    expect(voice.stopRecording).not.toHaveBeenCalled();

    // A long hold takes the normal stop path instead.
    take.inProgress = false;
    vi.mocked(voice.cancelTapTake).mockClear();
    await pttListeners['tamtama://ptt']({ payload: 'down' });
    await new Promise((r) => setTimeout(r, 320));
    await pttListeners['tamtama://ptt']({ payload: 'up' });
    await new Promise((r) => setTimeout(r, 20));
    expect(voice.cancelTapTake).not.toHaveBeenCalled();
    expect(voice.stopRecording).toHaveBeenCalledTimes(1);
  });

  it('H-02: a tap whose press started no take of its own cancels nothing', async () => {
    await bootWidget();
    const voice = await import('../../src/voice/voice.js');
    // An earlier take is live (inside its release tail); the re-press is refused.
    take.inProgress = true;
    vi.mocked(voice.startRecording).mockImplementationOnce(async () => 'busy');
    vi.mocked(voice.startRecording).mockImplementationOnce(async () => 'busy');
    await pttListeners['tamtama://ptt']({ payload: 'down' });
    await pttListeners['tamtama://ptt']({ payload: 'up' });
    await new Promise((r) => setTimeout(r, 20));
    expect(voice.cancelTake).not.toHaveBeenCalled();
    expect(await vi.mocked(voice.cancelTapTake).mock.results[0].value).toBe('none');
    // The release reaches the normal stop, which leaves a tailed stop running.
    expect(voice.stopRecording).toHaveBeenCalledTimes(1);
  });
});

describe('press time and release tail (first/last word capture)', () => {
  function pointer(type, opts = {}) {
    const ev = new Event(type, { bubbles: true });
    Object.assign(ev, { button: 0, pointerType: 'mouse', screenX: 10, screenY: 10, ...opts });
    return ev;
  }

  it('an icon click starts the take with the time of its pointerdown, not the click', async () => {
    await bootWidget();
    const voice = await import('../../src/voice/voice.js');
    const btn = document.getElementById('widget-circle-btn');
    const now = vi.spyOn(performance, 'now').mockReturnValue(1234);
    btn.dispatchEvent(pointer('pointerdown'));
    now.mockReturnValue(1600);
    btn.click();
    await new Promise((r) => setTimeout(r, 50));
    expect(voice.startRecording).toHaveBeenCalledWith({ pressedAt: 1234 });
    now.mockRestore();
  });

  it('a drag discards the press time and starts nothing', async () => {
    await bootWidget();
    const voice = await import('../../src/voice/voice.js');
    const btn = document.getElementById('widget-circle-btn');
    btn.dispatchEvent(pointer('pointerdown'));
    window.dispatchEvent(pointer('pointermove', { screenX: 40, screenY: 40 }));
    btn.click();
    await new Promise((r) => setTimeout(r, 50));
    expect(voice.startRecording).not.toHaveBeenCalled();
    // The next plain click (no pointerdown seen) carries no stale press time.
    btn.click();
    await new Promise((r) => setTimeout(r, 50));
    expect(voice.startRecording).toHaveBeenCalledWith({ pressedAt: undefined });
  });

  // DSS-03: a press time that never met its click must not leak into a later,
  // unrelated click (keyboard Enter/Space fires click with no pointerdown), or
  // voice.js drains the whole pre-roll instead of the 300 ms lead.
  describe('a stale press time never reaches a later click', () => {
    const settle = () => new Promise((r) => setTimeout(r, 50));

    it('a long-press then its release click leaves no press time for the next plain click', async () => {
      await bootWidget();
      const voice = await import('../../src/voice/voice.js');
      const btn = document.getElementById('widget-circle-btn');
      const now = vi.spyOn(performance, 'now').mockReturnValue(1000);
      btn.dispatchEvent(pointer('pointerdown', { pointerType: 'touch' }));
      await new Promise((r) => setTimeout(r, 500)); // past the 450 ms long-press
      btn.dispatchEvent(pointer('pointerup', { pointerType: 'touch' }));
      btn.click(); // the release click that ends the long-press: swallowed
      await settle();
      expect(voice.startRecording).not.toHaveBeenCalled();
      // The clock barely moved, so only an explicit clear can explain undefined.
      now.mockReturnValue(1100);
      btn.click(); // keyboard click, no pointerdown
      await settle();
      expect(voice.startRecording).toHaveBeenCalledWith({ pressedAt: undefined });
      now.mockRestore();
    });

    it('a pointercancel clears the press time', async () => {
      await bootWidget();
      const voice = await import('../../src/voice/voice.js');
      const btn = document.getElementById('widget-circle-btn');
      const now = vi.spyOn(performance, 'now').mockReturnValue(1000);
      btn.dispatchEvent(pointer('pointerdown'));
      btn.dispatchEvent(pointer('pointercancel'));
      now.mockReturnValue(1100);
      btn.click();
      await settle();
      expect(voice.startRecording).toHaveBeenCalledWith({ pressedAt: undefined });
      now.mockRestore();
    });

    it('a pointerleave clears the press time', async () => {
      await bootWidget();
      const voice = await import('../../src/voice/voice.js');
      const btn = document.getElementById('widget-circle-btn');
      const now = vi.spyOn(performance, 'now').mockReturnValue(1000);
      btn.dispatchEvent(pointer('pointerdown'));
      btn.dispatchEvent(pointer('pointerleave'));
      now.mockReturnValue(1100);
      btn.click();
      await settle();
      expect(voice.startRecording).toHaveBeenCalledWith({ pressedAt: undefined });
      now.mockRestore();
    });

    it('opening the ring by contextmenu clears the press time', async () => {
      await bootWidget();
      const voice = await import('../../src/voice/voice.js');
      const btn = document.getElementById('widget-circle-btn');
      const now = vi.spyOn(performance, 'now').mockReturnValue(1000);
      btn.dispatchEvent(pointer('pointerdown'));
      btn.dispatchEvent(new Event('contextmenu', { bubbles: true, cancelable: true }));
      now.mockReturnValue(1100);
      btn.click();
      await settle();
      expect(voice.startRecording).toHaveBeenCalledWith({ pressedAt: undefined });
      now.mockRestore();
    });

    it('a press time older than 1500 ms is ignored, exactly 1500 ms is still used', async () => {
      await bootWidget();
      const voice = await import('../../src/voice/voice.js');
      const btn = document.getElementById('widget-circle-btn');
      const now = vi.spyOn(performance, 'now').mockReturnValue(1000);

      btn.dispatchEvent(pointer('pointerdown'));
      now.mockReturnValue(3000); // 2000 ms later
      btn.click();
      await settle();
      expect(voice.startRecording).toHaveBeenLastCalledWith({ pressedAt: undefined });

      take.inProgress = false;
      now.mockReturnValue(5000);
      btn.dispatchEvent(pointer('pointerdown'));
      now.mockReturnValue(6500); // exactly 1500 ms
      btn.click();
      await settle();
      expect(voice.startRecording).toHaveBeenLastCalledWith({ pressedAt: 5000 });
      now.mockRestore();
    });

    it('a normal press then pointerup then click within 100 ms still passes the real press time', async () => {
      await bootWidget();
      const voice = await import('../../src/voice/voice.js');
      const btn = document.getElementById('widget-circle-btn');
      const now = vi.spyOn(performance, 'now').mockReturnValue(2000);
      btn.dispatchEvent(pointer('pointerdown'));
      now.mockReturnValue(2090);
      btn.dispatchEvent(pointer('pointerup')); // fires BEFORE click; must not clear
      btn.click();
      await settle();
      expect(voice.startRecording).toHaveBeenCalledWith({ pressedAt: 2000 });
      now.mockRestore();
    });
  });

  it('a hotkey down starts the take with its arrival time', async () => {
    await bootWidget();
    const voice = await import('../../src/voice/voice.js');
    const now = vi.spyOn(performance, 'now').mockReturnValue(4321);
    await pttListeners['tamtama://ptt']({ payload: 'down' });
    await new Promise((r) => setTimeout(r, 20));
    expect(voice.startRecording).toHaveBeenCalledWith({ pressedAt: 4321 });
    now.mockRestore();
  });

  it('a real hotkey release and a click stop both ask for the 200 ms tail', async () => {
    const widget = await bootWidget();
    expect(widget.RELEASE_TAIL_MS).toBe(200);
    const voice = await import('../../src/voice/voice.js');
    await pttListeners['tamtama://ptt']({ payload: 'down' });
    await new Promise((r) => setTimeout(r, 320));
    await pttListeners['tamtama://ptt']({ payload: 'up' });
    await new Promise((r) => setTimeout(r, 20));
    expect(voice.stopRecording).toHaveBeenLastCalledWith({ tailMs: 200 });

    take.inProgress = true;
    document.getElementById('widget-circle-btn').click();
    await new Promise((r) => setTimeout(r, 50));
    expect(voice.stopRecording).toHaveBeenLastCalledWith({ tailMs: 200 });
  });

  it('a toggle-mode hotkey stop asks for the tail', async () => {
    await bootWidget();
    const voice = await import('../../src/voice/voice.js');
    take.inProgress = true;
    await pttListeners['tamtama://ptt']({ payload: 'toggle' });
    await new Promise((r) => setTimeout(r, 20));
    expect(voice.stopRecording).toHaveBeenLastCalledWith({ tailMs: 200 });
  });
});
