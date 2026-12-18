/**
 * Feature A: the "Style per app" editor on the Appearance page.
 *
 * Each change is saved at once, like the rest of that page. Rust cleans what
 * it stores (`normalize_app_rules`), so the list shown after a save is the
 * list that applies.
 */

import { api } from '../../core/api.js';
import { getState, setState } from '../../core/store.js';
import { t, errorText } from '../../i18n/index.js';
import { errorToast } from '../../components/toast.js';
import { el } from '../../core/dom.js';


const STYLES = ['neutral', 'personal', 'work', 'email', 'technical'];
const MODES = ['', 'raw', 'rewrite', 'tech', 'structured'];
const MODE_KEYS = {
  '': 'appStyle.modeKeep',
  raw: 'voice.modeRaw',
  rewrite: 'voice.modeRewrite',
  tech: 'voice.modeTech',
  structured: 'voice.modeStruct',
};
const ENTER = ['', 'on', 'off'];
const ENTER_KEYS = { '': 'appStyle.enterFollow', on: 'appStyle.enterOn', off: 'appStyle.enterOff' };
const ANY_APP = '*';

function rules() {
  return getState().config?.voice?.appRules || [];
}

/** "Slack, outlook.exe" -> ["slack.exe", "outlook.exe"]; Rust cleans the rest. */
export function parseApps(text) {
  return String(text || '')
    .split(/[,\n]/)
    .map((s) => s.trim().toLowerCase())
    .filter(Boolean)
    .map((s) => (s === ANY_APP || s.endsWith('.exe') ? s : `${s}.exe`));
}

/** Whether a rule calls the text model for a take that would not have. */
export function ruleCostsTextCall(rule) {
  return Boolean(rule?.mode) && rule.mode !== 'raw';
}

async function save(patch) {
  try {
    const saved = await api.saveConfig({ voice: patch });
    const cfg = getState().config || {};
    setState({ config: { ...cfg, voice: { ...(cfg.voice || {}), ...(saved?.voice || patch) } } });
  } catch (err) {
    errorToast(t('common.error'), errorText(err));
  }
  renderAppStyles();
}

function saveRules(next) {
  return save({ appRules: next });
}

function option(value, label, selected) {
  const o = document.createElement('option');
  o.value = value;
  o.textContent = label;
  o.selected = value === selected;
  return o;
}

function select(id, values, keyOf, selected, ariaKey, onChange) {
  const wrap = document.createElement('div');
  wrap.className = 'select';
  const s = document.createElement('select');
  s.id = id;
  s.setAttribute('aria-label', t(ariaKey));
  values.forEach((v) => s.appendChild(option(v, t(keyOf(v)), selected)));
  s.addEventListener('change', () => onChange(s.value));
  wrap.appendChild(s);
  return wrap;
}

function ruleRow(rule, index) {
  const row = document.createElement('div');
  row.className = 'row row-stack app-rule';
  row.dataset.index = String(index);
  const any = rule.exe?.length === 1 && rule.exe[0] === ANY_APP;

  const head = document.createElement('div');
  head.className = 'app-rule-head';
  const sw = document.createElement('button');
  sw.type = 'button';
  sw.className = 'switch';
  sw.setAttribute('role', 'switch');
  sw.setAttribute('aria-checked', String(rule.enabled !== false));
  sw.setAttribute('aria-label', t('appStyle.ruleEnabled'));
  sw.addEventListener('click', () => {
    const next = rules().map((r, i) => (i === index ? { ...r, enabled: r.enabled === false } : r));
    saveRules(next);
  });
  head.appendChild(sw);

  if (any) {
    const label = document.createElement('b');
    label.textContent = t('appStyle.anyApp');
    head.appendChild(label);
  } else {
    const box = document.createElement('div');
    box.className = 'input app-rule-apps';
    const input = document.createElement('input');
    input.id = `app-rule-apps-${index}`;
    input.value = (rule.exe || []).join(', ');
    input.dir = 'ltr';
    input.spellcheck = false;
    input.autocomplete = 'off';
    input.setAttribute('list', 'app-names-list');
    input.setAttribute('aria-label', t('appStyle.apps'));
    input.addEventListener('focus', fillAppNames);
    input.addEventListener('change', () => {
      const exe = parseApps(input.value);
      const next = exe.length
        ? rules().map((r, i) => (i === index ? { ...r, exe } : r))
        : rules().filter((_, i) => i !== index);
      saveRules(next);
    });
    box.appendChild(input);
    head.appendChild(box);
    const remove = document.createElement('button');
    remove.type = 'button';
    remove.className = 'btn ghost';
    remove.textContent = t('appStyle.remove');
    remove.addEventListener('click', () => saveRules(rules().filter((_, i) => i !== index)));
    head.appendChild(remove);
  }
  row.appendChild(head);

  const ctl = document.createElement('div');
  ctl.className = 'ctl app-rule-ctl';
  const patchRule = (field) => (value) =>
    saveRules(rules().map((r, i) => (i === index ? { ...r, [field]: value } : r)));
  ctl.appendChild(select(`app-rule-style-${index}`, STYLES, (v) => `appStyle.style.${v}`, rule.style || 'neutral', 'appStyle.style', patchRule('style')));
  ctl.appendChild(select(`app-rule-mode-${index}`, MODES, (v) => MODE_KEYS[v], rule.mode || '', 'appStyle.mode', patchRule('mode')));
  ctl.appendChild(select(`app-rule-enter-${index}`, ENTER, (v) => ENTER_KEYS[v], rule.autoEnter || '', 'appStyle.enter', patchRule('autoEnter')));
  row.appendChild(ctl);

  if (ruleCostsTextCall(rule)) {
    const warn = document.createElement('div');
    warn.className = 'hint warn app-rule-cost';
    warn.textContent = t('appStyle.modeCost');
    row.appendChild(warn);
  }
  return row;
}

async function fillAppNames() {
  const list = el('app-names-list');
  if (!list || !api.seenAppNames) return;
  try {
    const names = await api.seenAppNames();
    list.replaceChildren(...(Array.isArray(names) ? names : []).map((n) => {
      const o = document.createElement('option');
      o.value = n;
      return o;
    }));
  } catch {
    // The picker is a convenience; typing a name still works.
  }
}

/** Paints the switch and the rule list from the stored config. */
export function renderAppStyles() {
  const voice = getState().config?.voice || {};
  el('sw-app-styles')?.setAttribute('aria-checked', String(Boolean(voice.appStylesEnabled)));
  const list = el('app-rules');
  if (!list) return;
  list.replaceChildren(...rules().map(ruleRow));
  list.toggleAttribute('data-off', !voice.appStylesEnabled);
}

export function initAppStyles() {
  el('sw-app-styles')?.addEventListener('click', () => {
    save({ appStylesEnabled: !getState().config?.voice?.appStylesEnabled });
  });
  el('btn-app-rule-add')?.addEventListener('click', () => {
    const current = rules();
    // New rules go before the catch-all, which only works last.
    const at = current.findIndex((r) => r.exe?.includes(ANY_APP));
    const fresh = { enabled: true, exe: ['notepad.exe'], style: 'neutral', mode: '', autoEnter: '' };
    const next = at < 0 ? [...current, fresh] : [...current.slice(0, at), fresh, ...current.slice(at)];
    saveRules(next).then(() => el(`app-rule-apps-${at < 0 ? next.length - 1 : at}`)?.focus());
  });
  el('btn-app-rules-reset')?.addEventListener('click', () => {
    // Rust's RESET_RULES: a null leaf in a patch means "unchanged".
    saveRules('default');
  });
  renderAppStyles();
}
