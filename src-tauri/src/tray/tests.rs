use super::tooltip_for;

// No injectable surface here (both functions take a live AppHandle), so
// these pin the load-bearing structure the source-scan way -- the same
// precedent as the tray pins in main.rs, but local to the module.
#[test]
fn tray_pins_f16_71() {
    let src = include_str!("../tray.rs");
    let prod = src.split("#[cfg(test)]").next().unwrap_or("");
    assert!(prod.contains(".tooltip(tooltip_for(locale))"));
    assert!(
        prod.contains(".show_menu_on_left_click(false)"),
        "left-click must open the main window, not the menu"
    );
    assert!(
        prod.contains("crate::window::show_menu_at(app, position.x, position.y)"),
        "right-click must open the menu at the pointer"
    );
}

#[test]
fn the_tooltip_follows_the_ui_language() {
    assert_eq!(tooltip_for("ar"), "تمتمة — إملاء بالضغط للتحدث");
    assert_eq!(tooltip_for("en"), "Tamtama — push-to-talk dictation");
    assert_eq!(tooltip_for("fr"), tooltip_for("en"));
    assert_eq!(
        include_str!("../config/commands.rs")
            .matches("crate::tray::apply_locale(&app,")
            .count(),
        2,
        "update_config and reset_config"
    );
}
