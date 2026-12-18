// Feature C: the command shortcut row (Voice page) and command rows in Recent.
import { describe, it, expect, beforeEach, vi } from 'vitest';

let calls;
let replies;

function tauri() {
  calls = [];
  replies = {};
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        calls.push({ cmd, args });
        if (cmd in replies) {
          const reply = replies[cmd];
          if (reply instanceof Error) throw reply;
          return typeof reply === 'function' ? reply(args) : reply;
        }
        return null;
      },
    },
    event: { emit: async () => {}, listen: async () => () => {} },
  };
}

const tick = () => new Promise((r) => setTimeout(r, 0));
const saves = () => calls.filter((c) => c.cmd === 'update_config').map((c) => c.args.patch);
const press = (init) =>
  window.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init }));

describe('command shortcut row', () => {
  let store;
  let settings;

  beforeEach(async () => {
    vi.resetModules();
    tauri();
    replies.update_config = (args) => args.patch;
    document.body.innerHTML = `
      <div id="toast-stack"></div>
      <button id="btn-recorder-hotkey"><span id="voice-hotkey-display">Win + Alt + Space</span></button>
      <span id="command-hotkey-health" hidden></span>
      <button id="btn-recorder-command-hotkey"><span id="voice-command-hotkey-display">Off</span></button>
      <button id="btn-clear-command-hotkey" hidden></button>
    `;
    const i18n = await import('../../src/i18n/index.js');
    i18n.setLocale('en');
    store = await import('../../src/core/store.js');
    store.setState({ config: { voice: { hotkey: 'Win + Alt + Space', commandHotkey: '' } } });
    settings = await import('../../src/panel/views/settings.js');
    settings.initSettings();
    settings.populateVoiceFormValues();
  });

  it('is off by default and records a shortcut that is saved at once', async () => {
    expect(document.getElementById('voice-command-hotkey-display').textContent).toBe('Off');
    expect(document.getElementById('btn-clear-command-hotkey').hidden).toBe(true);
    document.getElementById('btn-recorder-command-hotkey').click();
    press({ code: 'KeyK', key: 'k', ctrlKey: true, altKey: true });
    await tick();
    await tick();
    expect(saves()).toEqual([{ voice: { commandHotkey: 'Ctrl + Alt + K' } }]);
    expect(document.getElementById('voice-command-hotkey-display').textContent).toBe('Ctrl + Alt + K');
    expect(document.getElementById('btn-clear-command-hotkey').hidden).toBe(false);
  });

  it('refuses the dictation shortcut in any order', async () => {
    document.getElementById('btn-recorder-command-hotkey').click();
    press({ code: 'Space', key: ' ', altKey: true, metaKey: true });
    await tick();
    expect(saves()).toEqual([]);
    expect(document.getElementById('voice-command-hotkey-display').textContent).toBe('Already the dictation shortcut');
  });

  it('the dictation recorder refuses the command shortcut', async () => {
    store.setState({ config: { voice: { hotkey: 'Win + Alt + Space', commandHotkey: 'Ctrl + Alt + K' } } });
    document.getElementById('btn-recorder-hotkey').click();
    press({ code: 'KeyK', key: 'k', ctrlKey: true, altKey: true });
    expect(document.getElementById('voice-hotkey-display').textContent).toBe('Already the command shortcut');
  });

  it('Turn off saves an empty shortcut', async () => {
    store.setState({ config: { voice: { hotkey: 'Win + Alt + Space', commandHotkey: 'Ctrl + Alt + K' } } });
    settings.populateVoiceFormValues();
    document.getElementById('btn-clear-command-hotkey').click();
    await tick();
    expect(saves()).toEqual([{ voice: { commandHotkey: '' } }]);
  });
});

describe('command rows in Recent', () => {
  let recents;

  beforeEach(async () => {
    vi.resetModules();
    tauri();
    document.body.innerHTML = '<div id="recent-empty"></div><div id="recent-list"></div><div id="toast-stack"></div>';
    const i18n = await import('../../src/i18n/index.js');
    i18n.setLocale('en');
    recents = await import('../../src/panel/recents.js');
    recents.applyRecentsFromConfig({
      recents: [
        {
          id: 'c1',
          text: 'Short.',
          transcript: 'make it shorter',
          mode: 'command',
          instruction: 'make it shorter',
          original: 'A much longer text.',
          timestamp: '2026-10-25T10:00:00Z',
        },
        { id: 'r1', text: 'plain', transcript: 'plain', mode: 'raw', timestamp: '2026-10-25T09:00:00Z' },
      ],
    });
  });

  const row = (i) => document.querySelectorAll('#recent-list .r-item')[i];

  it('shows the result, the label and what was said, with no Correct', () => {
    const r = row(0);
    expect(r.querySelector('.r-txt').textContent).toBe('Short.');
    expect(r.querySelector('.r-meta').textContent).toContain('Command');
    expect(r.querySelector('.r-said').textContent).toBe('You said: make it shorter');
    expect(r.querySelector('.btn-correct-recent')).toBeNull();
    expect(row(1).querySelector('.btn-correct-recent')).not.toBeNull();
  });

  it('Copy original copies the replaced text', async () => {
    row(0).querySelector('.r-restore').click();
    await tick();
    await tick();
    expect(calls.filter((c) => c.cmd === 'write_clipboard').map((c) => c.args.text)).toEqual(['A much longer text.']);
  });
});
