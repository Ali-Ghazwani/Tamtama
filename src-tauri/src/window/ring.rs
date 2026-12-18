//! The mic-ring window growth/restore cycle (stashed exact-origin restore).

use tauri::{AppHandle, Manager};

use super::geometry::{
    centered_origin, work_area_containing, WidgetMoveDebouncer, WorkAreaPhysical,
};
use super::winapi::set_window_pos_physical;

/// Physical origin and size of the widget window, stashed across a ring open
/// so closing can restore it exactly rather than shrinking symmetrically.
///
/// Exact restore is what makes edge-clamping harmless: opening the ring near a
/// screen edge shifts its origin to stay on-screen, and a symmetric shrink on
/// close would then leave the widget permanently displaced by the clamp
/// amount -- and the move debouncer would eventually persist that drift.
#[derive(Default)]
pub struct WidgetRingStash(std::sync::Mutex<Option<(i32, i32, u32, u32)>>);

impl WidgetRingStash {
    pub fn new() -> Self {
        Self::default()
    }
}

/// Grows the widget window around its own centre to fit the mic ring, or
/// restores it to exactly where it was before the ring opened.
///
/// The centring math runs here, in Rust, rather than as a JS
/// read-position/compute/write-position round trip: this function already
/// holds `outer_position()` and `scale_factor()` in the same call, so there is
/// no window for the widget's physical/logical coordinate space to change
/// between reading and writing (see `get_widget_position`'s
/// `physical_widget_coords` kill-switch).
#[tauri::command]
pub fn set_widget_ring(app: AppHandle, open: bool, width: f64, height: f64) -> Result<(), String> {
    let Some(win) = app.get_webview_window("widget") else {
        return Ok(());
    };
    let Some(stash) = app.try_state::<WidgetRingStash>() else {
        return Ok(());
    };

    // Both branches below move the window programmatically -- the resulting
    // Moved event must not be persisted as if the user had dragged it there.
    // suppress() alone cannot do that (see its doc comment); a time window
    // covering the move can. Only armed immediately before a move actually
    // happens, below -- syncWindowSize calls this on every single widget
    // state transition, most of which are the close branch's no-op (nothing
    // stashed, nothing to restore). Arming the window unconditionally here
    // would blank out a genuine, concurrent user drag on every one of those
    // no-ops for no reason.
    let debouncer = app.try_state::<WidgetMoveDebouncer>();

    if !open {
        let saved = stash.0.lock().unwrap_or_else(|e| e.into_inner()).take();
        let Some((x, y, w, h)) = saved else {
            // Nothing stashed: either the ring was never opened, or this is a
            // second close call. Either way there is nothing to restore.
            return Ok(());
        };
        if let Some(d) = &debouncer {
            d.suppress();
            d.suppress_moves_for(250);
        }
        set_window_pos_physical(&win, x, y, w, h);
        return Ok(());
    }

    {
        let mut guard = stash.0.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_some() {
            // Already open; a second open call is a no-op so callers can be
            // unconditional about it.
            return Ok(());
        }
        let scale = win.scale_factor().unwrap_or(1.0);
        let current_pos = win.outer_position().map_err(|e| e.to_string())?;
        let current_size = win.outer_size().unwrap_or(tauri::PhysicalSize {
            width: (44.0 * scale) as u32,
            height: (44.0 * scale) as u32,
        });
        *guard = Some((
            current_pos.x,
            current_pos.y,
            current_size.width,
            current_size.height,
        ));

        let target_w = (super::geometry::clamp_widget_size(width) * scale).round() as i32;
        let target_h = (super::geometry::clamp_widget_size(height) * scale).round() as i32;
        let monitors = app.available_monitors().unwrap_or_default();
        let work_area = work_area_containing(current_pos.x, current_pos.y, &monitors)
            .or_else(|| {
                win.current_monitor().ok().flatten().map(|monitor| {
                    let work = monitor.work_area();
                    WorkAreaPhysical {
                        min_x: work.position.x,
                        max_x: work.position.x + work.size.width as i32,
                        min_y: work.position.y,
                        max_y: work.position.y + work.size.height as i32,
                    }
                })
            })
            .unwrap_or(WorkAreaPhysical {
                min_x: i32::MIN / 2,
                max_x: i32::MAX / 2,
                min_y: i32::MIN / 2,
                max_y: i32::MAX / 2,
            });
        let (nx, ny) = centered_origin(
            current_pos.x,
            current_pos.y,
            current_size.width as i32,
            current_size.height as i32,
            target_w,
            target_h,
            work_area,
        );
        drop(guard);
        if let Some(d) = &debouncer {
            d.suppress();
            d.suppress_moves_for(250);
        }
        set_window_pos_physical(&win, nx, ny, target_w as u32, target_h as u32);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
