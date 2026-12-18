/**
 * Main window Control Panel controller for Tamtama.
 */
import { api, listen, emit, waitForTauri } from '../core/api.js';
import { DEFAULT_HOTKEY } from '../core/defaults.js';
import { setState, getState } from '../core/store.js';
import { setLocale, t, errorText, LOCALE_CHANGED_EVENT } from '../i18n/index.js';
import { applyTheme } from '../core/theme.js';
import { installBrowserZoomBlock } from '../core/disable-browser-zoom.js';
import {
  initSettings,
  updateOverviewPipeline,
  populateFormValues,
  populateVoiceFormValues,
  populateAppearanceFormValues,
  applyWidgetVisibility,
  runConnectionTest,
  hasUnsavedChanges,
  refreshHotkeyHealth,
  displayLoadWarning,
  noteMicAccess,
} from './views/settings.js';
import { getUserMediaWithin } from '../audio/mic-access.js';
import { createContextMenu } from '../components/context-menu.js';
import { toast, errorToast } from '../components/toast.js';
import {
  RECENTS_SYNC_EVENT,
  announceLearned,
  applyRecentsFromConfig,
  hydrateRecents,
  onRecentsSync,
  renderRecents,
  wireClearRecentsButton,
} from './recents.js';
import { el } from '../core/dom.js';

export { RECENTS_SYNC_EVENT, renderRecents };


let micTestStream = null;
let micAudioCtx = null;
let micAnimId = null;
/** Set before the await, so a second click cannot open a second stream. */
let micTestStarting = false;
/** Mirrors the widget's live take state, so the panel context menu can label
 *  Start/Stop recording correctly instead of always saying "Start". */
let panelRecording = false;

export function switchPage(pageName) {
  document.querySelectorAll('.rail .nav button, .dash-nav-btn').forEach((btn) => {
    const isTarget = btn.dataset.page === pageName || btn.dataset.tab === pageName;
    // aria-current has no "false" token; the attribute is removed instead.
    if (isTarget) {
      btn.setAttribute('aria-current', 'page');
      btn.setAttribute('aria-selected', 'true');
      btn.setAttribute('tabindex', '0');
    } else {
      btn.removeAttribute('aria-current');
      btn.setAttribute('aria-selected', 'false');
      btn.setAttribute('tabindex', '-1');
    }
  });

  // Visibility is driven by .page[data-active] in pages.css. Setting an inline
  // display here overrode that rule and made the stylesheet's own mechanism dead.
  document.querySelectorAll('.page, .tab-pane').forEach((page) => {
    const isTarget = page.id === `page-${pageName}` || page.id === `p-${pageName}` || page.id === `pane-${pageName}`;
    page.toggleAttribute('data-active', isTarget);
  });

  if (pageName !== 'overview') {
    // Nothing stopped the tester on navigation, so the microphone stayed open.
    stopMicTester();
  }

  if (pageName === 'overview') {
    updateOverviewPipeline();
  } else if (pageName === 'voice' || pageName === 'appearance') {
    // Re-populating resets the dirty flags, which would silently drop staged
    // edits (an API key typed but not saved) when switching pages and back.
    if (!hasUnsavedChanges()) populateFormValues();
  }
  refreshHotkeyHealth();
}

async function startMicTester() {
  const btn = el('btn-mic-tester-toggle');
  const meter = el('overview-mic-meter');

  // This is the toggle-off path: the button has a single handler.
  if (micTestStream) {
    stopMicTester();
    return;
  }
  // micTestStream is only assigned after the await below, so without this a
  // double click opened two streams and orphaned the first.
  if (micTestStarting) return;
  micTestStarting = true;

  try {
    micTestStream = await getUserMediaWithin({ audio: true }, t('voice.micTimeout'));
    noteMicAccess(true);
    if (!micTestStarting) {
      micTestStream.getTracks().forEach((t) => t.stop());
      micTestStream = null;
      return;
    }
    micAudioCtx = new (window.AudioContext || window.webkitAudioContext)();
    const src = micAudioCtx.createMediaStreamSource(micTestStream);
    const analyser = micAudioCtx.createAnalyser();
    analyser.fftSize = 64;
    src.connect(analyser);

    meter?.classList.add('live');
    if (btn) {
      btn.textContent = t('dash.stopMic');
      // A locale switch mid-test calls applyI18n(), which re-renders every
      // [data-i18n] element from its own attribute -- left at the static
      // "dash.testMic" the button would revert to "Test mic" while the
      // meter is still live.
      btn.setAttribute('data-i18n', 'dash.stopMic');
    }

    const bars = meter?.querySelectorAll('i');
    const data = new Uint8Array(analyser.frequencyBinCount);

    const render = () => {
      analyser.getByteFrequencyData(data);
      if (bars) {
        bars.forEach((bar, i) => {
          const val = data[i] || 0;
          const h = Math.max(4, Math.min(22, Math.round((val / 255) * 22)));
          bar.style.height = `${h}px`;
        });
      }
      micAnimId = requestAnimationFrame(render);
    };
    render();
  } catch (e) {
    console.warn('Microphone tester error:', e);
    // A denied prompt must not leave the tester wedged as "starting", and the
    // user must learn why the meter never moved.
    stopMicTester();
    const denied = ['NotAllowedError', 'NotFoundError', 'NotReadableError'].includes(e?.name);
    if (e?.name === 'NotAllowedError') noteMicAccess(false);
    errorToast(t('common.error'), denied ? t('voice.micDenied') : errorText(e));
  }
}

function stopMicTester() {
  micTestStarting = false;
  if (micAnimId) cancelAnimationFrame(micAnimId);
  micTestStream?.getTracks().forEach((t) => t.stop());
  micAudioCtx?.close?.();
  micTestStream = null;
  micAudioCtx = null;
  micAnimId = null;

  const btn = el('btn-mic-tester-toggle');
  const meter = el('overview-mic-meter');
  meter?.classList.remove('live');
  meter?.querySelectorAll('i').forEach((b) => { b.style.height = '4px'; });
  if (btn) {
    btn.textContent = t('dash.testMic');
    btn.setAttribute('data-i18n', 'dash.testMic');
  }
}

async function boot() {
  let cfg = {};
  try {
    if (await waitForTauri()) {
      cfg = await api.config();
    } else {
      console.warn('Tamtama core is not available; the panel starts with defaults.');
    }
  } catch (e) {
    console.warn('Could not load config:', e);
  }

  setState({ config: cfg });
  hydrateRecents(cfg);
  renderRecents();
  wireClearRecentsButton();
  document.addEventListener(RECENTS_SYNC_EVENT, onRecentsSync);
  // Times and mode labels are drawn from data, not data-i18n: redraw them in
  // the saved language below and after every later language switch.
  document.addEventListener(LOCALE_CHANGED_EVENT, renderRecents);

  const theme = cfg?.general?.theme || 'dark';
  const locale = cfg?.general?.locale || 'en';

  applyTheme(theme);
  setLocale(locale);

  // Initialize navigation
  document.querySelectorAll('.rail .nav button, .dash-nav-btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      const page = btn.dataset.page || btn.dataset.tab;
      if (page) switchPage(page);
    });
  });

  // ARIA tabs pattern: roving tabindex is handled in switchPage; arrow keys and
  // Home/End move focus and activate the tab, so the tab bar is keyboard-driven
  // rather than forcing a Tab through every tab.
  const tablist = document.querySelector('.nav[role="tablist"]');
  if (tablist) {
    tablist.addEventListener('keydown', (e) => {
      const tabs = Array.from(tablist.querySelectorAll('[role="tab"]'));
      if (!tabs.length) return;
      const current = Math.max(0, tabs.findIndex((t) => t.getAttribute('aria-selected') === 'true'));
      let next;
      if (e.key === 'ArrowRight' || e.key === 'ArrowDown') next = (current + 1) % tabs.length;
      else if (e.key === 'ArrowLeft' || e.key === 'ArrowUp') next = (current - 1 + tabs.length) % tabs.length;
      else if (e.key === 'Home') next = 0;
      else if (e.key === 'End') next = tabs.length - 1;
      else return;
      e.preventDefault();
      const page = tabs[next].dataset.page || tabs[next].dataset.tab;
      if (page) switchPage(page);
      tabs[next].focus();
    });
  }

  // Window titlebar buttons
  el('btn-win-min')?.addEventListener('click', () => {
    stopMicTester();
    api.minimizeMain().catch(() => {});
  });
  el('btn-win-max')?.addEventListener('click', () => api.maximizeMain().catch(() => {}));
  el('btn-win-close')?.addEventListener('click', () => {
    stopMicTester();
    api.hideMain().catch(() => {});
  });

  document.addEventListener('visibilitychange', () => {
    if (document.hidden) {
      stopMicTester();
    }
  });

  // Mic test toggle
  el('btn-mic-tester-toggle')?.addEventListener('click', startMicTester);

  // Initialize form controls and overview data
  initSettings();
  // L14: a mic plugged in or pulled out updates the Overview at once.
  navigator.mediaDevices?.addEventListener?.('devicechange', () => {
    if (document.getElementById('page-overview')?.hasAttribute('data-active')) {
      updateOverviewPipeline();
    }
  });
  updateOverviewPipeline();
  switchPage('overview');

  // Custom Context Menu for app root (including edit menu on inputs)
  createContextMenu({
    target: document.body,
    replaceNativeOnInputs: true,
    getState: () => ({
      isRecording: panelRecording,
      activeMode: getState().config?.voice?.defaultMode || 'raw',
      hotkey: getState().config?.voice?.hotkey || DEFAULT_HOTKEY,
    }),
    onAction: async (action, value) => {
      if (action === 'toggle-recording') {
        emit('widget-toggle-record');
      } else if (action === 'test-connections') {
        // The three dedicated buttons on the Voice & AI page disable
        // themselves while it is dirty, specifically so a test cannot run
        // against stored credentials while a just-typed, unsaved key sits
        // in the form claiming to be untested. This menu item has no
        // standing disabled state to mirror that with, so it checks at
        // click time instead.
        if (hasUnsavedChanges()) {
          toast({ title: t('set.saveFirst'), variant: 'error' });
        } else {
          await runConnectionTest();
        }
      } else if (action === 'open-logs') {
        try {
          await api.openDataDir();
        } catch (e) {
          errorToast(t('common.error'), errorText(e));
        }
      }
    },
  });

  // Mirror the widget's recording state so the panel context menu (and the
  // Start/Stop label it renders) reflects a take in progress, not a stale
  // "Start recording". The widget owns recording; this window only mirrors.
  const mirrorPtt = (state) => {
    const dir = typeof state === 'string' ? state : state?.state || state;
    if (dir === 'start' || dir === 'down') panelRecording = true;
    else if (dir === 'stop' || dir === 'up') panelRecording = false;
    else if (dir === 'toggle') panelRecording = !panelRecording;
  };
  await listen('tamtama://ptt', mirrorPtt);
  // Hostile B4: the widget announces its own takes on the mirror name — its
  // ptt event cannot be reused because emit_to reaches the emitter too.
  await listen('tamtama://ptt-mirror', mirrorPtt);

  // Completed transcriptions: the payload is a broadcast any webview can
  // fire, so it is untrusted here (HSA-009). Rust persists the take at the
  // emit site BEFORE this event arrives; this listener only refetches the
  // backend-owned list and renders that — never the event payload.
  await listen('tamtama://transcription-completed', async () => {
    try {
      const updated = await api.config();
      if (Array.isArray(updated?.recents)) {
        applyRecentsFromConfig(updated);
      }
    } catch (_) {}
  });

  // Listen for config changes from backend or menu
  // Notices raised in the widget window have nowhere to render there, so they
  // arrive here instead.
  // Two names: 'tamtama://notice' is Rust's broadcast (the widget hears it
  // too); 'tamtama://panel-notice' is the renderer's, which only this window
  // listens to so the widget never hears its own notice (H3).
  const showNotice = (payload) => {
    if (!payload?.title) return;
    // Rust-emitted notices (e.g. the cross-language key warning) carry i18n
    // keys; frontend-emitted ones carry already-localised literals. t() passes
    // a non-key literal through unchanged, so resolving here is safe for both.
    toast({
      title: t(payload.title),
      desc: t(payload.desc || '') || '',
      // Feature B: Rust notices are all "info" to the widget; `severity`
      // colours this toast.
      variant: payload.severity || payload.variant || 'info',
    });
  };
  await listen('tamtama://notice', showNotice);

  // Feature B (6.7): a rule learned from an edit in another app. The payload
  // is a broadcast any webview can fire, so only rules the stored config
  // really holds are announced.
  await listen('tamtama://correction-learned', async (payload) => {
    const claimed = Array.isArray(payload) ? payload : [];
    try {
      const cfg = await api.config();
      const stored = Array.isArray(cfg?.voice?.replacements) ? cfg.voice.replacements : [];
      announceLearned(claimed.filter((r) => stored.some((s) => s.from === r?.from && s.to === r?.to)));
    } catch (_) {}
  });
  await listen('tamtama://panel-notice', showNotice);

  // The widget was shown or hidden from any window (tray, widget, this one).
  await listen('tamtama://widget-visibility', (event) => {
    const visible = event?.payload ?? event;
    if (typeof visible === 'boolean') applyWidgetVisibility(visible);
  });

  await listen('tamtama://setup', () => {
    switchPage('voice');
  });

  await listen('tamtama://config', async () => {
    try {
      const updated = await api.config();
      setState({ config: updated });
      refreshHotkeyHealth();
      // Appearance never stages, so a change made in another window (tray,
      // widget) shows here at once. Voice & AI keeps a staged edit until the
      // user saves or discards it.
      populateAppearanceFormValues();
      if (!hasUnsavedChanges()) populateVoiceFormValues();
      // F16-55: the Overview device/permission poll (permissions.query +
      // enumerateDevices) must not fire for a pane the user cannot see -- this
      // listener runs for every completed dictation and every widget move.
      // Skipping while hidden is free: switchPage('overview') re-runs the
      // pipeline the moment the pane becomes visible again.
      if (document.getElementById('page-overview')?.hasAttribute('data-active')) {
        updateOverviewPipeline();
      }
      displayLoadWarning();
      // Reset writes recents: []. Do not hydrate a non-empty payload here:
      // a settings save can race an in-flight recents persist and would
      // replace the just-added take with the previous disk snapshot.
      if (Array.isArray(updated?.recents) && updated.recents.length === 0) {
        applyRecentsFromConfig(updated);
      }
    } catch (_) {}
  });
}

if (typeof window !== 'undefined') {
  installBrowserZoomBlock(window);
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', boot);
  } else {
    boot();
  }
}
