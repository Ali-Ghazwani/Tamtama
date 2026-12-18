/**
 * Unified theme manager for Tamtama (Light, Dark, and System with dynamic media listener).
 */
let systemMediaListener = null;
/**
 * Held in module scope on purpose. matchMedia() returns a new MediaQueryList
 * every call, so removing the listener from a freshly queried object never
 * detached the one registered on the earlier object. applyTheme runs on every
 * page switch, so the listeners accumulated without bound.
 */
let systemMedia = null;

function systemMediaQuery() {
  if (!systemMedia) systemMedia = window.matchMedia?.('(prefers-color-scheme: dark)') || null;
  return systemMedia;
}

export function applyTheme(theme) {
  if (typeof window === 'undefined') return;

  if (systemMediaListener) {
    systemMediaQuery()?.removeEventListener?.('change', systemMediaListener);
    systemMediaListener = null;
  }

  let resolved;
  if (theme === 'light') {
    resolved = 'light';
  } else if (theme === 'system') {
    const mql = systemMediaQuery();
    resolved = mql?.matches ? 'dark' : 'light';
    systemMediaListener = (e) => {
      document.documentElement.dataset.theme = e.matches ? 'dark' : 'light';
      if (document.body) document.body.dataset.theme = e.matches ? 'dark' : 'light';
    };
    mql?.addEventListener?.('change', systemMediaListener);
  } else {
    resolved = 'dark';
  }

  document.documentElement.dataset.theme = resolved;
  if (document.body) {
    document.body.dataset.theme = resolved;
  }

  document.querySelectorAll('#theme-tiles .tile').forEach((tile) => {
    tile.setAttribute('aria-pressed', String(tile.dataset.themeVal === (theme || 'dark')));
  });
}
