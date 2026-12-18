//! Remote AI services client for Speech-to-Text and Text Transformation.
//!
//! Two independently configurable slots — speech and text — each with its
//! own base URL, key, and model ID.
//!
//! Nothing is downloaded, cached, or executed locally.

mod chat;
mod checks;
mod client;
mod errors;
mod http;
mod models;
mod prompts;
mod provider;
mod stt_form;

pub(crate) use self::chat::transcript_over_pipeline_cap;
pub use self::chat::{output_token_budget, CUT_OFF_NEEDLE};
pub use self::checks::{CheckError, CheckKind};
pub use self::client::{AiClient, SttTextClient};
pub(crate) use self::errors::truncate_on_char_boundary;
pub use self::errors::{redact_url_for_display, NO_CREDIT_NEEDLE};
pub(crate) use self::models::{
    fixed_stream_models, model_id_is_listed, models_base_for, stt_models_query,
};
pub use self::prompts::{Mode, PromptCtx};
pub use self::provider::{normalise_language, should_translate, Provider};
pub(crate) use self::stt_form::openai_keywords;

/// The whole `ai` module's source (submodules first, the root last, so the
/// root's `#[cfg(test)]` tail is the final thing in it). The source-pin tests
/// read this, so a pinned line passes wherever it lives.
#[cfg(test)]
pub(crate) const MODULE_SOURCE: &str = concat!(
    include_str!("ai/http.rs"),
    include_str!("ai/errors.rs"),
    include_str!("ai/provider.rs"),
    include_str!("ai/models.rs"),
    include_str!("ai/stt_form.rs"),
    include_str!("ai/chat.rs"),
    include_str!("ai/prompts.rs"),
    include_str!("ai/client.rs"),
    include_str!("ai/checks.rs"),
    include_str!("ai.rs"),
);

// Items the tests below reach through `use super::*`.
#[cfg(test)]
use self::chat::cap_reply;
#[cfg(test)]
pub(crate) use self::chat::reply_char_limit;
#[cfg(test)]
pub use self::chat::{chat_payload, parse_chat_content};
#[cfg(test)]
use self::checks::deepgram_key_verdict;
#[cfg(test)]
pub use self::checks::{openrouter_key_verdict, status_check_kind, stt_probe_verdict};
#[cfg(test)]
pub(crate) use self::checks::{stream_key_check_url, stream_key_verdict};
#[cfg(test)]
use self::errors::upload_retry_delay;
#[cfg(test)]
pub use self::errors::{error_message, extract_error_detail, extract_host};
#[cfg(test)]
pub(crate) use self::http::upload_timeout;
#[cfg(test)]
use self::http::{
    push_capped, read_capped_body, read_error_body, CHAT_BODY_LIMIT, ERROR_BODY_LIMIT,
};
#[cfg(test)]
pub(crate) use self::models::parse_model_ids;
#[cfg(test)]
use self::prompts::{strip_transcript_tags, PROMPT_VOCABULARY_TERMS};
#[cfg(test)]
pub use self::prompts::{
    system_prompt, system_prompt_with, transcript_block, translation_system_prompt, GUARDRAIL,
    SELF_CORRECTION,
};
#[cfg(test)]
use self::provider::append_path;
#[cfg(test)]
pub use self::provider::input_language_hint;
#[cfg(test)]
pub(crate) use self::stt_form::is_gpt_transcribe;
#[cfg(test)]
pub use self::stt_form::{
    parse_transcript_response, stt_form_fields, whisper_prompt, Transcript,
    MISTRAL_MAX_CONTEXT_BIAS,
};
#[cfg(test)]
use crate::config::Config;

/// Test servers accept with a deadline so a client that never connects fails
/// the test instead of hanging it.
#[cfg(test)]
pub(crate) fn accept_within_5s(listener: &std::net::TcpListener) -> Option<std::net::TcpStream> {
    listener.set_nonblocking(true).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        if let Ok((stream, _)) = listener.accept() {
            stream.set_nonblocking(false).unwrap();
            return Some(stream);
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    None
}

#[cfg(test)]
mod tests;
