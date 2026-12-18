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
fn widget_stays_off_the_control_panel() {
    assert!(
        !widget_should_be_topmost(true, false, true),
        "WS_EX_TOPMOST would paint the widget over Overview"
    );
    assert!(
        widget_should_be_topmost(true, false, false),
        "with the panel open but another app in front the widget must be topmost"
    );
    assert!(
        widget_should_be_topmost(false, false, false),
        "with the panel closed the widget may sit above other apps"
    );
    assert!(
        widget_should_be_topmost(true, true, false),
        "a minimized panel is not covering the desktop"
    );
}

#[test]
fn a_visible_panel_puts_the_widget_at_the_top_of_the_ordinary_band() {
    // MSDN SetWindowPos, hWndInsertAfter: HWND_NOTOPMOST "has no effect if
    // the window is already a non-topmost window". sync_widget_z_order runs
    // on every Focused and Resized event of the panel, so every call after
    // the first demotion was a documented no-op -- and activating the panel
    // raises it to the top of the non-topmost group, burying the widget
    // under the Control Panel with no way back.
    assert_eq!(
        widget_z_slot(true, false, true),
        WidgetZSlot::TopOfNormalBand,
        "the widget must be lifted back over the panel, not re-demoted"
    );
    assert_eq!(
        widget_z_slot(true, false, false),
        WidgetZSlot::TopmostBand,
        "with the panel open but another app in front the widget must stay topmost"
    );
    assert_eq!(
        widget_z_slot(false, false, false),
        WidgetZSlot::TopmostBand,
        "with the panel away the widget may sit above other apps"
    );
    assert_eq!(
        widget_z_slot(true, true, false),
        WidgetZSlot::TopmostBand,
        "a minimized panel is not covering anything"
    );
}

#[test]
fn main_cover_state_consults_foreground_window() {
    let src = include_str!("../zorder.rs");
    let func = src
        .split("fn main_cover_state<R: Runtime>")
        .nth(1)
        .expect("main_cover_state must exist");
    let body = &func[..func
        .find("fn apply_widget_topmost_band")
        .expect("function must end before apply_widget_topmost_band")];
    assert!(
            body.contains("GetForegroundWindow"),
            "main_cover_state must consult GetForegroundWindow so background panel state promotes the widget to topmost"
        );
}

#[test]
fn sync_widget_z_order_passes_the_live_foreground_state() {
    let src = include_str!("../zorder.rs");
    let body = source_of(
        src,
        "pub fn sync_widget_z_order<R: Runtime>",
        "#[cfg(test)]",
    );
    assert!(
        body.contains("widget_z_slot(visible, minimized, foreground)"),
        "sync_widget_z_order must pass the live foreground state from main_cover_state"
    );
    assert!(
        !body.contains("widget_z_slot(visible, minimized, true)")
            && !body.contains("widget_z_slot(visible, minimized, false)"),
        "sync_widget_z_order must not hard-code the foreground argument"
    );
}

#[test]
fn leaving_the_band_precedes_the_lift_back_over_the_panel() {
    // The ordering is the whole fix and it lives in an unsafe block that no
    // unit test can drive, so pin it at the source. HWND_TOP on a window
    // that is still topmost only reaches the top of the topmost band, and
    // passing the panel's own HWND as hWndInsertAfter names the window that
    // must *precede* the widget -- it pushes it behind the panel instead.
    let src = include_str!("../zorder.rs");
    let arm = src
        .split("WidgetZSlot::TopOfNormalBand => {")
        .nth(1)
        .expect("the TopOfNormalBand arm must exist");
    let body = &arm[..arm
        .find(
            "
                }",
        )
        .expect("arm must close")];
    let demote = body
        .find("HWND_NOTOPMOST")
        .expect("must leave the topmost band");
    let lift = body
        .find("HWND_TOP,")
        .expect("must lift back over the panel");
    assert!(
        demote < lift,
        "HWND_NOTOPMOST has to run before HWND_TOP, or the widget never leaves the band"
    );
}
