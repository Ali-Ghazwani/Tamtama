/**
 * The backend's voice_status, kept as the engine's source of truth for
 * readiness and the speech provider (F7-01).
 */
import { t } from '../i18n/index.js';
import { api } from '../core/api.js';
import { setState } from '../core/store.js';
import { vs } from './state.js';
import { logDelivery } from './notices.js';

export async function refreshVoiceStatus() {
  let status;
  try {
    status = (await api.voiceStatus()) || { ready: false, reason: t('voice.coreUnavailable') };
  } catch (e) {
    // A swallowed failure here hid why the boot prewarm skipped; log the
    // backend's reason (an error message, never transcript text).
    logDelivery(`voice status failed: ${String(e?.message ?? e).slice(0, 160)}`);
    status = { ready: false, reason: t('voice.coreUnavailable') };
  }
  vs.ready = !!status.ready;
  vs.lastStatus = status;
  setState({ voice: status });
  return status;
}
