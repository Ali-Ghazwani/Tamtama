/**
 * Clipboard helpers of delivery: the write that does not announce itself,
 * the whole-clipboard snapshot and its compare-and-swap rollback, and how
 * a cancelled injection is recognised.
 */
import { t } from '../i18n/index.js';
import { api } from '../core/api.js';
import { writeClipboardText } from '../core/clipboard.js';
import { notify } from './notices.js';

// SendInput completing does not mean the target has processed WM_PASTE.
// Slow targets (Word with add-ins, RDP/VM sessions, IME-heavy apps) can
// read the clipboard after the restore and paste the PRIOR clipboard.
// 400ms trades a longer clipboard hold for fewer stale pastes.
export const CLIPBOARD_RESTORE_DELAY_MS = 400;

export function writeTextSilentlyToClipboard(text, snapshot) {
  return writeClipboardText(text, snapshot);
}

/**
 * B5: the backend reports an injection that a cancel killed as the distinct
 * result 'cancelled' (any other value is a normal completion). Such a
 * delivery is not a success: no success log, no Enter, no typed fallback.
 */
export function wasCancelled(result) {
  return result === 'cancelled';
}

/**
 * H-13: the keys of a paste or typed delivery were sent, and a cancel landed
 * right after. No Enter follows, and the clipboard is rolled back only after
 * the usual hold (the target may still be reading it).
 */
export function wasSentThenCancelled(result) {
  return result === 'sent_cancelled';
}

/**
 * 2.4: Rust keeps the whole pre-take clipboard (text, HTML, RTF, images,
 * files). `null` when it could not be read; the paste still runs.
 */
export async function takeClipboardSnapshot() {
  try {
    const snapshot = await api.clipboardSnapshot?.();
    return snapshot && typeof snapshot.id === 'number' ? snapshot : null;
  } catch (_) {
    return null;
  }
}

/**
 * Compare-and-swap rollback of a clipboard write this take made (F29/FA-19,
 * R-54). Rust puts the snapshot back only while the clipboard sequence number
 * is still the one our write left: a copy the user or a newer take made after
 * us is never overwritten. Returns Rust's outcome ('restored', 'partial',
 * 'moved_on', 'not_written', 'gone'), or 'none' without a snapshot.
 */
export async function restoreClipboardSnapshot(snapshot) {
  if (!snapshot) return 'none';
  try {
    return await api.clipboardRestore(snapshot.id);
  } catch (_) {
    return 'failed';
  }
}

/** Frees a snapshot that will not be restored. A restored one is gone already. */
export function discardClipboardSnapshot(snapshot) {
  if (!snapshot) return;
  try {
    api.clipboardDiscard?.(snapshot.id)?.catch?.(() => {});
  } catch (_) {}
}

export async function copyTextToClipboard(text) {
  if (!text) return false;
  if (await writeClipboardText(text)) {
    notify(t('common.copied'), '', 'success');
    return true;
  }
  notify(t('common.copyFailed'), '', 'error');
  return false;
}
