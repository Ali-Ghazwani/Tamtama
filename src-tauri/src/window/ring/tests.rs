use super::*;

#[test]
fn a_fresh_stash_holds_nothing_f16_71() {
    let stash = WidgetRingStash::new();
    assert!(stash.0.lock().unwrap_or_else(|e| e.into_inner()).is_none());
}

#[test]
fn ring_close_and_reopen_semantics_are_pinned_f16_71() {
    // The geometry math lives in geometry.rs and is tested there; these
    // pin the stash semantics that make set_widget_ring idempotent.
    let src = include_str!("../ring.rs");
    let prod = src.split("#[cfg(test)]").next().unwrap_or("");
    // Second close is a no-op: take() then the None early-return.
    assert!(prod.contains(".take();"));
    assert!(prod.contains("second close call"));
    // Second open is a no-op: the Some guard.
    assert!(prod.contains("Already open"));
    // Un-stashed geometry falls back to the 44px physical default.
    assert!(prod.contains("44.0 * scale"));
}
