//! Synthetic keystroke delivery: Ctrl+V paste, Unicode typing, auto-Enter.

mod deliver;
mod elevation;
mod keys;
mod sanitize;
mod send;
mod target;

pub use self::deliver::{
    __cmd__cancel_injection, __cmd__inject_enter, __cmd__inject_paste, __cmd__inject_text,
    __cmd__paste_text_for_target, __tauri_command_name_cancel_injection,
    __tauri_command_name_inject_enter, __tauri_command_name_inject_paste,
    __tauri_command_name_inject_text, __tauri_command_name_paste_text_for_target,
};
pub use self::deliver::{
    cancel_injection, cancel_injection_now, inject_enter, inject_paste, inject_text,
    paste_text_for_target,
};
pub(super) use self::elevation::pid_rejects_synthetic_input;
pub use self::keys::wait_for_hotkey_release;
pub use self::sanitize::sanitize_for_output;
pub(crate) use self::sanitize::validate_output_text_length;
pub use self::send::{enter_sends_message, send_ctrl_c_for_hotkey, send_ctrl_v_for_hotkey};
pub use self::target::process_image_is_console;
pub(super) use self::target::{process_image_path, window_app_pid};

/// The whole `inject` module's source (submodules first, the root last, so the
/// root's `#[cfg(test)]` tail is the final thing in it). The source-pin tests
/// read this, so a pinned line passes wherever it lives.
#[cfg(test)]
pub(crate) const MODULE_SOURCE: &str = concat!(
    include_str!("inject/keys.rs"),
    include_str!("inject/send.rs"),
    include_str!("inject/elevation.rs"),
    include_str!("inject/sanitize.rs"),
    include_str!("inject/target.rs"),
    include_str!("inject/deliver.rs"),
    include_str!("inject.rs"),
);

// Items the tests below reach through `use super::*`.
#[cfg(test)]
pub use self::deliver::InjectOutcome;
#[cfg(test)]
use self::deliver::{
    enter_body, enter_reply, live_epoch, paste_body, run_delivery, run_enter, text_to_watch,
    typed_body, EnterOutcome, CANCELLED_MESSAGE, DELIVERED_EPOCH, INJECT_EPOCH, NO_DELIVERY,
    PREPARED_PASTE,
};
#[cfg(test)]
pub(crate) use self::elevation::ELEVATED_TARGET;
#[cfg(test)]
pub use self::elevation::{elevation_log_line, uipi_blocks_input};
#[cfg(test)]
use self::elevation::{send_only_to_a_reliable_target, NO_PASTE_TARGET, NO_TYPING_TARGET};
#[cfg(test)]
pub use self::keys::{
    all_hotkey_modifier_vks, ctrl_c_keyboard_inputs, ctrl_v_keyboard_inputs, hotkey_main_vk,
    hotkey_modifier_vks, missing_key_ups, plan_typed_keys, restore_hotkey_modifier_vks,
    restore_if_shortcut_held, restore_targets, shift_insert_keyboard_inputs, typed_restore_targets,
    unicode_char_groups, TypedKey,
};
#[cfg(test)]
pub use self::sanitize::{
    normalise_line_breaks, paste_is_safe_for_target, sanitize_for_synthetic_input,
    strip_line_breaks, text_for_paste_target,
};
#[cfg(test)]
pub(crate) use self::sanitize::{validate_typed_text_length, MAX_TYPED_TEXT_CHARS};
#[cfg(test)]
use self::send::{send_char_chunks, ChunkAbort, INJECTION_CHUNK_EVENTS, INJECTION_CHUNK_PAUSE_MS};
#[cfg(test)]
pub use self::target::{
    auto_enter_allowed, console_check_pid, paste_chord_for_image, paste_target_pid,
    target_is_terminal, uwp_app_pid, PasteChord,
};
#[cfg(test)]
use super::uia::FocusedControl;
#[cfg(test)]
use crate::voice::MAX_PROCESS_TEXT_CHARS;

#[cfg(test)]
mod tests;
