/**
 * The widget's diagnostic line into the backend rolling log.
 */
import { api } from '../core/api.js';

/** Best-effort diagnostic line into the backend rolling log (numbers only). */
export function webDebugLog(line) {
  try {
    api.debugLog(String(line)).catch(() => {});
  } catch (_) {}
}
