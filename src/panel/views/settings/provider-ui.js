/**
 * Provider-dependent form UI: notes, warnings, key-page link, and switching
 * the fields when the provider changes.
 */
import { getState } from '../../../core/store.js';
import { t } from '../../../i18n/index.js';
import { sttProviderIsExperimental, modelRetirement, sttProviderAllowsAutoLanguage, sttUsesEndpointProfile, sttUsesTwoPass, sttVocabularyMode, findPreset } from '../../../core/providers.js';
import { el } from '../../../core/dom.js';
import { armKeyForNewProvider, setKeyField } from './key-fields.js';

// A saved provider id the dropdown no longer offers would leave the select
// blank, and the next save would write 'groq' over the saved endpoint. Show it
// as Custom instead, so the URL, model and key are kept as they are.
function shownProvider(select, id) {
  const wanted = id || 'groq';
  return [...select.options].some((opt) => opt.value === wanted) ? wanted : 'custom';
}

export function selectProvider(select, id) {
  select.value = shownProvider(select, id);
}

/**
 * A-031: a rephrase default with no text key silently degrades every take to
 * verbatim -- say it where the fix (a Text key) is one segment away. Reads the
 * mode shown in the form and the backend's voice status, which this window
 * stores in refreshHotkeyHealth (the main window never ran voice.js, so the
 * status this needs used to be missing and the warning never showed).
 */
export function syncModeKeyWarning() {
  const warn = el('mode-key-warning');
  if (!warn) return;
  const mode = document.querySelector('#seg-default-mode button[aria-pressed="true"]')?.dataset?.val
    || getState().config?.voice?.defaultMode || 'raw';
  const needsKey = mode !== 'raw' && getState().voice?.textKeySet === false;
  warn.hidden = !needsKey;
  if (needsKey) warn.textContent = t('voice.needsTextKey');
}

/** Streaming providers that cannot detect the spoken language, and why. */
const NO_AUTO_LANGUAGE_WARNING = {
  deepgram: 'voice.deepgramAutoWarn',
  speechmatics: 'voice.speechmaticsAutoWarn',
};

/** H-12: the picked speech provider was never run against its live service. */
function syncExperimentalNote(provider) {
  const note = el('stt-experimental-note');
  if (note) note.hidden = !sttProviderIsExperimental(provider);
}

/**
 * Shows `note` with the text of `key`, or hides it (key null). The key stays
 * on the element, so applyI18n re-translates it when the interface language
 * changes, and `owner` is described by the note while it shows.
 */
function setNote(note, key, owner, args) {
  if (!note) return;
  note.hidden = !key;
  if (key) {
    note.dataset.i18n = key;
    if (args) note.dataset.i18nArgs = JSON.stringify(args);
    else delete note.dataset.i18nArgs;
    note.textContent = t(key, args);
    owner?.setAttribute('aria-describedby', note.id);
  } else {
    delete note.dataset.i18n;
    delete note.dataset.i18nArgs;
    note.textContent = '';
    owner?.removeAttribute('aria-describedby');
  }
}

/** A speech provider's limit the user should know before relying on it. */
const STT_PROVIDER_NOTE = {
  openrouter: 'voice.openrouterNote',
};

/**
 * The retirement note under a model field (`stt` or `text`): the date the
 * provider stops serving the typed model and the replacement it names.
 */
export function syncModelRetirementNote(slot) {
  const input = el(`cfg-${slot}-model`);
  const retirement = modelRetirement(input?.value);
  setNote(
    el(`${slot}-model-retire-note`),
    retirement ? 'set.modelRetiring' : null,
    input,
    retirement ? { date: retirement.date, replacement: retirement.replacement } : undefined,
  );
}

/**
 * The spoken-language warning for the picked provider and language: Deepgram
 * and Speechmatics cannot detect the language (F19); OpenAI Realtime reports
 * none, so an explicit choice never triggers translation (HC-C6).
 */
export function syncLanguageWarning(provider = el('cfg-stt-provider')?.value) {
  const pressed = document.querySelector('#seg-spoken-lang button[aria-pressed="true"]')?.dataset?.val;
  let key = null;
  if (pressed === 'auto' && NO_AUTO_LANGUAGE_WARNING[provider]) {
    key = NO_AUTO_LANGUAGE_WARNING[provider];
  } else if (provider === 'openai-realtime' && pressed && pressed !== 'auto') {
    key = 'voice.rtNoLangWarn';
  } else if (pressed && pressed !== 'auto' && !sttProviderAllowsAutoLanguage(provider)) {
    // Review P-02: a provider that detects no language (Deepgram, Speechmatics,
    // Cohere) is sent the pick as the language spoken, so the pick cannot ask
    // for a translation.
    key = 'voice.pickSpokenLangNote';
  }
  setNote(el('lang-streaming-warning'), key, el('seg-spoken-lang'));
}

/**
 * The one place every row and note that depends on the picked speech provider
 * is set (src/shared/provider-caps.json). The rule: a setting the provider does not
 * use is hidden and keeps its value; shared data (the vocabulary) stays
 * visible with a note saying this provider does not use it.
 */
export function syncProviderDependentUi(
  provider = el('cfg-stt-provider')?.value,
  model = el('cfg-stt-model')?.value,
) {
  const hide = (id, hidden) => {
    const row = el(id);
    if (row) row.hidden = hidden;
  };
  hide('row-stt-endpoint-profile', !sttUsesEndpointProfile(provider));
  hide('row-two-pass', !sttUsesTwoPass(provider, model));
  const vocabularyUsed = Boolean(sttVocabularyMode(provider, model));
  setNote(el('vocab-provider-note'), vocabularyUsed ? null : 'voice.vocabNotUsed', el('cfg-stt-vocabulary'));
  setNote(el('stt-provider-note'), STT_PROVIDER_NOTE[provider] || null, el('cfg-stt-provider'));
  syncModelRetirementNote('stt');
  syncLanguageWarning(provider);
  syncExperimentalNote(provider);
  syncKeyPageLink('stt');
}

/** A custom endpoint has no key page of its own, so its link is hidden. */
export function syncKeyPageLink(slot) {
  const link = el(`btn-${slot}-key-page`);
  const provider = el(`cfg-${slot}-provider`)?.value;
  if (link) link.hidden = !provider || provider === 'custom';
}

/**
 * The URL, model and key fields after a provider pick, for the `stt` or `text`
 * slot. Back to the saved provider, its saved URL, model and key return (P-07:
 * a saved Custom endpoint used to come back empty, a saved model as the
 * preset's). Any other provider gets its preset, assigned unconditionally
 * (F19: Custom's empty preset must clear the fields, not leave the previous
 * provider's URL and model ready to save under a provider that never owned
 * them), and the key field is armed for the new provider.
 */
export function switchProviderFields(select, slot, presets) {
  const prov = select.value;
  const ai = getState().config?.ai || {};
  const saved = {
    provider: ai[`${slot}Provider`],
    url: ai[`${slot}BaseUrl`],
    model: ai[`${slot}Model`],
    key: ai[`${slot}ApiKey`],
  };
  const backToSaved = prov === shownProvider(select, saved.provider);
  const urlInput = el(`cfg-${slot}-url`);
  const modelInput = el(`cfg-${slot}-model`);
  const preset = findPreset(presets, prov);
  if (backToSaved) {
    if (urlInput) urlInput.value = saved.url || '';
    if (modelInput) modelInput.value = saved.model || '';
  } else if (preset) {
    if (urlInput) urlInput.value = preset.baseUrl || '';
    if (modelInput) modelInput.value = preset.model || '';
  }
  const keyInput = el(`cfg-${slot}-key`);
  if (!keyInput) return;
  if (backToSaved) {
    // Restore the stored key rather than leave the field armed to delete a
    // key the detour never touched.
    setKeyField(keyInput, saved.key);
  } else {
    armKeyForNewProvider(keyInput, saved.key);
  }
}
