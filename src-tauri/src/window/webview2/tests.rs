use super::*;

#[test]
fn app_origin_allows_tauri_and_loopback_only() {
    assert!(is_app_origin("https://tauri.localhost/index.html"));
    // Loopback is a dev-server origin: allowed in a debug build only, so this
    // test holds under `cargo test --release` too.
    let debug = cfg!(debug_assertions);
    assert_eq!(is_app_origin("http://localhost:1420/"), debug);
    assert_eq!(is_app_origin("https://127.0.0.1/"), debug);
    assert!(!is_app_origin("https://evil.example/"));
    assert!(!is_app_origin("file:///C:/x"));
}

#[test]
fn app_origin_narrows_loopback_to_debug_builds() {
    // S-6: the app is served from http(s)://tauri.localhost. The loopback
    // names are only a dev-server concern (vite on localhost:1420); in a
    // release build they must not widen a silent, promptless microphone
    // grant to any page served from localhost.
    assert!(is_app_origin_for(
        "https://tauri.localhost/index.html",
        false
    ));
    assert!(
        !is_app_origin_for("http://localhost:1420/", false),
        "release build must not grant loopback mic access"
    );
    assert!(
        is_app_origin_for("http://localhost:1420/", true),
        "dev build serves from localhost"
    );
    assert!(is_app_origin_for("https://127.0.0.1/", true));
    assert!(!is_app_origin_for("https://evil.example/", false));
    assert!(!is_app_origin_for("file:///C:/x", false));
    assert!(!is_app_origin_for(
        "https://tauri.localhost:8443@evil.com/",
        false
    ));
    assert!(!is_app_origin_for(
        "https://tauri.localhost@evil.com/",
        false
    ));
    assert!(!is_app_origin_for("not a url", false));
}
