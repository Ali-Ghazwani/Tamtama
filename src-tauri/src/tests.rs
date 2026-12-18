use super::*;

#[test]
fn webview_args_do_not_cap_v8_heap_at_128mb() {
    // 128 MB was a self-imposed --js-flags cap, not WebView2's default.
    // Dictation already stops at 5 minutes and Rust rejects clips over 25 MB.
    assert!(
        !WEBVIEW_ARGS.contains("max-old-space-size"),
        "do not pin V8 old-space; Chromium's default heap is large enough for a 5-minute take"
    );
}

#[test]
fn webview_args_keep_prior_flags_and_the_app_list() {
    let none = webview_args(None);
    assert!(!none.is_empty(), "the WebView2 list must not be empty");
    assert!(none.contains("--disable-background-networking"));
    assert_eq!(none, WEBVIEW_ARGS);

    let merged = webview_args(Some("  prior-flag  "));
    assert!(
        merged.starts_with("prior-flag "),
        "a non-empty prior argument is kept in front"
    );
    assert!(merged.contains("--disable-background-networking"));

    assert_eq!(webview_args(Some("")), WEBVIEW_ARGS);
    assert_eq!(webview_args(Some("   ")), WEBVIEW_ARGS);
}

#[test]
fn webview_args_refuse_hostile_inherited_flags() {
    let all_blocked = webview_args(Some("--remote-debugging-port=9222 --disable-web-security"));
    assert_eq!(all_blocked, WEBVIEW_ARGS);
    assert!(!all_blocked.contains("remote-debugging"));

    let mixed = webview_args(Some("--enable-features=Fine --user-data-dir=C:\\tmp"));
    assert!(mixed.starts_with("--enable-features=Fine "));
    assert!(mixed.contains("--disable-background-networking"));
    assert!(!mixed.contains("user-data-dir"));

    let upper = webview_args(Some("--REMOTE-DEBUGGING-PORT=1"));
    assert_eq!(upper, WEBVIEW_ARGS);

    assert_eq!(
        blocked_webview_flag_count(Some("--remote-debugging-port=1 --fine --load-extension=x")),
        2
    );
    assert_eq!(blocked_webview_flag_count(Some("--fine")), 0);
    assert_eq!(blocked_webview_flag_count(None), 0);
    assert_eq!(blocked_webview_flag_count(Some("   ")), 0);
}

#[test]
fn webview_args_refuse_every_switch_spelling_m23() {
    // Chromium on Windows reads `--x`, `-x` and `/x` as the same switch.
    for hostile in [
        "-remote-debugging-port=9222",
        "/remote-debugging-port=9222",
        "/REMOTE-DEBUGGING-PIPE",
        "-user-data-dir=C:/tmp",
        "\"--load-extension=C:/a b\"",
        "\"--user-data-dir=C:/Users/x y/p\"",
    ] {
        assert_eq!(webview_args(Some(hostile)), WEBVIEW_ARGS, "{hostile}");
        assert_eq!(blocked_webview_flag_count(Some(hostile)), 1, "{hostile}");
    }
    // A near-miss name and a value that merely contains a blocked name pass.
    let kept = webview_args(Some(
        "--user-data-dir-not=1 --enable-features=remote-debugging-port",
    ));
    assert!(kept.starts_with("--user-data-dir-not=1 --enable-features=remote-debugging-port "));
    // A quoted value with spaces stays one flag.
    assert_eq!(
        split_webview_flags("--a=\"b c\" --d"),
        vec!["--a=\"b c\"", "--d"]
    );
}

#[test]
fn parses_hotkeys() {
    let sc = parse_shortcut("Ctrl + Alt + Space").expect("parses");
    assert_eq!(sc.key, Code::Space);

    let sc_f = parse_shortcut("Ctrl + Shift + F8").expect("parses F8");
    assert_eq!(sc_f.key, Code::F8);

    let sc_arrow = parse_shortcut("Alt + ArrowUp").expect("parses ArrowUp");
    assert_eq!(sc_arrow.key, Code::ArrowUp);

    let sc_punct = parse_shortcut("Ctrl + ;").expect("parses semicolon");
    assert_eq!(sc_punct.key, Code::Semicolon);

    let sc_nav = parse_shortcut("Ctrl + Home").expect("parses Home");
    assert_eq!(sc_nav.key, Code::Home);

    let sc_esc = parse_shortcut("Escape").expect("parses Escape");
    assert_eq!(sc_esc.key, Code::Escape);

    assert_eq!(parse_shortcut("Ctrl + Numpad4").unwrap().key, Code::Numpad4);
    assert_eq!(
        parse_shortcut("Ctrl + NumpadAdd").unwrap().key,
        Code::NumpadAdd
    );

    // Conflicting multiple non-modifier keys must be rejected, not silently overridden
    assert!(parse_shortcut("Ctrl + A + B").is_none());
    assert!(parse_shortcut("Ctrl + Alt + InvalidKeyName").is_none());
}

#[test]
fn is_shift_only_identifies_the_one_unsafe_modifier_combination() {
    assert!(is_shift_only(parse_shortcut("Shift + K").unwrap().mods));
    assert!(!is_shift_only(
        parse_shortcut("Ctrl + Shift + K").unwrap().mods
    ));
    assert!(!is_shift_only(parse_shortcut("Ctrl + K").unwrap().mods));
    assert!(!is_shift_only(parse_shortcut("Alt + K").unwrap().mods));
}

#[test]
fn only_the_run_entry_argument_keeps_the_control_panel_hidden_m28() {
    assert!(launched_by_autostart(["tamtama.exe", "--autostart"]));
    assert!(!launched_by_autostart(["tamtama.exe"]));
    assert!(!launched_by_autostart([
        "tamtama.exe",
        "--autostartx",
        "autostart"
    ]));
    assert!(!launched_by_autostart(Vec::<String>::new()));

    let main = include_str!("main.rs");
    let main = main
        .split(
            "#[cfg(test)]
mod tests",
        )
        .next()
        .unwrap_or(main);
    assert!(
        main.contains("Some(vec![AUTOSTART_ARG])"),
        "the Run entry must carry the argument"
    );
    let conf: serde_json::Value =
        serde_json::from_slice(include_bytes!("../tauri.conf.json")).unwrap();
    assert_eq!(
        conf["app"]["windows"][0]["visible"], false,
        "the control panel is created hidden and shown by setup"
    );
}

#[test]
fn system_shortcuts_are_reserved_and_ordinary_ones_are_not_m33() {
    let reserved = |text: &str| {
        let sc = parse_shortcut(text).unwrap();
        is_reserved_system_shortcut(sc.mods, sc.key)
    };
    for text in [
        "Ctrl + C",
        "Ctrl + V",
        "Ctrl + X",
        "Ctrl + Z",
        "Ctrl + A",
        "Ctrl + S",
        "Alt + F4",
        "Alt + Tab",
    ] {
        assert!(reserved(text), "{text} must be refused");
    }
    for text in [
        "Ctrl + Alt + Space",
        "Ctrl + Alt + C",
        "Ctrl + Shift + V",
        "Alt + C",
        "Ctrl + F4",
        "Win + C",
    ] {
        assert!(!reserved(text), "{text} must stay available");
    }
}

#[test]
fn app_manifest_schema_and_permissions_are_valid() {
    let manifest_bytes = include_bytes!("../tauri.conf.json");
    let manifest_json: serde_json::Value =
        serde_json::from_slice(manifest_bytes).expect("tauri.conf.json is valid JSON");
    assert_eq!(manifest_json["identifier"], "io.github.alighazwani.tamtama");

    let default_cap_bytes = include_bytes!("../capabilities/default.json");
    let default_cap_json: serde_json::Value =
        serde_json::from_slice(default_cap_bytes).expect("default.json is valid JSON");
    assert_eq!(default_cap_json["identifier"], "default");
}

#[test]
fn capability_json_files_parse() {
    let default_cap_bytes = include_bytes!("../capabilities/default.json");
    let default_cap_json: serde_json::Value =
        serde_json::from_slice(default_cap_bytes).expect("default.json is valid JSON");
    assert_eq!(default_cap_json["identifier"], "default");
}

#[test]
fn capability_files_scope_windows() {
    let menu: serde_json::Value =
        serde_json::from_slice(include_bytes!("../capabilities/menu.json"))
            .expect("menu.json is valid JSON");
    assert_eq!(menu["windows"], serde_json::json!(["menu"]));
    let perms = menu["permissions"].as_array().expect("permissions array");
    let joined: String = perms
        .iter()
        .filter_map(|p| p.as_str())
        .collect::<Vec<_>>()
        .join(",");
    assert!(
        !joined.contains("allow-inject-text"),
        "menu must not receive inject_text"
    );
    assert!(
        !joined.contains("allow-inject-enter"),
        "menu must not receive inject_enter"
    );
    assert!(
        joined.contains("allow-is-widget-visible"),
        "menu boots by calling is_widget_visible"
    );

    // The WIDGET window owns every delivery command -- paste, typed
    // fallback, the opt-in auto-Enter suffix, clipboard read for the
    // restore, and the focus-target capture -- because voice.js (the only
    // caller) is loaded there and nowhere else. The control panel holds
    // none of them: it never delivers a take, and granting unused
    // injection commands to a webview that only renders forms widens the
    // blast radius of a renderer compromise for nothing. It keeps
    // write-clipboard (the recents "copy" action uses it).
    let widget_caps: serde_json::Value =
        serde_json::from_slice(include_bytes!("../capabilities/widget.json"))
            .expect("widget.json is valid JSON");
    assert_eq!(widget_caps["windows"], serde_json::json!(["widget"]));
    let widget_perms = widget_caps["permissions"]
        .as_array()
        .expect("permissions array");
    let widget_joined: String = widget_perms
        .iter()
        .filter_map(|p| p.as_str())
        .collect::<Vec<_>>()
        .join(",");
    for grant in [
        "allow-inject-paste",
        "allow-inject-text",
        "allow-inject-enter",
        "allow-paste-text-for-target",
        "allow-read-clipboard",
        "allow-capture-active-target",
    ] {
        assert!(widget_joined.contains(grant), "widget must hold {grant}");
    }

    let main_caps: serde_json::Value =
        serde_json::from_slice(include_bytes!("../capabilities/main.json"))
            .expect("main.json is valid JSON");
    assert_eq!(main_caps["windows"], serde_json::json!(["main"]));
    let main_perms = main_caps["permissions"]
        .as_array()
        .expect("permissions array");
    let main_joined: String = main_perms
        .iter()
        .filter_map(|p| p.as_str())
        .collect::<Vec<_>>()
        .join(",");
    for grant in [
        "allow-inject-paste",
        "allow-inject-text",
        "allow-inject-enter",
        "allow-paste-text-for-target",
        "allow-read-clipboard",
        "allow-capture-active-target",
    ] {
        assert!(
            !main_joined.contains(grant),
            "main must NOT hold {grant} (delivery is widget-only)"
        );
    }
    assert!(
        main_joined.contains("allow-write-clipboard"),
        "main keeps write-clipboard for the recents copy action"
    );

    let default: serde_json::Value =
        serde_json::from_slice(include_bytes!("../capabilities/default.json"))
            .expect("default.json is valid JSON");
    assert_ne!(
        default["windows"],
        serde_json::json!(["main", "widget", "menu"])
    );
}

#[test]
fn menu_capability_cannot_emit_privileged_widget_events() {
    // S-1: core:default grants allow-emit/allow-emit-to app-wide, so the
    // menu webview could fire 'widget-toggle-record' and have the widget --
    // which holds transcribe/inject/update-config -- act on its behalf. The
    // menu must be denied raw event emission and reach those actions only
    // through explicitly scoped menu-* commands.
    let menu: serde_json::Value =
        serde_json::from_slice(include_bytes!("../capabilities/menu.json"))
            .expect("menu.json is valid JSON");
    let perms = menu["permissions"].as_array().expect("permissions array");
    let joined: String = perms
        .iter()
        .filter_map(|p| p.as_str())
        .collect::<Vec<_>>()
        .join(",");
    assert!(
        joined.contains("core:event:deny-emit"),
        "menu must not be able to emit events"
    );
    assert!(
        joined.contains("core:event:deny-emit-to"),
        "menu must not be able to emit-to events"
    );
    assert!(
        !joined.contains("core:event:allow-emit")
            && !joined.contains("allow-emit,")
            && !joined.contains(",allow-emit")
            && joined.contains("deny-emit"),
        "menu's only emit permission must be the deny"
    );
    // The three menu actions are explicit scoped commands, not loose events.
    for cmd in [
        "allow-menu-toggle-record",
        "allow-menu-set-mode",
        "allow-menu-reset-widget-position",
    ] {
        assert!(joined.contains(cmd), "menu must be granted {cmd}");
    }
    // The menu still holds no command that directly performs the privileged
    // work -- it only requests it through the scoped commands above.
    for denied in [
        "allow-inject-text",
        "allow-inject-enter",
        "allow-paste-text-for-target",
        "allow-transcribe",
        "allow-update-config",
    ] {
        assert!(!joined.contains(denied), "menu must not hold {denied}");
    }
}

/// H6: the audited permission set of each window, spelled out. The tests
/// above are deny-lists of a few names, so a NEW grant (or a restored
/// `core:default`) passed them silently; this one fails on any difference,
/// in either direction, and a change has to be made here on purpose.
fn permissions_of(capability: &[u8]) -> Vec<String> {
    let json: serde_json::Value =
        serde_json::from_slice(capability).expect("capability file is valid JSON");
    let mut perms: Vec<String> = json["permissions"]
        .as_array()
        .expect("permissions array")
        .iter()
        .map(|p| p.as_str().expect("permission is a string").to_string())
        .collect();
    perms.sort();
    perms
}

fn sorted(expected: &[&str]) -> Vec<String> {
    let mut v: Vec<String> = expected.iter().map(|s| s.to_string()).collect();
    v.sort();
    v
}

#[test]
fn each_window_holds_exactly_its_audited_permission_set_h6() {
    assert_eq!(
        permissions_of(include_bytes!("../capabilities/main.json")),
        sorted(&[
            "core:event:default",
            "core:window:allow-start-dragging",
            "core:window:allow-internal-toggle-maximize",
            "allow-get-config",
            "allow-acknowledge-load-warning",
            "allow-update-config",
            "allow-clear-recents",
            "allow-correct-recent",
            "allow-add-vocabulary-terms",
            "allow-reset-config",
            "allow-confirm-ai-endpoint",
            "allow-open-data-dir",
            "allow-open-key-page",
            "allow-open-releases-page",
            "allow-voice-status",
            "allow-test-connection",
            "allow-auto-check-connection",
            "allow-test-service-connection",
            "allow-show-widget",
            "allow-hide-widget",
            "allow-is-widget-visible",
            "allow-hide-main",
            "allow-minimize-main",
            "allow-maximize-main",
            "allow-set-autostart",
            "allow-exit-app",
            "allow-write-clipboard",
            "allow-seen-app-names",
        ]),
        "main window permissions changed"
    );
    assert_eq!(
        permissions_of(include_bytes!("../capabilities/widget.json")),
        sorted(&[
            "core:event:default",
            "core:window:allow-start-dragging",
            "allow-get-config",
            "allow-update-config",
            "allow-voice-status",
            "allow-transcribe",
            "allow-stt-stream-start",
            "allow-stt-stream-chunk",
            "allow-stt-stream-finish",
            "allow-stt-stream-cancel",
            "allow-cancel-transcription",
            "allow-get-widget-position",
            "allow-set-widget-size",
            "allow-set-widget-bounds",
            "allow-set-widget-ring",
            "allow-hide-widget",
            "allow-show-main",
            "allow-read-clipboard",
            "allow-write-clipboard",
            "allow-clipboard-snapshot",
            "allow-clipboard-restore",
            "allow-clipboard-discard",
            "allow-inject-paste",
            "allow-inject-text",
            "allow-inject-enter",
            "allow-paste-text-for-target",
            "allow-cancel-injection",
            "allow-set-cancel-hotkey",
            "allow-capture-active-target",
            "allow-capture-take-target",
            "allow-command-begin",
            "allow-command-apply",
            "allow-command-cancel",
            "allow-debug-log",
        ]),
        "widget window permissions changed"
    );
    assert_eq!(
        permissions_of(include_bytes!("../capabilities/menu.json")),
        sorted(&[
            "core:event:allow-listen",
            "core:event:allow-unlisten",
            "core:event:deny-emit",
            "core:event:deny-emit-to",
            "allow-get-config",
            "allow-is-widget-visible",
            "allow-write-clipboard",
            "allow-show-main",
            "allow-hide-widget",
            "allow-show-widget",
            "allow-hide-menu",
            "allow-exit-app",
            "allow-menu-toggle-record",
            "allow-menu-cancel-take",
            "allow-menu-set-mode",
            "allow-menu-reset-widget-position",
        ]),
        "menu window permissions changed"
    );
    assert!(
        permissions_of(include_bytes!("../capabilities/default.json")).is_empty(),
        "the placeholder capability must grant nothing"
    );
}

#[test]
fn no_capability_names_a_window_outside_its_own_h6() {
    for (file, windows) in [
        (&include_bytes!("../capabilities/main.json")[..], "main"),
        (&include_bytes!("../capabilities/widget.json")[..], "widget"),
        (&include_bytes!("../capabilities/menu.json")[..], "menu"),
    ] {
        let json: serde_json::Value = serde_json::from_slice(file).unwrap();
        assert_eq!(json["windows"], serde_json::json!([windows]));
    }
}

#[test]
fn build_rs_lists_app_manifest_commands() {
    let src = include_str!("../build.rs");
    assert!(
        src.contains("AppManifest::new().commands"),
        "deny-by-default requires AppManifest::commands"
    );
    for cmd in [
        "get_config",
        "inject_text",
        "inject_enter",
        "paste_text_for_target",
        "read_clipboard",
        "write_clipboard",
        "update_config",
        "capture_active_target",
    ] {
        assert!(src.contains(&format!("\"{cmd}\"")), "missing {cmd}");
    }
}

#[test]
fn every_manifest_command_is_granted_and_every_grant_is_a_manifest_command() {
    // F4-06 parity tripwire. Forward direction (capability names a
    // command missing from build.rs) also fails the build itself with
    // "Permission not found" -- this test restates it cheaply. The
    // reverse direction is the one nothing else catches: a command left
    // in the AppManifest that no capability grants is dead IPC surface
    // (the show_menu case, ledger R-13), and an orphaned generated
    // permissions/autogenerated/*.toml is how that drift first shows up.
    let build = include_str!("../build.rs");
    let start = build.find("commands(&[").expect("AppManifest command list");
    let end = start + build[start..].find("])").expect("list closes");
    let manifest_cmds: Vec<String> = build[start..end]
        .split('"')
        .skip(1)
        .step_by(2)
        .map(str::to_string)
        .collect();
    assert!(
        !manifest_cmds.is_empty(),
        "the AppManifest command list must not parse empty"
    );

    let caps_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
    let mut granted: Vec<String> = Vec::new();
    for cap in ["default", "main", "widget", "menu"] {
        let bytes = std::fs::read(caps_dir.join(format!("{cap}.json")))
            .unwrap_or_else(|e| panic!("{cap}.json must be readable: {e}"));
        let json: serde_json::Value =
            serde_json::from_slice(&bytes).unwrap_or_else(|e| panic!("{cap}.json: {e}"));
        for perm in json["permissions"].as_array().expect("permissions array") {
            let Some(name) = perm.as_str() else {
                continue;
            };
            if let Some(cmd) = name.strip_prefix("allow-") {
                granted.push(cmd.replace('-', "_"));
            }
        }
    }

    for cmd in &granted {
        assert!(
            manifest_cmds.contains(cmd),
            "capability grants '{cmd}' but build.rs does not list it"
        );
    }
    for cmd in &manifest_cmds {
        assert!(
            granted.contains(cmd),
            "build.rs lists '{cmd}' but no capability grants it -- dead IPC surface"
        );
    }
}

#[test]
fn every_autogenerated_permission_toml_names_a_live_command_hsa_008() {
    // HSA-008: tauri-build generates one permissions/autogenerated/*.toml
    // per manifest command and never cleans orphans -- the FA batch's
    // deleted data_dir/process_text and a never-existing zz_fake_command
    // survived as stale TOMLs that read as real capability during
    // audits. A generated TOML naming a command build.rs does not list
    // is exactly that drift.
    let build = include_str!("../build.rs");
    let start = build.find("commands(&[").expect("AppManifest command list");
    let end = start + build[start..].find("])").expect("list closes");
    let manifest_cmds: Vec<String> = build[start..end]
        .split('"')
        .skip(1)
        .step_by(2)
        .map(str::to_string)
        .collect();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("permissions/autogenerated");
    let entries = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("permissions/autogenerated must be readable: {e}"));
    let mut checked = 0;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let Some(cmd) = name.strip_suffix(".toml") else {
            continue;
        };
        checked += 1;
        assert!(
                manifest_cmds.contains(&cmd.to_string()),
                "permissions/autogenerated/{name} names command '{cmd}' that build.rs does not list -- stale permission TOML"
            );
    }
    assert!(
        checked > 0,
        "the autogenerated directory must not parse empty"
    );
}

#[test]
fn invoke_handler_registers_read_clipboard() {
    let src = include_str!("main.rs");
    let handler = src
        .split(".invoke_handler(tauri::generate_handler![")
        .nth(1)
        .expect("invoke_handler must exist");
    let handler_body = &handler[..handler.find("])").expect("handler closes")];
    assert!(
        handler_body.contains("window::read_clipboard"),
        "invoke_handler must register window::read_clipboard"
    );
}

#[test]
fn invoke_handler_registers_paste_text_for_target() {
    // DSS-06: the paste route asks this command which text is safe for
    // the live target; an unregistered command would make every paste
    // fall back to the single-line path.
    let src = include_str!("main.rs");
    let handler = src
        .split(".invoke_handler(tauri::generate_handler![")
        .nth(1)
        .expect("invoke_handler must exist");
    let handler_body = &handler[..handler.find("])").expect("handler closes")];
    assert!(
        handler_body.contains("window::paste_text_for_target"),
        "invoke_handler must register window::paste_text_for_target"
    );
}

#[test]
fn invoke_handler_registers_debug_log() {
    let src = include_str!("main.rs");
    let handler = src
        .split(".invoke_handler(tauri::generate_handler![")
        .nth(1)
        .expect("invoke_handler must exist");
    let handler_body = &handler[..handler.find("])").expect("handler closes")];
    assert!(
        handler_body.contains("debug_log"),
        "invoke_handler must register debug_log"
    );
    // The widget's field diagnostics (auto-stop gate state) reach the log
    // through this command; it is bounded to 300 chars in the handler.
    let prod = src.split("#[cfg(test)]\nmod tests").next().unwrap_or(src);
    assert!(
        prod.contains("fn debug_log(line: String)"),
        "debug_log must take a plain String"
    );
}

#[test]
fn generate_handler_registers_every_manifest_command_and_nothing_else_f16_68() {
    // F16-68: the capability<->manifest tripwire above (F4-06) plus the
    // build's own "Permission not found" cover manifest<->capabilities.
    // This closes the third edge: a command the manifest lists and a
    // capability grants but generate_handler! forgot to register is a
    // granted-but-dead permission no runtime error ever surfaces.
    let build = include_str!("../build.rs");
    let start = build.find("commands(&[").expect("AppManifest command list");
    let end = start + build[start..].find("])").expect("list closes");
    let manifest_cmds: Vec<String> = build[start..end]
        .split('"')
        .skip(1)
        .step_by(2)
        .map(str::to_string)
        .collect();

    let src = include_str!("main.rs");
    let handler = src
        .split(".invoke_handler(tauri::generate_handler![")
        .nth(1)
        .expect("invoke_handler must exist");
    let body = &handler[..handler.find("])").expect("handler closes")];
    // Entries are paths like `config::get_config` or bare `debug_log`;
    // the command name is the last path segment.
    let registered: Vec<String> = body
        .lines()
        .map(|l| l.trim().trim_end_matches(','))
        .filter(|l| !l.is_empty() && !l.starts_with("//"))
        .map(|l| l.rsplit("::").next().unwrap_or(l).to_string())
        .collect();

    assert!(
        !registered.is_empty(),
        "the generate_handler list must not parse empty"
    );
    for cmd in &manifest_cmds {
        assert!(
                registered.contains(cmd),
                "build.rs lists '{cmd}' and a capability grants it, but generate_handler! does not register it -- dead grant"
            );
    }
    for cmd in &registered {
        assert!(
                manifest_cmds.contains(cmd),
                "generate_handler! registers '{cmd}' but build.rs does not list it -- unlisted IPC surface"
            );
    }
}

#[test]
fn tray_is_built_in_rust_not_declared_twice_in_the_manifest() {
    let manifest: serde_json::Value = serde_json::from_slice(include_bytes!("../tauri.conf.json"))
        .expect("tauri.conf.json is valid JSON");
    assert!(
        manifest.pointer("/app/trayIcon").is_none(),
        "a config trayIcon plus TrayIconBuilder would show two notification-area entries"
    );
    let tray = include_str!("tray.rs");
    assert!(
        tray.contains(".icon("),
        "the programmatic tray must set the app icon"
    );
    assert!(tray.contains("TrayIconBuilder::with_id(\"tamtama-tray\")"));
}

#[test]
fn tray_right_click_calls_show_menu() {
    let src = include_str!("tray.rs");
    assert!(
        src.contains("window::show_menu_at"),
        "tray right-click must call the clamped show_menu path"
    );
}

#[test]
fn webview_browser_accelerators_are_turned_off() {
    let window = include_str!("window/webview2.rs");
    assert!(
        window.contains("SetAreBrowserAcceleratorKeysEnabled(false)"),
        "Ctrl++ is a WebView2 accelerator key; zoomHotkeysEnabled false does not clear it"
    );
    assert!(
        window.contains("SetIsZoomControlEnabled(false)"),
        "ZoomFactor must stay off even if accelerator keys are re-enabled later"
    );
    let main = include_str!("main.rs");
    let main = main.split("#[cfg(test)]\nmod tests").next().unwrap_or(main);
    assert!(
        main.contains("disable_browser_page_zoom"),
        "setup must apply the WebView2 chrome to every window"
    );
    assert!(
        main.contains("sync_widget_z_order"),
        "setup must keep the widget out of the topmost band while the panel is open"
    );
}

#[test]
fn the_tray_menu_hides_on_focus_loss_and_is_never_destroyed_m27() {
    let main = include_str!("main.rs");
    let main = main.split("#[cfg(test)]\nmod tests").next().unwrap_or(main);
    let start = main
        .find("} else if window.label() == \"menu\" {")
        .expect("on_window_event handles the menu window");
    let arm = &main[start
        ..main[start..]
            .find(".setup(")
            .map_or(main.len(), |i| start + i)];
    assert!(arm.contains("WindowEvent::CloseRequested"));
    assert!(arm.contains("api.prevent_close()"));
    assert!(arm.contains("WindowEvent::Focused(false)"));
    assert_eq!(arm.matches("window.hide()").count(), 2);
}

#[test]
fn webview2_auto_allows_only_the_microphone_on_main_and_widget() {
    let window = include_str!("window/webview2.rs");
    assert!(
        window.contains("PermissionRequested"),
        "WebView2 cannot host its Allow UI on the 50px widget"
    );
    assert!(window.contains("COREWEBVIEW2_PERMISSION_KIND_MICROPHONE"));
    assert!(window.contains("COREWEBVIEW2_PERMISSION_STATE_ALLOW"));
    // L9: only the microphone is auto-granted; clipboard read prompts.
    let window_prod = window
        .split("#[cfg(test)]\nmod tests")
        .next()
        .unwrap_or(window);
    assert!(
        !window_prod.contains("COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ"),
        "clipboard read must not be auto-granted (L9)"
    );
    assert!(
        window.contains("grant_webview_permissions"),
        "same with_webview path as zoom disable"
    );
    let main = include_str!("main.rs");
    let main = main.split("#[cfg(test)]\nmod tests").next().unwrap_or(main);
    assert!(
        main.contains("grant_webview_permissions"),
        "setup must grant the mic on main and widget"
    );
    let grant_at = window
        .find("fn grant_webview_permissions")
        .expect("grant_webview_permissions");
    let grant_fn = window[grant_at..].split("\npub fn ").next().unwrap_or("");
    assert!(
        !grant_fn.contains("show_main"),
        "permission handling must not call show_main"
    );
}

#[test]
fn web_log_rate_admits_a_burst_of_20_and_sheds_the_rest() {
    let t0 = Instant::now();
    let mut rate = WebLogRate::new(t0);
    let admitted = (0..25).filter(|_| rate.allow(t0)).count();
    assert_eq!(
        admitted, 20,
        "the 20-token burst admits exactly 20 and sheds the rest"
    );
    assert!(!rate.allow(t0), "the 21st call in the burst is shed");
}

#[test]
fn web_log_rate_refills_10_tokens_per_elapsed_second() {
    let t0 = Instant::now();
    let mut rate = WebLogRate::new(t0);
    for _ in 0..20 {
        assert!(rate.allow(t0));
    }
    assert!(
        !rate.allow(t0 + Duration::from_millis(999)),
        "the window has not elapsed yet, nothing refills early"
    );
    let admitted = (0..15)
        .filter(|_| rate.allow(t0 + Duration::from_millis(1000)))
        .count();
    assert_eq!(admitted, 10, "one elapsed second refills exactly 10 tokens");
}

#[test]
fn web_log_rate_refills_fractionally_across_the_window() {
    let t0 = Instant::now();
    let mut rate = WebLogRate::new(t0);
    for _ in 0..20 {
        rate.allow(t0);
    }
    let admitted = (0..25)
        .filter(|_| rate.allow(t0 + Duration::from_millis(1500)))
        .count();
    assert_eq!(
        admitted, 15,
        "1.5 elapsed seconds at 10/s refills 15 tokens"
    );
}

#[test]
fn web_log_rate_refill_saturates_instead_of_underflowing_after_a_long_idle() {
    let t0 = Instant::now();
    let mut rate = WebLogRate::new(t0);
    for _ in 0..20 {
        rate.allow(t0);
    }
    let admitted = (0..25)
        .filter(|_| rate.allow(t0 + Duration::from_secs(100)))
        .count();
    assert_eq!(
        admitted, 20,
        "a long idle grants a full fresh burst, never a u32 underflow"
    );
}

#[test]
fn bounded_web_line_strips_cr_lf_anywhere() {
    assert_eq!(
        bounded_web_line("gate\r\narmed\nframes=12"),
        "gatearmedframes=12"
    );
    assert_eq!(bounded_web_line("no newlines"), "no newlines");
}

#[test]
fn bounded_web_line_caps_at_300_chars() {
    let long = "x".repeat(400);
    assert_eq!(bounded_web_line(&long).chars().count(), 300);
}

#[test]
fn bounded_web_line_counts_characters_not_bytes() {
    let arabic = "أ".repeat(350);
    let bounded = bounded_web_line(&arabic);
    assert_eq!(bounded.chars().count(), 300);
    assert_eq!(
        bounded.len(),
        600,
        "300 chars of a 2-byte script = 600 bytes"
    );
}

// F-68: a taken default moves to the next free default; a shortcut the user
// picked is never replaced.
#[test]
fn a_taken_default_hotkey_falls_back_to_the_next_default() {
    assert_eq!(
        default_hotkey_fallbacks("Win + Alt + Space"),
        vec!["Ctrl + Alt + Space", "Ctrl + Alt + Backquote"]
    );
    // The previous default, as saved by earlier builds, in any spelling.
    assert_eq!(
        default_hotkey_fallbacks("Ctrl+Alt+Space"),
        vec!["Win + Alt + Space", "Ctrl + Alt + Backquote"]
    );
    assert_eq!(
        default_hotkey_fallbacks("alt + ctrl + space"),
        vec!["Win + Alt + Space", "Ctrl + Alt + Backquote"]
    );
}

#[test]
fn a_hotkey_the_user_picked_is_never_replaced() {
    for picked in [
        "Ctrl + Shift + F8",
        "Alt + Space",
        "Win + Space",
        "nonsense",
        "",
    ] {
        assert!(default_hotkey_fallbacks(picked).is_empty(), "{picked}");
    }
}

#[test]
fn every_default_hotkey_is_registrable() {
    for hotkey in crate::config::DEFAULT_HOTKEY_CHAIN {
        let sc = parse_shortcut(hotkey).expect(hotkey);
        assert!(!sc.mods.is_empty(), "{hotkey}");
        assert!(!is_reserved_system_shortcut(sc.mods, sc.key), "{hotkey}");
    }
    assert_eq!(
        crate::config::DEFAULT_HOTKEY_CHAIN[0],
        crate::config::DEFAULT_HOTKEY
    );
}

// R-40: update_config holds write_tx and then takes HOTKEY_BIND_LOCK (and
// blocks on the main thread inside register). The fallback bind took them
// in the opposite order, on the main thread, inside setup. Lock rule: the
// main thread never takes write_tx or HOTKEY_BIND_LOCK, and every path
// takes write_tx before HOTKEY_BIND_LOCK.
#[test]
fn the_fallback_hotkey_bind_keeps_the_lock_order_and_leaves_the_main_thread_r40() {
    let src = include_str!("main.rs");
    let prod = src.split("#[cfg(test)]").next().unwrap_or("");
    let bind = prod
        .split("fn bind_free_default_hotkey")
        .nth(1)
        .expect("bind_free_default_hotkey exists")
        .split("\npub fn rebind_voice_hotkey")
        .next()
        .unwrap();
    assert!(
        !bind.contains("core.config.save(") && bind.contains("core.config.save_with("),
        "the fallback must save through save_with, registering inside before_commit"
    );
    let before_commit = bind.split("save_with(").nth(1).unwrap();
    let lock_at = before_commit
        .find("HOTKEY_BIND_LOCK")
        .expect("lock inside before_commit");
    assert!(lock_at < before_commit.find("register_voice_hotkey").unwrap());

    let setup_call = prod
        .split("if let Err(e) = &first {")
        .nth(1)
        .expect("setup's fallback branch")
        .split("set_hotkey_ok(app.handle(), bound);")
        .next()
        .unwrap();
    let spawn_at = setup_call
        .find("std::thread::spawn")
        .expect("the fallback runs off the main thread");
    assert!(spawn_at < setup_call.find("bind_free_default_hotkey").unwrap());
}
