/**
 * Overview recent dictations (with in-app correction: the user may fix a take
 * here and then choose which of the typed terms join the vocabulary; nothing
 * outside Tamtama is read). Shared so Reset can clear the list without a
 * circular import through main.js. Persistence is NOT here: the append
 * happens in Rust at the single emit site (HSA-009), so this module only
 * hydrates, renders, and clears — a forged completion event has no write
 * to ride in this window. A user correction goes to its own main-window-only
 * Rust command (correct_recent), never through a config patch.
 */
import { api } from '../core/api.js';
import { t, errorText } from '../i18n/index.js';
import { getState } from '../core/store.js';
import { errorToast, successToast, toast } from '../components/toast.js';
import { writeClipboardText } from '../core/clipboard.js';
import { suggestTerms } from './vocab-suggest.js';
import { appendVocabularyToBox } from './views/settings.js';
import { removeReplacement } from './views/replacements.js';
import { el } from '../core/dom.js';


const MAX_RECENTS = 20;
const MAX_RECENT_CHARS = 4000;

let recentDictations = [];

/** R-32: a saved take cut to the cap ends with an ellipsis and says so. */
function clipRecentMarked(s) {
  const raw = String(s || '');
  if ([...raw].length <= MAX_RECENT_CHARS) return { text: raw, cut: false };
  return { text: `${[...raw].slice(0, MAX_RECENT_CHARS - 1).join('')}\u2026`, cut: true };
}

function clipRecentText(s) {
  const raw = String(s || '');
  if (raw.length <= MAX_RECENT_CHARS) return raw;
  let out = '';
  let n = 0;
  for (const ch of raw) {
    if (n >= MAX_RECENT_CHARS) break;
    out += ch;
    n += 1;
  }
  return out;
}

/** Rust appends RFC 3339 (UTC) so the stored entry is locale-independent
 *  data; the wall-clock display time is formatted at draw time, in the
 *  panel's current locale, so a language switch redraws it. Legacy preformatted timestamps from older installs
 *  render byte-for-byte unchanged. */
function formatTimestamp(ts) {
  if (typeof ts !== 'string' || !/^\d{4}-\d{2}-\d{2}T/.test(ts)) return ts;
  const d = new Date(ts);
  if (Number.isNaN(d.getTime())) return ts;
  return d.toLocaleTimeString(document.documentElement.lang === 'ar' ? 'ar-u-nu-latn' : 'en', {
    hour: '2-digit',
    minute: '2-digit',
  });
}

export function hydrateRecents(cfg) {
  if (!Array.isArray(cfg?.recents)) {
    recentDictations = [];
    return;
  }
  // F12: a hand-edited or corrupt config may hold nulls or plain strings;
  // only real entry objects survive hydration — a throw here aborts the
  // panel's boot before settings and navigation are wired.
  recentDictations = cfg.recents
    .filter((d) => d !== null && typeof d === 'object' && !Array.isArray(d))
    .slice(0, MAX_RECENTS)
    .map((d) => {
      const text = clipRecentMarked(d.text || d.transcript || '');
      const transcript = clipRecentMarked(d.transcript || '');
      const item = {
        id: String(d.id || `${Date.now()}${Math.random().toString(36).slice(2)}`),
        text: text.text,
        transcript: transcript.text,
        mode: d.mode || 'raw',
        timestamp: d.timestamp ?? '',
      };
      if (d.truncated === true || text.cut || transcript.cut) item.truncated = true;
      // Feature C: a command keeps what the user said and the text it replaced.
      if (d.mode === 'command') {
        item.instruction = typeof d.instruction === 'string' ? d.instruction : '';
        item.original = typeof d.original === 'string' ? d.original : '';
      }
      return item;
    });
}

export function applyRecentsFromConfig(cfg) {
  hydrateRecents(cfg);
  renderRecents();
}

/** Reset (and tests) sync the Overview list from the config that was just written. */
export const RECENTS_SYNC_EVENT = 'tamtama:recents-sync';

export function onRecentsSync(ev) {
  applyRecentsFromConfig(ev?.detail || { recents: [] });
}

/**
 * Empty the Overview list immediately, before reset_config's empty list
 * lands. Nothing to fence anymore: no JS path writes the list (HSA-009),
 * so the reset cannot be overtaken by a stale save.
 */
export async function beginRecentsReset() {
  recentDictations = [];
  renderRecents();
}

/**
 * Clear the recent list without touching the stored API keys. The only other
 * path that empties it ("Reset to defaults") also wipes both keys, which is far
 * more than a user who wants to purge dictated text should have to give up.
 */
export async function clearRecents() {
  recentDictations = [];
  renderRecents();
  try {
    await api.clearRecents();
  } catch (e) {
    // M13: the list is still on disk, and the next take would bring it back.
    // Say so and show what is really stored instead of an empty list.
    errorToast(t('dash.clearRecentsFailed'), errorText(e));
    try {
      applyRecentsFromConfig(await api.config());
    } catch (_) {
      // The config could not be read either; the toast already says it failed.
    }
  }
}

/** Wire the Overview "Clear" button once. Idempotent across boots/re-renders.
 *
 * Destructive action, so it takes two clicks: the first arms the button
 * (danger styling + a confirm label) for 2.5 s, the second purges. A native
 * confirm() would need a dialog this window does not otherwise use.
 */
export function wireClearRecentsButton() {
  const btn = el('btn-clear-recents');
  if (!btn || btn.dataset.wired) return;
  btn.dataset.wired = '1';
  let armTimer = null;
  const disarm = () => {
    btn.dataset.armed = '';
    btn.classList.remove('danger');
    btn.textContent = t('dash.clearRecents');
  };
  btn.addEventListener('click', () => {
    if (btn.dataset.armed === '1') {
      clearTimeout(armTimer);
      disarm();
      clearRecents().catch(() => {});
      return;
    }
    btn.dataset.armed = '1';
    btn.classList.add('danger');
    btn.textContent = t('dash.confirmClearRecents');
    armTimer = setTimeout(disarm, 2500);
  });
}

/** The vocabulary the backend currently holds, as far as the panel knows. */
function currentVocabulary() {
  const stored = getState().config?.voice?.sttVocabulary;
  return Array.isArray(stored) ? stored : [];
}

/**
 * "Add to vocabulary" chips under a corrected row. Every term starts checked;
 * nothing reaches the vocabulary until the Add button is pressed.
 */
function buildTermsPanel(terms) {
  const panel = document.createElement('div');
  panel.className = 'r-terms';
  panel.setAttribute('role', 'group');
  panel.setAttribute('aria-label', t('dash.addTerms'));

  const label = document.createElement('span');
  label.className = 'r-terms-lbl';
  label.textContent = t('dash.addTerms');
  panel.appendChild(label);

  const addBtn = document.createElement('button');
  addBtn.type = 'button';
  addBtn.className = 'btn primary r-add-terms';
  addBtn.textContent = t('dash.addTermsBtn');
  addBtn.setAttribute('data-i18n', 'dash.addTermsBtn');

  const boxes = terms.map((term) => {
    const chip = document.createElement('label');
    chip.className = 'r-chip';
    const box = document.createElement('input');
    box.type = 'checkbox';
    box.checked = true;
    box.value = term;
    box.addEventListener('change', () => {
      addBtn.disabled = !boxes.some((b) => b.checked);
    });
    const text = document.createElement('span');
    text.className = 'r-chip-txt';
    text.textContent = term;
    chip.append(box, text);
    panel.appendChild(chip);
    return box;
  });
  panel.appendChild(addBtn);

  addBtn.addEventListener('click', async () => {
    const checked = boxes.filter((b) => b.checked).map((b) => b.value);
    if (checked.length === 0) return;
    addBtn.disabled = true;
    let added;
    try {
      added = await api.addVocabularyTerms(checked);
    } catch (e) {
      errorToast(t('common.error'), errorText(e));
      addBtn.disabled = false;
      return;
    }
    const list = Array.isArray(added) ? added : [];
    if (list.length === 0) {
      errorToast(t('dash.vocabFull'));
    } else {
      successToast(t('dash.termsAdded', { n: list.length, count: list.length }));
      appendVocabularyToBox(list);
    }
    panel.remove();
  });

  return panel;
}

function buildRecentRow(d, draft) {
  const item = document.createElement('div');
  item.className = 'row r-item';
  item.dataset.id = d.id;

  const left = document.createElement('div');
  left.className = 'lbl';

  const textDiv = document.createElement('div');
  textDiv.className = 'r-txt';
  textDiv.textContent = d.text || d.transcript || '';

  const meta = document.createElement('div');
  meta.className = 'r-meta';
  const ts = document.createElement('span');
  ts.className = 'mono';
  ts.textContent = formatTimestamp(d.timestamp) || '';
  const dot = document.createElement('span');
  dot.textContent = '·';
  const modeKey = d.mode === 'command'
    ? 'command.mode'
    : `voice.mode${d.mode === 'raw' ? 'Raw' : d.mode === 'rewrite' ? 'Rewrite' : d.mode === 'tech' ? 'Tech' : d.mode === 'structured' ? 'Struct' : 'Raw'}`;
  const modeEl = document.createElement('span');
  modeEl.textContent = t(modeKey) || d.mode;
  meta.append(ts, dot, modeEl);
  if (d.mode === 'command' && d.instruction) {
    const saidDot = document.createElement('span');
    saidDot.textContent = '·';
    const said = document.createElement('span');
    said.className = 'r-said';
    said.dir = 'auto';
    said.textContent = t('command.instruction', { text: d.instruction });
    meta.append(saidDot, said);
  }
  if (d.truncated) {
    const cutDot = document.createElement('span');
    cutDot.textContent = '·';
    const cut = document.createElement('span');
    cut.className = 'r-cut';
    cut.textContent = t('dash.recentTruncated');
    meta.append(cutDot, cut);
  }

  left.append(textDiv, meta);

  const copyBtn = document.createElement('button');
  copyBtn.className = 'r-copy btn-copy-recent';
  copyBtn.type = 'button';
  copyBtn.title = t('common.copy');
  copyBtn.setAttribute('data-i18n-title', 'common.copy');
  copyBtn.setAttribute('aria-label', t('common.copy'));
  copyBtn.dataset.text = encodeURIComponent(d.text || d.transcript || '');
  copyBtn.innerHTML = '<svg class="icon"><use href="#i-copy"/></svg>';
  copyBtn.addEventListener('click', async (e) => {
    e.stopPropagation();
    const raw = decodeURIComponent(copyBtn.dataset.text || '');
    if (await writeClipboardText(raw)) {
      successToast(t('common.copied'));
    } else {
      errorToast(t('common.copyFailed'));
    }
  });

  const correctBtn = document.createElement('button');
  correctBtn.className = 'r-correct btn-correct-recent';
  correctBtn.type = 'button';
  correctBtn.setAttribute('data-i18n', 'dash.correct');
  correctBtn.textContent = t('dash.correct');

  const actions = document.createElement('div');
  actions.className = 'r-actions';
  actions.append(correctBtn, copyBtn);
  // Feature C: a command result is not a transcript. No Correct; the text it
  // replaced can be copied back.
  if (d.mode === 'command') {
    correctBtn.remove();
    if (d.original) {
      const restoreBtn = document.createElement('button');
      restoreBtn.className = 'btn ghost r-restore';
      restoreBtn.type = 'button';
      restoreBtn.textContent = t('command.copyOriginal');
      restoreBtn.title = t('command.copyOriginalHint');
      restoreBtn.addEventListener('click', async (e) => {
        e.stopPropagation();
        if (await writeClipboardText(d.original)) {
          successToast(t('common.copied'), t('command.copyOriginalHint'));
        } else {
          errorToast(t('common.copyFailed'));
        }
      });
      actions.prepend(restoreBtn);
    }
  }

  let editor = null;
  let termsPanel = null;

  const closeEditor = () => {
    editor?.remove();
    editor = null;
    textDiv.hidden = false;
    meta.hidden = false;
    correctBtn.disabled = false;
  };

  const openEditor = (initial) => {
    termsPanel?.remove();
    termsPanel = null;
    const original = d.text || d.transcript || '';

    editor = document.createElement('div');
    editor.className = 'r-editor';
    const input = document.createElement('textarea');
    input.className = 'r-edit-input';
    input.rows = 3;
    input.dir = 'auto';
    input.maxLength = MAX_RECENT_CHARS;
    input.value = typeof initial === 'string' ? initial : original;
    input.setAttribute('aria-label', t('dash.correct'));

    const saveBtn = document.createElement('button');
    saveBtn.type = 'button';
    saveBtn.className = 'btn primary r-save';
    saveBtn.setAttribute('data-i18n', 'dash.correctSave');
    saveBtn.textContent = t('dash.correctSave');
    const cancelBtn = document.createElement('button');
    cancelBtn.type = 'button';
    cancelBtn.className = 'btn ghost r-cancel';
    cancelBtn.setAttribute('data-i18n', 'dash.correctCancel');
    cancelBtn.textContent = t('dash.correctCancel');
    const buttons = document.createElement('div');
    buttons.className = 'r-edit-actions';
    buttons.append(saveBtn, cancelBtn);
    editor.append(input, buttons);

    const save = async () => {
      // Clipped here so the IPC call and the term diff see what the row shows.
      const next = clipRecentText(input.value.trim());
      if (!next) {
        input.focus();
        return;
      }
      if (next === original.trim()) {
        closeEditor();
        return;
      }
      saveBtn.disabled = true;
      cancelBtn.disabled = true;
      let learned;
      try {
        learned = await api.correctRecent(d.id, next);
      } catch (e) {
        errorToast(t('common.error'), errorText(e));
        saveBtn.disabled = false;
        cancelBtn.disabled = false;
        return;
      }
      d.text = clipRecentText(next);
      textDiv.textContent = d.text;
      copyBtn.dataset.text = encodeURIComponent(d.text);
      closeEditor();
      const suggestions = suggestTerms(original, next, currentVocabulary());
      if (suggestions.length > 0) {
        termsPanel = buildTermsPanel(suggestions);
        left.appendChild(termsPanel);
      }
      announceLearned(learned);
    };

    saveBtn.addEventListener('click', save);
    cancelBtn.addEventListener('click', closeEditor);
    input.addEventListener('keydown', (e) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        closeEditor();
      } else if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
        e.preventDefault();
        save();
      }
    });

    textDiv.hidden = true;
    meta.hidden = true;
    correctBtn.disabled = true;
    left.appendChild(editor);
    input.focus();
  };

  correctBtn.addEventListener('click', (e) => {
    e.stopPropagation();
    if (!editor) openEditor();
  });

  item.append(left, actions);
  if (typeof draft === 'string') openEditor(draft);
  return item;
}

/**
 * Feature B: the same fix made in two takes became a correction rule. The
 * toast says which, and Undo removes it.
 */
export function announceLearned(learned) {
  for (const rule of Array.isArray(learned) ? learned : []) {
    if (!rule?.from) continue;
    toast({
      title: t('repl.learnedTitle'),
      desc: t('repl.learnedDesc', { from: rule.from, to: rule.to || '' }),
      timeout: 8000,
      action: { label: t('repl.undo'), onClick: () => removeReplacement(rule.from) },
    });
  }
}

export function renderRecents() {
  const emptyEl = el('recent-empty');
  const listEl = el('recent-list');
  if (!listEl || !emptyEl) return;

  if (recentDictations.length === 0) {
    emptyEl.style.display = 'block';
    listEl.style.display = 'none';
    listEl.innerHTML = '';
    return;
  }

  emptyEl.style.display = 'none';
  listEl.style.display = 'block';
  // A take landing mid-correction re-renders the list; the open editor and
  // its unsaved draft follow their row instead of being thrown away.
  const openInput = listEl.querySelector('.r-edit-input');
  const draftId = openInput?.closest('.r-item')?.dataset.id;
  const draft = openInput?.value;
  const hadFocus = openInput !== null && document.activeElement === openInput;
  listEl.replaceChildren();

  recentDictations.forEach((d) => listEl.appendChild(buildRecentRow(d, d.id === draftId ? draft : undefined)));
  if (hadFocus) listEl.querySelector('.r-edit-input')?.focus();
}
