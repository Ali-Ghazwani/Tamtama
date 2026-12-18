/**
 * Canonical text model for the Groq preset (providers.js builds its preset
 * list from it). Rust's Ai::default() keeps text_model empty — the preset,
 * not the backend default, is what a fresh install is configured with.
 */
export const APP_DEFAULT_TEXT_MODEL = 'openai/gpt-oss-120b';

/**
 * The push-to-talk shortcut of a fresh install; matches config::DEFAULT_HOTKEY
 * in Rust. Ctrl + Alt + Space is owned by other desktop apps on many machines
 * (F-68).
 */
export const DEFAULT_HOTKEY = 'Win + Alt + Space';

/**
 * Whether a take is pasted into the target, not only copied. A missing key
 * means the product default (on, as general.auto_paste in Rust); only an
 * explicit false is off. The one reader every window uses (F-75).
 */
export function isAutoPasteEnabled(general) {
  return general?.autoPaste !== false;
}
