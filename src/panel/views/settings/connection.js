/**
 * Connection tests (overall, speech, text), the status pills they paint,
 * and the debounced automatic check after a save.
 */
import { t, localizeBackendMessage, errorText } from '../../../i18n/index.js';
import { successToast, toast, errorToast } from '../../../components/toast.js';
import { api } from '../../../core/api.js';
import { setState } from '../../../core/store.js';
import { el } from '../../../core/dom.js';
import { updateOverviewPipeline } from './overview.js';
import { updateConnectionTestButtonsState } from './dirty.js';

export function connectionFieldOk(res, field) {
  return res?.[field] === true;
}

/**
 * R-14: one service's pill. Green only for a pass with a known model;
 * orange when the provider could not check the key (rate limit, timeout,
 * 5xx); red for every failure.
 */
function paintServicePill(pill, ok, state, modelKnown) {
  if (!pill) return;
  let cls = 'pill rec';
  let key = 'dash.error';
  if (ok && modelKnown === false) {
    key = 'set.modelNotFound';
  } else if (ok) {
    cls = 'pill ok';
    key = 'dash.connected';
  } else if (state === 'unverified') {
    cls = 'pill warn';
    key = 'set.notVerified';
  }
  pill.className = cls;
  pill.innerHTML = `<i class="led"></i><span data-i18n="${key}">${t(key)}</span>`;
}

/**
 * R-14: the toast colour for a test. `not_verified` is the backend's code
 * for "nothing failed, but nothing could be checked either".
 */
function connectionToastVariant(ok, errorCode, modelUnknown) {
  if (ok && !modelUnknown) return 'success';
  if (!ok && errorCode === 'not_verified') return 'warning';
  return 'error';
}

function connectionToast(title, desc, variant) {
  if (variant === 'success') successToast(title, desc);
  else if (variant === 'warning') toast({ title, desc, variant });
  else errorToast(title, desc);
}

/**
 * 3.2: after a save the panel checks the saved settings on its own. Rust
 * reads only what was saved and reuses its last answer while those settings
 * are unchanged; a burst of saves runs one check. A pass only turns the pills
 * green; a problem also says so.
 */
export const AUTO_CHECK_DELAY_MS = 1200;

let autoCheckTimer = null;

let autoCheckSeq = 0;

export function scheduleAutoConnectionCheck() {
  clearTimeout(autoCheckTimer);
  autoCheckTimer = setTimeout(runAutoConnectionCheck, AUTO_CHECK_DELAY_MS);
}

async function runAutoConnectionCheck() {
  autoCheckTimer = null;
  const seq = ++autoCheckSeq;
  let res;
  try {
    res = await api.autoCheckConnection();
  } catch {
    // The manual test reports errors; a background check stays quiet.
    return;
  }
  // A newer check owns the pills, and no key means nothing to report.
  if (seq !== autoCheckSeq || !res) return;
  const sttOk = connectionFieldOk(res, 'sttOk');
  const textOk = connectionFieldOk(res, 'textOk');
  // A service the check never reached keeps its pill as it was.
  if (sttOk || res.sttState) paintServicePill(el('stt-conn-pill'), sttOk, res.sttState, res.sttModelKnown);
  if (textOk || res.textState) paintServicePill(el('text-conn-pill'), textOk, res.textState, res.textModelKnown);
  const variant = connectionToastVariant(
    res.ok === true,
    res.errorCode,
    res.sttModelKnown === false || res.textModelKnown === false,
  );
  if (variant !== 'success') {
    connectionToast(t('set.autoCheckTitle'), localizeBackendMessage(res.message) || t('dash.error'), variant);
  }
}

export function populateModelDatalist(datalistId, models = [], maxItems = 100) {
  const datalist = el(datalistId);
  if (!datalist || !Array.isArray(models)) return;
  datalist.innerHTML = '';
  const bounded = models.slice(0, maxItems);
  for (const model of bounded) {
    if (!model || typeof model !== 'string') continue;
    const opt = document.createElement('option');
    opt.value = model;
    datalist.appendChild(opt);
  }
}

export async function runConnectionTest() {
  const btn = el('btn-test-connections');
  const statusTxt = el('test-connections-status');
  const sttPill = el('stt-conn-pill');
  const textPill = el('text-conn-pill');

  if (btn) btn.disabled = true;
  if (statusTxt) statusTxt.textContent = t('set.dualStatusTesting');
  if (sttPill) sttPill.className = 'pill muted';
  if (textPill) textPill.className = 'pill muted';

  try {
    const res = await api.testConnection();
    const sttOk = connectionFieldOk(res, 'sttOk');
    const textOk = connectionFieldOk(res, 'textOk');
    const sttModelKnown = res?.sttModelKnown;
    const textModelKnown = res?.textModelKnown;

    paintServicePill(sttPill, sttOk, res?.sttState, sttModelKnown);
    paintServicePill(textPill, textOk, res?.textState, textModelKnown);

    if (res?.sttModels?.length) {
      populateModelDatalist('cfg-stt-models-list', res.sttModels);
    } else if (res?.models?.length) {
      populateModelDatalist('cfg-stt-models-list', res.models);
    }
    if (res?.textModels?.length) {
      populateModelDatalist('cfg-text-models-list', res.textModels);
    } else if (res?.models?.length) {
      populateModelDatalist('cfg-text-models-list', res.models);
    }

    if (statusTxt) {
      statusTxt.textContent = localizeBackendMessage(res?.message) || (sttOk && textOk ? t('dash.connected') : t('dash.error'));
    }
    // != null, not truthiness: a sub-millisecond latency arrives as 0 and must
    // still light the pill.
    if (res?.sttLatency != null) {
      setState({ sttLatency: Number(res.sttLatency) });
      const latEl = el('stage-stt-latency');
      if (latEl) latEl.textContent = t('set.latencyMs', { ms: res.sttLatency });
      const latPill = el('stt-latency-pill');
      if (latPill) latPill.textContent = t('set.latencyMs', { ms: res.sttLatency });
    }
    if (res?.textLatency != null) {
      setState({ textLatency: Number(res.textLatency) });
      const latEl = el('stage-text-latency');
      if (latEl) latEl.textContent = t('set.latencyMs', { ms: res.textLatency });
      const latPill = el('text-latency-pill');
      if (latPill) latPill.textContent = t('set.latencyMs', { ms: res.textLatency });
    }
    updateOverviewPipeline();
    // Clear stale per-service hints: the overall result supersedes them.
    const s1 = el('test-stt-status');
    if (s1) s1.textContent = '';
    const s2 = el('test-text-status');
    if (s2) s2.textContent = '';
    // R-14: the toast follows the backend's overall verdict, so one failed
    // service is never reported green.
    const variant = connectionToastVariant(
      res?.ok === true,
      res?.errorCode,
      sttModelKnown === false || textModelKnown === false,
    );
    connectionToast(
      t('common.test'),
      localizeBackendMessage(res?.message) || t(variant === 'success' ? 'dash.connected' : 'dash.error'),
      variant,
    );
  } catch (err) {
    if (sttPill) {
      sttPill.className = 'pill rec';
      sttPill.innerHTML = `<i class="led"></i><span data-i18n="dash.error">${t('dash.error')}</span>`;
    }
    if (textPill) {
      textPill.className = 'pill rec';
      textPill.innerHTML = `<i class="led"></i><span data-i18n="dash.error">${t('dash.error')}</span>`;
    }
    if (statusTxt) statusTxt.textContent = `${t('dash.error')}: \u2066${localizeBackendMessage(err?.message || err)}\u2069`;
    errorToast(t('common.error'), errorText(err));
  } finally {
    // Re-evaluate button state against current isDirtyVoice rather than just
    // unconditionally enabling, so a concurrent dirty transition is respected.
    updateConnectionTestButtonsState();
  }
}

export async function runSttTest() {
  const btn = el('btn-test-stt');
  const statusTxt = el('test-stt-status');
  const pill = el('stt-conn-pill');
  if (btn) btn.disabled = true;
  if (statusTxt) statusTxt.textContent = t('set.dualStatusTesting');
  if (pill) pill.className = 'pill muted';

  try {
    const res = await api.testServiceConnection('stt');
    const ok = connectionFieldOk(res, 'sttOk');
    const modelKnown = res?.sttModelKnown;
    paintServicePill(pill, ok, res?.sttState, modelKnown);
    if (res?.sttModels?.length || res?.models?.length) {
      populateModelDatalist('cfg-stt-models-list', res.sttModels?.length ? res.sttModels : res.models);
    }
    if (res?.sttLatency != null) {
      setState({ sttLatency: Number(res.sttLatency) });
      const latPill = el('stt-latency-pill');
      if (latPill) latPill.textContent = t('set.latencyMs', { ms: res.sttLatency });
      const latEl = el('stage-stt-latency');
      if (latEl) latEl.textContent = t('set.latencyMs', { ms: res.sttLatency });
      updateOverviewPipeline();
    }
    if (statusTxt) statusTxt.textContent = localizeBackendMessage(res?.message) || (ok ? t('dash.connected') : t('dash.error'));
    if (ok) {
      // A successful test supersedes any stale overall/sibling status left by an
      // earlier partial run. The old guard string-matched localized text
      // ("No speech"/"No text"), which never matched in Arabic and left dead
      // text on screen; clear unconditionally instead.
      const overall = el('test-connections-status');
      if (overall) overall.textContent = '';
      const s2 = el('test-text-status');
      if (s2) s2.textContent = '';
    }
    const variant = connectionToastVariant(ok, res?.errorCode, modelKnown === false);
    connectionToast(
      t('set.sttTitle'),
      localizeBackendMessage(res?.message) || t(variant === 'success' ? 'dash.connected' : 'dash.error'),
      variant,
    );
  } catch (err) {
    if (pill) {
      pill.className = 'pill rec';
      pill.innerHTML = `<i class="led"></i><span data-i18n="dash.error">${t('dash.error')}</span>`;
    }
    if (statusTxt) statusTxt.textContent = `${t('dash.error')}: \u2066${localizeBackendMessage(err?.message || err)}\u2069`;
    errorToast(t('set.sttTitle'), errorText(err));
  } finally {
    updateConnectionTestButtonsState();
  }
}

export async function runTextTest() {
  const btn = el('btn-test-text');
  const statusTxt = el('test-text-status');
  const pill = el('text-conn-pill');
  if (btn) btn.disabled = true;
  if (statusTxt) statusTxt.textContent = t('set.dualStatusTesting');
  if (pill) pill.className = 'pill muted';

  try {
    const res = await api.testServiceConnection('text');
    const ok = connectionFieldOk(res, 'textOk');
    const modelKnown = res?.textModelKnown;
    paintServicePill(pill, ok, res?.textState, modelKnown);
    if (res?.textModels?.length || res?.models?.length) {
      populateModelDatalist('cfg-text-models-list', res.textModels?.length ? res.textModels : res.models);
    }
    if (res?.textLatency != null) {
      setState({ textLatency: Number(res.textLatency) });
      const latPill = el('text-latency-pill');
      if (latPill) latPill.textContent = t('set.latencyMs', { ms: res.textLatency });
      const latEl = el('stage-text-latency');
      if (latEl) latEl.textContent = t('set.latencyMs', { ms: res.textLatency });
      updateOverviewPipeline();
    }
    if (statusTxt) statusTxt.textContent = localizeBackendMessage(res?.message) || (ok ? t('dash.connected') : t('dash.error'));
    if (ok) {
      // Same supersede logic as runSttTest -- a successful test clears the
      // stale overall/sibling status rather than matching localized text.
      const overall = el('test-connections-status');
      if (overall) overall.textContent = '';
      const s1 = el('test-stt-status');
      if (s1) s1.textContent = '';
    }
    const variant = connectionToastVariant(ok, res?.errorCode, modelKnown === false);
    connectionToast(
      t('set.textTitle'),
      localizeBackendMessage(res?.message) || t(variant === 'success' ? 'dash.connected' : 'dash.error'),
      variant,
    );
  } catch (err) {
    if (pill) {
      pill.className = 'pill rec';
      pill.innerHTML = `<i class="led"></i><span data-i18n="dash.error">${t('dash.error')}</span>`;
    }
    if (statusTxt) statusTxt.textContent = `${t('dash.error')}: \u2066${localizeBackendMessage(err?.message || err)}\u2069`;
    errorToast(t('set.textTitle'), errorText(err));
  } finally {
    updateConnectionTestButtonsState();
  }
}
