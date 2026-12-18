use super::*;

/// The whole `config` module's source (submodules first, the root last, so the
/// root's `#[cfg(test)]` tail is the final thing in it). The pin tests below
/// read this instead of one file, so a pinned line passes wherever it lives.
const CONFIG_SOURCE: &str = concat!(
    include_str!("model.rs"),
    include_str!("vocabulary.rs"),
    include_str!("recents.rs"),
    include_str!("keys.rs"),
    include_str!("disk.rs"),
    include_str!("migrate.rs"),
    include_str!("urls.rs"),
    include_str!("patch.rs"),
    include_str!("store.rs"),
    include_str!("edits.rs"),
    include_str!("commands.rs"),
    include_str!("../config.rs"),
);

#[test]
fn back_up_corrupt_prunes_previous_corrupt_snapshots() {
    // Isolated in its own subdirectory -- back_up_corrupt scans its
    // whole parent directory for config_*.corrupt files, which would
    // otherwise collide with other tests' temp files.
    let dir =
        std::env::temp_dir().join(format!("tamtama-test-corrupt-prune-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let config_path = dir.join("config.json");
    std::fs::write(&config_path, "not valid json").unwrap();

    // A snapshot left behind by an earlier corruption, potentially
    // carrying a legacy plaintext key.
    let old_corrupt = dir.join("config_1000000000.corrupt");
    std::fs::write(&old_corrupt, "old_plaintext_key_leftover").unwrap();

    back_up_corrupt(&config_path);

    assert!(!old_corrupt.exists(), "the old snapshot must be pruned");
    let remaining: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy().into_owned();
            name.starts_with("config_") && name.ends_with(".corrupt")
        })
        .collect();
    assert_eq!(
        remaining.len(),
        1,
        "exactly one corrupt snapshot must survive"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn back_up_valid_redacts_api_keys_before_writing_the_bak_file() {
    // dpapi::Unprotected::Plaintext exists precisely because installs
    // that predate DPAPI sealing wrote keys to disk unencrypted; loading
    // one of those (or any config with a dropped field) used to
    // fs::copy the file byte-for-byte into config.json.bak, which is
    // never re-encrypted or pruned afterward, and which "Open data
    // folder" (open_data_dir) then hands the user's file browser
    // unfiltered -- e.g. during a support screen-share.
    let dir =
        std::env::temp_dir().join(format!("tamtama-test-backup-redact-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let config_path = dir.join("config.json");
    let raw = serde_json::json!({
        "ai": {
            "sttApiKey": "sk-plaintext-leftover-from-before-dpapi",
            "textApiKey": "sk-another-plaintext-key",
            "sttProvider": "groq"
        }
    });
    std::fs::write(&config_path, serde_json::to_string(&raw).unwrap()).unwrap();

    back_up_valid(&config_path, &raw);

    let bak_content = std::fs::read_to_string(config_path.with_extension("json.bak")).unwrap();
    assert!(
        !bak_content.contains("sk-plaintext-leftover-from-before-dpapi"),
        "the STT key must not survive into the backup file"
    );
    assert!(
        !bak_content.contains("sk-another-plaintext-key"),
        "the text key must not survive into the backup file"
    );
    // Everything else -- needed to diagnose what was actually dropped --
    // must still be there.
    assert!(bak_content.contains("groq"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_data_folder_opens_through_the_system_root_explorer_f16_46() {
    let src = CONFIG_SOURCE;
    let prod = src.split("#[cfg(test)]").next().unwrap_or("");
    assert!(
        prod.contains(r#"std::env::var("SystemRoot")"#),
        "the explorer path must be built from the system root"
    );
    assert!(
        prod.contains(r#"format!("{root}\\explorer.exe")"#),
        "the absolute path must be built explicitly"
    );
    assert!(
        !prod.contains(r#"Command::new("explorer")"#),
        "the bare-name spawn must be gone (the fallback is a runtime value, not this literal)"
    );
}

#[test]
fn the_backup_warning_describes_the_sanitized_copy_f16_73() {
    let src = CONFIG_SOURCE;
    let prod = src.split("#[cfg(test)]\nmod tests").next().unwrap_or(src);
    assert!(
        !prod.contains("The previous file was copied"),
        "the warning must not claim a byte copy of the previous file"
    );
    assert!(
        prod.contains("plaintext API keys redacted"),
        "the warning must disclose the redaction"
    );
    assert!(prod.contains("sanitized copy"));
}

#[test]
fn back_up_valid_keeps_the_sealed_blob_and_redacts_plaintext_f16_44() {
    let path =
        std::env::temp_dir().join(format!("tamtama-test-bak-seal-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("json.bak"));
    let raw = serde_json::json!({
        "ai": { "sttApiKey": "dpapi:QUJDREVG", "textApiKey": "plain-secret" }
    });
    back_up_valid(&path, &raw);
    let bak = std::fs::read_to_string(path.with_extension("json.bak")).unwrap();
    assert!(
        bak.contains("dpapi:QUJDREVG"),
        "the sealed blob is machine-bound and must survive verbatim"
    );
    assert!(!bak.contains("plain-secret"), "plaintext is still redacted");
    assert!(
        bak.contains(KEY_SENTINEL),
        "the plaintext slot carries the sentinel"
    );
    let _ = std::fs::remove_file(path.with_extension("json.bak"));
}

#[test]
fn back_up_corrupt_redacts_api_keys_in_the_snapshot() {
    // The corrupt snapshot lives in the same "Open data folder" the .bak
    // does, and a file that no longer parses can still hold a legacy
    // plaintext key -- the raw fs::copy this replaced carried it straight
    // into config_*.corrupt.
    let dir = std::env::temp_dir().join(format!(
        "tamtama-test-corrupt-redact-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let config_path = dir.join("config.json");
    // Valid text, invalid JSON (truncated) -- exactly the shape a
    // half-written config leaves behind, with both keys still in it.
    std::fs::write(
            &config_path,
            r#"{"ai":{"sttApiKey":"sk-corrupt-plaintext","textApiKey":"sk-corrupt-text","sttProvider":"groq"},"general":{"#,
        )
        .unwrap();

    back_up_corrupt(&config_path);

    let snapshot: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy().into_owned();
            name.starts_with("config_") && name.ends_with(".corrupt")
        })
        .collect();
    assert_eq!(snapshot.len(), 1, "exactly one corrupt snapshot must exist");
    let content = std::fs::read_to_string(snapshot[0].path()).unwrap();
    assert!(
        !content.contains("sk-corrupt-plaintext"),
        "the STT key must not survive into the corrupt snapshot"
    );
    assert!(
        !content.contains("sk-corrupt-text"),
        "the text key must not survive into the corrupt snapshot"
    );
    assert!(
        content.contains(KEY_SENTINEL),
        "the redaction leaves the sentinel in place of each key"
    );
    assert!(
        content.contains("groq"),
        "diagnostic content must survive the redaction"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_key_truncated_mid_value_is_redacted_too_fs_004() {
    // FS-004: the redaction pattern required a closing quote, so the
    // classic half-write truncation -- the file ends INSIDE the key
    // value -- matched nothing and the partial key landed verbatim in
    // the .corrupt snapshot.
    let truncated = r#"{"ai":{"sttProvider":"groq","sttApiKey":"sk-half-writt"#;
    let redacted = redact_key_literals(truncated);
    assert!(
        !redacted.contains("sk-half-writt"),
        "a truncated key value must not survive the redaction"
    );
    assert!(
        redacted.contains(&format!(r#""sttApiKey":"{KEY_SENTINEL}""#)),
        "the sentinel replaces the partial value, quote repaired"
    );
    assert!(redacted.contains("groq"), "other content survives");

    let complete = r#"{"ai":{"sttApiKey":"sk-full-key","sttModel":"x""#;
    let both = redact_key_literals(complete);
    assert!(
        !both.contains("sk-full-key"),
        "the complete-value pass keeps working"
    );
}

#[test]
fn back_up_corrupt_handles_non_utf8_input_without_panicking() {
    // A corrupt file may not even be text. The lossy redaction path must
    // still produce a snapshot rather than fail the app's startup path.
    let dir = std::env::temp_dir().join(format!(
        "tamtama-test-corrupt-binary-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let config_path = dir.join("config.json");
    std::fs::write(&config_path, [0xffu8, 0xfe, 0x00, 0x80, 0x7f]).unwrap();

    back_up_corrupt(&config_path);

    let snapshot: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy().into_owned();
            name.starts_with("config_") && name.ends_with(".corrupt")
        })
        .collect();
    assert_eq!(snapshot.len(), 1, "binary garbage still gets a snapshot");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_old_config_gets_the_new_interface_size_once() {
    // A config written before the Interface size control existed carries
    // no migration flag, so it lands on the CURRENT default (F20: 100%)
    // exactly once — after that, whatever the user picked is deliberate.
    let path = std::env::temp_dir().join(format!(
        "tamtama-test-uiscale-migrate-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    std::fs::write(&path, r#"{"general":{"uiScale":1.0,"locale":"en"}}"#).unwrap();

    let settings = Settings::new(path.clone());
    let cfg = settings.get();
    assert_eq!(
        cfg.general.ui_scale,
        defaults().general.ui_scale,
        "a pre-control file was never a deliberate choice -- it tracks the current default"
    );
    assert!(cfg.general.ui_scale_migrated, "the bump must not repeat");

    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_deliberate_interface_size_survives_reload() {
    // Once migrated, whatever the user picked is left alone.
    let path = std::env::temp_dir().join(format!(
        "tamtama-test-uiscale-keep-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    std::fs::write(
        &path,
        r#"{"general":{"uiScale":1.0,"uiScaleMigrated":true,"locale":"en"}}"#,
    )
    .unwrap();

    let settings = Settings::new(path.clone());
    assert_eq!(
        settings.get().general.ui_scale,
        1.0,
        "a migrated config keeps the size the user chose, even the smallest one"
    );

    let _ = std::fs::remove_file(&path);
}

#[test]
fn defaults_have_valid_settings() {
    let def = defaults();
    assert_eq!(def.general.locale, "en");
    assert_eq!(def.ai.stt_provider, "groq");
    assert_eq!(def.general.ui_scale, 1.0, "F20: the base zoom is 100%");
    assert_eq!(def.voice.hotkey, "Win + Alt + Space");
    assert_eq!(def.general.widget_x, None);
    assert_eq!(def.general.widget_y, None);
    assert!(
        def.general.auto_paste,
        "paste into the active app is the default"
    );
    assert!(
        !def.general.auto_enter,
        "auto-Enter must stay opt-in: Enter sends messages and runs commands"
    );
    assert!(
        def.general.auto_paste_migrated,
        "Reset and new installs must not look like a pre-default auto-paste file"
    );
    assert!(
        def.general.ui_scale_migrated,
        "Reset and new installs must not look like a pre-control ui-scale file either"
    );
    assert!(
        def.voice.auto_stop_enabled,
        "silence auto-stop is the default way a take ends"
    );
    assert_eq!(def.voice.auto_stop_seconds, 5);
    assert!(
        def.recents.is_empty(),
        "new installs have no stored recents"
    );
}

#[test]
fn an_old_config_gets_auto_paste_on_once() {
    let path = std::env::temp_dir().join(format!(
        "tamtama-test-autopaste-migrate-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    std::fs::write(&path, r#"{"general":{"autoPaste":false,"locale":"en"}}"#).unwrap();

    let settings = Settings::new(path.clone());
    let cfg = settings.get();
    assert!(
        cfg.general.auto_paste,
        "the old Default of false was never a deliberate off"
    );
    assert!(cfg.general.auto_paste_migrated, "the bump must not repeat");

    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_deliberate_auto_paste_off_survives_reload() {
    let path = std::env::temp_dir().join(format!(
        "tamtama-test-autopaste-keep-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    std::fs::write(
        &path,
        r#"{"general":{"autoPaste":false,"autoPasteMigrated":true,"locale":"en"}}"#,
    )
    .unwrap();

    let settings = Settings::new(path.clone());
    assert!(
        !settings.get().general.auto_paste,
        "after the one-shot bump, Off is a real choice"
    );

    let _ = std::fs::remove_file(&path);
}

#[test]
fn an_unreadable_config_file_warns_instead_of_silently_loading_defaults() {
    // A locked or permission-denied config.json used to load defaults with
    // no warning at all; the next save would then overwrite the real file.
    // A directory in the file's place fails the read with something other
    // than NotFound on every platform.
    let dir = std::env::temp_dir().join(format!("tamtama-test-unreadable-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let config_path = dir.join("config.json");
    std::fs::create_dir(&config_path).unwrap();

    let settings = Settings::new(config_path.clone());
    assert!(
        settings
            .load_warning
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .is_some(),
        "a non-NotFound read error must surface as a load warning"
    );
    assert_eq!(settings.get(), defaults());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_save_while_a_read_failure_warning_is_pending_is_refused_f16_10() {
    // Same fixture as the test above: a directory in the file's place makes
    // the read fail with something other than NotFound. The in-memory
    // config is DEFAULTS and the real file was never read, so an automatic
    // save (the per-dictation recents persist) would overwrite it (F16-10).
    let dir = std::env::temp_dir().join(format!(
        "tamtama-test-unreadable-save-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let config_path = dir.join("config.json");
    std::fs::create_dir(&config_path).unwrap();

    let settings = Settings::new(config_path.clone());
    let err = settings.save(serde_json::json!({})).unwrap_err();
    assert!(err.contains("could not be read"), "got: {err}");
    // The refusal must not consume the warning either:
    assert!(settings.load_warning.read().unwrap().is_some());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_reset_while_a_read_failure_warning_is_pending_is_refused_f16_10() {
    // FS-001: reset_with must refuse exactly like save_with. With the
    // warning pending, the in-memory config is DEFAULTS and the real file
    // was never read -- a reset wrote defaults over the still-unread file
    // and destroyed its sealed keys, breaking the boot warning's own
    // "Nothing has been overwritten yet." promise. A readable file with
    // real content plus a hand-seeded pending warning is the fixture: the
    // refusal must leave that file byte-for-byte intact.
    let dir = std::env::temp_dir().join(format!(
        "tamtama-test-unreadable-reset-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let config_path = dir.join("config.json");
    let real = r#"{"general":{"locale":"ar"}}"#;
    std::fs::write(&config_path, real).unwrap();

    let settings = Settings::new(config_path.clone());
    *settings.load_warning.write().unwrap() = Some(format!(
        "{READ_FAILURE_WARNING_PREFIX} (test fixture); using defaults. \
             Nothing has been overwritten yet."
    ));

    let err = settings.reset().unwrap_err();
    assert!(err.contains("could not be read"), "got: {err}");
    assert_eq!(
        std::fs::read_to_string(&config_path).unwrap(),
        real,
        "the unread real file must survive a refused reset byte-for-byte"
    );
    assert!(settings.load_warning.read().unwrap().is_some());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_bak_write_is_disclosed_in_the_warning() {
    // FS-002: the warning asserted config.json.bak exists. When the write
    // actually failed (disk full, ACL, AV -- the same conditions that
    // caused the lossy load in the first place), the user was told a
    // recovery copy exists when none does. A directory occupying the
    // .bak name forces that failure deterministically.
    let dir = std::env::temp_dir().join(format!(
        "tamtama-test-bak-write-fails-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let config_path = dir.join("config.json");
    std::fs::write(
            &config_path,
            r#"{"ai":{"sttApiKey":"sk-plaintext-leftover","textApiKey":"sk-x","sttProvider":"groq"},"obsoleteSection":{"x":1}}"#,
        )
        .unwrap();
    std::fs::create_dir_all(config_path.with_extension("json.bak")).unwrap();

    let settings = Settings::new(config_path.clone());
    let warning = settings
        .load_warning
        .read()
        .unwrap()
        .clone()
        .expect("the lossy load must warn");
    assert!(
        warning.contains("(backup could not be written)"),
        "got: {warning}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_corrupt_snapshot_write_is_disclosed_in_the_warning() {
    // Same lie on the corrupt path (FS-002): "was saved with a .corrupt
    // extension" must not be asserted when the snapshot write failed.
    // Directories planted for this second AND the next pin both possible
    // timestamp names -- the prune's remove_file cannot delete a
    // directory, so whichever second the snapshot lands in, its write
    // fails.
    let dir = std::env::temp_dir().join(format!(
        "tamtama-test-corrupt-write-fails-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let config_path = dir.join("config.json");
    std::fs::write(&config_path, b"{not json").unwrap();
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    std::fs::create_dir_all(config_path.with_file_name(format!("config_{ts}.corrupt"))).unwrap();
    std::fs::create_dir_all(config_path.with_file_name(format!("config_{}.corrupt", ts + 1)))
        .unwrap();

    let settings = Settings::new(config_path.clone());
    let warning = settings
        .load_warning
        .read()
        .unwrap()
        .clone()
        .expect("the corrupt load must warn");
    assert!(
        warning.contains("(backup could not be written)"),
        "got: {warning}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_fresh_install_with_no_file_stays_silent() {
    let path = std::env::temp_dir().join(format!(
        "tamtama-test-fresh-install-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    let settings = Settings::new(path.clone());
    assert!(settings
        .load_warning
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .is_none());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn reset_clears_stored_recents() {
    let path = std::env::temp_dir().join(format!(
        "tamtama-test-reset-recents-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    std::fs::write(
            &path,
            r#"{"recents":[{"id":"1","text":"keep me","transcript":"keep me","mode":"raw","timestamp":"10:00"}]}"#,
        )
        .unwrap();

    let settings = Settings::new(path.clone());
    assert_eq!(settings.get().recents.len(), 1);
    settings.reset().unwrap();
    assert!(settings.get().recents.is_empty());
    let on_disk: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(on_disk["recents"], serde_json::json!([]));

    let _ = std::fs::remove_file(&path);
}

#[test]
fn the_bak_copy_carries_no_transcripts_but_keeps_other_fields_dss07() {
    // DSS-07: clearing recents or resetting never touched the .bak, so
    // up to 20 dictated transcripts outlived both. The backup is for
    // diagnosing dropped settings, not for keeping transcripts.
    let dir = std::env::temp_dir().join(format!(
        "tamtama-test-bak-no-recents-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let config_path = dir.join("config.json");
    std::fs::write(
            &config_path,
            r#"{"general":{"uiScale":"big"},"ai":{"sttProvider":"deepgram","sttApiKey":"gsk_fake_plaintext"},"voice":{"sttVocabulary":["Zorblax"]},"recents":[{"id":"1","text":"private dictated sentence","transcript":"private dictated sentence","mode":"raw","timestamp":"10:00"}]}"#,
        )
        .unwrap();

    let settings = Settings::new(config_path.clone());
    assert!(
        settings.load_warning.read().unwrap().is_some(),
        "the lossy load must warn so the .bak is written"
    );
    // The live config still holds the recents; only the copy is scrubbed.
    assert_eq!(settings.get().recents.len(), 1);

    let bak_text = std::fs::read_to_string(config_path.with_extension("json.bak")).unwrap();
    assert!(
        !bak_text.contains("private dictated sentence"),
        "a transcript must not survive into the backup"
    );
    let bak: serde_json::Value = serde_json::from_str(&bak_text).unwrap();
    assert_eq!(bak["recents"], serde_json::json!([]));
    assert_eq!(bak["ai"]["sttApiKey"], KEY_SENTINEL, "keys stay redacted");
    assert_eq!(bak["ai"]["sttProvider"], "deepgram");
    assert_eq!(
        bak["voice"]["sttVocabulary"],
        serde_json::json!(["Zorblax"])
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn back_up_valid_empties_a_malformed_recents_value_too_dss07() {
    let dir = std::env::temp_dir().join(format!(
        "tamtama-test-bak-bad-recents-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let config_path = dir.join("config.json");
    let raw = serde_json::json!({ "recents": "private dictated sentence" });

    assert!(back_up_valid(&config_path, &raw));

    let bak_text = std::fs::read_to_string(config_path.with_extension("json.bak")).unwrap();
    assert!(!bak_text.contains("private dictated sentence"));
    let bak: serde_json::Value = serde_json::from_str(&bak_text).unwrap();
    assert_eq!(bak["recents"], serde_json::json!([]));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn leftover_copy_names_match_only_the_shapes_this_module_writes_l7() {
    for yes in [
        "config_1760000000.corrupt",
        "tmp_1760000000123_4567_0.json",
        "tmp_1_2_31.json",
    ] {
        assert!(is_leftover_copy_name(yes), "{yes}");
    }
    for no in [
        "config.json",
        "config.json.bak",
        "config_.corrupt",
        "config_abc.corrupt",
        "config_12.corrupt.txt",
        "tmp_1_2.json",
        "tmp_1_2_3_4.json",
        "tmp_1_x_3.json",
        "tmp_1_2_3.json.old",
        "notes.json",
        "tamtama.log",
    ] {
        assert!(!is_leftover_copy_name(no), "{no}");
    }
}

#[test]
fn clear_recents_and_reset_delete_snapshots_and_temp_saves_and_scrub_an_old_bak_l7() {
    for use_reset in [false, true] {
        let dir = std::env::temp_dir().join(format!(
            "tamtama-test-l7-{}-{}",
            use_reset,
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        let settings = Settings::new(path.clone());
        let corrupt = dir.join("config_1760000000.corrupt");
        let temp = dir.join("tmp_1760000000123_4567_0.json");
        let bystander = dir.join("notes.json");
        let bak = path.with_extension("json.bak");
        std::fs::write(&corrupt, "secret dictated sentence").unwrap();
        std::fs::write(&temp, "secret dictated sentence").unwrap();
        std::fs::write(&bystander, "mine").unwrap();
        std::fs::write(
            &bak,
            r#"{"general":{"autostart":true},"recents":[{"text":"secret dictated sentence"}]}"#,
        )
        .unwrap();

        if use_reset {
            settings.reset().unwrap();
        } else {
            settings.clear_recents().unwrap();
        }

        assert!(
            !corrupt.exists(),
            "reset={use_reset}: the .corrupt snapshot goes"
        );
        assert!(
            !temp.exists(),
            "reset={use_reset}: the orphan temp save goes"
        );
        assert!(bystander.exists(), "reset={use_reset}: other files stay");
        if use_reset {
            assert!(!bak.exists());
        } else {
            let kept = std::fs::read_to_string(&bak).unwrap();
            assert!(!kept.contains("secret dictated sentence"));
            let v: serde_json::Value = serde_json::from_str(&kept).unwrap();
            assert_eq!(v["recents"], serde_json::json!([]));
            assert_eq!(v["general"]["autostart"], serde_json::json!(true));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn reset_removes_the_bak_copy_dss07() {
    let (settings, path) = settings_with_a_lossy_load("reset-removes-bak");
    let bak = path.with_extension("json.bak");
    assert!(bak.exists(), "fixture: the lossy load writes a .bak");

    settings.reset().unwrap();

    assert!(!bak.exists(), "Reset must delete config.json.bak");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn reset_without_a_bak_copy_succeeds_dss07() {
    let path = std::env::temp_dir().join(format!(
        "tamtama-test-reset-no-bak-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("json.bak"));
    let settings = Settings::new(path.clone());

    settings.reset().unwrap();

    assert!(!path.with_extension("json.bak").exists());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_bak_that_cannot_be_deleted_does_not_fail_the_reset_dss07() {
    // A directory occupying the .bak name makes remove_file fail
    // deterministically (the same trick the FS-002 tests use).
    let dir = std::env::temp_dir().join(format!(
        "tamtama-test-reset-bak-undeletable-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let config_path = dir.join("config.json");
    let settings = Settings::new(config_path.clone());
    std::fs::create_dir_all(config_path.with_extension("json.bak")).unwrap();

    assert!(settings.reset().is_ok(), "a stuck .bak must not fail Reset");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_refused_reset_leaves_the_bak_copy_alone_dss07() {
    // The F16-10 gate refuses the reset before anything is written, so
    // the backup (possibly the only readable copy) must survive.
    let (settings, path) = settings_with_a_lossy_load("refused-reset-keeps-bak");
    let bak = path.with_extension("json.bak");
    *settings.load_warning.write().unwrap() = Some(format!(
        "{READ_FAILURE_WARNING_PREFIX} (test fixture); using defaults."
    ));

    assert!(settings.reset().is_err());
    assert!(bak.exists(), "a refused reset must not delete the .bak");

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&bak);
}

#[test]
fn clearing_recents_leaves_stored_api_keys_intact() {
    // S-4: the only pre-existing path that clears recents ("Reset to
    // defaults") also wipes both API keys. A user who wants to purge
    // dictated text must not have to give up their credentials to do it.
    let path = std::env::temp_dir().join(format!(
        "tamtama-test-clear-recents-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    std::fs::write(
            &path,
            r#"{"ai":{"sttProvider":"groq","sttApiKey":"dpapi:FAKEBLOB1","textProvider":"groq","textApiKey":"dpapi:FAKEBLOB2"},"recents":[{"id":"1","text":"keep me","transcript":"keep me","mode":"raw","timestamp":"10:00"}]}"#,
        )
        .unwrap();

    let settings = Settings::new(path.clone());
    assert_eq!(settings.get().recents.len(), 1);
    settings.clear_recents().unwrap();
    assert!(settings.get().recents.is_empty());

    let on_disk: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(on_disk["recents"], serde_json::json!([]));
    let stt = on_disk["ai"]["sttApiKey"].as_str().unwrap_or("");
    let text = on_disk["ai"]["textApiKey"].as_str().unwrap_or("");
    assert!(
        !stt.is_empty(),
        "clearing recents must not wipe the STT key"
    );
    assert!(
        !text.is_empty(),
        "clearing recents must not wipe the text key"
    );

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("json.bak"));
}

fn recent(id: &str, text: &str) -> RecentItem {
    RecentItem {
        id: id.into(),
        text: text.into(),
        transcript: text.into(),
        mode: "raw".into(),
        timestamp: "2026-09-27T10:00:00Z".into(),
        ..RecentItem::default()
    }
}

#[test]
fn append_recent_puts_the_new_take_first_and_persists_it_hsa_009() {
    // HSA-009: any webview can fire `tamtama://transcription-completed`,
    // and the control panel used to launder the forged payload straight
    // into config.json through saveConfig({recents}). Persistence now
    // happens in Rust at the single emit site; this is the write it uses.
    let path = std::env::temp_dir().join(format!(
        "tamtama-test-append-recent-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    std::fs::write(
            &path,
            r#"{"ai":{"sttProvider":"groq","sttApiKey":"dpapi:FAKEBLOB"},"recents":[{"id":"old","text":"seed take","transcript":"seed take","mode":"raw","timestamp":"10:00"}]}"#,
        )
        .unwrap();

    let settings = Settings::new(path.clone());
    settings.append_recent(recent("b", "second")).unwrap();
    settings.append_recent(recent("a", "first")).unwrap();

    let cfg = settings.get();
    assert_eq!(
        cfg.recents
            .iter()
            .map(|r| r.id.as_str())
            .collect::<Vec<_>>(),
        vec!["a", "b", "old"],
        "the newest take is unshifted in front of the stored list"
    );
    let on_disk: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(
        on_disk["recents"][0]["id"], "a",
        "the write reached the file"
    );
    assert!(
        !on_disk["ai"]["sttApiKey"].as_str().unwrap_or("").is_empty(),
        "appending a recent must not wipe the stored STT key"
    );

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("json.bak"));
}

#[test]
fn append_recent_is_bounded_by_sanitize_hsa_009() {
    let path = std::env::temp_dir().join(format!(
        "tamtama-test-append-recent-cap-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    let settings = Settings::new(path.clone());

    for n in 0..MAX_RECENTS {
        settings
            .append_recent(recent(&format!("take-{n}"), "x"))
            .unwrap();
    }
    let mut long = recent("wide", &"أ".repeat(MAX_RECENT_CHARS + 1));
    long.transcript = "أ".repeat(MAX_RECENT_CHARS + 1);
    settings.append_recent(long).unwrap();

    let recents = settings.get().recents;
    assert_eq!(recents.len(), MAX_RECENTS, "the 20-entry cap holds");
    let wide = recents.iter().find(|r| r.id == "wide").expect("kept");
    assert_eq!(wide.text.chars().count(), MAX_RECENT_CHARS);
    assert_eq!(wide.transcript.chars().count(), MAX_RECENT_CHARS);

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("json.bak"));
}

#[test]
fn an_append_while_a_read_failure_warning_is_pending_is_refused_hsa_009() {
    // The F16-10 gate, on the new write path: with the warning pending the
    // in-memory config is DEFAULTS, so a completed take's append would
    // write defaults-plus-one-recent over the still-unread real file.
    let dir = std::env::temp_dir().join(format!(
        "tamtama-test-append-unreadable-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let config_path = dir.join("config.json");
    let real = r#"{"general":{"locale":"ar"}}"#;
    std::fs::write(&config_path, real).unwrap();

    let settings = Settings::new(config_path.clone());
    *settings.load_warning.write().unwrap() = Some(format!(
        "{READ_FAILURE_WARNING_PREFIX} (test fixture); using defaults. \
             Nothing has been overwritten yet."
    ));

    let err = settings.append_recent(recent("a", "take")).unwrap_err();
    assert!(err.contains("could not be read"), "got: {err}");
    assert_eq!(
        std::fs::read_to_string(&config_path).unwrap(),
        real,
        "the unread real file must survive a refused append byte-for-byte"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Fresh settings file seeded with `seed` (a JSON string), unique per test.
fn settings_with(name: &str, seed: &str) -> (Settings, std::path::PathBuf) {
    let path =
        std::env::temp_dir().join(format!("tamtama-test-{name}-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&path);
    std::fs::write(&path, seed).unwrap();
    (Settings::new(path.clone()), path)
}

fn cleanup(path: &std::path::Path) {
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(path.with_extension("json.bak"));
}

fn stored_vocabulary(path: &std::path::Path) -> Vec<String> {
    let on_disk: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    on_disk["voice"]["sttVocabulary"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect()
}

#[test]
fn add_vocabulary_terms_appends_dedupes_case_insensitively_and_returns_only_new_ones() {
    let (settings, path) = settings_with("vocab-add", r#"{"voice":{"sttVocabulary":["API"]}}"#);
    let added = settings
        .add_vocabulary_terms(vec!["Supabase".into(), "api".into(), " ".into()])
        .unwrap();
    assert_eq!(added, vec!["Supabase".to_string()]);
    assert_eq!(
        settings.get().voice.stt_vocabulary,
        vec!["API".to_string(), "Supabase".to_string()]
    );
    assert_eq!(
        stored_vocabulary(&path),
        vec!["API".to_string(), "Supabase".to_string()],
        "the write reached the file"
    );
    cleanup(&path);
}

#[test]
fn add_vocabulary_terms_trims_terms_and_keeps_order_of_appearance() {
    let (settings, path) = settings_with("vocab-order", r#"{"voice":{"sttVocabulary":[]}}"#);
    let added = settings
        .add_vocabulary_terms(vec![
            "  FastAPI ".into(),
            "Next.js".into(),
            "fastapi".into(),
        ])
        .unwrap();
    assert_eq!(added, vec!["FastAPI".to_string(), "Next.js".to_string()]);
    assert_eq!(
        settings.get().voice.stt_vocabulary,
        vec!["FastAPI".to_string(), "Next.js".to_string()]
    );
    cleanup(&path);
}

#[test]
fn add_vocabulary_terms_at_the_term_cap_returns_nothing_and_changes_nothing() {
    let terms: Vec<String> = (0..MAX_VOCABULARY_TERMS)
        .map(|n| format!("term{n:04}"))
        .collect();
    let seed = serde_json::json!({ "voice": { "sttVocabulary": terms } }).to_string();
    let (settings, path) = settings_with("vocab-count-cap", &seed);
    assert_eq!(
        settings.get().voice.stt_vocabulary.len(),
        MAX_VOCABULARY_TERMS
    );
    let before_file = std::fs::read_to_string(&path).unwrap();

    let added = settings.add_vocabulary_terms(vec!["X".into()]).unwrap();
    assert!(added.is_empty());
    assert_eq!(settings.get().voice.stt_vocabulary, terms);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before_file);
    cleanup(&path);
}

#[test]
fn add_vocabulary_terms_over_the_character_budget_returns_nothing() {
    // 79 x 100 + 60 = 7960 chars; a 50-char term would reach 8010 > 8000.
    let mut terms: Vec<String> = (0..79)
        .map(|n| format!("{n:02}{}", "a".repeat(98)))
        .collect();
    terms.push("b".repeat(60));
    let seed = serde_json::json!({ "voice": { "sttVocabulary": terms } }).to_string();
    let (settings, path) = settings_with("vocab-char-cap", &seed);
    assert_eq!(settings.get().voice.stt_vocabulary, terms);

    let added = settings.add_vocabulary_terms(vec!["c".repeat(50)]).unwrap();
    assert!(added.is_empty());
    assert_eq!(settings.get().voice.stt_vocabulary, terms);

    // A term that still fits is added: the budget, not the list, is full.
    let added = settings.add_vocabulary_terms(vec!["c".repeat(40)]).unwrap();
    assert_eq!(added, vec!["c".repeat(40)]);
    cleanup(&path);
}

#[test]
fn add_vocabulary_terms_is_refused_while_a_read_failure_warning_is_pending() {
    let (settings, path) = settings_with("vocab-unread", r#"{"voice":{"sttVocabulary":["API"]}}"#);
    *settings.load_warning.write().unwrap() = Some(format!(
        "{READ_FAILURE_WARNING_PREFIX} (test fixture); using defaults."
    ));
    let before_file = std::fs::read_to_string(&path).unwrap();
    let err = settings
        .add_vocabulary_terms(vec!["Supabase".into()])
        .unwrap_err();
    assert!(err.contains("could not be read"), "got: {err}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before_file);
    cleanup(&path);
}

const TWO_RECENTS: &str = r#"{"voice":{"sttVocabulary":["API"]},"recents":[
        {"id":"a","text":"first text","transcript":"first transcript","mode":"rewrite","timestamp":"2026-09-27T10:00:00Z"},
        {"id":"b","text":"second text","transcript":"second transcript","mode":"raw","timestamp":"2026-09-27T09:00:00Z"}]}"#;

#[test]
fn correct_recent_replaces_only_that_items_text_and_persists() {
    let (settings, path) = settings_with("correct-ok", TWO_RECENTS);
    let before = settings.get().recents;

    settings.correct_recent("b", "new").unwrap();

    let after = settings.get().recents;
    assert_eq!(after.len(), 2);
    assert_eq!(after[0], before[0], "the other item is untouched");
    assert_eq!(after[1].id, "b");
    assert_eq!(after[1].text, "new");
    assert_eq!(after[1].transcript, "second transcript");
    assert_eq!(after[1].mode, "raw");
    assert_eq!(after[1].timestamp, "2026-09-27T09:00:00Z");

    let on_disk: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(on_disk["recents"][1]["text"], "new");
    assert_eq!(on_disk["recents"][1]["transcript"], "second transcript");
    assert_eq!(on_disk["recents"][0]["text"], "first text");
    cleanup(&path);
}

#[test]
fn correct_recent_trims_and_clips_to_the_per_item_cap() {
    let (settings, path) = settings_with("correct-clip", TWO_RECENTS);
    settings.correct_recent("a", "  trimmed  \n").unwrap();
    assert_eq!(settings.get().recents[0].text, "trimmed");

    let long = format!("  {}", "أ".repeat(MAX_RECENT_CHARS + 10));
    settings.correct_recent("a", &long).unwrap();
    let text = settings.get().recents[0].text.clone();
    assert_eq!(text.chars().count(), MAX_RECENT_CHARS);
    assert!(text.chars().all(|c| c == 'أ'), "trimmed before clipping");
    cleanup(&path);
}

#[test]
fn correct_recent_with_an_unknown_id_errs_and_persists_nothing() {
    let (settings, path) = settings_with("correct-missing", TWO_RECENTS);
    let before_cfg = settings.get();
    let before_file = std::fs::read_to_string(&path).unwrap();

    assert!(settings.correct_recent("missing", "x").is_err());
    assert_eq!(settings.get(), before_cfg);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before_file);
    cleanup(&path);
}

#[test]
fn correct_recent_with_blank_text_errs_and_keeps_the_old_text() {
    let (settings, path) = settings_with("correct-blank", TWO_RECENTS);
    let before_file = std::fs::read_to_string(&path).unwrap();
    for blank in ["", "   ", "\n\t "] {
        assert!(settings.correct_recent("a", blank).is_err(), "{blank:?}");
    }
    assert_eq!(settings.get().recents[0].text, "first text");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before_file);
    cleanup(&path);
}

#[test]
fn correct_recent_is_refused_while_a_read_failure_warning_is_pending() {
    let (settings, path) = settings_with("correct-unread", TWO_RECENTS);
    *settings.load_warning.write().unwrap() = Some(format!(
        "{READ_FAILURE_WARNING_PREFIX} (test fixture); using defaults."
    ));
    let err = settings.correct_recent("a", "new").unwrap_err();
    assert!(err.contains("could not be read"), "got: {err}");
    cleanup(&path);
}

#[test]
fn only_the_main_window_may_correct_recents_or_add_vocabulary() {
    assert!(require_main_window("main").is_ok());
    for label in ["widget", "menu", "Main", "", "main2"] {
        assert!(
            require_main_window(label).is_err(),
            "{label:?} must be refused"
        );
    }
}

// F-71: clearing recents and resetting everything are control-panel actions.
#[test]
fn clear_and_reset_check_the_window_first() {
    let src = CONFIG_SOURCE;
    for (signature, terminator, work) in [
        (
            "pub fn clear_recents<",
            "/// The learning commands",
            "core.config.",
        ),
        (
            "pub fn reset_config<",
            "#[cfg(test)]",
            "core.config.reset_with",
        ),
    ] {
        let at = src
            .find(signature)
            .unwrap_or_else(|| panic!("{signature} must exist"));
        let end = src[at..].find(terminator).expect("command order") + at;
        let body = &src[at..end];
        let guard = body
            .find("require_main_window(window.label())")
            .unwrap_or_else(|| panic!("{signature} must check the calling window"));
        assert!(guard < body.find(work).expect("work"), "{signature}");
    }
}

// F-70: a failed reset puts the Run key back.
#[test]
fn a_failed_reset_restores_start_with_windows() {
    let src = CONFIG_SOURCE;
    let start = src.find("pub fn reset_config<").expect("reset_config");
    let body = &src[start..];
    let failure = body
        .find("if let Err(mut e) = outcome")
        .expect("failure arm");
    let restore = body
        .find("set_autostart(app.clone(), true)")
        .expect("the Run key must be restored");
    assert!(restore > failure);
    assert!(body.contains("autostart_removed = true;"));
}

// F-74: a rename onto a briefly locked file waits for the lock instead of
// failing the save.
#[cfg(windows)]
#[test]
fn a_rename_waits_out_a_short_lock() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = std::env::temp_dir().join(format!("ttm-rename-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let from = dir.join("config.json.tmp");
    let to = dir.join("config.json");
    std::fs::write(&from, "new").unwrap();
    std::fs::write(&to, "old").unwrap();
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&to)
        .unwrap();
    assert!(std::fs::rename(&from, &to).is_err(), "the lock must bite");
    let release = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(120));
        drop(lock);
    });
    rename_with_retry(&from, &to).expect("the retry outlasts the lock");
    release.join().unwrap();
    assert_eq!(std::fs::read_to_string(&to).unwrap(), "new");
    let _ = std::fs::remove_dir_all(&dir);
}

// F-77: a base URL is a scheme, a host and a path.
#[test]
fn a_base_url_with_a_query_or_fragment_is_refused_on_save_and_cut_on_load() {
    for bad in [
        "https://api.example.com/v1?key=x",
        "https://api.example.com/v1#frag",
        "wss://api.example.com/rt?intent=transcription",
    ] {
        let err = validate_base_url(bad, "The base URL").unwrap_err();
        assert!(err.contains("query"), "{bad}: {err}");
    }
    assert!(validate_base_url("https://api.example.com/v1", "x").is_ok());
    assert_eq!(
        strip_query_and_fragment("https://a.example/v1?x=1#y").as_deref(),
        Some("https://a.example/v1")
    );
    assert_eq!(strip_query_and_fragment("https://a.example/v1"), None);
}

#[test]
fn learning_commands_check_the_window_before_touching_settings() {
    let src = CONFIG_SOURCE;
    for (signature, terminator) in [
        ("pub fn correct_recent<", "pub fn add_vocabulary_terms<"),
        ("pub fn add_vocabulary_terms<", "pub fn reset_config<"),
    ] {
        let at = src
            .find(signature)
            .unwrap_or_else(|| panic!("{signature} must exist"));
        let end = src[at..].find(terminator).expect("command order") + at;
        let body = &src[at..end];
        let guard = body
            .find("require_main_window(window.label())")
            .unwrap_or_else(|| panic!("{signature} must check the calling window"));
        let work = body
            .find("core.config.")
            .expect("command must call the settings");
        assert!(guard < work, "{signature}: the window check comes first");
        assert!(
            body.contains("app.emit(\"tamtama://config\""),
            "{signature} must notify the panel after success"
        );
        let attr = src[..at].rfind("#[tauri::command").unwrap();
        assert!(
            src[attr..].starts_with("#[tauri::command(async)]"),
            "{signature} fsyncs, so it must run off the main thread"
        );
    }
}

#[test]
fn an_old_config_without_auto_stop_fields_loads_enabled_at_five_seconds() {
    // A config written before the silence auto-stop existed carries no
    // autoStop* fields. The feature must default to on at 5 seconds.
    let raw = serde_json::json!({
        "voice": { "defaultLang": "ar", "recordingMode": "hold" }
    });
    let (cfg, dropped) = from_value_tolerant(&raw);
    assert!(
        !dropped.iter().any(|p| p == "voice"),
        "the voice section must not be dropped: {dropped:?}"
    );
    assert_eq!(cfg.voice.default_lang, "ar");
    assert!(cfg.voice.auto_stop_enabled, "default must be true");
    assert_eq!(cfg.voice.auto_stop_seconds, 5);
}

#[test]
fn auto_stop_seconds_clamp_into_range_on_load() {
    let (low, _) = from_value_tolerant(&serde_json::json!({
        "voice": { "autoStopSeconds": 1 }
    }));
    assert_eq!(low.voice.auto_stop_seconds, 3);

    let (high, _) = from_value_tolerant(&serde_json::json!({
        "voice": { "autoStopSeconds": 700 }
    }));
    assert_eq!(high.voice.auto_stop_seconds, 600);
}

#[test]
fn auto_stop_seconds_clamp_on_save() {
    let path = std::env::temp_dir().join(format!(
        "tamtama-test-autostamp-save-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);

    let settings = Settings::new(path.clone());
    settings
        .save(serde_json::json!({ "voice": { "autoStopSeconds": 900 } }))
        .unwrap();
    assert_eq!(
        settings.get().voice.auto_stop_seconds,
        600,
        "a patch above the range must clamp before it reaches the file"
    );

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("json.bak"));
}

#[test]
fn a_deliberate_seven_second_auto_stop_survives_reload() {
    let path = std::env::temp_dir().join(format!(
        "tamtama-test-autostop-keep-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    std::fs::write(
        &path,
        r#"{"voice":{"autoStopEnabled":false,"autoStopSeconds":7}}"#,
    )
    .unwrap();

    let settings = Settings::new(path.clone());
    let cfg = settings.get();
    assert!(!cfg.voice.auto_stop_enabled);
    assert_eq!(cfg.voice.auto_stop_seconds, 7);

    let _ = std::fs::remove_file(&path);
}

#[test]
fn legacy_stop_word_keys_are_stripped_silently() {
    // The stop word shipped in 1.0.x wrote voice.stopWordEnabled. Once the
    // field left the schema, the tolerant read would flag it as dropped on
    // every launch (plus a .bak copy) until the next save rewrote the
    // file. Stripping it up front keeps the upgrade invisible.
    let mut raw = serde_json::json!({
        "voice": { "stopWordEnabled": false, "autoStopSeconds": 4 }
    });
    strip_legacy_keys(&mut raw);
    let (cfg, dropped) = from_value_tolerant(&raw);
    assert!(
        dropped.is_empty(),
        "the legacy key must not warn: {dropped:?}"
    );
    assert!(
        cfg.voice.auto_stop_enabled,
        "the new feature's default stands"
    );
    assert_eq!(cfg.voice.auto_stop_seconds, 4);
}

#[test]
fn auto_stop_fields_roundtrip_through_serde() {
    let cfg: Config = serde_json::from_value(serde_json::json!({
        "voice": {
            "autoStopEnabled": false,
            "autoStopSeconds": 8
        }
    }))
    .unwrap();
    assert!(!cfg.voice.auto_stop_enabled);
    assert_eq!(cfg.voice.auto_stop_seconds, 8);

    let reparsed: Config = serde_json::from_str(&serde_json::to_string(&cfg).unwrap()).unwrap();
    assert!(!reparsed.voice.auto_stop_enabled);
    assert_eq!(reparsed.voice.auto_stop_seconds, 8);
}

#[test]
fn a_stored_streaming_switch_is_dropped_on_upgrade_r46() {
    // Layout 1 could store sttStreaming: false, which only broke dictation
    // with a streaming provider. The upgrade to layout 2 drops it.
    let mut raw = serde_json::json!({
        "schemaVersion": 1,
        "voice": { "sttStreaming": false, "defaultLang": "en" }
    });
    let migration = migrate_raw(&mut raw);
    assert_eq!(migration.from, 1);
    assert!(raw["voice"].get("sttStreaming").is_none(), "{raw}");
    assert_eq!(raw["voice"]["defaultLang"], "en");
    assert_eq!(raw["schemaVersion"], 2);

    // A file written before M29 (layout 0) takes both steps.
    let mut raw = serde_json::json!({ "voice": { "sttStreaming": false } });
    migrate_raw(&mut raw);
    assert!(raw["voice"].get("sttStreaming").is_none(), "{raw}");

    let written = serde_json::to_value(Config::default()).unwrap();
    assert!(written["voice"].get("sttStreaming").is_none());
}

#[test]
fn auto_enter_defaults_off_and_roundtrips_through_serde() {
    // A pre-feature config has no autoEnter key: it must load as OFF.
    let legacy: Config =
        serde_json::from_value(serde_json::json!({ "general": { "locale": "en" } })).unwrap();
    assert!(!legacy.general.auto_enter);

    let cfg: Config = serde_json::from_value(serde_json::json!({
        "general": { "autoEnter": true }
    }))
    .unwrap();
    assert!(cfg.general.auto_enter);

    let reparsed: Config = serde_json::from_str(&serde_json::to_string(&cfg).unwrap()).unwrap();
    assert!(reparsed.general.auto_enter);
    let back_off: Config = serde_json::from_value(serde_json::json!({
        "general": { "autoEnter": false }
    }))
    .unwrap();
    assert!(!back_off.general.auto_enter);
}

#[test]
fn advanced_fields_key_is_stripped_from_old_configs() {
    // The view toggle lived only briefly before removal; files from that
    // brief window carry general.advancedFields,
    // which must disappear silently rather than raising a dropped-
    // settings warning for a setting that no longer exists.
    let mut raw = serde_json::json!({
        "general": { "locale": "ar", "advancedFields": false },
        "voice": { "stopWordEnabled": true }
    });
    strip_legacy_keys(&mut raw);
    assert!(raw["general"].get("advancedFields").is_none());
    assert!(raw["voice"].get("stopWordEnabled").is_none());
    assert_eq!(raw["general"]["locale"], "ar");
}

#[test]
fn from_value_tolerant_keeps_a_top_level_recents_array() {
    let raw = serde_json::json!({
        "recents": [{ "id": "1", "text": "hello", "mode": "rewrite" }]
    });
    let (cfg, dropped) = from_value_tolerant(&raw);
    assert!(
        !dropped.iter().any(|p| p == "recents"),
        "recents is an array, not a section object, and must still merge: {dropped:?}"
    );
    assert_eq!(cfg.recents.len(), 1);
    assert_eq!(cfg.recents[0].text, "hello");
    assert_eq!(cfg.recents[0].mode, "rewrite");
}

#[test]
fn a_bad_recents_entry_does_not_drop_the_rest_of_the_config() {
    let raw = serde_json::json!({
        "general": { "locale": "ar" },
        "recents": [{ "id": "1", "text": "ok" }, "nope"]
    });
    let (cfg, dropped) = from_value_tolerant(&raw);
    assert_eq!(cfg.general.locale, "ar");
    assert_eq!(cfg.recents.len(), 1);
    assert_eq!(cfg.recents[0].text, "ok");
    assert!(dropped.iter().any(|p| p == "recents"));
}

#[test]
fn a_mistyped_field_inside_a_recents_entry_does_not_default_the_config() {
    // A wrong-typed field INSIDE a recents object passes the array-level
    // kind check, so it used to reach the whole-struct deserialize, fail
    // it, and reset every other field -- both API keys included.
    let raw = serde_json::json!({
        "ai": { "sttApiKey": "gsk_keep_me", "sttModel": "whisper-large-v3" },
        "general": { "locale": "ar" },
        "recents": [
            { "id": 5, "text": "bad" },
            { "id": "ok", "text": "keep", "transcript": "", "mode": "raw", "timestamp": "10:00" }
        ]
    });
    let (cfg, dropped) = from_value_tolerant(&raw);
    assert_eq!(cfg.ai.stt_api_key.as_str(), "gsk_keep_me");
    assert_eq!(cfg.general.locale, "ar");
    assert_eq!(cfg.recents.len(), 1);
    assert_eq!(cfg.recents[0].id, "ok");
    assert!(dropped.iter().any(|p| p.starts_with("recents")));
    assert!(!dropped.iter().any(|p| p == "(merge)"));
}

#[test]
fn recents_are_capped_and_clipped_on_save() {
    let path = std::env::temp_dir().join(format!(
        "tamtama-test-recents-cap-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    let settings = Settings::new(path.clone());
    let huge = "أ".repeat(5000);
    let items: Vec<serde_json::Value> = (0..25)
        .map(|i| {
            serde_json::json!({
                "id": format!("{i}"),
                "text": huge,
                "transcript": "t",
                "mode": "raw",
                "timestamp": "10:00",
            })
        })
        .collect();
    settings
        .save(serde_json::json!({ "recents": items }))
        .unwrap();
    let cfg = settings.get();
    assert_eq!(cfg.recents.len(), MAX_RECENTS);
    assert_eq!(cfg.recents[0].text.chars().count(), MAX_RECENT_CHARS);
    let on_disk: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(
        on_disk["recents"].as_array().map(|a| a.len()),
        Some(MAX_RECENTS)
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn recents_load_from_disk_without_audio() {
    let path = std::env::temp_dir().join(format!(
        "tamtama-test-recents-load-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    std::fs::write(
            &path,
            r#"{"recents":[{"id":"a","text":"hello","transcript":"hello","mode":"raw","timestamp":"09:00"}]}"#,
        )
        .unwrap();
    let settings = Settings::new(path.clone());
    assert_eq!(settings.get().recents.len(), 1);
    assert_eq!(settings.get().recents[0].text, "hello");
    let dumped = serde_json::to_value(settings.get()).unwrap();
    assert!(dumped["recents"][0].get("audio").is_none());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn widget_coordinates_round_trip() {
    let raw = serde_json::json!({
        "general": { "widgetX": 250.0, "widgetY": 180.0 }
    });
    let (cfg, dropped) = from_value_tolerant(&raw);
    assert!(dropped.is_empty());
    assert_eq!(cfg.general.widget_x, Some(250.0));
    assert_eq!(cfg.general.widget_y, Some(180.0));
}

#[test]
fn widget_negative_sentinel_migrates_to_none() {
    let raw = serde_json::json!({
        "general": { "widgetX": -1.0, "widgetY": -1.0 }
    });
    let (cfg, dropped) = from_value_tolerant(&raw);
    assert!(dropped.is_empty());
    assert_eq!(cfg.general.widget_x, None);
    assert_eq!(cfg.general.widget_y, None);
}

#[test]
fn one_mistyped_field_does_not_discard_the_rest() {
    // uiScale is a number; a string there used to fail the whole-struct
    // deserialize and reset every other field, API keys included.
    let raw = serde_json::json!({
        "general": { "uiScale": "big", "locale": "en" },
        "ai": { "sttApiKey": "gsk_keep_me", "sttModel": "whisper-large-v3" }
    });
    let (cfg, dropped) = from_value_tolerant(&raw);

    assert_eq!(cfg.ai.stt_api_key.as_str(), "gsk_keep_me");
    assert_eq!(cfg.ai.stt_model, "whisper-large-v3");
    assert_eq!(cfg.general.locale, "en");
    assert_eq!(
        cfg.general.ui_scale,
        defaults().general.ui_scale,
        "bad field falls back to its default"
    );
    assert_eq!(dropped, vec!["general.uiScale".to_string()]);
}

#[test]
fn a_mixed_type_array_does_not_reset_every_setting_dss01() {
    // ["a", 5] is an array, so it passes the kind check, then fails the
    // whole-struct deserialize. That used to fall back to
    // Config::default() for EVERYTHING, both API keys included.
    let raw = serde_json::json!({
        "ai": { "sttApiKey": "gsk_fake_stt_key", "textApiKey": "gsk_fake_text_key" },
        "general": { "locale": "ar" },
        "voice": { "sttVocabulary": ["a", 5], "defaultMode": "tech" }
    });
    let (cfg, dropped) = from_value_tolerant(&raw);

    assert_eq!(cfg.ai.stt_api_key.as_str(), "gsk_fake_stt_key");
    assert_eq!(cfg.ai.text_api_key.as_str(), "gsk_fake_text_key");
    assert_eq!(cfg.general.locale, "ar");
    assert_eq!(cfg.voice.default_mode, "tech");
    assert_eq!(
        cfg.voice.stt_vocabulary,
        Vec::<String>::new(),
        "the bad list falls back to the empty default"
    );
    assert_eq!(dropped, vec!["voice.sttVocabulary".to_string()]);
}

#[test]
fn two_bad_fields_are_both_dropped_and_the_rest_survives_dss01() {
    let raw = serde_json::json!({
        "ai": { "sttApiKey": "gsk_fake_stt_key" },
        "general": { "locale": "ar" },
        "voice": {
            "sttVocabulary": [null, "a"],
            "autoStopSeconds": -5,
            "defaultMode": "tech"
        }
    });
    let (cfg, mut dropped) = from_value_tolerant(&raw);
    dropped.sort();

    assert_eq!(cfg.ai.stt_api_key.as_str(), "gsk_fake_stt_key");
    assert_eq!(cfg.general.locale, "ar");
    assert_eq!(cfg.voice.default_mode, "tech");
    assert_eq!(
        dropped,
        vec![
            "voice.autoStopSeconds".to_string(),
            "voice.sttVocabulary".to_string()
        ]
    );
}

#[test]
fn config_from_merged_drops_only_the_leaves_that_fail_alone_dss01() {
    // Bypasses the per-leaf guards in from_value_tolerant: two section
    // fields (one array, one number the guard would catch) and the
    // top-level recents array, each unparseable on its own.
    let mut merged = serde_json::to_value(Config::default()).unwrap();
    merged["ai"]["sttApiKey"] = serde_json::json!("gsk_fake_stt_key");
    merged["general"]["locale"] = serde_json::json!("ar");
    merged["voice"]["sttVocabulary"] = serde_json::json!(["a", 5]);
    merged["voice"]["autoStopSeconds"] = serde_json::json!(-5);
    merged["recents"] = serde_json::json!([{ "id": 5 }]);

    let mut dropped = Vec::new();
    let cfg = config_from_merged(merged, &mut dropped);
    dropped.sort();

    assert_eq!(cfg.ai.stt_api_key.as_str(), "gsk_fake_stt_key");
    assert_eq!(cfg.general.locale, "ar");
    assert_eq!(
        cfg.voice.stt_vocabulary,
        Vec::<String>::new(),
        "a dropped leaf takes the default value"
    );
    assert_eq!(cfg.voice.auto_stop_seconds, default_auto_stop_seconds());
    assert!(cfg.recents.is_empty());
    assert_eq!(
        dropped,
        vec![
            "recents".to_string(),
            "voice.autoStopSeconds".to_string(),
            "voice.sttVocabulary".to_string()
        ]
    );
}

#[test]
fn config_from_merged_reports_nothing_for_a_parseable_value_dss01() {
    let merged = serde_json::to_value(Config::default()).unwrap();
    let mut dropped = Vec::new();
    let cfg = config_from_merged(merged, &mut dropped);
    assert_eq!(cfg, Config::default());
    assert!(dropped.is_empty(), "unexpected: {dropped:?}");
}

#[test]
fn config_from_merged_falls_back_to_defaults_as_a_last_resort_dss01() {
    // Nothing to walk and nothing that deserializes: only then does the
    // whole config reset, and the "(merge)" marker says so.
    let mut dropped = Vec::new();
    let cfg = config_from_merged(serde_json::json!([1, 2]), &mut dropped);
    assert_eq!(cfg, Config::default());
    assert_eq!(dropped, vec!["(merge)".to_string()]);
}

#[test]
fn an_out_of_range_number_no_longer_resets_every_setting_f16_09() {
    // A hand-edited `-5` passed same_kind (Number/Number), failed
    // from_value on the u32 field, and reset EVERY setting through the
    // "(merge)" fallback -- the sibling default_mode below came back as
    // "raw" instead of the stored "tech".
    let raw = serde_json::json!({
        "voice": { "autoStopSeconds": -5, "defaultMode": "tech" },
        "general": { "uiScale": 1.5 }
    });
    let (cfg, dropped) = from_value_tolerant(&raw);
    assert_eq!(cfg.voice.default_mode, "tech", "sibling setting survived");
    assert_eq!(cfg.general.ui_scale, 1.5, "sibling number survived");
    assert!(cfg.voice.auto_stop_seconds >= MIN_AUTO_STOP_SECONDS);
    assert_eq!(dropped, vec!["voice.autoStopSeconds".to_string()]);

    // A float literal for a u32 leaf fails from_value the same way.
    let (cfg2, dropped2) = from_value_tolerant(&serde_json::json!({
        "voice": { "autoStopSeconds": 1.5, "defaultMode": "tech" }
    }));
    assert_eq!(cfg2.voice.default_mode, "tech");
    assert_eq!(dropped2, vec!["voice.autoStopSeconds".to_string()]);
}

#[test]
fn a_null_in_a_numeric_field_is_reported_not_swallowed() {
    // A null here used to pass the kind check, fail the whole-struct
    // deserialize, and reset every other field -- API keys included -- with
    // an empty `dropped`, so no warning and no backup were triggered.
    let raw = serde_json::json!({
        "general": { "uiScale": null, "locale": "en" },
        "ai": { "sttApiKey": "gsk_keep_me" }
    });
    let (cfg, dropped) = from_value_tolerant(&raw);

    assert_eq!(cfg.ai.stt_api_key.as_str(), "gsk_keep_me");
    assert_eq!(cfg.general.locale, "en");
    assert_eq!(cfg.general.ui_scale, defaults().general.ui_scale);
    assert_eq!(dropped, vec!["general.uiScale".to_string()]);
}

#[test]
fn a_stored_widget_coordinate_survives_its_null_default() {
    let raw = serde_json::json!({ "general": { "widgetX": 618.0 } });
    let (cfg, dropped) = from_value_tolerant(&raw);
    assert_eq!(cfg.general.widget_x, Some(618.0));
    assert!(dropped.is_empty(), "unexpected: {dropped:?}");
}

#[test]
fn a_clean_config_reports_nothing_dropped() {
    let raw = serde_json::to_value(defaults()).unwrap();
    let (cfg, dropped) = from_value_tolerant(&raw);
    assert_eq!(cfg, defaults());
    assert!(dropped.is_empty(), "unexpected: {dropped:?}");
}

#[test]
fn missing_sections_keep_their_defaults() {
    let raw = serde_json::json!({ "general": { "locale": "en" } });
    let (cfg, dropped) = from_value_tolerant(&raw);
    assert_eq!(cfg.general.locale, "en");
    assert_eq!(cfg.voice.hotkey, defaults().voice.hotkey);
    assert!(dropped.is_empty());
}

#[test]
fn theme_vocabulary_is_migrated() {
    assert_eq!(migrate_theme("night"), "dark");
    assert_eq!(migrate_theme("warm"), "light");
    assert_eq!(migrate_theme("system"), "system");
    assert_eq!(migrate_theme("nonsense"), "dark");
}

/// A config file with one mistyped field, so `Settings::new` records a load
/// warning and copies the original to `.bak`.
fn settings_with_a_lossy_load(tag: &str) -> (Settings, PathBuf) {
    let path =
        std::env::temp_dir().join(format!("tamtama-test-{}-{}.json", tag, std::process::id()));
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("json.bak"));
    std::fs::write(
        &path,
        r#"{"general":{"uiScale":"big","autostart":true},"ai":{"sttApiKey":"gsk_keep_me"}}"#,
    )
    .unwrap();
    let settings = Settings::new(path.clone());
    (settings, path)
}

#[test]
fn loading_a_tampered_base_url_resets_it_instead_of_trusting_it() {
    // save() refuses an unsafe base URL, but a config.json written outside
    // the app -- a hand edit, an old build, a restored .bak -- reaches
    // Settings::new directly. It must not be trusted just because it is
    // already on disk: that would decrypt the API key and hand it, with
    // the recorded audio, to whatever host the file names.
    let path = std::env::temp_dir().join(format!(
        "tamtama-test-tampered-url-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    std::fs::write(
        &path,
        r#"{"ai":{"sttBaseUrl":"http://evil.example.com/v1","sttApiKey":"gsk_secret"}}"#,
    )
    .unwrap();

    let settings = Settings::new(path.clone());
    let cfg = settings.get();

    assert_eq!(
        cfg.ai.stt_base_url,
        Ai::default().stt_base_url,
        "an unsafe stored base URL must be reset to the default, not loaded as-is"
    );
    assert_eq!(
        cfg.ai.stt_api_key.as_str(),
        "gsk_secret",
        "the key itself is untouched -- only the destination is refused"
    );
    assert!(
        settings
            .load_warning
            .read()
            .unwrap()
            .as_deref()
            .unwrap_or("")
            .contains("speech-to-text base URL"),
        "the user must be told the URL was reset"
    );

    let _ = std::fs::remove_file(&path);
}

#[test]
fn reconciling_autostart_in_memory_touches_neither_the_file_nor_the_warning() {
    // reconcile_autostart used to do this through save(): at boot that
    // cleared a load warning nobody had read and committed the degraded
    // config -- API keys included -- over the original.
    let (settings, path) = settings_with_a_lossy_load("reconcile");
    let before = std::fs::read_to_string(&path).unwrap();
    assert!(
        settings.load_warning.read().unwrap().is_some(),
        "a mistyped field must raise a load warning"
    );
    assert!(settings.get().general.autostart);

    settings.set_autostart_in_memory(false);

    assert!(!settings.get().general.autostart, "memory is updated");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        before,
        "the file is not written"
    );
    assert!(
        settings.load_warning.read().unwrap().is_some(),
        "the warning survives until it has been delivered"
    );

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("json.bak"));
}

#[test]
fn a_save_no_longer_deletes_an_undelivered_load_warning() {
    // A debounced widget move calls save(). It used to clear the only
    // pointer the user had to config.json.bak.
    // The fixture loads a plaintext key, so this save reaches the DPAPI
    // sealing path: hold SEAL_TEST_GUARD or a concurrent sealing test's
    // forced-failure flag fails this unwrap ("forced seal failure for
    // test") -- the flake observed 2026-09-23.
    let _guard = dpapi::SEAL_TEST_GUARD
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let (settings, path) = settings_with_a_lossy_load("save-warning");

    settings
        .save(serde_json::json!({ "general": { "widgetX": 120.0 } }))
        .unwrap();

    assert_eq!(settings.get().general.widget_x, Some(120.0));
    assert!(
        settings.load_warning.read().unwrap().is_some(),
        "the warning outlives writes the user did not ask for"
    );

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("json.bak"));
}

#[test]
fn menu_get_config_strips_recents() {
    // The least-privileged webviews must not hold the recent-dictation
    // list: only the Overview renderer (main) reads it, so get_config's
    // per-window view (redacted_for) empties recents everywhere else
    // while leaving every other section intact.
    let path = std::env::temp_dir().join(format!(
        "tamtama-test-redacted-for-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    std::fs::write(
            &path,
            r#"{"recents":[{"id":"1","text":"secret dictation","transcript":"secret dictation","mode":"raw","timestamp":"10:00"}],"general":{"locale":"ar"}}"#,
        )
        .unwrap();
    let settings = Settings::new(path.clone());

    for label in ["menu", "widget"] {
        let view = settings.redacted_for(label);
        assert_eq!(
            view["recents"],
            serde_json::json!([]),
            "{label} must not receive the recents list"
        );
        assert_eq!(
            view["general"]["locale"], "ar",
            "{label} still gets the fields it needs"
        );
    }
    let main_view = settings.redacted_for("main");
    assert_eq!(
        main_view["recents"][0]["text"], "secret dictation",
        "the Overview renderer keeps the list it renders"
    );

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("json.bak"));
}

#[test]
fn get_config_wires_the_calling_window_label_into_redacted_for() {
    // Wiring: get_config must inject the calling webview and pass its
    // label to redacted_for — a call that still used plain redacted()
    // would hand every window the transcripts.
    let src = CONFIG_SOURCE;
    let start = src
        .find("pub fn get_config(")
        .expect("get_config must exist");
    let end = src[start..]
        .find("pub fn acknowledge_load_warning")
        .expect("get_config must end before acknowledge_load_warning")
        + start;
    let body = &src[start..end];
    assert!(
        body.contains("window: tauri::Window"),
        "get_config must inject the calling window"
    );
    assert!(
        body.contains("redacted_for(window.label())"),
        "get_config must shape the view per calling window"
    );
    assert!(
        !body.contains("core.config.redacted()"),
        "the unscoped redacted() must not survive in get_config"
    );
}

#[test]
fn save_commands_wire_the_calling_window_label_into_redacted_for() {
    // The same least-privilege rule for the two commands that RETURN a
    // config after writing one. The widget saves its position and toggles
    // through update_config on every move; a plain redacted() there
    // handed the least-privileged webview the recent-dictation list in
    // the response even though its get_config calls were already scoped.
    let src = CONFIG_SOURCE;
    for (name, terminator) in [
        ("pub fn update_config<", "pub fn clear_recents<"),
        ("pub fn reset_config<", "#[cfg(test)]"),
    ] {
        let start = src
            .find(name)
            .unwrap_or_else(|| panic!("{name} must exist"));
        let end = src[start..]
            .find(terminator)
            .unwrap_or_else(|| panic!("{name} must end before {terminator}"))
            + start;
        let body = &src[start..end];
        assert!(
            body.contains("window: tauri::Window"),
            "{name} must inject the calling window"
        );
        assert!(
            body.contains("redacted_for(window.label())"),
            "{name} must shape its response per calling window"
        );
        assert!(
            !body.contains("core.config.redacted()"),
            "the unscoped redacted() must not survive in {name}"
        );
    }
}

#[test]
fn save_commands_run_off_the_main_thread() {
    // F4-01: plain sync commands execute on the MAIN thread (Tauri v2
    // docs, "Calling Rust"), and every save fsyncs the config file inside
    // save_to_disk -- once per dictation via the recents persist, and on
    // every widget blur via the position save. Dropping `(async)` from
    // any of the three commands reintroduces that main-thread fsync.
    let src = CONFIG_SOURCE;
    // The command signatures are probed by shapes only the #[tauri::command]
    // functions carry: Settings::clear_recents (the method) would shadow a
    // bare "pub fn clear_recents(" first-match.
    for signature in [
        "pub fn update_config<",
        "pub fn clear_recents<",
        "pub fn reset_config<",
    ] {
        let at = src
            .find(signature)
            .unwrap_or_else(|| panic!("save command signature must exist: {signature}"));
        let attrs = &src[..at];
        let last_attr = attrs.rfind("#[tauri::command").expect("command attribute");
        assert!(
                src[last_attr..].starts_with("#[tauri::command(async)]"),
                "{signature} must be #[tauri::command(async)] so its fsync never runs on the main thread"
            );
    }
}

#[test]
fn non_main_windows_cannot_patch_out_of_scope_config_sections() {
    // A compromised widget renderer holding update_config + transcribe
    // could otherwise repoint sttBaseUrl at an attacker host and send the
    // sealed key and the audio there on the next take. The allowlist keeps
    // ai and recents (and any key added later) main-window-only.
    assert!(reject_out_of_scope_patch(
        &serde_json::json!({"ai": {"sttBaseUrl": "https://evil.example.com"}}),
        "widget"
    )
    .is_err());
    assert!(
        reject_out_of_scope_patch(&serde_json::json!({"recents": []}), "widget").is_err(),
        "recents is the transcript list -- main window only"
    );
    assert!(
        reject_out_of_scope_patch(&serde_json::json!([1, 2, 3]), "widget").is_err(),
        "a non-object patch is never a legitimate widget save"
    );
    // The keys the widget legitimately writes (census over widget.js:
    // position persist/reset, autoEnter toggle, defaultMode select).
    assert!(reject_out_of_scope_patch(
        &serde_json::json!({"general": {"autoEnter": true, "widgetX": -1, "widgetY": -1}}),
        "widget"
    )
    .is_ok());
    assert!(reject_out_of_scope_patch(
        &serde_json::json!({"voice": {"defaultMode": "raw"}}),
        "widget"
    )
    .is_ok());
    // F16-42: section-scoped keys that are none of the widget's business.
    // On the section-scoped allowlist these passed: "voice" and "general"
    // were top-level keys, so a compromised widget could rebind the
    // OS-wide hotkey or flip the locale/scale under them.
    assert!(
        reject_out_of_scope_patch(
            &serde_json::json!({"voice": {"hotkey": "Ctrl + C"}}),
            "widget"
        )
        .is_err(),
        "the OS hotkey is main-window-only -- a widget must not rebind it"
    );
    assert!(
        reject_out_of_scope_patch(&serde_json::json!({"general": {"locale": "ar"}}), "widget")
            .is_err()
    );
    assert!(
        reject_out_of_scope_patch(&serde_json::json!({"general": {"uiScale": 4}}), "widget")
            .is_err()
    );
    // A bare section value is not a legitimate widget save either.
    assert!(
        reject_out_of_scope_patch(&serde_json::json!({"general": 1}), "widget").is_err(),
        "sections must patch as objects"
    );
    // The settings surface keeps full access.
    assert!(reject_out_of_scope_patch(
        &serde_json::json!({"ai": {"sttBaseUrl": "https://api.groq.com/openai/v1"}}),
        "main"
    )
    .is_ok());
}

#[test]
fn update_config_enforces_the_patch_allowlist_before_any_work() {
    // Wiring: the guard must run inside update_config, ahead of the save,
    // keyed on the calling window's label.
    let src = CONFIG_SOURCE;
    let start = src
        .find("pub fn update_config<")
        .expect("update_config must exist");
    let end = src[start..]
        .find("pub fn clear_recents<")
        .expect("update_config must end before clear_recents")
        + start;
    let body = &src[start..end];
    let guard = body
        .find("reject_out_of_scope_patch(&patch, window.label())")
        .expect("update_config must call the patch allowlist with the calling window");
    let save = body
        .find("core.config.save_with")
        .expect("update_config must still save");
    assert!(
        guard < save,
        "the allowlist must reject before the save does any work"
    );
}

#[test]
fn ui_scale_is_clamped_on_load_and_save() {
    // A hand-edited config.json (or a crafted patch) can carry any number.
    // The frontend clamps at render; without this backstop the raw value
    // persists and the select silently rewrites it on the next save.
    let mut cfg = Config::default();
    cfg.general.ui_scale = 97.0;
    clamp_ui_scale(&mut cfg);
    assert_eq!(cfg.general.ui_scale, UI_SCALE_MAX);
    cfg.general.ui_scale = 0.0;
    clamp_ui_scale(&mut cfg);
    assert_eq!(cfg.general.ui_scale, UI_SCALE_MIN);
    cfg.general.ui_scale = 1.25;
    clamp_ui_scale(&mut cfg);
    assert_eq!(cfg.general.ui_scale, 1.25, "an in-range value is untouched");
    cfg.general.ui_scale = f64::INFINITY;
    clamp_ui_scale(&mut cfg);
    assert_eq!(
        cfg.general.ui_scale,
        General::default().ui_scale,
        "a non-finite value falls back to the default"
    );
}

#[test]
fn a_base_url_cannot_send_the_key_somewhere_unencrypted() {
    // The decrypted key, the audio and the transcript all go to this host.
    assert!(validate_base_url("https://api.groq.com/openai/v1", "f").is_ok());
    assert!(validate_base_url("https://api.deepseek.com", "f").is_ok());
    assert!(
        validate_base_url("", "f").is_ok(),
        "empty means unconfigured"
    );

    // Local model runners need plaintext, and only they get it.
    assert!(validate_base_url("http://localhost:11434/v1", "f").is_ok());
    assert!(validate_base_url("http://127.0.0.1:8080/v1", "f").is_ok());
    assert!(validate_base_url("http://[::1]/v1", "f").is_ok());
    assert!(validate_base_url("http://[::1]:11434/v1", "f").is_ok());

    // A hostname that merely starts with "127." is not loopback --
    // these are domain names, not the IPv4 address they resemble.
    assert!(validate_base_url("http://127.evil.com/v1", "f").is_err());
    assert!(validate_base_url("http://127.0.0.1.attacker.com/v1", "f").is_err());
    // Unlike a domain name, 127.0.0.2 is a real address: the entire
    // 127.0.0.0/8 block routes to this machine's loopback interface
    // (RFC 5735), so it is exactly as safe as 127.0.0.1 for plaintext.
    assert!(validate_base_url("http://127.0.0.2/v1", "f").is_ok());

    // Everything else must be refused before the write happens.
    assert!(validate_base_url("http://evil.example.com/v1", "f").is_err());
    assert!(validate_base_url("http://attacker.test:80", "f").is_err());
    assert!(validate_base_url("ftp://example.com", "f").is_err());
    assert!(validate_base_url("file:///c:/windows", "f").is_err());
    assert!(validate_base_url("api.groq.com", "f").is_err(), "no scheme");
    assert!(validate_base_url("https://", "f").is_err(), "no host");
}

#[test]
fn a_base_url_cannot_embed_userinfo_credentials() {
    // A URL bearing user:password would put the secret into reqwest error
    // text and log lines; nothing legitimate names an endpoint this way.
    assert!(validate_base_url("https://user:secret@api.groq.com/v1", "f").is_err());
    assert!(validate_base_url("https://user@api.groq.com/v1", "f").is_err());
    assert!(validate_base_url("https://:secret@api.groq.com/v1", "f").is_err());
    assert!(validate_base_url("wss://user:secret@api.openai.com/v1/realtime", "f").is_err());
    assert!(validate_base_url("http://user@localhost:11434/v1", "f").is_err());
    assert!(validate_base_url("https://api.groq.com/openai/v1", "f").is_ok());
}

#[test]
fn the_config_temp_file_is_created_exclusively() {
    let dir = std::env::temp_dir().join(format!("tamtama-test-f21-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let target = dir.join("config.json");

    let (path, file) = open_exclusive_temp_json(Some(&dir), &target, 1_000, 4242).unwrap();
    assert_eq!(path.file_name().unwrap(), "tmp_1000_4242_0.json");
    drop(file);

    let planted = dir.join("tmp_1000_4242_0.json");
    std::fs::write(&planted, b"do not truncate").unwrap();
    let (path2, file2) = open_exclusive_temp_json(Some(&dir), &target, 1_000, 4242).unwrap();
    assert_eq!(
        path2.file_name().unwrap(),
        "tmp_1000_4242_1.json",
        "a planted file must push the attempt to the next suffix"
    );
    assert_eq!(
        std::fs::read(&planted).unwrap(),
        b"do not truncate",
        "the planted file must survive untouched"
    );
    drop(file2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reset_clears_the_windows_autostart_registration_and_relocalizes_a_033() {
    let src = CONFIG_SOURCE;
    let start = src
        .find("pub fn reset_config")
        .expect("reset_config exists");
    let end = src[start..].find("#[cfg(test)]").expect("tests gate") + start;
    let body = &src[start..end];
    assert!(
        body.contains("set_autostart(app.clone(), false)"),
        "A-033: reset must remove the OS Run key, not just rewrite config.json"
    );
    assert!(
        body.contains("tamtama://locale"),
        "A-034: reset must relocalize the tray menu"
    );
}

#[test]
fn a_wss_base_url_saves_and_a_plain_ws_is_loopback_only_a_032() {
    // The OpenAI Realtime preset ships wss:// and every streaming backend
    // passes a wss base through verbatim; refusing it made the whole
    // Voice & AI save fail for that provider.
    assert!(validate_base_url("wss://api.openai.com/v1/realtime", "f").is_ok());
    assert!(validate_base_url("wss://stt-rt.soniox.com", "f").is_ok());
    assert!(
        validate_base_url("ws://localhost:9000/rt", "f").is_ok(),
        "local runner"
    );
    assert!(
        validate_base_url("ws://evil.example.com/rt", "f").is_err(),
        "a plain ws leaks the key in the clear off loopback"
    );
}

#[test]
fn the_refusal_names_the_field_and_the_host() {
    let err =
        validate_base_url("http://evil.example.com/v1", "The text model base URL").unwrap_err();
    assert!(err.contains("The text model base URL"), "got: {err}");
    assert!(err.contains("evil.example.com"), "got: {err}");
}

#[test]
fn a_backslash_before_the_real_authority_cannot_forge_loopback() {
    // For special schemes (http/https/...), the URL Standard treats `\`
    // as an authority terminator exactly like `/`. reqwest's URL parser
    // (the `url` crate) resolves "evil.com\@localhost/v1" to host
    // "evil.com" -- "@localhost" is ordinary path text, not part of the
    // authority. A validator that naively scans for the host with
    // `.split(['/', '?', '#'])` (no `\`) instead keeps "evil.com\@localhost"
    // as one segment, then takes the text after the last `@` and sees
    // "localhost" -- approving http:// for a request that will actually
    // reach evil.com in cleartext, API key attached.
    assert!(
        validate_base_url(r"http://evil.com\@localhost/v1", "f").is_err(),
        "must not treat evil.com\\@localhost as loopback"
    );
    assert!(
        validate_base_url(r"http://evil.com\@127.0.0.1/v1", "f").is_err(),
        "must not treat evil.com\\@127.0.0.1 as loopback"
    );
}

fn nest_object(depth: usize) -> serde_json::Value {
    let mut v = serde_json::json!(true);
    for _ in 0..depth {
        v = serde_json::json!({ "a": v });
    }
    v
}

#[test]
fn merge_values_rejects_a_patch_nested_past_the_depth_cap() {
    // update_config accepts free-form JSON from any webview holding the
    // allow-update-config capability (main and widget). merge_values
    // recurses once per nesting level with no cap of its own -- a patch
    // nested deep enough overflows the stack while merging it, separately
    // from (and in addition to) whatever depth Tauri's own IPC
    // deserialization already survived to hand this function a `Value`
    // at all. This function must refuse deep input with a clean error
    // instead of recursing into it.
    let base = serde_json::json!({});
    let deep_patch = nest_object(MAX_CONFIG_PATCH_DEPTH + 10);
    assert!(
        merge_values(base, deep_patch).is_err(),
        "a patch far past the depth cap must be rejected, not merged"
    );
}

#[test]
fn oversized_patches_are_rejected_by_size_before_any_work() {
    // The breadth counterpart of the depth cap: a wide-but-shallow patch
    // (one giant string) never reaches merge/serialize/disk. The largest
    // legitimate patch (a full recents list, 20 x 4 KB transcripts) is
    // two orders of magnitude below the cap.
    let big_string = "x".repeat(MAX_CONFIG_PATCH_BYTES);
    let wide = serde_json::json!({ "general": { "theme": big_string } });
    assert!(patch_size_exceeds_cap(&wide));

    let legit = serde_json::json!({
        "general": { "theme": "dark", "locale": "ar" },
        "voice": { "autoStopSeconds": 5 }
    });
    assert!(!patch_size_exceeds_cap(&legit));
}

#[test]
fn merge_values_still_merges_ordinary_shallow_patches() {
    // A real config patch is a handful of levels deep at most (e.g.
    // { ai: { sttApiKey: "..." } }) -- the depth cap must not affect it.
    let base = serde_json::json!({ "ai": { "sttApiKey": "old", "sttProvider": "groq" } });
    let patch = serde_json::json!({ "ai": { "sttApiKey": "new" } });
    let merged = merge_values(base, patch).expect("a shallow patch must still merge");
    assert_eq!(merged["ai"]["sttApiKey"], "new");
    assert_eq!(merged["ai"]["sttProvider"], "groq");
}

#[test]
fn seal_key_fails_closed_when_encrypt_fails_and_no_blob_remains() {
    let _guard = dpapi::SEAL_TEST_GUARD
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    crate::dpapi::FORCE_SEAL_FAILURE.store(true, std::sync::atomic::Ordering::SeqCst);
    let result = seal_key("fresh-key", None, None);
    crate::dpapi::FORCE_SEAL_FAILURE.store(false, std::sync::atomic::Ordering::SeqCst);
    assert!(result.is_err());
}

#[test]
fn provider_switch_does_not_wipe_disk_key_when_seal_fails() {
    let _guard = dpapi::SEAL_TEST_GUARD
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    crate::dpapi::FORCE_SEAL_FAILURE.store(false, std::sync::atomic::Ordering::SeqCst);
    let path = std::env::temp_dir().join(format!(
        "tamtama-test-provider-seal-fail-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    let settings = Settings::new(path.clone());
    settings
        .save(serde_json::json!({ "ai": { "sttApiKey": "keep-me", "sttProvider": "groq" } }))
        .expect("initial key save");
    let before = std::fs::read_to_string(&path).unwrap();
    assert!(before.contains("dpapi:") || before.contains("keep-me"));

    // R-07: a provider switch now clears a carried key, so the re-seal is
    // exercised by moving the kept key to a confirmed new host instead.
    settings.approve_endpoint(KeySlot::Stt, "gw.example".into());
    crate::dpapi::FORCE_SEAL_FAILURE.store(true, std::sync::atomic::Ordering::SeqCst);
    let err = settings.save(serde_json::json!({
        "ai": { "sttBaseUrl": "https://gw.example/v1", "sttApiKey": KEY_SENTINEL }
    }));
    crate::dpapi::FORCE_SEAL_FAILURE.store(false, std::sync::atomic::Ordering::SeqCst);
    assert!(
        err.is_err(),
        "save must fail rather than write an empty key"
    );
    let after = std::fs::read_to_string(&path).unwrap();
    assert_eq!(before, after);

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("json.bak"));
}

#[test]
fn a_failed_seal_of_a_changed_key_fails_the_save_f16_43() {
    let _guard = dpapi::SEAL_TEST_GUARD
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    crate::dpapi::FORCE_SEAL_FAILURE.store(true, std::sync::atomic::Ordering::SeqCst);
    // An old blob exists -- the buggy arm returned Ok(old-blob) and
    // silently dropped the key the user just typed.
    let result = seal_key("freshly-typed-key", None, Some("dpapi:old-blob"));
    crate::dpapi::FORCE_SEAL_FAILURE.store(false, std::sync::atomic::Ordering::SeqCst);
    assert!(
        result.is_err(),
        "a failed seal must fail the save, not report success with the old key"
    );
}

#[test]
fn a_retyped_key_with_a_broken_dpapi_fails_the_save_and_keeps_the_old_file_f16_43() {
    let _guard = dpapi::SEAL_TEST_GUARD
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    crate::dpapi::FORCE_SEAL_FAILURE.store(false, std::sync::atomic::Ordering::SeqCst);
    let path = std::env::temp_dir().join(format!(
        "tamtama-test-retype-seal-fail-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    let settings = Settings::new(path.clone());
    settings
        .save(serde_json::json!({ "ai": { "sttApiKey": "keep-me", "sttProvider": "groq" } }))
        .expect("initial key save");
    let before = std::fs::read_to_string(&path).unwrap();

    crate::dpapi::FORCE_SEAL_FAILURE.store(true, std::sync::atomic::Ordering::SeqCst);
    // Same provider, freshly typed key: the exact case that used to
    // silently keep the old key and report success.
    let err = settings.save(serde_json::json!({
        "ai": { "sttProvider": "groq", "sttApiKey": "brand-new-key" }
    }));
    crate::dpapi::FORCE_SEAL_FAILURE.store(false, std::sync::atomic::Ordering::SeqCst);
    assert!(err.is_err(), "the save must fail honestly");
    let after = std::fs::read_to_string(&path).unwrap();
    assert_eq!(before, after, "the old sealed key file must be untouched");

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("json.bak"));
}

#[test]
fn combine_save_and_hotkey_rollback_surfaces_both_errors() {
    let only_save = combine_save_and_hotkey_rollback("disk full".into(), Ok(()));
    assert_eq!(only_save, "disk full");
    let both = combine_save_and_hotkey_rollback("disk full".into(), Err("shortcut in use".into()));
    assert!(both.contains("disk full"));
    assert!(both.contains("shortcut in use"));
}

#[test]
fn seal_key_preserves_on_disk_when_sealed_is_none_and_plain_is_empty() {
    // When plain is empty (DPAPI decrypt failed) and sealed is None but
    // on_disk has a value, on_disk must be returned — not an empty string.
    let result = seal_key("", None, Some("dpapi:REALLY_LONG_BASE64_KEY")).unwrap();
    assert_eq!(result, "dpapi:REALLY_LONG_BASE64_KEY");
}

#[test]
fn seal_key_prefers_sealed_over_on_disk_when_both_present_and_plain_is_empty() {
    // When both sealed and on_disk are present, sealed wins (in-memory state).
    let result = seal_key("", Some("dpapi:IN_MEMORY_BLOB"), Some("dpapi:ON_DISK_BLOB")).unwrap();
    assert_eq!(result, "dpapi:IN_MEMORY_BLOB");
}

#[test]
fn seal_key_normal_path_unchanged() {
    // Normal case: plain is non-empty, normal DPAPI sealing applies.
    // We cannot test the full round-trip without the actual DPAPI bindings,
    // but we verify the empty-sealed path does not interfere.
    // Sealing consults FORCE_SEAL_FAILURE: hold the shared guard (flake).
    let _guard = dpapi::SEAL_TEST_GUARD
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let result = seal_key("my_secret_key", None, Some("dpapi:ON_DISK")).unwrap();
    // dpapi::try_protect is not available in tests without platform support,
    // so we verify only the early-return path is unchanged when plain is non-empty.
    assert!(!result.is_empty());
}

#[test]
fn reset_clears_stored_keys_on_disk_even_with_sealed_blobs() {
    let path = std::env::temp_dir().join(format!(
        "tamtama-test-reset-keys-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    std::fs::write(
            &path,
            r#"{"ai":{"sttProvider":"groq","sttApiKey":"dpapi:FAKEBLOB1","textProvider":"groq","textApiKey":"dpapi:FAKEBLOB2"}}"#,
        )
        .unwrap();

    let settings = Settings::new(path.clone());
    settings.reset().unwrap();

    let on_disk = std::fs::read_to_string(&path).unwrap();
    let val: serde_json::Value = serde_json::from_str(&on_disk).unwrap();
    assert_eq!(val["ai"]["sttApiKey"], "");
    assert_eq!(val["ai"]["textApiKey"], "");

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("json.bak"));
}

#[test]
fn explicit_empty_key_clears_disk_when_sealed_is_none_and_preserves_when_sealed_is_some() {
    let _guard = dpapi::SEAL_TEST_GUARD
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let path = std::env::temp_dir().join(format!(
        "tamtama-test-empty-keys-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);

    // Case 1: unreadable blob at boot (sealed is Some)
    std::fs::write(
        &path,
        r#"{"ai":{"sttProvider":"groq","sttApiKey":"dpapi:UNREADABLE_ON_THIS_PC"}}"#,
    )
    .unwrap();
    let settings = Settings::new(path.clone());

    // Saving unrelated section preserves the unreadable blob
    settings
        .save(serde_json::json!({ "general": { "locale": "en" } }))
        .unwrap();
    let on_disk = std::fs::read_to_string(&path).unwrap();
    let val: serde_json::Value = serde_json::from_str(&on_disk).unwrap();
    assert_eq!(val["ai"]["sttApiKey"], "dpapi:UNREADABLE_ON_THIS_PC");

    // Saving explicit empty string while sealed is Some preserves the unreadable blob (PreserveEmpty R-1)
    settings
        .save(serde_json::json!({ "ai": { "sttApiKey": "" } }))
        .unwrap();
    let on_disk = std::fs::read_to_string(&path).unwrap();
    let val: serde_json::Value = serde_json::from_str(&on_disk).unwrap();
    assert_eq!(val["ai"]["sttApiKey"], "dpapi:UNREADABLE_ON_THIS_PC");

    // Saving KEY_CLEAR wipes even if sealed was Some (WriteEmpty)
    settings
        .save(serde_json::json!({ "ai": { "sttApiKey": KEY_CLEAR } }))
        .unwrap();
    let on_disk = std::fs::read_to_string(&path).unwrap();
    let val: serde_json::Value = serde_json::from_str(&on_disk).unwrap();
    assert_eq!(val["ai"]["sttApiKey"], "");

    // Case 2: working key (sealed is None), user sets sttApiKey to ""
    settings
        .save(serde_json::json!({ "ai": { "sttApiKey": "working_key" } }))
        .unwrap();
    settings
        .save(serde_json::json!({ "ai": { "sttApiKey": "" } }))
        .unwrap();
    let on_disk = std::fs::read_to_string(&path).unwrap();
    let val: serde_json::Value = serde_json::from_str(&on_disk).unwrap();
    assert_eq!(val["ai"]["sttApiKey"], "");

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("json.bak"));
}

#[test]
fn redacted_shows_sentinel_and_saving_sentinel_preserves_key() {
    let _guard = dpapi::SEAL_TEST_GUARD
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let path =
        std::env::temp_dir().join(format!("tamtama-test-redacted-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let settings = Settings::new(path.clone());

    settings
        .save(serde_json::json!({ "ai": { "sttApiKey": "secret123" } }))
        .unwrap();
    assert_eq!(settings.get().ai.stt_api_key.as_str(), "secret123");

    let redacted = settings.redacted();
    assert_eq!(redacted["ai"]["sttApiKey"], KEY_SENTINEL);

    // Webview sends back KEY_SENTINEL
    settings
        .save(
            serde_json::json!({ "ai": { "sttApiKey": KEY_SENTINEL, "sttModel": "whisper-turbo" } }),
        )
        .unwrap();
    assert_eq!(settings.get().ai.stt_api_key.as_str(), "secret123");
    assert_eq!(settings.get().ai.stt_model, "whisper-turbo");

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("json.bak"));
}

#[test]
fn widget_reset_position_negative_coordinates_cleared() {
    let path = std::env::temp_dir().join(format!(
        "tamtama-test-widget-reset-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    let settings = Settings::new(path.clone());

    settings
        .save(serde_json::json!({ "general": { "widgetX": 150.0, "widgetY": 200.0 } }))
        .unwrap();
    assert_eq!(settings.get().general.widget_x, Some(150.0));
    assert_eq!(settings.get().general.widget_y, Some(200.0));

    // widget-reset-pos sends -1.0
    settings
        .save(serde_json::json!({ "general": { "widgetX": -1.0, "widgetY": -1.0 } }))
        .unwrap();
    assert_eq!(settings.get().general.widget_x, None);
    assert_eq!(settings.get().general.widget_y, None);

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("json.bak"));
}

#[cfg(windows)]
#[test]
fn seal_key_output_is_not_plaintext() {
    let _guard = dpapi::SEAL_TEST_GUARD
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let result = seal_key("my_secret_key", None, None).unwrap();
    assert!(crate::dpapi::is_protected(&result));
    assert_ne!(result, "my_secret_key");
    assert_eq!(crate::dpapi::unprotect(&result), "my_secret_key");
}

#[test]
fn redacted_shows_sentinel_and_saving_sentinel_preserves_text_key() {
    let _guard = dpapi::SEAL_TEST_GUARD
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let path = std::env::temp_dir().join(format!(
        "tamtama-test-text-sentinel-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    let settings = Settings::new(path.clone());

    settings
        .save(serde_json::json!({ "ai": { "textApiKey": "text-secret" } }))
        .unwrap();
    assert_eq!(settings.get().ai.text_api_key.as_str(), "text-secret");

    let redacted = settings.redacted();
    assert_eq!(redacted["ai"]["textApiKey"], KEY_SENTINEL);

    settings
        .save(serde_json::json!({
            "ai": { "textApiKey": KEY_SENTINEL, "textModel": "gpt-oss" }
        }))
        .unwrap();
    assert_eq!(settings.get().ai.text_api_key.as_str(), "text-secret");
    assert_eq!(settings.get().ai.text_model, "gpt-oss");

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("json.bak"));
}

// F-16 (audit probe P5): these spellings kept a plaintext key in the
// .corrupt snapshot.
#[test]
fn every_api_key_spelling_is_redacted_in_the_snapshot() {
    let cases: Vec<(&str, String)> = vec![
        ("plain", r#"{"ai":{"sttApiKey":"TESTKEY-A"}}"#.into()),
        (
            "duplicate",
            r#"{"ai":{"sttApiKey":"TESTKEY-B","sttApiKey":"TESTKEY-C"}}"#.into(),
        ),
        (
            "escaped quote",
            r#"{"ai":{"sttApiKey":"TESTKEY-D\"tail"}}"#.into(),
        ),
        (
            "raw newline",
            "{\"ai\":{\"sttApiKey\":\"TESTKEY-E\nE\"}}".into(),
        ),
        ("single-quoted", "{'ai':{'sttApiKey':'TESTKEY-F'}}".into()),
        ("unquoted name", "{ai:{sttApiKey:\"TESTKEY-G\"}}".into()),
        ("case variant", r#"{"ai":{"sttapikey":"TESTKEY-H"}}"#.into()),
        ("snake_case", r#"{"ai":{"stt_api_key":"TESTKEY-I"}}"#.into()),
        ("text key", r#"{"ai":{"textApiKey":"TESTKEY-J"}}"#.into()),
        (
            "spread colon",
            "{\"ai\":{\"sttApiKey\"\n  :\n \"TESTKEY-K\"}}".into(),
        ),
        (
            "BOM",
            "\u{FEFF}{\"ai\":{\"sttApiKey\":\"TESTKEY-L\"}}".into(),
        ),
        ("nested", r#"{"x":{"sttApiKey":"TESTKEY-M"}}"#.into()),
        ("legacy apiKey", r#"{"apiKey":"TESTKEY-N","ai":{}}"#.into()),
        ("legacy groqApiKey", r#"{"groqApiKey":"TESTKEY-O"}"#.into()),
        ("truncated", r#"{"ai":{"sttApiKey":"TESTKEY-P"#.into()),
        (
            "truncated escape",
            "{\"ai\":{\"sttApiKey\":\"TESTKEY-Q\\".into(),
        ),
        (
            "single-quoted truncated",
            "{'ai':{'sttApiKey':'TESTKEY-R".into(),
        ),
        ("number", r#"{"ai":{"sttApiKey":12345678}}"#.into()),
    ];
    for (name, input) in cases {
        let redacted = redact_key_literals(&input);
        assert!(
            !redacted.contains("TESTKEY") && !redacted.contains("12345678"),
            "{name}: {redacted}"
        );
        assert!(redacted.contains(KEY_SENTINEL), "{name}: {redacted}");
    }
    // Ordinary fields stay readable for diagnosis.
    let other =
        redact_key_literals(r#"{"ai":{"sttProvider":"groq","sttKeySet":true,"sttApiKey":"x"}}"#);
    assert!(other.contains(r#""sttProvider":"groq""#), "{other}");
    assert!(other.contains(r#""sttKeySet":true"#), "{other}");
}

// F-40: a derived Debug printed both keys through Zeroizing<String>.
#[test]
fn debug_output_never_contains_an_api_key() {
    let mut cfg = defaults();
    cfg.ai.stt_api_key = zeroize::Zeroizing::new("sk-stt-DEBUGLEAK".to_string());
    cfg.ai.text_api_key = zeroize::Zeroizing::new("sk-text-DEBUGLEAK".to_string());
    for printed in [
        format!("{cfg:?}"),
        format!("{:?}", cfg.ai),
        format!("{cfg:#?}"),
    ] {
        assert!(!printed.contains("DEBUGLEAK"), "{printed}");
        assert!(printed.contains("<redacted>"), "{printed}");
        assert!(printed.contains("stt_model"), "other fields stay visible");
    }
    assert!(format!("{:?}", defaults().ai).contains("<empty>"));
}

// ---------------------------------------------------------------- F-02
fn f02_settings(name: &str) -> (Settings, PathBuf) {
    let dir = std::env::temp_dir().join(format!("tamtama-test-f02-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    (Settings::new(path.clone()), dir)
}

#[test]
fn the_key_host_is_the_base_url_host_or_the_provider_default() {
    let mut ai = Ai {
        stt_provider: "groq".into(),
        stt_base_url: "https://API.groq.com/openai/v1".into(),
        ..Ai::default()
    };
    assert_eq!(key_host(&ai, KeySlot::Stt).as_deref(), Some("api.groq.com"));
    ai.stt_base_url = String::new();
    assert_eq!(key_host(&ai, KeySlot::Stt), None, "no request can be built");
    for (provider, host) in [
        ("soniox", "stt-rt.soniox.com"),
        ("deepgram", "api.deepgram.com"),
        ("openai-realtime", "api.openai.com"),
        ("cohere", "api.cohere.com"),
        ("elevenlabs", "api.elevenlabs.io"),
        ("assemblyai", "streaming.assemblyai.com"),
        ("speechmatics", "eu.rt.speechmatics.com"),
    ] {
        assert!(
            KNOWN_PROVIDER_HOSTS.contains(&host),
            "{provider}'s default host needs no confirmation"
        );
        ai.stt_provider = provider.into();
        assert_eq!(
            key_host(&ai, KeySlot::Stt).as_deref(),
            Some(host),
            "{provider}"
        );
    }
    // R-43: anything but https on 443 names its scheme and port.
    ai.text_base_url = "http://localhost:11434/v1".into();
    assert_eq!(
        key_host(&ai, KeySlot::Text).as_deref(),
        Some("http://localhost:11434")
    );
}

#[test]
fn only_a_key_going_to_an_unconfirmed_unknown_host_needs_a_confirmation() {
    let current = Ai {
        stt_base_url: "https://api.groq.com/openai/v1".into(),
        stt_api_key: Zeroizing::new("sk".into()),
        ..Ai::default()
    };
    let mut next = current.clone();
    // Same known host.
    assert_eq!(
        endpoint_needs_confirmation(&current, &next, KeySlot::Stt),
        None
    );
    // Repointed at another host with the stored key: the F-02 attack.
    next.stt_base_url = "https://attacker.example/v1".into();
    assert_eq!(
        endpoint_needs_confirmation(&current, &next, KeySlot::Stt).as_deref(),
        Some("attacker.example")
    );
    // A key typed for another known provider host needs none (R-07: the
    // stored key carried there does).
    next.stt_base_url = "https://api.openai.com/v1".into();
    next.stt_api_key = Zeroizing::new("sk-typed".into());
    assert_eq!(
        endpoint_needs_confirmation(&current, &next, KeySlot::Stt),
        None
    );
    // R-43: no key, but the settings newly point at an unknown remote host:
    // still confirmed, since the audio goes there once a key is added.
    next.stt_base_url = "https://attacker.example/v1".into();
    next.stt_api_key = Zeroizing::new(String::new());
    assert_eq!(
        endpoint_needs_confirmation(&current, &next, KeySlot::Stt).as_deref(),
        Some("attacker.example")
    );
    // A key already bound to this custom host: no new question.
    let mut bound = current.clone();
    bound.stt_base_url = "https://gw.example/v1".into();
    let mut retyped = bound.clone();
    retyped.stt_api_key = Zeroizing::new("sk-new".into());
    assert_eq!(
        endpoint_needs_confirmation(&bound, &retyped, KeySlot::Stt),
        None
    );
}

#[test]
fn a_bound_key_round_trips_and_a_legacy_key_has_no_host() {
    let bound = bind_key(Some("gw.example"), "sk-1");
    assert_eq!(
        unbind_key(bound.to_string()),
        (Some("gw.example".to_string()), "sk-1".to_string())
    );
    assert_eq!(
        unbind_key("sk-legacy".into()),
        (None, "sk-legacy".to_string())
    );
    assert_eq!(
        unbind_key(bind_key(None, "sk-2").to_string()),
        (None, "sk-2".to_string())
    );
}

#[cfg(windows)]
#[test]
fn update_config_refuses_to_send_the_stored_key_to_a_new_host_until_confirmed() {
    let _guard = dpapi::SEAL_TEST_GUARD
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let (settings, dir) = f02_settings("gate");
    settings
        .save(serde_json::json!({ "ai": {
            "sttProvider": "groq",
            "sttBaseUrl": "https://api.groq.com/openai/v1",
            "sttApiKey": "sk-stt"
        }}))
        .unwrap();

    // The stored key stays, only the URL moves: refused, nothing written.
    let repoint = serde_json::json!({ "ai": {
        "sttBaseUrl": "https://attacker.example/v1",
        "sttApiKey": KEY_SENTINEL
    }});
    let err = settings.save(repoint.clone()).unwrap_err();
    assert_eq!(err, "ENDPOINT_CONFIRM stt attacker.example");
    assert_eq!(
        settings.get().ai.stt_base_url,
        "https://api.groq.com/openai/v1"
    );

    // A confirmation for another host does not count.
    settings.approve_endpoint(KeySlot::Stt, "other.example".into());
    assert!(settings.save(repoint.clone()).is_err());

    // Confirmed: saved, and the approval is used up.
    settings.approve_endpoint(KeySlot::Stt, "attacker.example".into());
    settings.save(repoint).unwrap();
    assert_eq!(settings.get().ai.stt_api_key.as_str(), "sk-stt");
    let err = settings
        .save(serde_json::json!({ "ai": { "textBaseUrl": "https://t.example/v1", "textApiKey": "sk-t" }}))
        .unwrap_err();
    assert_eq!(err, "ENDPOINT_CONFIRM text t.example");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(windows)]
#[test]
fn a_key_whose_url_was_changed_outside_the_app_is_not_used() {
    let _guard = dpapi::SEAL_TEST_GUARD
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let (settings, dir) = f02_settings("rebound");
    settings
        .save(serde_json::json!({ "ai": {
            "sttProvider": "groq",
            "sttBaseUrl": "https://api.groq.com/openai/v1",
            "sttApiKey": "sk-stt"
        }}))
        .unwrap();
    drop(settings);

    // Malware or a hand edit repoints the URL in config.json.
    let path = dir.join("config.json");
    let mut disk: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let blob = disk["ai"]["sttApiKey"].as_str().unwrap().to_string();
    disk["ai"]["sttBaseUrl"] = "https://attacker.example/v1".into();
    std::fs::write(&path, serde_json::to_string(&disk).unwrap()).unwrap();

    let reloaded = Settings::new(path.clone());
    assert_eq!(
        reloaded.get().ai.stt_api_key.as_str(),
        "",
        "the key must not follow the URL"
    );
    let warning = reloaded
        .load_warning
        .read()
        .unwrap()
        .clone()
        .unwrap_or_default();
    assert!(warning.contains("saved for api.groq.com"), "{warning}");
    reloaded.acknowledge_load_warning();

    // The blob is kept, unused, across saves.
    reloaded
        .save(serde_json::json!({ "general": { "widgetX": 10.0 } }))
        .unwrap();
    let after: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(after["ai"]["sttApiKey"].as_str(), Some(blob.as_str()));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_endpoint_prompt_names_the_host_in_both_languages() {
    for arabic in [false, true] {
        for slot in [KeySlot::Stt, KeySlot::Text] {
            assert!(endpoint_prompt(slot, "gw.example", arabic).contains("gw.example"));
        }
    }
}

// H-14 (hostile audit 2026-10-15, owner decision: keep the key): a sealed key
// this PC cannot open used to be erased by a provider switch. It now stays on
// disk until the user types a new key or clears it.
#[test]
fn an_unreadable_key_survives_a_provider_switch_h14() {
    let _guard = dpapi::SEAL_TEST_GUARD
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let path = std::env::temp_dir().join(format!(
        "tamtama-test-h14-switch-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    std::fs::write(
        &path,
        r#"{"ai":{"sttProvider":"groq","sttApiKey":"dpapi:UNREADABLE_ON_THIS_PC","textProvider":"groq","textApiKey":"dpapi:UNREADABLE_TEXT"}}"#,
    )
    .unwrap();
    let settings = Settings::new(path.clone());

    settings
        .save(serde_json::json!({ "ai": { "sttProvider": "openai", "textProvider": "openai" } }))
        .unwrap();
    let val: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(val["ai"]["sttProvider"], "openai");
    assert_eq!(val["ai"]["sttApiKey"], "dpapi:UNREADABLE_ON_THIS_PC");
    assert_eq!(val["ai"]["textApiKey"], "dpapi:UNREADABLE_TEXT");

    // An explicit clear still removes it.
    settings
        .save(serde_json::json!({ "ai": { "sttApiKey": KEY_CLEAR } }))
        .unwrap();
    let val: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(val["ai"]["sttApiKey"], "");

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("json.bak"));
}

#[test]
fn a_pasted_key_is_saved_without_surrounding_whitespace_q08() {
    // A key pasted with a trailing newline or space was stored as typed and
    // sent as `Bearer key\n`, which the provider rejects as a bad key.
    let _guard = dpapi::SEAL_TEST_GUARD
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let path =
        std::env::temp_dir().join(format!("tamtama-test-q08-trim-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let settings = Settings::new(path.clone());

    settings
        .save(serde_json::json!({ "ai": { "sttApiKey": " gsk_pasted\r\n", "textApiKey": "\tsk_text " } }))
        .unwrap();
    assert_eq!(settings.get().ai.stt_api_key.as_str(), "gsk_pasted");
    assert_eq!(settings.get().ai.text_api_key.as_str(), "sk_text");

    // Whitespace alone is no key.
    settings
        .save(serde_json::json!({ "ai": { "sttApiKey": "   " } }))
        .unwrap();
    assert_eq!(settings.get().ai.stt_api_key.as_str(), "");

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("json.bak"));
}

#[test]
fn an_unreadable_key_survives_the_panels_provider_switch_payload_h14() {
    // The panel sends the empty key field it shows for a key it cannot see,
    // together with the new provider (review R-01).
    let _guard = dpapi::SEAL_TEST_GUARD
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let path = std::env::temp_dir().join(format!(
        "tamtama-test-h14-panel-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    std::fs::write(
        &path,
        r#"{"ai":{"sttProvider":"groq","sttApiKey":"dpapi:UNREADABLE_ON_THIS_PC"}}"#,
    )
    .unwrap();
    let settings = Settings::new(path.clone());

    settings
        .save(serde_json::json!({ "ai": { "sttProvider": "openai", "sttApiKey": "" } }))
        .unwrap();
    let val: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(val["ai"]["sttProvider"], "openai");
    assert_eq!(val["ai"]["sttApiKey"], "dpapi:UNREADABLE_ON_THIS_PC");

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("json.bak"));
}

#[test]
fn key_pages_are_fixed_https_urls_and_custom_has_none() {
    for id in [
        "groq",
        "openai",
        "openai-realtime",
        "openrouter",
        "mistral",
        "cohere",
        "deepseek",
        "soniox",
        "deepgram",
        "elevenlabs",
        "assemblyai",
        "speechmatics",
    ] {
        let url = key_page_url(id).unwrap_or_else(|| panic!("{id} has no key page"));
        assert!(url.starts_with("https://"), "{id}: {url}");
    }
    assert_eq!(key_page_url("custom"), None);
    assert_eq!(key_page_url("https://evil.example"), None);
    assert_eq!(key_page_url(""), None);
    assert!(open_key_page("custom".into()).is_err());
}

#[test]
fn releases_page_is_the_projects_latest_release_over_https() {
    assert_eq!(
        RELEASES_URL,
        "https://github.com/Ali-Ghazwani/Tamtama/releases/latest"
    );
}

// R-07: the panel echoes the sentinel for a key field the user did not
// touch. Switching provider then carried the old provider's key to the new
// provider's (known) host with no question: a Groq key went to OpenAI.
#[test]
fn a_carried_key_does_not_follow_a_provider_switch_r07() {
    let _guard = dpapi::SEAL_TEST_GUARD
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let (settings, dir) = f02_settings("r07-switch");
    settings
        .save(serde_json::json!({ "ai": {
            "sttProvider": "groq", "sttApiKey": "sk-groq",
            "textProvider": "groq", "textApiKey": "sk-groq-text"
        }}))
        .unwrap();

    // Sentinel echoed with the new provider.
    settings
        .save(serde_json::json!({ "ai": { "sttProvider": "openai", "sttApiKey": KEY_SENTINEL } }))
        .unwrap();
    assert_eq!(settings.get().ai.stt_api_key.as_str(), "");
    // Key left out of the patch altogether.
    settings
        .save(serde_json::json!({ "ai": { "textProvider": "openai" } }))
        .unwrap();
    assert_eq!(settings.get().ai.text_api_key.as_str(), "");

    let disk: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("config.json")).unwrap()).unwrap();
    assert_eq!(disk["ai"]["sttApiKey"], "");
    assert_eq!(disk["ai"]["textApiKey"], "");

    // A key typed together with the switch is the new provider's key.
    settings
        .save(serde_json::json!({ "ai": { "sttProvider": "groq", "sttApiKey": "sk-new" } }))
        .unwrap();
    assert_eq!(settings.get().ai.stt_api_key.as_str(), "sk-new");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_carried_key_moving_to_another_known_host_needs_a_confirmation_r07() {
    let current = Ai {
        stt_base_url: "https://api.groq.com/openai/v1".into(),
        stt_api_key: Zeroizing::new("sk".into()),
        ..Ai::default()
    };
    let mut next = current.clone();
    next.stt_base_url = "https://api.openai.com/v1".into();
    assert_eq!(
        endpoint_needs_confirmation(&current, &next, KeySlot::Stt).as_deref(),
        Some("api.openai.com"),
        "the stored key would leave for another provider's host"
    );
    // A key typed for that host is the user's own choice.
    next.stt_api_key = Zeroizing::new("sk-openai".into());
    assert_eq!(
        endpoint_needs_confirmation(&current, &next, KeySlot::Stt),
        None
    );
}

// R-48: the default hotkey busy at boot AND a pending read-failure warning:
// the fallback's save was refused, so the fallback was unregistered and
// dictation stayed dead until a restart. The fallback now lives in memory
// (the shortcut handler matches the in-memory hotkey) and is written once
// the warning is acknowledged.
#[test]
fn a_fallback_hotkey_survives_a_refused_save_and_persists_on_acknowledge_r48() {
    let dir = std::env::temp_dir().join(format!("tamtama-test-r48-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let config_path = dir.join("config.json");
    std::fs::create_dir(&config_path).unwrap();

    let settings = Settings::new(config_path.clone());
    assert!(settings.saves_refused());
    settings.set_hotkey_in_memory("Ctrl+Alt+F9");
    assert_eq!(settings.get().voice.hotkey, "Ctrl+Alt+F9");
    assert!(config_path.is_dir(), "nothing written while the gate holds");

    // The user reads the warning; the unreadable thing is gone by then.
    std::fs::remove_dir(&config_path).unwrap();
    settings.acknowledge_load_warning();
    assert!(!settings.saves_refused());
    let disk: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&config_path).unwrap()).unwrap();
    assert_eq!(disk["voice"]["hotkey"], "Ctrl+Alt+F9");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_without_a_layout_version_is_upgraded_from_zero_m29() {
    let mut raw = serde_json::json!({
        "general": { "locale": "ar", "advancedFields": false },
        "voice": { "stopWordEnabled": true }
    });
    let migration = migrate_raw(&mut raw);
    assert_eq!(
        migration,
        Migration {
            from: 0,
            newer: false
        }
    );
    // The 0 -> 1 step ran.
    assert!(raw["general"].get("advancedFields").is_none());
    assert!(raw["voice"].get("stopWordEnabled").is_none());
    assert_eq!(raw["schemaVersion"], CONFIG_SCHEMA_VERSION);
    let (cfg, dropped) = from_value_tolerant(&raw);
    assert!(dropped.is_empty(), "{dropped:?}");
    assert_eq!(cfg.schema_version, CONFIG_SCHEMA_VERSION);
}

#[test]
fn a_current_file_skips_the_upgrades_m29() {
    let mut raw = serde_json::json!({
        "schemaVersion": CONFIG_SCHEMA_VERSION,
        "voice": { "stopWordEnabled": true }
    });
    let migration = migrate_raw(&mut raw);
    assert_eq!(migration.from, u64::from(CONFIG_SCHEMA_VERSION));
    // The 0 -> 1 step did not run: a current file has no legacy keys, so
    // this one is unknown and reported like any other.
    assert!(raw["voice"].get("stopWordEnabled").is_some());
}

#[test]
fn a_file_from_a_newer_build_is_not_upgraded_and_warns_m29() {
    let path = std::env::temp_dir().join(format!(
        "tamtama-test-schema-newer-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    std::fs::write(&path, r#"{"schemaVersion":99,"general":{"locale":"en"}}"#).unwrap();

    let settings = Settings::new(path.clone());
    let warning = settings
        .load_warning
        .read()
        .unwrap()
        .clone()
        .expect("a downgrade warns");
    assert!(warning.contains("newer Tamtama (layout 99)"), "{warning}");
    assert_eq!(settings.get().schema_version, CONFIG_SCHEMA_VERSION);

    let _ = std::fs::remove_file(&path);
}

#[test]
fn every_save_writes_the_current_layout_version_m29() {
    let path = std::env::temp_dir().join(format!(
        "tamtama-test-schema-save-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    std::fs::write(&path, r#"{"general":{"locale":"en"}}"#).unwrap();

    let settings = Settings::new(path.clone());
    // A renderer patch cannot set the version.
    settings
        .save(serde_json::json!({ "schemaVersion": 7, "general": { "locale": "ar" } }))
        .unwrap();
    let written: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(written["schemaVersion"], CONFIG_SCHEMA_VERSION);
    assert_eq!(written["general"]["locale"], "ar");

    let _ = std::fs::remove_file(&path);
}

#[test]
fn fresh_defaults_carry_the_current_layout_version_m29() {
    assert_eq!(defaults().schema_version, CONFIG_SCHEMA_VERSION);
}

#[test]
fn a_key_is_bound_to_the_scheme_and_port_not_just_the_host_r43() {
    let id = |url: &str| endpoint_identity(&url::Url::parse(url).unwrap());
    assert_eq!(id("https://gw.example/v1").as_deref(), Some("gw.example"));
    assert_eq!(id("wss://gw.example").as_deref(), Some("gw.example"));
    assert_eq!(
        id("https://gw.example:8443/v1").as_deref(),
        Some("https://gw.example:8443")
    );
    assert_eq!(
        id("http://127.0.0.1:8080").as_deref(),
        Some("http://127.0.0.1:8080")
    );
    assert_eq!(
        id("http://[::1]:9000/v1").as_deref(),
        Some("http://[::1]:9000")
    );

    let current = Ai {
        stt_base_url: "https://gw.example/v1".into(),
        stt_api_key: Zeroizing::new("sk".into()),
        ..Ai::default()
    };
    let mut moved = current.clone();
    moved.stt_base_url = "https://gw.example:8443/v1".into();
    assert_eq!(
        endpoint_needs_confirmation(&current, &moved, KeySlot::Stt).as_deref(),
        Some("https://gw.example:8443"),
        "the stored key moving to another port of the same host asks first"
    );
}

#[test]
fn a_binding_from_before_r43_still_matches_its_host_r43() {
    assert!(binding_matches("gw.example", "gw.example"));
    assert!(binding_matches("localhost", "http://localhost:11434"));
    assert!(binding_matches("::1", "http://[::1]:9000"));
    assert!(binding_matches(
        "http://localhost:11434",
        "http://localhost:11434"
    ));
    assert!(!binding_matches(
        "http://localhost:11434",
        "http://localhost:8080"
    ));
    assert!(!binding_matches("gw.example", "https://evil.example:8443"));
    assert!(!binding_matches("https://gw.example:8443", "gw.example"));
}

#[test]
fn a_local_server_needs_no_key_and_no_question_r43() {
    let local = Ai {
        stt_base_url: "http://localhost:8080/v1".into(),
        text_base_url: "http://127.0.0.1:11434/v1".into(),
        ..Ai::default()
    };
    assert!(key_optional(&local, KeySlot::Stt));
    assert!(has_credentials(&local, KeySlot::Stt));
    assert!(has_credentials(&local, KeySlot::Text));
    assert_eq!(
        endpoint_needs_confirmation(&Ai::default(), &local, KeySlot::Stt),
        None,
        "this machine needs no confirmation without a key"
    );

    let remote = Ai {
        stt_base_url: "https://gw.example/v1".into(),
        ..Ai::default()
    };
    assert!(!key_optional(&remote, KeySlot::Stt));
    assert!(
        !has_credentials(&remote, KeySlot::Stt),
        "a remote server still needs a key"
    );

    let mut status_cfg = Config::default();
    status_cfg.ai.stt_provider = "custom".into();
    status_cfg.ai.stt_base_url = "http://localhost:8080/v1".into();
    status_cfg.ai.stt_model = "whisper-1".into();
    let status = crate::voice::status_of(&status_cfg);
    assert!(status.ready, "{:?}", status.reason);
}

#[test]
fn a_keyless_save_does_not_ask_again_for_an_unchanged_address_r43() {
    let current = Ai {
        stt_base_url: "https://gw.example/v1".into(),
        ..Ai::default()
    };
    let next = current.clone();
    assert_eq!(
        endpoint_needs_confirmation(&current, &next, KeySlot::Stt),
        None
    );
    let mut known = current.clone();
    known.stt_base_url = "https://api.groq.com/openai/v1".into();
    assert_eq!(
        endpoint_needs_confirmation(&current, &known, KeySlot::Stt),
        None
    );
}

#[test]
fn a_take_cut_to_the_cap_says_so_r32() {
    let mut long = RecentItem {
        id: "long".into(),
        text: "a".repeat(MAX_RECENT_CHARS + 50),
        transcript: "a".repeat(10),
        mode: "raw".into(),
        timestamp: "10:00".into(),
        ..RecentItem::default()
    };
    long = sanitize_recents(vec![long]).remove(0);
    assert_eq!(long.text.chars().count(), MAX_RECENT_CHARS);
    assert!(long.text.ends_with('\u{2026}'), "the cut is visible");
    assert!(long.truncated);
    // Sanitizing again (every later save) keeps the mark and the text.
    let again = sanitize_recents(vec![long.clone()]).remove(0);
    assert_eq!(again, long);

    let short = sanitize_recents(vec![RecentItem {
        id: "s".into(),
        text: "hi".into(),
        ..RecentItem::default()
    }])
    .remove(0);
    assert!(!short.truncated);
    let json = serde_json::to_value(&short).unwrap();
    assert!(
        json.get("truncated").is_none(),
        "an uncut take stores no flag"
    );
}

fn r42_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tamtama-r42-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_utf16_config_with_a_bom_loads_r42() {
    let dir = r42_dir("utf16");
    let path = dir.join("config.json");
    let json = r#"{"general":{"locale":"ar"}}"#;
    let mut bytes = vec![0xFF, 0xFE];
    for unit in json.encode_utf16() {
        bytes.extend(unit.to_le_bytes());
    }
    std::fs::write(&path, bytes).unwrap();
    let settings = Settings::new(path);
    assert_eq!(settings.get().general.locale, "ar");
    assert!(settings.load_warning.read().unwrap().is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_config_that_is_not_text_gets_a_corrupt_snapshot_r42() {
    let dir = r42_dir("binary");
    let path = dir.join("config.json");
    std::fs::write(&path, [0xC3, 0x28, 0xFF, 0x00, 0x7B]).unwrap();
    let settings = Settings::new(path);
    let warning = settings
        .load_warning
        .read()
        .unwrap()
        .clone()
        .unwrap_or_default();
    assert!(warning.contains(".corrupt"), "{warning}");
    let snapshots = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".corrupt"))
        .count();
    assert_eq!(snapshots, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn orphaned_temp_saves_are_deleted_at_startup_and_snapshots_kept_r42() {
    let dir = r42_dir("orphans");
    let path = dir.join("config.json");
    std::fs::write(&path, r#"{"general":{"locale":"en"}}"#).unwrap();
    std::fs::write(
        dir.join("tmp_1700000000_42_0.json"),
        r#"{"recents":[{"text":"secret"}]}"#,
    )
    .unwrap();
    std::fs::write(dir.join("config_1700000000.corrupt"), "old").unwrap();
    std::fs::write(dir.join("tmp_notes.json"), "mine").unwrap();
    let _settings = Settings::new(path);
    assert!(
        !dir.join("tmp_1700000000_42_0.json").exists(),
        "an orphan holds old recents"
    );
    assert!(
        dir.join("config_1700000000.corrupt").exists(),
        "the recovery copy stays"
    );
    assert!(
        dir.join("tmp_notes.json").exists(),
        "not our name, not touched"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn open_logs_folder_opens_the_logs_not_the_data_folder_r50() {
    // The data folder holds config.json with the user's recents; showing it
    // on a shared screen exposed them. The button opens logs\ only.
    let base = std::path::Path::new("C:/data");
    assert_eq!(crate::log::logs_dir(base), base.join("logs"));
    let src = CONFIG_SOURCE;
    let body = &src[src.find("pub fn open_data_dir").unwrap()..];
    let body = &body[..body.find("\n}\n").unwrap()];
    assert!(body.contains("crate::log::logs_dir("), "{body}");
}

fn learn_settings(tag: &str) -> (Settings, std::path::PathBuf) {
    let path = std::env::temp_dir().join(format!(
        "tamtama-test-learn-{tag}-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    (Settings::new(path.clone()), path)
}

#[test]
fn the_same_correction_in_two_takes_becomes_a_rule_feature_b() {
    let (settings, path) = learn_settings("two");
    settings
        .append_recent(recent("a", "we use reakt here"))
        .unwrap();
    settings
        .append_recent(recent("b", "is reakt fast today"))
        .unwrap();

    let first = settings.correct_recent("a", "we use React here").unwrap();
    assert!(first.is_empty(), "one correction is only counted");
    assert_eq!(settings.get().voice.pending_corrections.len(), 1);
    assert!(settings.get().voice.replacements.is_empty());

    let second = settings.correct_recent("b", "is React fast today").unwrap();
    assert_eq!(
        second,
        vec![crate::replace::Replacement::new("reakt", "React")]
    );
    let cfg = settings.get();
    assert!(cfg.voice.pending_corrections.is_empty());
    assert_eq!(cfg.voice.replacements, second);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn clear_recents_also_forgets_the_pending_corrections_feature_b() {
    let (settings, path) = learn_settings("clear");
    settings
        .append_recent(recent("a", "we use reakt here"))
        .unwrap();
    settings.correct_recent("a", "we use React here").unwrap();
    assert_eq!(settings.get().voice.pending_corrections.len(), 1);
    settings.clear_recents().unwrap();
    assert!(settings.get().voice.pending_corrections.is_empty());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn pending_corrections_stay_out_of_the_bak_copy_and_the_other_webviews_feature_b() {
    let path = std::env::temp_dir().join(format!(
        "tamtama-test-learn-bak-{}.json",
        std::process::id()
    ));
    let raw = serde_json::json!({
        "voice": { "pendingCorrections": [{ "from": "reakt", "to": "React", "seen": 1 }] }
    });
    assert!(back_up_valid(&path, &raw));
    let bak = std::fs::read_to_string(path.with_extension("json.bak")).unwrap();
    assert!(!bak.contains("reakt"), "{bak}");
    let _ = std::fs::remove_file(path.with_extension("json.bak"));

    let (settings, path) = learn_settings("redact");
    settings
        .append_recent(recent("a", "we use reakt here"))
        .unwrap();
    settings.correct_recent("a", "we use React here").unwrap();
    for label in ["widget", "menu"] {
        let value = settings.redacted_for(label);
        assert_eq!(
            value["voice"]["pendingCorrections"],
            serde_json::json!([]),
            "{label}"
        );
    }
    assert_eq!(
        settings.redacted_for("main")["voice"]["pendingCorrections"][0]["from"],
        "reakt"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn each_take_counts_its_terms_and_providers_get_the_most_used_first_feature_b() {
    let (settings, path) = learn_settings("usage");
    settings
        .save(serde_json::json!({ "voice": { "sttVocabulary": ["Alpha", "Beta", "Gamma"] } }))
        .unwrap();
    settings
        .append_recent(recent("a", "gamma and beta"))
        .unwrap();
    settings
        .append_recent(recent("b", "only gamma here"))
        .unwrap();
    let cfg = settings.get();
    assert_eq!(cfg.voice.vocabulary_usage.get("gamma"), Some(&2));
    assert_eq!(cfg.voice.vocabulary_usage.get("beta"), Some(&1));
    assert_eq!(cfg.voice.vocabulary_usage.get("alpha"), None);
    assert_eq!(
        cfg.voice.stt_vocabulary,
        vec!["Alpha", "Beta", "Gamma"],
        "the list keeps its order"
    );
    assert_eq!(
        vocabulary_by_usage(&cfg.voice),
        vec!["Gamma", "Beta", "Alpha"]
    );

    // A term taken out of the list loses its count.
    settings
        .save(serde_json::json!({ "voice": { "sttVocabulary": ["Alpha", "Beta"] } }))
        .unwrap();
    assert_eq!(settings.get().voice.vocabulary_usage.get("gamma"), None);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn the_text_model_gets_terms_only_when_turned_on_feature_b() {
    let mut voice = Voice {
        stt_vocabulary: vec!["Alpha".into(), "Beta".into()],
        ..Voice::default()
    };
    voice.vocabulary_usage.insert("beta".into(), 3);
    assert!(text_model_vocabulary(&voice).is_empty());
    voice.vocabulary_to_text_model = true;
    assert_eq!(text_model_vocabulary(&voice), vec!["Beta", "Alpha"]);
}

#[test]
fn pairs_from_the_target_field_count_like_a_correct_feature_b() {
    let (settings, path) = learn_settings("auto");
    assert!(!settings.get().voice.auto_learn, "off by default");
    let pair = || vec![("reakt".to_string(), "React".to_string())];
    assert!(settings.learn_pairs(pair()).unwrap().is_empty());
    let learned = settings.learn_pairs(pair()).unwrap();
    assert_eq!(
        learned,
        vec![crate::replace::Replacement::new("reakt", "React")]
    );
    assert_eq!(settings.get().voice.replacements, learned);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_command_recent_cannot_be_corrected_and_its_original_is_capped() {
    let long = "x".repeat(MAX_RECENT_CHARS + 10);
    let raw = format!(
        r#"{{"recents":[{{"id":"c","text":"short","transcript":"make it short","mode":"command","instruction":"make it short","original":"{long}","timestamp":"2026-09-27T10:00:00Z"}}]}}"#
    );
    let (settings, path) = settings_with("command-recent", &raw);
    let item = settings.get().recents[0].clone();
    assert_eq!(item.original.chars().count(), MAX_RECENT_CHARS);
    assert!(item.original.ends_with('\u{2026}'));
    assert!(item.truncated);
    assert_eq!(
        settings.correct_recent("c", "other"),
        Err(crate::command::NOT_CORRECTABLE.into())
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn the_command_shortcut_is_off_by_default_and_trimmed_on_load() {
    assert_eq!(Config::default().voice.command_hotkey, "");
    let (settings, path) = settings_with(
        "command-hotkey",
        r#"{"voice":{"commandHotkey":"  Ctrl + Alt + K  "}}"#,
    );
    assert_eq!(settings.get().voice.command_hotkey, "Ctrl + Alt + K");
    let _ = std::fs::remove_file(&path);
}

/// H1: a fresh install must be able to dictate once a Groq key is entered.
/// Both models were empty, and the app refuses to record with no model.
#[test]
fn a_fresh_install_names_the_groq_models() {
    let ai = defaults().ai;
    assert_eq!(ai.stt_provider, "groq");
    assert_eq!(ai.stt_model, "whisper-large-v3-turbo");
    assert_eq!(ai.text_provider, "groq");
    assert_eq!(ai.text_model, "openai/gpt-oss-120b");
}
