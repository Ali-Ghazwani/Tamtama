/**
 * Paints the Overview pipeline (microphone, speech, text, output pills).
 */
import { getState } from '../../../core/store.js';
import { t } from '../../../i18n/index.js';
import { isAutoPasteEnabled, DEFAULT_HOTKEY } from '../../../core/defaults.js';
import { el } from '../../../core/dom.js';
import { resolveMicPillKey, resolveMicPillState, resolveOutputLabel, resolveSttPillState, resolveTextPillState } from './status-pills.js';
import { refreshHotkeyHealth, renderHotkeyKbd } from './hotkeys.js';

export function updateOverviewPipeline() {
  const cfg = getState().config || {};
  const ai = cfg.ai || {};
  const gen = cfg.general || {};

  const micVal = el('stage-mic-val');
  const micPill = el('stage-mic-pill');
  if (micVal || micPill) {
    const applyMicState = (devices, permissionState) => {
      if (micVal) {
        const audioIn = devices.find((d) => d.kind === 'audioinput' && d.label);
        if (audioIn?.label) {
          micVal.textContent = audioIn.label;
          micVal.title = audioIn.label;
        }
      }
      if (micPill) {
        const state = resolveMicPillState(devices, permissionState);
        const key = resolveMicPillKey(permissionState, state, devices);
        micPill.className = state.class;
        micPill.innerHTML = `<i class="led"></i><span data-i18n="${key}">${t(key)}</span>`;
      }
    };

    if (navigator?.permissions?.query) {
      navigator.permissions
        .query({ name: 'microphone' })
        .then((perm) => {
          if (navigator?.mediaDevices?.enumerateDevices) {
            return navigator.mediaDevices
              .enumerateDevices()
              .then((devices) => applyMicState(devices, perm.state))
              .catch(() => applyMicState([], perm.state));
          }
          applyMicState([], perm.state);
        })
        .catch(() => {});
    } else if (navigator?.mediaDevices?.enumerateDevices) {
      navigator.mediaDevices
        .enumerateDevices()
        .then((devices) => applyMicState(devices, 'prompt'))
        .catch(() => {});
    }
  }

  const sttVal = el('stage-stt-val');
  if (sttVal) sttVal.textContent = ai.sttModel || '—';

  const sttState = resolveSttPillState(ai);
  const sttPill = el('stage-stt-pill');
  if (sttPill) {
    sttPill.className = sttState.class;
    if (sttState.key) {
      sttPill.innerHTML = `<i class="led"></i><span data-i18n="${sttState.key}">${t(sttState.key)}</span>`;
    } else {
      // ai.sttProvider is unvalidated config content, not a fixed i18n key --
      // it must go through textContent, never be interpolated into innerHTML.
      sttPill.innerHTML = '<i class="led"></i><span id="stage-stt-provider"></span>';
      sttPill.querySelector('#stage-stt-provider').textContent = sttState.provider;
    }
  }

  const pipelineStatus = el('pipeline-status-text');
  if (pipelineStatus) {
    const statusKey = sttState.key ? 'dash.notReady' : 'dash.readyStandby';
    pipelineStatus.setAttribute('data-i18n', statusKey);
    pipelineStatus.textContent = t(statusKey);
  }

  // F16-51: a keyless first-run user was greeted with "Everything is
  // connected." Swap the headline's i18n KEY with the key state -- swapping the
  // attribute (rather than the text) keeps applyI18n's locale re-stamp correct.
  const subtitle = el('overview-subtitle');
  if (subtitle) {
    const subtitleKey = sttState.key ? 'dash.overviewNeedsKey' : 'dash.overviewSubtitle';
    if (subtitle.getAttribute('data-i18n') !== subtitleKey) {
      subtitle.setAttribute('data-i18n', subtitleKey);
      subtitle.textContent = t(subtitleKey);
    }
  }

  const textVal = el('stage-text-val');
  if (textVal) textVal.textContent = ai.textModel || '—';

  const textState = resolveTextPillState(ai);
  const textPill = el('stage-text-pill');
  if (textPill) {
    textPill.className = textState.class;
    if (textState.key) {
      textPill.innerHTML = `<i class="led"></i><span data-i18n="${textState.key}">${t(textState.key)}</span>`;
    } else {
      // ai.textProvider is unvalidated config content, not a fixed i18n key --
      // it must go through textContent, never be interpolated into innerHTML
      // (same contract as the STT stage above).
      textPill.innerHTML = '<i class="led"></i><span id="stage-text-provider"></span>';
      textPill.querySelector('#stage-text-provider').textContent = textState.provider;
    }
  }

  const sttLat = el('stage-stt-latency');
  if (sttLat) {
    const lat = getState().sttLatency;
    if (lat && typeof lat === 'number') {
      sttLat.textContent = t('set.latencyMs', { ms: lat });
      sttLat.style.display = 'inline';
    } else {
      sttLat.style.display = 'none';
    }
  }

  const textLat = el('stage-text-latency');
  if (textLat) {
    const lat = getState().textLatency;
    if (lat && typeof lat === 'number') {
      textLat.textContent = t('set.latencyMs', { ms: lat });
      textLat.style.display = 'inline';
    } else {
      textLat.style.display = 'none';
    }
  }

  const autoCopyPill = el('stage-output-pill');
  if (autoCopyPill) {
    const isAutoCopy = Boolean(cfg.voice?.autoCopy);
    const key = isAutoCopy ? 'dash.autoCopyOn' : 'dash.autoCopyOff';
    autoCopyPill.innerHTML = `<i class="led"></i><span data-i18n="${key}">${t(key)}</span>`;
  }

  const outputVal = el('stage-output-val');
  if (outputVal) {
    const autoPaste = isAutoPasteEnabled(gen);
    const key = resolveOutputLabel(autoPaste, Boolean(cfg.voice?.autoCopy), cfg.general?.saveRecents !== false);
    outputVal.textContent = t(key);
    outputVal.setAttribute('data-i18n', key);
  }

  refreshHotkeyHealth();

  const hotkey = cfg.voice?.hotkey || DEFAULT_HOTKEY;
  renderHotkeyKbd(el('overview-hotkey-kbd'), hotkey);
  renderHotkeyKbd(el('recent-empty-hotkey-kbd'), hotkey);
}
