/**
 * The Appearance form: theme, locale, widget visibility, auto-enter,
 * start-with-Windows.
 */
import { renderAppStyles } from '../app-styles.js';
import { getState, setState } from '../../../core/store.js';
import { applyTheme } from '../../../core/theme.js';
import { setLocale, applyI18n, t, errorText } from '../../../i18n/index.js';
import { isAutoPasteEnabled } from '../../../core/defaults.js';
import { api } from '../../../core/api.js';
import { errorToast } from '../../../components/toast.js';
import { el } from '../../../core/dom.js';

/**
 * Auto-Enter is opt-in: a missing key in an older config is OFF, the opposite
 * of autoPaste above. Enter submits chat messages and runs terminal commands,
 * so the default must never silently act.
 */
function isAutoEnterEnabled(general) {
  return general?.autoEnter === true;
}

/**
 * Both widget switches (Appearance and Overview) show the real window state.
 * Also called on tamtama://widget-visibility, so a hide from the tray or the
 * widget itself is reflected here at once.
 */
export function applyWidgetVisibility(visible) {
  const val = String(Boolean(visible));
  el('sw-show-widget')?.setAttribute('aria-checked', val);
  el('sw-overview-widget')?.setAttribute('aria-checked', val);
}

/** Appearance page only. It never stages, so it is safe to refill at any time. */
export function populateAppearanceFormValues() {
  renderAppStyles();
  const cfg = getState().config || {};
  const v = cfg.voice || {};
  const gen = cfg.general || {};

  // Appearance form
  const theme = gen.theme || 'dark';
  applyTheme(theme);
  document.querySelectorAll('#theme-tiles .tile').forEach((tile) => {
    tile.setAttribute('aria-pressed', String(tile.dataset.themeVal === theme));
  });

  const uiScaleSel = el('cfg-ui-scale');
  if (uiScaleSel) {
    // Match the stored value against an offered option; a hand-edited
    // config.json can hold any number, and leaving the select on a value it
    // does not list would silently rewrite that number on the next save.
    const stored = String(typeof gen.uiScale === 'number' ? gen.uiScale : 1);
    const offered = [...uiScaleSel.options].some((o) => o.value === stored);
    uiScaleSel.value = offered ? stored : '1';
  }

  const locale = gen.locale || 'en';
  setLocale(locale);
  applyI18n();
  const localeSel = el('cfg-locale-select');
  if (localeSel) localeSel.value = locale;

  syncRailControls(theme, locale);

  const swCopy = el('sw-auto-copy');
  if (swCopy) swCopy.setAttribute('aria-checked', String(Boolean(v.autoCopy)));

  const swPaste = el('sw-auto-paste');
  if (swPaste) swPaste.setAttribute('aria-checked', String(isAutoPasteEnabled(gen)));

  const swEnter = el('sw-auto-enter');
  if (swEnter) swEnter.setAttribute('aria-checked', String(isAutoEnterEnabled(gen)));

  const swRecents = el('sw-save-recents');
  if (swRecents) swRecents.setAttribute('aria-checked', String(gen.saveRecents !== false));

  const swStart = el('sw-start-windows');
  if (swStart) swStart.setAttribute('aria-checked', String(Boolean(gen.autostart)));

  // Don't assume visible; wait for actual window state.
  if (api.isWidgetVisible) {
    api.isWidgetVisible().then(applyWidgetVisibility).catch(() => {
      // There is no config field for widget visibility (it is live window
      // state), so the only fallback is the optimistic default: visible.
      applyWidgetVisibility(true);
    });
  }

}

export function syncRailControls(theme, locale) {
  const themeBtn = el('rail-theme-toggle');
  if (themeBtn) {
    const icon = theme === 'light' ? '#i-sun' : theme === 'dark' ? '#i-moon' : '#i-monitor';
    themeBtn.innerHTML = `<svg class="icon" style="width:14px;height:14px"><use href="${icon}"/></svg>`;
    themeBtn.setAttribute('data-theme', theme || 'dark');
  }
  const btnAr = el('btn-lang-ar');
  if (btnAr) btnAr.setAttribute('aria-pressed', String(locale === 'ar'));
  const btnEn = el('btn-lang-en');
  if (btnEn) btnEn.setAttribute('aria-pressed', String(locale === 'en'));
  const localeSel = el('cfg-locale-select');
  if (localeSel) localeSel.value = locale || 'en';
}

/**
 * Start with Windows. Windows first, then the file: only a value the OS
 * accepted is ever stored, and a file write that fails undoes the OS side, so
 * the registry and config.json never disagree. Exported for its tests.
 */
export async function setStartWithWindows(checked) {
  const sw = el('sw-start-windows');
  const previous = getState().config?.general?.autostart ?? false;
  if (sw) sw.setAttribute('aria-checked', String(checked));
  if (checked === previous) return true;
  try {
    await api.setAutostart(checked);
  } catch (err) {
    if (sw) sw.setAttribute('aria-checked', String(previous));
    errorToast(t('common.error'), errorText(err));
    return false;
  }
  try {
    await api.saveConfig({ general: { autostart: checked } });
  } catch (err) {
    try {
      await api.setAutostart(previous);
    } catch (_) {
      // Best effort -- the save failure below is the one reported.
    }
    if (sw) sw.setAttribute('aria-checked', String(previous));
    errorToast(t('set.errorSaving'), errorText(err));
    return false;
  }
  const cfg = getState().config || {};
  setState({ config: { ...cfg, general: { ...(cfg.general || {}), autostart: checked } } });
  return true;
}
