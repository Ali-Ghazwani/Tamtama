/**
 * The one way the interface puts text on the clipboard: the native command.
 * Never throws; the caller says how it went.
 *
 * R-37: there is no browser-clipboard fallback. navigator.clipboard cannot
 * keep the text out of Win+V history and skips the native sanitizer, and a
 * fallback that "succeeded" hid the native failure from the user.
 */
import { api } from './api.js';

/**
 * @param {number} [snapshot] the paste route's clipboard snapshot id (2.4).
 * @returns {Promise<boolean>} true when the native write succeeded.
 */
export async function writeClipboardText(text, snapshot) {
  if (!text) return false;
  try {
    if (api.writeClipboard) {
      await (snapshot == null ? api.writeClipboard(text) : api.writeClipboard(text, snapshot));
      return true;
    }
  } catch (err) {
    console.warn('Native clipboard write failed:', err);
  }
  return false;
}
