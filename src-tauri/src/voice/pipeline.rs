//! The transcription pipeline: passes, notices and the `transcribe` command.

use super::cancel::cancel_epoch;
use super::cancel::cancelled_since;
use super::cancel::unless_cancelled;
use super::recents::emit_transcription_completed;
use super::types::validate_take_labels;
use super::types::TranscribeArgs;
use super::types::VoiceResult;
use crate::ai::{should_translate, Mode, Provider, SttTextClient};
use crate::config::Config;
use tauri::{AppHandle, Emitter, State};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChosenPass {
    Pass1,
    Pass2,
}

pub const AUTO_DISAMBIGUATION_MARGIN: f64 = 0.15;

/// Compares avg_logprob of Pass 1 (unconstrained) vs Pass 2 (forced opposite language).
/// Forcing the wrong language produces phonetic garbage and a markedly lower avg_logprob.
/// If Pass 2's logprob exceeds Pass 1 by more than `margin`, Pass 2 is chosen.
/// Otherwise (or if metrics are missing/equal within margin), Pass 1 is preferred.
pub fn pick_better_pass(logprob1: Option<f64>, logprob2: Option<f64>, margin: f64) -> ChosenPass {
    match (logprob1, logprob2) {
        (Some(l1), Some(l2)) => {
            if l2 > l1 + margin {
                ChosenPass::Pass2
            } else {
                ChosenPass::Pass1
            }
        }
        _ => ChosenPass::Pass1,
    }
}

/// The language pass 1 names. None for providers that detect it; Cohere
/// Transcribe Arabic reads Arabic and English but detects neither (F5), so it
/// gets the take's language, Arabic when the take has none (Settings offers it
/// no Auto).
pub(super) fn pass_one_language(cfg: &Config, segment: &str) -> Option<&'static str> {
    if crate::ai::Provider::of(&cfg.ai.stt_provider) != crate::ai::Provider::Cohere {
        return None;
    }
    Some(match crate::ai::normalise_language(segment).as_str() {
        "en" => "en",
        _ => "ar",
    })
}

/// What one completed take produced: the result plus an optional user-facing
/// notice the command layer must emit (currently only "translation needs a
/// key" — a degrade, not an error).
#[derive(Debug)]
pub struct PipelineOutcome {
    pub result: VoiceResult,
    pub notice: Option<PipelineNotice>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PipelineNotice {
    TranslationNeedsKey,
    TransformFailed,
    /// X-4: the text model's reply stopped at the token limit.
    TransformCutOff,
    /// X-7: the text provider has no credit or hit a spending limit.
    TransformNoCredit,
    /// Feature B (6.6): the take ends with the vocabulary read back; it was
    /// delivered as heard.
    VocabularyTail,
    /// Feature B (6.6): the whole take is the vocabulary read back. Nothing
    /// is typed; the text is kept in Recent and the take fails with
    /// `VOCABULARY_ECHO_HELD`.
    VocabularyEcho,
}

/// The error a take ends with when it was only the vocabulary read back.
pub const VOCABULARY_ECHO_HELD: &str =
    "Tamtama heard only your technical terms, so nothing was typed. The text is under Recent.";

/// Feature B (6.6): the echo check both pipelines run on the provider's
/// text, before the user's rules change it.
pub fn vocabulary_echo_of(text: &str, voice: &crate::config::Voice) -> crate::replace::Echo {
    crate::replace::vocabulary_echo(
        text,
        &crate::config::vocabulary_by_usage(voice),
        crate::replace::FoldOpts::of(voice),
    )
}

impl PipelineNotice {
    /// The notice for a failed rewrite/translation. Only the category leaves
    /// this function: the error text embeds the provider's reply and never
    /// reaches the log or the UI.
    pub fn transform_failure(error: &str) -> Self {
        if error.contains(crate::ai::CUT_OFF_NEEDLE) {
            Self::TransformCutOff
        } else if error.contains(crate::ai::NO_CREDIT_NEEDLE) {
            Self::TransformNoCredit
        } else {
            Self::TransformFailed
        }
    }

    /// The (title, description) i18n keys both delivery paths emit.
    pub fn i18n_keys(self) -> (&'static str, &'static str) {
        match self {
            Self::TranslationNeedsKey => (
                "voice.translationNeedsKeyTitle",
                "voice.translationNeedsKeyDesc",
            ),
            Self::TransformFailed => ("voice.transformFailedTitle", "voice.transformFailedDesc"),
            Self::TransformCutOff => ("voice.transformCutOffTitle", "voice.transformCutOffDesc"),
            Self::TransformNoCredit => (
                "voice.transformNoCreditTitle",
                "voice.transformNoCreditDesc",
            ),
            Self::VocabularyTail => ("voice.vocabTailTitle", "voice.vocabTailDesc"),
            Self::VocabularyEcho => ("voice.vocabEchoTitle", "voice.vocabEchoDesc"),
        }
    }
}

/// The one way both delivery paths announce a pipeline notice.
pub fn emit_pipeline_notice(app: &tauri::AppHandle, notice: PipelineNotice) {
    let (title, desc) = notice.i18n_keys();
    // Every Rust notice is "info" to the widget (R-10: it waits for idle);
    // `severity` only colours the control panel's toast.
    let severity = if notice == PipelineNotice::VocabularyEcho {
        "error"
    } else {
        "info"
    };
    let _ = app.emit(
        "tamtama://notice",
        serde_json::json!({ "title": title, "desc": desc, "variant": "info", "severity": severity }),
    );
}

/// The whole take pipeline — two-pass disambiguation, gating, mode/translation
/// selection — extracted from the command so it can be executed against a mock
/// in tests. Previously the gating decisions were verified only by
/// `include_str!` source greps (which pass even when the gated call is
/// unreachable dead code); this is the executable counterpart.
pub async fn run_transcription_pipeline<C: SttTextClient>(
    client: &C,
    cfg: &Config,
    args: &TranscribeArgs,
    audio_bytes: Vec<u8>,
) -> Result<PipelineOutcome, String> {
    let is_auto = args.segment.eq_ignore_ascii_case("auto");
    let pass1_lang = pass_one_language(cfg, &args.segment);

    let mut transcript = if is_auto {
        let pass1 = client
            .transcribe(cfg, audio_bytes.clone(), &args.mime, pass1_lang)
            .await?;
        let detected_lang = pass1.language.as_deref().unwrap_or("");
        // The forced-language second pass doubles the STT cost. When the user
        // has turned it off (`voice.twoPassAuto`), trust the single-pass
        // detection instead of spending a second provider call. X-2: a pass 1
        // with no confidence can never lose (`pick_better_pass` keeps it), so
        // a second pass would be paid for and thrown away.
        let opposite_lang = if cfg.voice.two_pass_auto && pass1.avg_logprob.is_some() {
            match crate::ai::normalise_language(detected_lang).as_str() {
                "ar" => Some("en"),
                "en" => Some("ar"),
                _ => None,
            }
        } else {
            None
        };

        if let Some(forced_lang) = opposite_lang {
            if let Ok(pass2) = client
                .transcribe_once(cfg, audio_bytes, &args.mime, Some(forced_lang))
                .await
            {
                if pick_better_pass(
                    pass1.avg_logprob,
                    pass2.avg_logprob,
                    AUTO_DISAMBIGUATION_MARGIN,
                ) == ChosenPass::Pass2
                {
                    pass2
                } else {
                    pass1
                }
            } else {
                pass1
            }
        } else {
            pass1
        }
    } else {
        // An explicit selection is a promise about the spoken language, but it
        // is used as the OUTPUT language (L-2), never as an input hint -- the
        // provider auto-detects. With accented speech that detection can
        // disagree with the user's own declaration; the misdetected transcript
        // used to be delivered as-is and then "translated" by the text model,
        // turning a detection miss into confident nonsense in the wrong
        // language. Run the same disambiguation AUTO uses: a forced pass in
        // the selected language, picked by avg_logprob only if it beats pass 1
        // by the margin. A genuine cross-language take (the user really spoke
        // the other language and wants a translation) still wins pass 1 and
        // still translates below; only the misdetection is corrected.
        let pass1 = client
            .transcribe(cfg, audio_bytes.clone(), &args.mime, pass1_lang)
            .await?;
        let detected_norm = crate::ai::normalise_language(pass1.language.as_deref().unwrap_or(""));
        let target_norm = crate::ai::normalise_language(&args.segment);
        let is_selectable_language = |l: &str| matches!(l, "en" | "ar");
        // M20: a detected language that is neither Arabic nor English (the
        // Whisper misdetection: English heard as Turkish) is distrusted the
        // same way. A provider that reports no language at all gets no second
        // pass: there is nothing to disagree with.
        let forced_lang = if cfg.voice.two_pass_auto
            && pass1.avg_logprob.is_some()
            && !detected_norm.is_empty()
            && detected_norm != target_norm
            && is_selectable_language(&target_norm)
        {
            Some(target_norm.as_str())
        } else {
            None
        };

        if let Some(lang) = forced_lang {
            if let Ok(pass2) = client
                .transcribe_once(cfg, audio_bytes, &args.mime, Some(lang))
                .await
            {
                if pick_better_pass(
                    pass1.avg_logprob,
                    pass2.avg_logprob,
                    AUTO_DISAMBIGUATION_MARGIN,
                ) == ChosenPass::Pass2
                {
                    pass2
                } else {
                    pass1
                }
            } else {
                pass1
            }
        } else {
            pass1
        }
    };

    // Decision 2026-10-12 (product owner): no word or phrase is ever filtered.
    // The provider's text is delivered as heard: no confidence gate and no
    // "known hallucination" list. Only a take with no text at all is refused,
    // because delivering "success" with nothing in it is worse than a
    // retryable error.
    if transcript.text.trim().is_empty() {
        return Err("Couldn't hear that clearly, please try again.".into());
    }
    // Feature C: a command's instruction is used as said: no echo guard, no
    // rules, no text model, no translation.
    if args.mode == crate::command::COMMAND_MODE {
        return Ok(PipelineOutcome {
            result: VoiceResult {
                transcript: transcript.text,
                processed: None,
                language: transcript.language,
                mode: args.mode.clone(),
            },
            notice: None,
        });
    }
    // Feature B (6.6): the vocabulary read back is not the user's speech.
    let echo = vocabulary_echo_of(&transcript.text, &cfg.voice);
    if echo == crate::replace::Echo::Full {
        return Ok(PipelineOutcome {
            result: VoiceResult {
                transcript: transcript.text,
                processed: None,
                language: transcript.language,
                mode: args.mode.clone(),
            },
            notice: Some(PipelineNotice::VocabularyEcho),
        });
    }
    // Feature B: the user's own rules, before the text model sees the text.
    transcript.text = crate::replace::apply_config(&transcript.text, &cfg.voice);

    let mode = Mode::of(&args.mode);
    // L-2: the spoken-language selection is the OUTPUT language, not an input
    // hint. For the modes that call the text model, the target is baked into
    // the prompt (system_prompt). For as-is, the transcript is delivered
    // verbatim unless the selected language differs from the one detected, in
    // which case it is translated by the text model. `args.segment` is the
    // selection the recorder was told to deliver, so it is the target.
    let target = args.segment.as_str();
    let detected = transcript.language.as_deref().unwrap_or("");
    // F16-11 parity: the streaming decision refuses an empty detected
    // language; a provider that reports none (Cohere's json format) must not
    // buy a same-language LLM pass on every as-is take.
    let wants_translation =
        mode == Mode::AsIs && !detected.is_empty() && should_translate(detected, target);

    let (transcript_text, processed, notice) = if wants_translation {
        if !crate::config::has_credentials(&cfg.ai, crate::config::KeySlot::Text) {
            // Step 6: degrade, don't fail. A user with only a speech key has a
            // working product; turning their next dictation into an error would
            // be a regression caused by a feature they did not ask for. Deliver
            // the spoken-language text and say why it was not translated.
            (
                transcript.text.clone(),
                None,
                Some(PipelineNotice::TranslationNeedsKey),
            )
        } else {
            // FA-04: a good STT result must survive a text-model outage. The
            // `?` here discarded a fully transcribed take because the
            // translate call failed — the streaming path has degraded this
            // way since F16-12; the sync path now does too.
            match client.translate(cfg, &transcript.text, target).await {
                Ok(translated) => (transcript.text.clone(), Some(translated), None),
                Err(error) => {
                    // The provider error string embeds a slice of the response
                    // body; a provider that echoes its input would carry
                    // dictated text into the rolling log. The UI carries the
                    // TransformFailed notice instead.
                    crate::log::warn(
                        "text-model translate failed; delivering verbatim (detail withheld from the log)",
                    );
                    (
                        transcript.text.clone(),
                        None,
                        Some(PipelineNotice::transform_failure(&error)),
                    )
                }
            }
        }
    } else if mode.calls_text_model() && !transcript.text.is_empty() {
        // FA-04: same degrade for rewrite/technical/structured — an outage in
        // the text model must not swallow the transcript.
        let terms = crate::config::text_model_vocabulary(&cfg.voice);
        let ctx = crate::ai::PromptCtx::for_take(args.style.as_deref(), &terms);
        match client.process_with(cfg, &transcript.text, mode, &ctx).await {
            Ok(processed) => (transcript.text.clone(), Some(processed), None),
            Err(error) => {
                // Same contract as the translate arm above: never log the
                // provider's error detail.
                crate::log::warn(
                    "text-model process failed; delivering verbatim (detail withheld from the log)",
                );
                (
                    transcript.text.clone(),
                    None,
                    Some(PipelineNotice::transform_failure(&error)),
                )
            }
        }
    } else {
        (transcript.text.clone(), None, None)
    };

    let result = VoiceResult {
        transcript: transcript_text,
        processed,
        language: transcript.language,
        mode: args.mode.clone(),
    };
    let notice =
        notice.or((echo == crate::replace::Echo::Tail).then_some(PipelineNotice::VocabularyTail));
    Ok(PipelineOutcome { result, notice })
}

#[tauri::command]
pub async fn transcribe(
    app: AppHandle,
    core: State<'_, crate::Core>,
    args: TranscribeArgs,
) -> Result<VoiceResult, String> {
    validate_take_labels(&args.mode, &args.segment)?;
    crate::app_style::validate_style(args.style.as_deref())?;
    let cancel_epoch_at_start = cancel_epoch();
    let cfg = core.config.get();
    // Defense in depth for streaming providers: the renderer already
    // keeps streaming providers off this path, but the command itself must too.
    // Provider::of maps streaming providers to OpenAI-compatible shape and accepts WAV,
    // so a direct invoke would POST to /v1/audio/transcriptions -- a route that does not
    // exist for streaming providers, by design (F5-07). Checked before the decode so the
    // refusal costs nothing.
    if crate::stt_stream::streaming_backend(&cfg.ai.stt_provider).is_some() {
        return Err(format!(
            "{} is streaming-only. Use the live dictation path; the upload route does not exist.",
            cfg.ai.stt_provider
        ));
    }
    let audio_bytes = args.audio_bytes()?;
    if audio_bytes.is_empty() {
        return Err("No audio was recorded.".into());
    }

    let provider = Provider::of(&cfg.ai.stt_provider);
    if !provider.accepts(&args.mime) {
        return Err(format!(
            "This provider does not accept {}. Tamtama converts to WAV for it — please try again.",
            args.mime
        ));
    }

    let Some(outcome) = unless_cancelled(
        cancel_epoch_at_start,
        run_transcription_pipeline(&core.ai, &cfg, &args, audio_bytes),
    )
    .await
    else {
        // F-36: the provider request was dropped mid-flight; the renderer
        // discards whatever comes back for a cancelled take.
        crate::log::info("transcribe: the take was cancelled; the provider request was dropped");
        return Ok(VoiceResult {
            transcript: String::new(),
            processed: None,
            language: None,
            mode: args.mode.clone(),
        });
    };
    let outcome = outcome?;
    // M9: cancelled while transcribing -- nothing is saved or announced. The
    // renderer discards the returned value (its take is stale).
    if cancelled_since(cancel_epoch_at_start) {
        crate::log::info("transcribe: the take was cancelled; its result was dropped");
        return Ok(outcome.result);
    }
    // Feature C: an instruction is not a dictation; `command_apply` saves
    // the command once it has a result.
    if outcome.result.mode == crate::command::COMMAND_MODE {
        return Ok(outcome.result);
    }
    // A-031: the sync path matched a single notice variant, so a transform
    // failure degraded to verbatim with no notice anywhere — only the
    // streaming path emitted. One shared emission contract for both paths.
    if let Some(notice) = outcome.notice {
        emit_pipeline_notice(&app, notice);
    }
    emit_transcription_completed(&app, &outcome.result);
    if outcome.notice == Some(PipelineNotice::VocabularyEcho) {
        return Err(VOCABULARY_ECHO_HELD.into());
    }
    Ok(outcome.result)
}
