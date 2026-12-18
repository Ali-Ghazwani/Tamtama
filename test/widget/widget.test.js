import { describe, it, expect, vi } from 'vitest';
import { readFileSync } from 'node:fs';
import { widgetFile, widgetFunction, widgetSource } from './widget-source.js';

const WIDGET_HTML = readFileSync('src/widget.html', 'utf8');
const WIDGET = widgetSource();
const WIDGET_CSS = readFileSync('src/styles/widget.css', 'utf8');

describe('ultra-compact floating widget layout and elements', () => {
  it('contains the idle circular mic button', () => {
    expect(WIDGET_HTML).toContain('id="widget-circle-btn"');
    expect(WIDGET_HTML).not.toContain('id="widget-collapsed"');
    expect(WIDGET_HTML).not.toContain('id="widget-dock-trigger"');
    expect(WIDGET_HTML).toContain('data-tauri-drag-region');
  });

  it('ships #widget-root hidden so it does not paint before boot (L-14)', () => {
    expect(WIDGET_HTML).toMatch(/<div id="widget-root"[^>]*hidden/);
  });

  it('localizes backend error messages into the UI language (L-16)', async () => {
    globalThis.window = globalThis.window || {};
    window.__TAURI__ = window.__TAURI__ || { core: { invoke: async () => ({}) } };
    const { localizeBackendError } = await import('../../src/widget/widget.js');
    const { setLocale, t } = await import('../../src/i18n/index.js');
    setLocale('ar');
    expect(localizeBackendError("Couldn't hear that clearly, please try again.")).toBe(t('voice.empty'));
    expect(localizeBackendError("No speech API key is configured.")).toBe(t('widget.missingKey'));
    expect(localizeBackendError("No speech-to-text base URL is configured.")).toBe(t('widget.missingKey'));
    expect(localizeBackendError("Custom local error")).toBe("Custom local error");
    setLocale('en');
  });

  it('contains elements for micro recording capsule and waveform', () => {
    for (const id of [
      'widget-capsule', 'capsule-mic-btn', 'capsule-wave', 'capsule-status', 'capsule-cancel-btn',
      'capsule-enter-btn',
    ]) {
      expect(WIDGET_HTML, `#${id} must exist in widget.html`).toContain(`id="${id}"`);
    }
  });

  it('wires the auto-enter quick toggle to a localized, stateful control', () => {
    // The pill toggle uses the enter glyph, mirrors its state through
    // aria-pressed, and gets its tip from the i18n dictionary (never native
    // static strings -- the ring buttons set the same precedent).
    expect(WIDGET_HTML).toMatch(/id="capsule-enter-btn"[^>]*aria-pressed="false"/);
    expect(WIDGET_HTML).toMatch(/id="capsule-enter-btn"[^>]*data-i18n-title="widget\.enterTip"/);
    expect(WIDGET_HTML).toMatch(/id="capsule-enter-btn"[\s\S]*?<use href="#i-enter"\/>/);
    expect(WIDGET_CSS).toMatch(/#capsule-enter-btn\[aria-pressed="true"\]/);
    expect(WIDGET_CSS).toMatch(/#capsule-enter-btn:disabled/);
    // The click handler must persist immediately -- an unsaved on-screen
    // state is exactly the unsaved-toggle trap.
    expect(widgetFile('controls.js')).toContain('saveConfig({ general: { autoEnter: next } })');
    expect(WIDGET).toContain('syncEnterToggle()');
  });

  it('contains elements for ultra-compact icon options dock with localized tooltips', () => {
    for (const id of [
      'widget-dock', 'btn-mode-rewrite', 'btn-mode-tech', 'btn-mode-struct', 'btn-open-settings',
    ]) {
      expect(WIDGET_HTML, `#${id} must exist in widget.html`).toContain(`id="${id}"`);
    }

    // Native title= is banned on ring buttons by the mic-ring design
    // (the unpublished mic-ring design brief, step 36); the .tip pill spans carry the localized
    // label instead, through the same data-i18n mechanism applyI18n already
    // uses for text content.
    expect(WIDGET_HTML).toContain('data-i18n="voice.modeRewrite"');
    expect(WIDGET_HTML).toContain('data-i18n="voice.modeTech"');
    expect(WIDGET_HTML).toContain('data-i18n="voice.modeStruct"');
    expect(WIDGET_HTML).toContain('data-i18n="common.settings"');

    // aria-label still carries the longer, screen-reader-appropriate form.
    expect(WIDGET_HTML).toContain('data-i18n-aria="widget.tooltipRewrite"');
    expect(WIDGET_HTML).toContain('data-i18n-aria="widget.tooltipTech"');
    expect(WIDGET_HTML).toContain('data-i18n-aria="widget.tooltipStruct"');
    expect(WIDGET_HTML).toContain('data-i18n-aria="widget.tooltipSettings"');
  });

  it('keeps the ring tooltip readable instead of clipping it', () => {
    // The .tip pill is the ONLY affordance naming 2 of the 5 ring buttons and
    // is `white-space:nowrap` inside a fixed 380px ring window whose body has
    // overflow:hidden. Today's English labels fit (longest ~84px), so this is a
    // guard: cap the pill and ellipsize, rather than let a longer label (or a
    // future translation) clip silently.
    const start = WIDGET_CSS.indexOf('.tip {');
    expect(start).toBeGreaterThan(-1);
    const block = WIDGET_CSS.slice(start, WIDGET_CSS.indexOf('}', start));
    expect(block).toMatch(/max-width:\s*\d+px/);
    expect(block).toMatch(/overflow:\s*hidden/);
    expect(block).toMatch(/text-overflow:\s*ellipsis/);
  });

  it('provides accessible live regions, shortcuts and visibility for widget', () => {
    // T7: live regions and keyboard shortcuts in widget.html
    const statusMatches = WIDGET_HTML.match(/role="status"/g) || [];
    expect(statusMatches.length).toBe(2);
    expect(WIDGET_HTML).toContain('aria-keyshortcuts="Shift+F10"');
    expect(WIDGET_HTML).toContain('role="timer"');

    // T7: tab order visibility in widget.css
    expect(WIDGET_CSS).toMatch(/\.ring-btn\s*\{[^}]*visibility:\s*hidden/);
    expect(WIDGET_CSS).toMatch(/\.mic-ring\.open\s+\.ring-btn\s*\{[^}]*visibility:\s*visible/);

    // T7: Shift+F10 keydown handler in widget.js
    const keys = widgetFile('controls.js');
    expect(keys).toContain('F10');
    expect(keys).toContain('showExpandedState');
  });

  it('does not contain bulky legacy elements in widget.html', () => {
    for (const id of ['vp-text', 'send-btn', 'lang-seg', 'mode-seg', 'vp-view-seg', 'vp-processed-side']) {
      expect(WIDGET_HTML, `#${id} should be removed from widget.html`).not.toContain(`id="${id}"`);
    }
  });

  it('has css rules for widget body transparency, micro capsule, and icon dock', () => {
    expect(WIDGET_CSS).toContain('body.widget-body');
    expect(WIDGET_CSS).toContain('.widget-circle-btn');
    expect(WIDGET_CSS).toContain('.widget-capsule');
    expect(WIDGET_CSS).toContain('.widget-dock');
    expect(WIDGET_CSS).toContain('.widget-icon-btn');
  });

  it('does not carry dead box styles on .ring (#widget-dock has display:contents)', () => {
    const ringBlockMatch = WIDGET_CSS.match(/\.ring\s*\{([^}]+)\}/);
    expect(ringBlockMatch).not.toBeNull();
    const ringBlock = ringBlockMatch[1];
    expect(ringBlock).not.toContain('background:');
  });

  it('supports drag regions on capsule and circular button', () => {
    expect(WIDGET_HTML).toContain('data-tauri-drag-region');
  });

  it('saveWidgetPosition stamps the coordinate space marker (C-4)', async () => {
    const calls = [];
    globalThis.window = globalThis.window || {};
    window.__TAURI__ = {
      core: {
        invoke: async (cmd, args) => {
          calls.push({ cmd, args });
          if (cmd === 'get_widget_position') return { x: 120, y: 340, space: 'logical' };
          return null;
        },
      },
    };
    const widget = await import('../../src/widget/widget.js');
    await widget.saveWidgetPosition();
    const saveCall = calls.find((c) => c.cmd === 'update_config');
    expect(saveCall).toBeDefined();
    // The blur path writes logical coords; it must stamp the same space marker
    // the Rust flush_widget_position writes, or a fresh install (marker "")
    // migrates the coords a second time on the next launch and shrinks them.
    expect(saveCall.args.patch).toEqual({
      general: { widgetX: 120, widgetY: 340, widgetPositionSpace: 'logical' },
    });
  });

  it('saveWidgetPosition never persists while the ring is expanded', async () => {
    // The OS window sits at the ring's displaced 380x260 origin while the
    // ring is open, and the restore only lands >=220ms after the close
    // animation starts. A blur in that window (alt-tab, clicking any app)
    // used to save the displaced origin, so the next launch restored a
    // position the user never chose and the puck drifted toward the edge
    // until it "disappeared".
    const calls = [];
    globalThis.window = globalThis.window || {};
    window.__TAURI__ = {
      core: {
        invoke: async (cmd, args) => {
          calls.push({ cmd, args });
          if (cmd === 'get_widget_position') return { x: 770, y: 390, space: 'logical' };
          return null;
        },
      },
    };
    document.body.innerHTML = '<div id="mic-ring" class="mic-ring open"></div><div id="widget-root"></div>';
    const widget = await import('../../src/widget/widget.js');
    await widget.showExpandedState();
    calls.length = 0;

    await widget.saveWidgetPosition();

    expect(calls.filter((c) => c.cmd === 'update_config')).toHaveLength(0);
    expect(calls.some((c) => c.cmd === 'get_widget_position')).toBe(false);
    // Leaving the expanded state makes saving legal again.
    await widget.showIdleState({ immediate: true });
    calls.length = 0;
    await widget.saveWidgetPosition();
    expect(calls.some((c) => c.cmd === 'update_config')).toBe(true);
  });

  it('imports syncWindowSize and supports RTL anchor sizing', async () => {
    document.body.innerHTML = '<div id="widget-root" class="w idle"></div>';
    document.documentElement.setAttribute('dir', 'rtl');
    const calls = [];
    globalThis.window = globalThis.window || {};
    window.__TAURI__ = {
      core: {
        invoke: async (cmd, args) => {
          calls.push({ cmd, args });
          if (cmd === 'voice_status') return { ready: true };
          if (cmd === 'get_config') return { general: { locale: 'ar', theme: 'dark' } };
          return null;
        },
      },
    };
    const widget = await import('../../src/widget/widget.js');
    // F16-63: resizing to the state already on the window is a no-op now, and
    // this file shares one module instance between tests -- normalise the state
    // first so the call under test provably resizes.
    await widget.syncWindowSize('idle');
    calls.length = 0;
    await widget.syncWindowSize('recording');
    expect(calls.some((c) => c.cmd === 'set_widget_bounds' || c.cmd === 'set_widget_size')).toBe(true);
  });

  it('collapses repeated per-partial resize requests into one IPC', async () => {
    // onPartial calls syncWindowSize('recording') on every partial — 10+ Hz is
    // possible, and each call costs a rAF, a forced layout and a window IPC.
    document.body.innerHTML = '<div id="widget-root" class="w recording"></div>';
    document.documentElement.setAttribute('dir', 'ltr');
    const calls = [];
    globalThis.window = globalThis.window || {};
    window.__TAURI__ = {
      core: {
        invoke: async (cmd, args) => {
          calls.push({ cmd, args });
          if (cmd === 'voice_status') return { ready: true };
          if (cmd === 'get_config') return { general: { locale: 'en', theme: 'dark' } };
          return null;
        },
      },
    };
    const widget = await import('../../src/widget/widget.js');
    const boundsCalls = () => calls.filter((c) => c.cmd === 'set_widget_bounds' || c.cmd === 'set_widget_size');
    // Normalise (no-op or not), then start the burst from a different state.
    await widget.syncWindowSize('processing');
    calls.length = 0;

    for (let i = 0; i < 12; i += 1) widget.syncWindowSize('recording');
    await new Promise((r) => setTimeout(r, 50));
    expect(boundsCalls().length, 'twelve identical requests must resize once').toBe(1);

    // A real transition is never swallowed by the dedupe.
    await widget.syncWindowSize('idle');
    expect(boundsCalls().length, 'a state change must still resize').toBe(2);
  });

  it('defines generous watchdog timeouts for recording and processing', async () => {
    const widget = await import('../../src/widget/widget.js');
    expect(widget.MAX_RECORDING_MS).toBeGreaterThanOrEqual(300000);
    expect(widget.MAX_PROCESSING_MS).toBeGreaterThanOrEqual(120000);
    expect(widget.processingBudgetMs(0)).toBe(widget.MAX_PROCESSING_MS);
    expect(widget.processingBudgetMs(10_000)).toBe(10_000 + widget.MAX_PROCESSING_MS);
    expect(widget.processingBudgetMs(300_000)).toBeGreaterThan(widget.MAX_PROCESSING_MS);
    expect(widget.processingBudgetMs(300_000)).toBe(300_000 + widget.MAX_PROCESSING_MS);
  });

  it('widget.html includes data-i18n-aria attributes on dock buttons', () => {
    expect(WIDGET_HTML).toContain('data-i18n-aria="widget.tooltipRaw"');
    expect(WIDGET_HTML).toContain('data-i18n-aria="widget.tooltipRewrite"');
    expect(WIDGET_HTML).toContain('data-i18n-aria="widget.tooltipTech"');
    expect(WIDGET_HTML).toContain('data-i18n-aria="widget.tooltipStruct"');
  });

  it('every aria-label in widget.html has data-i18n-aria', () => {
    const labels = [...WIDGET_HTML.matchAll(/aria-label="[^"]*"/g)];
    const withAria = [...WIDGET_HTML.matchAll(/aria-label="[^"]*"[^>]*data-i18n-aria=/g)];
    const withAriaAlt = [...WIDGET_HTML.matchAll(/data-i18n-aria="[^"]*"[^>]*aria-label=/g)];
    expect(labels.length).toBeGreaterThan(0);
    expect(withAria.length + withAriaAlt.length).toBeGreaterThanOrEqual(labels.length);
  });

  it('showDoneState does not say Copied when autoCopy is false', async () => {
    document.body.innerHTML = '<div id="done-text"></div><div id="widget-done"></div><div id="widget-circle-btn"></div><div id="widget-dock"></div><div id="widget-capsule"></div><div id="widget-processing"></div>';
    const { setState } = await import('../../src/core/store.js');
    setState({ config: { voice: { autoCopy: false, legacyCopiedAnnouncement: false } } });
    const widget = await import('../../src/widget/widget.js');
    await widget.showDoneState(4);
    expect(document.getElementById('done-text').textContent).not.toMatch(/Copied/i);
  });

  it('PTT up bumps start generation before stopRecording', () => {
    expect(widgetFile('listeners.js')).toMatch(/dir === 'stop' \|\| dir === 'up'\) \{\s*bumpStartGeneration\(\)/);
    expect(widgetFile('recording.js')).toContain('export async function requestStartRecording');
  });

  it('warm mic take still starts the level meter (C-1)', () => {
    // On a warm microphone `onStream` fires before `showRecordingState` flips
    // currentState to 'recording', so gating metering on that flag alone left
    // the capsule bars flat for every take after the first. onStream must stash
    // the stream and showRecordingState must consume that stash. Since the
    // persistent-engine rework
    // metering runs on the shared persistent audio engine: the take ensures
    // the engine exists against the stashed stream, then meters off it (the
    // engine is also what keeps the mic stream audible across takes).
    const showRec = widgetFunction('recording.js', 'export async function showRecordingState');
    expect(showRec).toMatch(/await ensureAutoStopEngine\(ws\.widgetActiveStream\)/);
    expect(showRec).toMatch(/startAudioMetering\(getMeterAnalyser\(\)\)/);
    const bridge = widgetFile('voice-bridge.js');
    const onStream = bridge.slice(
      bridge.indexOf('onStream: (stream) =>'),
      bridge.indexOf('onTranscribed:'),
    );
    expect(onStream).toMatch(/ws\.widgetActiveStream\s*=\s*stream/);
    expect(onStream).toMatch(/ensureAutoStopEngine\(stream\)/);
  });

  it('Reset position leaves a running take alone', () => {
    const src = widgetFile('listeners.js');
    const start = src.indexOf("listen('widget-reset-pos'");
    expect(start).toBeGreaterThan(-1);
    const body = src.slice(start, src.indexOf("listen('tamtama://locale'", start));
    const guard = body.indexOf('if (isTakeInProgress()) return;');
    expect(guard).toBeGreaterThan(-1);
    // The guard comes before anything that resizes the window or paints idle.
    expect(guard).toBeLessThan(body.indexOf('api.saveConfig'));
    expect(guard).toBeLessThan(body.indexOf('showIdleState()'));
  });

  it('widget-toggle-record announces start/stop on the ptt-mirror event so menu and panel mirrors track', () => {
    const src = widgetFile('listeners.js');
    const start = src.indexOf("listen('widget-toggle-record'");
    expect(start).toBeGreaterThan(-1);
    const body = src.slice(start, src.indexOf("listen('mode-changed'", start));
    // Hostile B4: announced on the MIRROR event via emitTo — emit_to reaches
    // the emitting window too, so the widget's own ptt event must never be
    // the announcement channel.
    expect(body).toMatch(/emitTo\(\['main', 'menu'\], 'tamtama:\/\/ptt-mirror'/);
    expect(body).not.toMatch(/'tamtama:\/\/ptt'/);
    expect(body).not.toMatch(/[^T]emit\('tamtama:\/\/ptt'/);
    expect(body.indexOf("requestStartRecording()")).toBeGreaterThan(-1);
    expect(
      body.indexOf("requestStartRecording()"),
    ).toBeLessThan(body.indexOf("emitTo(['main', 'menu'], 'tamtama://ptt-mirror'"));
  });

  it('requestStartRecording kicks startRecording before waiting on window resize', () => {
    // The first words of a take were lost because getUserMedia ran only after
    // voiceStatus IPC and syncWindowSize. Capture must start in the same turn
    // as the PTT, not after those awaits.
    const body = widgetFunction('recording.js', 'export async function requestStartRecording');
    expect(body.indexOf('startRecording({ pressedAt, kind })')).toBeGreaterThan(-1);
    expect(body.indexOf('startRecording({ pressedAt, kind })')).toBeLessThan(body.indexOf('showRecordingState'));
    // Nothing refreshes the status before the take kicks off — the stale
    // `ready` gate is handled by retrying a REPORTED refusal afterwards
    // (F15-01), not by pre-waiting on IPC.
    const beforeStart = body.slice(0, body.indexOf('startRecording({ pressedAt, kind })'));
    expect(beforeStart).not.toContain('refreshVoiceStatus');
  });

  it('does not create the widget in the Win32 topmost band', () => {
    const conf = JSON.parse(readFileSync('src-tauri/tauri.conf.json', 'utf8'));
    const widget = conf.app.windows.find((w) => w.label === 'widget');
    expect(widget.alwaysOnTop).toBe(false);
    const rust = readFileSync('src-tauri/src/window/zorder.rs', 'utf8');
    expect(rust).toMatch(/HWND_NOTOPMOST/);
    expect(rust).toMatch(/HWND_TOPMOST/);
    expect(rust).toMatch(/widget_should_be_topmost/);
    const main = readFileSync('src-tauri/src/main.rs', 'utf8');
    expect(main).toMatch(/sync_widget_z_order/);
  });

  it('warms the audio stack at boot for a configured install and never skips silently', () => {
    // A-025/A-026 (field): the permissions.query gate never fired under
    // WebView2, and its silent skip hid that for a month. The boot prewarm is
    // backend truth now (sttKeySet), every skip is logged with a reason, a
    // failed status fetch retries once, and the stack self-heals (rewarm +
    // health watch) because the field showed it dying silently between takes.
    const src = widgetSource();
    expect(src).toMatch(/typeof status\?\.sttKeySet !== 'boolean'/);
    expect(src).toMatch(/rewarmAudioStack\('boot'\)/);
    expect(src).toMatch(/warm=skip reason=/);
    expect(src).toMatch(/bindAudioHealthWatch\(\)/);
    expect(src).toMatch(/createStreamTap/);
    expect(src).not.toMatch(/navigator\.permissions/);
  });

  it('missing-key PTT opens the control panel without releasing the warm mic', () => {
    const body = widgetFunction('recording.js', 'export async function requestStartRecording');
    expect(body).toMatch(/showMain\(\)/);
    expect(body).toMatch(/tamtama:\/\/setup/);
    expect(body).not.toMatch(/releaseMicrophone\(\)/);
  });

  it('does not apply control-panel UI scale to the 44px widget', () => {
    expect(widgetSource()).not.toMatch(/applyUiScale/);
  });

  it('shows a recording discard control that is not display:none', () => {
    const cancel = WIDGET_HTML.match(/<button[^>]*id="capsule-cancel-btn"[^>]*>/);
    expect(cancel?.[0]).toBeDefined();
    expect(cancel[0]).not.toMatch(/style="display:none"/);
    expect(cancel[0]).toMatch(/data-i18n-aria="voice.cancelTake"/);
    expect(WIDGET_HTML).toMatch(/class="sep"[\s\S]*?id="capsule-cancel-btn"/);
  });

  it('recording discard calls cancelTake and does not stop-and-send', () => {
    const src = widgetFile('controls.js');
    const handler = src.slice(
      src.indexOf("el('capsule-cancel-btn')"),
      src.indexOf("el('proc-cancel-btn')"),
    );
    expect(handler).toMatch(/cancelTake\('cancel-button'\)/);
    expect(handler).toMatch(/showIdleState\(\)/);
    expect(handler).not.toMatch(/stopRecording\(\)/);
    expect(WIDGET_CSS).toMatch(/#capsule-cancel-btn/);
  });

  it('a state change during the ring-close bounce is not clobbered by the stale idle continuation', async () => {
    document.body.innerHTML = WIDGET_HTML;
    globalThis.window = globalThis.window || {};
    window.__TAURI__ = {
      core: {
        invoke: async (cmd) => {
          if (cmd === 'voice_status') return { ready: true };
          if (cmd === 'get_config') return {};
          return null;
        },
      },
    };
    const widget = await import('../../src/widget/widget.js');

    vi.useFakeTimers();
    try {
      const expandPromise = widget.showExpandedState();
      await vi.advanceTimersByTimeAsync(500);
      await expandPromise;

      const closePromise = widget.showIdleState(); // begins its 220ms wait
      // Something newer -- a fresh recording -- takes over mid-bounce.
      const recordPromise = widget.showRecordingState();
      await vi.advanceTimersByTimeAsync(500);
      await closePromise;
      await recordPromise;
    } finally {
      vi.useRealTimers();
    }

    // The recording state must still be showing -- the idle continuation
    // must have recognised it was superseded and returned without touching
    // visibility or window size.
    expect(document.getElementById('mic-ring').style.display).toBe('none');
    expect(document.getElementById('widget-capsule').style.display).not.toBe('none');
  });
});
