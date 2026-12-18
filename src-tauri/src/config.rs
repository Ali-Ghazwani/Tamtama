//! Settings service for Tamtama.
//!
//! One `config.json` in the Tauri app-data directory, atomic writes,
//! and hotkey/config sync. API keys are DPAPI-encrypted at rest.

use std::path::PathBuf;
use std::sync::RwLock;

mod commands;
mod disk;
mod edits;
mod keys;
mod migrate;
mod model;
mod patch;
mod recents;
mod store;
mod urls;
mod vocabulary;

pub(crate) use self::commands::{
    __cmd__acknowledge_load_warning, __cmd__add_vocabulary_terms, __cmd__clear_recents,
    __cmd__confirm_ai_endpoint, __cmd__correct_recent, __cmd__get_config, __cmd__open_data_dir,
    __cmd__open_key_page, __cmd__open_releases_page, __cmd__reset_config, __cmd__update_config,
    __tauri_command_name_acknowledge_load_warning, __tauri_command_name_add_vocabulary_terms,
    __tauri_command_name_clear_recents, __tauri_command_name_confirm_ai_endpoint,
    __tauri_command_name_correct_recent, __tauri_command_name_get_config,
    __tauri_command_name_open_data_dir, __tauri_command_name_open_key_page,
    __tauri_command_name_open_releases_page, __tauri_command_name_reset_config,
    __tauri_command_name_update_config,
};
pub use self::commands::{
    acknowledge_load_warning, add_vocabulary_terms, clear_recents, confirm_ai_endpoint,
    correct_recent, get_config, open_data_dir, open_key_page, open_releases_page, reset_config,
    update_config,
};
pub use self::keys::{has_credentials, KeySlot};
pub(crate) use self::model::redacted_key;
pub use self::model::{Config, Voice, DEFAULT_HOTKEY_CHAIN};
pub use self::recents::RecentItem;
pub use self::urls::url_is_loopback;
pub use self::vocabulary::{text_model_vocabulary, vocabulary_by_usage};

pub struct Settings {
    pub path: PathBuf,
    current: RwLock<Config>,
    pub load_warning: RwLock<Option<String>>,
    /// Stored blobs that would not decrypt on this machine, kept verbatim so a
    /// save cannot overwrite a key that is merely unreadable here (a roamed
    /// profile, a restored machine, a different Windows account).
    sealed: RwLock<SealedKeys>,
    write_tx: std::sync::Mutex<()>,
    /// F-02: hosts the user confirmed in the native dialog, one per slot
    /// (stt, text), consumed by the next save that needs them.
    endpoint_approvals: std::sync::Mutex<[Option<String>; 2]>,
    /// R-48: a fallback hotkey bound while saves were refused; written by
    /// `acknowledge_load_warning`.
    pending_hotkey: std::sync::Mutex<Option<String>>,
}

#[derive(Default, Debug, Clone)]
struct SealedKeys {
    stt: Option<String>,
    text: Option<String>,
}

// Items the tests below reach through `use super::*`, or other modules' tests
// reach through `crate::config::`.
#[cfg(test)]
use self::commands::{endpoint_prompt, require_main_window};
#[cfg(test)]
use self::disk::{
    back_up_corrupt, back_up_valid, is_leftover_copy_name, open_exclusive_temp_json,
    rename_with_retry,
};
#[cfg(test)]
pub(crate) use self::keys::KNOWN_PROVIDER_HOSTS;
#[cfg(test)]
use self::keys::{
    bind_key, open_key, redact_key_literals, salvage_sealed_literals, seal_key, unbind_key,
};
#[cfg(test)]
use self::keys::{
    binding_matches, endpoint_identity, endpoint_needs_confirmation, key_host, key_optional,
    KEY_CLEAR, KEY_SENTINEL,
};
#[cfg(test)]
use self::migrate::{
    clamp_ui_scale, config_from_merged, from_value_tolerant, migrate_theme, strip_legacy_keys,
    MIN_AUTO_STOP_SECONDS, READ_FAILURE_WARNING_PREFIX, UI_SCALE_MAX, UI_SCALE_MIN,
};
#[cfg(test)]
use self::migrate::{migrate_raw, Migration};
#[cfg(test)]
use self::model::default_auto_stop_seconds;
#[cfg(test)]
pub(crate) use self::model::{defaults, DEFAULT_HOTKEY};
#[cfg(test)]
use self::model::{Ai, General, CONFIG_SCHEMA_VERSION};
#[cfg(test)]
use self::patch::{
    combine_save_and_hotkey_rollback, merge_values, patch_size_exceeds_cap,
    reject_out_of_scope_patch, MAX_CONFIG_PATCH_BYTES, MAX_CONFIG_PATCH_DEPTH,
};
#[cfg(test)]
use self::recents::sanitize_recents;
#[cfg(test)]
use self::recents::{MAX_RECENTS, MAX_RECENT_CHARS};
#[cfg(test)]
use self::urls::{key_page_url, strip_query_and_fragment, validate_base_url, RELEASES_URL};
#[cfg(test)]
use self::vocabulary::{
    normalize_vocabulary, MAX_VOCABULARY_CHARS, MAX_VOCABULARY_TERMS, MAX_VOCABULARY_TERM_CHARS,
};
#[cfg(test)]
use crate::dpapi;
#[cfg(test)]
use zeroize::Zeroizing;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod vocabulary_tests {
    use super::*;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_config_without_a_list_gets_an_empty_vocabulary() {
        // Decision 2026-10-10: no prefilled list. Soniox bills the
        // whole list on every take, so nothing is sent until the user adds
        // terms.
        let (cfg, _) = from_value_tolerant(&serde_json::json!({ "voice": {} }));
        assert_eq!(cfg.voice.stt_vocabulary, Vec::<String>::new());
        assert_eq!(Voice::default().stt_vocabulary, Vec::<String>::new());
        assert_eq!(Config::default().voice.stt_vocabulary, Vec::<String>::new());
    }

    #[test]
    fn a_cleared_vocabulary_stays_empty() {
        let (cfg, _) =
            from_value_tolerant(&serde_json::json!({ "voice": { "sttVocabulary": [] } }));
        assert!(cfg.voice.stt_vocabulary.is_empty());
    }

    #[test]
    fn normalize_trims_drops_empties_and_dedupes_case_insensitively() {
        assert_eq!(
            normalize_vocabulary(strings(&[" API ", "api", "", "   ", "HTML", "Api"])),
            strings(&["API", "HTML"])
        );
    }

    #[test]
    fn normalize_caps_the_term_count() {
        // Room for the ~400-term default list plus the user's own terms.
        let many: Vec<String> = (0..1001).map(|i| format!("t{i}")).collect();
        let out = normalize_vocabulary(many);
        assert_eq!(MAX_VOCABULARY_TERMS, 1_000);
        assert_eq!(out.len(), 1_000);
        assert_eq!(out[999], "t999");
    }

    #[test]
    fn normalize_caps_the_total_characters() {
        // 200 terms of 50 chars = 10,000 chars; only the first 160 fit 8,000.
        let many: Vec<String> = (0..200).map(|i| format!("{i:0>50}")).collect();
        let out = normalize_vocabulary(many);
        assert_eq!(MAX_VOCABULARY_CHARS, 8_000);
        assert_eq!(out.len(), 160);
        assert_eq!(out.iter().map(|t| t.chars().count()).sum::<usize>(), 8_000);
    }

    #[test]
    fn normalize_skips_a_term_that_would_overflow_but_keeps_later_short_ones() {
        // 7,990 chars used; a 20-char term would overflow, a 10-char one fits.
        let mut items: Vec<String> = (0..79).map(|i| format!("{i:0>100}")).collect();
        items.push("z".repeat(90));
        items.push("w".repeat(20));
        items.push("v".repeat(10));
        let out = normalize_vocabulary(items);
        assert_eq!(out.len(), 81);
        assert_eq!(out[80], "v".repeat(10));
    }

    #[test]
    fn normalize_drops_a_single_overlong_term() {
        assert_eq!(MAX_VOCABULARY_TERM_CHARS, 100);
        let long = "x".repeat(101);
        let exact = "y".repeat(100);
        assert_eq!(
            normalize_vocabulary(vec![long, exact.clone(), "API".into()]),
            vec![exact, "API".to_string()]
        );
    }

    #[test]
    fn vocabulary_is_normalized_on_load() {
        let (cfg, _) = from_value_tolerant(&serde_json::json!({
            "voice": { "sttVocabulary": [" React ", "react", ""] }
        }));
        assert_eq!(cfg.voice.stt_vocabulary, strings(&["React"]));
    }

    #[test]
    fn vocabulary_is_normalized_on_save() {
        let path = std::env::temp_dir().join(format!(
            "tamtama-test-vocab-save-{}.json",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        let settings = Settings::new(path.clone());
        settings
            .save(serde_json::json!({ "voice": { "sttVocabulary": [" Tauri ", "TAURI", "Vite"] } }))
            .unwrap();
        assert_eq!(
            settings.get().voice.stt_vocabulary,
            strings(&["Tauri", "Vite"])
        );
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("json.bak"));
    }
}

#[cfg(test)]
mod unreadable_config_tests {
    //! B2 / M25 / L8: a config.json that is valid but starts with a BOM, or that
    //! does not parse, must never cost the user their sealed API keys.
    use super::*;

    const BOM: [u8; 3] = [0xEF, 0xBB, 0xBF];

    /// The key inside a sealed blob, without the F-02 host binding.
    fn unsealed_key(stored: &str) -> String {
        unbind_key(dpapi::unprotect(stored)).1
    }

    fn fresh_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tamtama-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn corrupt_snapshots(dir: &std::path::Path) -> Vec<PathBuf> {
        std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                let n = p.file_name().unwrap().to_string_lossy().into_owned();
                n.starts_with("config_") && n.ends_with(".corrupt")
            })
            .collect()
    }

    fn disk_json(path: &std::path::Path) -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    }

    /// A real config on disk with two sealed keys and a non-default setting,
    /// prefixed with a UTF-8 BOM (what Notepad and PowerShell 5 write).
    fn bom_config(dir: &std::path::Path) -> PathBuf {
        let path = dir.join("config.json");
        let writer = Settings::new(path.clone());
        writer
            .save(serde_json::json!({
                "general": { "locale": "ar" },
                "ai": { "sttApiKey": "sk-stt-secret", "textApiKey": "sk-text-secret" }
            }))
            .unwrap();
        let mut bytes = BOM.to_vec();
        bytes.extend(std::fs::read(&path).unwrap());
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn unparseable(dir: &std::path::Path) -> (Settings, PathBuf, Vec<u8>) {
        let path = dir.join("config.json");
        let content = br#"{not json"#.to_vec();
        std::fs::write(&path, &content).unwrap();
        (Settings::new(path.clone()), path, content)
    }

    fn recent(id: &str) -> RecentItem {
        RecentItem {
            id: id.into(),
            text: "hello".into(),
            transcript: "hello".into(),
            mode: "raw".into(),
            timestamp: "2026-10-10T00:00:00Z".into(),
            ..RecentItem::default()
        }
    }

    // Example 1.
    #[test]
    fn a_bom_prefixed_config_loads_cleanly_with_its_keys() {
        let _guard = dpapi::SEAL_TEST_GUARD
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = fresh_dir("bom-load");
        let path = bom_config(&dir);

        let settings = Settings::new(path);

        assert_eq!(settings.load_warning.read().unwrap().as_deref(), None);
        let cfg = settings.get();
        assert_eq!(cfg.general.locale, "ar");
        assert_eq!(cfg.ai.stt_api_key.as_str(), "sk-stt-secret");
        assert_eq!(cfg.ai.text_api_key.as_str(), "sk-text-secret");
        assert!(corrupt_snapshots(&dir).is_empty(), "nothing was corrupt");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Example 1, edge: only ONE leading BOM is stripped.
    #[test]
    fn two_leading_boms_are_still_unparseable() {
        let dir = fresh_dir("bom-twice");
        let path = dir.join("config.json");
        let mut bytes = BOM.to_vec();
        bytes.extend(BOM);
        bytes.extend(br#"{"general":{"locale":"ar"}}"#);
        std::fs::write(&path, bytes).unwrap();

        let settings = Settings::new(path);

        let warning = settings.load_warning.read().unwrap().clone().unwrap();
        assert!(
            warning.starts_with("Config could not be parsed"),
            "{warning}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Example 2: keys that decrypt are still sealed on disk after a save, and
    // the save does not write a BOM.
    #[test]
    fn a_save_after_a_bom_load_keeps_both_keys_sealed_and_writes_no_bom() {
        let _guard = dpapi::SEAL_TEST_GUARD
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = fresh_dir("bom-save");
        let path = bom_config(&dir);
        let settings = Settings::new(path.clone());

        settings
            .save(serde_json::json!({ "general": { "widgetX": 120.0 } }))
            .unwrap();

        let bytes = std::fs::read(&path).unwrap();
        assert_ne!(bytes[..3], BOM, "the save path must not write a BOM");
        let disk = disk_json(&path);
        for (field, plain) in [
            ("sttApiKey", "sk-stt-secret"),
            ("textApiKey", "sk-text-secret"),
        ] {
            let stored = disk["ai"][field].as_str().unwrap();
            assert!(
                stored.starts_with("dpapi:"),
                "{field} must stay sealed: {stored:?}"
            );
            assert_eq!(unsealed_key(stored), plain, "{field} must be unchanged");
        }
        assert_eq!(disk["general"]["locale"], "ar");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Example 2: blobs this machine cannot open are kept byte for byte.
    #[test]
    fn a_save_after_a_bom_load_keeps_unopenable_blobs_byte_identical() {
        let dir = fresh_dir("bom-blobs");
        let path = dir.join("config.json");
        let mut bytes = BOM.to_vec();
        bytes.extend(
            br#"{"ai":{"sttApiKey":"dpapi:AAAA","textApiKey":"dpapi:BBBB"},"general":{"locale":"ar"}}"#,
        );
        std::fs::write(&path, bytes).unwrap();
        let settings = Settings::new(path.clone());
        assert_eq!(
            settings.get().general.locale,
            "ar",
            "the BOM file must load"
        );

        settings
            .save(serde_json::json!({ "general": { "widgetX": 120.0 } }))
            .unwrap();

        let disk = disk_json(&path);
        assert_eq!(disk["ai"]["sttApiKey"], "dpapi:AAAA");
        assert_eq!(disk["ai"]["textApiKey"], "dpapi:BBBB");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Example 3.
    #[test]
    fn an_unparseable_config_loads_defaults_with_a_parse_warning() {
        let dir = fresh_dir("parse-warning");
        let (settings, _, _) = unparseable(&dir);

        assert_eq!(settings.get(), defaults());
        let warning = settings.load_warning.read().unwrap().clone().unwrap();
        assert!(warning.contains("could not be parsed"), "{warning}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Example 4.
    #[test]
    fn every_write_is_refused_while_a_parse_failure_is_unacknowledged() {
        let dir = fresh_dir("parse-gate");
        let (settings, path, before) = unparseable(&dir);

        let results = [
            settings.save(serde_json::json!({})).map(|_| ()),
            settings.reset().map(|_| ()),
            settings.append_recent(recent("a")),
            settings.correct_recent("a", "x").map(|_| ()),
            settings
                .add_vocabulary_terms(vec!["Tauri".into()])
                .map(|_| ()),
        ];

        for (i, result) in results.iter().enumerate() {
            let err = result
                .as_ref()
                .expect_err(&format!("write #{i} must be refused"));
            assert!(err.contains("could not be parsed"), "#{i}: {err}");
        }
        assert_eq!(
            std::fs::read(&path).unwrap(),
            before,
            "file must be untouched"
        );
        assert!(
            settings.load_warning.read().unwrap().is_some(),
            "refusal keeps the warning"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Example 4, wording: each refusal names what the user was attempting.
    #[test]
    fn the_refusal_names_the_verb_the_user_was_attempting() {
        let dir = fresh_dir("gate-verbs");
        let (settings, _, _) = unparseable(&dir);

        let save = settings.save(serde_json::json!({})).unwrap_err();
        let reset = settings.reset().unwrap_err();

        assert!(save.contains("before saving anything"), "{save}");
        assert!(reset.contains("before resetting anything"), "{reset}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Example 7.
    #[test]
    fn acknowledging_a_parse_failure_allows_saves_again() {
        let _guard = dpapi::SEAL_TEST_GUARD
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = fresh_dir("parse-ack");
        let (settings, path, _) = unparseable(&dir);
        assert!(settings.save(serde_json::json!({})).is_err());

        settings.acknowledge_load_warning();

        assert!(settings.load_warning.read().unwrap().is_none());
        settings
            .save(serde_json::json!({ "general": { "locale": "ar" } }))
            .unwrap();
        assert_eq!(disk_json(&path)["general"]["locale"], "ar");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Example 5.
    #[test]
    fn the_corrupt_snapshot_keeps_sealed_blobs_and_redacts_plaintext() {
        let dir = fresh_dir("corrupt-keeps-seal");
        let path = dir.join("config.json");
        std::fs::write(
            &path,
            r#"{"ai":{"sttApiKey": "dpapi:AAAA","textApiKey":"sk-plaintext","sttProvider":"groq"},"general":{"#,
        )
        .unwrap();

        let settings = Settings::new(path);

        let snaps = corrupt_snapshots(&dir);
        assert_eq!(snaps.len(), 1);
        let snap = std::fs::read_to_string(&snaps[0]).unwrap();
        assert!(
            snap.contains(r#""sttApiKey": "dpapi:AAAA""#),
            "sealed blob verbatim: {snap}"
        );
        assert!(
            !snap.contains("sk-plaintext"),
            "plaintext must be gone: {snap}"
        );
        assert!(
            snap.contains(&format!(r#""textApiKey":"{KEY_SENTINEL}""#)),
            "{snap}"
        );
        assert!(snap.contains("groq"), "diagnostic content survives");
        let warning = settings.load_warning.read().unwrap().clone().unwrap();
        assert!(warning.contains(".corrupt"), "{warning}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_key_truncated_mid_blob_is_still_redacted() {
        let redacted = redact_key_literals(r#"{"ai":{"sttApiKey":"dpapi:AAA"#);
        assert!(!redacted.contains("dpapi:AAA"), "{redacted}");
        assert!(redacted.contains(KEY_SENTINEL), "{redacted}");
    }

    // Example 6 (L8).
    #[test]
    fn the_sentinel_is_never_a_usable_key() {
        for stored in [KEY_SENTINEL, KEY_CLEAR, " __tamtama_stored_key__\n"] {
            assert_eq!(open_key(stored), (String::new(), None, false), "{stored:?}");
        }
        // Real plaintext from an older build is still a key.
        assert_eq!(
            open_key("sk-legacy"),
            ("sk-legacy".to_string(), None, false)
        );
    }

    #[test]
    fn a_restored_backup_with_the_sentinel_has_no_key_and_a_save_does_not_seal_it() {
        let _guard = dpapi::SEAL_TEST_GUARD
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = fresh_dir("sentinel-key");
        let path = dir.join("config.json");
        std::fs::write(
            &path,
            format!(r#"{{"ai":{{"sttApiKey":"{KEY_SENTINEL}","textApiKey":"{KEY_CLEAR}"}}}}"#),
        )
        .unwrap();

        let settings = Settings::new(path.clone());

        let cfg = settings.get();
        assert_eq!(cfg.ai.stt_api_key.as_str(), "");
        assert_eq!(cfg.ai.text_api_key.as_str(), "");
        let status = crate::voice::status_of(&cfg);
        assert!(!status.stt_key_set && !status.text_key_set);
        settings
            .save(serde_json::json!({ "general": { "locale": "ar" } }))
            .unwrap();
        let disk = disk_json(&path);
        assert_eq!(disk["ai"]["sttApiKey"], "");
        assert_eq!(disk["ai"]["textApiKey"], "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn snapshot_text(dir: &std::path::Path) -> String {
        let snaps = corrupt_snapshots(dir);
        assert_eq!(snaps.len(), 1);
        std::fs::read_to_string(&snaps[0]).unwrap()
    }

    /// Two really sealed keys, then the closing brace of the file is cut off:
    /// the shape a half-written config leaves behind.
    fn unparseable_with_sealed_keys(dir: &std::path::Path) -> (Settings, PathBuf, Vec<u8>) {
        let path = dir.join("config.json");
        let writer = Settings::new(path.clone());
        writer
            .save(serde_json::json!({
                "ai": { "sttApiKey": "sk-stt-secret", "textApiKey": "sk-text-secret" }
            }))
            .unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let cut = text.trim_end().trim_end_matches('}').to_string();
        std::fs::write(&path, &cut).unwrap();
        (Settings::new(path.clone()), path, cut.into_bytes())
    }

    // Example 11.
    #[test]
    fn a_plaintext_key_that_starts_with_dpapi_is_redacted_in_the_snapshot() {
        let dir = fresh_dir("corrupt-fake-seal");
        std::fs::write(
            dir.join("config.json"),
            r#"{"ai":{"sttApiKey": "dpapi:sk-live-secret","#,
        )
        .unwrap();
        let _settings = Settings::new(dir.join("config.json"));
        let snap = snapshot_text(&dir);
        assert!(!snap.contains("sk-live-secret"), "{snap}");
        assert!(snap.contains(KEY_SENTINEL), "{snap}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Example 12.
    #[test]
    fn an_escaped_tail_after_a_dpapi_prefix_is_redacted_in_the_snapshot() {
        let redacted =
            redact_key_literals(r#"{"ai":{"textApiKey":"dpapi:AAAA\"sk-tail-secret","x":1}"#);
        assert!(!redacted.contains("sk-tail-secret"), "{redacted}");
        assert!(redacted.contains(KEY_SENTINEL), "{redacted}");
    }

    #[test]
    fn only_a_prefix_plus_base64_counts_as_a_sealed_blob_for_redaction() {
        for kept in ["dpapi:AAAA", "dpapi:QUJD+/==", "dpapi:abc123"] {
            let text = format!(r#"{{"ai":{{"sttApiKey":"{kept}"}}"#);
            assert_eq!(redact_key_literals(&text), text, "{kept} must be kept");
        }
        for dropped in [
            "dpapi:",
            "dpapi:sk-live",
            "dpapi:AA AA",
            "dpapi:AA\\nAA",
            "sk-plain",
        ] {
            let text = format!(r#"{{"ai":{{"sttApiKey":"{dropped}"}}"#);
            assert!(
                redact_key_literals(&text).contains(KEY_SENTINEL),
                "{dropped} must be redacted"
            );
        }
    }

    // Example 13.
    #[test]
    fn back_up_valid_redacts_a_plaintext_key_that_starts_with_dpapi() {
        let dir = fresh_dir("bak-fake-seal");
        let path = dir.join("config.json");
        let raw = serde_json::json!({
            "ai": { "sttApiKey": "dpapi:sk-live-secret", "textApiKey": "dpapi:QUJDREVG" }
        });
        back_up_valid(&path, &raw);
        let bak = std::fs::read_to_string(path.with_extension("json.bak")).unwrap();
        assert!(!bak.contains("sk-live-secret"), "{bak}");
        assert!(
            bak.contains("dpapi:QUJDREVG"),
            "a real-looking blob is kept"
        );
        // A normal load treats the fake as an undecryptable blob: no usable key.
        assert_eq!(
            open_key("dpapi:sk-live-secret"),
            (
                String::new(),
                Some("dpapi:sk-live-secret".to_string()),
                true
            )
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Example 14.
    #[test]
    fn sealed_keys_in_an_unparseable_config_are_still_usable() {
        let _guard = dpapi::SEAL_TEST_GUARD
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = fresh_dir("salvage-use");
        let (settings, _, _) = unparseable_with_sealed_keys(&dir);

        let warning = settings.load_warning.read().unwrap().clone().unwrap();
        assert!(
            warning.starts_with("Config could not be parsed"),
            "{warning}"
        );
        let cfg = settings.get();
        assert_eq!(cfg.ai.stt_api_key.as_str(), "sk-stt-secret");
        assert_eq!(cfg.ai.text_api_key.as_str(), "sk-text-secret");
        let status = crate::voice::status_of(&cfg);
        assert!(status.stt_key_set && status.text_key_set);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Examples 15 and 16.
    #[test]
    fn salvaged_keys_stay_behind_the_gate_and_are_written_back_sealed_after_acknowledge() {
        let _guard = dpapi::SEAL_TEST_GUARD
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = fresh_dir("salvage-save");
        let (settings, path, before) = unparseable_with_sealed_keys(&dir);

        assert!(settings.save(serde_json::json!({})).is_err());
        assert_eq!(
            std::fs::read(&path).unwrap(),
            before,
            "gate: nothing written"
        );

        settings.acknowledge_load_warning();
        settings
            .save(serde_json::json!({ "general": { "widgetX": 120.0 } }))
            .unwrap();

        let disk = disk_json(&path);
        for (field, plain) in [
            ("sttApiKey", "sk-stt-secret"),
            ("textApiKey", "sk-text-secret"),
        ] {
            let stored = disk["ai"][field].as_str().unwrap();
            assert!(stored.starts_with("dpapi:"), "{field}: {stored:?}");
            assert_eq!(unsealed_key(stored), plain);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Example 17.
    #[test]
    fn a_salvaged_blob_this_machine_cannot_open_is_kept_byte_identical() {
        let dir = fresh_dir("salvage-foreign");
        let path = dir.join("config.json");
        std::fs::write(&path, r#"{"ai":{"sttApiKey": "dpapi:AAAA","general":{"#).unwrap();
        let settings = Settings::new(path.clone());
        assert_eq!(settings.get().ai.stt_api_key.as_str(), "");

        settings.acknowledge_load_warning();
        settings
            .save(serde_json::json!({ "general": { "widgetX": 120.0 } }))
            .unwrap();

        assert_eq!(disk_json(&path)["ai"]["sttApiKey"], "dpapi:AAAA");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Example 18: a plaintext literal in an unparseable file is untrusted text.
    // A normal load re-seals plaintext, but only from a file that parsed.
    #[test]
    fn a_plaintext_key_in_an_unparseable_config_is_neither_salvaged_nor_snapshotted() {
        let dir = fresh_dir("salvage-plain");
        let path = dir.join("config.json");
        std::fs::write(&path, r#"{"ai":{"sttApiKey": "sk-plaintext","#).unwrap();

        let settings = Settings::new(path.clone());

        assert_eq!(settings.get().ai.stt_api_key.as_str(), "");
        assert!(!snapshot_text(&dir).contains("sk-plaintext"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Example 19.
    #[test]
    fn a_padded_sentinel_in_a_patch_keeps_the_stored_key() {
        let _guard = dpapi::SEAL_TEST_GUARD
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = fresh_dir("padded-sentinel");
        let settings = Settings::new(dir.join("config.json"));
        settings
            .save(serde_json::json!({ "ai": { "sttApiKey": "sk-stt-secret" } }))
            .unwrap();

        settings
            .save(serde_json::json!({ "ai": { "sttApiKey": " __tamtama_stored_key__\n" } }))
            .unwrap();

        assert_eq!(settings.get().ai.stt_api_key.as_str(), "sk-stt-secret");
        let stored = disk_json(&dir.join("config.json"))["ai"]["sttApiKey"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(unsealed_key(&stored), "sk-stt-secret");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Example 20.
    #[test]
    fn a_padded_clear_marker_in_a_patch_clears_the_key() {
        let _guard = dpapi::SEAL_TEST_GUARD
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = fresh_dir("padded-clear");
        let settings = Settings::new(dir.join("config.json"));
        settings
            .save(serde_json::json!({ "ai": { "textApiKey": "sk-text-secret" } }))
            .unwrap();

        settings
            .save(serde_json::json!({ "ai": { "textApiKey": "  __tamtama_clear_key__ " } }))
            .unwrap();

        assert_eq!(settings.get().ai.text_api_key.as_str(), "");
        assert_eq!(disk_json(&dir.join("config.json"))["ai"]["textApiKey"], "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn salvage_takes_the_last_sealed_literal_per_field_and_skips_other_values() {
        let text = r#"{"sttApiKey":"dpapi:AAAA","textApiKey":"dpapi:CCCC",
            "sttApiKey":"dpapi:BBBB","textApiKey":"plain","sttApiKey":"plain2","#;
        assert_eq!(
            salvage_sealed_literals(text),
            (
                Some("dpapi:BBBB".to_string()),
                Some("dpapi:CCCC".to_string())
            )
        );
        assert_eq!(
            salvage_sealed_literals(r#"{"sttApiKey":"sk-x""#),
            (None, None)
        );
    }
}
