use super::*;

#[test]
fn xterm_and_windows_terminal_inputs_are_terminals() {
    // xterm.js (web terminals, VS Code's integrated terminal): the class is the
    // signal; VS Code localises the label.
    assert_eq!(
        classify_focused_control("xterm-helper-textarea", "المحطة 1", UIA_EDIT),
        FocusedControl::Terminal
    );
    assert_eq!(
        classify_focused_control("xterm-helper-textarea focus", "", UIA_EDIT),
        FocusedControl::Terminal
    );
    // Windows Terminal: control type Text, name = tab title.
    assert_eq!(
        classify_focused_control("TermControl", "pwsh in ~", 50020),
        FocusedControl::Terminal
    );
    // xterm.js default label, any class.
    assert_eq!(
        classify_focused_control("", "Terminal input", UIA_EDIT),
        FocusedControl::Terminal
    );
    assert_eq!(
        classify_focused_control("", "terminal 1, bash", UIA_EDIT),
        FocusedControl::Terminal
    );
}

#[test]
fn text_fields_and_documents_are_not_terminals() {
    // VS Code's editor (Monaco), a Gmail compose body, Notepad, Word.
    assert_eq!(
        classify_focused_control(
            "inputarea monaco-mouse-cursor-text",
            "Editor content",
            UIA_EDIT
        ),
        FocusedControl::Edit
    );
    assert_eq!(
        classify_focused_control("Am Al editable", "Message Body", UIA_EDIT),
        FocusedControl::Edit
    );
    assert_eq!(
        classify_focused_control("RichEditD2DPT", "Text editor", UIA_DOCUMENT),
        FocusedControl::Document
    );
    assert_eq!(
        classify_focused_control("Chrome_RenderWidgetHostHWND", "", 50033),
        FocusedControl::Other
    );
    // Not a word boundary: "Terminally" still flattens, which is harmless.
    assert_eq!(
        classify_focused_control("", "Term", UIA_EDIT),
        FocusedControl::Edit
    );
    // A class that merely contains the token text is not the token.
    assert_eq!(
        classify_focused_control("my-xterm-helper-textarea-ish", "Notes", UIA_EDIT),
        FocusedControl::Edit
    );
}

#[test]
fn no_query_runs_under_test_or_without_a_pid() {
    assert_eq!(focused_control(0), None);
    assert_eq!(focused_control(std::process::id()), None);
}

// R-31: a password box is an Edit to UIA; IsPassword is the only tell.
#[test]
fn a_password_field_is_its_own_kind_r31() {
    assert_eq!(
        with_password_flag(true, FocusedControl::Edit),
        FocusedControl::Password
    );
    assert_eq!(
        with_password_flag(false, FocusedControl::Edit),
        FocusedControl::Edit
    );
}
