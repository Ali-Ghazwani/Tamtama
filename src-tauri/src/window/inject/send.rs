//! Sending the synthetic keystrokes: Ctrl+V, Ctrl+C, Enter and typed Unicode text.

use super::super::focus::{restore_target_focus_if_needed, window_title};
use super::super::winapi::{GetForegroundWindow, GetWindowThreadProcessId};
use super::deliver::CANCELLED_MESSAGE;
use super::deliver::INJECT_EPOCH;
use super::elevation::foreground_rejects_synthetic_input;
use super::elevation::send_only_to_a_reliable_target;
use super::elevation::MULTILINE_PASTE_INTO_CONSOLE;
use super::elevation::NO_PASTE_TARGET;
use super::elevation::NO_TYPING_TARGET;
use super::keys::all_hotkey_modifier_vks;
use super::keys::ctrl_c_keyboard_inputs;
use super::keys::ctrl_v_keyboard_inputs;
use super::keys::hotkey_modifier_vks;
use super::keys::missing_key_ups;
use super::keys::plan_typed_keys;
use super::keys::restore_hotkey_modifier_vks;
use super::keys::restore_if_shortcut_held;
use super::keys::restore_targets;
use super::keys::shift_insert_keyboard_inputs;
use super::keys::shortcut_main_key_down;
use super::keys::typed_restore_targets;
use super::keys::unicode_char_groups;
use super::keys::TypedKey;
use super::keys::VK_INSERT_KEY;
use super::sanitize::paste_is_safe_for_target;
use super::sanitize::sanitize_for_output;
use super::sanitize::strip_line_breaks;
use super::target::auto_enter_allowed;
use super::target::foreground_process_image;
use super::target::paste_chord_for_image;
use super::target::process_image_name;
use super::target::process_image_path;
use super::target::typed_target_is_terminal;
use super::target::window_app_pid;
use super::target::window_is_terminal;
use super::target::PasteChord;

/// Key events per SendInput call when injecting text, and the pause between
/// blocks. Two events per UTF-16 code unit (key-down + key-up = 1 character);
/// a chunk of 16 events carries 8 BMP characters (or 4 astral). The 10 ms
/// pause lets the target drain the queue. The old value of 2 (one character
/// per chunk, ~100 chars/s) made a 5,000-character dictation hold a
/// spawn_blocking thread for ~50 seconds; 16 events with the same pause is
/// ~8x faster while staying far below the single-burst flooding that made
/// WinAppSDK apps drop characters (the paste route, not this one, remains
/// primary).
pub(super) const INJECTION_CHUNK_EVENTS: usize = 16;

pub(super) const INJECTION_CHUNK_PAUSE_MS: u64 = 10;

/// Sends the paste chord (Ctrl+V, or Shift+Insert for the terminals in
/// `SHIFT_INSERT_PROCESS_NAMES`) to whatever holds focus after the target
/// window is restored.
///
/// `hotkey` is the configured push-to-talk combination. Only the modifiers it
/// names are force-released, and only while they are still physically held:
/// in hold mode the user may not have let go yet, and Alt or Shift lingering
/// from the shortcut turns the injected Ctrl+V into Ctrl+Alt+V. Modifiers the
/// shortcut does not use are left alone -- the previous code released every
/// modifier it found down, so a Shift the user was holding to select text was
/// silently cancelled and Windows would not see it again until they released
/// and pressed it once more.
#[cfg(windows)]
pub fn send_ctrl_v_for_hotkey(hotkey: &str) -> Result<(), String> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
        KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, VIRTUAL_KEY,
    };

    // Insert is an extended key: without the flag the scan code is the
    // numpad's 0/Ins, which Shift turns into a digit.
    let make_input = |vk: u16, key_up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) as u16 },
                dwFlags: if key_up {
                    KEYEVENTF_KEYUP
                } else {
                    Default::default()
                } | if vk == VK_INSERT_KEY {
                    KEYEVENTF_EXTENDEDKEY
                } else {
                    Default::default()
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };

    if cfg!(test) {
        return Ok(());
    }

    send_only_to_a_reliable_target(
        restore_target_focus_if_needed,
        foreground_rejects_synthetic_input,
        NO_PASTE_TARGET,
        || unsafe {
            // The target is in front now, so its process decides the chord.
            let fg_image = foreground_process_image();
            let chord = fg_image
                .as_deref()
                .map(paste_chord_for_image)
                .unwrap_or(PasteChord::CtrlV);

            // F-04: the clipboard text was shaped for the target classified
            // before the clipboard write (paste_text_for_target). If focus has
            // since moved to a console, a multi-line clipboard would run every
            // line there. Refuse; voice.js falls back to the typed route, which
            // classifies at send time and strips the line breaks.
            let clipboard = super::super::clipboard::get_clipboard_text().ok().flatten();
            if !paste_is_safe_for_target(
                window_is_terminal(GetForegroundWindow()),
                clipboard.as_deref(),
            ) {
                crate::log::info("paste refused: console target and a multi-line clipboard");
                return Err(MULTILINE_PASTE_INTO_CONSOLE.to_string());
            }

            // See restore_targets() for why this must be a snapshot taken now,
            // not a live read taken after the release and the burst below.
            let candidates = restore_hotkey_modifier_vks(hotkey);
            let held_before_paste: Vec<u16> = candidates
                .iter()
                .copied()
                .filter(|&vk| GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0)
                .collect();

            // Ctrl+V needs Ctrl down anyway; a held Ctrl would turn Shift+Insert
            // into Ctrl+Shift+Insert, so that route releases it as well.
            let release_vks = match chord {
                PasteChord::CtrlV => hotkey_modifier_vks(hotkey),
                PasteChord::ShiftInsert => all_hotkey_modifier_vks(hotkey),
            };
            let mut release_inputs: Vec<INPUT> = Vec::new();
            for vk in release_vks {
                if GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0 {
                    release_inputs.push(make_input(vk, true));
                }
            }
            if !release_inputs.is_empty() {
                let _ = SendInput(&release_inputs, std::mem::size_of::<INPUT>() as i32);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }

            let events = match chord {
                PasteChord::CtrlV => ctrl_v_keyboard_inputs(),
                PasteChord::ShiftInsert => shift_insert_keyboard_inputs(),
            };
            let inputs: [INPUT; 4] = events.map(|event| make_input(event.vk, event.key_up));

            let sent = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
            let mut outcome: Result<(), String> = Ok(());
            if sent != inputs.len() as u32 {
                let err = windows::Win32::Foundation::GetLastError();
                outcome = Err(format!(
                    "Failed to send Ctrl+V keystrokes (GetLastError: {:?})",
                    err
                ));
                // R-53: release whatever the partial burst pressed.
                let pairs = events.map(|e| (e.vk, e.key_up));
                let ups: Vec<INPUT> = missing_key_ups(&pairs, sent as usize)
                    .into_iter()
                    .map(|vk| make_input(vk, true))
                    .collect();
                if !ups.is_empty() {
                    let _ = SendInput(&ups, std::mem::size_of::<INPUT>() as i32);
                }
            }

            // Diagnostics: report where the Ctrl+V actually landed. Without this a
            // foreground-restore miss is invisible -- the widget shows "Copied" and
            // the user's target app never got a keystroke.
            // HSA-004: SECURITY.md promises window titles stay dev-console-only;
            // the title query and its eprintln are dev-build-only so a release
            // build's attached stderr never sees the paste target's document.
            if cfg!(debug_assertions) {
                let fg_after = GetForegroundWindow();
                let fg_title = if fg_after != 0 {
                    window_title(fg_after)
                } else {
                    "(none)".to_string()
                };
                eprintln!(
                    "Tamtama: injected Ctrl+V (sent={sent}/{}, foreground now=0x{fg_after:x} '{}')",
                    inputs.len(),
                    fg_title,
                );
            }
            // Persistent rolling log gets flags only -- the window title above
            // is dev-build-only (HSA-004) so the log never records what the
            // user was working on.
            crate::log::info(&format!(
                "paste injected sent={sent}/{} chord={chord:?}",
                inputs.len()
            ));

            // The modifiers were logically released so the target app could receive plain Ctrl+V.
            // If the user is still holding the key the burst will have interrupted their hold.
            // Re-emit key-down for every modifier held before the release so the hold-mode
            // shortcut can fire again without the user having to release and re-press.
            // No follow-up read can catch a release that landed during the burst: the
            // restore itself asserts the key, so any read taken after it shows "held".
            let targets = restore_if_shortcut_held(
                restore_targets(&candidates, &held_before_paste),
                shortcut_main_key_down(hotkey),
            );
            let restore_inputs: Vec<INPUT> =
                targets.iter().map(|&vk| make_input(vk, false)).collect();
            if !restore_inputs.is_empty() {
                std::thread::sleep(std::time::Duration::from_millis(25));
                let _ = SendInput(&restore_inputs, std::mem::size_of::<INPUT>() as i32);
            }
            outcome
        },
    )
}

#[cfg(not(windows))]
pub fn send_ctrl_v_for_hotkey(_hotkey: &str) -> Result<(), String> {
    Ok(())
}

/// Feature C: Ctrl+C to the command's target, through the same gate as the
/// paste. Modifiers of `hotkey` still held are released first.
#[cfg(windows)]
pub fn send_ctrl_c_for_hotkey(hotkey: &str) -> Result<(), String> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
        KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, VIRTUAL_KEY,
    };
    let make_input = |vk: u16, key_up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                // SAFETY: a pure table lookup.
                wScan: unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) as u16 },
                dwFlags: if key_up {
                    KEYEVENTF_KEYUP
                } else {
                    Default::default()
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    if cfg!(test) {
        return Ok(());
    }
    send_only_to_a_reliable_target(
        restore_target_focus_if_needed,
        foreground_rejects_synthetic_input,
        NO_PASTE_TARGET,
        // SAFETY: SendInput and GetAsyncKeyState with valid, local buffers.
        || unsafe {
            let release: Vec<INPUT> = hotkey_modifier_vks(hotkey)
                .into_iter()
                .filter(|&vk| GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0)
                .map(|vk| make_input(vk, true))
                .collect();
            if !release.is_empty() {
                let _ = SendInput(&release, std::mem::size_of::<INPUT>() as i32);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let events = ctrl_c_keyboard_inputs();
            let inputs: [INPUT; 4] = events.map(|event| make_input(event.vk, event.key_up));
            let sent = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
            crate::log::info(&format!("command: copy chord sent={sent}/{}", inputs.len()));
            if sent != inputs.len() as u32 {
                let pairs = events.map(|e| (e.vk, e.key_up));
                let ups: Vec<INPUT> = missing_key_ups(&pairs, sent as usize)
                    .into_iter()
                    .map(|vk| make_input(vk, true))
                    .collect();
                if !ups.is_empty() {
                    let _ = SendInput(&ups, std::mem::size_of::<INPUT>() as i32);
                }
                return Err("Failed to send Ctrl+C keystrokes.".into());
            }
            Ok(())
        },
    )
}

/// Sends one Return keystroke to the target window, for the opt-in
/// auto-Enter-after-dictation setting.
///
/// Unlike the Ctrl+V burst this is a bare key: any hotkey modifier still
/// physically held would turn it into Ctrl+Enter / Alt+Enter, so Ctrl is
/// force-released too (`all_hotkey_modifier_vks`, like the typed route, not
/// `hotkey_modifier_vks`). The restore set comes from a snapshot taken before
/// the force-release -- a live read afterwards only ever sees our own
/// synthetic key-up (see `restore_targets` for the same trap), and Enter is
/// injected ~0 ms after the release, far too soon for auto-repeat to
/// re-assert a still-held key the way the long-running typed route can rely
/// on. Best-effort by design: the caller runs this only after text already
/// reached the target, so a missing target logs and reports `Ok(false)`
/// ("skipped") rather than surfacing an error the frontend would treat as a
/// failed delivery — the command turns that skip into a user-visible notice.
#[cfg(windows)]
pub fn send_enter_for_hotkey(hotkey: &str, take_target: Option<isize>) -> Result<bool, String> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
        KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, VIRTUAL_KEY,
    };

    const VK_RETURN_KEY: u16 = 0x0d;

    let make_input = |vk: u16, key_up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) as u16 },
                dwFlags: if key_up {
                    KEYEVENTF_KEYUP
                } else {
                    Default::default()
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };

    if cfg!(test) {
        return Ok(true);
    }

    if !restore_target_focus_if_needed() {
        // The dictation text itself was delivered moments ago; Enter is a
        // convenience suffix, never worth failing the take over.
        crate::log::warn("auto-Enter skipped: no reliable target window");
        return Ok(false);
    }
    let foreground = unsafe { GetForegroundWindow() };
    let expected = super::super::focus::enter_expected_target(
        take_target,
        super::super::focus::captured_target_hwnd(),
    );
    if !super::super::focus::enter_target_is_captured(foreground, expected) {
        crate::log::warn("auto-Enter skipped: the window changed since the take started");
        return Ok(false);
    }
    if !auto_enter_allowed(super::super::uia::focused_control(window_app_pid(
        foreground,
    ))) {
        crate::log::info("auto-Enter skipped: password field");
        return Ok(false);
    }

    unsafe {
        let held_before: Vec<u16> = all_hotkey_modifier_vks(hotkey)
            .into_iter()
            .filter(|&vk| GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0)
            .collect();
        let release_inputs: Vec<INPUT> =
            held_before.iter().map(|&vk| make_input(vk, true)).collect();
        if !release_inputs.is_empty() {
            let _ = SendInput(&release_inputs, std::mem::size_of::<INPUT>() as i32);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        let inputs = [
            make_input(VK_RETURN_KEY, false),
            make_input(VK_RETURN_KEY, true),
        ];
        let sent = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
        let mut outcome: Result<(), String> = Ok(());
        if sent != inputs.len() as u32 {
            let err = windows::Win32::Foundation::GetLastError();
            outcome = Err(format!(
                "Failed to send the Enter keystroke (GetLastError: {:?})",
                err
            ));
            // R-53: a Return that went down without its key-up auto-repeats.
            let pairs = [(VK_RETURN_KEY, false), (VK_RETURN_KEY, true)];
            let ups: Vec<INPUT> = missing_key_ups(&pairs, sent as usize)
                .into_iter()
                .map(|vk| make_input(vk, true))
                .collect();
            if !ups.is_empty() {
                let _ = SendInput(&ups, std::mem::size_of::<INPUT>() as i32);
            }
        }
        crate::log::info(&format!("auto-Enter injected sent={sent}/{}", inputs.len()));

        // Re-press what the force-release interrupted, only while the user
        // still holds the shortcut (R-22). The old "stuck" re-check read the
        // modifier right after our own synthetic key-down, so it always saw
        // "down" and never fired.
        let restore_inputs: Vec<INPUT> =
            restore_if_shortcut_held(held_before, shortcut_main_key_down(hotkey))
                .iter()
                .map(|&vk| make_input(vk, false))
                .collect();
        if !restore_inputs.is_empty() {
            std::thread::sleep(std::time::Duration::from_millis(25));
            let _ = SendInput(&restore_inputs, std::mem::size_of::<INPUT>() as i32);
        }
        outcome?;
    }
    Ok(true)
}

#[cfg(not(windows))]
pub fn send_enter_for_hotkey(_hotkey: &str, _take_target: Option<isize>) -> Result<bool, String> {
    Ok(true)
}

/// Why the chunk-send loop stopped before exhausting every group.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug)]
pub(super) enum ChunkAbort {
    Cancelled,
    FocusMoved,
    SendFailed(String),
}

/// The typed route's chunk-send loop, pure so the cancel and focus semantics
/// execute under test (F17 A-001). Contract, in order, per iteration: the FA-02
/// epoch check aborts when the live epoch moved past this injection's queue-time
/// snapshot; the F16-32b foreground re-check refuses before the first keystroke
/// of the chunk (the modifier release and its settle sleep are a real window for
/// the user to click another app in); whole character groups are assembled under
/// the INJECTION_CHUNK_EVENTS cap -- a group never splits across chunks, and one
/// group larger than the cap rides alone; a short send aborts with the caller's
/// message. The caller owns every Win32 piece: the epoch source, the foreground
/// probe, the actual SendInput and the inter-chunk pause. Returns the number of
/// events sent before the stop.
#[cfg_attr(not(windows), allow(dead_code))]
pub(super) fn send_char_chunks<E: Copy>(
    groups: Vec<Vec<E>>,
    epoch: u64,
    live_epoch: impl Fn() -> u64,
    foreground_moved: impl Fn() -> bool,
    mut send_chunk: impl FnMut(&[E]) -> Result<usize, String>,
    pause_ms: u64,
    mut pause: impl FnMut(u64),
) -> (usize, Option<ChunkAbort>) {
    let mut queue = groups.into_iter().peekable();
    let mut chunk: Vec<E> = Vec::new();
    let mut sent_events = 0usize;
    loop {
        if live_epoch() != epoch {
            return (sent_events, Some(ChunkAbort::Cancelled));
        }
        if foreground_moved() {
            return (sent_events, Some(ChunkAbort::FocusMoved));
        }
        chunk.clear();
        while let Some(group) = queue.peek() {
            if !chunk.is_empty() && chunk.len() + group.len() > INJECTION_CHUNK_EVENTS {
                break;
            }
            chunk.extend(queue.next().unwrap_or_default());
        }
        if chunk.is_empty() {
            return (sent_events, None);
        }
        match send_chunk(&chunk) {
            Ok(sent) => sent_events += sent,
            Err(message) => return (sent_events, Some(ChunkAbort::SendFailed(message))),
        }
        pause(pause_ms);
    }
}

/// R-45: apps where a Return keystroke sends the message. A typed line break
/// there is Shift+Enter, which inserts a new line instead.
pub(super) const ENTER_SENDS_PROCESS_NAMES: &[&str] = &[
    "slack.exe",
    "teams.exe",
    "ms-teams.exe",
    "discord.exe",
    "whatsapp.exe",
    "telegram.exe",
];

pub fn enter_sends_message(image_path: &str) -> bool {
    ENTER_SENDS_PROCESS_NAMES.contains(&process_image_name(image_path).as_str())
}

#[cfg(windows)]
/// Sends direct Unicode text characters to whatever holds focus after the target window is restored.
/// Uses KEYEVENTF_UNICODE so the clipboard is completely untouched.
pub fn send_unicode_text_for_hotkey(text: &str, hotkey: &str, epoch: u64) -> Result<(), String> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
        KEYEVENTF_UNICODE, VIRTUAL_KEY,
    };

    let make_input = |vk: u16, key_up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: if key_up {
                    KEYEVENTF_KEYUP
                } else {
                    Default::default()
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };

    // F16-75: belt for internal callers -- the command above short-circuits
    // empty payloads, but this route alone already performs the focus dance.
    if text.is_empty() {
        return Ok(());
    }

    if cfg!(test) {
        return Ok(());
    }

    // FA-15: the typed route never touches the clipboard itself (the wording
    // was copied from the paste route); what it needs is a typing target. The
    // clipboard note still applies when this route runs as the paste path's
    // fallback.
    send_only_to_a_reliable_target(
        restore_target_focus_if_needed,
        foreground_rejects_synthetic_input,
        NO_TYPING_TARGET,
        || unsafe {
            // F16-32b: the restore verified the target is foreground at time T
            // (inside bring_window_to_front). Everything below runs at T+Delta --
            // pin the verified foreground and re-check it before the first
            // keystroke.
            let fg_verified = GetForegroundWindow();
            // FS-202: the console classification must describe the window the
            // keystrokes will land in, which is this verified foreground hwnd --
            // not the pid captured before the focus dance (an alt-tab mid-take
            // changes who receives the text but not the captured pid).
            let mut fg_pid: u32 = 0;
            let _ = GetWindowThreadProcessId(fg_verified, &mut fg_pid);
            // F-69: snapshot before the release; see typed_restore_targets.
            let held_before: Vec<u16> = all_hotkey_modifier_vks(hotkey)
                .into_iter()
                .filter(|&vk| GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0)
                .collect();
            let release_inputs: Vec<INPUT> =
                held_before.iter().map(|&vk| make_input(vk, true)).collect();
            if !release_inputs.is_empty() {
                let _ = SendInput(&release_inputs, std::mem::size_of::<INPUT>() as i32);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let released_at = std::time::Instant::now();

            // CRLF would be typed as two Return presses. Normalise first: one line
            // break in the transcript must be one Return in the target. Then drop
            // control bytes with no legitimate role in dictated text -- see
            // sanitize_for_synthetic_input's doc comment for why this matters for a
            // remote-sourced string about to become real keystrokes. Converged on
            // the shared helper so the clipboard path can never drift from this.
            // F16-16: a console target acts on a typed Enter (it executes the line
            // instead of inserting a newline), so line breaks are stripped for
            // consoles only, before the shared sanitiser runs.
            let stripped = if typed_target_is_terminal(fg_verified, fg_pid) {
                crate::log::info("typed route: console target; stripping line breaks");
                strip_line_breaks(text)
            } else {
                text.to_string()
            };
            let normalised = sanitize_for_output(&stripped);

            // Grouped per character, not per code unit. An astral character is a
            // surrogate pair, and a chunk boundary that fell between the two halves
            // put a 4ms sleep inside one character -- some targets then see two
            // unpaired surrogates instead of one emoji.
            let shift_enter = process_image_path(window_app_pid(fg_verified))
                .as_deref()
                .is_some_and(enter_sends_message);
            if shift_enter && normalised.contains('\n') {
                crate::log::info("typed route: chat app; line breaks as Shift+Enter");
            }
            let groups: Vec<Vec<INPUT>> =
                plan_typed_keys(unicode_char_groups(&normalised), shift_enter)
                    .into_iter()
                    .map(|group| {
                        group
                            .into_iter()
                            .map(|key| match key {
                                TypedKey::Vk(vk, up) => make_input(vk, up),
                                TypedKey::Unicode(code_unit, up) => INPUT {
                                    r#type: INPUT_KEYBOARD,
                                    Anonymous: INPUT_0 {
                                        ki: KEYBDINPUT {
                                            wVk: VIRTUAL_KEY(0),
                                            wScan: code_unit,
                                            dwFlags: if up {
                                                KEYEVENTF_UNICODE | KEYEVENTF_KEYUP
                                            } else {
                                                KEYEVENTF_UNICODE
                                            },
                                            time: 0,
                                            dwExtraInfo: 0,
                                        },
                                    },
                                },
                            })
                            .collect()
                    })
                    .collect();

            // Fed in blocks rather than one array. A long dictation is thousands of
            // events -- one per UTF-16 code unit, twice -- and targets that read raw
            // input or run their own message pump drop characters when the queue is
            // flooded in a single burst. The pause lets the target drain. The loop
            // itself lives in send_char_chunks (pure, unit-tested); this closure is
            // the only place that touches SendInput.
            let total_events: usize = groups.iter().map(|g| g.len()).sum();
            let (sent_events, abort) = send_char_chunks(
                groups,
                epoch,
                || INJECT_EPOCH.load(std::sync::atomic::Ordering::SeqCst),
                || GetForegroundWindow() != fg_verified,
                |chunk| {
                    let sent = SendInput(chunk, std::mem::size_of::<INPUT>() as i32);
                    if sent == chunk.len() as u32 {
                        Ok(sent as usize)
                    } else {
                        let err = windows::Win32::Foundation::GetLastError();
                        Err(format!("GetLastError: {err:?}"))
                    }
                },
                INJECTION_CHUNK_PAUSE_MS,
                |ms| std::thread::sleep(std::time::Duration::from_millis(ms)),
            );
            // Abort mapping, break-never-return style: the modifiers released above
            // are only re-pressed by the restore below, so every stop lands here as
            // an outcome -- bailing out early left the user's Alt or Win logically
            // stuck.
            let outcome: Result<(), String> = match abort {
            Some(ChunkAbort::Cancelled) => Err(CANCELLED_MESSAGE.into()),
            Some(ChunkAbort::FocusMoved) => Err(
                "Focus moved away before the injection started - the text was left on the clipboard."
                    .into(),
            ),
            Some(ChunkAbort::SendFailed(detail)) => Err(format!(
                "Injected {sent_events} of {total_events} keystrokes before the target stopped accepting input ({detail})"
            )),
            None => Ok(()),
        };

            // F-69: a live read here sees only the synthetic release above, so
            // a short burst restores from the snapshot; see typed_restore_targets.
            let restored_vks = restore_if_shortcut_held(
                typed_restore_targets(&held_before, released_at.elapsed(), |vk| {
                    GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0
                }),
                shortcut_main_key_down(hotkey),
            );
            let restore_inputs: Vec<INPUT> = restored_vks
                .iter()
                .map(|&vk| make_input(vk, false))
                .collect();
            if !restore_inputs.is_empty() {
                let _ = SendInput(&restore_inputs, std::mem::size_of::<INPUT>() as i32);
            }
            outcome
        },
    )
}

#[cfg(not(windows))]
pub fn send_unicode_text_for_hotkey(_text: &str, _hotkey: &str, _epoch: u64) -> Result<(), String> {
    Ok(())
}
