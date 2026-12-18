use super::*;

#[test]
fn non_finite_or_degenerate_widget_sizes_clamp_into_the_shipped_range_a_042() {
    assert_eq!(clamp_widget_size(f64::NAN), 40.0);
    // Infinity is not finite; the visible-minimum fallback keeps the puck
    // on screen instead of a 0×0 window the watchdog cannot rescue.
    assert_eq!(clamp_widget_size(f64::INFINITY), 40.0);
    assert_eq!(clamp_widget_size(f64::NEG_INFINITY), 40.0);
    assert_eq!(clamp_widget_size(-3.0), 40.0);
    assert_eq!(clamp_widget_size(0.0), 40.0);
    assert_eq!(clamp_widget_size(44.0), 44.0);
    assert_eq!(clamp_widget_size(99_999.0), 2000.0);
}

#[test]
fn clamp_popup_origin_within_work_area() {
    let work = WorkAreaPhysical {
        min_x: 0,
        max_x: 1920,
        min_y: 0,
        max_y: 1080,
    };
    // origin inside
    let (cx, cy) = clamp_popup_origin(100, 100, 240, 440, work);
    assert_eq!(cx, 100);
    assert_eq!(cy, 100);

    // origin exceeding right/bottom edge
    let (cx, cy) = clamp_popup_origin(1800, 900, 240, 440, work);
    assert_eq!(cx, 1680); // 1920 - 240
    assert_eq!(cy, 640); // 1080 - 440

    // origin negative / left of work area
    let (cx, cy) = clamp_popup_origin(-50, -20, 240, 440, work);
    assert_eq!(cx, 0);
    assert_eq!(cy, 0);
}

#[test]
fn rect_intersects_and_nearest_area_clamp() {
    let screens = [(0.0, 0.0, 1920.0, 1080.0), (1920.0, 0.0, 3840.0, 1080.0)];
    // Fully on the first screen.
    assert!(rect_intersects_any_area(100.0, 100.0, 50.0, 50.0, &screens));
    // Straddling the boundary between the two screens still intersects --
    // edge parking is legal and must never be "corrected".
    assert!(rect_intersects_any_area(
        1900.0, 500.0, 50.0, 50.0, &screens
    ));
    // Fully off every screen (unplugged monitor).
    assert!(!rect_intersects_any_area(
        5000.0, 2000.0, 50.0, 50.0, &screens
    ));
    // Already-touching rects are left alone by the clamp.
    assert_eq!(
        clamp_window_rect_onto_nearest_area(100.0, 100.0, 50.0, 50.0, &screens),
        None
    );
    // An off-screen origin clamps onto the NEAREST screen, sized to fit.
    // y=900 is already inside the second screen's range, so only x moves.
    let (cx, cy) = clamp_window_rect_onto_nearest_area(3900.0, 900.0, 50.0, 50.0, &screens)
        .expect("clamps onto the second screen");
    assert_eq!((cx, cy), (3790.0, 900.0)); // 3840-50, y unchanged
    let (cx, cy) = clamp_window_rect_onto_nearest_area(-400.0, -300.0, 50.0, 50.0, &screens)
        .expect("clamps onto the first screen");
    assert_eq!((cx, cy), (0.0, 0.0));
    // No screens reported: nothing to correct against.
    assert_eq!(
        clamp_window_rect_onto_nearest_area(100.0, 100.0, 50.0, 50.0, &[]),
        None
    );
}

#[test]
fn debouncer_starts_disarmed() {
    let debouncer = WidgetMoveDebouncer::new();
    assert!(
        !debouncer.is_armed(),
        "a fresh debouncer must ignore the Moved event emitted by the startup restore"
    );
}

#[test]
fn arm_enables_the_debouncer() {
    let debouncer = WidgetMoveDebouncer::new();
    debouncer.arm();
    assert!(debouncer.is_armed());
}

#[test]
fn only_the_latest_generation_token_is_current() {
    let debouncer = WidgetMoveDebouncer::new();
    let first = debouncer.next_generation();
    let second = debouncer.next_generation();

    assert_ne!(first, second, "each event must take a distinct token");
    assert!(
        !WidgetMoveDebouncer::is_current(&debouncer.generation, first),
        "a superseded token must not fire"
    );
    assert!(
        WidgetMoveDebouncer::is_current(&debouncer.generation, second),
        "the newest token must fire"
    );
}

#[test]
fn suppress_moves_for_takes_effect_immediately() {
    let debouncer = WidgetMoveDebouncer::new();
    assert!(
        !debouncer.moves_are_suppressed(),
        "nothing suppressed before the first call"
    );
    debouncer.suppress_moves_for(10_000);
    assert!(
        debouncer.moves_are_suppressed(),
        "a Moved event arriving right after a programmatic move must be caught"
    );
}

#[test]
fn suppress_moves_for_extends_rather_than_shrinks_an_overlapping_window() {
    // Two programmatic moves close together -- e.g. opening the ring,
    // then immediately closing it -- must not let the first call's
    // window expire while the second call's own Moved event is still in
    // flight.
    let debouncer = WidgetMoveDebouncer::new();
    debouncer.suppress_moves_for(10_000);
    let first_until = debouncer.suppress_moves_until_ms.load(Ordering::SeqCst);

    debouncer.suppress_moves_for(50);
    let second_until = debouncer.suppress_moves_until_ms.load(Ordering::SeqCst);

    assert!(
        second_until >= first_until,
        "a shorter follow-up window must not shrink an overlapping one"
    );
}

#[test]
fn schedule_save_is_a_pure_gate_on_armed_and_suppressed() {
    // schedule_save itself needs a real AppHandle to spawn its task, so
    // this exercises the exact boolean it guards on rather than the
    // spawn.
    let debouncer = WidgetMoveDebouncer::new();
    assert!(!debouncer.is_armed() || debouncer.moves_are_suppressed());
    debouncer.arm();
    assert!(debouncer.is_armed() && !debouncer.moves_are_suppressed());
    debouncer.suppress_moves_for(10_000);
    assert!(debouncer.is_armed() && debouncer.moves_are_suppressed());
}

#[test]
fn generation_tokens_increase_monotonically() {
    let debouncer = WidgetMoveDebouncer::new();
    let mut previous = 0;
    for _ in 0..50 {
        let token = debouncer.next_generation();
        assert!(token > previous);
        previous = token;
    }
}

#[test]
fn physical_to_logical_divides_by_scale() {
    assert_eq!(physical_to_logical(150.0, 300.0, 1.5), (100.0, 200.0));
    assert_eq!(physical_to_logical(120.0, 340.0, 1.0), (120.0, 340.0));
}

#[test]
fn centered_origin_keeps_the_centre_fixed_when_growing() {
    // 44x44 widget at (500, 500) growing to 380x260. The centre --
    // (522, 522) -- must land at the same point in the larger window.
    let work_area = WorkAreaPhysical {
        min_x: 0,
        max_x: 2000,
        min_y: 0,
        max_y: 1200,
    };
    let (nx, ny) = centered_origin(500, 500, 44, 44, 380, 260, work_area);
    // new centre = (nx + 190, ny + 130) must equal the old centre (522, 522)
    assert_eq!(nx + 190, 522);
    assert_eq!(ny + 130, 522);
}

#[test]
fn centered_origin_keeps_the_centre_fixed_when_shrinking() {
    // The reverse direction -- closing the ring -- must be exact too.
    let work_area = WorkAreaPhysical {
        min_x: 0,
        max_x: 2000,
        min_y: 0,
        max_y: 1200,
    };
    let (nx, ny) = centered_origin(327, 392, 380, 260, 44, 44, work_area);
    assert_eq!(nx + 22, 327 + 190);
    assert_eq!(ny + 22, 392 + 130);
}

#[test]
fn centered_origin_clamps_near_a_screen_edge() {
    // A widget docked at the top-left corner: growing around its centre
    // would put part of the ring off-screen, so the result must be
    // pulled back inside the work area rather than escaping it.
    let work_area = WorkAreaPhysical {
        min_x: 0,
        max_x: 2000,
        min_y: 0,
        max_y: 1200,
    };
    let (nx, ny) = centered_origin(2, 2, 44, 44, 380, 260, work_area);
    assert_eq!(nx, 0, "clamped to the left edge, not negative");
    assert_eq!(ny, 0, "clamped to the top edge, not negative");
}

#[test]
fn clamp_rtl_anchor_x_allows_negative_within_monitor() {
    assert_eq!(clamp_rtl_anchor_x(10.0, 40.0, Some(-80.0)), -30.0);
}

#[test]
fn clamp_rtl_anchor_x_clamps_below_monitor_min() {
    assert_eq!(clamp_rtl_anchor_x(10.0, 40.0, Some(0.0)), 0.0);
    assert_eq!(clamp_rtl_anchor_x(10.0, 40.0, None), 0.0);
}

#[test]
fn migrate_widget_coords_converts_missing_space_from_physical() {
    let (x, y, space) = migrate_widget_coords(150.0, 300.0, 1.5, "", false);
    assert_eq!((x, y), (100.0, 200.0));
    assert_eq!(space, "logical");
}

#[test]
fn migrate_widget_coords_kill_switch_keeps_physical() {
    let (x, y, space) = migrate_widget_coords(150.0, 300.0, 1.5, "", true);
    assert_eq!((x, y), (150.0, 300.0));
    assert_eq!(space, "physical");
}

#[test]
fn a_lossy_load_is_not_committed_to_disk_during_setup() {
    // C-3: restore_stored_widget_position runs in setup, before the user has
    // seen an unacknowledged load_warning. Writing back a config that dropped
    // a field on a lossy load commits the degraded version over the original.
    // The gate must refuse to persist while a warning is pending and allow it
    // once the config is known good.
    let clean = None;
    let lossy = Some("Dropped 1 unexpected field".to_string());
    assert!(
        widget_restore_can_persist(&clean),
        "clean load may persist the widget position"
    );
    assert!(
        !widget_restore_can_persist(&lossy),
        "a lossy load must not be committed to disk at boot"
    );
}

#[test]
fn get_widget_position_uses_physical_to_logical() {
    let (x, y) = physical_to_logical(150.0, 300.0, 1.5);
    assert_eq!((x, y), (100.0, 200.0));
    let src = include_str!("../geometry.rs");
    assert!(
        src.contains("physical_to_logical(pos.x as f64, pos.y as f64, scale)"),
        "get_widget_position must convert via physical_to_logical"
    );
}

#[test]
fn a_reset_during_a_live_take_keeps_the_widget_size_r35() {
    // Idle: back to the 50×50 puck.
    assert_eq!(reset_widget_size(false, (220.0, 64.0)), (50.0, 50.0));
    // A live take: only the position moves; the pill is the mic indicator.
    assert_eq!(reset_widget_size(true, (220.0, 64.0)), (220.0, 64.0));
    // A broken size read still yields a visible window.
    assert_eq!(reset_widget_size(true, (f64::NAN, 0.0)), (40.0, 40.0));
}

#[test]
fn the_tray_reset_asks_the_escape_lease_before_shrinking_r35() {
    let src = include_str!("../mod.rs");
    let reset = &src[src.find("pub fn menu_reset_widget_position").unwrap()..];
    let reset = &reset[..reset.find("\n}\n").unwrap()];
    assert!(reset.contains("crate::cancel_hotkey::take_active()"));
    assert!(reset.contains("reset_widget_size("));
    assert!(!reset.contains("50.0, 50.0, None"));
}
