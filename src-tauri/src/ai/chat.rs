//! Text-model requests: payloads, token budgets and reply parsing.

use super::errors::extract_host;
use super::errors::truncate_on_char_boundary;
use super::prompts::find_ascii_ci;

// The transcript cap shared with the delivery pipeline (voice.rs). The 25 MB
// body cap bounds the WIRE response, not the parsed `text` field: a malicious
// or compromised STT endpoint must not park a body-sized string in the
// result, the recents, the LLM request, or the injection path.
pub(crate) fn transcript_over_pipeline_cap(text: &str) -> bool {
    text.chars().count() > crate::voice::MAX_PROCESS_TEXT_CHARS
}

pub(super) const OVERSIZED_TRANSFORM_INPUT: &str =
    "The transcript is too large to send to the text model; delivering it verbatim.";

/// X-4: the words every "cut off at the token limit" error carries; the
/// pipeline reads them to pick the notice (`PipelineNotice::transform_failure`).
pub const CUT_OFF_NEEDLE: &str = "cut off at the token limit";

/// Extracts choices[0].message.content, refusing an empty/absent one.
/// A 200 with an unexpected shape must fail loudly: an empty Ok here is
/// delivered as a successful (empty) rewrite/translation.
///
/// X-4: a reply stopped at the token limit (`finish_reason` "length", or
/// Mistral's "model_length") or one that ended in an error (OpenRouter's
/// "error") is refused too: it would be delivered as a finished text.
pub fn parse_chat_content(body: &serde_json::Value, stage: &str) -> Result<String, String> {
    let Some(choice) = body.get("choices").and_then(|c| c.get(0)) else {
        // A 200 can carry an `error` object instead of choices (OpenRouter).
        if let Some(detail) = body
            .get("error")
            .and_then(|e| e.get("message").or(Some(e)))
            .and_then(|m| m.as_str())
        {
            return Err(truncate_on_char_boundary(
                &format!("{stage} returned an error: {detail}"),
                200,
            ));
        }
        return Err(format!("{stage} returned no content (empty response)."));
    };
    match choice.get("finish_reason").and_then(|r| r.as_str()) {
        Some("length" | "model_length") => {
            return Err(format!("{stage} reply was {CUT_OFF_NEEDLE}."));
        }
        Some("error") => return Err(format!("{stage} reply ended with an error.")),
        _ => {}
    }
    let content = match choice.get("message").and_then(|m| m.get("content")) {
        Some(serde_json::Value::String(text)) => text.clone(),
        // Typed chunks (Mistral reasoning models): only `text` chunks are the
        // reply; `thinking` chunks are not.
        Some(serde_json::Value::Array(chunks)) => chunks
            .iter()
            .filter(|c| c.get("type").and_then(|t| t.as_str()) == Some("text"))
            .filter_map(|c| c.get("text").and_then(|t| t.as_str()))
            .collect(),
        _ => String::new(),
    };
    let content = strip_reasoning(&content, stage)?;
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Err(format!("{stage} returned no content (empty response)."));
    }
    Ok(trimmed.to_string())
}

/// F-37: reasoning models put their thinking in the reply as
/// `<think>…</think>`; it is not the transformed text. Some templates open the
/// block in the prompt, so a lone leading `</think>` ends it too. A block that
/// never closes means the model ran out of tokens mid-thought: refuse, and the
/// caller delivers the transcript verbatim.
pub(super) fn strip_reasoning(content: &str, stage: &str) -> Result<String, String> {
    const OPEN: &str = "<think>";
    const CLOSE: &str = "</think>";
    let mut rest = content;
    if let Some(close) = find_ascii_ci(rest, CLOSE) {
        if find_ascii_ci(rest, OPEN).is_none_or(|open| open > close) {
            rest = &rest[close + CLOSE.len()..];
        }
    }
    let mut out = String::with_capacity(rest.len());
    while let Some(open) = find_ascii_ci(rest, OPEN) {
        out.push_str(&rest[..open]);
        let inner = &rest[open + OPEN.len()..];
        let Some(close) = find_ascii_ci(inner, CLOSE) else {
            return Err(format!(
                "{stage} returned unfinished reasoning instead of text."
            ));
        };
        rest = &inner[close + CLOSE.len()..];
    }
    out.push_str(rest);
    Ok(out)
}

/// F-37: a rewrite or translation is about as long as its input. A reply far
/// longer is the model answering or rambling, not transforming; it is refused
/// and the transcript is delivered verbatim.
pub(crate) fn reply_char_limit(input_chars: usize) -> usize {
    input_chars.saturating_mul(2).max(2000)
}

pub(super) fn cap_reply(reply: String, input: &str, stage: &str) -> Result<String, String> {
    if reply.chars().count() > reply_char_limit(input.chars().count()) {
        return Err(format!(
            "{stage} returned a reply far longer than the transcript."
        ));
    }
    Ok(reply)
}

pub const TEMPERATURE: f32 = 0.2;

/// Minimum and maximum `max_tokens` for the text-model payloads.
pub(super) const OUTPUT_TOKEN_MIN: usize = 900;

pub(super) const OUTPUT_TOKEN_MAX: usize = 8192;

/// Scales the provider `max_tokens` with the input length so a long dictation
/// is not silently truncated. The old fixed 900 cut any rewrite/translation
/// longer than a short paragraph. Two tokens per input character plus a small
/// base gives a rewritten/translated result room to grow; it is floored at the
/// previous minimum (so short dictations behave as before) and capped so an
/// extreme take cannot request an unbounded output, with saturating arithmetic
/// so `usize::MAX` cannot overflow.
pub fn output_token_budget(input_chars: usize) -> usize {
    const BASE: usize = 256;
    input_chars
        .saturating_mul(2)
        .saturating_add(BASE)
        .clamp(OUTPUT_TOKEN_MIN, OUTPUT_TOKEN_MAX)
}

/// Extra completion tokens for a model that still reasons a little: its
/// reasoning tokens count against `max_completion_tokens`, so the reply would
/// otherwise be cut off (X-4) on a long take.
pub(super) const REASONING_HEADROOM: usize = 1024;

/// X-3: the chat-completions body for `process` and `translate`.
///
/// A rewrite or a translation needs no reasoning, and several default text
/// models reason unless told not to: slower, dearer, and the reasoning can use
/// up the token budget. The control is chosen by the **official host**, never
/// by the provider id (a free string; Custom and Ollama can point anywhere).
/// Any other host gets the plain body every OpenAI-compatible server accepts.
///
/// - Groq `openai/gpt-oss*`: `reasoning_effort: "low"` (the lowest it takes)
///   and `include_reasoning: false`; never `reasoning_format`, which Groq
///   refuses next to `include_reasoning` (console.groq.com/docs/reasoning).
/// - DeepSeek: `thinking: {type: "disabled"}`; thinking is on by default and
///   ignores `temperature` (api-docs.deepseek.com/guides/thinking_mode).
/// - Mistral's reasoning-capable models: `reasoning_effort: "none"`
///   (docs.mistral.ai/capabilities/reasoning).
/// - OpenAI: `max_completion_tokens` (`max_tokens` is deprecated); only the
///   gpt-4* / gpt-3.5 / chatgpt-* models take `temperature`, reasoning models
///   (o-series, gpt-5 and later) refuse it.
pub fn chat_payload(
    base_url: &str,
    model: &str,
    system: &str,
    user: &str,
    budget: usize,
) -> serde_json::Value {
    let host = extract_host(base_url).to_ascii_lowercase();
    let model_lc = model.to_ascii_lowercase();
    let mut payload = serde_json::json!({
        "model": model,
        "messages": [
            { "role": "system", "content": system },
            { "role": "user", "content": user },
        ],
    });
    let body = payload.as_object_mut().expect("a JSON object");
    let mut set = |key: &str, value: serde_json::Value| {
        body.insert(key.to_string(), value);
    };
    match host.as_str() {
        "api.groq.com" if model_lc.starts_with("openai/gpt-oss") => {
            set("reasoning_effort", "low".into());
            set("include_reasoning", false.into());
            set(
                "max_completion_tokens",
                (budget + REASONING_HEADROOM).into(),
            );
            set("temperature", TEMPERATURE.into());
        }
        "api.deepseek.com" => {
            set("thinking", serde_json::json!({ "type": "disabled" }));
            set("max_tokens", budget.into());
            set("temperature", TEMPERATURE.into());
        }
        "api.mistral.ai" if mistral_takes_reasoning_effort(&model_lc) => {
            set("reasoning_effort", "none".into());
            set("max_tokens", budget.into());
            set("temperature", TEMPERATURE.into());
        }
        // P-04: every gpt-4*, gpt-3.5 and chatgpt-* model is a plain chat
        // model; the o-series and gpt-5 and later reason.
        "api.openai.com"
            if model_lc.starts_with("gpt-4")
                || model_lc.starts_with("gpt-3.5")
                || model_lc.starts_with("chatgpt-") =>
        {
            set("max_completion_tokens", budget.into());
            set("temperature", TEMPERATURE.into());
        }
        "api.openai.com" => {
            set(
                "max_completion_tokens",
                (budget + REASONING_HEADROOM).into(),
            );
        }
        _ => {
            set("max_tokens", budget.into());
            set("temperature", TEMPERATURE.into());
        }
    }
    payload
}

/// The Mistral models whose docs list `reasoning_effort` (the others refuse
/// an unknown field).
pub(super) fn mistral_takes_reasoning_effort(model: &str) -> bool {
    model == "mistral-small-latest"
        || ["mistral-small-26", "mistral-medium-3-5", "mistral-large-4"]
            .iter()
            .any(|prefix| model.starts_with(prefix))
}
