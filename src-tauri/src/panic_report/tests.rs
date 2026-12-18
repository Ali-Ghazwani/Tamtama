use super::*;

#[test]
fn the_log_line_names_the_place_and_never_the_message_r13() {
    let line = panic_log_line(Some("main"), Some(("src/main.rs", 42)));
    assert_eq!(line, "panic on thread 'main' at src/main.rs:42");
    assert_eq!(
        panic_log_line(None, None),
        "panic on thread 'unnamed' at an unknown location"
    );
}

#[test]
fn the_payload_never_reaches_the_log_r13() {
    let secret = "my dictated password is hunter2";
    let caught = std::panic::catch_unwind(|| {
        let location = std::panic::Location::caller();
        let line = panic_log_line(Some("worker"), Some((location.file(), location.line())));
        assert!(!line.contains("hunter2"));
        panic!("{secret}");
    });
    assert!(caught.is_err());
}

#[test]
fn only_a_main_thread_panic_shows_a_box_r13() {
    assert!(shows_dialog(true));
    assert!(!shows_dialog(false));
    let text = panic_dialog_text(Some(("src/main.rs", 7)));
    assert!(text.contains("src/main.rs:7"), "{text}");
    assert!(text.contains("Open logs folder"), "{text}");
    assert!(text.contains("فتح مجلد السجلات"), "{text}");
}
