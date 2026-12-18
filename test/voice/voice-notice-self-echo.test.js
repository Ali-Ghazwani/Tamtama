import { describe, it, expect, beforeEach, vi } from 'vitest';

// FS-305: voice.js notify() fell back to a BROADCAST tamtama://notice. A
// Tauri broadcast re-reaches the emitting window too (A-039), and voice.js
// runs inside the widget -- so every JS-raised notice delivered back to the
// widget's own notice listener, which badges errors and can kill a live
// take. The notice must go to the control panel only.

let voice;
let api;
let widgetListener;
let eventBus;

beforeEach(async () => {
  vi.resetModules();
  document.body.innerHTML = '<button id="widget-circle-btn"></button><div id="toast-stack" hidden></div>';
  widgetListener = vi.fn();

  // This context plays the WIDGET window: listeners registered here carry
  // the widget label. `emit` models Tauri's broadcast (delivers to every
  // listener, the emitting window included -- the A-039 self-echo). `emitTo`
  // models real Tauri: a JS `listen()` registers with target `Any`, and
  // `emit_to` does NOT filter `Any` listeners, so the target label is
  // ignored and every listener of the event name hears it (the widget too).
  eventBus = { listeners: [] };
  globalThis.window = globalThis.window || {};
  window.__TAURI__ = {
    core: {
      invoke: async (cmd) => {
        if (cmd === 'voice_status') {
          return { ready: true, reason: '', sttKeySet: true, textKeySet: true };
        }
        if (cmd === 'write_clipboard') return null;
        return null;
      },
    },
    event: {
      listen: async (event, cb) => {
        eventBus.listeners.push({ event, cb, label: 'widget' });
        return () => {};
      },
      emit: async (event, payload) => {
        eventBus.listeners.forEach((l) => {
          if (l.event === event) l.cb({ event, payload });
        });
      },
      emitTo: async (targets, event, payload) => {
        eventBus.listeners.forEach((l) => {
          if (l.event === event) l.cb({ event, payload });
        });
      },
    },
  };

  const store = await import('../../src/core/store.js');
  store.setState({
    config: {
      ai: { sttProvider: 'groq' },
      general: { autoPaste: false, autoCopy: false, autoEnter: false },
      voice: { sttStreaming: false, defaultMode: 'raw', defaultLang: 'en' },
    },
  });

  api = await import('../../src/core/api.js');
  voice = await import('../../src/voice/voice.js');
});

describe('a JS notice must not echo back into the widget', () => {
  it('the widget never hears its own tamtama://notice', async () => {
    await api.listen('tamtama://notice', widgetListener);

    await voice.copyTextToClipboard('hello world');

    expect(
      widgetListener,
      'a broadcast reaches the emitting widget and can kill a live take -- the notice must target the panel',
    ).not.toHaveBeenCalled();
  });
});
