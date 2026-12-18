//! Widget/window geometry math, position persistence, and the move debouncer.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use tauri::{AppHandle, Manager};

use super::now_millis;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct WidgetPosition {
    pub x: f64,
    pub y: f64,
    /// The coordinate space `x`/`y` are in ("physical" or "logical"). The blur
    /// save path stamps this alongside the coords so a stored position is never
    /// migrated a second time on the next launch (see C-4 / migrate_widget_coords).
    pub space: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorkAreaPhysical {
    pub min_x: i32,
    pub max_x: i32,
    pub min_y: i32,
    pub max_y: i32,
}

/// Clamps a popup's top-left origin so the full popup fits inside the monitor work area.
pub fn clamp_popup_origin(
    origin_x: i32,
    origin_y: i32,
    width_px: i32,
    height_px: i32,
    work_area: WorkAreaPhysical,
) -> (i32, i32) {
    let max_allowed_x = work_area.max_x - width_px;
    let max_allowed_y = work_area.max_y - height_px;
    let x = origin_x.clamp(work_area.min_x, max_allowed_x.max(work_area.min_x));
    let y = origin_y.clamp(work_area.min_y, max_allowed_y.max(work_area.min_y));
    (x, y)
}

/// Convert physical pixels to logical pixels. A non-positive scale is treated as 1.
pub fn physical_to_logical(x: f64, y: f64, scale: f64) -> (f64, f64) {
    let scale = if scale <= 0.0 { 1.0 } else { scale };
    (x / scale, y / scale)
}

/// RTL dock resize: new logical X, clamped to the monitor work-area minimum.
pub fn clamp_rtl_anchor_x(current_x_logical: f64, delta_w: f64, work_min_x: Option<f64>) -> f64 {
    let candidate = current_x_logical - delta_w;
    match work_min_x {
        Some(min) => candidate.max(min),
        None => candidate.max(0.0),
    }
}

/// Centre-preserving origin for growing or shrinking the widget window.
///
/// Growing the window in place keeps the top-left corner fixed, which shoves
/// the mic away from the cursor by half of every pixel the window gained.
/// This keeps the CENTRE fixed instead, then clamps the result into the work
/// area the same way `show_menu_at` clamps the tray menu.
pub fn centered_origin(
    current_x: i32,
    current_y: i32,
    current_w: i32,
    current_h: i32,
    target_w: i32,
    target_h: i32,
    work_area: WorkAreaPhysical,
) -> (i32, i32) {
    let cx = current_x + current_w / 2;
    let cy = current_y + current_h / 2;
    let nx = cx - target_w / 2;
    let ny = cy - target_h / 2;
    clamp_popup_origin(nx, ny, target_w, target_h, work_area)
}

/// One-shot migrate of stored widget coordinates into logical space.
pub fn migrate_widget_coords(
    x: f64,
    y: f64,
    scale: f64,
    space: &str,
    physical_widget_coords: bool,
) -> (f64, f64, String) {
    if physical_widget_coords {
        return (x, y, "physical".into());
    }
    if space == "logical" {
        return (x, y, "logical".into());
    }
    let (lx, ly) = physical_to_logical(x, y, scale);
    (lx, ly, "logical".into())
}

/// Whether the boot-time widget-position restore may write the config to disk.
/// `setup` runs before the user has seen an unacknowledged `load_warning`; on a
/// lossy load writing back the degraded config commits it over the original,
/// with only the key-redacted `config.json.bak` left as recovery. So persist
/// only once the load is known good (no pending warning).
pub fn widget_restore_can_persist(load_warning: &Option<String>) -> bool {
    load_warning.is_none()
}

pub fn origin_outside_work_area(
    x: f64,
    y: f64,
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
) -> bool {
    x < min_x || y < min_y || x > max_x || y > max_y
}

/// Whether a window rect (origin + size, any consistent unit) touches any of
/// the given work areas at all. Deliberately INTERSECTION, not containment:
/// a user may lawfully park the puck straddling a screen edge, and the
/// watchdog/restore must only rescue windows that are fully off every screen
/// -- the "widget disappeared" case -- never police edge parking.
pub fn rect_intersects_any_area(
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    areas: &[(f64, f64, f64, f64)],
) -> bool {
    areas.iter().any(|&(min_x, min_y, max_x, max_y)| {
        x < max_x && x + w > min_x && y < max_y && y + h > min_y
    })
}

/// Clamps an off-every-screen window origin onto the NEAREST work area (by
/// centre distance), sized to fit. Returns None when the rect already
/// touches an area or when there are no areas to correct against.
pub fn clamp_window_rect_onto_nearest_area(
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    areas: &[(f64, f64, f64, f64)],
) -> Option<(f64, f64)> {
    if areas.is_empty() || rect_intersects_any_area(x, y, w, h, areas) {
        return None;
    }
    let mut best = areas[0];
    let mut best_dist = f64::INFINITY;
    for &area in areas {
        let (cx, cy) = ((area.0 + area.2) / 2.0, (area.1 + area.3) / 2.0);
        let dist = (cx - x) * (cx - x) + (cy - y) * (cy - y);
        if dist < best_dist {
            best_dist = dist;
            best = area;
        }
    }
    let max_x = (best.2 - w).max(best.0);
    let max_y = (best.3 - h).max(best.1);
    Some((x.clamp(best.0, max_x), y.clamp(best.1, max_y)))
}

/// Work area of the monitor that contains a physical cursor point, if any.
pub fn work_area_containing(
    origin_x: i32,
    origin_y: i32,
    monitors: &[tauri::Monitor],
) -> Option<WorkAreaPhysical> {
    for monitor in monitors {
        let work = monitor.work_area();
        let min_x = work.position.x;
        let min_y = work.position.y;
        let max_x = min_x + work.size.width as i32;
        let max_y = min_y + work.size.height as i32;
        if origin_x >= min_x && origin_x < max_x && origin_y >= min_y && origin_y < max_y {
            return Some(WorkAreaPhysical {
                min_x,
                max_x,
                min_y,
                max_y,
            });
        }
    }
    None
}

#[tauri::command]
pub fn get_widget_position(app: AppHandle) -> Result<Option<WidgetPosition>, String> {
    if let Some(win) = app.get_webview_window("widget") {
        // A minimized window reports Windows' parking spot (-32000,-32000),
        // not where the user left it. Every saver (the Moved debouncer, the
        // exit flush, the widget's blur save) reads this command, so none of
        // them may ever see it.
        if win.is_minimized().unwrap_or(false) {
            return Ok(None);
        }
        if let Ok(pos) = win.outer_position() {
            let scale = win.scale_factor().unwrap_or(1.0);
            let physical = app
                .try_state::<crate::Core>()
                .map(|c| c.config.get().general.physical_widget_coords)
                .unwrap_or(false);
            let (x, y) = if physical {
                (pos.x as f64, pos.y as f64)
            } else {
                physical_to_logical(pos.x as f64, pos.y as f64, scale)
            };
            let space = if physical { "physical" } else { "logical" };
            return Ok(Some(WidgetPosition {
                x,
                y,
                space: space.into(),
            }));
        }
    }
    Ok(None)
}

#[tauri::command]
pub fn set_widget_size(app: AppHandle, width: f64, height: f64) -> Result<(), String> {
    set_widget_bounds(app, None, None, width, height, None)
}

/// A-042: a NaN/Inf/negative size reached SetWindowPos as cx=0/cy=0 — an
/// invisible puck the off-screen watchdog cannot rescue (a 0×0 window at an
/// on-screen point still "intersects" the monitor). Every widget dimension
/// from the renderer is clamped into the shipped size range first.
pub fn clamp_widget_size(value: f64) -> f64 {
    const MIN_WIDGET_SIZE: f64 = 40.0;
    const MAX_WIDGET_SIZE: f64 = 2000.0;
    if value.is_finite() {
        value.clamp(MIN_WIDGET_SIZE, MAX_WIDGET_SIZE)
    } else {
        MIN_WIDGET_SIZE
    }
}

/// R-35: the tray reset shrinks the widget to the idle puck, but during a live
/// take the pill is the only sign the microphone is on. Then only the position
/// resets; the size stays as the take drew it.
pub fn reset_widget_size(take_active: bool, current: (f64, f64)) -> (f64, f64) {
    if take_active {
        (clamp_widget_size(current.0), clamp_widget_size(current.1))
    } else {
        (50.0, 50.0)
    }
}

#[tauri::command]
pub fn set_widget_bounds(
    app: AppHandle,
    x: Option<f64>,
    y: Option<f64>,
    width: f64,
    height: f64,
    anchor_right: Option<bool>,
) -> Result<(), String> {
    let width = clamp_widget_size(width);
    let height = clamp_widget_size(height);
    let x = x.filter(|v| v.is_finite());
    let y = y.filter(|v| v.is_finite());
    if let Some(win) = app.get_webview_window("widget") {
        let scale = win.scale_factor().unwrap_or(1.0);
        let current_size = win.outer_size().unwrap_or(tauri::PhysicalSize {
            width: (width * scale) as u32,
            height: (height * scale) as u32,
        });
        let current_width_logical = (current_size.width as f64) / scale;

        if anchor_right.unwrap_or(false) && x.is_none() {
            // Minimized: outer_position is the parking spot, so re-applying
            // it would move the restored window to -32000. Only the size applies.
            let current_pos = if win.is_minimized().unwrap_or(false) {
                None
            } else {
                win.outer_position().ok()
            };
            if let Some(current_pos) = current_pos {
                let current_x_logical = (current_pos.x as f64) / scale;
                let current_y_logical = (current_pos.y as f64) / scale;
                let delta_w = width - current_width_logical;
                let new_x = if let Some(monitor) = win.current_monitor().ok().flatten() {
                    let work = monitor.work_area();
                    let work_min_x = (work.position.x as f64) / scale;
                    clamp_rtl_anchor_x(current_x_logical, delta_w, Some(work_min_x))
                } else {
                    clamp_rtl_anchor_x(current_x_logical, delta_w, None)
                };
                // A time window, not just suppress(): see
                // WidgetMoveDebouncer::suppress_moves_for for why suppress()
                // alone cannot protect a move that has not happened yet.
                if let Some(debouncer) = app.try_state::<WidgetMoveDebouncer>() {
                    debouncer.suppress();
                    debouncer.suppress_moves_for(250);
                }
                let _ = win.set_position(tauri::Position::Logical(tauri::LogicalPosition {
                    x: new_x,
                    y: current_y_logical,
                }));
            }
        } else if let (Some(px), Some(py)) = (x, y) {
            if let Some(debouncer) = app.try_state::<WidgetMoveDebouncer>() {
                debouncer.suppress();
                debouncer.suppress_moves_for(250);
            }
            let _ = win.set_position(tauri::Position::Logical(tauri::LogicalPosition {
                x: px,
                y: py,
            }));
        }

        win.set_size(tauri::Size::Logical(tauri::LogicalSize { width, height }))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn flush_widget_position(app: &AppHandle) -> Result<(), String> {
    if let Some(pos) = get_widget_position(app.clone())? {
        if let Some(core) = app.try_state::<crate::Core>() {
            let current = core.config.get();
            let unchanged = match (current.general.widget_x, current.general.widget_y) {
                (Some(x), Some(y)) => (x - pos.x).abs() < 0.5 && (y - pos.y).abs() < 0.5,
                _ => false,
            };
            if unchanged {
                return Ok(());
            }
            let space = if current.general.physical_widget_coords {
                "physical"
            } else {
                "logical"
            };
            let patch = serde_json::json!({
                "general": {
                    "widgetX": pos.x,
                    "widgetY": pos.y,
                    "widgetPositionSpace": space
                }
            });
            // F16-10: a save refused while a read-failure warning is pending
            // must not surface as a widget-position failure; both callers
            // (the move debouncer and exit) already ignore this Result.
            if let Err(e) = core.config.save(patch) {
                crate::log::warn(&format!("config save skipped: {e}"));
            }
        }
    }
    Ok(())
}

pub fn restore_stored_widget_position(
    win: &tauri::WebviewWindow,
    settings: &crate::config::Settings,
    cfg: &crate::config::Config,
) {
    let (Some(x), Some(y)) = (cfg.general.widget_x, cfg.general.widget_y) else {
        return;
    };
    let scale = win.scale_factor().unwrap_or(1.0);
    let space = cfg.general.widget_position_space.as_str();
    let (lx, ly, new_space) =
        migrate_widget_coords(x, y, scale, space, cfg.general.physical_widget_coords);

    // A lossy load (pending load_warning) must not be committed to disk here:
    // setup runs before the user has seen the warning, and writing back the
    // degraded config would destroy the original. See widget_restore_can_persist.
    let can_persist = widget_restore_can_persist(
        &settings
            .load_warning
            .read()
            .unwrap_or_else(|e| e.into_inner()),
    );

    if let Some(monitor) = win.current_monitor().ok().flatten() {
        let work = monitor.work_area();
        let min_x = work.position.x as f64 / scale.max(0.0001);
        let min_y = work.position.y as f64 / scale.max(0.0001);
        let max_x = min_x + work.size.width as f64 / scale.max(0.0001);
        let max_y = min_y + work.size.height as f64 / scale.max(0.0001);
        if origin_outside_work_area(lx, ly, min_x, min_y, max_x, max_y)
            && !cfg.general.physical_widget_coords
        {
            crate::log::info(
                "widget restore origin outside work area; setting physicalWidgetCoords",
            );
            if can_persist {
                if let Err(e) = settings.save(serde_json::json!({
                    "general": { "physicalWidgetCoords": true }
                })) {
                    crate::log::warn(&format!("config save skipped: {e}"));
                }
            } else {
                crate::log::info("skipping widget restoration write while load_warning is pending");
            }
        }
    }

    crate::log::info(&format!(
        "widget restore space={} scale={}",
        new_space, scale
    ));

    // Clamp the restored origin onto a connected screen. A saved position
    // can point at a
    // monitor that no longer exists -- unplugged, resolution changed, or the
    // ring-origin drift the blur-save bug produced -- and applying it raw
    // boots the puck off-screen with no way back (WS_EX_NOACTIVATE).
    let mut final_x = lx;
    let mut final_y = ly;
    let mut monitors = win.available_monitors().unwrap_or_default();
    if monitors.is_empty() {
        if let Some(current) = win.current_monitor().ok().flatten() {
            monitors = vec![current];
        }
    }
    let areas: Vec<(f64, f64, f64, f64)> = monitors
        .iter()
        .map(|m| {
            let work = m.work_area();
            let s = scale.max(0.0001);
            let min_x = work.position.x as f64 / s;
            let min_y = work.position.y as f64 / s;
            (
                min_x,
                min_y,
                min_x + work.size.width as f64 / s,
                min_y + work.size.height as f64 / s,
            )
        })
        .collect();
    if let Some((cx, cy)) = clamp_window_rect_onto_nearest_area(lx, ly, 50.0, 50.0, &areas) {
        crate::log::info(&format!(
            "widget restore clamped on-screen ({lx:.0},{ly:.0})->({cx:.0},{cy:.0})"
        ));
        final_x = cx;
        final_y = cy;
        // Persist the corrected origin so the next boot does not repeat the
        // clamp; gated by the same lossy-load guard as every restore write.
        if can_persist {
            if let Err(e) = settings.save(serde_json::json!({
                "general": {
                    "widgetX": final_x,
                    "widgetY": final_y,
                    "widgetPositionSpace": new_space
                }
            })) {
                crate::log::warn(&format!("config save skipped: {e}"));
            }
        }
    }

    let _ = win.set_position(tauri::Position::Logical(tauri::LogicalPosition {
        x: final_x,
        y: final_y,
    }));
    if new_space != space && can_persist && final_x == lx && final_y == ly {
        if let Err(e) = settings.save(serde_json::json!({
            "general": {
                "widgetX": lx,
                "widgetY": ly,
                "widgetPositionSpace": new_space
            }
        })) {
            crate::log::warn(&format!("config save skipped: {e}"));
        }
    }
}

/// Debounces widget `Moved` events into a single config write.
///
/// Starts **disarmed**. `setup()` restores the saved position with
/// `set_position`, which itself emits `Moved`; without the gate that event
/// would schedule a write of the just-restored value back over itself. When
/// the OS clamps the restore (for example the saved monitor is no longer
/// attached) that write silently destroys the user's real position.
pub struct WidgetMoveDebouncer {
    generation: Arc<AtomicU64>,
    armed: Arc<AtomicBool>,
    suppress_moves_until_ms: Arc<AtomicU64>,
}

impl WidgetMoveDebouncer {
    pub fn new() -> Self {
        Self {
            generation: Arc::new(AtomicU64::new(0)),
            armed: Arc::new(AtomicBool::new(false)),
            suppress_moves_until_ms: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Call once, after the startup position restore has been issued.
    pub fn arm(&self) {
        self.armed.store(true, Ordering::SeqCst);
    }

    /// Silences any `Moved` event that arrives within `window_ms` of now.
    ///
    /// `suppress()` alone cannot protect a move that has not happened yet:
    /// it invalidates a save that is *already* scheduled, but the `Moved`
    /// event a programmatic move produces has not fired yet when the move is
    /// made, and `schedule_save` always takes a brand-new generation token
    /// when that event eventually arrives -- a token nothing issued earlier
    /// can invalidate. A time window closes that gap instead. `fetch_max`
    /// rather than a plain store so two programmatic moves close together
    /// (opening the ring, then immediately closing it) extend the window
    /// rather than the second call shortening what the first one asked for.
    pub fn suppress_moves_for(&self, window_ms: u64) {
        let until = now_millis().saturating_add(window_ms);
        self.suppress_moves_until_ms
            .fetch_max(until, Ordering::SeqCst);
    }

    fn moves_are_suppressed(&self) -> bool {
        now_millis() < self.suppress_moves_until_ms.load(Ordering::SeqCst)
    }

    pub fn is_armed(&self) -> bool {
        self.armed.load(Ordering::SeqCst)
    }

    /// Invalidates any *already scheduled* debounced save. Does not protect
    /// a move that has not happened yet -- use `suppress_moves_for` around a
    /// programmatic move instead.
    pub fn suppress(&self) {
        self.next_generation();
    }

    /// Bumps and returns the current generation token.
    fn next_generation(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// True only for the most recently issued token.
    ///
    /// Deliberately an associated function over `&AtomicU64` rather than a
    /// method over `&self`: the async task below owns an `Arc` clone, not a
    /// `&self` borrow. Writing it this way keeps it used in normal builds, so
    /// it does not need a `dead_code` exemption.
    fn is_current(generation: &AtomicU64, token: u64) -> bool {
        generation.load(Ordering::SeqCst) == token
    }

    pub fn schedule_save(&self, app: AppHandle) {
        if !self.is_armed() || self.moves_are_suppressed() {
            return;
        }

        let token = self.next_generation();
        let generation = Arc::clone(&self.generation);

        // One async task per event on Tauri's managed runtime, not one OS
        // thread. Dragging emits Moved continuously; see WDG-06.
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            if Self::is_current(&generation, token) {
                let _ = flush_widget_position(&app);
            }
        });
    }
}

pub fn schedule_widget_position_save(app: AppHandle) {
    if let Some(debouncer) = app.try_state::<WidgetMoveDebouncer>() {
        debouncer.schedule_save(app.clone());
    }
}

#[cfg(test)]
mod tests;
