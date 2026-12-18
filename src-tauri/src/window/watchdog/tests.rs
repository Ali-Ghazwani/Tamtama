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

use super::should_clamp_widget;

#[test]
fn a_minimized_widget_is_never_clamped_even_at_the_parking_spot() {
    // Windows parks a minimized window at (-32000,-32000): no monitor
    // contains it, and moving it does nothing, so the old tick "rescued" it
    // and logged every 5 s forever.
    assert!(!should_clamp_widget(true, false));
    assert!(!should_clamp_widget(true, true));
}

#[test]
fn a_restored_widget_off_every_screen_is_still_clamped() {
    assert!(should_clamp_widget(false, false));
}

#[test]
fn a_widget_touching_a_screen_is_left_alone() {
    // Straddling an edge stays legal: only fully off-screen is rescued.
    assert!(!should_clamp_widget(false, true));
}

#[test]
fn the_tick_asks_the_window_whether_it_is_minimized() {
    let src = include_str!("../watchdog.rs");
    let tick = source_of(
        src,
        "pub fn widget_watchdog_tick",
        "pub fn spawn_widget_watchdog",
    );
    assert!(tick.contains("is_minimized"), "state, not coordinates");
    assert!(tick.contains("should_clamp_widget("));
    assert!(tick.contains("show_window_no_activate"));
}

#[test]
fn a_minimized_widget_never_reports_a_position_to_be_saved() {
    // The parking spot must not reach config.json through the Rust flush,
    // exit_app, or the widget's JS blur save: all three read this command.
    let src = include_str!("../geometry.rs");
    let body = source_of(src, "pub fn get_widget_position", "pub fn set_widget_size");
    assert!(body.contains("is_minimized"));
    assert!(body.contains("return Ok(None)"));
}

#[test]
fn the_right_anchor_move_skips_a_minimized_widget() {
    let src = include_str!("../geometry.rs");
    let body = source_of(
        src,
        "pub fn set_widget_bounds",
        "pub fn flush_widget_position",
    );
    assert!(body.contains("is_minimized"));
}

#[test]
fn the_no_activate_restore_is_crate_scoped_and_windows_gated() {
    let src = include_str!("../winapi.rs");
    assert!(src.contains("pub(crate) fn show_window_no_activate"));
    assert!(src.contains("SW_SHOWNOACTIVATE"));
}

#[test]
fn widget_watchdog_wiring_is_pinned() {
    // The self-heal loop. Each tick must: skip a hidden widget (a hidden widget is
    // hidden on purpose), clamp a window touching no monitor back onto
    // the nearest one THROUGH the debouncer suppression (a rescue must
    // not be persisted as if the user dragged it), and re-assert the
    // z-band so a demoted or covered puck comes back.
    let src = include_str!("../watchdog.rs");
    let tick = source_of(
        src,
        "pub fn widget_watchdog_tick",
        "pub fn spawn_widget_watchdog",
    );
    assert!(tick.contains("is_visible"), "must skip a hidden widget");
    assert!(tick.contains("rect_intersects_any_area"));
    assert!(tick.contains("clamp_window_rect_onto_nearest_area"));
    assert!(tick.contains("suppress_moves_for"));
    assert!(
        tick.contains("sync_widget_z_order(app)"),
        "every tick re-asserts the z-band"
    );

    let spawn = source_of(src, "pub fn spawn_widget_watchdog", "#[cfg(test)]");
    assert!(spawn.contains("from_secs(5)"));
    assert!(spawn.contains("widget_watchdog_tick(&app)"));
    assert!(
        spawn.contains("crate::retry_voice_hotkey_if_unbound(&app)"),
        "M11: a hotkey that was busy at boot is retried"
    );

    let main_src = include_str!("../../main.rs");
    assert!(
        main_src.contains("spawn_widget_watchdog(app.handle().clone())"),
        "setup must start the watchdog once, after the debouncer arms"
    );
}
