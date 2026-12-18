use super::*;

#[test]
fn escape_is_wanted_only_inside_the_lease() {
    let now = Instant::now();
    assert!(!esc_wanted(None, now));
    assert!(esc_wanted(Some(now + Duration::from_secs(1)), now));
    assert!(
        !esc_wanted(Some(now), now),
        "an expired lease releases Escape"
    );
    assert!(!esc_wanted(Some(now), now + Duration::from_secs(1)));
}

#[test]
fn the_plan_registers_on_request_and_releases_on_clear_or_expiry() {
    assert_eq!(plan(true, false), EscAction::Register);
    assert_eq!(plan(false, true), EscAction::Unregister);
    assert_eq!(plan(true, true), EscAction::Keep);
    assert_eq!(plan(false, false), EscAction::Keep);
}

#[test]
fn a_request_renews_the_lease_and_a_clear_drops_it() {
    let now = Instant::now();
    assert_eq!(next_lease(true, now), Some(now + LEASE));
    assert_eq!(next_lease(false, now), None);
    // Request, clear, request again quickly: the last word wins.
    let lease = next_lease(true, now);
    assert!(esc_wanted(lease, now));
    let lease = next_lease(false, now);
    assert!(!esc_wanted(lease, now));
    let lease = next_lease(true, now);
    assert!(esc_wanted(lease, now));
}

#[test]
fn the_lease_outlasts_the_longest_take() {
    // widget.js MAX_RECORDING_MS = 5 minutes, plus processing.
    assert!(LEASE > Duration::from_secs(5 * 60));
    assert!(
        LEASE <= Duration::from_secs(15 * 60),
        "a dead widget must not hold Escape for long"
    );
}

#[test]
fn escape_is_handled_before_the_config_clone_and_never_registers_inside_the_handler() {
    let main = include_str!("../main.rs");
    let handler = main
        .split(".with_handler(|app, shortcut, event| {")
        .nth(1)
        .expect("handler");
    let esc_at = handler
        .find("cancel_hotkey::escape_shortcut()")
        .expect("Escape branch");
    let cfg_at = handler.find("core.config.get()").expect("config read");
    assert!(esc_at < cfg_at, "Escape must not pay for a Config clone");
    let pressed = include_str!("../cancel_hotkey.rs")
        .split("pub fn on_escape_pressed")
        .nth(1)
        .unwrap()
        .split("\n}\n")
        .next()
        .unwrap();
    assert!(
        !pressed.contains("register"),
        "registering inside the handler deadlocks on the plugin's shortcut mutex"
    );
}

#[test]
fn the_watchdog_releases_an_expired_lease() {
    let watchdog = include_str!("../window/watchdog.rs");
    assert!(watchdog.contains("crate::cancel_hotkey::reconcile(&app);"));
}

#[test]
fn a_take_is_active_only_while_the_lease_runs_r35() {
    set_lease(true);
    assert!(take_active());
    set_lease(false);
    assert!(!take_active());
}
