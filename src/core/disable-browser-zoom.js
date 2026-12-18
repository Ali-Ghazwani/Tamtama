/**
 * Block Chromium/WebView2 page-zoom shortcuts so the shell behaves like a
 * native window. Does not touch Ctrl+C/V/A or the Interface size (set in Rust).
 */
const ZOOM_CODES = new Set([
  'Equal',
  'Minus',
  'Digit0',
  'NumpadAdd',
  'NumpadSubtract',
  'NumpadEqual',
  'Numpad0',
]);

function isZoomKey(event) {
  if (!(event.ctrlKey || event.metaKey) || event.altKey) return false;
  return ZOOM_CODES.has(event.code);
}

export function installBrowserZoomBlock(target = window) {
  const onKeyDown = (event) => {
    if (isZoomKey(event)) event.preventDefault();
  };
  const onWheel = (event) => {
    if (event.ctrlKey || event.metaKey) event.preventDefault();
  };
  target.addEventListener('keydown', onKeyDown, { capture: true });
  target.addEventListener('wheel', onWheel, { capture: true, passive: false });
  return () => {
    target.removeEventListener('keydown', onKeyDown, { capture: true });
    target.removeEventListener('wheel', onWheel, { capture: true });
  };
}
