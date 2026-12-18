/**
 * 5-State 44px Ultra-Compact Floating Widget controller for Tamtama.
 *
 * The entry of the widget window. The pill lives in sibling modules (state, view,
 * recording, engine, metering, health, window-size, voice-bridge, controls, icon,
 * listeners ...); this file boots them in order and re-exports the API the tests use.
 */
import { api, waitForTauri } from '../core/api.js';
import { setState } from '../core/store.js';
import { setLocale, t } from '../i18n/index.js';
import { applyTheme } from '../core/theme.js';
import { installBrowserZoomBlock } from '../core/disable-browser-zoom.js';
import { bindCapsuleControls, bindDockControls, bindPillKeys } from './controls.js';
import { syncEnterToggle } from './dock.js';
import { bindAudioHealthWatch, prewarmAtBoot } from './health.js';
import { bindIconInteractions } from './icon.js';
import { bindBackendListeners } from './listeners.js';
import { webDebugLog } from './log.js';
import { showErrorBadge, showIdleState } from './view.js';
import { initVoiceBridge } from './voice-bridge.js';

export { syncEnterToggle } from './dock.js';
export {
  armAutoStop,
  autoStopEnabled,
  autoStopSeconds,
  disarmAutoStop,
  ensureAutoStopEngine,
} from './engine.js';
export { bindAudioHealthWatch, releaseWarmMicIfKeyGone, rewarmAudioStack } from './health.js';
export {
  MAX_RECORDING_MS,
  RELEASE_TAIL_MS,
  bumpStartGeneration,
  noteTranscriptActivity,
  onAutoStopTrigger,
  requestStartRecording,
  showRecordingState,
} from './recording.js';
export {
  MAX_PROCESSING_MS,
  processingBudgetMs,
  showDoneState,
  showErrorBadge,
  showExpandedState,
  showIdleState,
  showProcessingState,
} from './view.js';
export { localizeBackendError } from './voice-bridge.js';
export { saveWidgetPosition, syncWindowSize } from './window-size.js';

async function bootWidget() {
  // F7-01b: the IPC bridge can arrive after page modules on a cold webview
  // (tauri-apps/tauri#1142 class). Waiting for it before the first fetch keeps
  // a lost race from silently booting with an empty config store — the state
  // that used to route soniox takes into the nonexistent sync upload.
  const bridgeUp = await waitForTauri();
  if (!bridgeUp) {
    // FS-306: with the bridge dead every invoke and listen below is a no-op
    // or a swallowed rejection -- the pill sat idle forever, silently. Badging
    // and stopping is the honest boot; nothing downstream can work.
    webDebugLog('boot=dead reason=bridge');
    await showErrorBadge(t('voice.coreUnavailable'));
    return;
  }
  let cfg = {};
  try {
    cfg = await api.config();
  } catch (e) {
    console.warn('Could not load config in widget:', e);
    try {
      cfg = await api.config();
    } catch (_) {
      // Routing no longer depends on the store (voice_status truth, F7-01a);
      // this only degrades theme/locale until the next broadcast heals it.
    }
  }

  setState({ config: cfg });
  applyTheme(cfg?.general?.theme || 'dark');
  // Interface size is deliberately NOT applied here. It is a control-panel
  // setting, and this window is a fixed 44px pill whose ring tooltips sit at
  // hard-coded pixel offsets -- scaling text inside that layout is how the
  // mic-halo clipping bug happened.
  setLocale(cfg?.general?.locale || 'en');
  syncEnterToggle();

  // R-08: a reloaded or crashed widget must not leave Escape held.
  api.setCancelHotkey?.(false)?.catch?.(() => {});

  initVoiceBridge();

  prewarmAtBoot().catch(() => webDebugLog('warm=skip reason=boot-error'));
  bindAudioHealthWatch();

  bindPillKeys();
  bindIconInteractions();
  bindCapsuleControls();
  bindDockControls();
  await bindBackendListeners();

  await showIdleState();
}

if (typeof window !== 'undefined') {
  installBrowserZoomBlock(window);
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', bootWidget);
  } else {
    bootWidget();
  }
}
