/**
 * Feature B: the "Corrections" editor on the Voice & AI page.
 *
 * Each change is saved at once (this group is not part of the page's Save
 * bar). Rust cleans what it stores (`normalize_replacements`), so the list
 * shown after a save is the list that applies.
 */

import { api } from '../../core/api.js';
import { getState, setState } from '../../core/store.js';
import { t, errorText } from '../../i18n/index.js';
import { errorToast } from '../../components/toast.js';
import { el } from '../../core/dom.js';


function voice() {
  return getState().config?.voice || {};
}

function rules() {
  return Array.isArray(voice().replacements) ? voice().replacements : [];
}

/** Saves a `voice` patch and paints the result; resolves to the saved voice or null. */
export async function saveVoicePatch(patch) {
  let saved = null;
  try {
    const reply = await api.saveConfig({ voice: patch });
    saved = reply?.voice || patch;
    const cfg = getState().config || {};
    setState({ config: { ...cfg, voice: { ...(cfg.voice || {}), ...saved } } });
  } catch (err) {
    errorToast(t('common.error'), errorText(err));
  }
  renderReplacements();
  return saved;
}

function saveRules(next) {
  return saveVoicePatch({ replacements: next });
}

function textInput(id, value, ariaKey, onChange) {
  const box = document.createElement('div');
  box.className = 'input repl-input';
  const input = document.createElement('input');
  input.id = id;
  input.value = value;
  input.dir = 'auto';
  input.spellcheck = false;
  input.autocomplete = 'off';
  input.setAttribute('aria-label', t(ariaKey));
  if (onChange) input.addEventListener('change', () => onChange(input.value));
  box.appendChild(input);
  return box;
}

function ruleRow(rule, index) {
  const row = document.createElement('div');
  row.className = 'repl-row';
  row.dataset.index = String(index);

  const sw = document.createElement('button');
  sw.type = 'button';
  sw.className = 'switch';
  sw.setAttribute('role', 'switch');
  sw.setAttribute('aria-checked', String(rule.enabled !== false));
  sw.setAttribute('aria-label', t('repl.ruleEnabled'));
  sw.addEventListener('click', () => {
    saveRules(rules().map((r, i) => (i === index ? { ...r, enabled: r.enabled === false } : r)));
  });
  row.appendChild(sw);

  const patch = (field) => (value) => {
    const next = rules().map((r, i) => (i === index ? { ...r, [field]: value.trim() } : r));
    // An emptied "heard" side removes the rule.
    saveRules(next.filter((r) => r.from));
  };
  row.appendChild(textInput(`repl-from-${index}`, rule.from || '', 'repl.from', patch('from')));
  const arrow = document.createElement('span');
  arrow.className = 'repl-arrow';
  arrow.setAttribute('aria-hidden', 'true');
  arrow.textContent = '→';
  row.appendChild(arrow);
  row.appendChild(textInput(`repl-to-${index}`, rule.to || '', 'repl.to', patch('to')));

  const remove = document.createElement('button');
  remove.type = 'button';
  remove.className = 'btn ghost';
  remove.textContent = t('repl.remove');
  remove.setAttribute('aria-label', `${t('repl.remove')}: ${rule.from}`);
  remove.addEventListener('click', () => saveRules(rules().filter((_, i) => i !== index)));
  row.appendChild(remove);
  return row;
}

function setSwitch(id, on) {
  el(id)?.setAttribute('aria-checked', String(Boolean(on)));
}

/** Paints the switches and the rule list from the stored config. */
export function renderReplacements() {
  const v = voice();
  setSwitch('sw-repl-loose', v.replaceLooseLetters !== false);
  setSwitch('sw-repl-prefixes', v.replaceArabicPrefixes);
  setSwitch('sw-vocab-llm', v.vocabularyToTextModel);
  setSwitch('sw-auto-learn', v.autoLearn);
  const list = el('repl-list');
  if (!list) return;
  const items = rules();
  list.replaceChildren(...items.map(ruleRow));
  const empty = el('repl-empty');
  if (empty) empty.hidden = items.length > 0;
}

/** Adds `from -> to` before the other rules (a newer correction wins a tie). */
export async function addReplacement(from, to) {
  const heard = String(from || '').trim();
  if (!heard) return null;
  const rest = rules().filter((r) => r.from.toLowerCase() !== heard.toLowerCase());
  return saveRules([{ from: heard, to: String(to || '').trim(), enabled: true }, ...rest]);
}

/** Undo for a learned rule: drops the rule for `from` (case-insensitive). */
export function removeReplacement(from) {
  const key = String(from || '').toLowerCase();
  return saveRules(rules().filter((r) => r.from.toLowerCase() !== key));
}

export function initReplacements() {
  el('sw-repl-loose')?.addEventListener('click', () => {
    saveVoicePatch({ replaceLooseLetters: voice().replaceLooseLetters === false });
  });
  el('sw-repl-prefixes')?.addEventListener('click', () => {
    saveVoicePatch({ replaceArabicPrefixes: !voice().replaceArabicPrefixes });
  });
  el('sw-auto-learn')?.addEventListener('click', () => {
    saveVoicePatch({ autoLearn: !voice().autoLearn });
  });
  el('sw-vocab-llm')?.addEventListener('click', () => {
    saveVoicePatch({ vocabularyToTextModel: !voice().vocabularyToTextModel });
  });
  el('btn-repl-add')?.addEventListener('click', async () => {
    const from = el('repl-new-from');
    const to = el('repl-new-to');
    if (!from?.value.trim()) {
      from?.focus();
      return;
    }
    const saved = await addReplacement(from.value, to?.value);
    if (saved) {
      from.value = '';
      if (to) to.value = '';
      from.focus();
    }
  });
  renderReplacements();
}
