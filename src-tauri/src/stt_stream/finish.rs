//! Ending a stream: final text selection and post-processing.

use super::hub::StreamOutput;
use crate::ai::{self, Mode};
use crate::voice::{self, PipelineNotice, VoiceResult};
use tauri::{AppHandle, Emitter};

/// The text of a finished streaming take, or the "nothing heard" error.
///
/// No word or phrase is filtered (product decision 2026-10-12): only a
/// take with no text at all is refused.
pub(super) fn usable_stream_text(raw: &str) -> Result<String, String> {
    let text = raw.trim();
    if text.is_empty() {
        return Err("Couldn't hear that clearly, please try again.".into());
    }
    Ok(text.to_string())
}

pub async fn finish_and_post_process(
    stream_output: StreamOutput,
    core: &crate::Core,
    app: &AppHandle,
    mode_str: &str,
    segment: &str,
    style: Option<&str>,
    cancel_epoch_at_start: u64,
) -> Result<VoiceResult, String> {
    let text = usable_stream_text(&stream_output.text)?;
    // F-10: the same transcript cap the upload route applies; the inbound
    // byte budget bounds the wire, not the assembled text.
    if ai::transcript_over_pipeline_cap(&text) {
        return Err("The provider returned an oversized transcript; the take was refused.".into());
    }
    let cfg = core.config.get();
    let language = stream_output.language;
    let (transcript_text, processed, notice) = match post_process_stream_text(
        &core.ai,
        &cfg,
        text,
        language.as_deref(),
        mode_str,
        segment,
        style,
        cancel_epoch_at_start,
    )
    .await
    {
        StreamPost::Cancelled => return Ok(cancelled_stream_result(mode_str)),
        StreamPost::Command(text) => {
            return Ok(VoiceResult {
                transcript: text,
                processed: None,
                language,
                mode: mode_str.to_string(),
            })
        }
        StreamPost::EchoHeld(text) => {
            voice::emit_pipeline_notice(app, PipelineNotice::VocabularyEcho);
            let held = VoiceResult {
                transcript: text,
                processed: None,
                language,
                mode: mode_str.to_string(),
            };
            voice::emit_transcription_completed(app, &held);
            return Err(voice::VOCABULARY_ECHO_HELD.into());
        }
        StreamPost::Done {
            transcript,
            processed,
            notice,
        } => (transcript, processed, notice),
    };

    // M9: cancelled while transcribing -- nothing is saved or announced.
    if voice::cancelled_since(cancel_epoch_at_start) {
        crate::log::info("stt stream finish: the take was cancelled; its result was dropped");
        return Ok(VoiceResult {
            transcript: transcript_text,
            processed,
            language: language.clone(),
            mode: mode_str.to_string(),
        });
    }

    if let Some(notice) = notice {
        voice::emit_pipeline_notice(app, notice);
    }

    if let Some(reason) = &stream_output.degraded {
        crate::log::warn(&format!(
            "degraded delivery: {}",
            crate::log::bounded_provider_detail(reason)
        ));
        let _ = app.emit(
            "tamtama://notice",
            serde_json::json!({
                "title": "voice.degradedDeliveryTitle",
                "desc": "voice.degradedDeliveryDesc",
                "variant": "info",
            }),
        );
    }

    let result = VoiceResult {
        transcript: transcript_text,
        processed,
        language,
        mode: mode_str.to_string(),
    };

    voice::emit_transcription_completed(app, &result);
    Ok(result)
}

/// What the stream route makes of a finished transcript.
pub(crate) enum StreamPost {
    Cancelled,
    /// A command's instruction, as said.
    Command(String),
    /// The vocabulary read back (6.6): kept in Recent, not typed.
    EchoHeld(String),
    Done {
        transcript: String,
        processed: Option<String>,
        notice: Option<PipelineNotice>,
    },
}

/// The stream route's text step, without the events, so it runs against a
/// mock client in tests (M22): the echo guard, the user's rules, then the
/// translation or the text model. A transform failure delivers the verbatim
/// text with a notice.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn post_process_stream_text<C: ai::SttTextClient>(
    client: &C,
    cfg: &crate::config::Config,
    text: String,
    detected: Option<&str>,
    mode_str: &str,
    segment: &str,
    style: Option<&str>,
    cancel_epoch_at_start: u64,
) -> StreamPost {
    // Feature C: a command's instruction is used as said and saved by
    // `command_apply`, not here.
    if mode_str == crate::command::COMMAND_MODE {
        if voice::cancelled_since(cancel_epoch_at_start) {
            return StreamPost::Cancelled;
        }
        return StreamPost::Command(text);
    }

    // Feature B (6.6): the vocabulary read back is not the user's speech: it
    // is kept in Recent, nothing is typed, and the take fails.
    let echo = voice::vocabulary_echo_of(&text, &cfg.voice);
    if echo == crate::replace::Echo::Full {
        if voice::cancelled_since(cancel_epoch_at_start) {
            return StreamPost::Cancelled;
        }
        return StreamPost::EchoHeld(text);
    }
    // Feature B: the user's own rules, before the text model sees the text.
    let text = crate::replace::apply_config(&text, &cfg.voice);
    let mode = Mode::of(mode_str);
    let target = segment;
    let detected = detected.unwrap_or("");
    // F16-11: a provider that never reports a detected language (OpenAI-RT,
    // Deepgram nova-3 without a `languages` array) must not trigger an
    // English->English LLM pass on every AsIs take. Unknown means "don't
    // translate", not "differs from target". The sync path is unaffected: it
    // has its own two-pass language detection.
    let wants_translation =
        mode == Mode::AsIs && !detected.is_empty() && ai::should_translate(detected, target);

    let (transcript, processed, notice) = if wants_translation {
        if !crate::config::has_credentials(&cfg.ai, crate::config::KeySlot::Text) {
            (text, None, Some(PipelineNotice::TranslationNeedsKey))
        } else {
            // F16-12: the transcript is the take's product; a transform failure
            // degrades to verbatim delivery instead of discarding it.
            // F-36: a cancel drops the in-flight request instead of letting it
            // run (and bill) to completion.
            match voice::unless_cancelled(
                cancel_epoch_at_start,
                client.translate(cfg, &text, target),
            )
            .await
            {
                None => return StreamPost::Cancelled,
                Some(Ok(translated)) => (text, Some(translated), None),
                Some(Err(error)) => {
                    // The provider error string embeds a slice of the response
                    // body; it must never reach the rolling log (see the sync
                    // pipeline arm in voice.rs).
                    crate::log::warn(
                        "stream translation failed; delivering verbatim (detail withheld from the log)",
                    );
                    let notice = PipelineNotice::transform_failure(&error);
                    (text, None, Some(notice))
                }
            }
        }
    } else if mode.calls_text_model() && !text.is_empty() {
        let terms = crate::config::text_model_vocabulary(&cfg.voice);
        let ctx = ai::PromptCtx::for_take(style, &terms);
        match voice::unless_cancelled(
            cancel_epoch_at_start,
            client.process_with(cfg, &text, mode, &ctx),
        )
        .await
        {
            None => return StreamPost::Cancelled,
            Some(Ok(processed)) => (text, Some(processed), None),
            Some(Err(error)) => {
                crate::log::warn(
                    "stream transform failed; delivering verbatim (detail withheld from the log)",
                );
                (text, None, Some(PipelineNotice::transform_failure(&error)))
            }
        }
    } else {
        (text, None, None)
    };
    let notice =
        notice.or((echo == crate::replace::Echo::Tail).then_some(PipelineNotice::VocabularyTail));
    StreamPost::Done {
        transcript,
        processed,
        notice,
    }
}

/// F-36: what a stream finish returns when its take was cancelled while the
/// text model was still working. The renderer discards it.
pub(super) fn cancelled_stream_result(mode: &str) -> VoiceResult {
    crate::log::info("stt stream finish: the take was cancelled; the provider request was dropped");
    VoiceResult {
        transcript: String::new(),
        processed: None,
        language: None,
        mode: mode.to_string(),
    }
}
