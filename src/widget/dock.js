/**
 * The ring's and the capsule's controls that mirror settings: the active mode
 * button and the auto-Enter toggle.
 */
import { getState } from '../core/store.js';
import { t } from '../i18n/index.js';
import { getVoiceMode } from '../voice/voice.js';
import { isAutoPasteEnabled } from '../core/defaults.js';
import { el } from '../core/dom.js';

// Auto-Enter quick toggle. The pill button is a direct surface for
// general.autoEnter: it reads the store (the boot fetch and the
// tamtama://config refresh keep it current) and every take re-syncs it in
// showRecordingState, so the state on screen is always the state delivery
// uses. Disabled in copy-only mode -- with auto-paste off nothing is ever
// delivered, so an Enter promise would be a lie.
export function syncEnterToggle() {
  const btn = el('capsule-enter-btn');
  if (!btn) return;
  const general = getState().config?.general || {};
  const autoPaste = isAutoPasteEnabled(general);
  const autoEnter = general.autoEnter === true;
  btn.disabled = !autoPaste;
  btn.setAttribute('aria-pressed', String(autoEnter));
  // applyI18n stamps the generic tip from data-i18n-title; the copy-only
  // explanation must win while the control is disabled.
  btn.title = t(autoPaste ? 'widget.enterTip' : 'widget.enterTipCopyOnly');
}

export function updateDockButtons() {
  const currentMode = getVoiceMode();
  // A-031: rephrase modes silently degrade to verbatim without a text key —
  // the ring must say so at selection time, not after a wasted take.
  const status = getState().voice || {};
  const textKeyMissing = status.ready === true && status.textKeySet === false;
  ['raw', 'rewrite', 'tech', 'structured'].forEach((m) => {
    const btnId = m === 'structured' ? 'btn-mode-struct' : `btn-mode-${m}`;
    const btn = el(btnId);
    if (btn) {
      const active = currentMode === m;
      btn.classList.toggle('active', active);
      btn.setAttribute('aria-checked', String(active));
      const needsKey = textKeyMissing && m !== 'raw';
      btn.classList.toggle('needs-key', needsKey);
      if (needsKey) btn.title = t('voice.needsTextKey');
      else btn.removeAttribute('title');
      // Roving tabindex for the radiogroup: only the checked radio is a Tab
      // stop; the others stay reachable through the ring's arrow keys.
      btn.tabIndex = active ? 0 : -1;
    }
  });
}
