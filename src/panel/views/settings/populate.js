/**
 * Fills every settings form from the current config.
 */
import { parseVocabulary } from '../../vocabulary.js';
import { el } from '../../../core/dom.js';
import { populateVoiceFormValues, updateVocabularyCount } from './voice-form.js';
import { populateAppearanceFormValues } from './appearance-form.js';
import { hasUnsavedChanges } from './dirty.js';

/**
 * Repopulates both pages from the last-loaded config.
 *
 * Only safe to call when neither page has staged edits of its own -- initial
 * load, and the config-change handlers in main.js, which both check
 * hasUnsavedChanges() first. A Discard button must call the single-page
 * variant below instead: this repopulates the *other* page's fields too,
 * silently discarding whatever the user was mid-edit on there.
 */
export function populateFormValues() {
  populateVoiceFormValues();
  populateAppearanceFormValues();
}

/**
 * Terms the user just added from a corrected recent (Overview) are already
 * stored. While a settings page holds unsaved edits, the config-change handler
 * leaves the vocabulary box alone, and a later Save would write the box back
 * without those terms. So with staged edits the terms are appended to the box
 * (skipping ones already there, case-insensitively); the box is not marked
 * dirty by this, and without staged edits the handler repopulates it anyway.
 */
export function appendVocabularyToBox(terms) {
  if (!hasUnsavedChanges()) return;
  const box = el('cfg-stt-vocabulary');
  if (!box || !Array.isArray(terms)) return;
  const present = new Set(parseVocabulary(box.value).map((term) => term.toLowerCase()));
  const fresh = [];
  for (const raw of terms) {
    const term = String(raw ?? '').trim();
    if (!term || present.has(term.toLowerCase())) continue;
    present.add(term.toLowerCase());
    fresh.push(term);
  }
  if (fresh.length === 0) return;
  const kept = box.value.replace(/\s+$/, '');
  box.value = (kept ? `${kept}\n` : '') + fresh.join('\n');
  updateVocabularyCount();
}
