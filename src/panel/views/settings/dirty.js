/**
 * The Voice & AI form's unsaved-changes flag and the buttons it gates.
 */
import { t } from '../../../i18n/index.js';
import { el } from '../../../core/dom.js';

let isDirtyVoice = false;

/**
 * True while the Voice & AI page holds staged, unsaved edits. It is the only
 * page that stages: everything on Appearance is saved the moment it changes.
 */
export function hasUnsavedChanges() {
  return isDirtyVoice;
}

export function setVoiceDirty(dirty) {
  isDirtyVoice = dirty;
  const bar = el('savebar-voice');
  if (bar) {
    // Kept visible in both states: .page:has(.savebar) drops the page's bottom
    // padding, so hiding the bar left the content flush against the window edge.
    bar.style.display = 'flex';
    bar.classList.toggle('is-clean', !dirty);
    const msgEl = bar.querySelector('.msg');
    const saveBtn = bar.querySelector('.btn-save');
    const discardBtn = bar.querySelector('.btn-discard');
    if (msgEl) {
      msgEl.innerHTML = dirty
        ? `<span class="led"></span><span data-i18n="set.unsavedChanges">${t('set.unsavedChanges')}</span>`
        : `<span data-i18n="set.allSaved">${t('set.allSaved')}</span>`;
    }
    if (saveBtn) saveBtn.disabled = !dirty;
    if (discardBtn) {
      discardBtn.disabled = !dirty;
      discardBtn.hidden = !dirty;
    }
  }
  updateConnectionTestButtonsState();
}

export function updateConnectionTestButtonsState() {
  const isDirty = isDirtyVoice;
  const testBtns = [el('btn-test-connections'), el('btn-test-stt'), el('btn-test-text')];
  testBtns.forEach((btn) => {
    if (!btn) return;
    if (isDirty) {
      btn.disabled = true;
      btn.title = t('set.saveFirst');
    } else {
      btn.disabled = false;
      btn.title = '';
    }
  });
}
