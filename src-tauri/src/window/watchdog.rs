//! Self-heal loop for the floating widget.

use std::sync::atomic::{AtomicBool, Ordering};

use tauri::{AppHandle, Manager};

use super::geometry::{
    clamp_window_rect_onto_nearest_area, rect_intersects_any_area, WidgetMoveDebouncer,
};
use super::winapi::{set_window_pos_physical, show_window_no_activate};
use super::zorder::sync_widget_z_order;

/// True while the previous tick found the widget minimized, so the restore is
/// logged once per minimize, not once per tick.
static WIDGET_WAS_MINIMIZED: AtomicBool = AtomicBool::new(false);

/// One self-heal pass for the floating widget. The puck is skipTaskbar +
/// WS_EX_NOACTIVATE: once it
/// ends up off every screen or behind other windows, nothing the user does
/// TO it can bring it back -- it has no taskbar entry, no alt-tab presence,
/// and cannot take focus. So the app repairs it:
///
/// - hidden -> skip: a hidden widget is hidden on purpose (tray/Settings).
/// - touching no monitor work area -> move it clamped onto the nearest one
///   (a monitor was unplugged, the resolution changed, or a stale saved
///   position landed off-screen) and log the correction.
/// - always: re-assert the computed z-band, which repairs both a demotion
///   another app's raise left behind and a foreign topmost window sitting
///   above the puck. Re-asserting the TOPMOST band re-takes the top of that
///   band -- an intentional trade-off: for an assistant puck, being reliably
///   visible outranks yielding the top slot to other always-on-top tools.
pub fn widget_watchdog_tick(app: &AppHandle) {
    let Some(win) = app.get_webview_window("widget") else {
        return;
    };
    if !win.is_visible().unwrap_or(false) {
        return;
    }
    // State, not coordinates: Windows parks a minimized window at
    // (-32000,-32000), which touches no monitor. Treating that as "off-screen"
    // made the old tick call SetWindowPos (a no-op on a minimized window) and
    // log it again every 5 s. Restore it instead, without activating it.
    let minimized = win.is_minimized().unwrap_or(false);
    if minimized {
        if !WIDGET_WAS_MINIMIZED.swap(true, Ordering::Relaxed) {
            crate::log::info("widget watchdog restoring the minimized widget");
        }
        show_window_no_activate(&win);
    } else {
        WIDGET_WAS_MINIMIZED.store(false, Ordering::Relaxed);
    }
    let (Ok(pos), Ok(size)) = (win.outer_position(), win.outer_size()) else {
        return;
    };
    let areas: Vec<(f64, f64, f64, f64)> = win
        .available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|m| {
            let work = m.work_area();
            (
                work.position.x as f64,
                work.position.y as f64,
                (work.position.x + work.size.width as i32) as f64,
                (work.position.y + work.size.height as i32) as f64,
            )
        })
        .collect();
    let (x, y, w, h) = (
        pos.x as f64,
        pos.y as f64,
        size.width as f64,
        size.height as f64,
    );
    let intersects = rect_intersects_any_area(x, y, w, h, &areas);
    if should_clamp_widget(minimized, intersects) {
        if let Some((nx, ny)) = clamp_window_rect_onto_nearest_area(x, y, w, h, &areas) {
            if let Some(d) = app.try_state::<WidgetMoveDebouncer>() {
                d.suppress();
                d.suppress_moves_for(250);
            }
            set_window_pos_physical(
                &win,
                nx.round() as i32,
                ny.round() as i32,
                size.width,
                size.height,
            );
            crate::log::info(&format!(
                "widget watchdog moved on-screen ({x:.0},{y:.0})->({nx:.0},{ny:.0})"
            ));
        }
    }
    sync_widget_z_order(app);
}

/// Whether the tick may clamp the widget onto a monitor: only a restored
/// window that touches no work area. A minimized one reports Windows' parking
/// spot, which is not a position to correct; it is restored instead.
fn should_clamp_widget(minimized: bool, intersects_any_area: bool) -> bool {
    !minimized && !intersects_any_area
}

/// Spawns the periodic self-heal loop. Every 5s is far below human reaction
/// time for a "where did the mic go" complaint, and each tick is two cheap
/// queries plus (usually) one no-op SetWindowPos.
pub fn spawn_widget_watchdog(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            widget_watchdog_tick(&app);
            crate::retry_voice_hotkey_if_unbound(&app);
            crate::command::retry_hotkey_if_unbound(&app);
            // R-08: an expired Escape lease is released here.
            crate::cancel_hotkey::reconcile(&app);
        }
    });
}

#[cfg(test)]
mod tests;
