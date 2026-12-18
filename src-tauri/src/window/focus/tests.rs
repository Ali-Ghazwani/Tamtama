use super::*;

#[test]
fn is_capture_fresh_accepts_within_the_window_and_rejects_after_it() {
    assert!(is_capture_fresh(1_000, 1_000, 120_000), "just captured");
    assert!(
        is_capture_fresh(1_000, 1_000 + 120_000, 120_000),
        "exactly at the bound"
    );
    assert!(
        !is_capture_fresh(1_000, 1_000 + 120_001, 120_000),
        "one ms past the bound"
    );
}

#[test]
fn is_capture_fresh_treats_zero_as_never_captured() {
    assert!(!is_capture_fresh(0, 1_000, 120_000));
}

#[test]
fn cached_target_is_stale_once_its_title_changes() {
    // capture_active_target_window snapshots a foreground window once,
    // up to LAST_EXTERNAL_HWND_MAX_AGE_MS (120s) before
    // restore_target_focus_if_needed may reuse it. IsWindow only proves
    // *some* window still owns that handle, not that it is still
    // showing what the user was looking at -- e.g. the same browser
    // window navigated to a different page while the user briefly
    // alt-tabbed back into Tamtama. A changed title is the cheap signal
    // available for "this is probably not the page anymore".
    assert!(cached_target_still_matches("Inbox - Mail", "Inbox - Mail"));
    assert!(!cached_target_still_matches(
        "My Bank - Sign In",
        "Wire Transfer Confirmation"
    ));
    // FA-08: an empty captured title used to match ANY current title, so
    // a window whose title appeared between capture and restore (the
    // navigate-away signal) passed the check. Empty now matches only
    // empty; the pid re-check below this still catches process recycling.
    assert!(cached_target_still_matches("", ""));
    assert!(!cached_target_still_matches("", "anything"));
    assert!(cached_target_still_matches(
        "Untitled - Notepad",
        "*Untitled - Notepad"
    ));
    assert!(cached_target_still_matches(
        "● main.rs - Tamtama",
        "main.rs - Tamtama"
    ));
    assert!(cached_target_still_matches(
        "Inbox - Mail",
        "(1) Inbox - Mail"
    ));
}

#[test]
fn decide_paste_target_prefers_the_external_foreground() {
    // An external window in front is the user's target, whatever was captured.
    let snap = FocusSnapshot {
        current_fg: 0x10,
        current_fg_pid: 7,
        current_pid: 99,
        captured: 0x20,
        captured_pid: 100,
        captured_pid_now: 100,
        captured_at: 1_000,
        now: 5_000,
    };
    assert_eq!(decide_paste_target(snap, |_| true, || true), Some(0x10));
}

#[test]
fn decide_paste_target_falls_back_to_capture_when_our_window_is_foreground() {
    // The widget drew focus: defer to the last captured external window.
    let snap = FocusSnapshot {
        current_fg: 0x10,
        current_fg_pid: 99,
        current_pid: 99,
        captured: 0x20,
        captured_pid: 100,
        captured_pid_now: 100,
        captured_at: 1_000,
        now: 5_000,
    };
    assert_eq!(decide_paste_target(snap, |_| true, || true), Some(0x20));
}

#[test]
fn decide_paste_target_refuses_a_stale_capture() {
    // Past the 120s freshness window: do not paste into a window we can no
    // longer trust.
    let snap = FocusSnapshot {
        current_fg: 0x10,
        current_fg_pid: 99,
        current_pid: 99,
        captured: 0x20,
        captured_pid: 100,
        captured_pid_now: 100,
        captured_at: 1_000,
        now: 1_000 + 120_001,
    };
    assert_eq!(decide_paste_target(snap, |_| true, || true), None);
}

#[test]
fn decide_paste_target_refuses_a_gone_or_title_changed_capture() {
    // The captured window no longer exists.
    let snap = FocusSnapshot {
        current_fg: 0x10,
        current_fg_pid: 99,
        current_pid: 99,
        captured: 0x20,
        captured_pid: 100,
        captured_pid_now: 100,
        captured_at: 1_000,
        now: 5_000,
    };
    assert_eq!(decide_paste_target(snap, |_| false, || true), None);
    // Its title changed (e.g. browser navigated) -- refuse rather than paste
    // into the wrong page.
    let snap = FocusSnapshot {
        current_fg: 0x10,
        current_fg_pid: 99,
        current_pid: 99,
        captured: 0x20,
        captured_pid: 100,
        captured_pid_now: 100,
        captured_at: 1_000,
        now: 5_000,
    };
    assert_eq!(decide_paste_target(snap, |_| true, || false), None);
}

#[test]
fn decide_paste_target_uses_capture_when_no_foreground() {
    // current_fg == 0 means no foreground window: fall back to the capture.
    let snap = FocusSnapshot {
        current_fg: 0,
        current_fg_pid: 0,
        current_pid: 99,
        captured: 0x20,
        captured_pid: 100,
        captured_pid_now: 100,
        captured_at: 1_000,
        now: 5_000,
    };
    assert_eq!(decide_paste_target(snap, |_| true, || true), Some(0x20));
}

#[test]
fn decide_paste_target_returns_none_when_capture_absent() {
    let snap = FocusSnapshot {
        current_fg: 0,
        current_fg_pid: 0,
        current_pid: 99,
        captured: 0,
        captured_pid: 100,
        captured_pid_now: 100,
        captured_at: 0,
        now: 5_000,
    };
    assert_eq!(decide_paste_target(snap, |_| true, || true), None);
}

#[test]
fn is_capture_fresh_does_not_panic_if_now_is_before_the_capture() {
    // A saturating_sub, not a bare subtraction -- a clock adjustment must
    // not underflow-panic a u64 in a debug build.
    assert!(is_capture_fresh(5_000, 1_000, 120_000));
}

#[test]
fn restore_refuses_injection_when_the_target_cannot_be_raised_f16_15() {
    let src = include_str!("../focus.rs");
    // Production region only: this test's own body spells both anchors out,
    // so a whole-file `contains` would pass on the unfixed parent.
    let prod = src.split("#[cfg(test)]").next().unwrap_or("");
    assert!(
        prod.contains("if !bring_window_to_front(t, current_fg)"),
        "call-site guard missing"
    );
    assert!(
        prod.contains("fn bring_window_to_front(hwnd: isize, current_fg: isize) -> bool"),
        "bring_window_to_front must return bool"
    );
}

#[test]
fn the_paste_target_title_line_is_dev_build_only_hsa_004() {
    // HSA-004: SECURITY.md promises window titles stay dev-console-only,
    // but this eprintln was unconditional -- a parent process attached to
    // the release build's stderr read every delivery's paste-target
    // document title. The gate keeps the diagnostic for dev builds and
    // prints nothing in release.
    let src = include_str!("../focus.rs");
    // Production region only: this test's own body spells the anchor out.
    let prod = src.split("#[cfg(test)]").next().unwrap_or("");
    assert!(
        prod.contains("if cfg!(debug_assertions) && success && reached"),
        "the title-bearing eprintln must sit behind the dev-build gate"
    );
}

#[test]
fn the_captured_target_is_one_struct_under_one_lock_f16_34() {
    let src = include_str!("../focus.rs");
    // Production region only: this test's own body spells the old names
    // out, so a whole-file scan would pass on the unfixed parent.
    let prod = src.split("#[cfg(test)]").next().unwrap_or("");
    // Asserted as two tokens: rustfmt is free to wrap the static's line.
    assert!(
        prod.contains("static FOCUS_TARGET") && prod.contains("Mutex<CapturedTarget>"),
        "the four statics must be one locked struct"
    );
    for gone in [
        "static LAST_EXTERNAL_HWND:",
        "static LAST_EXTERNAL_HWND_PID",
        "static LAST_EXTERNAL_HWND_CAPTURED_AT_MS",
        "static LAST_EXTERNAL_HWND_TITLE",
    ] {
        assert!(
            !prod.contains(gone),
            "{gone} must be gone from the production region"
        );
    }
}

#[test]
fn decide_paste_target_refuses_a_recycled_hwnd_f16_33() {
    // Same hwnd value, different owning process, title still matches
    // (empty titles match): exactly the case IsWindow cannot catch. The
    // pid mismatch must refuse the fallback target.
    let snap = FocusSnapshot {
        current_fg: 0,
        current_fg_pid: 0,
        current_pid: 42,
        captured: 0x1234,
        captured_pid: 100,
        captured_pid_now: 777,
        captured_at: 1_000,
        now: 1_050,
    };
    assert_eq!(
        decide_paste_target(snap, |_| true, || true),
        None,
        "a hwnd owned by another process must not be a paste target"
    );
    // Same pid: still a target.
    let same = FocusSnapshot {
        captured_pid_now: 100,
        ..snap
    };
    assert!(decide_paste_target(same, |_| true, || true).is_some());
    // A pid query that came back 0 (half-dead window) also refuses.
    let dead = FocusSnapshot {
        captured_pid_now: 0,
        ..snap
    };
    assert_eq!(decide_paste_target(dead, |_| true, || true), None);
}

#[test]
fn the_alt_tap_is_skipped_while_the_user_physically_holds_alt_f16_35() {
    let src = include_str!("../focus.rs");
    let prod = src.split("#[cfg(test)]").next().unwrap_or("");
    assert!(
        prod.contains("let alt_is_held = GetAsyncKeyState(VK_MENU.0 as i32)"),
        "the tap must consult the live Alt state"
    );
    assert!(
        prod.contains("if !alt_is_held {"),
        "a physically held Alt must skip the synthetic tap"
    );
}

// H-01 (hostile audit 2026-10-15): the text still goes to the window in front
// (owner decision M1), but auto-Enter goes only to the window the take started
// in. A user who switched to a chat or a terminal while the take was being
// processed must not have the line sent there.
#[test]
fn auto_enter_is_allowed_only_into_the_captured_window_h01() {
    assert!(
        enter_target_is_captured(0x10, 0x10),
        "same window as the press"
    );
    assert!(
        !enter_target_is_captured(0x20, 0x10),
        "the user switched windows after the press"
    );
    assert!(
        !enter_target_is_captured(0x10, 0),
        "nothing was captured: no Enter"
    );
    assert!(!enter_target_is_captured(0, 0), "no window at all");
}

#[test]
fn auto_enter_compares_with_the_window_of_the_delivered_take_r03() {
    // Review R-03: every hotkey press re-captures the global target, so a
    // tap in window B during an earlier take's transcription made B "the
    // captured window" and Enter went into B. The take's own window wins.
    let take_a = 0x10;
    let later_press_b = 0x20;
    let expected = enter_expected_target(Some(take_a), later_press_b);
    assert!(
        !enter_target_is_captured(later_press_b, expected),
        "B is not the take's window"
    );
    assert!(enter_target_is_captured(take_a, expected), "A is");
    // Takes that disagree (joined text from two windows) report 0: no Enter.
    assert!(!enter_target_is_captured(
        take_a,
        enter_expected_target(Some(0), take_a)
    ));
    // An older renderer that sends no target falls back to the global capture.
    assert_eq!(enter_expected_target(None, later_press_b), later_press_b);
}

fn facts(class: &str) -> WindowFacts<'_> {
    WindowFacts {
        class,
        visible: true,
        cloaked: false,
        is_root: true,
    }
}

#[test]
fn shell_cloaked_hidden_and_child_windows_are_not_paste_targets_r09() {
    assert!(is_eligible_target(&facts("Notepad")));
    for shell in [
        "Progman",
        "WorkerW",
        "Shell_TrayWnd",
        "Shell_SecondaryTrayWnd",
        "#32768",
    ] {
        assert!(!is_eligible_target(&facts(shell)), "{shell}");
    }
    assert!(!is_eligible_target(&WindowFacts {
        cloaked: true,
        ..facts("ApplicationFrameWindow")
    }));
    assert!(!is_eligible_target(&WindowFacts {
        visible: false,
        ..facts("Notepad")
    }));
    assert!(!is_eligible_target(&WindowFacts {
        is_root: false,
        ..facts("Edit")
    }));
}

#[test]
fn the_panel_in_front_at_capture_clears_the_target_r09() {
    // Before: the window under the panel (often the browser) was captured
    // and received the paste.
    assert_eq!(capture_choice(true, true, true), CaptureChoice::Clear);
    // The tray menu or the widget in front: the last app the user was in.
    assert_eq!(
        capture_choice(true, false, true),
        CaptureChoice::LastExternal
    );
    assert_eq!(
        capture_choice(false, false, true),
        CaptureChoice::Foreground
    );
    // The desktop or the taskbar is no target.
    assert_eq!(capture_choice(false, false, false), CaptureChoice::Clear);
}

fn snap_with_capture(current_fg: isize, current_fg_pid: u32) -> FocusSnapshot {
    FocusSnapshot {
        current_fg,
        current_fg_pid,
        current_pid: 99,
        captured: 0x20,
        captured_pid: 100,
        captured_pid_now: 100,
        captured_at: 1_000,
        now: 5_000,
    }
}

#[test]
fn the_panel_in_front_at_delivery_gets_no_paste_r09() {
    // The panel is in front: the clipboard and a notice, never the captured
    // window behind it.
    let snap = snap_with_capture(0x30, 99);
    assert_eq!(
        decide_delivery_target(true, true, snap, |_| true, || true),
        None
    );
    // The widget or menu in front: the captured window, as before.
    assert_eq!(
        decide_delivery_target(false, true, snap, |_| true, || true),
        Some(0x20)
    );
}

#[test]
fn the_desktop_in_front_at_delivery_is_not_the_target_r09() {
    let desktop = snap_with_capture(0x40, 7);
    assert_eq!(
        decide_delivery_target(false, false, desktop, |_| true, || true),
        Some(0x20)
    );
    let no_capture = FocusSnapshot {
        captured: 0,
        ..desktop
    };
    assert_eq!(
        decide_delivery_target(false, false, no_capture, |_| true, || true),
        None
    );
    // An eligible external window in front stays the target.
    assert_eq!(
        decide_delivery_target(false, true, desktop, |_| true, || true),
        Some(0x40)
    );
}

#[test]
fn the_win32_shell_uses_the_r09_checks() {
    let src = include_str!("../focus.rs");
    let prod = src.split("#[cfg(test)]").next().unwrap_or("");
    let walk = &prod[prod.find("fn find_top_external_window").unwrap()..];
    let walk = &walk[..walk.find("\n}\n").unwrap()];
    assert!(walk.contains("window_is_eligible("));
    assert!(prod.contains("decide_delivery_target("));
    assert!(prod.contains("EVENT_SYSTEM_FOREGROUND"));
    assert!(prod.contains("WINEVENT_OUTOFCONTEXT"));
    let main = include_str!("../../main.rs");
    assert!(main.contains("window::remember_main_panel(&win);"));
    assert!(main.contains("window::spawn_foreground_tracker();"));
}
