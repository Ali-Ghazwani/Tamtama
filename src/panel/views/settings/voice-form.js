/**
 * The Voice & AI form: filling it from config, saving it, and the
 * user-edited flags that keep a later save from overwriting other windows.
 */
import { renderReplacements } from '../replacements.js';
import { getState, setState } from '../../../core/store.js';
import { clampAutoStopSeconds } from '../../../audio/auto-stop.js';
import { formatVocabulary, normalizeVocabulary, parseVocabulary, MAX_VOCABULARY_TERMS, MAX_VOCABULARY_CHARS } from '../../vocabulary.js';
import { DEFAULT_HOTKEY } from '../../../core/defaults.js';
import { sttProviderSpokenLanguages, sttProviderAllowsAutoLanguage } from '../../../core/providers.js';
import { api } from '../../../core/api.js';
import { t, errorText } from '../../../i18n/index.js';
import { successToast, toast, errorToast } from '../../../components/toast.js';
import { el } from '../../../core/dom.js';
import { renderCommandHotkey } from './hotkeys.js';
import { selectProvider, syncKeyPageLink, syncModeKeyWarning, syncModelRetirementNote, syncProviderDependentUi } from './provider-ui.js';
import { readKeyField, refreshKeyPills, setKeyField } from './key-fields.js';
import { setVoiceDirty } from './dirty.js';
import { updateOverviewPipeline } from './overview.js';
import { scheduleAutoConnectionCheck } from './connection.js';

let voiceModeEdited = false;

// A-035: the same staged-form revert that voiceModeEdited guards against for
// the mode applies to the spoken language and the pill's auto-Enter switch —
// an unrelated save must not write a stale staged value over a change another
// window made in the meantime.
let voiceLangEdited = false;

/** Voice & AI page only, so tests can render just that form. */
export function populateVoiceFormValues() {
  renderReplacements();
  renderCommandHotkey();
  const cfg = getState().config || {};
  const ai = cfg.ai || {};
  const v = cfg.voice || {};

  // Voice & AI form
  const sttProv = el('cfg-stt-provider');
  if (sttProv) selectProvider(sttProv, ai.sttProvider);

  const sttMod = el('cfg-stt-model');
  if (sttMod) sttMod.value = ai.sttModel || '';

  const sttUrl = el('cfg-stt-url');
  if (sttUrl) sttUrl.value = ai.sttBaseUrl || '';

  setKeyField(el('cfg-stt-key'), ai.sttApiKey);

  const textProv = el('cfg-text-provider');
  if (textProv) selectProvider(textProv, ai.textProvider);

  const textMod = el('cfg-text-model');
  if (textMod) textMod.value = ai.textModel || '';

  const textUrl = el('cfg-text-url');
  if (textUrl) textUrl.value = ai.textBaseUrl || '';

  setKeyField(el('cfg-text-key'), ai.textApiKey);

  // Both pills, derived from the fields that were just filled above.
  refreshKeyPills();

  // Spoken Language Segment
  const spokenLang = v.defaultLang || 'auto';
  document.querySelectorAll('#seg-spoken-lang button').forEach((btn) => {
    btn.setAttribute('aria-pressed', String(btn.dataset.val === spokenLang));
  });

  // F19: Deepgram streaming cannot detect language (nova-3 `multi` excludes
  // Arabic), so auto really means "the model's default" — say so where the
  // choice is made.
  // HC-C6: gpt-live-transcribe returns no detected-language predictions at
  // all, so an explicit OpenAI-Realtime selection can never trigger
  // translation — the take delivers in the spoken language. Disclosed the
  // same way, by design.
  // Both are shown by syncLanguageWarning (inside syncProviderDependentUi).
  // The select, not the saved id: an id it no longer lists shows as Custom.
  applySpokenLangRule(ai.sttProvider);
  syncProviderDependentUi(sttProv?.value ?? ai.sttProvider, ai.sttModel);
  syncModelRetirementNote('text');
  syncKeyPageLink('text');

  // Default Mode Segment
  const mode = v.defaultMode || 'raw';
  document.querySelectorAll('#seg-default-mode button').forEach((btn) => {
    btn.setAttribute('aria-pressed', String(btn.dataset.val === mode));
  });

  syncModeKeyWarning();

  // Record Mode Segment
  const recMode = v.recordingMode || 'hold';
  document.querySelectorAll('#seg-record-mode button').forEach((btn) => {
    btn.setAttribute('aria-pressed', String(btn.dataset.val === recMode));
  });

  // Silence auto-stop toggle + seconds.
  const swAutoStop = el('sw-auto-stop');
  if (swAutoStop) swAutoStop.setAttribute('aria-checked', String(Boolean(v.autoStopEnabled !== false)));
  const autoStopInput = el('cfg-auto-stop-seconds');
  if (autoStopInput) autoStopInput.value = String(clampAutoStopSeconds(v.autoStopSeconds));

  const endpointProfile = v.sttEndpointProfile === 'live' ? 'live' : 'dictation';
  document.querySelectorAll('#seg-stt-endpoint-profile button').forEach((btn) => {
    btn.setAttribute('aria-pressed', String(btn.dataset.val === endpointProfile));
  });

  // A-037: the two-pass kill switch existed in the config engine with live
  // readers but no control anywhere — reachable only by hand-editing
  // config.json. (R-46 removed the Live streaming switch.)
  const swTwoPass = el('sw-two-pass');
  if (swTwoPass) swTwoPass.setAttribute('aria-checked', String(v.twoPassAuto !== false));

  // Absent (a config from before the field existed) renders the backend's
  // serde default, an empty list.
  const vocabBox = el('cfg-stt-vocabulary');
  if (vocabBox) vocabBox.value = formatVocabulary(v.sttVocabulary);
  updateVocabularyCount();

  // Hotkey displays
  const hotkey = v.hotkey || DEFAULT_HOTKEY;
  const hotkeyDisp = el('voice-hotkey-display');
  if (hotkeyDisp) hotkeyDisp.textContent = hotkey;

  // The form now shows the stored config, so no edit of the mode or the
  // spoken language is pending (Save, Discard, Reset and a config refresh all
  // land here).
  voiceModeEdited = false;
  voiceLangEdited = false;
  setVoiceDirty(false);
}

/**
 * V1: "Auto" is not offered while the chosen speech provider cannot detect the
 * language. `pick` is true when the user just switched provider: an Auto choice
 * then moves to the interface language (Arabic or English) instead of leaving
 * a selection the backend would refuse.
 */
export function applySpokenLangRule(provider, { pick = false } = {}) {
  const buttons = [...document.querySelectorAll('#seg-spoken-lang button')];
  if (!buttons.length) return;
  // V2: a model for one language (Cohere Transcribe Arabic) offers only that one.
  const only = sttProviderSpokenLanguages(provider);
  const isBlocked = (val) => (
    val === 'auto' ? !sttProviderAllowsAutoLanguage(provider) : Boolean(only) && !only.includes(val)
  );
  let pressedBlocked = false;
  buttons.forEach((b) => {
    const blocked = isBlocked(b.dataset.val);
    b.disabled = blocked;
    b.setAttribute('aria-disabled', String(blocked));
    if (blocked && b.getAttribute('aria-pressed') === 'true') pressedBlocked = true;
  });
  if (pressedBlocked && pick) {
    const target = only ? only[0] : (document.documentElement.lang === 'ar' ? 'ar' : 'en');
    buttons.forEach((b) => {
      b.setAttribute('aria-pressed', String(b.dataset.val === target));
    });
    voiceLangEdited = true;
  }
}

/**
 * F-02: the backend refuses to send a key to a host that is not a known
 * provider until the user confirms it in a native Windows dialog. It answers
 * `ENDPOINT_CONFIRM <slot> <host>`; ask, then save again (once per slot).
 */
export async function saveConfigConfirmingEndpoints(patch) {
  for (let attempt = 0; attempt < 3; attempt += 1) {
    try {
      return await api.saveConfig(patch);
    } catch (err) {
      const match = /^ENDPOINT_CONFIRM (stt|text) (\S+)$/.exec(String(err?.message ?? err));
      if (!match || attempt === 2) throw err;
      const confirmed = await api.confirmAiEndpoint(match[1], match[2]);
      if (!confirmed) throw new Error(t('set.endpointNotConfirmed', { host: match[2] }), { cause: err });
    }
  }
  throw new Error(t('set.endpointNotConfirmed', { host: '' }));
}

/**
 * L15: what the term list will hold once saved, against its caps. Terms past
 * a cap used to vanish with no word.
 */
export function updateVocabularyCount() {
  const out = el('vocab-count');
  const box = el('cfg-stt-vocabulary');
  if (!out || !box) return;
  const { terms, chars } = normalizeVocabulary(parseVocabulary(box.value));
  out.textContent = t('voice.vocabCount', {
    n: terms.length,
    max: MAX_VOCABULARY_TERMS,
    c: chars,
    cmax: MAX_VOCABULARY_CHARS,
  });
}

export async function saveVoiceAiSettings() {
  const sttProvider = el('cfg-stt-provider')?.value || 'groq';
  const sttModel = el('cfg-stt-model')?.value?.trim() || '';
  // A-036: empty means "unconfigured" — every preset provider applies its own
  // documented default downstream, and only Custom demands an explicit URL.
  // Substituting Groq's URL here silently repointed a cleared Custom provider
  // at Groq with the custom key attached.
  const sttBaseUrl = el('cfg-stt-url')?.value?.trim() || '';
  const sttApiKey = readKeyField(el('cfg-stt-key'));

  const textProvider = el('cfg-text-provider')?.value || 'groq';
  const textModel = el('cfg-text-model')?.value?.trim() || '';
  const textBaseUrl = el('cfg-text-url')?.value?.trim() || '';
  const textApiKey = readKeyField(el('cfg-text-key'));

  const spokenLangBtn = document.querySelector('#seg-spoken-lang button[aria-pressed="true"]');

  const modeBtn = document.querySelector('#seg-default-mode button[aria-pressed="true"]');
  const mode = modeBtn?.dataset?.val || 'raw';

  const recModeBtn = document.querySelector('#seg-record-mode button[aria-pressed="true"]');
  const recordMode = recModeBtn?.dataset?.val || 'hold';

  const hotkey = el('voice-hotkey-display')?.textContent || DEFAULT_HOTKEY;

  const autoStopEnabled = el('sw-auto-stop')?.getAttribute('aria-checked') === 'true';
  const autoStopSeconds = clampAutoStopSeconds(el('cfg-auto-stop-seconds')?.value);
  const endpointBtn = document.querySelector('#seg-stt-endpoint-profile button[aria-pressed="true"]');
  const sttEndpointProfile = endpointBtn?.dataset?.val === 'live' ? 'live' : 'dictation';
  const twoPassAuto = el('sw-two-pass')?.getAttribute('aria-checked') !== 'false';

  const patch = {
    ai: {
      sttProvider,
      sttModel,
      sttBaseUrl,
      sttApiKey,
      textProvider,
      textModel,
      textBaseUrl,
      textApiKey,
    },
    voice: {
      recordingMode: recordMode,
      hotkey,
      autoStopEnabled,
      autoStopSeconds,
      sttEndpointProfile,
      twoPassAuto,
    },
  };
  const vocabBox = el('cfg-stt-vocabulary');
  if (vocabBox) patch.voice.sttVocabulary = parseVocabulary(vocabBox.value);
  if (voiceModeEdited) {
    patch.voice.defaultMode = mode;
  }
  if (voiceLangEdited) {
    patch.voice.defaultLang = spokenLangBtn?.dataset?.val || 'auto';
  }

  try {
    const savedCfg = await saveConfigConfirmingEndpoints(patch);
    const prevCfg = getState().config || {};
    const newCfg = (savedCfg && typeof savedCfg === 'object' && Object.keys(savedCfg).length > 0)
      ? savedCfg
      : {
          ...prevCfg,
          ai: { ...prevCfg.ai, ...patch.ai },
          voice: { ...prevCfg.voice, ...patch.voice },
        };
    setState({ config: newCfg });
    populateVoiceFormValues();
    updateOverviewPipeline();
    // Clear stale status messages
    ['test-connections-status', 'test-stt-status', 'test-text-status'].forEach((id) => {
      const txt = el(id);
      if (txt) txt.textContent = '';
    });
    successToast(t('common.save'), t('set.saved'));
    // L15: say when the backend's caps or dedupe left terms out.
    const sentTerms = patch.voice.sttVocabulary;
    const keptTerms = newCfg?.voice?.sttVocabulary;
    if (Array.isArray(sentTerms) && Array.isArray(keptTerms) && keptTerms.length < sentTerms.length) {
      toast({
        title: t('voice.vocabulary'),
        desc: t('voice.vocabDropped', { n: sentTerms.length - keptTerms.length }),
        variant: 'warning',
      });
    }
    updateVocabularyCount();
    scheduleAutoConnectionCheck();
  } catch (err) {
    errorToast(t('set.errorSaving'), errorText(err));
  }
}

/** Called by the form's change handlers once the user touches the mode. */
export function markVoiceModeEdited() {
  voiceModeEdited = true;
}

/** Called by the form's change handlers once the user touches the language. */
export function markVoiceLangEdited() {
  voiceLangEdited = true;
}
