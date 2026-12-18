/**
 * R-08: the global Escape lease. Rust holds Escape while a take records,
 * processes or delivers; the widget asks for it here and renews it. Also owns
 * the pill-state setter, because every state change re-syncs the lease.
 */
import { api } from '../core/api.js';
import { isTakeInProgress } from '../voice/voice.js';
import { ws } from './state.js';

const CANCEL_HOTKEY_RENEW_MS = 60000;

function cancelHotkeyWanted() {
  return ws.currentState === 'recording'
    || ws.currentState === 'processing'
    || ws.deliveryBusy
    || isTakeInProgress();
}

export function syncCancelHotkey() {
  const wanted = cancelHotkeyWanted();
  if (wanted === ws.cancelHotkeyArmed) return;
  ws.cancelHotkeyArmed = wanted;
  clearInterval(ws.cancelHotkeyRenewTimer);
  ws.cancelHotkeyRenewTimer = null;
  api.setCancelHotkey?.(wanted)?.catch?.(() => {});
  if (wanted) {
    // A long typed delivery can outlast one lease; renew while still wanted.
    ws.cancelHotkeyRenewTimer = setInterval(() => {
      if (cancelHotkeyWanted()) api.setCancelHotkey?.(true)?.catch?.(() => {});
      else syncCancelHotkey();
    }, CANCEL_HOTKEY_RENEW_MS);
  }
}

export function setWidgetState(next) {
  ws.currentState = next;
  syncCancelHotkey();
}
