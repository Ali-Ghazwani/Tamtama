import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';

// F16-55: every config broadcast (each dictation's recents persist, every
// widget move) used to re-run the Overview pipeline's permissions.query +
// enumerateDevices while the pane was display:none. The poll now fires only
// when #page-overview carries data-active; switchPage('overview') re-runs it
// on return, so nothing is lost.

const eventHandlers = {};

function installTauri() {
  globalThis.window = globalThis.window || {};
  window.__TAURI__ = {
    core: {
      invoke: async (cmd) => {
        if (cmd === 'get_config') {
          return {
            recents: [{ text: 'saved take', mode: 'raw', at: 1 }],
            general: { locale: 'en', theme: 'dark' },
            voice: {},
            ai: {},
          };
        }
        return {};
      },
    },
    event: {
      listen: async (name, fn) => {
        eventHandlers[name] = fn;
        return () => {};
      },
      emit: async () => {},
    },
  };
}

let permQuery;
let enumerate;

describe('the hidden overview pane does not poll devices', () => {
  beforeEach(() => {
    vi.resetModules();
    for (const k of Object.keys(eventHandlers)) delete eventHandlers[k];
    document.body.innerHTML = `
      <section id="page-overview" class="page tab-pane"></section>
      <span id="stage-mic-val"></span>
      <span id="stage-mic-pill" class="pill"></span>
      <div id="recent-empty"></div>
      <div id="recent-list"></div>
    `;
    permQuery = vi.fn(async () => ({ state: 'granted' }));
    enumerate = vi.fn(async () => []);
    // Define on the real navigator instead of replacing it: only these two
    // members are read on this path, and keeping the rest of navigator intact
    // leaves boot's other consumers untouched (F17-L2 C5).
    Object.defineProperty(window.navigator, 'permissions', {
      value: { query: permQuery },
      configurable: true,
    });
    Object.defineProperty(window.navigator, 'mediaDevices', {
      value: { enumerateDevices: enumerate },
      configurable: true,
    });
    installTauri();
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('skips the poll while hidden, polls on return, and still polls when visible', async () => {
    const main = await import('../../src/panel/main.js');
    await vi.waitFor(() => {
      expect(document.querySelector('.r-txt')?.textContent).toBe('saved take');
    });
    // Whatever boot ran, start every phase from a clean counter.
    permQuery.mockClear();
    enumerate.mockClear();

    // Phase A: leave the pane first -- boot calls switchPage('overview'), so
    // the fixture starts ACTIVE and the hidden case must be established
    // explicitly (F17-L2 C4).
    main.switchPage('voice');
    await new Promise((r) => setTimeout(r, 10));
    expect(document.getElementById('page-overview').hasAttribute('data-active')).toBe(false);
    permQuery.mockClear();
    enumerate.mockClear();

    await eventHandlers['tamtama://config']({ payload: null });
    await new Promise((r) => setTimeout(r, 30));
    expect(permQuery).not.toHaveBeenCalled();
    expect(enumerate).not.toHaveBeenCalled();

    // Phase B: returning to the pane re-runs the pipeline (nothing is lost).
    main.switchPage('overview');
    await new Promise((r) => setTimeout(r, 10));
    expect(permQuery).toHaveBeenCalled();
    expect(enumerate).toHaveBeenCalled();

    // Phase C: with the pane visible, a broadcast still polls.
    permQuery.mockClear();
    enumerate.mockClear();
    await eventHandlers['tamtama://config']({ payload: null });
    await new Promise((r) => setTimeout(r, 30));
    expect(permQuery).toHaveBeenCalled();
  });
});
