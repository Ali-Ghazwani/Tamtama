//! System tray management for Tamtama.

use tauri::{
    tray::{TrayIconBuilder, TrayIconEvent},
    AppHandle, Runtime,
};

/// The tray tooltip in the UI language.
pub fn tooltip_for(locale: &str) -> &'static str {
    if locale == "ar" {
        "تمتمة — إملاء بالضغط للتحدث"
    } else {
        "Tamtama — push-to-talk dictation"
    }
}

/// Follows a locale change; the tooltip is set once at startup otherwise.
pub fn apply_locale<R: Runtime>(app: &AppHandle<R>, locale: &str) {
    if let Some(tray) = app.tray_by_id("tamtama-tray") {
        if let Err(e) = tray.set_tooltip(Some(tooltip_for(locale))) {
            crate::log::warn(&format!("could not update the tray tooltip: {e}"));
        }
    }
}

pub fn setup_tray<R: Runtime>(
    app: &AppHandle<R>,
    locale: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut builder = TrayIconBuilder::with_id("tamtama-tray")
        .tooltip(tooltip_for(locale))
        .show_menu_on_left_click(false);

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    let _tray = builder
        .on_tray_icon_event(|tray, event| match event {
            TrayIconEvent::Click {
                button: tauri::tray::MouseButton::Left,
                button_state: tauri::tray::MouseButtonState::Up,
                ..
            } => {
                let app = tray.app_handle();
                show_main_window(app);
            }
            TrayIconEvent::Click {
                button: tauri::tray::MouseButton::Right,
                button_state: tauri::tray::MouseButtonState::Up,
                position,
                ..
            } => {
                let app = tray.app_handle();
                if let Err(e) = crate::window::show_menu_at(app, position.x, position.y) {
                    crate::log::warn(&format!("could not show tray menu: {e}"));
                }
            }
            _ => {}
        })
        .build(app)?;

    Ok(())
}

pub fn show_main_window<R: Runtime>(app: &AppHandle<R>) {
    crate::window::present_main(app);
}

#[cfg(test)]
mod tests;
