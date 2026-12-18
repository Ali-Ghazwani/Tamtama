import { test, expect, vi, beforeEach } from 'vitest';

const invocations = [];
const handlers = {};
const spies = vi.hoisted(() => ({
  inProgress: false,
  cancelTake: vi.fn(async () => {}),
  invalidateDelivery: vi.fn(),
}));

vi.mock('../../src/voice/voice.js', () => ({
  initVoice: (h) => { spies.voiceHandlers = h; },
  startRecording: vi.fn(async () => 'started'),
  stopRecording: vi.fn(() => 'stopped'),
  cancelTake: spies.cancelTake,
  invalidateDelivery: spies.invalidateDelivery,
  setVoiceMode: () => {},
  setVoiceLanguage: () => {},
  getVoiceMode: () => 'raw',
  isTakeInProgress: () => spies.inProgress,
  refreshVoiceStatus: async () => ({ ready: true }),
  warmMicrophone: async () => null,
  lastTakeUsedStreaming: () => false,
  setMicEndedHandler: () => {},
  hasLiveMic: () => true,
  isTap: (downAt, upAt) => upAt - downAt < 300,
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


beforeEach(() => {
  vi.resetModules();
  invocations.length = 0;
  spies.inProgress = false;
  spies.cancelTake.mockClear();
  spies.invalidateDelivery.mockClear();
  document.body.innerHTML = PANEL;
  globalThis.window = globalThis.window || {};
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        invocations.push(cmd === 'set_cancel_hotkey' ? `${cmd}:${args.active}` : cmd);
        if (cmd === 'voice_status') return { ready: true };
        if (cmd === 'get_config') return { general: {} };
        return null;
      },
    },
    event: {
      listen: async (name, fn) => { handlers[name] = fn; return () => {}; },
      emit: async () => {},
    },
  };
  window.matchMedia =
    window.matchMedia || (() => ({ matches: false, addListener() {}, removeListener() {} }));
});


// R-08: the widget never has keyboard focus, so Rust holds a global Escape
// while a take is live and forwards it as tamtama://cancel-take.
const cancelTakeEvent = async () => {
  await handlers['tamtama://cancel-take']?.({ payload: null });
  await new Promise((r) => setTimeout(r, 20));
};

test('boot clears any Escape lease a previous widget left behind', async () => {
  await import('../../src/widget/widget.js');
  await new Promise((r) => setTimeout(r, 0));
  expect(invocations).toContain('set_cancel_hotkey:false');
});

test('a recording take holds Escape and idle releases it', async () => {
  const widget = await import('../../src/widget/widget.js');
  await new Promise((r) => setTimeout(r, 0));
  invocations.length = 0;
  await widget.showRecordingState();
  expect(invocations).toContain('set_cancel_hotkey:true');
  invocations.length = 0;
  await widget.showIdleState({ immediate: true });
  expect(invocations).toContain('set_cancel_hotkey:false');
});

test('a delivery in flight holds Escape after the pill shows done', async () => {
  const widget = await import('../../src/widget/widget.js');
  await new Promise((r) => setTimeout(r, 0));
  await widget.showIdleState({ immediate: true });
  invocations.length = 0;
  spies.voiceHandlers.onDeliveryBusy(true);
  expect(invocations).toEqual(['set_cancel_hotkey:true']);
  invocations.length = 0;
  spies.voiceHandlers.onDeliveryBusy(false);
  expect(invocations).toEqual(['set_cancel_hotkey:false']);
});

test('the global Escape cancels a recording take', async () => {
  const widget = await import('../../src/widget/widget.js');
  await new Promise((r) => setTimeout(r, 0));
  await widget.showRecordingState();
  await cancelTakeEvent();
  expect(spies.cancelTake).toHaveBeenCalledWith('escape-global');
  expect(document.getElementById('widget-root').className).toContain('idle');
});

test('the global Escape during a delivery stops the injection and its Enter', async () => {
  const widget = await import('../../src/widget/widget.js');
  await new Promise((r) => setTimeout(r, 0));
  await widget.showDoneState(2);
  spies.inProgress = false;
  invocations.length = 0;
  await cancelTakeEvent();
  expect(invocations).toContain('cancel_injection');
  expect(spies.invalidateDelivery).toHaveBeenCalled();
  expect(spies.cancelTake).not.toHaveBeenCalled();
});
