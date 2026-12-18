//! `Settings`: construction, reads, saves and resets.

use super::disk::back_up_corrupt;
use super::disk::back_up_valid;
use super::disk::is_temp_save_name;
use super::disk::purge_leftover_copies;
use super::disk::read_config_text;
use super::disk::rename_with_retry;
use super::disk::sweep_leftovers;
use super::disk::InFlightTemp;
use super::keys::bind_key;
use super::keys::endpoint_needs_confirmation;
use super::keys::is_key_clear;
use super::keys::is_key_sentinel;
use super::keys::key_host;
use super::keys::open_key;
use super::keys::salvage_sealed_literals;
use super::keys::seal_key;
use super::keys::unbind_key;
use super::keys::withhold_rebound_keys;
use super::keys::KeySlot;
use super::keys::ENDPOINT_CONFIRM_PREFIX;
use super::keys::KEY_CLEAR;
use super::keys::KEY_SENTINEL;
use super::migrate::clamp_auto_stop_seconds;
use super::migrate::clamp_ui_scale;
use super::migrate::from_value_tolerant;
use super::migrate::migrate_raw;
use super::migrate::migrate_theme;
use super::migrate::PARSE_FAILURE_WARNING_PREFIX;
use super::migrate::READ_FAILURE_WARNING_PREFIX;
use super::model::defaults;
use super::model::Ai;
use super::model::Config;
use super::model::General;
use super::model::CONFIG_SCHEMA_VERSION;
use super::patch::merge_values;
use super::recents::sanitize_recents;
use super::urls::strip_query_and_fragment;
use super::urls::validate_base_url;
use super::vocabulary::normalize_vocabulary;
use super::vocabulary::prune_vocabulary_usage;
use super::SealedKeys;
use super::Settings;
use std::path::PathBuf;
use std::sync::RwLock;
use zeroize::Zeroizing;

impl Settings {
    pub fn new(path: PathBuf) -> Self {
        // R-42: a save interrupted in an earlier run left its temp file
        // (old recents included) behind. No save is in flight yet.
        sweep_leftovers(&path, is_temp_save_name);
        let mut sealed = SealedKeys::default();
        let (mut config, warning) = match read_config_text(&path) {
            Ok(content) => match serde_json::from_str::<serde_json::Value>(&content) {
                Ok(mut raw) => {
                    let migration = migrate_raw(&mut raw);
                    let (mut cfg, dropped) = from_value_tolerant(&raw);
                    cfg.general.theme = migrate_theme(&cfg.general.theme);
                    // One-shot: every config written before the Interface size
                    // control shipped pins uiScale to the old 1.0 default. No
                    // UI could set any other value, so a stored 1.0 is never a
                    // deliberate choice -- raising the default alone would have
                    // left every existing install at the old size forever.
                    // The flag defaults to true, so it is false only for those
                    // older files and this runs exactly once per install.
                    if !cfg.general.ui_scale_migrated {
                        cfg.general.ui_scale = General::default().ui_scale;
                        cfg.general.ui_scale_migrated = true;
                    }
                    // Same one-shot as uiScale: raising the Default to true
                    // cannot reach installs that already wrote autoPaste:false
                    // when that *was* the default.
                    if !cfg.general.auto_paste_migrated {
                        cfg.general.auto_paste = true;
                        cfg.general.auto_paste_migrated = true;
                    }
                    let stored_stt = cfg.ai.stt_api_key.to_string();
                    let stored_text = cfg.ai.text_api_key.to_string();
                    let (stt_plain, stt_sealed, stt_failed) = open_key(&stored_stt);
                    let (text_plain, text_sealed, text_failed) = open_key(&stored_text);
                    let (stt_host, stt_plain) = unbind_key(stt_plain);
                    let (text_host, text_plain) = unbind_key(text_plain);
                    cfg.ai.stt_api_key = stt_plain.into();
                    cfg.ai.text_api_key = text_plain.into();
                    sealed = SealedKeys {
                        stt: stt_sealed,
                        text: text_sealed,
                    };
                    let mut warnings = Vec::new();
                    if migration.newer {
                        // A downgrade. The load warning also holds every save
                        // until the user has read this.
                        warnings.push(format!(
                            "These settings were written by a newer Tamtama (layout {}); \
                             anything that version added is ignored here and is lost on the next save.",
                            migration.from
                        ));
                    }
                    if !dropped.is_empty() {
                        // F16-73: a sanitized copy, not the original -- the value
                        // has already been through migrate_raw, and
                        // back_up_valid redacts plaintext API keys (sealed
                        // dpapi: blobs stay). The warning below describes that.
                        let backed_up = back_up_valid(&path, &raw);
                        warnings.push(format!(
                            "Some settings could not be read and kept their defaults: {}. \
                             A sanitized copy of the previous settings (obsolete keys removed, \
                             plaintext API keys redacted) was written to config.json.bak{}",
                            dropped.join(", "),
                            if backed_up {
                                "."
                            } else {
                                " (backup could not be written)."
                            }
                        ));
                    }
                    // A base URL decides where the decrypted API key, the audio and the
                    // transcript are sent -- validated on save (below), but a config.json
                    // written outside the app (a hand edit, an old build, a restored
                    // .bak) reaches here unvalidated. Reset rather than trust it.
                    // F-77: a query or fragment alone is cut off, not a reason
                    // to lose the whole address.
                    for (url, label) in [
                        (&mut cfg.ai.stt_base_url, "speech-to-text"),
                        (&mut cfg.ai.text_base_url, "text model"),
                    ] {
                        if let Some(stripped) = strip_query_and_fragment(url) {
                            *url = stripped;
                            warnings.push(format!(
                                "The {label} base URL had a query or fragment, which was removed."
                            ));
                        }
                    }
                    if validate_base_url(&cfg.ai.stt_base_url, "The speech-to-text base URL")
                        .is_err()
                    {
                        cfg.ai.stt_base_url = Ai::default().stt_base_url;
                        warnings.push(
                            "The speech-to-text base URL was invalid or unsafe and was reset to the default."
                                .to_string(),
                        );
                    }
                    if validate_base_url(&cfg.ai.text_base_url, "The text model base URL").is_err()
                    {
                        cfg.ai.text_base_url = Ai::default().text_base_url;
                        warnings.push(
                            "The text model base URL was invalid or unsafe and was reset to the default."
                                .to_string(),
                        );
                    }
                    warnings.extend(withhold_rebound_keys(
                        &mut cfg,
                        [stt_host, text_host],
                        [&stored_stt, &stored_text],
                        &mut sealed,
                    ));
                    if stt_failed || text_failed {
                        warnings.push(
                            "One or more stored API keys could not be decrypted on this device and can be re-entered or reset."
                                .to_string(),
                        );
                    }
                    let warning = if warnings.is_empty() {
                        None
                    } else {
                        // One per line: the panel localizes each on its own.
                        Some(warnings.join("\n"))
                    };
                    (cfg, warning)
                }
                Err(e) => {
                    let snapshotted = back_up_corrupt(&path);
                    // B2: the sealed key blobs in the file are the user's, even
                    // though the rest of it is unreadable. Open them as a
                    // normal load does, so the keys work this session and the
                    // first save after the acknowledge writes them back.
                    let mut cfg = defaults();
                    let (stt_raw, text_raw) = salvage_sealed_literals(&content);
                    let stored_stt = stt_raw.unwrap_or_default();
                    let stored_text = text_raw.unwrap_or_default();
                    let (stt_plain, stt_sealed, _) = open_key(&stored_stt);
                    let (text_plain, text_sealed, _) = open_key(&stored_text);
                    let (stt_host, stt_plain) = unbind_key(stt_plain);
                    let (text_host, text_plain) = unbind_key(text_plain);
                    cfg.ai.stt_api_key = stt_plain.into();
                    cfg.ai.text_api_key = text_plain.into();
                    sealed = SealedKeys {
                        stt: stt_sealed,
                        text: text_sealed,
                    };
                    // The defaults point at the stock endpoints: a key bound
                    // to another host stays on disk, unused.
                    let _ = withhold_rebound_keys(
                        &mut cfg,
                        [stt_host, text_host],
                        [&stored_stt, &stored_text],
                        &mut sealed,
                    );
                    (
                        cfg,
                        Some(format!(
                            "{PARSE_FAILURE_WARNING_PREFIX} ({e}); using defaults. \
                             The previous file was saved with a .corrupt extension{}",
                            if snapshotted {
                                "."
                            } else {
                                " (backup could not be written)."
                            }
                        )),
                    )
                }
            },
            // A fresh install has no file at all. Anything else -- a sharing
            // violation, access denied, a read error -- used to load defaults
            // with no warning, and the next user-initiated save would then
            // overwrite a config the app never actually read. Surface it.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (defaults(), None),
            Err(e) => (
                defaults(),
                Some(format!(
                    "{READ_FAILURE_WARNING_PREFIX} ({e}); using defaults. \
                     Nothing has been overwritten yet."
                )),
            ),
        };
        if let Some(ref w) = warning {
            crate::log::warn(&format!("config load warning: {w}"));
        } else {
            crate::log::info("config loaded successfully");
        }
        config.recents = sanitize_recents(std::mem::take(&mut config.recents));

        Self {
            path,
            current: RwLock::new(config),
            load_warning: RwLock::new(warning),
            sealed: RwLock::new(sealed),
            write_tx: std::sync::Mutex::new(()),
            endpoint_approvals: std::sync::Mutex::new([None, None]),
            pending_hotkey: std::sync::Mutex::new(None),
        }
    }

    /// F-02: records a host the user confirmed for a slot; the next save that
    /// sends that slot's key there may proceed.
    pub fn approve_endpoint(&self, slot: KeySlot, host: String) {
        let i = match slot {
            KeySlot::Stt => 0,
            KeySlot::Text => 1,
        };
        self.endpoint_approvals
            .lock()
            .unwrap_or_else(|e| e.into_inner())[i] = Some(host);
    }

    /// Clears the load warning: the user has seen it and accepts starting
    /// from what was loaded. This is what releases the unread-config gate.
    pub fn acknowledge_load_warning(&self) {
        *self.load_warning.write().unwrap_or_else(|e| e.into_inner()) = None;
        let pending = self
            .pending_hotkey
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(hotkey) = pending {
            let patch = serde_json::json!({ "voice": { "hotkey": hotkey } });
            if let Err(e) = self.save(patch) {
                crate::log::warn(&format!("could not save fallback hotkey {hotkey:?}: {e}"));
            }
        }
    }

    /// Whether `save` is refused right now (a read-failure warning nobody
    /// has acknowledged yet, F16-10).
    pub fn saves_refused(&self) -> bool {
        self.refuse_while_unread().is_err()
    }

    /// R-48: adopts a fallback hotkey in memory while saves are refused --
    /// the shortcut handler matches the in-memory hotkey, so dictation works
    /// now -- and writes it once the warning is acknowledged.
    pub fn set_hotkey_in_memory(&self, hotkey: &str) {
        let _guard = self.write_tx.lock().unwrap_or_else(|e| e.into_inner());
        self.current
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .voice
            .hotkey = hotkey.to_string();
        *self
            .pending_hotkey
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(hotkey.to_string());
    }

    pub fn get(&self) -> Config {
        self.current
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Corrects `general.autostart` in memory without touching the file.
    ///
    /// `setup` reconciles the flag against the Windows Run key before the event
    /// loop serves the first `get_config`. Doing that through `save` wrote the
    /// file at boot, which cleared a `load_warning` nobody had read yet and, on
    /// a lossy load, committed the degraded config over the original.
    pub fn set_autostart_in_memory(&self, enabled: bool) {
        let _guard = self.write_tx.lock().unwrap_or_else(|e| e.into_inner());
        let mut current = self.current.write().unwrap_or_else(|e| e.into_inner());
        current.general.autostart = enabled;
    }

    pub fn save(&self, patch: serde_json::Value) -> Result<Config, String> {
        self.save_with(patch, |_, _| Ok(()))
    }

    /// Read-modify-write in one critical section.
    ///
    /// The previous `preview` + `commit` pair took its snapshot outside the lock
    /// and then wrote the whole `Config`, so a patch that landed in between was
    /// overwritten wholesale rather than merged. `before_commit` runs inside the
    /// lock and sees both sides of the change, which is what the hotkey rebind
    /// needs: it must not interleave with another writer's view of that field.
    pub fn save_with<F>(&self, patch: serde_json::Value, before_commit: F) -> Result<Config, String>
    where
        F: FnOnce(&Config, &Config) -> Result<(), String>,
    {
        // F16-10: while an undelivered read-failure warning is pending, the
        // in-memory config is DEFAULTS, not the user's settings; any save
        // would overwrite the still-unread good file. The boot restore paths
        // already gate on this (widget_restore_can_persist); the save path
        // must too. Cleared by acknowledge_load_warning once seen.
        self.refuse_while_unread()?;
        let _guard = self.write_tx.lock().unwrap_or_else(|e| e.into_inner());
        let current = self.get();
        let current_val = serde_json::to_value(&current).map_err(|e| e.to_string())?;
        let merged = merge_values(current_val, patch)?;
        let mut next: Config = serde_json::from_value(merged).map_err(|e| e.to_string())?;
        // M29: the layout version is the app's, never the renderer's.
        next.schema_version = CONFIG_SCHEMA_VERSION;
        let mut sealed_stt_clear = false;
        let mut sealed_text_clear = false;
        // R-07: a readable key the user did not retype (sentinel echoed, or
        // the field left out of the patch) belongs to the provider it was
        // saved for. A provider switch clears it like KEY_CLEAR instead of
        // sending it to the new provider. An unreadable key (plain value
        // empty, blob in `sealed`) stays across the switch (H-14).
        let stt_switched = next.ai.stt_provider != current.ai.stt_provider;
        let text_switched = next.ai.text_provider != current.ai.text_provider;
        let carried_stt = is_key_sentinel(next.ai.stt_api_key.as_str())
            || next.ai.stt_api_key == current.ai.stt_api_key;
        let carried_text = is_key_sentinel(next.ai.text_api_key.as_str())
            || next.ai.text_api_key == current.ai.text_api_key;
        if stt_switched && carried_stt && !current.ai.stt_api_key.is_empty() {
            next.ai.stt_api_key = Zeroizing::new(KEY_CLEAR.to_string());
        }
        if text_switched && carried_text && !current.ai.text_api_key.is_empty() {
            next.ai.text_api_key = Zeroizing::new(KEY_CLEAR.to_string());
        }
        // The webview only ever saw the sentinel, so echoing it back means the
        // user did not touch the field. Keep the key that is already stored.
        // Assignment (not .clear()) on the clear path: dropping the old
        // Zeroizing is what zeroes the plaintext out of memory.
        if is_key_sentinel(next.ai.stt_api_key.as_str()) {
            next.ai.stt_api_key = current.ai.stt_api_key.clone();
        } else if is_key_clear(next.ai.stt_api_key.as_str()) {
            next.ai.stt_api_key = Zeroizing::new(String::new());
            sealed_stt_clear = true;
        }
        if is_key_sentinel(next.ai.text_api_key.as_str()) {
            next.ai.text_api_key = current.ai.text_api_key.clone();
        } else if is_key_clear(next.ai.text_api_key.as_str()) {
            next.ai.text_api_key = Zeroizing::new(String::new());
            sealed_text_clear = true;
        }
        // Q-08: a pasted key often carries a newline or spaces, which the
        // provider rejects as a bad key. Whitespace alone is no key.
        for key in [&mut next.ai.stt_api_key, &mut next.ai.text_api_key] {
            if key.trim().len() != key.len() {
                let trimmed = Zeroizing::new(key.trim().to_string());
                *key = trimmed;
            }
        }
        if next.general.widget_x == Some(-1.0) {
            next.general.widget_x = None;
        }
        if next.general.widget_y == Some(-1.0) {
            next.general.widget_y = None;
        }
        clamp_auto_stop_seconds(&mut next);
        clamp_ui_scale(&mut next);
        next.voice.stt_vocabulary =
            normalize_vocabulary(std::mem::take(&mut next.voice.stt_vocabulary));
        next.voice.app_rules =
            crate::app_style::normalize_app_rules(std::mem::take(&mut next.voice.app_rules));
        next.voice.replacements =
            crate::replace::normalize_replacements(std::mem::take(&mut next.voice.replacements));
        next.voice.pending_corrections =
            crate::learn::normalize_pending(std::mem::take(&mut next.voice.pending_corrections));
        next.voice.command_hotkey = crate::command::normalize_hotkey(&next.voice.command_hotkey);
        prune_vocabulary_usage(&mut next.voice);
        next.recents = sanitize_recents(std::mem::take(&mut next.recents));

        // Refuse before anything is written: these two values decide where the
        // decrypted API key, the audio and the transcript are sent.
        next.ai.stt_base_url = next.ai.stt_base_url.trim().to_string();
        next.ai.text_base_url = next.ai.text_base_url.trim().to_string();
        validate_base_url(&next.ai.stt_base_url, "The speech-to-text base URL")?;
        validate_base_url(&next.ai.text_base_url, "The text model base URL")?;

        // F-02: a key goes to a host other than a known provider's only after
        // the user confirmed it in the native dialog (confirm_ai_endpoint).
        let mut used_approvals = Vec::new();
        {
            let approvals = self
                .endpoint_approvals
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            for (i, slot) in [KeySlot::Stt, KeySlot::Text].into_iter().enumerate() {
                if let Some(host) = endpoint_needs_confirmation(&current.ai, &next.ai, slot) {
                    if approvals[i].as_deref() != Some(host.as_str()) {
                        return Err(format!("{ENDPOINT_CONFIRM_PREFIX} {} {host}", slot.tag()));
                    }
                    used_approvals.push(i);
                }
            }
        }

        // Side effects that have to agree with the write happen here, still under
        // the lock, so a failure aborts before the file is touched.
        before_commit(&current, &next)?;

        let mut sealed = self.sealed.write().unwrap_or_else(|e| e.into_inner());
        let sealed_snapshot = sealed.clone();
        // H-14: a key this PC cannot open (`sealed` holds its blob, the plain
        // value is empty) is kept across a provider switch. Only a new key or
        // an explicit clear replaces it. A readable key the user did not retype
        // was cleared above (R-07); a retyped one is re-bound to its host.
        if sealed_stt_clear
            || (!next.ai.stt_api_key.is_empty() && next.ai.stt_api_key != current.ai.stt_api_key)
            || (next.ai.stt_provider != current.ai.stt_provider && !next.ai.stt_api_key.is_empty())
        {
            sealed.stt = None;
        }
        if sealed_text_clear
            || (!next.ai.text_api_key.is_empty() && next.ai.text_api_key != current.ai.text_api_key)
            || (next.ai.text_provider != current.ai.text_provider
                && !next.ai.text_api_key.is_empty())
        {
            sealed.text = None;
        }

        if let Err(e) = self.save_to_disk(&next, &sealed) {
            *sealed = sealed_snapshot;
            return Err(e);
        }
        *self.current.write().unwrap_or_else(|e| e.into_inner()) = next.clone();
        if !used_approvals.is_empty() {
            let mut approvals = self
                .endpoint_approvals
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            for i in used_approvals {
                approvals[i] = None;
            }
        }
        // The warning is not cleared here. It is the only pointer to
        // config.json.bak, and writes the user never asked for -- a debounced
        // widget move, for one -- were deleting it before it had been shown.
        // get_config clears it once it has actually been handed to the webview.
        Ok(next)
    }

    pub fn reset(&self) -> Result<Config, String> {
        self.reset_with(|_, _| Ok(()))
    }

    /// The one F16-10 gate: refuses a write while the config file could not be
    /// read, or did not parse (B2). The in-memory config is DEFAULTS then, and
    /// a write would overwrite the still-unread file and the sealed keys in it.
    /// Released only by `acknowledge_load_warning`.
    pub(super) fn refuse_while_unread(&self) -> Result<(), String> {
        self.refuse_while_unread_for("saving")
    }

    /// `doing` is the verb the user was attempting, for the message.
    pub(super) fn refuse_while_unread_for(&self, doing: &str) -> Result<(), String> {
        let warning = self
            .load_warning
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let problem = match warning.as_deref() {
            Some(w) if w.starts_with(READ_FAILURE_WARNING_PREFIX) => "read",
            Some(w) if w.starts_with(PARSE_FAILURE_WARNING_PREFIX) => "parsed",
            _ => return Ok(()),
        };
        Err(format!(
            "Settings are showing defaults because the config file could not be {problem}. \
             Review the warning in Settings before {doing} anything."
        ))
    }

    /// Writes `next` to disk and makes it the in-memory config. The caller
    /// holds `write_tx`.
    pub(super) fn commit_locked(&self, next: Config) -> Result<(), String> {
        let sealed = self
            .sealed
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        self.save_to_disk(&next, &sealed)?;
        *self.current.write().unwrap_or_else(|e| e.into_inner()) = next;
        Ok(())
    }

    pub fn reset_with<F>(&self, before_commit: F) -> Result<Config, String>
    where
        F: FnOnce(&Config, &Config) -> Result<(), String>,
    {
        // FS-001: the same F16-10 gate save_with has. With the warning
        // pending, `current` is DEFAULTS and the real file was never read --
        // a reset would write defaults over the still-unread file (sealed
        // keys included) after the boot warning promised
        // "Nothing has been overwritten yet."
        self.refuse_while_unread_for("resetting")?;
        let _guard = self.write_tx.lock().unwrap_or_else(|e| e.into_inner());
        let current = self.get();
        let next = defaults();
        let sealed = SealedKeys::default();

        before_commit(&current, &next)?;

        self.save_to_disk(&next, &sealed)?;
        // DSS-07: the lossy-load backup is a copy of the old settings; Reset
        // must not leave it behind. Best effort -- a stuck file must not fail
        // a reset that already succeeded.
        match std::fs::remove_file(self.path.with_extension("json.bak")) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => crate::log::warn(&format!("reset: could not delete config.json.bak: {e}")),
        }
        purge_leftover_copies(&self.path);
        *self.sealed.write().unwrap_or_else(|e| e.into_inner()) = sealed;
        *self.current.write().unwrap_or_else(|e| e.into_inner()) = next.clone();
        *self.load_warning.write().unwrap_or_else(|e| e.into_inner()) = None;
        Ok(next)
    }

    pub(super) fn save_to_disk(&self, config: &Config, sealed: &SealedKeys) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let mut disk_copy = config.clone();
        let previous = self.stored_keys_on_disk();
        let current = self.get();
        let prev_stt = if sealed.stt.is_some() || !disk_copy.ai.stt_api_key.is_empty() {
            if disk_copy.ai.stt_provider == current.ai.stt_provider {
                previous.0.as_deref()
            } else {
                None
            }
        } else {
            None
        };
        let prev_text = if sealed.text.is_some() || !disk_copy.ai.text_api_key.is_empty() {
            if disk_copy.ai.text_provider == current.ai.text_provider {
                previous.1.as_deref()
            } else {
                None
            }
        } else {
            None
        };
        // F-02: a key is sealed together with the host it is sent to.
        let stt_bound = if disk_copy.ai.stt_api_key.is_empty() {
            Zeroizing::new(String::new())
        } else {
            bind_key(
                key_host(&disk_copy.ai, KeySlot::Stt).as_deref(),
                &disk_copy.ai.stt_api_key,
            )
        };
        let text_bound = if disk_copy.ai.text_api_key.is_empty() {
            Zeroizing::new(String::new())
        } else {
            bind_key(
                key_host(&disk_copy.ai, KeySlot::Text).as_deref(),
                &disk_copy.ai.text_api_key,
            )
        };
        disk_copy.ai.stt_api_key = seal_key(&stt_bound, sealed.stt.as_deref(), prev_stt)?.into();
        disk_copy.ai.text_api_key =
            seal_key(&text_bound, sealed.text.as_deref(), prev_text)?.into();

        let json = serde_json::to_string_pretty(&disk_copy).map_err(|e| e.to_string())?;

        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let pid = std::process::id();
        let (_in_flight, tmp, mut file) =
            InFlightTemp::open(self.path.parent(), &self.path, ts, pid)?;
        let written = {
            use std::io::Write;
            file.write_all(json.as_bytes())
                .and_then(|()| file.sync_all())
                .map_err(|e| e.to_string())
        };
        if let Err(e) = written {
            // L7: a failed write used to leave the half-written temp (with
            // the transcripts in it) behind.
            drop(file);
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }

        rename_with_retry(&tmp, &self.path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            e.to_string()
        })?;
        crate::log::info("saved config to disk");
        Ok(())
    }

    /// Reads the key fields currently on disk, so an encryption failure can put
    /// them back rather than clobbering them.
    pub(super) fn stored_keys_on_disk(&self) -> (Option<String>, Option<String>) {
        let Ok(text) = read_config_text(&self.path) else {
            return (None, None);
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
            return (None, None);
        };
        let pick = |k: &str| {
            v.get("ai")
                .and_then(|ai| ai.get(k))
                .and_then(|x| x.as_str())
                .map(str::to_string)
        };
        (pick("sttApiKey"), pick("textApiKey"))
    }

    /// The config as the webview may see it, with stored API keys masked.
    ///
    /// This used to return the plaintext keys on every get_config, which put
    /// them in reach of any script running in the renderer.
    pub fn redacted(&self) -> serde_json::Value {
        let mut cfg = self.get();
        if !cfg.ai.stt_api_key.is_empty() {
            cfg.ai.stt_api_key = KEY_SENTINEL.to_string().into();
        }
        if !cfg.ai.text_api_key.is_empty() {
            cfg.ai.text_api_key = KEY_SENTINEL.to_string().into();
        }
        serde_json::to_value(&cfg).unwrap_or_default()
    }

    /// The config for the CALLING webview, by window label.
    ///
    /// Only the Overview renderer (the `main` window) reads
    /// `general.recents` — the menu needs locale/theme/hotkey/mode and the
    /// widget needs theme/locale/voice flags (verified by census over every
    /// `api.config()` caller). Handing the recent-dictation list to every
    /// webview meant the least-privileged one held up to 20 transcripts for
    /// nothing, so under the least-privilege rule every non-main window gets
    /// an empty list. A save path can never break: no webview writes the
    /// list at all — appends happen in Rust at the emit site
    /// (HSA-009), and `update_config` remains the control panel's own
    /// explicitly granted channel.
    pub fn redacted_for(&self, label: &str) -> serde_json::Value {
        let mut value = self.redacted();
        if label != "main" {
            if let Some(obj) = value.as_object_mut() {
                obj.insert("recents".into(), serde_json::json!([]));
            }
            if let Some(pending) = value.pointer_mut("/voice/pendingCorrections") {
                *pending = serde_json::json!([]);
            }
        }
        value
    }
}
