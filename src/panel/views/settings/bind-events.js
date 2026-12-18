/**
 * Wires the settings form's events and starts the settings page.
 */
import { STT_PRESETS, TEXT_PRESETS } from '../../../core/providers.js';
import { getState, setState } from '../../../core/store.js';
import { t, errorText, setLocale, applyI18n } from '../../../i18n/index.js';
import { api } from '../../../core/api.js';
import { errorToast, successToast } from '../../../components/toast.js';
import { applyTheme } from '../../../core/theme.js';
import { initAppStyles } from '../app-styles.js';
import { initReplacements } from '../replacements.js';
import { beginRecentsReset, applyRecentsFromConfig } from '../../recents.js';
import { el } from '../../../core/dom.js';
import { populateFormValues } from './populate.js';
import { displayLoadWarning } from './load-warning.js';
import { switchProviderFields, syncKeyPageLink, syncLanguageWarning, syncModeKeyWarning, syncModelRetirementNote, syncProviderDependentUi } from './provider-ui.js';
import { applySpokenLangRule, markVoiceLangEdited, markVoiceModeEdited, populateVoiceFormValues, saveVoiceAiSettings, updateVocabularyCount } from './voice-form.js';
import { refreshKeyPills, refreshKeyPlaceholders } from './key-fields.js';
import { setVoiceDirty } from './dirty.js';
import { runConnectionTest, runSttTest, runTextTest } from './connection.js';
import { initCommandHotkey, startHotkeyRecording } from './hotkeys.js';
import { updateOverviewPipeline } from './overview.js';
import { applyWidgetVisibility, setStartWithWindows, syncRailControls } from './appearance-form.js';

export function initSettings() {
  bindFormEvents();
  populateFormValues();
  displayLoadWarning();
}

function bindFormEvents() {
  // STT Provider select change
  el('cfg-stt-provider')?.addEventListener('change', (e) => {
    const prov = e.target.value;
    switchProviderFields(e.target, 'stt', STT_PRESETS);
    applySpokenLangRule(prov, { pick: true });
    syncProviderDependentUi(prov);
    refreshKeyPills();
    setVoiceDirty(true);
  });

  // Text Provider select change
  el('cfg-text-provider')?.addEventListener('change', (e) => {
    switchProviderFields(e.target, 'text', TEXT_PRESETS);
    syncModelRetirementNote('text');
    syncKeyPageLink('text');
    refreshKeyPills();
    setVoiceDirty(true);
  });

  // Input changes in Voice & AI
  ['cfg-stt-model', 'cfg-stt-url', 'cfg-text-model', 'cfg-text-url'].forEach((id) => {
    el(id)?.addEventListener('input', () => setVoiceDirty(true));
  });
  // Deepgram takes the vocabulary on nova-3 only.
  el('cfg-stt-model')?.addEventListener('input', () => syncProviderDependentUi());
  el('cfg-text-model')?.addEventListener('input', () => syncModelRetirementNote('text'));

  const KEY_FIELD_STORED_VALUE = {
    'cfg-stt-key': (cfg) => cfg?.ai?.sttApiKey,
    'cfg-text-key': (cfg) => cfg?.ai?.textApiKey,
  };

  ['cfg-stt-key', 'cfg-text-key'].forEach((id) => {
    el(id)?.addEventListener('input', (e) => {
      const input = e.target;
      // Typing anything after Clear means the user is entering a new key;
      // deleting it again must fall back to the stored-key sentinel branch
      // below, not stay armed for deletion. Only the Clear button itself
      // (or a provider switch) arms `KEY_CLEAR`. Without this, Clear -> type
      // -> delete sent a bare '' for a stored key and silently wiped it on
      // save (L1).
      if (input.value !== '') {
        input.dataset.explicitlyCleared = 'false';
      }
      // Typing into a stored-key field and deleting back to empty reads as
      // "I decided not to change it," not "delete the key I never explicitly
      // cleared" -- the placeholder still claims a key is saved, and a bare
      // empty value would otherwise be sent as a real, literal new key on
      // save, wiping it with no confirmation. Only the Clear button (or
      // switching to a different provider) may actually arm a deletion.
      if (input.value === '' && input.dataset.providerSwitched === 'true') {
        input.dataset.stored = 'clear';
        input.dataset.explicitlyCleared = 'true';
        refreshKeyPills();
        setVoiceDirty(true);
        return;
      }
      if (input.value === '' && input.dataset.explicitlyCleared !== 'true') {
        const stillStored = Boolean(KEY_FIELD_STORED_VALUE[id]?.(getState().config));
        if (stillStored) {
          input.dataset.stored = 'true';
          input.placeholder = t('set.keyStored');
          refreshKeyPills();
          setVoiceDirty(true);
          return;
        }
      }
      input.dataset.stored = 'false';
      refreshKeyPills();
      setVoiceDirty(true);
    });
  });

  // Clear key buttons
  document.querySelectorAll('.btn-clear-key').forEach((btn) => {
    btn.addEventListener('click', () => {
      const targetId = btn.dataset.target;
      const input = el(targetId);
      if (!input) return;
      input.value = '';
      input.dataset.stored = 'clear';
      input.dataset.explicitlyCleared = 'true';
      input.placeholder = t('set.keyPlaceholder');
      refreshKeyPills();
      setVoiceDirty(true);
    });
  });

  // Segment buttons in Voice & AI
  ['seg-spoken-lang', 'seg-default-mode', 'seg-record-mode'].forEach((segId) => {
    const seg = el(segId);
    seg?.querySelectorAll('button').forEach((btn) => {
      btn.addEventListener('click', () => {
        // Re-clicking the already-selected option is a no-op. Without this, a
        // user who merely re-affirms the active mode armed voiceModeEdited, and
        // a later unrelated save then wrote that (unchanged) defaultMode back
        // over a newer mode the widget/tray had since set -- a silent revert.
        if (btn.getAttribute('aria-pressed') === 'true') return;
        seg.querySelectorAll('button').forEach((b) => b.setAttribute('aria-pressed', 'false'));
        btn.setAttribute('aria-pressed', 'true');
        if (segId === 'seg-default-mode') {
          markVoiceModeEdited();
          syncModeKeyWarning();
        }
        if (segId === 'seg-spoken-lang') {
          markVoiceLangEdited();
          syncLanguageWarning();
        }
        setVoiceDirty(true);
      });
    });
  });

  // Eye toggle buttons
  document.querySelectorAll('.btn-toggle-eye').forEach((btn) => {
    btn.addEventListener('click', () => {
      const targetId = btn.dataset.target;
      const input = el(targetId);
      if (!input) return;
      const isPass = input.type === 'password';
      input.type = isPass ? 'text' : 'password';
      btn.innerHTML = `<svg class="icon" style="width:15px;height:15px"><use href="#${isPass ? 'i-eyeoff' : 'i-eye'}"/></svg>`;
    });
  });

  // Voice & AI Save & Discard buttons
  const savebarVoice = el('savebar-voice');
  if (savebarVoice) {
    savebarVoice.querySelector('.btn-save')?.addEventListener('click', saveVoiceAiSettings);
    savebarVoice.querySelector('.btn-discard')?.addEventListener('click', () => {
      // The single-page variant: populateFormValues() would also repopulate
      // Appearance, discarding whatever the user has staged there too.
      // It also clears the mode/language edit flags: left set, a later
      // unrelated save would write the abandoned choice over a mode set from
      // the widget in the meantime.
      populateVoiceFormValues();
    });
  }

  // Test connections buttons
  el('btn-test-connections')?.addEventListener('click', runConnectionTest);
  el('btn-test-stt')?.addEventListener('click', runSttTest);
  el('btn-test-text')?.addEventListener('click', runTextTest);

  // Push to talk shortcut recorder
  el('btn-recorder-hotkey')?.addEventListener('click', startHotkeyRecording);
  el('btn-change-hotkey')?.addEventListener('click', () => {
    const navVoice = el('tab-btn-voice-ai');
    if (navVoice) navVoice.click();
    startHotkeyRecording();
  });

  // One rule for the whole Appearance page, the rail and the widget pill: a
  // change applies and is saved at once (M32, F20). A failed save puts the
  // control back and says why. Only the Voice & AI page stages its edits behind
  // a Save button, because keys and endpoints need checking first.
  const commitSetting = async (patch, revert) => {
    try {
      await api.saveConfig(patch);
      const cfg = getState().config || {};
      setState({
        config: {
          ...cfg,
          general: { ...(cfg.general || {}), ...(patch.general || {}) },
          voice: { ...(cfg.voice || {}), ...(patch.voice || {}) },
        },
      });
      updateOverviewPipeline();
      return true;
    } catch (err) {
      errorToast(t('common.error'), errorText(err));
      revert();
      return false;
    }
  };

  // F20: the interface size saves at once, like every other Appearance
  // control. R-18: Rust applies it as the page zoom after the save, so a
  // failed save leaves the old size; only the select needs putting back.
  el('cfg-ui-scale')?.addEventListener('change', (e) => {
    const prev = getState().config?.general?.uiScale;
    const next = Number(e.target.value);
    commitSetting({ general: { uiScale: next } }, () => {
      e.target.value = String(typeof prev === 'number' ? prev : 1);
    });
  });

  const showTheme = (theme) => {
    document.querySelectorAll('#theme-tiles .tile').forEach((tile) => {
      tile.setAttribute('aria-pressed', String(tile.dataset.themeVal === theme));
    });
    applyTheme(theme);
    syncRailControls(theme, getState().config?.general?.locale || 'en');
  };

  const switchTheme = async (next) => {
    const saved = getState().config?.general?.theme || 'dark';
    if (next === saved) return;
    showTheme(next);
    await commitSetting({ general: { theme: next } }, () => showTheme(saved));
  };

  document.querySelectorAll('#theme-tiles .tile').forEach((tile) => {
    tile.addEventListener('click', () => switchTheme(tile.dataset.themeVal));
  });

  el('rail-theme-toggle')?.addEventListener('click', async () => {
    const order = ['system', 'light', 'dark'];
    const current = getState().config?.general?.theme || 'dark';
    await switchTheme(order[(order.indexOf(current) + 1) % order.length]);
  });

  const showLocale = (locale) => {
    setLocale(locale);
    applyI18n();
    refreshKeyPlaceholders();
    syncRailControls(getState().config?.general?.theme || 'dark', locale);
  };

  const switchLocale = async (next) => {
    const saved = getState().config?.general?.locale || 'en';
    if (next === saved) {
      syncRailControls(getState().config?.general?.theme || 'dark', saved);
      return;
    }
    showLocale(next);
    if (await commitSetting({ general: { locale: next } }, () => showLocale(saved))) {
      // The widget and the tray menu re-localize on this event.
      window.__TAURI__?.event?.emit?.('tamtama://locale', { locale: next });
    }
  };

  el('cfg-locale-select')?.addEventListener('change', (e) => switchLocale(e.target.value));
  el('btn-lang-ar')?.addEventListener('click', () => switchLocale('ar'));
  el('btn-lang-en')?.addEventListener('click', () => switchLocale('en'));

  el('rail-shortcut-change')?.addEventListener('click', () => {
    const navVoice = el('tab-btn-voice-ai');
    if (navVoice) navVoice.click();
    startHotkeyRecording();
  });

  // System switches on Appearance: saved at once, like the rest of the page.
  const commitSwitch = (id, toPatch) => {
    bindSwitch(id, (checked) => commitSetting(toPatch(checked), () => {
      el(id)?.setAttribute('aria-checked', String(!checked));
    }));
  };
  commitSwitch('sw-auto-copy', (checked) => ({ voice: { autoCopy: checked } }));
  commitSwitch('sw-auto-paste', (checked) => ({ general: { autoPaste: checked } }));
  commitSwitch('sw-auto-enter', (checked) => ({ general: { autoEnter: checked } }));
  commitSwitch('sw-save-recents', (checked) => ({ general: { saveRecents: checked } }));
  initAppStyles();
  initReplacements();
  initCommandHotkey();

  // Windows first, then the file: only the value the OS accepted is stored,
  // and a file write that fails undoes the OS side again.
  bindSwitch('sw-start-windows', (checked) => setStartWithWindows(checked));

  // Auto-stop toggle lives in the Voice & AI form; its savebar is the voice one.
  bindSwitch('sw-auto-stop', () => setVoiceDirty(true));
  el('cfg-auto-stop-seconds')?.addEventListener('input', () => setVoiceDirty(true));
  bindSwitch('sw-two-pass', () => setVoiceDirty(true));
  el('cfg-stt-vocabulary')?.addEventListener('input', () => {
    setVoiceDirty(true);
    updateVocabularyCount();
  });
  el('btn-vocabulary-clear')?.addEventListener('click', () => {
    const box = el('cfg-stt-vocabulary');
    if (!box) return;
    box.value = '';
    setVoiceDirty(true);
    updateVocabularyCount();
  });
  document.querySelectorAll('#seg-stt-endpoint-profile button').forEach((btn) => {
    btn.addEventListener('click', () => {
      document.querySelectorAll('#seg-stt-endpoint-profile button').forEach((b) => {
        b.setAttribute('aria-pressed', String(b === btn));
      });
      setVoiceDirty(true);
    });
  });

  // Widget visibility is a window action with no config field, so it applies at
  // once and never marks the savebar dirty.
  const toggleWidgetVisibility = async (checked) => {
    applyWidgetVisibility(checked);
    try {
      await (checked ? api.showWidget() : api.hideWidget());
    } catch (err) {
      // Put both switches back: the window did not change.
      applyWidgetVisibility(!checked);
      errorToast(t('common.error'), errorText(err));
    }
  };

  bindSwitch('sw-show-widget', toggleWidgetVisibility);
  bindSwitch('sw-overview-widget', toggleWidgetVisibility);

  // "Get an API key": the backend maps the provider id to its fixed page.
  ['stt', 'text'].forEach((slot) => {
    el(`btn-${slot}-key-page`)?.addEventListener('click', async () => {
      try {
        await api.openKeyPage(el(`cfg-${slot}-provider`)?.value || '');
      } catch (e) {
        errorToast(t('common.error'), errorText(e));
      }
    });
  });

  // "Check for updates": the backend opens its fixed releases URL; the app
  // itself makes no network request.
  el('btn-check-updates')?.addEventListener('click', async () => {
    try {
      await api.openReleasesPage();
    } catch (e) {
      errorToast(t('common.error'), errorText(e));
    }
  });

  // Open logs folder button
  el('btn-open-logs')?.addEventListener('click', async () => {
    try {
      // Actually opens the folder. This used to call dataDir(), which only
      // returns the path as a string -- the button showed it in a toast and
      // opened nothing.
      await api.openDataDir();
    } catch (e) {
      errorToast(t('common.error'), errorText(e));
    }
  });

  // Reset to defaults
  el('btn-reset-settings')?.addEventListener('click', async () => {
    // Deletes both API keys and is irreversible, so it asks first -- and it
    // must fail CLOSED: the old `typeof confirm === 'function' && ...` guard
    // ran the reset unconfirmed whenever confirm was unavailable (F16-58).
    if (typeof confirm !== 'function' || !confirm(t('set.resetConfirm'))) return;
    try {
      // Clear the Overview list first and wait out any in-flight recents
      // persist so that write cannot land after defaults() emptied the file.
      await beginRecentsReset();
      const fresh = await api.resetSettings();
      if (fresh && typeof fresh === 'object') {
        setState({ config: fresh });
      } else {
        setState({ config: await api.config() });
      }
      // Both pages, and no staged edit survives a reset by definition.
      populateFormValues();
      updateOverviewPipeline();
      applyRecentsFromConfig(getState().config);
      successToast(t('set.resetDefaults'), t('set.resetDone'));
    } catch (e) {
      try {
        const cfg = await api.config();
        setState({ config: cfg });
        applyRecentsFromConfig(cfg);
      } catch (_) {}
      errorToast(t('common.error'), errorText(e));
    }
  });
}

function bindSwitch(id, onToggle) {
  const switchEl = el(id);
  if (!switchEl) return;
  switchEl.addEventListener('click', async () => {
    const isChecked = switchEl.getAttribute('aria-checked') === 'true';
    const next = !isChecked;
    switchEl.setAttribute('aria-checked', String(next));
    if (onToggle) await onToggle(next);
  });
}
