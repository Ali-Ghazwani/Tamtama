//! Speech-to-text requests: form fields, prompts and transcript parsing.

use super::provider::input_language_hint;
use super::provider::Provider;
use serde::{Deserialize, Serialize};

/// The fixed start of the Whisper `prompt` (cf4ca01: it curbs language
/// hallucination on short clips; it stays until a live A/B says otherwise).
pub(super) const WHISPER_PROMPT: &str = "Voice dictation transcript.";

/// X-1, P-03: the prompt budget, in UTF-8 bytes. Whisper reads at most 224
/// prompt tokens (OpenAI keeps the last 224, Groq refuses more). Its
/// tokenizer is byte-level BPE, so a token is at least one byte and the byte
/// length bounds the tokens whatever the terms look like (`AC-42`, `k8s` and
/// Arabic cost close to a token per character); 220 keeps a small margin.
pub(super) const WHISPER_PROMPT_BYTES: usize = 220;

/// X-1: the Whisper `prompt` with the user's terms. The list is ordered by
/// importance (Settings: "put the most important first"), so the first terms
/// that fit the budget are kept, and they are written most important last:
/// Whisper weighs the end of its prompt most.
pub fn whisper_prompt(vocabulary: &[String]) -> String {
    const LEAD: &str = " Terms: ";
    const SEPARATOR: &str = ", ";
    let mut used = WHISPER_PROMPT.len() + LEAD.len();
    let mut kept: Vec<&str> = Vec::new();
    for term in vocabulary
        .iter()
        .map(|t| t.trim())
        .filter(|t| !t.is_empty())
    {
        let cost = term.len() + if kept.is_empty() { 0 } else { SEPARATOR.len() };
        if used + cost > WHISPER_PROMPT_BYTES {
            break;
        }
        used += cost;
        kept.push(term);
    }
    if kept.is_empty() {
        return WHISPER_PROMPT.to_string();
    }
    kept.reverse();
    format!("{WHISPER_PROMPT}{LEAD}{}", kept.join(SEPARATOR))
}

/// Mistral's `context_bias` takes at most 100 single words or phrases joined
/// by underscores, no commas (docs.mistral.ai, audio transcription).
pub const MISTRAL_MAX_CONTEXT_BIAS: usize = 100;

pub(super) fn mistral_context_bias(vocabulary: &[String]) -> Vec<String> {
    vocabulary
        .iter()
        .map(|t| {
            t.replace(',', "")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join("_")
        })
        .filter(|t| !t.is_empty())
        .take(MISTRAL_MAX_CONTEXT_BIAS)
        .collect()
}

/// The model name without a router prefix such as `openai/`, lowercased.
pub(super) fn bare_model_name(model: &str) -> String {
    let model = model.trim().to_ascii_lowercase();
    model.rsplit('/').next().unwrap_or("").to_string()
}

/// OA-02: OpenAI's gpt-*-transcribe upload models (with or without a router
/// prefix). They answer in `json`; `verbose_json` is whisper-1's.
pub(crate) fn is_gpt_transcribe(model: &str) -> bool {
    let name = bare_model_name(model);
    name.starts_with("gpt-") && name.contains("transcribe")
}

/// OA-03/04, P-01: only `gpt-transcribe` (and its dated snapshots) takes the
/// language as `languages[]` and the terms as `keywords[]`; gpt-4o-transcribe
/// and its mini keep the singular `language` and `prompt` (OpenAI
/// speech-to-text guide, 2026-10-16).
pub(crate) fn takes_openai_plural_fields(model: &str) -> bool {
    let name = bare_model_name(model);
    name == "gpt-transcribe" || name.starts_with("gpt-transcribe-")
}

/// The most `keywords` an OpenAI transcription request takes.
pub(super) const MAX_OPENAI_KEYWORDS: usize = 100;

/// The user's terms as OpenAI `keywords`, in list order: the first 100; a
/// term with `<`, `>` or a line break is dropped (the reference refuses
/// them). Shared by the upload models and OpenAI Realtime.
pub(crate) fn openai_keywords(vocabulary: &[String]) -> Vec<&str> {
    vocabulary
        .iter()
        .map(|t| t.trim())
        .filter(|t| !t.is_empty() && !t.contains(['<', '>', '\r', '\n']))
        .take(MAX_OPENAI_KEYWORDS)
        .collect()
}

/// The text fields of one upload transcription request, in order; the
/// caller adds the audio file. One pure function, so every field each
/// provider gets is testable without a server.
///
/// HC-C3: only providers whose references document a field get it. Cohere's
/// schema is exactly {model, language, file, temperature}; Mistral's and
/// OpenRouter's audio references document no `prompt`, and Mistral's no
/// `response_format` either.
///
/// X-1: the user's terms reach Whisper-style providers in `prompt` and
/// Mistral as repeated `context_bias` fields; Cohere and OpenRouter document
/// no such field (Settings says so).
pub fn stt_form_fields(
    provider_name: &str,
    model: &str,
    language: Option<&str>,
    vocabulary: &[String],
) -> Vec<(&'static str, String)> {
    let name = provider_name.trim().to_ascii_lowercase();
    let provider = Provider::of(&name);
    let gpt_transcribe = is_gpt_transcribe(model);
    // OpenRouter routes the model under its own field set; the OpenAI-only
    // plural fields go to OpenAI-compatible endpoints only.
    let openai_plural = takes_openai_plural_fields(model) && name != "openrouter";
    let mut fields = vec![("model", model.to_string())];
    if openai_plural {
        for term in openai_keywords(vocabulary) {
            fields.push(("keywords[]", term.to_string()));
        }
    } else if !matches!(name.as_str(), "cohere" | "mistral" | "openrouter") {
        fields.push(("prompt", whisper_prompt(vocabulary)));
    }
    if name == "mistral" {
        for term in mistral_context_bias(vocabulary) {
            fields.push(("context_bias", term));
        }
    }
    if !matches!(name.as_str(), "cohere" | "mistral") {
        // verbose_json returns the detected language in the `language`
        // field; json returns text only. The detected language is what lets
        // the caller decide whether the output must be translated (see
        // should_translate in voice.rs), so it is a prerequisite for L-2,
        // not an optimisation.
        // OA-02: gpt-*-transcribe refuses verbose_json; its json carries the
        // language in `languages` (parse_transcript_response reads both).
        let format = if gpt_transcribe {
            "json"
        } else {
            provider.stt_response_format()
        };
        fields.push(("response_format", format.into()));
    }
    // Greedy decoding. Whisper's default samples with a non-zero
    // temperature and falls back to a higher one when its own
    // confidence heuristics trip; on a short clip that is when it
    // produces a fluent sentence in a language nobody spoke. Observed
    // on real takes: English speech returned as Arabic, and on the next
    // take as Turkish. Temperature 0 removes the sampling half of that
    // failure. It does NOT remove the language-detection half -- that
    // is decided by the provider from a short window and is outside
    // this application's control; the transcript is delivered in the
    // language the provider reports, and any translation the user asked
    // for happens afterwards, from that transcript (see voice.rs).
    fields.push(("temperature", "0".into()));
    if let Some(lang) = language.or_else(|| input_language_hint(provider)) {
        // OA-04: gpt-*-transcribe takes the plural list.
        let field = if openai_plural {
            "languages[]"
        } else {
            "language"
        };
        fields.push((field, lang.to_string()));
    }
    fields
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Transcript {
    pub text: String,
    pub language: Option<String>,
    pub avg_logprob: Option<f64>,
    pub no_speech_prob: Option<f64>,
}

/// OA-03: gpt-*-transcribe reports `languages: [{"code": "en"}, ...]` (or
/// plain strings) instead of `language`; the first one is the language.
/// An empty list is an unknown language.
pub(super) fn first_listed_language(body: &serde_json::Value) -> Option<&str> {
    let first = body.get("languages")?.as_array()?.first()?;
    first
        .as_str()
        .or_else(|| first.get("code").and_then(|c| c.as_str()))
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

pub fn parse_transcript_response(body: &serde_json::Value) -> Transcript {
    let (avg_logprob, no_speech_prob) =
        if let Some(segments) = body.get("segments").and_then(|v| v.as_array()) {
            if segments.is_empty() {
                (None, None)
            } else {
                let mut sum_logprob = 0.0;
                let mut count_logprob = 0;
                let mut sum_no_speech = 0.0;
                let mut count_no_speech = 0;

                for seg in segments {
                    if let Some(lp) = seg.get("avg_logprob").and_then(|v| v.as_f64()) {
                        sum_logprob += lp;
                        count_logprob += 1;
                    }
                    if let Some(nsp) = seg.get("no_speech_prob").and_then(|v| v.as_f64()) {
                        sum_no_speech += nsp;
                        count_no_speech += 1;
                    }
                }

                (
                    if count_logprob > 0 {
                        Some(sum_logprob / count_logprob as f64)
                    } else {
                        None
                    },
                    if count_no_speech > 0 {
                        Some(sum_no_speech / count_no_speech as f64)
                    } else {
                        None
                    },
                )
            }
        } else {
            (None, None)
        };

    Transcript {
        text: body
            .get("text")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .trim()
            .to_string(),
        language: body
            .get("language")
            .and_then(|v| v.as_str())
            .or_else(|| first_listed_language(body))
            .map(|s| s.to_string()),
        avg_logprob,
        no_speech_prob,
    }
}
