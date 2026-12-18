use super::*;

#[test]
fn format_entry_structure() {
    let dt = time::Date::from_calendar_date(2026, time::Month::August, 31)
        .unwrap()
        .with_hms_milli(3, 15, 42, 123)
        .unwrap()
        .assume_utc();
    let formatted = format_entry(dt, Level::Info, "startup completed");
    assert_eq!(
        formatted,
        "2026-08-31 03:15:42.123 [INFO] startup completed\n"
    );
}

#[test]
fn format_entry_levels() {
    let dt = time::OffsetDateTime::UNIX_EPOCH;
    assert!(format_entry(dt, Level::Info, "test").contains("[INFO]"));
    assert!(format_entry(dt, Level::Warn, "test").contains("[WARN]"));
}

#[test]
fn bounded_provider_detail_cannot_forge_a_second_record_hsa_003() {
    // HSA-003: provider error text is attacker-authored. An embedded
    // newline used to render as a fresh line in the rolling log; the
    // bound makes the detail single-line and caps it at the same
    // 200-byte limit the sync path applies to provider bodies.
    let forged = format!(
        "rate limited\n{}",
        "[INFO] forged record that reads real. ".repeat(20)
    );
    let bounded = bounded_provider_detail(&forged);
    assert!(!bounded.contains('\n'), "no forged second record");
    assert!(!bounded.contains('\r'));
    assert!(bounded.len() <= 200, "200 bytes, the ellipsis included");
    assert!(bounded.ends_with("..."), "truncation is marked");
    assert!(
        bounded.contains("rate limited"),
        "the provider's own words survive"
    );
}

#[test]
fn bounded_provider_detail_passes_short_text_through_hsa_003() {
    assert_eq!(
        bounded_provider_detail("Rate limit exceeded"),
        "Rate limit exceeded"
    );
}

#[test]
fn bounded_provider_detail_keeps_arabic_whole_at_the_boundary_hsa_003() {
    // Byte 200 lands inside an Arabic character here; the cut must back
    // off to the boundary instead of panicking or shredding the text.
    let detail = format!("x{}", "خطأ في المصادقة والتحقق من الهوية. ".repeat(20));
    assert!(detail.len() > 200 && !detail.is_char_boundary(200));
    let bounded = bounded_provider_detail(&detail);
    assert!(bounded.contains("خطأ"));
    assert!(bounded.ends_with("..."));
}

#[test]
fn size_rotation() {
    let temp_dir = std::env::temp_dir().join(format!("tamtama_log_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    let logger = Logger::new(temp_dir.clone(), 100).expect("creates logger");

    // Write 60 bytes
    logger
        .write_entry("123456789012345678901234567890123456789012345678901234567890\n")
        .unwrap();
    assert!(logger.file_path.exists());
    assert!(!logger.backup_path.exists());

    // Write another 60 bytes (total > 100 bytes limit -> should rotate)
    logger
        .write_entry("abcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrstuvwxyz12345678\n")
        .unwrap();
    assert!(logger.file_path.exists());
    assert!(logger.backup_path.exists());

    let primary = std::fs::read_to_string(&logger.file_path).unwrap();
    assert!(primary.starts_with("abcdef"));

    let backup = std::fs::read_to_string(&logger.backup_path).unwrap();
    assert!(backup.starts_with("123456"));

    let _ = std::fs::remove_dir_all(&temp_dir);
}

// F-09: only CR/LF were stripped; ESC, other C0/C1 controls and U+2028/2029
// from a provider reached the rolling log.
#[test]
fn provider_detail_keeps_no_control_or_invisible_characters() {
    let hostile = "bad\x1b[31mred\x07\u{0085}x\u{2028}y\u{202E}z\r\nnext";
    let out = bounded_provider_detail(hostile);
    assert_eq!(out, "bad[31mredxyznext");
}

// F-09: serde parse errors quote the provider's value (a possible transcript
// fragment); only the error kind may be logged.
#[test]
fn a_parse_error_is_logged_without_the_quoted_provider_value() {
    let err = r#"invalid type: string "my secret dictation", expected u32 at line 1 column 40"#;
    assert_eq!(parse_error_kind(err), "invalid type");
    assert_eq!(parse_error_kind(r#""quoted first""#), "unparsed frame");
    assert_eq!(
        parse_error_kind("missing field `text` at line 1"),
        "missing field"
    );
}

#[test]
fn stream_parse_warnings_log_only_the_error_kind() {
    let src = crate::stt_stream::MODULE_SOURCE;
    assert!(!src.contains("frame parse warning: {e}"));
    assert!(!src.contains("frame during drain: {e}"));
    assert_eq!(src.matches("crate::log::parse_error_kind(&e)").count(), 2);
}

#[test]
fn lines_before_init_are_kept_and_written_when_the_log_opens_r13() {
    let mut pending = Vec::new();
    for i in 0..(MAX_PENDING_LINES + 10) {
        keep_pending(&mut pending, format!("early {i}\n"));
    }
    assert_eq!(pending.len(), MAX_PENDING_LINES, "the buffer is bounded");

    let dir = std::env::temp_dir().join(format!("tamtama-log-r13-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let logger = Logger::new(dir.clone(), MAX_LOG_SIZE).unwrap();
    flush_pending(&logger, &mut pending);
    assert!(pending.is_empty());
    let written = std::fs::read_to_string(&logger.file_path).unwrap();
    assert!(written.starts_with("early 0\n"), "{written}");
    assert!(written.contains(&format!("early {}\n", MAX_PENDING_LINES - 1)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_error_level_is_named_r13() {
    assert_eq!(Level::Error.to_string(), "ERROR");
}

#[test]
fn a_failed_rotation_still_keeps_the_log_bounded_r41() {
    let temp_dir = std::env::temp_dir().join(format!("tamtama_log_r41_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    let logger = Logger::new(temp_dir.clone(), 100).expect("creates logger");
    // A directory where the backup goes: the rename cannot replace it.
    std::fs::create_dir_all(logger.backup_path.join("blocker")).unwrap();

    for _ in 0..5 {
        logger
            .write_entry("123456789012345678901234567890123456789012345678901234567890\n")
            .unwrap();
    }
    let size = std::fs::metadata(&logger.file_path).unwrap().len();
    assert!(size <= 100, "the log grew to {size} bytes past its limit");

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn rotation_replaces_an_existing_backup_r41() {
    let temp_dir = std::env::temp_dir().join(format!("tamtama_log_r41b_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    let logger = Logger::new(temp_dir.clone(), 100).expect("creates logger");
    std::fs::write(&logger.backup_path, "old backup\n").unwrap();
    logger.write_entry(&"a".repeat(70)).unwrap();
    logger.write_entry(&"b".repeat(70)).unwrap();
    let backup = std::fs::read_to_string(&logger.backup_path).unwrap();
    assert!(backup.starts_with("aaa"), "{backup}");
    let _ = std::fs::remove_dir_all(&temp_dir);
}
