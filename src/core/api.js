/**
 * API data layer for Tamtama.
 * Interacts with the Rust backend via Tauri IPC.
 */

const tauri = () => (typeof window !== 'undefined' ? window.__TAURI__ : undefined);

/**
 * Resolves once the Tauri IPC bridge (`window.__TAURI__`, core + event) is
 * injected, or false after the timeout. Tauri injects the global via an init
 * script, but a page module can win that race on a cold webview
 * (tauri-apps/tauri#1142 class); the first invoke() then throws "The Tamtama
 * core is not available" and — in the widget — a swallowed boot-fetch failure
 * left an empty config store that mis-routed takes (F7-01).
 */
export async function waitForTauri(timeoutMs = 5000, pollMs = 25) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    const bridge = tauri();
    if (bridge?.core?.invoke && bridge?.event?.listen) return true;
    await new Promise((resolve) => setTimeout(resolve, pollMs));
  }
  // F33: the timeout result needs BOTH capabilities. Reporting ready with
  // invoke alone booted the UI while every listen() stayed a no-op — config,
  // PTT and transcription events silently lost.
  return Boolean(tauri()?.core?.invoke && tauri()?.event?.listen);
}

// Tauri creates the config-declared windows before the setup hook runs
// `app.manage(Core)`, so a webview's first command can be rejected with
// "state not managed for field `core`" (field log: the boot voice_status and
// prewarm both failed). Those rejections mean "not ready yet", not "broken":
// retry them for a bounded boot window. Every other error is returned as is.
const UNMANAGED_STATE = /state not managed/i;
const UNMANAGED_RETRY_MS = 100;
const UNMANAGED_RETRIES = 50;

export async function invoke(command, args = {}) {
  const core = tauri()?.core;
  if (!core?.invoke) {
    throw new Error('The Tamtama core is not available.');
  }
  for (let attempt = 0; ; attempt += 1) {
    try {
      return await core.invoke(command, args);
    } catch (e) {
      const err = e instanceof Error ? e : new Error(String(e));
      if (attempt >= UNMANAGED_RETRIES || !UNMANAGED_STATE.test(err.message)) throw err;
      await new Promise((resolve) => setTimeout(resolve, UNMANAGED_RETRY_MS));
    }
  }
}

/** Emits an app event to every window. No-op outside Tauri. */
export async function emit(event, payload) {
  const ev = tauri()?.event;
  if (!ev?.emit) return;
  await ev.emit(event, payload);
}

/**
 * Emits an app event to specific windows only (A-039). Tauri's broadcast
 * `emit` also reaches the EMITTING window, so a widget broadcast of its own
 * stop/start announcements re-entered the widget's own PTT listener. Falls
 * back to no-op outside Tauri.
 */
export async function emitTo(targets, event, payload) {
  const ev = tauri()?.event;
  if (!ev?.emitTo) return;
  const list = Array.isArray(targets) ? targets : [targets];
  await Promise.all(list.map((target) => ev.emitTo(target, event, payload)));
}

export async function listen(event, handler) {
  const ev = tauri()?.event;
  if (!ev?.listen) return () => {};
  return ev.listen(event, (payload) => handler(payload.payload));
}

export const api = {
  // config
  config: () => invoke('get_config'),
  acknowledgeLoadWarning: () => invoke('acknowledge_load_warning'),
  saveConfig: (patch) => invoke('update_config', { patch }),
  clearRecents: () => invoke('clear_recents'),
  correctRecent: (id, text) => invoke('correct_recent', { id, text }),
  addVocabularyTerms: (terms) => invoke('add_vocabulary_terms', { terms }),
  resetSettings: () => invoke('reset_config'),
  // F-02: native Yes/No before a key goes to a host that is not a known provider.
  confirmAiEndpoint: (slot, host) => invoke('confirm_ai_endpoint', { slot, host }),
  openDataDir: () => invoke('open_data_dir'),
  openKeyPage: (provider) => invoke('open_key_page', { provider }),
  openReleasesPage: () => invoke('open_releases_page'),
  // Bounded numeric/status diagnostics only -- never audio or user text.
  debugLog: (line) => invoke('debug_log', { line }),

  // voice
  voiceStatus: () => invoke('voice_status'),
  // Feature A: `style` rides along only when the take's app rule set one.
  transcribe: (audio, mime, segment, mode, style = null) =>
    invoke('transcribe', { args: style ? { audio, mime, segment, mode, style } : { audio, mime, segment, mode } }),
  testConnection: () => invoke('test_connection'),
  autoCheckConnection: () => invoke('auto_check_connection'),
  testServiceConnection: (service) => invoke('test_service_connection', { service }),
  sttStreamStart: (preroll = null) => invoke('stt_stream_start', { preroll }),
  sttStreamChunk: (audio, sessionId = null) =>
    invoke('stt_stream_chunk', { audio, sessionId }),
  sttStreamFinish: ({ mode, segment, sessionId, style = null }) =>
    invoke('stt_stream_finish', style ? { mode, segment, sessionId, style } : { mode, segment, sessionId }),
  sttStreamCancel: (sessionId) => invoke('stt_stream_cancel', { sessionId }),
  cancelTranscription: () => invoke('cancel_transcription'),

  // window controls
  getWidgetPosition: () => invoke('get_widget_position'),
  startDragging: () => invoke('plugin:window|start_dragging'),
  setWidgetSize: (width, height) => invoke('set_widget_size', { width, height }),
  setWidgetBounds: (width, height, anchorRight = false, x = null, y = null) =>
    invoke('set_widget_bounds', { width, height, anchorRight, x, y }),
  setWidgetRing: (open, width, height) => invoke('set_widget_ring', { open, width, height }),
  showWidget: () => invoke('show_widget'),
  hideWidget: () => invoke('hide_widget'),
  isWidgetVisible: () => invoke('is_widget_visible'),
  showMain: () => invoke('show_main'),
  hideMain: () => invoke('hide_main'),
  minimizeMain: () => invoke('minimize_main'),
  maximizeMain: () => invoke('maximize_main'),
  hideMenu: () => invoke('hide_menu'),
  menuToggleRecord: () => invoke('menu_toggle_record'),
  menuCancelTake: () => invoke('menu_cancel_take'),
  menuSetMode: (mode) => invoke('menu_set_mode', { mode }),
  menuResetPosition: () => invoke('menu_reset_widget_position'),
  setAutostart: (enable) => invoke('set_autostart', { enable }),
  exitApp: () => invoke('exit_app'),
  readClipboard: () => invoke('read_clipboard'),
  // 2.4: `snapshot` ties the write to a clipboard snapshot (R-54).
  writeClipboard: (text, snapshot) =>
    invoke('write_clipboard', snapshot == null ? { text } : { text, snapshot }),
  clipboardSnapshot: () => invoke('clipboard_snapshot'),
  clipboardRestore: (id) => invoke('clipboard_restore', { id }),
  clipboardDiscard: (id) => invoke('clipboard_discard', { id }),
  injectPaste: () => invoke('inject_paste'),
  injectText: (text) => invoke('inject_text', { text }),
  injectEnter: (target = null) => invoke('inject_enter', { target }),
  pasteTextForTarget: (text) => invoke('paste_text_for_target', { text }),
  cancelInjection: () => invoke('cancel_injection'),
  setCancelHotkey: (active) => invoke('set_cancel_hotkey', { active }),
  captureActiveTarget: () => invoke('capture_active_target'),
  captureTakeTarget: () => invoke('capture_take_target'),
  seenAppNames: () => invoke('seen_app_names'),
  // Feature C: command mode.
  commandBegin: () => invoke('command_begin'),
  commandApply: (instruction) => invoke('command_apply', { instruction }),
  commandCancel: () => invoke('command_cancel'),
};
