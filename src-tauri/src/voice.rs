//! Voice and ASR commands for Tamtama.

mod cancel;
mod connection;
mod pipeline;
mod recents;
mod service_test;
mod status;
mod stt_check;
mod types;

pub use self::cancel::cancel_transcription;
pub(crate) use self::cancel::{
    __cmd__cancel_transcription, __tauri_command_name_cancel_transcription,
};
pub(crate) use self::cancel::{cancel_epoch, cancelled_since, unless_cancelled};
pub(crate) use self::connection::{
    __cmd__auto_check_connection, __cmd__test_connection,
    __tauri_command_name_auto_check_connection, __tauri_command_name_test_connection,
};
pub use self::connection::{auto_check_connection, test_connection};
pub(crate) use self::pipeline::{__cmd__transcribe, __tauri_command_name_transcribe};
pub use self::pipeline::{
    emit_pipeline_notice, transcribe, vocabulary_echo_of, PipelineNotice, VOCABULARY_ECHO_HELD,
};
pub(crate) use self::recents::{command_recent, emit_transcription_completed, save_recent};
pub use self::service_test::test_service_connection;
pub(crate) use self::service_test::{
    __cmd__test_service_connection, __tauri_command_name_test_service_connection,
};
pub use self::status::voice_status;
pub(crate) use self::status::{__cmd__voice_status, __tauri_command_name_voice_status};
pub(crate) use self::types::MAX_PROCESS_TEXT_CHARS;
pub use self::types::{validate_take_labels, VoiceResult};

/// The whole `voice` module's source (submodules first, the root last, so the
/// root's `#[cfg(test)]` tail is the final thing in it). The source-pin tests
/// read this, so a pinned line passes wherever it lives.
#[cfg(test)]
pub(crate) const MODULE_SOURCE: &str = concat!(
    include_str!("voice/types.rs"),
    include_str!("voice/status.rs"),
    include_str!("voice/pipeline.rs"),
    include_str!("voice/cancel.rs"),
    include_str!("voice/recents.rs"),
    include_str!("voice/connection.rs"),
    include_str!("voice/stt_check.rs"),
    include_str!("voice/service_test.rs"),
    include_str!("voice.rs"),
);

// Items the tests below reach through `use super::*`.
#[cfg(test)]
pub use self::connection::ConnectionTest;
#[cfg(test)]
pub(crate) use self::connection::{
    cached_connection_check, connection_check_worth_keeping, connection_fingerprint,
    connection_verdict, service_state,
};
#[cfg(test)]
pub use self::pipeline::{pick_better_pass, run_transcription_pipeline, ChosenPass};
#[cfg(test)]
use self::recents::recent_item_from;
#[cfg(test)]
pub use self::status::status_of;
#[cfg(test)]
use self::stt_check::{
    check_stt_endpoint, connection_slots_share_probe, stt_capability_check, SttCapabilityCheck,
};
#[cfg(test)]
pub use self::types::TranscribeArgs;
#[cfg(test)]
use self::types::MAX_AUDIO_BYTES;
#[cfg(test)]
use crate::config::Config;

#[cfg(test)]
mod tests;
