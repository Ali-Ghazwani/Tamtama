// Tamtama desktop app.
//
// Standalone push-to-talk voice dictation and transformation with dual-window interface.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// Force every unsafe operation to sit inside an explicit `unsafe {}` block,
// even within an `unsafe fn`. Keeps the blast radius of `unsafe` visible and
// reviewable instead of letting a future `unsafe fn` body hide operations.
#![deny(unsafe_op_in_unsafe_fn)]

mod ai;
mod app_style;
mod cancel_hotkey;
mod command;
mod config;
mod dpapi;
mod learn;
mod log;
mod panic_report;
mod replace;
mod stt_stream;
mod tray;
mod voice;
mod window;

use std::sync::Arc;

use tauri::{AppHandle, Emitter, Manager, Runtime};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

pub struct Core {
    pub config: Arc<config::Settings>,
    /// Built once: a client per call meant a fresh TLS handshake per dictation.
    pub ai: ai::AiClient,
    /// Whether the push-to-talk shortcut is currently registered with Windows.
    /// Interior mutability is required: `app.manage` runs before the first bind.
    pub hotkey_ok: std::sync::atomic::AtomicBool,
    /// Set when the default shortcut was taken at startup and the app moved
    /// to the next default on its own: the shortcut it moved away from, so
    /// the control panel can say what happened.
    pub hotkey_replaced_from: std::sync::Mutex<Option<String>>,
    /// Feature C: false when the command shortcut is set and Windows refused it.
    pub command_hotkey_ok: std::sync::atomic::AtomicBool,
}

fn show_main_window<R: Runtime>(app: &AppHandle<R>) {
    window::present_main(app);
}

/// The argument the Windows Run entry passes (M28). "Start with Windows"
/// promises a launch to the tray: with it the control panel stays hidden and
/// only the widget and the tray icon appear.
pub const AUTOSTART_ARG: &str = "--autostart";

/// True when this process (or a second instance forwarding its arguments) was
/// started by the Run entry and not by the user.
pub fn launched_by_autostart<S: AsRef<str>>(args: impl IntoIterator<Item = S>) -> bool {
    args.into_iter().any(|a| a.as_ref() == AUTOSTART_ARG)
}

const WEBVIEW_ARGS: &str = concat!(
    "--disable-background-networking ",
    "--disable-component-update ",
    "--disable-sync ",
    "--disable-domain-reliability ",
    "--no-first-run ",
    "--no-default-browser-check ",
    "--disable-features=msSmartScreenProtection,msWebOOUI,msPdfOOUI,EdgeCollections,Translate,OptimizationGuideModelDownloading",
);

// Inherited WebView2 flags that would hand a hostile launcher the privileged
// webviews: remote debugging exposes the renderer (and with it every granted
// IPC command) over a local port; --disable-web-security and friends dissolve
// the same-origin boundary; a foreign profile dir or an extension load runs
// launcher-chosen code in-process. Unknown benign flags still pass through --
// the passthrough stays deliberate, only the known-dangerous ones are refused.
const BLOCKED_INHERITED_WEBVIEW_FLAGS: [&str; 8] = [
    "--remote-debugging-port",
    "--remote-debugging-pipe",
    "--remote-allow-origins",
    "--disable-web-security",
    "--allow-file-access-from-files",
    "--allow-running-insecure-content",
    "--user-data-dir",
    "--load-extension",
];

/// Splits an inherited argument string into flags the way a Windows command
/// line does: on whitespace outside double quotes, so `"--user-data-dir=C: b"`
/// stays one flag instead of two harmless-looking halves.
fn split_webview_flags(args: &str) -> Vec<&str> {
    let mut flags = Vec::new();
    let mut start: Option<usize> = None;
    let mut in_quotes = false;
    for (i, c) in args.char_indices() {
        match c {
            '"' => {
                in_quotes = !in_quotes;
                start.get_or_insert(i);
            }
            c if c.is_whitespace() && !in_quotes => {
                if let Some(from) = start.take() {
                    flags.push(&args[from..i]);
                }
            }
            _ => {
                start.get_or_insert(i);
            }
        }
    }
    if let Some(from) = start {
        flags.push(&args[from..]);
    }
    flags
}

/// The switch name Chromium would parse out of one flag: quotes dropped, one
/// prefix removed (`--`, `-` or, on Windows, `/`), cut at `=`, ASCII-lowered
/// (M23: the old check matched the `--` spelling only).
fn webview_flag_name(flag: &str) -> String {
    let unquoted: String = flag.chars().filter(|c| *c != '"').collect();
    let after_prefix = ["--", "-", "/"]
        .iter()
        .find_map(|prefix| unquoted.strip_prefix(prefix))
        .unwrap_or(&unquoted);
    after_prefix
        .split('=')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn inherited_webview_flag_is_safe(flag: &str) -> bool {
    let name = webview_flag_name(flag);
    !BLOCKED_INHERITED_WEBVIEW_FLAGS
        .iter()
        .any(|blocked| name == blocked.trim_start_matches('-'))
}

/// How many inherited flags the blocklist refuses.
pub fn blocked_webview_flag_count(existing: Option<&str>) -> usize {
    existing
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|prior| {
            split_webview_flags(prior)
                .into_iter()
                .filter(|flag| !inherited_webview_flag_is_safe(flag))
                .count()
        })
        .unwrap_or(0)
}

pub fn webview_args(existing: Option<&str>) -> String {
    match existing.map(str::trim).filter(|s| !s.is_empty()) {
        Some(prior) => {
            let mut merged: String = split_webview_flags(prior)
                .into_iter()
                .filter(|flag| inherited_webview_flag_is_safe(flag))
                .collect::<Vec<_>>()
                .join(" ");
            if !merged.is_empty() {
                merged.push(' ');
            }
            merged.push_str(WEBVIEW_ARGS);
            merged
        }
        None => WEBVIEW_ARGS.to_string(),
    }
}

/// Records whether the shortcut is bound, for `voice_status` to report.
pub fn set_hotkey_ok<R: Runtime>(app: &AppHandle<R>, ok: bool) {
    if let Some(core) = app.try_state::<Core>() {
        core.hotkey_ok
            .store(ok, std::sync::atomic::Ordering::Relaxed);
    }
}

/// True when `mods` is exactly Shift and nothing else -- the one modifier
/// combination unsafe to register as a global hotkey. A global shortcut
/// registers at the OS level, ahead of every app: Shift alone would
/// intercept every capitalised character and symbol the user ever types
/// anywhere, system-wide. Ctrl, Alt and Win do not carry that same
/// collision because ordinary typing does not hold them.
fn is_shift_only(mods: Modifiers) -> bool {
    mods == Modifiers::SHIFT
}

/// M33: combinations the voice hotkey must not take. A global shortcut is
/// registered ahead of every app, so one of these would remove copy, paste,
/// cut, undo, select-all, save, "close window" or the task switcher from the
/// whole system. The recorder refuses the same list (src/core/hotkey-rules.js).
fn is_reserved_system_shortcut(mods: Modifiers, key: Code) -> bool {
    (mods == Modifiers::CONTROL
        && matches!(
            key,
            Code::KeyC | Code::KeyV | Code::KeyX | Code::KeyZ | Code::KeyA | Code::KeyS
        ))
        || (mods == Modifiers::ALT && matches!(key, Code::F4 | Code::Tab))
}

pub fn register_voice_hotkey<R: Runtime>(app: &AppHandle<R>, hotkey: &str) -> Result<(), String> {
    let sc = validated_shortcut(hotkey)?;
    app.global_shortcut()
        .register(sc)
        .map_err(|e| e.to_string())
}

/// The rules every global shortcut of this app follows: it parses, has a
/// modifier other than Shift alone, and is not a standard Windows shortcut.
pub fn validated_shortcut(hotkey: &str) -> Result<Shortcut, String> {
    let sc = parse_shortcut(hotkey).ok_or_else(|| format!("{hotkey:?} is not a shortcut"))?;
    if sc.mods.is_empty() {
        return Err(
            "Voice hotkey requires at least one modifier key (Ctrl, Alt, Shift, or Win)".into(),
        );
    }
    if is_shift_only(sc.mods) {
        return Err(
            "Shift alone would intercept ordinary typing system-wide -- combine it with Ctrl, Alt, or Win.".into(),
        );
    }
    if is_reserved_system_shortcut(sc.mods, sc.key) {
        return Err(format!(
            "{hotkey} is a standard Windows shortcut (copy, paste, close window...). Choose another."
        ));
    }
    Ok(sc)
}

/// Serializes every change of the registered voice hotkey, so the watchdog's
/// retry (M11) and a rebind from Settings cannot interleave and leave two
/// combinations registered.
///
/// Lock rule (R-40): take `Settings::write_tx` (inside `save_with`) BEFORE
/// this lock, never after; and never take either on the main thread --
/// `register` blocks on the main thread while a worker holds them.
pub(crate) static HOTKEY_BIND_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// M11: a combination that was busy at boot (another app held it, or the
/// previous instance was still exiting) used to stay dead for the session.
/// Called from the 5 s watchdog: while the hotkey is not bound, try the
/// configured one again and tell the windows when it succeeds. A hotkey that
/// cannot be parsed or is refused by `register_voice_hotkey` simply keeps
/// failing here, quietly.
pub fn retry_voice_hotkey_if_unbound<R: Runtime>(app: &AppHandle<R>) {
    let Some(core) = app.try_state::<Core>() else {
        return;
    };
    let _guard = HOTKEY_BIND_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if core.hotkey_ok.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let hotkey = core.config.get().voice.hotkey.clone();
    if register_voice_hotkey(app, &hotkey).is_ok() {
        set_hotkey_ok(app, true);
        log::info(&format!("registered voice hotkey {hotkey:?} on retry"));
        let _ = app.emit("tamtama://config", ());
    }
}

/// F-68: the defaults to try, in order, when `configured` could not be
/// registered. Empty unless `configured` is itself one of the defaults (in
/// any spelling): a shortcut the user picked is never replaced.
pub fn default_hotkey_fallbacks(configured: &str) -> Vec<&'static str> {
    let Some(current) = parse_shortcut(configured) else {
        return Vec::new();
    };
    let chain = config::DEFAULT_HOTKEY_CHAIN;
    if !chain.iter().any(|d| parse_shortcut(d) == Some(current)) {
        return Vec::new();
    }
    chain
        .into_iter()
        .filter(|d| parse_shortcut(d) != Some(current))
        .collect()
}

/// F-68: at startup, when the configured default is taken by another
/// program, bind the next free default and save it, so push-to-talk works on
/// first run. Returns the shortcut now bound. A candidate is kept only if it
/// was saved: otherwise the settings would name a shortcut that is not bound.
fn bind_free_default_hotkey<R: Runtime>(app: &AppHandle<R>, configured: &str) -> Option<String> {
    let core = app.try_state::<Core>()?;
    for candidate in default_hotkey_fallbacks(configured) {
        if core.config.saves_refused() {
            // R-48: the save would be refused (unread load warning). Bind
            // and adopt the fallback in memory; it is written once the
            // warning is acknowledged. The bind lock is released before
            // set_hotkey_in_memory takes write_tx (R-40 order).
            let bound = {
                let _guard = HOTKEY_BIND_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                register_voice_hotkey(app, candidate).is_ok()
            };
            if !bound {
                continue;
            }
            core.config.set_hotkey_in_memory(candidate);
        } else {
            // R-40: register inside before_commit, i.e. write_tx first and
            // HOTKEY_BIND_LOCK second -- the order update_config's rebind
            // uses. The reverse order could deadlock against it.
            let registered = std::cell::Cell::new(false);
            let patch = serde_json::json!({ "voice": { "hotkey": candidate } });
            let saved = core.config.save_with(patch, |_, _| {
                let _guard = HOTKEY_BIND_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                register_voice_hotkey(app, candidate)?;
                registered.set(true);
                Ok(())
            });
            match saved {
                Ok(_) => {}
                Err(_) if !registered.get() => continue,
                Err(e) => {
                    log::warn(&format!(
                        "could not save fallback hotkey {candidate:?}: {e}"
                    ));
                    if let Some(sc) = parse_shortcut(candidate) {
                        let _guard = HOTKEY_BIND_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                        let _ = app.global_shortcut().unregister(sc);
                    }
                    return None;
                }
            }
        }
        *core
            .hotkey_replaced_from
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(configured.to_string());
        return Some(candidate.to_string());
    }
    None
}

pub fn rebind_voice_hotkey<R: Runtime>(
    app: &AppHandle<R>,
    old: &str,
    new: &str,
) -> Result<(), String> {
    let _guard = HOTKEY_BIND_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(sc) = parse_shortcut(old) {
        let _ = app.global_shortcut().unregister(sc);
    }
    match register_voice_hotkey(app, new) {
        Ok(()) => {
            set_hotkey_ok(app, true);
            // The user chose a shortcut: the startup swap notice is stale.
            if let Some(core) = app.try_state::<Core>() {
                *core
                    .hotkey_replaced_from
                    .lock()
                    .unwrap_or_else(|e| e.into_inner()) = None;
            }
            Ok(())
        }
        Err(e) => {
            // Put the previous binding back and report what actually holds now.
            let restored = parse_shortcut(old)
                .map(|sc| app.global_shortcut().register(sc).is_ok())
                .unwrap_or(false);
            set_hotkey_ok(app, restored);
            Err(e)
        }
    }
}

pub fn parse_shortcut(text: &str) -> Option<Shortcut> {
    let mut mods = Modifiers::empty();
    let mut code = None;
    for part in text.split('+') {
        let token = part.trim();
        if token.is_empty() {
            continue;
        }
        match token.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => mods |= Modifiers::CONTROL,
            "alt" => mods |= Modifiers::ALT,
            "shift" => mods |= Modifiers::SHIFT,
            "win" | "super" | "meta" => mods |= Modifiers::SUPER,
            other => {
                let parsed = parse_key_token(other)?;
                if code.is_some() {
                    // Conflicting multiple non-modifier keys is invalid
                    return None;
                }
                code = Some(parsed);
            }
        }
    }
    code.map(|c| Shortcut::new(if mods.is_empty() { None } else { Some(mods) }, c))
}

fn parse_key_token(s: &str) -> Option<Code> {
    match s {
        "space" => Some(Code::Space),
        "enter" | "return" => Some(Code::Enter),
        "tab" => Some(Code::Tab),
        "escape" | "esc" => Some(Code::Escape),
        "backspace" => Some(Code::Backspace),
        "delete" | "del" => Some(Code::Delete),
        "insert" | "ins" => Some(Code::Insert),
        "home" => Some(Code::Home),
        "end" => Some(Code::End),
        "pageup" | "pgup" => Some(Code::PageUp),
        "pagedown" | "pgdn" => Some(Code::PageDown),
        "capslock" | "caps" => Some(Code::CapsLock),
        "numlock" => Some(Code::NumLock),
        "scrolllock" => Some(Code::ScrollLock),
        "printscreen" | "prtsc" => Some(Code::PrintScreen),
        "pause" => Some(Code::Pause),
        "arrowup" | "up" => Some(Code::ArrowUp),
        "arrowdown" | "down" => Some(Code::ArrowDown),
        "arrowleft" | "left" => Some(Code::ArrowLeft),
        "arrowright" | "right" => Some(Code::ArrowRight),
        "f1" => Some(Code::F1),
        "f2" => Some(Code::F2),
        "f3" => Some(Code::F3),
        "f4" => Some(Code::F4),
        "f5" => Some(Code::F5),
        "f6" => Some(Code::F6),
        "f7" => Some(Code::F7),
        "f8" => Some(Code::F8),
        "f9" => Some(Code::F9),
        "f10" => Some(Code::F10),
        "f11" => Some(Code::F11),
        "f12" => Some(Code::F12),
        "f13" => Some(Code::F13),
        "f14" => Some(Code::F14),
        "f15" => Some(Code::F15),
        "f16" => Some(Code::F16),
        "f17" => Some(Code::F17),
        "f18" => Some(Code::F18),
        "f19" => Some(Code::F19),
        "f20" => Some(Code::F20),
        "f21" => Some(Code::F21),
        "f22" => Some(Code::F22),
        "f23" => Some(Code::F23),
        "f24" => Some(Code::F24),
        ";" | "semicolon" => Some(Code::Semicolon),
        "=" | "equal" => Some(Code::Equal),
        "," | "comma" => Some(Code::Comma),
        "-" | "minus" => Some(Code::Minus),
        "." | "period" => Some(Code::Period),
        "/" | "slash" => Some(Code::Slash),
        "\\" | "backslash" => Some(Code::Backslash),
        "[" | "bracketleft" => Some(Code::BracketLeft),
        "]" | "bracketright" => Some(Code::BracketRight),
        "'" | "quote" => Some(Code::Quote),
        "`" | "backquote" => Some(Code::Backquote),
        "numpad0" => Some(Code::Numpad0),
        "numpad1" => Some(Code::Numpad1),
        "numpad2" => Some(Code::Numpad2),
        "numpad3" => Some(Code::Numpad3),
        "numpad4" => Some(Code::Numpad4),
        "numpad5" => Some(Code::Numpad5),
        "numpad6" => Some(Code::Numpad6),
        "numpad7" => Some(Code::Numpad7),
        "numpad8" => Some(Code::Numpad8),
        "numpad9" => Some(Code::Numpad9),
        "numpadadd" => Some(Code::NumpadAdd),
        "numpadsubtract" => Some(Code::NumpadSubtract),
        "numpadmultiply" => Some(Code::NumpadMultiply),
        "numpaddivide" => Some(Code::NumpadDivide),
        "numpaddecimal" => Some(Code::NumpadDecimal),
        "numpadenter" => Some(Code::NumpadEnter),
        other => {
            let mut chars = other.chars();
            if let (Some(c), None) = (chars.next(), chars.next()) {
                key_code(c)
            } else {
                None
            }
        }
    }
}

fn key_code(c: char) -> Option<Code> {
    Some(match c.to_ascii_lowercase() {
        'a' => Code::KeyA,
        'b' => Code::KeyB,
        'c' => Code::KeyC,
        'd' => Code::KeyD,
        'e' => Code::KeyE,
        'f' => Code::KeyF,
        'g' => Code::KeyG,
        'h' => Code::KeyH,
        'i' => Code::KeyI,
        'j' => Code::KeyJ,
        'k' => Code::KeyK,
        'l' => Code::KeyL,
        'm' => Code::KeyM,
        'n' => Code::KeyN,
        'o' => Code::KeyO,
        'p' => Code::KeyP,
        'q' => Code::KeyQ,
        'r' => Code::KeyR,
        's' => Code::KeyS,
        't' => Code::KeyT,
        'u' => Code::KeyU,
        'v' => Code::KeyV,
        'w' => Code::KeyW,
        'x' => Code::KeyX,
        'y' => Code::KeyY,
        'z' => Code::KeyZ,
        '0' => Code::Digit0,
        '1' => Code::Digit1,
        '2' => Code::Digit2,
        '3' => Code::Digit3,
        '4' => Code::Digit4,
        '5' => Code::Digit5,
        '6' => Code::Digit6,
        '7' => Code::Digit7,
        '8' => Code::Digit8,
        '9' => Code::Digit9,
        _ => return None,
    })
}

// F19: bounded file, unbounded call rate — a looping renderer used to be
// able to burn a core on open+write+flush cycles. A bucket of 20 that
// refills at 10/s keeps every legitimate diagnostic (a take emits a
// handful of lines) and sheds floods.
use std::time::{Duration, Instant};

const WEB_LOG_BURST: u32 = 20;
const WEB_LOG_REFILL_PER_SEC: f32 = 10.0;
const WEB_LOG_MAX_LINE_CHARS: usize = 300;

struct WebLogRate {
    window_start: Instant,
    spent: u32,
}

impl WebLogRate {
    fn new(now: Instant) -> Self {
        Self {
            window_start: now,
            spent: 0,
        }
    }

    fn allow(&mut self, now: Instant) -> bool {
        let elapsed = now.duration_since(self.window_start);
        if elapsed >= Duration::from_secs(1) {
            self.window_start = now;
            self.spent = self
                .spent
                .saturating_sub((elapsed.as_secs_f32() * WEB_LOG_REFILL_PER_SEC) as u32);
        }
        if self.spent >= WEB_LOG_BURST {
            return false;
        }
        self.spent += 1;
        true
    }
}

// CR/LF are dropped, not just bounded: a webview line containing a raw
// newline would write forged records into the rolling log under the
// [web] prefix.
fn bounded_web_line(line: &str) -> String {
    // F-09: every control and invisible line/bidi character, not only CR/LF.
    crate::log::printable_only(line)
        .chars()
        .take(WEB_LOG_MAX_LINE_CHARS)
        .collect()
}

/// Webview diagnostic line appended to the rolling log (prefixed `[web]`).
/// Granted to the widget window only; by convention callers send numbers and
/// status labels (gate state, frame counts, context state) -- never audio and
/// never dictated text (disclosed in SECURITY.md). The line is bounded so a
/// runaway loop cannot balloon the log file.
///
/// `(async)`: plain sync commands run on the main thread, and every entry
/// opens/appends/flushes the log file (plus an occasional rotation rename) --
/// per delivery flag, that is avoidable main-thread I/O.
#[tauri::command(async)]
fn debug_log(line: String) {
    static RATE: std::sync::Mutex<Option<WebLogRate>> = std::sync::Mutex::new(None);
    let mut guard = RATE.lock().unwrap_or_else(|e| e.into_inner());
    if !guard
        .get_or_insert_with(|| WebLogRate::new(Instant::now()))
        .allow(Instant::now())
    {
        return;
    }
    drop(guard);
    log::info(&format!("[web] {}", bounded_web_line(&line)));
}

fn main() {
    panic_report::install();
    let existing = std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").ok();
    // F19: the passthrough is deliberate (launch environments may need it),
    // but a hostile launcher injecting e.g. --remote-debugging-port must
    // leave a trace.
    if existing.as_deref().is_some_and(|v| !v.trim().is_empty()) {
        eprintln!("tamtama: pre-existing WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS passthrough");
        crate::log::warn(
            "pre-existing WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS was preserved (content not logged)",
        );
    }
    let dropped = blocked_webview_flag_count(existing.as_deref());
    if dropped > 0 {
        eprintln!("tamtama: dropped {dropped} unsafe inherited WebView2 flag(s)");
        crate::log::warn(&format!(
            "dropped {dropped} unsafe inherited WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS flag(s)"
        ));
    }
    std::env::set_var(
        "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
        webview_args(existing.as_deref()),
    );

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            // M28: a second copy started by the Run entry must not pop the
            // control panel either; one started by the user still does.
            if launched_by_autostart(&args) {
                return;
            }
            show_main_window(app);
        }))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![AUTOSTART_ARG]),
        ))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    // R-08: Escape is checked first, before the Config clone
                    // below. Only the press cancels; Released is ignored.
                    if *shortcut == cancel_hotkey::escape_shortcut() {
                        if event.state() == ShortcutState::Pressed {
                            cancel_hotkey::on_escape_pressed(app);
                        }
                        return;
                    }
                    if let Some(core) = app.try_state::<Core>() {
                        let cfg = core.config.get();
                        // Feature C: the command shortcut drives its own event.
                        let channel = if parse_shortcut(&cfg.voice.hotkey).as_ref()
                            == Some(shortcut)
                        {
                            "tamtama://ptt"
                        } else if !cfg.voice.command_hotkey.is_empty()
                            && parse_shortcut(&cfg.voice.command_hotkey).as_ref() == Some(shortcut)
                        {
                            command::PTT_EVENT
                        } else {
                            return;
                        };
                        let is_toggle = cfg.voice.recording_mode == "toggle";
                        match event.state() {
                            ShortcutState::Pressed => {
                                window::capture_active_target_window();
                                let dir = if is_toggle { "toggle" } else { "down" };
                                let _ = app.emit(channel, dir);
                            }
                            ShortcutState::Released => {
                                if is_toggle {
                                    return;
                                }
                                let _ = app.emit(channel, "up");
                            }
                        }
                    }
                })
                .build(),
        )
        .on_window_event(|window, event| {
            if window.label() == "main" {
                match event {
                    tauri::WindowEvent::CloseRequested { api, .. } => {
                        api.prevent_close();
                        let _ = window.hide();
                        window::sync_widget_z_order(window.app_handle());
                    }
                    tauri::WindowEvent::Focused(_) | tauri::WindowEvent::Resized(_) => {
                        window::sync_widget_z_order(window.app_handle());
                    }
                    _ => {}
                }
            } else if window.label() == "widget" && matches!(event, tauri::WindowEvent::Moved(_)) {
                window::schedule_widget_position_save(window.app_handle().clone());
            } else if window.label() == "menu" {
                // M27: the tray menu is a borderless always-on-top window. It
                // closes when the user clicks elsewhere, and Alt+F4 hides it
                // instead of destroying it (a destroyed menu never opens again).
                match event {
                    tauri::WindowEvent::CloseRequested { api, .. } => {
                        api.prevent_close();
                        let _ = window.hide();
                    }
                    tauri::WindowEvent::Focused(false) => {
                        let _ = window.hide();
                    }
                    _ => {}
                }
            }
        })
        .setup(|app| {
            let app_data = app.path().app_data_dir().map_err(|e| e.to_string())?;
            std::fs::create_dir_all(&app_data).map_err(|e| e.to_string())?;
            log::init(app.handle());
            log::info(&format!(
                "Tamtama v{} starting on {}",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS
            ));
            let config_path = app_data.join("config.json");
            let settings = Arc::new(config::Settings::new(config_path));

            app.manage(Core {
                config: settings.clone(),
                ai: ai::AiClient::new()?,
                hotkey_ok: std::sync::atomic::AtomicBool::new(false),
                hotkey_replaced_from: std::sync::Mutex::new(None),
                command_hotkey_ok: std::sync::atomic::AtomicBool::new(true),
            });
            app.manage(window::WidgetMoveDebouncer::new());
            app.manage(window::WidgetRingStash::new());
            app.manage(stt_stream::StreamHub::new());

            if let Err(e) = tray::setup_tray(app.handle(), &settings.get().general.locale) {
                log::warn(&format!("tray icon unavailable: {e}"));
            }

            for label in ["main", "widget", "menu"] {
                if let Some(win) = app.get_webview_window(label) {
                    window::disable_browser_page_zoom(&win);
                    if label == "main" || label == "widget" {
                        window::grant_webview_permissions(&win);
                    }
                }
            }
            window::apply_main_zoom(app.handle(), settings.get().general.ui_scale);
            if let Some(win) = app.get_webview_window("main") {
                window::apply_native_window_icon(&win);
                // R-09: the panel in front means "no paste target".
                window::remember_main_panel(&win);
            }
            window::spawn_foreground_tracker();

            let cfg = settings.get();
            if let Some(win) = app.get_webview_window("widget") {
                window::apply_widget_no_activate(&win);
                window::restore_stored_widget_position(&win, &settings, &cfg);
            }
            window::sync_widget_z_order(app.handle());

            // Arm only after the restore above, so the Moved event it emits is
            // not written back over the value we just read.
            if let Some(debouncer) = app.try_state::<window::WidgetMoveDebouncer>() {
                debouncer.arm();
            }

            // Self-heal loop for the floating widget (2026-09-10): off-screen or
            // demoted pucks are repaired every 5s -- the user cannot rescue
            // them by clicking (WS_EX_NOACTIVATE, no taskbar entry).
            window::spawn_widget_watchdog(app.handle().clone());

            // L3: a 1180x900 window does not fit a small or scaled screen.
            window::fit_main_to_work_area(app.handle());
            // M28: the control panel is created hidden (tauri.conf.json) and is
            // shown here for every launch except the one Windows starts at login.
            if launched_by_autostart(std::env::args()) {
                log::info("started by the Windows Run entry: control panel stays in the tray");
            } else {
                show_main_window(app.handle());
            }

            // A busy combination fails to register. Record it so the UI can say so
            // instead of reporting "ready" while push-to-talk is silently dead.
            let first = register_voice_hotkey(app.handle(), &cfg.voice.hotkey);
            let bound = first.is_ok();
            if let Err(e) = &first {
                log::warn(&format!(
                    "could not register hotkey {:?}: {e}",
                    cfg.voice.hotkey
                ));
                // R-40: the fallback saves the config (write_tx) and registers
                // through the main thread; doing that ON the main thread, in
                // setup, could deadlock against an update_config rebind.
                let handle = app.handle().clone();
                let configured = cfg.voice.hotkey.clone();
                std::thread::spawn(move || {
                    if let Some(next) = bind_free_default_hotkey(&handle, &configured) {
                        log::info(&format!("registered fallback voice hotkey {next:?}"));
                        set_hotkey_ok(&handle, true);
                        let _ = handle.emit("tamtama://config", ());
                    }
                });
            } else {
                log::info(&format!("registered voice hotkey {:?}", cfg.voice.hotkey));
            }
            set_hotkey_ok(app.handle(), bound);
            command::register_at_startup(
                app.handle(),
                &cfg.voice.command_hotkey,
                &cfg.voice.hotkey,
            );

            // The stored flag and the Windows Run key drift apart whenever a
            // registration fails or the app moves; trust the registry.
            window::reconcile_autostart(app.handle());

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            config::get_config,
            config::acknowledge_load_warning,
            config::update_config,
            config::clear_recents,
            config::correct_recent,
            config::add_vocabulary_terms,
            config::reset_config,
            config::confirm_ai_endpoint,
            config::open_data_dir,
            config::open_key_page,
            config::open_releases_page,
            debug_log,
            voice::voice_status,
            voice::transcribe,
            voice::test_connection,
            voice::auto_check_connection,
            voice::test_service_connection,
            stt_stream::stt_stream_start,
            stt_stream::stt_stream_chunk,
            stt_stream::stt_stream_finish,
            stt_stream::stt_stream_cancel,
            voice::cancel_transcription,
            window::get_widget_position,
            window::set_widget_size,
            window::set_widget_bounds,
            window::set_widget_ring,
            window::show_widget,
            window::hide_widget,
            window::is_widget_visible,
            window::show_main,
            window::hide_main,
            window::minimize_main,
            window::maximize_main,
            window::hide_menu,
            window::menu_toggle_record,
            window::menu_cancel_take,
            window::menu_set_mode,
            window::menu_reset_widget_position,
            window::set_autostart,
            window::exit_app,
            window::read_clipboard,
            window::write_clipboard,
            window::clipboard_snapshot,
            window::clipboard_restore,
            window::clipboard_discard,
            window::inject_paste,
            window::inject_text,
            window::inject_enter,
            window::paste_text_for_target,
            window::cancel_injection,
            cancel_hotkey::set_cancel_hotkey,
            window::capture_active_target,
            window::capture_take_target,
            command::command_begin,
            command::command_apply,
            command::command_cancel,
            window::seen_app_names,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Tamtama application");
}

#[cfg(test)]
mod tests;
