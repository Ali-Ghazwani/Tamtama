import { describe, it, expect, beforeEach, vi } from 'vitest';
import { invoke, emit, listen, api } from '../../src/core/api.js';

describe('api.js transport layer', () => {
  beforeEach(() => {
    globalThis.window = globalThis.window || {};
    delete window.__TAURI__;
  });

  describe('invoke', () => {
    it('throws when the Tauri core is not available', async () => {
      await expect(invoke('get_config')).rejects.toThrow('The Tamtama core is not available.');
    });

    it('forwards command and args to core.invoke and returns its result', async () => {
      const calls = [];
      window.__TAURI__ = {
        core: { invoke: async (cmd, args) => { calls.push({ cmd, args }); return { ok: true }; } },
      };
      const result = await invoke('update_config', { patch: { general: { theme: 'dark' } } });
      expect(result).toEqual({ ok: true });
      expect(calls).toEqual([{ cmd: 'update_config', args: { patch: { general: { theme: 'dark' } } } }]);
    });

    // Field log: the webview's first voice_status ran before setup() managed
    // Core ("state not managed for field `core`") and the boot prewarm skipped.
    it('retries while the backend state is not managed yet at boot', async () => {
      let calls = 0;
      window.__TAURI__ = {
        core: {
          invoke: async () => {
            calls += 1;
            if (calls < 3) {
              throw 'state not managed for field `core` on command `voice_status`. You must call `.manage()` before using this command';
            }
            return { sttKeySet: true };
          },
        },
      };
      await expect(invoke('voice_status')).resolves.toEqual({ sttKeySet: true });
      expect(calls).toBe(3);
    });

    it('gives up on unmanaged state after the boot window', async () => {
      vi.useFakeTimers();
      try {
        let calls = 0;
        window.__TAURI__ = {
          core: { invoke: async () => { calls += 1; throw 'state not managed for field `core`'; } },
        };
        const pending = expect(invoke('voice_status')).rejects.toThrow('state not managed');
        await vi.runAllTimersAsync();
        await pending;
        expect(calls).toBeGreaterThan(1);
        expect(calls).toBeLessThanOrEqual(51);
      } finally {
        vi.useRealTimers();
      }
    });

    it('does not retry ordinary command errors', async () => {
      let calls = 0;
      window.__TAURI__ = { core: { invoke: async () => { calls += 1; throw 'bad key'; } } };
      await expect(invoke('voice_status')).rejects.toThrow('bad key');
      expect(calls).toBe(1);
    });

    it('normalizes a non-Error rejection into an Error', async () => {
      window.__TAURI__ = { core: { invoke: async () => { throw 'plain string failure'; } } };
      await expect(invoke('get_config')).rejects.toThrow('plain string failure');
    });
  });

  describe('emit', () => {
    it('does not throw when Tauri is unavailable', async () => {
      // emit() used to read window.__TAURI__ directly rather than through
      // the same guarded tauri() helper invoke/listen use -- harmless in a
      // browser, but it meant this module could not be imported at all
      // outside one (a bare `typeof window` check first is what the guard
      // in api.js now does).
      await expect(emit('tamtama://notice', { title: 'hi' })).resolves.toBeUndefined();
    });

    it('forwards the event name and payload to the real emit', async () => {
      const calls = [];
      window.__TAURI__ = { event: { emit: async (event, payload) => { calls.push({ event, payload }); } } };
      await emit('tamtama://notice', { title: 'hi' });
      expect(calls).toEqual([{ event: 'tamtama://notice', payload: { title: 'hi' } }]);
    });
  });

  describe('listen', () => {
    it('returns a no-op unlisten function when Tauri is unavailable', async () => {
      const unlisten = await listen('tamtama://config', vi.fn());
      expect(typeof unlisten).toBe('function');
      expect(() => unlisten()).not.toThrow();
    });

    it('unwraps the Tauri event envelope before calling the handler', async () => {
      let registered;
      window.__TAURI__ = {
        event: { listen: async (event, fn) => { registered = { event, fn }; return () => {}; } },
      };
      const handler = vi.fn();
      await listen('tamtama://config', handler);
      expect(registered.event).toBe('tamtama://config');
      // Simulates the real Tauri event object shape: { payload: <actual data> }.
      registered.fn({ payload: { theme: 'dark' } });
      expect(handler).toHaveBeenCalledWith({ theme: 'dark' });
    });
  });

  describe('api object', () => {
    // FS-704: the old coverage loop asserted typeof === 'function' for
    // whatever happened to be on api -- a tautology that never read a single
    // command name. This table pins every wrapper to the exact backend
    // command it must invoke (menuResetPosition's wrapper name does NOT
    // match its command -- the class of drift the loop could never see).
    const COMMAND_TABLE = [
      ['config', 'get_config'],
      ['acknowledgeLoadWarning', 'acknowledge_load_warning'],
      ['saveConfig', 'update_config', [{}]],
      ['clearRecents', 'clear_recents'],
      ['correctRecent', 'correct_recent', ['id', 'text']],
      ['addVocabularyTerms', 'add_vocabulary_terms', [['x']]],
      ['resetSettings', 'reset_config'],
      ['confirmAiEndpoint', 'confirm_ai_endpoint', ['stt', 'gw.example']],
      ['openDataDir', 'open_data_dir'],
      ['openKeyPage', 'open_key_page', ['groq']],
      ['openReleasesPage', 'open_releases_page'],
      ['debugLog', 'debug_log', ['diag']],
      ['voiceStatus', 'voice_status'],
      ['transcribe', 'transcribe', ['a', 'b', 'c', 'd']],
      ['testConnection', 'test_connection'],
      ['autoCheckConnection', 'auto_check_connection'],
      ['testServiceConnection', 'test_service_connection', ['stt']],
      ['sttStreamStart', 'stt_stream_start'],
      ['sttStreamChunk', 'stt_stream_chunk', ['audio', 7]],
      ['sttStreamFinish', 'stt_stream_finish', [{ mode: 'raw', segment: 'en' }]],
      ['sttStreamCancel', 'stt_stream_cancel', [7]],
      ['cancelTranscription', 'cancel_transcription'],
      ['getWidgetPosition', 'get_widget_position'],
      ['startDragging', 'plugin:window|start_dragging'],
      ['setWidgetSize', 'set_widget_size', [44, 44]],
      ['setWidgetBounds', 'set_widget_bounds', [44, 44]],
      ['setWidgetRing', 'set_widget_ring', [true, 44, 44]],
      ['showWidget', 'show_widget'],
      ['hideWidget', 'hide_widget'],
      ['isWidgetVisible', 'is_widget_visible'],
      ['showMain', 'show_main'],
      ['hideMain', 'hide_main'],
      ['minimizeMain', 'minimize_main'],
      ['maximizeMain', 'maximize_main'],
      ['hideMenu', 'hide_menu'],
      ['menuToggleRecord', 'menu_toggle_record'],
      ['menuCancelTake', 'menu_cancel_take'],
      ['menuSetMode', 'menu_set_mode', ['raw']],
      ['menuResetPosition', 'menu_reset_widget_position'],
      ['setAutostart', 'set_autostart', [true]],
      ['exitApp', 'exit_app'],
      ['readClipboard', 'read_clipboard'],
      ['writeClipboard', 'write_clipboard', ['x']],
      ['clipboardSnapshot', 'clipboard_snapshot'],
      ['clipboardRestore', 'clipboard_restore', [1]],
      ['clipboardDiscard', 'clipboard_discard', [1]],
      ['injectPaste', 'inject_paste'],
      ['injectText', 'inject_text', ['x']],
      ['injectEnter', 'inject_enter'],
      ['pasteTextForTarget', 'paste_text_for_target', ['x']],
      ['cancelInjection', 'cancel_injection'],
      ['setCancelHotkey', 'set_cancel_hotkey', [true]],
      ['captureActiveTarget', 'capture_active_target'],
      ['captureTakeTarget', 'capture_take_target'],
      ['seenAppNames', 'seen_app_names'],
      ['commandBegin', 'command_begin'],
      ['commandApply', 'command_apply', ['make it shorter']],
      ['commandCancel', 'command_cancel'],
    ];

    it('the command table covers every wrapper on api', () => {
      const names = Object.keys(api);
      const covered = new Set(COMMAND_TABLE.map(([name]) => name));
      const uncovered = names.filter((name) => !covered.has(name));
      expect(
        uncovered,
        'a new api wrapper needs a row in COMMAND_TABLE (FS-704)',
      ).toEqual([]);
      expect(names.length).toBe(COMMAND_TABLE.length);
    });

    it.each(COMMAND_TABLE)(
      '%s invokes the %s command',
      async (name, command, args = []) => {
        const calls = [];
        window.__TAURI__ = {
          core: { invoke: async (cmd) => { calls.push(cmd); return { ok: true }; } },
        };
        await api[name](...args);
        expect(calls).toEqual([command]);
      },
    );

    it('does not still expose the removed setWidgetAlwaysOnTop wrapper', () => {
      expect(api.setWidgetAlwaysOnTop).toBeUndefined();
    });

    it('exposes real-time streaming wrappers calling corresponding commands', async () => {
      const calls = [];
      window.__TAURI__ = {
        core: { invoke: async (cmd, args) => { calls.push({ cmd, args }); return { ok: true }; } },
      };

      await api.sttStreamStart();
      expect(calls.pop()).toEqual({ cmd: 'stt_stream_start', args: { preroll: null } });
      // The take's pre-roll (base64 PCM16) rides inside the start call.
      await api.sttStreamStart('cHJlcm9sbA==');
      expect(calls.pop()).toEqual({ cmd: 'stt_stream_start', args: { preroll: 'cHJlcm9sbA==' } });

      // Session-scoped chunks: the id rides along when the take knows it,
      // and the connect window explicitly sends null (the backend routes
      // that to the active reservation).
      await api.sttStreamChunk('base64audio', 7);
      expect(calls.pop()).toEqual({ cmd: 'stt_stream_chunk', args: { audio: 'base64audio', sessionId: 7 } });

      await api.sttStreamChunk('base64audio');
      expect(calls.pop()).toEqual({ cmd: 'stt_stream_chunk', args: { audio: 'base64audio', sessionId: null } });

      await api.sttStreamFinish({ mode: 'raw', segment: 'en' });
      expect(calls.pop()).toEqual({ cmd: 'stt_stream_finish', args: { mode: 'raw', segment: 'en' } });

      await api.sttStreamCancel();
      expect(calls.pop()).toEqual({ cmd: 'stt_stream_cancel', args: {} });
    });

    it('sends the cancel session id explicitly, null included', async () => {
      const calls = [];
      window.__TAURI__ = {
        core: { invoke: async (cmd, args) => { calls.push({ cmd, args }); return null; } },
      };

      await api.sttStreamCancel(7);
      expect(calls.pop().args).toStrictEqual({ sessionId: 7 });

      // A take cancelled before its handshake produced an id: the backend
      // cancels a session that is still reserved. The key must be present.
      await api.sttStreamCancel(null);
      const args = calls.pop().args;
      expect(args).toStrictEqual({ sessionId: null });
      expect(Object.keys(args)).toEqual(['sessionId']);
    });
  });
});
