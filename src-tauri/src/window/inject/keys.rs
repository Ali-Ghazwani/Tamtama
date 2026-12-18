//! Virtual-key tables and the keyboard input records built from them.

#[cfg(windows)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CtrlVKeyEvent {
    pub vk: u16,
    pub key_up: bool,
}

/// The Alt / Shift / Win virtual-key codes named by a shortcut string.
///
/// Ctrl is deliberately absent: the injected paste needs it down anyway, so
/// releasing it would only have to be undone one event later.
pub fn hotkey_modifier_vks(hotkey: &str) -> Vec<u16> {
    const VK_LMENU: u16 = 0xa4;
    const VK_RMENU: u16 = 0xa5;
    const VK_LSHIFT: u16 = 0xa0;
    const VK_RSHIFT: u16 = 0xa1;
    const VK_LWIN_KEY: u16 = 0x5b;
    const VK_RWIN_KEY: u16 = 0x5c;

    let lower = hotkey.to_ascii_lowercase();
    let mut vks = Vec::new();
    if lower.contains("alt") {
        vks.push(VK_LMENU);
        vks.push(VK_RMENU);
    }
    if lower.contains("shift") {
        vks.push(VK_LSHIFT);
        vks.push(VK_RSHIFT);
    }
    if lower.contains("win") || lower.contains("meta") || lower.contains("super") {
        vks.push(VK_LWIN_KEY);
        vks.push(VK_RWIN_KEY);
    }
    vks
}

/// All virtual-key codes for modifiers named by a shortcut string, including Ctrl.
/// Used for Unicode text injection where Ctrl must not remain held down.
pub fn all_hotkey_modifier_vks(hotkey: &str) -> Vec<u16> {
    const VK_LCONTROL: u16 = 0xa2;
    const VK_RCONTROL: u16 = 0xa3;
    const VK_LMENU: u16 = 0xa4;
    const VK_RMENU: u16 = 0xa5;
    const VK_LSHIFT: u16 = 0xa0;
    const VK_RSHIFT: u16 = 0xa1;
    const VK_LWIN_KEY: u16 = 0x5b;
    const VK_RWIN_KEY: u16 = 0x5c;

    let lower = hotkey.to_ascii_lowercase();
    let mut vks = Vec::new();
    if lower.contains("ctrl") || lower.contains("control") {
        vks.push(VK_LCONTROL);
        vks.push(VK_RCONTROL);
    }
    if lower.contains("alt") {
        vks.push(VK_LMENU);
        vks.push(VK_RMENU);
    }
    if lower.contains("shift") {
        vks.push(VK_LSHIFT);
        vks.push(VK_RSHIFT);
    }
    if lower.contains("win") || lower.contains("meta") || lower.contains("super") {
        vks.push(VK_LWIN_KEY);
        vks.push(VK_RWIN_KEY);
    }
    vks
}

/// Modifiers to re-press after Ctrl+V. Includes Ctrl, unlike the release list.
pub fn restore_hotkey_modifier_vks(hotkey: &str) -> Vec<u16> {
    all_hotkey_modifier_vks(hotkey)
}

pub(super) const VK_SHIFT_KEY: u16 = 0x10;

pub(super) const VK_INSERT_KEY: u16 = 0x2d;

/// Picks which of `candidates` to re-press after the Ctrl+V burst.
///
/// Decided from `held_before_paste` -- a snapshot taken before the release
/// and the burst -- never from a live read: every synthetic key-up (the
/// release, and the burst's own Ctrl or Shift) updates the same system-wide
/// key-state table `GetAsyncKeyState` reads, so a live read taken afterward
/// only ever sees that synthetic release, never the user's finger (F-69: this
/// held for Alt, Shift and Win too, not only Ctrl). The whole burst takes
/// about 40 ms; a physical release inside it is the accepted race.
pub fn restore_targets(candidates: &[u16], held_before_paste: &[u16]) -> Vec<u16> {
    candidates
        .iter()
        .copied()
        .filter(|vk| held_before_paste.contains(vk))
        .collect()
}

/// F-69: the typed route's restore window. Inside it a modifier held before
/// the release is re-pressed from the snapshot (a live read sees only the
/// synthetic release). Past it the user may well have let go mid-typing, and
/// re-pressing a released Win or Alt would turn their next keys into
/// shortcuts, so only a key the live read still sees down (re-asserted by
/// keyboard auto-repeat) is restored. 150 ms is under the shortest Windows
/// repeat delay (250 ms).
pub const TYPED_RESTORE_FROM_SNAPSHOT_WITHIN: std::time::Duration =
    std::time::Duration::from_millis(150);

pub fn typed_restore_targets(
    held_before: &[u16],
    elapsed: std::time::Duration,
    is_held: impl Fn(u16) -> bool,
) -> Vec<u16> {
    held_before
        .iter()
        .copied()
        .filter(|&vk| elapsed <= TYPED_RESTORE_FROM_SNAPSHOT_WITHIN || is_held(vk))
        .collect()
}

/// R-22: the virtual key of the shortcut's main (non-modifier) key, or
/// `None` when the string names none this table knows.
pub fn hotkey_main_vk(hotkey: &str) -> Option<u16> {
    let token = hotkey
        .split('+')
        .map(|t| t.trim().to_ascii_lowercase())
        .rfind(|t| {
            !t.is_empty()
                && !matches!(
                    t.as_str(),
                    "ctrl" | "control" | "alt" | "shift" | "win" | "super" | "meta"
                )
        })?;
    let bytes = token.as_bytes();
    if bytes.len() == 1 && (bytes[0].is_ascii_alphabetic() || bytes[0].is_ascii_digit()) {
        return Some(bytes[0].to_ascii_uppercase() as u16);
    }
    if let Some(n) = token.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()) {
        return (1..=24).contains(&n).then_some(0x6f + n);
    }
    if let Some(n) = token
        .strip_prefix("numpad")
        .and_then(|n| n.parse::<u16>().ok())
    {
        return (n <= 9).then_some(0x60 + n);
    }
    Some(match token.as_str() {
        "space" => 0x20,
        "enter" | "return" => 0x0d,
        "tab" => 0x09,
        "escape" | "esc" => 0x1b,
        "backspace" => 0x08,
        "delete" | "del" => 0x2e,
        "insert" | "ins" => 0x2d,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" | "pgup" => 0x21,
        "pagedown" | "pgdn" => 0x22,
        "arrowup" | "up" => 0x26,
        "arrowdown" | "down" => 0x28,
        "arrowleft" | "left" => 0x25,
        "arrowright" | "right" => 0x27,
        ";" | "semicolon" => 0xba,
        "=" | "equal" => 0xbb,
        "," | "comma" => 0xbc,
        "-" | "minus" => 0xbd,
        "." | "period" => 0xbe,
        "/" | "slash" => 0xbf,
        "`" | "backquote" => 0xc0,
        "[" | "bracketleft" => 0xdb,
        "\\" | "backslash" => 0xdc,
        "]" | "bracketright" => 0xdd,
        "'" | "quote" => 0xde,
        _ => return None,
    })
}

/// R-22: the modifiers to re-press, given whether the shortcut's main key is
/// still down. Our synthetic modifier events never touch the main key, so its
/// live state is the user's finger. Up -- or unknown -- means the user let go:
/// re-pressing then left Ctrl/Alt logically stuck or opened Start on Win.
pub fn restore_if_shortcut_held(targets: Vec<u16>, main_key_down: Option<bool>) -> Vec<u16> {
    if main_key_down == Some(true) {
        targets
    } else {
        Vec::new()
    }
}

/// R-53: the keys a partly injected burst pressed and never released, last
/// pressed first. `sent` is SendInput's count: the first `sent` events went in.
pub fn missing_key_ups(events: &[(u16, bool)], sent: usize) -> Vec<u16> {
    let mut down: Vec<u16> = Vec::new();
    for &(vk, key_up) in events.iter().take(sent) {
        if key_up {
            down.retain(|&d| d != vk);
        } else if !down.contains(&vk) {
            down.push(vk);
        }
    }
    down.reverse();
    down
}

/// R-22: the live state of the shortcut's main key.
#[cfg(windows)]
pub(super) fn shortcut_main_key_down(hotkey: &str) -> Option<bool> {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    hotkey_main_vk(hotkey).map(|vk| unsafe { GetAsyncKeyState(vk as i32) } as u16 & 0x8000 != 0)
}

#[cfg(windows)]
pub fn ctrl_v_keyboard_inputs() -> [CtrlVKeyEvent; 4] {
    use windows::Win32::UI::Input::KeyboardAndMouse::VK_CONTROL;

    let vk_v = 0x56u16;
    [
        CtrlVKeyEvent {
            vk: VK_CONTROL.0,
            key_up: false,
        },
        CtrlVKeyEvent {
            vk: vk_v,
            key_up: false,
        },
        CtrlVKeyEvent {
            vk: vk_v,
            key_up: true,
        },
        CtrlVKeyEvent {
            vk: VK_CONTROL.0,
            key_up: true,
        },
    ]
}

/// M3: mintty (Git Bash), Alacritty and WezTerm do not paste on Ctrl+V (the
/// shell receives a literal ^V); all three paste the clipboard on Shift+Insert.
#[cfg(windows)]
pub fn shift_insert_keyboard_inputs() -> [CtrlVKeyEvent; 4] {
    [
        CtrlVKeyEvent {
            vk: VK_SHIFT_KEY,
            key_up: false,
        },
        CtrlVKeyEvent {
            vk: VK_INSERT_KEY,
            key_up: false,
        },
        CtrlVKeyEvent {
            vk: VK_INSERT_KEY,
            key_up: true,
        },
        CtrlVKeyEvent {
            vk: VK_SHIFT_KEY,
            key_up: true,
        },
    ]
}

/// Feature C: the copy chord, the paste chord with C for V.
#[cfg(windows)]
pub fn ctrl_c_keyboard_inputs() -> [CtrlVKeyEvent; 4] {
    ctrl_v_keyboard_inputs().map(|e| CtrlVKeyEvent {
        vk: if e.vk == 0x56 { 0x43 } else { e.vk },
        ..e
    })
}

/// Feature C: waits, at most `limit`, until the keys of `hotkey` are up.
#[cfg(windows)]
pub fn wait_for_hotkey_release(hotkey: &str, limit: std::time::Duration) {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    if cfg!(test) {
        return;
    }
    let mut keys = all_hotkey_modifier_vks(hotkey);
    keys.extend(hotkey_main_vk(hotkey));
    let deadline = std::time::Instant::now() + limit;
    // SAFETY: GetAsyncKeyState only reads key state.
    let held = || {
        keys.iter()
            .any(|&vk| unsafe { GetAsyncKeyState(vk as i32) } as u16 & 0x8000 != 0)
    };
    while held() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// One typed key event: a Unicode code unit or a virtual key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypedKey {
    Unicode(u16, bool),
    Vk(u16, bool),
}

/// The typed route's key events per character group (down + up for each
/// code unit). With `shift_enter`, a line break is Shift+Enter (R-45).
pub fn plan_typed_keys(groups: Vec<Vec<u16>>, shift_enter: bool) -> Vec<Vec<TypedKey>> {
    const VK_SHIFT: u16 = 0x10;
    const VK_RETURN: u16 = 0x0d;
    groups
        .into_iter()
        .map(|group| {
            if shift_enter && group == [0x0a] {
                return vec![
                    TypedKey::Vk(VK_SHIFT, false),
                    TypedKey::Vk(VK_RETURN, false),
                    TypedKey::Vk(VK_RETURN, true),
                    TypedKey::Vk(VK_SHIFT, true),
                ];
            }
            group
                .into_iter()
                .flat_map(|unit| {
                    [
                        TypedKey::Unicode(unit, false),
                        TypedKey::Unicode(unit, true),
                    ]
                })
                .collect()
        })
        .collect()
}

/// UTF-16 code units per character, grouped so a chunk boundary can never
/// split a surrogate pair: astral characters (emoji) are 2 code units in one
/// group, BMP characters 1. Pure — the INPUT-struct assembly in
/// send_unicode_text_for_hotkey consumes these groups; extracting it keeps
/// the pairing guarantee unit-tested without SendInput.
pub fn unicode_char_groups(text: &str) -> Vec<Vec<u16>> {
    fn encode_char(ch: char) -> Vec<u16> {
        let mut buf = [0u16; 2];
        ch.encode_utf16(&mut buf).to_vec()
    }
    fn is_variation_selector(ch: char) -> bool {
        matches!(ch, '\u{FE0E}' | '\u{FE0F}')
    }
    fn is_skin_tone(ch: char) -> bool {
        ('\u{1F3FB}'..='\u{1F3FF}').contains(&ch)
    }
    // FS-206: real emoji sequences max ~25 code units; a hostile ZWJ chain
    // used to build one unbounded group (one SendInput ride-along) limited
    // only by the text cap. 64 is past every legitimate sequence; the
    // unconsumed joiner simply becomes the next group's base.
    const MAX_GROUP_CODE_UNITS: usize = 64;

    let mut groups: Vec<Vec<u16>> = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        let mut group = encode_char(ch);
        loop {
            if group.len() >= MAX_GROUP_CODE_UNITS {
                break;
            }
            match chars.peek().copied() {
                Some('\u{200D}') => {
                    group.extend(encode_char(chars.next().unwrap()));
                    if let Some(next) = chars.next() {
                        group.extend(encode_char(next));
                    }
                }
                Some(c) if is_variation_selector(c) || is_skin_tone(c) => {
                    group.extend(encode_char(chars.next().unwrap()));
                }
                _ => break,
            }
        }
        groups.push(group);
    }
    groups
}
