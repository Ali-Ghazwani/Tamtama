/**
 * API-key inputs: the stored-key sentinel, reading and writing the field,
 * and the key pills.
 */
import { t } from '../../../i18n/index.js';
import { el } from '../../../core/dom.js';

/**
 * Mirrors config::KEY_SENTINEL. get_config never sends a real API key any more,
 * so a stored key arrives as this marker. The field is left empty and the mask
 * is shown as a placeholder; sending the marker back means "unchanged".
 */
export const KEY_SENTINEL = '__tamtama_stored_key__';

export const KEY_CLEAR = '__tamtama_clear_key__';

/** Fills a key input: empty value plus a placeholder when a key is stored. */
export function setKeyField(input, stored) {
  if (!input) return;
  const isStored = stored === KEY_SENTINEL;
  input.value = isStored ? '' : stored || '';
  input.placeholder = isStored ? t('set.keyStored') : t('set.keyPlaceholder');
  input.dataset.stored = isStored ? 'true' : 'false';
  // A fresh call means a fresh session for this field -- any earlier explicit
  // Clear no longer applies to whatever state we are being set to now.
  delete input.dataset.explicitlyCleared;
  delete input.dataset.providerSwitched;
}

/**
 * A provider switch empties the key field. A key the panel knows about (the
 * sentinel) belongs to the old provider and is cleared on Save. A key this PC
 * cannot open reaches the panel as "" -- it is not cleared, so the backend
 * keeps it (H-14); only a new key or the Clear button replaces it.
 */
export function armKeyForNewProvider(input, storedKey) {
  input.value = '';
  input.placeholder = t('set.keyPlaceholder');
  if (storedKey === KEY_SENTINEL) {
    input.dataset.stored = 'clear';
    input.dataset.explicitlyCleared = 'true';
    // R-07: stays until the field is filled afresh (a save or a switch
    // back), so type-then-delete re-arms the clear, not the stored key.
    input.dataset.providerSwitched = 'true';
  } else {
    input.dataset.stored = 'false';
    delete input.dataset.explicitlyCleared;
    delete input.dataset.providerSwitched;
  }
}

/** Reads a key input back: an untouched stored key stays untouched. */
export function readKeyField(input) {
  if (!input) return '';
  if (input.dataset.stored === 'clear') return KEY_CLEAR;
  // Q-08: a pasted key often carries a newline or spaces (the backend trims too).
  const value = input.value.trim();
  if (input.dataset.stored === 'true' && value === '') return KEY_SENTINEL;
  return value;
}

/**
 * The one renderer for a connection pill's key-presence state.
 *
 * A stored key means configured, not connected. Painting this green from key
 * presence alone re-asserted "Connected" on every return to the page -- it
 * overwrote the red "Model not found" a real test had just produced, for a key
 * that may be wrong, a model that may not exist, and an endpoint never reached.
 * Green is earned by a passing test.
 */
function renderKeyPill(pill, hasKey) {
  if (!pill) return;
  pill.className = 'pill muted';
  const key = hasKey ? 'set.configured' : 'set.notConfigured';
  pill.innerHTML = `<i class="led"></i><span data-i18n="${key}">${t(key)}</span>`;
}

/** Whether this field currently represents a key that will exist after a save. */
function fieldHasKey(input) {
  const value = readKeyField(input);
  return value !== KEY_CLEAR && value !== '';
}

/**
 * Repaints both pills from the FORM rather than from saved config.
 *
 * Rendering them only inside populateVoiceFormValues meant a staged edit never
 * reached them: clearing a key emptied the field but left the pill asserting
 * "Configured" right beside it until the user saved. Editing a key also
 * invalidates any prior connection-test result, which is why this resets to
 * the muted state rather than preserving a green "Connected".
 */
export function refreshKeyPills() {
  const stt = el('cfg-stt-key');
  if (stt) renderKeyPill(el('stt-conn-pill'), fieldHasKey(stt));
  const text = el('cfg-text-key');
  if (text) renderKeyPill(el('text-conn-pill'), fieldHasKey(text));
}

export function refreshKeyPlaceholders() {
  ['cfg-stt-key', 'cfg-text-key'].forEach((id) => {
    const input = el(id);
    if (!input) return;
    if (input.dataset.stored === 'true') {
      setKeyField(input, KEY_SENTINEL);
    } else {
      const value = input.value;
      const clear = input.dataset.stored === 'clear';
      setKeyField(input, value);
      if (clear) {
        input.dataset.stored = 'clear';
        input.dataset.explicitlyCleared = 'true';
        input.placeholder = t('set.keyPlaceholder');
      }
    }
  });
}
