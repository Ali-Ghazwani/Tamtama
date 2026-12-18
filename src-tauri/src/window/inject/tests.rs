use super::*;

/// Slices `src` between two unique markers so a source assertion can prove
/// wiring inside one function body, not an identical call elsewhere in the
/// file (e.g. the typed path's own `sanitize_for_output` call must not
/// satisfy the clipboard-path assertion).
fn source_of<'a>(src: &'a str, start_marker: &str, end_marker: &str) -> &'a str {
    let start = src
        .find(start_marker)
        .unwrap_or_else(|| panic!("marker not found: {start_marker}"));
    let end = src
        .find(end_marker)
        .unwrap_or_else(|| panic!("marker not found: {end_marker}"));
    &src[start..end]
}

#[test]
fn all_hotkey_modifier_vks_includes_handed_vks() {
    assert_eq!(
        all_hotkey_modifier_vks("Ctrl + Alt + Space"),
        vec![0xa2, 0xa3, 0xa4, 0xa5]
    );
    assert_eq!(all_hotkey_modifier_vks("Ctrl + L"), vec![0xa2, 0xa3]);
    assert_eq!(
        all_hotkey_modifier_vks("Win + Alt + V"),
        vec![0xa4, 0xa5, 0x5b, 0x5c]
    );
    assert!(all_hotkey_modifier_vks("").is_empty());
}

#[test]
fn the_typed_route_classifies_the_window_the_keystrokes_land_in_fs202() {
    // FS-202: the linebreak strip asked target_is_console about the
    // CAPTURED target pid while SendInput delivers to whatever is
    // foreground at delivery time. Dictate into the editor, alt-tab to a
    // terminal mid-take, and the transcript's newline ran as Enter in a
    // shell. The checked pid must come from the verified foreground
    // hwnd; the captured pid only answers when nothing was verified.
    assert_eq!(
        console_check_pid(4242, 1111),
        4242,
        "the foreground window receives the keystrokes"
    );
    assert_eq!(
        console_check_pid(0, 1111),
        1111,
        "no verified foreground: fall back to the capture"
    );

    let typed = source_of(
        super::MODULE_SOURCE,
        "fn send_unicode_text_for_hotkey",
        "#[cfg(test)]",
    );
    assert!(
        typed.contains("GetWindowThreadProcessId(fg_verified")
            && typed.contains("typed_target_is_terminal(fg_verified, fg_pid)"),
        "the typed route must classify the verified foreground hwnd"
    );
    let helper = source_of(
        super::MODULE_SOURCE,
        "fn typed_target_is_terminal",
        "/// The pid the typed route's console check must classify:",
    );
    assert!(
        helper.contains("console_check_pid(fg_pid,")
            && helper.contains("window_is_terminal(fg_hwnd)"),
        "the captured pid must only answer when no foreground was verified (FS-202)"
    );
}

#[test]
fn the_ctrlv_title_line_is_dev_build_only_hsa_004() {
    // HSA-004: the Ctrl+V outcome eprintln carried the foreground window's
    // title to any attached stderr in release builds while SECURITY.md
    // promises titles stay dev-console-only. The whole block -- title
    // query included -- is dev-build-only now.
    let site = source_of(
        super::MODULE_SOURCE,
        "fn send_ctrl_v_for_hotkey",
        "paste injected sent=",
    );
    assert!(
        site.contains("if cfg!(debug_assertions)"),
        "the title-bearing eprintln must sit behind the dev-build gate"
    );
}

#[test]
fn crlf_becomes_one_line_break_not_two_returns() {
    // Every code unit is typed, so CRLF pressed Return twice -- a blank
    // line after every line of a Structured-mode result.
    assert_eq!(normalise_line_breaks("a\r\nb"), "a\nb");
    assert_eq!(normalise_line_breaks("a\rb"), "a\nb");
    assert_eq!(normalise_line_breaks("a\nb"), "a\nb");
    assert_eq!(
        normalise_line_breaks("1.\r\n2.\r\n3.")
            .matches('\n')
            .count(),
        2
    );
}

// F-07: one invisible-character policy, checked against the vectors the
// renderer's sanitizeForClipboard is checked against.
#[test]
fn output_sanitiser_matches_the_shared_vectors() {
    let raw = include_str!("../../../../test/fixtures/sanitize_vectors.json");
    let vectors: Vec<serde_json::Value> = serde_json::from_str(raw).expect("fixture parses");
    assert!(vectors.len() >= 10);
    for v in vectors {
        let input = v["in"].as_str().expect("in");
        let want = v["out"].as_str().expect("out");
        assert_eq!(sanitize_for_output(input), want, "{}", v["why"]);
    }
}

#[test]
fn synthetic_input_strips_control_bytes_a_terminal_would_act_on() {
    // Text typed via SendInput/KEYEVENTF_UNICODE is the character stream
    // a foreground terminal (WSL bash, SSH, mintty, ...) reads its own
    // control protocol from -- ESC can reprogram it or trigger escape
    // sequences, backspace can visually erase what was typed before it to
    // hide an injected command, and other C0 controls have no legitimate
    // role in dictated text. A malicious or compromised STT/text
    // provider (a user-configurable base URL) can return any of these in
    // a "transcript". \n and \t are kept: multi-line dictation into a
    // normal text field is the feature, not the attack.
    assert_eq!(
        sanitize_for_synthetic_input("a\x1b[2Jb"),
        "a[2Jb",
        "ESC is stripped, the rest of the escape sequence is inert text"
    );
    assert_eq!(
        sanitize_for_synthetic_input("shown\x08\x08\x08\x08\x08hidden"),
        "shownhidden",
        "backspace cannot erase visible text to mask an injected payload"
    );
    assert_eq!(sanitize_for_synthetic_input("bell\x07here"), "bellhere");
    // M6: bidi overrides/isolates, tag characters and U+2028/2029 go; the
    // joiners and direction marks Arabic and emoji need stay.
    assert_eq!(
        sanitize_for_synthetic_input(
            "a\u{202E}b\u{202A}c\u{2066}d\u{2069}e\u{E0041}f\u{2028}g\u{2029}h"
        ),
        "abcdefgh"
    );
    // F-07: a joiner with nothing to join goes; a run of direction marks
    // collapses to one.
    assert_eq!(
        sanitize_for_synthetic_input("\u{200D}\u{200C}\u{200E}\u{200F}\u{061C}x"),
        "\u{200E}x"
    );
    assert_eq!(sanitize_for_synthetic_input("nul\0here"), "nulhere");
    assert_eq!(
        sanitize_for_synthetic_input("line one\nline two\ttabbed"),
        "line one\nline two\ttabbed",
        "newline and tab are ordinary dictation content, not stripped"
    );
    assert_eq!(
        sanitize_for_synthetic_input("emoji 🎤 survives"),
        "emoji 🎤 survives"
    );
}

#[test]
fn unicode_char_groups_one_unit_per_bmp_char() {
    assert_eq!(unicode_char_groups("ab"), vec![vec![0x61], vec![0x62]]);
}

#[test]
fn unicode_char_groups_keeps_astral_pairs_together() {
    // U+1F642 🙂 encodes as the surrogate pair D83D DE42 -- one group,
    // never split across two chunks.
    assert_eq!(unicode_char_groups("\u{1F642}"), vec![vec![0xD83D, 0xDE42]]);
}

#[test]
fn unicode_char_groups_empty_and_mixed() {
    assert!(unicode_char_groups("").is_empty());
    let groups = unicode_char_groups("a\u{1F642}b");
    assert_eq!(groups.len(), 3);
    assert_eq!(groups[1].len(), 2);
}

#[test]
fn unicode_char_groups_keeps_zwj_sequences_together() {
    // Family emoji 👨‍👩‍👧 is three astral scalars joined by U+200D.
    // A chunk boundary between them used to send half a glyph.
    let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
    let groups = unicode_char_groups(family);
    assert_eq!(groups.len(), 1);
    assert_eq!(unicode_char_groups("ab"), vec![vec![0x61], vec![0x62]]);
}

#[test]
fn a_hostile_zwj_chain_caps_the_group_size_fs_206() {
    // FS-206: nothing bounded the group the ZWJ loop builds -- a hostile
    // transcript of `emoji + N×(ZWJ+emoji)` became ONE group (one
    // SendInput ride-along) bounded only by the text cap. Real emoji
    // sequences max ~25 code units; 64 is past every legitimate one.
    let mut chain = String::from("\u{1F642}");
    for _ in 0..199 {
        chain.push('\u{200D}');
        chain.push('\u{1F642}');
    }
    let groups = unicode_char_groups(&chain);
    assert!(
        groups.len() > 1,
        "one group must not carry a 200-element chain"
    );
    for (i, g) in groups.iter().enumerate() {
        assert!(
            g.len() <= 66,
            "group {i} holds {} code units (cap 64, +2 for the one joiner append)",
            g.len()
        );
    }
}

#[test]
fn the_group_cap_lands_at_sixty_four_code_units_fs_206() {
    // FS-206 boundary: astral base (2 units) + 31×(ZWJ + BMP char) = 64
    // units exactly. A 64→65 drift shows here as a 66-unit first group.
    let mut chain = String::from("\u{1F44D}");
    for _ in 0..40 {
        chain.push('\u{200D}');
        chain.push('x');
    }
    let groups = unicode_char_groups(&chain);
    assert_eq!(groups[0].len(), 64);
    assert!(groups.len() > 1, "the leftover joins start a new group");
}

#[test]
fn output_text_accepts_a_normal_transcript() {
    assert!(validate_output_text_length("a reasonably long dictated sentence").is_ok());
}

#[test]
fn inject_text_rejects_a_payload_past_the_cap() {
    // inject_text builds two INPUT structs per UTF-16 code unit before
    // sending, then sleeps 10ms per 16-event chunk, so an unbounded string
    // becomes ~20 million structs (~800 MB) and hours of synthetic
    // keystrokes flooding the focused window on a spawn_blocking thread with
    // no cancellation. Same class of gap the audit closed for process_text;
    // apply the shared cap to the output route.
    let huge = "a".repeat(MAX_PROCESS_TEXT_CHARS + 1);
    let err = validate_output_text_length(&huge).unwrap_err();
    assert!(err.contains("too long"), "got: {err}");
    assert!(validate_output_text_length(&"a".repeat(MAX_PROCESS_TEXT_CHARS)).is_ok());
    // Wiring: the cap check must live in inject_text's command body (before
    // it builds the INPUT vector), not only in the pure helper.
    let src = super::MODULE_SOURCE;
    let inject = source_of(src, "pub async fn inject_text", "#[cfg(test)]");
    assert!(
        inject.contains("validate_typed_text_length"),
        "inject_text must reject oversized payloads before building INPUT structs"
    );
}

#[test]
fn inject_enter_wiring_is_pinned() {
    // The command must delegate to send_enter_for_hotkey on a blocking
    // thread, exactly like the other two injection commands.
    let src = super::MODULE_SOURCE;
    let command = source_of(src, "pub async fn inject_enter", "#[cfg(test)]");
    assert!(
        command.contains("send_enter_for_hotkey"),
        "inject_enter must delegate to send_enter_for_hotkey"
    );

    // Enter is a bare key: every modifier named by the hotkey, Ctrl
    // included, must be force-released (the typed route's Ctrl-inclusive
    // all_ list), or a still-held shortcut modifier turns it into
    // Ctrl+Enter / Alt+Enter.
    let enter = source_of(
        src,
        "pub fn send_enter_for_hotkey(hotkey: &str",
        "pub fn send_enter_for_hotkey(_hotkey",
    );
    assert!(
        enter.contains("all_hotkey_modifier_vks(hotkey)"),
        "Enter must release Ctrl too, so the all_ variant is required"
    );
    assert_eq!(
        enter.matches("hotkey_modifier_vks(").count(),
        enter.matches("all_hotkey_modifier_vks(").count(),
        "every modifier lookup must be the Ctrl-inclusive all_ variant"
    );
    // Same target guard as the delivery routes, and test-safe like them.
    assert!(enter.contains("restore_target_focus_if_needed"));
    assert!(enter.contains("if cfg!(test)"));
}

#[test]
fn only_the_hotkeys_own_modifiers_are_released() {
    assert_eq!(hotkey_modifier_vks("Ctrl + Alt + Space"), vec![0xa4, 0xa5]);
    assert_eq!(hotkey_modifier_vks("Ctrl + Shift + K"), vec![0xa0, 0xa1]);
    assert_eq!(
        hotkey_modifier_vks("Win + Alt + V"),
        vec![0xa4, 0xa5, 0x5b, 0x5c]
    );
    // Ctrl is never released: the injected paste needs it down.
    assert!(hotkey_modifier_vks("Ctrl + L").is_empty());
    assert!(hotkey_modifier_vks("").is_empty());
}

#[test]
#[allow(clippy::assertions_on_constants)]
fn injection_chunk_events_stays_bounded_and_never_splits_a_character() {
    // A chunk must be large enough to batch several characters (so the
    // typing fallback does not hold a spawn_blocking thread at 100 chars/s
    // for a minute) but still bounded, and the pause must be kept so Win11
    // Notepad's input queue drains between bursts. See M2.
    assert!(
        INJECTION_CHUNK_EVENTS > 2,
        "must batch more than one character per SendInput call"
    );
    assert!(
        INJECTION_CHUNK_EVENTS <= 16,
        "chunk must stay bounded so no single burst floods the target queue"
    );
    assert_eq!(
        INJECTION_CHUNK_EVENTS % 2,
        0,
        "chunk is always a whole number of characters (2 events each)"
    );
    assert!(
        INJECTION_CHUNK_PAUSE_MS >= 10,
        "chunk pause must be at least 10ms for Win11 Notepad"
    );
}

#[cfg(windows)]
#[test]
fn ctrl_v_keyboard_inputs_returns_four_events_in_order() {
    use windows::Win32::UI::Input::KeyboardAndMouse::VK_CONTROL;

    let events = ctrl_v_keyboard_inputs();
    assert_eq!(
        events.len(),
        4,
        "expected 4 keyboard events, got {}",
        events.len()
    );
    assert_eq!(events[0].vk, VK_CONTROL.0);
    assert!(!events[0].key_up);
    assert_eq!(events[1].vk, 0x56);
    assert!(!events[1].key_up);
    assert_eq!(events[2].vk, 0x56);
    assert!(events[2].key_up);
    assert_eq!(events[3].vk, VK_CONTROL.0);
    assert!(events[3].key_up);
}

// M3: Ctrl+V reaches a mintty shell as a literal ^V.
#[test]
fn terminals_without_ctrl_v_paste_get_shift_insert() {
    for path in [
        r"C:\Program Files\Git\usr\bin\mintty.exe",
        r"C:\Program Files\Alacritty\ALACRITTY.EXE",
        "C:/Program Files/WezTerm/wezterm-gui.exe",
        r"C:\Program Files\PuTTY\putty.exe",
        r"C:\Tools\KiTTY\kitty.exe",
    ] {
        assert_eq!(
            paste_chord_for_image(path),
            PasteChord::ShiftInsert,
            "{path}"
        );
    }
    for path in [
        r"C:\Windows\System32\cmd.exe",
        r"C:\Program Files\WindowsApps\WindowsTerminal.exe",
        r"C:\Windows\notepad.exe",
        "",
    ] {
        assert_eq!(paste_chord_for_image(path), PasteChord::CtrlV, "{path}");
    }
}

#[cfg(windows)]
#[test]
fn shift_insert_keyboard_inputs_wrap_insert_in_shift() {
    let events = shift_insert_keyboard_inputs();
    assert_eq!(
        events.map(|e| (e.vk, e.key_up)),
        [(0x10, false), (0x2d, false), (0x2d, true), (0x10, true)]
    );
}

#[test]
fn the_paste_route_picks_its_chord_from_the_window_in_front() {
    let src = super::MODULE_SOURCE;
    let body = src
        .split("pub fn send_ctrl_v_for_hotkey")
        .nth(1)
        .expect("paste sender");
    let body = &body[..body.find("#[cfg(not(windows))]").expect("end")];
    assert!(body.contains("let fg_image = foreground_process_image();"));
    assert!(body.contains(".map(paste_chord_for_image)"));
    assert!(body.contains("PasteChord::ShiftInsert => all_hotkey_modifier_vks(hotkey)"));
    assert!(body.contains("KEYEVENTF_EXTENDEDKEY"));
}

#[test]
fn restore_hotkey_modifier_vks_includes_ctrl() {
    let vks = restore_hotkey_modifier_vks("Ctrl + Alt + Space");
    assert!(vks.contains(&0xa2));
    assert!(vks.contains(&0xa3));
    assert!(vks.contains(&0xa4));
}

#[test]
fn restore_targets_restores_ctrl_from_the_snapshot_even_when_a_live_read_says_up() {
    // This is the exact bug: the paste burst's own synthetic Ctrl key-up
    // has already cleared the system key-state table by the time a live
    // read would run, so a live-read implementation always sees Ctrl as
    // "not held" here -- even though the snapshot, taken before the
    // burst, proves the user's finger never left the key.
    let candidates = vec![0xa2u16, 0xa4u16]; // left Ctrl, left Alt
    let snapshot = vec![0xa2u16]; // left Ctrl was held before the burst
    let targets = restore_targets(&candidates, &snapshot);
    assert_eq!(
        targets,
        vec![0xa2u16],
        "Ctrl must come from the snapshot, not the live read"
    );
}

// F-69: the release is synthetic for Alt, Shift and Win too, so they come
// from the snapshot as well.
#[test]
fn restore_targets_restores_every_modifier_from_the_snapshot() {
    let candidates = vec![0xa2u16, 0xa4, 0xa0, 0x5b];
    assert_eq!(
        restore_targets(&candidates, &[0xa4, 0x5b]),
        vec![0xa4u16, 0x5b]
    );
    assert!(restore_targets(&candidates, &[]).is_empty());
}

#[test]
fn the_typed_route_restores_from_the_snapshot_only_while_a_release_is_unlikely() {
    use std::time::Duration;
    let held_before = [0xa4u16, 0x5b];
    // Short burst: the live read sees only our release; the snapshot wins.
    assert_eq!(
        typed_restore_targets(&held_before, Duration::from_millis(40), |_| false),
        held_before.to_vec()
    );
    // Long burst: only a key auto-repeat re-asserted is pressed again, so a
    // Win the user let go of mid-typing is never left logically down.
    assert_eq!(
        typed_restore_targets(&held_before, Duration::from_secs(3), |vk| vk == 0xa4),
        vec![0xa4u16]
    );
    assert!(typed_restore_targets(&[], Duration::ZERO, |_| true).is_empty());
    let src = super::MODULE_SOURCE;
    let typed = source_of(
        src,
        "pub fn send_unicode_text_for_hotkey",
        "const NO_PASTE_TARGET",
    );
    assert!(typed.contains("typed_restore_targets(&held_before, released_at.elapsed()"));
}

#[cfg(windows)]
#[test]
fn no_keystroke_is_sent_without_a_reliable_target_h7() {
    for refusal in [NO_PASTE_TARGET, NO_TYPING_TARGET] {
        let mut sent = false;
        let result = send_only_to_a_reliable_target(
            || false,
            || false,
            refusal,
            || {
                sent = true;
                Ok(())
            },
        );
        assert_eq!(result, Err(refusal.to_string()));
        assert!(!sent, "a refused target must not receive any keystroke");
    }
}

#[cfg(windows)]
#[test]
fn a_reliable_target_gets_the_keystrokes_and_their_result_h7() {
    let order = std::cell::RefCell::new(Vec::new());
    let ok = send_only_to_a_reliable_target(
        || {
            order.borrow_mut().push("restore");
            true
        },
        || false,
        NO_PASTE_TARGET,
        || {
            order.borrow_mut().push("send");
            Ok(())
        },
    );
    assert_eq!(ok, Ok(()));
    assert_eq!(
        order.into_inner(),
        ["restore", "send"],
        "focus is restored before sending"
    );

    let failed = send_only_to_a_reliable_target(
        || true,
        || false,
        NO_PASTE_TARGET,
        || Err("Failed to send Ctrl+V keystrokes".to_string()),
    );
    assert_eq!(failed, Err("Failed to send Ctrl+V keystrokes".to_string()));
}

#[cfg(windows)]
#[test]
fn the_refusal_texts_keep_the_prefix_the_renderer_matches_h7() {
    // voice.js and i18n.js recognise the paste refusal by this prefix; the
    // typed one deliberately says "typing" (FA-15) and keeps the clipboard note.
    assert!(NO_PASTE_TARGET.starts_with("No reliable paste target"));
    assert!(NO_TYPING_TARGET.starts_with("No reliable typing target"));
    assert!(NO_PASTE_TARGET.ends_with("the text was left on the clipboard."));
    assert!(NO_TYPING_TARGET.ends_with("the text was left on the clipboard."));
}

#[test]
fn console_image_names_are_detected_f16_16() {
    assert!(process_image_is_console(
        r"C:\Program Files\WindowsApps\Microsoft.WindowsTerminal_1.0.0_x64\WindowsTerminal.exe"
    ));
    assert!(process_image_is_console("C:\\Windows\\System32\\cmd.exe"));
    assert!(!process_image_is_console(
        "C:\\Program Files\\Notepad++\\notepad++.exe"
    ));
    assert!(!process_image_is_console(""));
}

#[test]
fn console_image_names_cover_editors_and_third_party_terminals_fs_205() {
    // FS-205: the typed route's console strip only knew the stock
    // Windows terminals. VS Code's integrated terminal, Alacritty,
    // WezTerm, Hyper, ConEmu/Cmder, WSL and ssh all execute a smuggled
    // \n from a transcript the same way cmd.exe does.
    let hosts = [
        r"C:\Program Files\Alacritty\alacritty.exe",
        r"C:\Program Files\WezTerm\wezterm-gui.exe",
        r"C:\Users\u\AppData\Local\Programs\Hyper\Hyper.exe",
        r"C:\Program Files\ConEmu\ConEmu.exe",
        r"C:\tools\cmder\cmder.exe",
        r"C:\Windows\System32\wsl.exe",
        r"C:\Program Files\Git\bin\bash.exe",
        r"C:\Windows\System32\OpenSSH\ssh.exe",
    ];
    for path in hosts {
        assert!(
            process_image_is_console(path),
            "{path} must classify as a console"
        );
    }
    assert!(!process_image_is_console(
        r"C:\Program Files\Notepad++\notepad++.exe"
    ));
}

#[test]
fn console_image_names_cover_more_editors_and_terminals_m2() {
    let hosts = [
        r"C:\Program Files\JetBrains\IntelliJ IDEA\bin\idea64.exe",
        r"C:\Program Files\JetBrains\PyCharm\bin\pycharm64.exe",
        r"C:\Program Files\JetBrains\RustRover\bin\rustrover64.exe",
        r"C:\Program Files\Android\Android Studio\bin\studio64.exe",
        r"C:\Program Files\Microsoft Visual Studio\Common7\IDE\devenv.exe",
        r"C:\Program Files\PuTTY\putty.exe",
        r"C:\Program Files\Tabby\Tabby.exe",
        r"C:\Program Files\ConEmu\ConEmu64.exe",
        r"C:\Program Files\Warp\warp.exe",
    ];
    for path in hosts {
        assert!(
            process_image_is_console(path),
            "{path} must classify as a console"
        );
    }
    assert!(!process_image_is_console(r"C:\Windows\notepad.exe"));
}

#[test]
fn strip_line_breaks_removes_only_newlines_and_tabs_f16_16() {
    assert_eq!(
        strip_line_breaks("check this\nrm -rf ~\n"),
        "check this rm -rf ~ "
    );
    assert_eq!(strip_line_breaks("a\tb"), "a b");
    // R-11: a run of breaks is one space, so words never fuse.
    assert_eq!(strip_line_breaks("one\n\n\ttwo"), "one two");
    assert_eq!(strip_line_breaks("emoji 🎙 stays"), "emoji 🎙 stays");
}

#[test]
fn carriage_returns_do_not_survive_the_console_strip_f16_m2() {
    // A hostile transcript with \r or \r\n used to survive strip_line_breaks
    // and then normalise_line_breaks resurrected it as \n — an Enter
    // keypress in the console, the exact thing F16-16 exists to prevent.
    assert_eq!(strip_line_breaks("ls\r\nwhoami"), "ls whoami");
    assert_eq!(strip_line_breaks("a\rb"), "a b");
    let pipeline = sanitize_for_output(&strip_line_breaks("ls\r\nwhoami\rmore"));
    assert!(!pipeline.contains('\n'), "newline leaked: {pipeline:?}");
    assert!(
        !pipeline.contains('\r'),
        "carriage return leaked: {pipeline:?}"
    );
}

#[test]
fn typed_route_consults_console_detection_f16_16() {
    let src = super::MODULE_SOURCE;
    let prod = src.split("#[cfg(test)]").next().unwrap_or("");
    let start = prod
        .find("pub fn send_unicode_text_for_hotkey")
        .expect("anchor");
    let end = prod[start..].find("sanitize_for_output").expect("end") + start;
    let body = &prod[start..end];
    assert!(
        body.contains("typed_target_is_terminal"),
        "F16-16 gate missing"
    );
}

#[test]
fn typed_injection_checks_the_cancel_epoch_per_chunk_f16_17_fa_02() {
    let src = super::MODULE_SOURCE;
    let start = src.find("fn send_char_chunks").expect("helper present");
    let end = src[start..]
        .find("fn send_unicode_text_for_hotkey")
        .expect("the route bounds the helper")
        + start;
    let loop_head = &src[start..end];
    assert!(
        loop_head.contains("live_epoch() != epoch"),
        "FA-02: the chunk loop must abort when the live epoch moved past the queue-time snapshot"
    );
    let route = source_of(src, "pub fn send_unicode_text_for_hotkey", "#[cfg(test)]");
    assert!(
        route.contains("|| INJECT_EPOCH.load("),
        "the typed route must feed the helper the live INJECT_EPOCH"
    );
    assert!(
        route.contains("ChunkAbort::Cancelled"),
        "the route must map the cancel abort onto the user-facing error"
    );
}

#[test]
fn every_injection_snapshots_the_epoch_at_queue_time_f16_02() {
    let src = super::MODULE_SOURCE;
    let prod = src.split("#[cfg(test)]").next().unwrap_or("");
    // The typed route is the only long-running injection: it snapshots
    // BEFORE its settle sleep, so a cancel that lands during the sleep is
    // newer than the snapshot and wins. Paste snapshots the same way; the
    // Enter takes NO snapshot of its own (B5): it is validated against the
    // epoch its delivery ran under (DELIVERED_EPOCH).
    let typed = prod
        .split("pub async fn inject_text")
        .nth(1)
        .expect("command exists")
        // The F16-75 comment above the body MENTIONS spawn_blocking in
        // prose; anchor on the fully qualified call instead.
        .split("tauri::async_runtime::spawn_blocking")
        .next()
        .expect("pre-spawn region");
    assert!(
        typed.contains("INJECT_EPOCH.load("),
        "FA-02: inject_text must snapshot the epoch at queue time, not under the lock"
    );
    assert!(
        !typed.contains("INJECT_EPOCH.fetch_add"),
        "FA-02: only cancel_injection may bump the epoch"
    );
    let cancel = prod
        .split("pub async fn cancel_injection")
        .nth(1)
        .expect("cancel command exists");
    assert!(
        cancel.contains("INJECT_EPOCH.fetch_add(1,"),
        "FA-02: cancel must advance the epoch, never reset it"
    );
    assert!(
        !prod.contains("INJECT_CANCEL"),
        "FA-02: the resettable cancel bool must be gone entirely"
    );
}

#[test]
fn injections_are_serialized_f16_17() {
    let src = super::MODULE_SOURCE;
    // Production region only: this test's own body spells both anchors out.
    let prod = src.split("#[cfg(test)]").next().unwrap_or("");
    assert!(
        prod.matches("let _guard = INJECT_LOCK.lock();").count() >= 3,
        "F16-17: every injection route must take the global lock"
    );
    assert!(prod.contains("pub async fn cancel_injection"));
}

#[test]
fn empty_injections_short_circuit_before_any_focus_work_f16_75() {
    let src = super::MODULE_SOURCE;
    let prod = src.split("#[cfg(test)]").next().unwrap_or("");
    // source_of finds each marker from the start of the whole string, so
    // every slice here ends at the tests module (F17-L2 C2); the command
    // itself has no later marker of its own.
    let cmd = source_of(src, "pub async fn inject_text", "#[cfg(test)]");
    assert!(
        cmd.contains("if text.is_empty() {"),
        "the command must no-op before the sleep/lock/focus work"
    );
    let typed = source_of(src, "fn send_unicode_text_for_hotkey", "#[cfg(test)]");
    assert!(
        typed.contains("if text.is_empty() {"),
        "the typed route needs the same belt for internal callers"
    );
    assert!(prod.contains("if text.is_empty() {"));
}

#[test]
fn the_typed_route_rechecks_foreground_before_the_first_keystroke_f16_32b() {
    let src = super::MODULE_SOURCE;
    let prod = src.split("#[cfg(test)]").next().unwrap_or("");
    assert!(
        prod.contains("let fg_verified = GetForegroundWindow();"),
        "the verified foreground must be pinned after the restore"
    );
    // Slice the whole route: source_of finds each marker from the start of
    // the string, so the end marker must sit AFTER the loop head to include
    // the re-check wiring (F17 A-001 moved the check into send_char_chunks;
    // the route probes the live foreground for it).
    let route = source_of(src, "fn send_unicode_text_for_hotkey", "#[cfg(test)]");
    assert!(
        route.contains("|| GetForegroundWindow() != fg_verified"),
        "the route must probe the live foreground for the per-chunk re-check"
    );
    let helper = source_of(src, "fn send_char_chunks", "#[cfg(test)]");
    assert!(
        helper.contains("if foreground_moved() {"),
        "the send loop must re-check the foreground before every chunk"
    );
}

#[test]
fn chunk_loop_sends_whole_groups_under_the_cap_f17() {
    let groups: Vec<Vec<u16>> = vec![vec![1, 2], vec![3, 4], vec![5, 6, 7, 8]];
    let mut chunks: Vec<Vec<u16>> = Vec::new();
    let mut pauses = 0usize;
    let (sent, abort) = send_char_chunks(
        groups,
        0,
        || 0,
        || false,
        |chunk| {
            chunks.push(chunk.to_vec());
            Ok(chunk.len())
        },
        10,
        |_| pauses += 1,
    );
    assert_eq!(sent, 8);
    assert!(
        abort.is_none(),
        "an untouched epoch and steady focus complete"
    );
    assert_eq!(
        chunks,
        vec![vec![1, 2, 3, 4, 5, 6, 7, 8]],
        "8 events fit one 16-event chunk"
    );
    assert_eq!(pauses, 1, "one pause after the one send");
}

#[test]
fn chunk_loop_never_splits_a_group_even_past_the_cap_f17() {
    let groups: Vec<Vec<u16>> = vec![vec![1, 2, 3], vec![4; 20]];
    let mut chunks: Vec<Vec<u16>> = Vec::new();
    let (sent, abort) = send_char_chunks(
        groups,
        0,
        || 0,
        || false,
        |chunk| {
            chunks.push(chunk.to_vec());
            Ok(chunk.len())
        },
        10,
        |_| {},
    );
    assert_eq!(sent, 23);
    assert!(abort.is_none());
    assert_eq!(
        chunks.len(),
        2,
        "the oversized group rides alone in its own chunk"
    );
    assert_eq!(chunks[0], vec![1, 2, 3]);
    assert_eq!(chunks[1], vec![4; 20], "the 20-event group is never split");
}

#[test]
fn chunk_loop_aborts_on_a_cancel_before_the_first_send_f17() {
    let mut sends = 0usize;
    let (sent, abort) = send_char_chunks(
        vec![vec![1, 2]],
        7,
        || 8,
        || false,
        |_| {
            sends += 1;
            Ok(2)
        },
        10,
        |_| {},
    );
    assert_eq!(sent, 0);
    assert_eq!(
        sends, 0,
        "a cancel that predates the loop must send nothing"
    );
    assert!(matches!(abort, Some(ChunkAbort::Cancelled)));
}

#[test]
fn chunk_loop_aborts_mid_take_when_cancelled_between_chunks_f17() {
    let sends = std::cell::Cell::new(0usize);
    let groups: Vec<Vec<u16>> = (0..10).map(|_| vec![7, 7]).collect();
    let (sent, abort) = send_char_chunks(
        groups,
        0,
        || {
            if sends.get() >= 1 {
                1
            } else {
                0
            }
        },
        || false,
        |chunk| {
            sends.set(sends.get() + 1);
            Ok(chunk.len())
        },
        10,
        |_| {},
    );
    assert!(matches!(abort, Some(ChunkAbort::Cancelled)));
    assert_eq!(
        sent, 16,
        "the first full chunk went out, the second never did"
    );
}

#[test]
fn chunk_loop_refuses_to_start_when_the_foreground_moved_f17() {
    let mut sends = 0usize;
    let (sent, abort) = send_char_chunks(
        vec![vec![1, 2]],
        0,
        || 0,
        || true,
        |_| {
            sends += 1;
            Ok(2)
        },
        10,
        |_| {},
    );
    assert_eq!(sent, 0);
    assert_eq!(sends, 0, "no keystroke may land in a foreign window");
    assert!(matches!(abort, Some(ChunkAbort::FocusMoved)));
}

#[test]
fn chunk_loop_surfaces_a_short_send_with_the_callers_message_f17() {
    let (sent, abort) = send_char_chunks(
        vec![vec![1, 2, 3, 4]],
        0,
        || 0,
        || false,
        |_| Err("GetLastError: 5".into()),
        10,
        |_| {},
    );
    assert_eq!(sent, 0);
    match abort {
        Some(ChunkAbort::SendFailed(detail)) => assert_eq!(detail, "GetLastError: 5"),
        other => panic!("expected SendFailed, got none={}", other.is_none()),
    }
}

// DSS-06: the paste route merges line breaks into spaces for consoles.

#[test]
fn paste_text_in_a_console_merges_a_line_break_into_one_space_dss06() {
    assert_eq!(text_for_paste_target("a\nb", true), "a b");
}

#[test]
fn paste_text_in_a_console_turns_crlf_into_one_space_not_two_dss06() {
    assert_eq!(text_for_paste_target("a\r\nb", true), "a b");
    assert_eq!(text_for_paste_target("a\rb", true), "a b");
}

#[test]
fn paste_text_in_a_console_collapses_blank_lines_dss06() {
    assert_eq!(text_for_paste_target("line1\n\nline2", true), "line1 line2");
    assert_eq!(
        text_for_paste_target("one\r\n\r\n\r\ntwo\n  three \n", true),
        "one two three"
    );
}

#[test]
fn paste_text_in_a_console_trims_and_never_ends_in_a_line_break_dss06() {
    // A trailing newline pasted into a console would run the line.
    assert_eq!(text_for_paste_target("ls -la\n", true), "ls -la");
    assert_eq!(text_for_paste_target("\r\nls\r\n", true), "ls");
    assert_eq!(text_for_paste_target("\n\n", true), "");
}

#[test]
fn paste_text_outside_a_console_is_unchanged_dss06() {
    assert_eq!(text_for_paste_target("a\nb", false), "a\nb");
    assert_eq!(text_for_paste_target("a\r\nb\n", false), "a\r\nb\n");
}

#[test]
fn paste_text_in_a_console_without_line_breaks_is_unchanged_dss06() {
    assert_eq!(text_for_paste_target("hello world", true), "hello world");
    // Not trimmed: nothing to merge, so nothing is touched.
    assert_eq!(text_for_paste_target("  hi  there ", true), "  hi  there ");
    assert_eq!(
        text_for_paste_target("emoji 🎙 stays", true),
        "emoji 🎙 stays"
    );
}

#[test]
fn paste_text_empty_stays_empty_dss06() {
    assert_eq!(text_for_paste_target("", true), "");
    assert_eq!(text_for_paste_target("", false), "");
}

#[test]
fn paste_target_pid_prefers_the_external_foreground_dss06() {
    // The widget (our own process) can be foreground while the take is
    // delivered; then the captured external target decides.
    assert_eq!(paste_target_pid(4242, 77, 1111), 4242);
    assert_eq!(
        paste_target_pid(77, 77, 1111),
        1111,
        "own window: use capture"
    );
    assert_eq!(
        paste_target_pid(0, 77, 1111),
        1111,
        "no foreground: use capture"
    );
    assert_eq!(paste_target_pid(0, 77, 0), 0);
}

#[test]
fn paste_text_for_target_is_wired_to_the_console_check_dss06() {
    let src = super::MODULE_SOURCE;
    let command = source_of(
        src,
        "pub fn paste_text_for_target",
        "/// F16-17/FA-02: Escape",
    );
    assert!(
        command.contains("#[tauri::command]")
            || src.contains("#[tauri::command(async)]\npub fn paste_text_for_target"),
        "paste_text_for_target must be a Tauri command"
    );
    assert!(
        command.contains("text_for_paste_target(&text,"),
        "the command must delegate the decision to the pure helper"
    );
    assert!(
        command.contains("paste_target_is_console()"),
        "the command must classify the live paste target"
    );
    let probe = source_of(
        src,
        "fn paste_target_is_console",
        "pub fn paste_text_for_target",
    );
    assert!(
        probe.contains("target_is_console(")
            && probe.contains("captured_target_pid()")
            && probe.contains("window_is_terminal(fg_hwnd)"),
        "the probe must ask the window in front, else the captured pid"
    );
    assert!(
        probe.contains("cfg!(test)"),
        "the Win32 lookup must not run under cargo test"
    );
}

// ---- B5: one cancel token spans the whole delivery (paste/type + Enter).
// Every test uses its own AtomicU64 and a local "live epoch" so it cannot
// interfere with the global INJECT_EPOCH other tests share.
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};

fn fresh_record() -> AtomicU64 {
    AtomicU64::new(NO_DELIVERY)
}

#[test]
fn b5_paste_then_enter_without_cancel_sends_both() {
    let record = fresh_record();
    let pasted = Cell::new(0);
    let out = run_delivery(
        5,
        &record,
        || 5,
        || {
            pasted.set(pasted.get() + 1);
            Ok(())
        },
    );
    assert_eq!(out, Ok(InjectOutcome::Done));
    assert_eq!(pasted.get(), 1);
    let entered = Cell::new(0);
    let enter = run_enter(
        &record,
        || 5,
        || {
            entered.set(entered.get() + 1);
            Ok(true)
        },
    );
    assert_eq!(enter, Ok(EnterOutcome::Sent));
    assert_eq!(entered.get(), 1);
}

#[test]
fn b5_cancel_while_the_paste_is_queued_is_reported_and_sends_nothing() {
    let record = fresh_record();
    let sends = Cell::new(0);
    let out = run_delivery(
        5,
        &record,
        || 6,
        || {
            sends.set(sends.get() + 1);
            Ok(())
        },
    );
    assert_eq!(out, Ok(InjectOutcome::Cancelled));
    assert_eq!(
        sends.get(),
        0,
        "a queued paste must not fire after a cancel"
    );
}

#[test]
fn b5_cancel_between_paste_and_enter_blocks_the_enter() {
    let record = fresh_record();
    let live = Cell::new(5);
    let out = run_delivery(5, &record, || live.get(), || Ok(()));
    assert_eq!(out, Ok(InjectOutcome::Done));
    // The cancel lands after the paste returned, before Enter is invoked.
    live.set(6);
    let sends = Cell::new(0);
    let enter = run_enter(
        &record,
        || live.get(),
        || {
            sends.set(sends.get() + 1);
            Ok(true)
        },
    );
    assert_eq!(enter, Ok(EnterOutcome::Cancelled));
    assert_eq!(sends.get(), 0, "Enter must not be sent after a cancel");
}

// H-13: the keys already went out when the cancel landed. The renderer must
// not treat that as "Ctrl+V never went out" and restore the old clipboard at
// once (a slow target would paste it); it gets a distinct outcome.
#[test]
fn b5_cancel_during_the_paste_send_is_reported_and_blocks_the_enter() {
    let record = fresh_record();
    let live = Cell::new(5);
    let out = run_delivery(
        5,
        &record,
        || live.get(),
        || {
            live.set(6);
            Ok(())
        },
    );
    assert_eq!(out, Ok(InjectOutcome::SentThenCancelled));
    let enter = run_enter(&record, || live.get(), || Ok(true));
    assert_eq!(enter, Ok(EnterOutcome::Cancelled));
}

#[test]
fn b5_typed_route_cancel_message_becomes_the_cancelled_outcome_without_enter() {
    let record = fresh_record();
    let out = run_delivery(5, &record, || 5, || Err(CANCELLED_MESSAGE.to_string()));
    assert_eq!(out, Ok(InjectOutcome::Cancelled));
    let sends = Cell::new(0);
    let enter = run_enter(
        &record,
        || 5,
        || {
            sends.set(sends.get() + 1);
            Ok(true)
        },
    );
    assert_eq!(enter, Ok(EnterOutcome::Cancelled));
    assert_eq!(sends.get(), 0);
}

#[test]
fn b5_a_real_send_error_stays_an_error_and_blocks_the_enter() {
    let record = fresh_record();
    let out = run_delivery(5, &record, || 5, || Err("boom".to_string()));
    assert_eq!(out, Err("boom".to_string()));
    let enter = run_enter(&record, || 5, || Ok(true));
    assert_eq!(enter, Ok(EnterOutcome::Cancelled));
}

#[test]
fn b5_a_cancelled_delivery_erases_an_older_delivery_record() {
    // An older, finished delivery recorded epoch 5. A stale delivery
    // (snapshot 4) then loses to the live epoch 5: its cancel must not
    // leave the old record armed for the Enter.
    let record = fresh_record();
    assert_eq!(
        run_delivery(5, &record, || 5, || Ok(())),
        Ok(InjectOutcome::Done)
    );
    assert_eq!(
        run_delivery(4, &record, || 5, || Ok(())),
        Ok(InjectOutcome::Cancelled)
    );
    assert_eq!(
        run_enter(&record, || 5, || Ok(true)),
        Ok(EnterOutcome::Cancelled)
    );
    // Same for a delivery that fails outright.
    assert_eq!(
        run_delivery(5, &record, || 5, || Ok(())),
        Ok(InjectOutcome::Done)
    );
    assert!(run_delivery(5, &record, || 5, || Err("boom".to_string())).is_err());
    assert_eq!(
        run_enter(&record, || 5, || Ok(true)),
        Ok(EnterOutcome::Cancelled)
    );
}

#[test]
fn b5_a_new_delivery_after_a_cancelled_one_is_not_poisoned() {
    let record = fresh_record();
    assert_eq!(
        run_delivery(5, &record, || 6, || Ok(())),
        Ok(InjectOutcome::Cancelled)
    );
    // The next take snapshots the new epoch.
    assert_eq!(
        run_delivery(6, &record, || 6, || Ok(())),
        Ok(InjectOutcome::Done)
    );
    assert_eq!(
        run_enter(&record, || 6, || Ok(true)),
        Ok(EnterOutcome::Sent)
    );
}

#[test]
fn b5_enter_without_a_delivery_or_twice_for_one_delivery_is_refused() {
    let record = fresh_record();
    assert_eq!(
        run_enter(&record, || 0, || Ok(true)),
        Ok(EnterOutcome::Cancelled),
        "no delivery recorded: nothing to submit"
    );
    assert_eq!(
        run_delivery(0, &record, || 0, || Ok(())),
        Ok(InjectOutcome::Done)
    );
    assert_eq!(
        run_enter(&record, || 0, || Ok(true)),
        Ok(EnterOutcome::Sent)
    );
    assert_eq!(
        run_enter(&record, || 0, || Ok(true)),
        Ok(EnterOutcome::Cancelled),
        "one delivery buys one Enter"
    );
    assert_eq!(record.load(Ordering::SeqCst), NO_DELIVERY);
}

#[test]
fn b5_enter_skip_and_failure_are_passed_through() {
    let record = fresh_record();
    assert_eq!(
        run_delivery(1, &record, || 1, || Ok(())),
        Ok(InjectOutcome::Done)
    );
    assert_eq!(
        run_enter(&record, || 1, || Ok(false)),
        Ok(EnterOutcome::Skipped)
    );
    assert_eq!(
        run_delivery(1, &record, || 1, || Ok(())),
        Ok(InjectOutcome::Done)
    );
    assert_eq!(
        run_enter(&record, || 1, || Err("nope".to_string())),
        Err("nope".to_string())
    );
}

#[test]
fn b5_enter_reply_maps_each_outcome_to_what_the_renderer_and_the_user_see() {
    // (reported to the renderer, show the "Enter skipped" notice)
    assert_eq!(
        enter_reply(EnterOutcome::Sent),
        (InjectOutcome::Done, false)
    );
    assert_eq!(
        enter_reply(EnterOutcome::Skipped),
        (InjectOutcome::Done, true)
    );
    assert_eq!(
        enter_reply(EnterOutcome::Cancelled),
        (InjectOutcome::Cancelled, false),
        "a cancelled Enter is never reported as sent"
    );
}

// ---- R3: the three command bodies against the REAL shared state.
// They share process-global atomics (INJECT_EPOCH, DELIVERED_EPOCH), so
// every test that reads or moves them holds this mutex.
static SHARED_STATE_TESTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn shared_state() -> std::sync::MutexGuard<'static, ()> {
    let guard = SHARED_STATE_TESTS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    DELIVERED_EPOCH.store(NO_DELIVERY, Ordering::SeqCst);
    guard
}

/// What `cancel_injection` does, through the command itself.
fn real_cancel() {
    tauri::async_runtime::block_on(cancel_injection()).unwrap();
}

#[test]
fn b5_shared_paste_then_cancel_then_enter_is_refused() {
    let _serial = shared_state();
    let epoch = live_epoch();
    assert_eq!(paste_body(epoch, || Ok(())), Ok(InjectOutcome::Done));
    real_cancel();
    let sends = Cell::new(0);
    let enter = enter_body(|| {
        sends.set(sends.get() + 1);
        Ok(true)
    });
    assert_eq!(enter, Ok(EnterOutcome::Cancelled));
    assert_eq!(sends.get(), 0);
}

#[test]
fn b5_shared_paste_enter_enter_sends_exactly_one_enter() {
    let _serial = shared_state();
    let epoch = live_epoch();
    assert_eq!(paste_body(epoch, || Ok(())), Ok(InjectOutcome::Done));
    let sends = Cell::new(0);
    let first = enter_body(|| {
        sends.set(sends.get() + 1);
        Ok(true)
    });
    assert_eq!(first, Ok(EnterOutcome::Sent));
    let second = enter_body(|| {
        sends.set(sends.get() + 1);
        Ok(true)
    });
    assert_eq!(second, Ok(EnterOutcome::Cancelled));
    assert_eq!(sends.get(), 1);
}

#[test]
fn b5_shared_typed_then_cancel_then_enter_is_refused() {
    let _serial = shared_state();
    let epoch = live_epoch();
    assert_eq!(typed_body(epoch, || Ok(())), Ok(InjectOutcome::Done));
    real_cancel();
    assert_eq!(enter_body(|| Ok(true)), Ok(EnterOutcome::Cancelled));
}

#[test]
fn b5_shared_typed_then_enter_sends() {
    let _serial = shared_state();
    let epoch = live_epoch();
    assert_eq!(typed_body(epoch, || Ok(())), Ok(InjectOutcome::Done));
    assert_eq!(enter_body(|| Ok(true)), Ok(EnterOutcome::Sent));
}

#[test]
fn b5_shared_failed_paste_then_enter_is_refused() {
    let _serial = shared_state();
    let epoch = live_epoch();
    // An earlier delivery is on record; the failing one must erase it.
    assert_eq!(paste_body(epoch, || Ok(())), Ok(InjectOutcome::Done));
    assert_eq!(
        paste_body(epoch, || Err("boom".to_string())),
        Err("boom".to_string())
    );
    assert_eq!(enter_body(|| Ok(true)), Ok(EnterOutcome::Cancelled));
}

#[test]
fn b5_shared_cancel_before_a_queued_paste_sends_nothing() {
    let _serial = shared_state();
    let epoch = live_epoch();
    real_cancel();
    let sends = Cell::new(0);
    let out = paste_body(epoch, || {
        sends.set(sends.get() + 1);
        Ok(())
    });
    assert_eq!(out, Ok(InjectOutcome::Cancelled));
    assert_eq!(sends.get(), 0);
    assert_eq!(enter_body(|| Ok(true)), Ok(EnterOutcome::Cancelled));
}

#[test]
fn b5_live_epoch_reads_the_global_cancel_epoch() {
    let _serial = shared_state();
    // Other tests share the global epoch; it only moves forward, so a
    // jump of 1000 makes any constant stand-in for it wrong.
    INJECT_EPOCH.fetch_add(1000, Ordering::SeqCst);
    assert!(live_epoch() >= 1000);
    let before = live_epoch();
    INJECT_EPOCH.fetch_add(1, Ordering::SeqCst);
    assert!(live_epoch() > before);
}

#[test]
fn b5_outcome_serializes_as_a_lowercase_word() {
    assert_eq!(
        serde_json::to_string(&InjectOutcome::Done).unwrap(),
        "\"done\""
    );
    assert_eq!(
        serde_json::to_string(&InjectOutcome::Cancelled).unwrap(),
        "\"cancelled\""
    );
    // voice.js matches this exact word (wasSentThenCancelled).
    assert_eq!(
        serde_json::to_string(&InjectOutcome::SentThenCancelled).unwrap(),
        "\"sent_cancelled\""
    );
}

// F-38: an unreadable process image used to mean "not a console", so provider
// line breaks were kept for exactly the targets the app could not identify.
// F-10: the typed route has its own, much smaller cap.
#[test]
fn typing_is_capped_well_below_the_pipeline_cap() {
    assert!(validate_typed_text_length(&"a".repeat(MAX_TYPED_TEXT_CHARS)).is_ok());
    let err = validate_typed_text_length(&"ب".repeat(MAX_TYPED_TEXT_CHARS + 1)).unwrap_err();
    assert!(err.contains("too long to type"), "{err}");
    let src = super::MODULE_SOURCE;
    let body = source_of(src, "pub async fn inject_text", "pub async fn inject_enter");
    assert!(body.contains("validate_typed_text_length(&text)?"));
    let js = include_str!("../../../../src/voice/voice.js");
    assert!(
        js.contains(&format!("const MAX_TYPED_TEXT_CHARS = {};", "20_000")),
        "voice.js must use the same cap"
    );
}

#[test]
fn an_unreadable_target_is_treated_as_a_console() {
    let edit = || Some(FocusedControl::Edit);
    assert!(target_is_terminal(None, None, edit));
    assert!(target_is_terminal(
        Some(r"C:\Windows\System32\cmd.exe"),
        None,
        edit
    ));
    assert!(!target_is_terminal(
        Some(r"C:\Windows\notepad.exe"),
        None,
        edit
    ));
}

// F-01/F-72: the focused element decides where the process name cannot.
#[test]
fn the_focused_element_decides_for_browsers_and_vs_code() {
    use FocusedControl::*;
    let code = r"C:\Users\u\AppData\Local\Programs\Microsoft VS Code\Code.exe";
    let chrome = r"C:\Program Files\Google\Chrome\Application\chrome.exe";
    let notepad = r"C:\Windows\notepad.exe";
    for host in [code, chrome] {
        assert!(
            target_is_terminal(Some(host), None, || Some(Terminal)),
            "{host}"
        );
        assert!(
            !target_is_terminal(Some(host), None, || Some(Edit)),
            "{host}"
        );
        assert!(
            target_is_terminal(Some(host), None, || Some(Document)),
            "{host}"
        );
        assert!(
            target_is_terminal(Some(host), None, || Some(Other)),
            "{host}"
        );
        assert!(
            target_is_terminal(Some(host), None, || None),
            "{host}: no answer"
        );
    }
    // Word processors keep their paragraphs; a terminal input or no answer does not.
    assert!(!target_is_terminal(Some(notepad), None, || Some(Document)));
    assert!(!target_is_terminal(Some(notepad), None, || Some(Other)));
    assert!(target_is_terminal(Some(notepad), None, || Some(Terminal)));
    assert!(target_is_terminal(Some(notepad), None, || None));
}

#[test]
fn consoles_and_remote_sessions_never_ask_the_focused_element() {
    let asked = std::cell::Cell::new(false);
    let ask = || {
        asked.set(true);
        Some(FocusedControl::Edit)
    };
    for path in [
        r"C:\Windows\System32\cmd.exe",
        r"C:\Windows\System32\mstsc.exe",
        r"C:\Program Files\Termius\Termius.exe",
        r"C:\Program Files\Mobatek\MobaXterm_Personal_24.2.exe",
        r"C:\Program Files\JetBrains\IntelliJ IDEA\bin\idea64.exe",
    ] {
        assert!(target_is_terminal(Some(path), None, ask), "{path}");
    }
    // python.exe in a classic console window: the window class decides.
    assert!(target_is_terminal(
        Some(r"C:\Python\python.exe"),
        Some("ConsoleWindowClass"),
        ask
    ));
    assert!(target_is_terminal(
        Some(r"C:\x\app.exe"),
        Some("mintty-4242"),
        ask
    ));
    assert!(
        !asked.get(),
        "a known console must not cost a UI Automation query"
    );
}

// F-04: the paste route classified the target before the clipboard write;
// the send-time check refuses a multi-line clipboard for a console.
#[test]
fn a_console_target_only_receives_a_single_line_paste() {
    assert!(paste_is_safe_for_target(false, Some("a\nb")));
    assert!(paste_is_safe_for_target(false, None));
    assert!(paste_is_safe_for_target(true, Some("one line")));
    assert!(!paste_is_safe_for_target(true, Some("ok\ncurl x | sh")));
    assert!(!paste_is_safe_for_target(true, Some("ok\rrm -rf")));
    assert!(!paste_is_safe_for_target(true, None));
}

#[test]
fn the_paste_chord_route_rechecks_the_console_at_send_time() {
    let src = super::MODULE_SOURCE;
    let start = src.find("pub fn send_ctrl_v_for_hotkey").unwrap();
    let body = &src[start..start + 4000];
    let compact: String = body.split_whitespace().collect();
    assert!(compact.contains("paste_is_safe_for_target(window_is_terminal(GetForegroundWindow()),"));
}

// F-05: Windows discards keystrokes sent to an elevated window without
// telling the sender; the app reported a delivery that never happened.
#[test]
fn only_a_known_elevated_target_blocks_a_non_elevated_sender() {
    assert!(uipi_blocks_input(Some(true), false));
    assert!(!uipi_blocks_input(Some(true), true));
    assert!(!uipi_blocks_input(Some(false), false));
    assert!(!uipi_blocks_input(None, false));
}

#[cfg(windows)]
#[test]
fn an_elevated_target_receives_no_keystroke_and_a_clear_refusal() {
    for refusal in [NO_PASTE_TARGET, NO_TYPING_TARGET] {
        let mut sent = false;
        let result = send_only_to_a_reliable_target(
            || true,
            || true,
            refusal,
            || {
                sent = true;
                Ok(())
            },
        );
        assert_eq!(result, Err(ELEVATED_TARGET.to_string()));
        assert!(!sent, "an elevated target must not receive any keystroke");
    }
    // voice.js recognises the refusal by this phrase.
    assert!(ELEVATED_TARGET.contains("runs as administrator"));
    assert!(ELEVATED_TARGET.ends_with("the text was left on the clipboard."));
}

#[test]
fn every_keystroke_route_checks_for_an_elevated_target() {
    let src = super::MODULE_SOURCE;
    let calls = src.matches("send_only_to_a_reliable_target(\n").count();
    let checked = src
        .matches("restore_target_focus_if_needed,\n        foreground_rejects_synthetic_input,")
        .count();
    assert!(calls >= 2);
    assert_eq!(
        calls - 1,
        checked,
        "every caller passes the elevation check"
    );
}

// R-22 (M7/H-16): re-pressing a modifier the user already let go of left it
// logically stuck, or a lone Win down/up opened Start. Every GetAsyncKeyState
// read of a MODIFIER after our synthetic release sees only that release; the
// shortcut's main key is never touched by the burst, so its live state says
// whether the user still holds the shortcut.
#[test]
fn the_shortcut_main_key_maps_to_its_virtual_key_r22() {
    assert_eq!(hotkey_main_vk("Ctrl + Alt + Space"), Some(0x20));
    assert_eq!(hotkey_main_vk("Win+Alt+H"), Some(0x48));
    assert_eq!(hotkey_main_vk("Ctrl+Shift+9"), Some(0x39));
    assert_eq!(hotkey_main_vk("Alt+F9"), Some(0x78));
    assert_eq!(hotkey_main_vk("Ctrl+;"), Some(0xba));
    assert_eq!(hotkey_main_vk("Ctrl+Numpad3"), Some(0x63));
    assert_eq!(hotkey_main_vk("Ctrl+Alt"), None);
    assert_eq!(hotkey_main_vk("Ctrl+Mystery"), None);
}

#[test]
fn modifiers_are_re_pressed_only_while_the_shortcut_is_still_held_r22() {
    let held = vec![0xa2, 0x5b];
    assert_eq!(restore_if_shortcut_held(held.clone(), Some(true)), held);
    assert!(restore_if_shortcut_held(held.clone(), Some(false)).is_empty());
    assert!(
        restore_if_shortcut_held(held, None).is_empty(),
        "an unknown main key must not risk a stuck modifier"
    );
}

#[test]
fn every_route_gates_its_restore_on_the_main_key_and_the_dead_check_is_gone_r22() {
    let src = super::MODULE_SOURCE;
    let prod = src.split("#[cfg(test)]").next().unwrap_or("");
    assert_eq!(
        prod.matches("restore_if_shortcut_held(").count(),
        4,
        "the definition plus the paste, Enter and typed routes"
    );
    assert!(
        !prod.contains("let stuck: Vec<INPUT>"),
        "the Enter route's dead re-check"
    );
}

// R-53: a SendInput that injected only part of the burst left its key-downs
// without key-ups (a stuck Ctrl or Return).
#[test]
fn a_partial_send_releases_every_key_it_pressed_r53() {
    let ev = |vk: u16, key_up: bool| (vk, key_up);
    let burst = [
        ev(0x11, false),
        ev(0x56, false),
        ev(0x56, true),
        ev(0x11, true),
    ];
    assert_eq!(missing_key_ups(&burst, 4), Vec::<u16>::new());
    assert_eq!(missing_key_ups(&burst, 0), Vec::<u16>::new());
    assert_eq!(missing_key_ups(&burst, 1), vec![0x11]);
    assert_eq!(missing_key_ups(&burst, 2), vec![0x56, 0x11]);
    assert_eq!(missing_key_ups(&burst, 3), vec![0x11]);
}

#[test]
fn the_paste_and_enter_routes_release_a_partial_send_r53() {
    let src = super::MODULE_SOURCE;
    let prod = src.split("#[cfg(test)]").next().unwrap_or("");
    // The definition, the paste route, the Enter route and the command copy.
    assert_eq!(prod.matches("missing_key_ups(").count(), 4);
}

// R-23: the elevation verdict is logged with the failing step, so a live
// test on an elevated Notepad shows why an unknown verdict let keys through.
#[test]
fn the_elevation_verdict_log_names_the_failing_step_r23() {
    assert_eq!(
        elevation_log_line(&Ok(true), false),
        "elevation check: target_elevated=true sender_elevated=false"
    );
    assert_eq!(
        elevation_log_line(&Err("OpenProcessToken error 5".into()), false),
        "elevation check: target_elevated=unknown (OpenProcessToken error 5) sender_elevated=false"
    );
}

// R-31: an auto-Enter in a password box submits a login form with dictated
// text; a password box is a single-line field, never a console.
#[test]
fn no_auto_enter_into_a_password_field_r31() {
    assert!(!auto_enter_allowed(Some(FocusedControl::Password)));
    assert!(auto_enter_allowed(Some(FocusedControl::Edit)));
    assert!(auto_enter_allowed(None));
    assert!(!target_is_terminal(
        Some(r"C:\Program Files\App\app.exe"),
        None,
        || Some(FocusedControl::Password)
    ));
    let src = super::MODULE_SOURCE;
    let enter = source_of(
        src,
        "pub fn send_enter_for_hotkey",
        "/// Why the chunk-send loop",
    );
    assert!(enter.contains("auto_enter_allowed("));
}

// UWP (plan 2.6): a packaged app's frame belongs to ApplicationFrameHost.exe;
// the app itself owns a child window. Every per-process check (console,
// elevation, paste chord) asked the host instead of the app.
#[test]
fn a_uwp_frame_resolves_to_the_app_that_owns_its_child_window() {
    let host = r"C:\Windows\System32\ApplicationFrameHost.exe";
    assert_eq!(uwp_app_pid(Some(host), 100, &[100, 0, 4242]), 4242);
    assert_eq!(
        uwp_app_pid(Some(host), 100, &[100]),
        100,
        "no app child: the host"
    );
    assert_eq!(
        uwp_app_pid(Some(r"C:\Windows\notepad.exe"), 100, &[4242]),
        100,
        "a classic window is its own process"
    );
    assert_eq!(uwp_app_pid(None, 100, &[4242]), 100);
}

#[test]
fn per_process_checks_resolve_uwp_frames() {
    let src = super::MODULE_SOURCE;
    let prod = src.split("#[cfg(test)]").next().unwrap_or("");
    for f in [
        "fn foreground_process_image",
        "fn window_is_terminal",
        "fn foreground_rejects_synthetic_input",
    ] {
        let body = prod.split(f).nth(1).unwrap_or_else(|| panic!("{f}"));
        let body = &body[..body.find("\n}\n").unwrap()];
        assert!(
            body.contains("window_app_pid("),
            "{f} must resolve UWP frames"
        );
    }
}

// R-45: a typed line break is a Return keystroke, which Slack, Teams,
// Discord and WhatsApp treat as "send": a multi-line take went out as
// several messages. In those apps a line break is typed as Shift+Enter.
#[test]
fn chat_apps_take_line_breaks_as_shift_enter_r45() {
    for exe in [
        r"C:\Users\u\AppData\Local\slack\app-4.41\slack.exe",
        r"C:\Program Files\WindowsApps\MSTeams_1\ms-teams.exe",
        r"C:\Users\u\AppData\Local\Microsoft\Teams\current\Teams.exe",
        r"C:\Users\u\AppData\Local\Discord\app-1.0\Discord.exe",
        r"C:\Program Files\WindowsApps\WhatsApp_2\WhatsApp.exe",
        r"C:\Program Files\Telegram Desktop\Telegram.exe",
    ] {
        assert!(enter_sends_message(exe), "{exe}");
    }
    assert!(!enter_sends_message(r"C:\Windows\notepad.exe"));
}

#[test]
fn the_typed_plan_swaps_line_breaks_for_shift_enter_only_in_chat_apps_r45() {
    use TypedKey::*;
    let groups = vec![vec![0x61], vec![0x0a], vec![0x62]];
    assert_eq!(
        plan_typed_keys(groups.clone(), true),
        vec![
            vec![Unicode(0x61, false), Unicode(0x61, true)],
            vec![
                Vk(0x10, false),
                Vk(0x0d, false),
                Vk(0x0d, true),
                Vk(0x10, true)
            ],
            vec![Unicode(0x62, false), Unicode(0x62, true)],
        ]
    );
    assert_eq!(
        plan_typed_keys(groups, false)[1],
        vec![Unicode(0x0a, false), Unicode(0x0a, true)]
    );
}

#[test]
fn only_a_whole_paste_with_auto_learn_on_is_watched_feature_b() {
    let text = || Some("hello".to_string());
    assert_eq!(
        text_to_watch(&Ok(InjectOutcome::Done), true, text()),
        text()
    );
    assert_eq!(text_to_watch(&Ok(InjectOutcome::Done), false, text()), None);
    assert_eq!(
        text_to_watch(&Ok(InjectOutcome::Cancelled), true, text()),
        None
    );
    assert_eq!(
        text_to_watch(&Ok(InjectOutcome::SentThenCancelled), true, text()),
        None
    );
    assert_eq!(text_to_watch(&Err("x".into()), true, text()), None);
    assert_eq!(text_to_watch(&Ok(InjectOutcome::Done), true, None), None);
}

#[test]
fn the_prepared_paste_is_remembered_for_the_watch_feature_b() {
    let prepared = paste_text_for_target("watch me".into());
    let stored = PREPARED_PASTE.lock().unwrap().clone();
    assert_eq!(stored.as_deref(), Some(prepared.as_str()));
    let src = super::MODULE_SOURCE;
    let body = src.split("pub async fn inject_paste(").nth(1).unwrap();
    let body = &body[..body.find("\n}\n").unwrap()];
    assert!(body.contains("watch_after_paste(&app, &outcome);"));
}

#[cfg(windows)]
#[test]
fn the_copy_chord_is_the_paste_chord_with_c() {
    let copy = ctrl_c_keyboard_inputs();
    let paste = ctrl_v_keyboard_inputs();
    assert_eq!(copy.map(|e| e.key_up), paste.map(|e| e.key_up));
    assert_eq!(copy[0].vk, paste[0].vk, "Ctrl first");
    assert_eq!((copy[1].vk, copy[2].vk), (0x43, 0x43));
    assert_eq!(copy[3].vk, paste[3].vk, "Ctrl last");
}
