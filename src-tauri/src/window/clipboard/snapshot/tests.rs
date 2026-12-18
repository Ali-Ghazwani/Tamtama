use super::*;

#[test]
fn text_images_files_html_and_rtf_are_kept() {
    for id in [CF_UNICODETEXT, CF_DIB, CF_DIBV5, CF_HDROP] {
        assert_eq!(classify_format(id, None), FormatKind::Keep, "{id}");
    }
    for name in [
        "HTML Format",
        "Rich Text Format",
        "PNG",
        "Preferred DropEffect",
    ] {
        assert_eq!(
            classify_format(0xC100, Some(name)),
            FormatKind::Keep,
            "{name}"
        );
    }
}

#[test]
fn synthesized_text_and_privacy_markers_are_skipped() {
    // Windows makes CF_TEXT, CF_OEMTEXT and CF_LOCALE again from the
    // Unicode text; the restore writes its own Win+V markers.
    for id in [CF_TEXT, CF_OEMTEXT, CF_LOCALE] {
        assert_eq!(classify_format(id, None), FormatKind::Skip, "{id}");
    }
    assert_eq!(
        classify_format(0xC200, Some("CanIncludeInClipboardHistory")),
        FormatKind::Skip
    );
}

#[test]
fn gdi_owner_display_private_and_unknown_formats_are_unsupported() {
    // CF_BITMAP 2, CF_METAFILEPICT 3, CF_PALETTE 9, CF_ENHMETAFILE 14,
    // CF_OWNERDISPLAY 0x80, CF_PRIVATEFIRST 0x200, CF_GDIOBJFIRST 0x300.
    for id in [2, 3, 9, 14, 0x80, 0x200, 0x300] {
        assert_eq!(classify_format(id, None), FormatKind::Unsupported, "{id}");
    }
    assert_eq!(
        classify_format(0xC300, Some("Embed Source")),
        FormatKind::Unsupported
    );
    assert_eq!(classify_format(0xC300, None), FormatKind::Unsupported);
}

#[test]
fn the_text_is_captured_first() {
    assert_eq!(
        capture_order(vec![CF_DIB, 0xC100, CF_UNICODETEXT, CF_HDROP]),
        vec![CF_UNICODETEXT, CF_DIB, 0xC100, CF_HDROP]
    );
}

#[test]
fn a_snapshot_is_partial_only_when_something_keepable_was_lost() {
    assert!(snapshot_complete(3, 0, 0));
    // Word's private formats beside its text, HTML and RTF: complete.
    assert!(snapshot_complete(3, 0, 5));
    // An empty clipboard: complete.
    assert!(snapshot_complete(0, 0, 0));
    // A format dropped for size or time.
    assert!(!snapshot_complete(1, 1, 0));
    // Only formats we cannot copy (a GDI-only bitmap).
    assert!(!snapshot_complete(0, 0, 2));
}

#[test]
fn the_restore_runs_only_while_the_clipboard_holds_our_write_r54() {
    assert_eq!(restore_decision(Some(41), 41), RestoreDecision::Restore);
    // The user copied after our write: their copy stays.
    assert_eq!(restore_decision(Some(41), 42), RestoreDecision::MovedOn);
    assert_eq!(restore_decision(None, 41), RestoreDecision::NotWritten);
}

#[test]
fn restore_outcomes_name_what_happened() {
    assert_eq!(
        restore_outcome(Some(RestoreDecision::Restore), true),
        "restored"
    );
    assert_eq!(
        restore_outcome(Some(RestoreDecision::Restore), false),
        "partial"
    );
    assert_eq!(
        restore_outcome(Some(RestoreDecision::MovedOn), true),
        "moved_on"
    );
    assert_eq!(
        restore_outcome(Some(RestoreDecision::NotWritten), true),
        "not_written"
    );
    assert_eq!(restore_outcome(None, true), "gone");
}

#[test]
fn the_store_keeps_a_few_snapshots_and_hands_each_out_once() {
    let ids: Vec<u64> = (0..MAX_SNAPSHOTS + 1)
        .map(|n| store_insert(vec![(CF_UNICODETEXT, vec![n as u8])], true))
        .collect();
    // The oldest was dropped for the newest.
    assert!(store_take(ids[0]).is_none());
    record_written_seq(ids[1], 7);
    let entry = store_take(ids[1]).expect("kept");
    assert_eq!(entry.written_seq, Some(7));
    assert_eq!(entry.formats, vec![(CF_UNICODETEXT, vec![1])]);
    assert!(store_take(ids[1]).is_none(), "handed out once");
    for id in &ids[2..] {
        clipboard_discard(*id);
        assert!(store_take(*id).is_none());
    }
}

#[test]
fn the_write_records_its_sequence_number_after_the_close() {
    let src = include_str!("../../clipboard.rs");
    let write = &src[src.find("fn write_clipboard_text(text: &str)").unwrap()..];
    let write = &write[..write.find("\n}\n").unwrap()];
    // Read right after the close, which adds the synthesized formats.
    assert!(write.contains(
        "drop(_guard);
        Ok(Some(GetClipboardSequenceNumber()))"
    ));
    let command = &src[src.find("pub async fn write_clipboard").unwrap()..];
    assert!(command.contains("snapshot::record_written_seq(id, seq)"));
}

#[cfg(windows)]
#[test]
fn win32_snapshot_restore_round_trip_smoke() {
    // Opt-in only, like win32_clipboard_round_trip_smoke: it uses the real
    // clipboard. TAMTAMA_WIN32_SMOKE=1 cargo test win32_snapshot
    if std::env::var("TAMTAMA_WIN32_SMOKE").ok().as_deref() != Some("1") {
        return;
    }
    super::super::tests::set_clipboard_text("TTM prior content").expect("seed");
    let info = take_snapshot().expect("snapshot");
    assert!(info.complete);
    let seq = super::super::write_clipboard_text("TTM dictation")
        .expect("write")
        .expect("seq");
    record_written_seq(info.id, seq);
    assert_eq!(restore_snapshot(info.id).unwrap(), "restored");
    assert_eq!(
        super::super::get_clipboard_text().unwrap().as_deref(),
        Some("TTM prior content")
    );

    // A copy after our write is never overwritten.
    let info = take_snapshot().expect("snapshot");
    let seq = super::super::write_clipboard_text("TTM dictation")
        .expect("write")
        .expect("seq");
    record_written_seq(info.id, seq);
    super::super::tests::set_clipboard_text("user copy").expect("user copy");
    assert_eq!(restore_snapshot(info.id).unwrap(), "moved_on");
    assert_eq!(
        super::super::get_clipboard_text().unwrap().as_deref(),
        Some("user copy")
    );
}
