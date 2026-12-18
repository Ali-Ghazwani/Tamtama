/**
 * M33: combinations the global hotkey must not take. A global shortcut is
 * registered ahead of every app, so binding one of these removes copy, paste,
 * undo, save or "close window" from the whole system until it is rebound.
 * The same list is enforced in Rust (main.rs, is_reserved_system_shortcut).
 */
const RESERVED_HOTKEYS = new Set([
  'ctrl+c',
  'ctrl+v',
  'ctrl+x',
  'ctrl+z',
  'ctrl+a',
  'ctrl+s',
  'alt+f4',
  'alt+tab',
]);

/**
 * Feature C: the same keys whatever their order or spacing, so
 * "Alt + Win + Space" is "Win + Alt + Space".
 */
export function isSameHotkey(a, b) {
  const keys = (combo) =>
    String(combo || '')
      .split('+')
      .map((part) => part.trim().toLowerCase())
      .filter(Boolean)
      .sort()
      .join('+');
  return keys(a) !== '' && keys(a) === keys(b);
}

/** @param {string} combo e.g. "Ctrl + C" */
export function isReservedHotkey(combo) {
  const key = String(combo || '')
    .split('+')
    .map((part) => part.trim().toLowerCase())
    .filter(Boolean)
    .join('+');
  return RESERVED_HOTKEYS.has(key);
}
