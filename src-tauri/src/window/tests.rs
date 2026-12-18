#[test]
fn the_control_panel_never_exceeds_the_work_area_l3() {
    use super::{fit_to_work_area, MAIN_MIN_SIZE};
    // 1080p at 125%: 1536x824 of work area.
    assert_eq!(
        fit_to_work_area((1180.0, 900.0), MAIN_MIN_SIZE, (1536.0, 824.0)),
        ((1180.0, 824.0), (800.0, 700.0))
    );
    // 1080p at 150%: 1280x680. The minimum has to shrink too.
    assert_eq!(
        fit_to_work_area((1180.0, 900.0), MAIN_MIN_SIZE, (1280.0, 680.0)),
        ((1180.0, 680.0), (800.0, 680.0))
    );
    // A screen that is large enough changes nothing.
    assert_eq!(
        fit_to_work_area((1180.0, 900.0), MAIN_MIN_SIZE, (2560.0, 1400.0)),
        ((1180.0, 900.0), (800.0, 700.0))
    );
    // An unknown work area (0) is not a limit.
    assert_eq!(
        fit_to_work_area((1180.0, 900.0), MAIN_MIN_SIZE, (0.0, 0.0)).0,
        (1180.0, 900.0)
    );
    // The constant mirrors tauri.conf.json.
    let conf: serde_json::Value =
        serde_json::from_slice(include_bytes!("../../tauri.conf.json")).unwrap();
    let main = &conf["app"]["windows"][0];
    assert_eq!(main["label"], "main");
    assert_eq!(main["minWidth"].as_f64(), Some(MAIN_MIN_SIZE.0));
    assert_eq!(main["minHeight"].as_f64(), Some(MAIN_MIN_SIZE.1));
}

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
fn a_missing_run_value_is_not_an_autostart_failure() {
    // Turning autostart off when the Run value is already gone surfaced as
    // "The system cannot find the file specified. (os error 2)".
    assert!(is_missing_value_error(
        "The system cannot find the file specified. (os error 2)"
    ));
    assert!(is_missing_value_error("cannot find the value"));
    assert!(!is_missing_value_error("Access is denied. (os error 5)"));
    assert!(!is_missing_value_error(""));
}

#[test]
fn emit_to_widget_emits_once_and_never_in_a_loop() {
    // The guarantee is NOT that emit_to scopes delivery -- it does not for
    // JS listeners, which register EventTarget::Any and short-circuit the
    // target filter. The guarantee is that each menu action produces
    // exactly ONE emit. A loop here would double-deliver to every
    // listening webview, which is exactly how the duplicate-recents bug
    // was produced in voice::emit_transcription_completed.
    let src = include_str!("mod.rs");
    let helper = source_of(src, "fn emit_to_widget", "pub fn show_menu_at");
    assert_eq!(
        helper.matches("emit_to(").count(),
        1,
        "exactly one emit per menu action"
    );
    assert!(
        !helper.contains("for "),
        "no loop: N iterations would deliver N times to every listener"
    );
    assert!(
        !helper.contains(".emit("),
        "the app-wide WebviewWindow::emit is not used here"
    );
}

#[test]
fn menu_reset_is_performed_in_rust_before_the_webview_event() {
    // A hung widget webview used to make the ONE documented recovery for
    // a lost widget do nothing (the reset lived entirely in JS). Rust now
    // clears the stored position, shows the window, moves it to the
    // default spot and syncs the z-band itself; the emitted event is only
    // a repaint hint for a live webview.
    let src = include_str!("mod.rs");
    let reset = source_of(
        src,
        "pub fn menu_reset_widget_position",
        "fn emit_to_widget",
    );
    assert!(reset.contains("widgetX\": -1.0"));
    assert!(reset.contains("win.show()"));
    assert!(
        // R-35: the size is the idle puck unless a take is live.
        reset.contains(
            "set_widget_bounds(app.clone(), Some(50.0), Some(50.0), width, height, None)"
        )
    );
    assert!(reset.contains("sync_widget_z_order"));
    assert!(reset.contains("widget-reset-pos"));
    // The config write must happen BEFORE the move: moving first would
    // let a crashed save strand the window at the default with the stale
    // stored position still on disk.
    let save_idx = reset.find("core.config.save").expect("persists the reset");
    let move_idx = reset.find("set_widget_bounds").expect("moves the window");
    assert!(save_idx < move_idx);
}

#[test]
fn menu_reset_widget_position_runs_off_the_main_thread() {
    // The body writes the config (write + fsync) before moving the window.
    // Tauri v2 runs a plain sync command on the main thread, which is the
    // F4-01 stall this command was missed by (F5-09).
    let src = include_str!("mod.rs");
    let at = src
        .find("pub fn menu_reset_widget_position")
        .expect("fn exists");
    let last_attr = src[..at].rfind("#[tauri::command").expect("attr");
    assert!(
        src[last_attr..].starts_with("#[tauri::command(async)]"),
        "menu_reset fsyncs config; must not run on the UI thread"
    );
}

#[test]
fn exit_app_flushes_off_the_main_thread() {
    // exit_app ends in config save_to_disk's sync_all() — a blocking disk
    // fsync. As a sync command it ran on the MAIN thread and a slow disk
    // (or AV scan) froze the UI at quit. The flush must park in
    // spawn_blocking; app.exit fires only after the position is saved.
    let src = include_str!("mod.rs");
    let at = src.find("pub async fn exit_app").expect("fn exists");
    let last_attr = src[..at].rfind("#[tauri::command").expect("attr");
    assert!(
        src[last_attr..].starts_with("#[tauri::command(async)]"),
        "exit_app fsyncs config; must not run on the UI thread"
    );
    let body_end = src[at..]
        .find("#[tauri::command")
        .map(|i| i + at)
        .or_else(|| src[at..].find("#[cfg(test)]").map(|i| i + at))
        .expect("bounded");
    let body = &src[at..body_end];
    assert!(
        body.contains("spawn_blocking"),
        "the widget-position flush (which fsyncs) must run in spawn_blocking"
    );
}

// R-52: now_millis read the wall clock, so a clock change (manual, NTP,
// DST on a misconfigured box) made an old focus capture look fresh or a
// fresh one stale. It now counts from a monotonic origin; 0 stays "never".
#[test]
fn the_capture_clock_is_monotonic_and_never_zero_r52() {
    let origin = std::time::Instant::now();
    assert_eq!(monotonic_millis(origin, origin), 1);
    let later = origin + std::time::Duration::from_millis(2500);
    assert_eq!(monotonic_millis(origin, later), 2501);
    // An Instant before the origin (cannot happen, but must not wrap).
    assert_eq!(monotonic_millis(later, origin), 1);
    let a = now_millis();
    let b = now_millis();
    assert!(a >= 1 && b >= a);
}

// R-33: these commands do registry writes, UIA queries or process spawns.
// A plain sync command runs on the MAIN thread and froze the UI for that long.
#[test]
fn blocking_commands_run_off_the_main_thread_r33() {
    for (src, name) in [
        (include_str!("mod.rs"), "pub fn set_autostart"),
        (
            include_str!("inject/deliver.rs"),
            "pub fn paste_text_for_target",
        ),
        (
            include_str!("../config/commands.rs"),
            "pub fn open_data_dir",
        ),
        (
            include_str!("../config/commands.rs"),
            "pub fn open_key_page",
        ),
        (
            include_str!("../config/commands.rs"),
            "pub fn open_releases_page",
        ),
    ] {
        let at = src.find(name).unwrap_or_else(|| panic!("{name} exists"));
        let last_attr = src[..at].rfind("#[tauri::command").expect("attr");
        assert!(
            src[last_attr..].starts_with("#[tauri::command(async)]"),
            "{name} must not run on the UI thread"
        );
    }
}

#[test]
fn the_interface_size_is_a_clamped_page_zoom_r18() {
    assert_eq!(main_zoom_factor(1.5), 1.5);
    assert_eq!(main_zoom_factor(50.0), 2.0);
    assert_eq!(main_zoom_factor(0.1), 0.8);
    assert_eq!(main_zoom_factor(f64::NAN), 1.0);
    let config = include_str!("../config/commands.rs");
    assert_eq!(
        config
            .matches("crate::window::apply_main_zoom(&app,")
            .count(),
        2,
        "update_config and reset_config both apply the saved size"
    );
    assert!(include_str!("../main.rs").contains("window::apply_main_zoom(app.handle(),"));
}
