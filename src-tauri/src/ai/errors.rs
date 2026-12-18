//! Provider error text: billing detection, error bodies, redaction and retry delays.

/// The pause before the one upload retry when the provider names no wait.
pub(super) const UPLOAD_RETRY_DELAY: std::time::Duration = std::time::Duration::from_secs(1);

/// The longest `Retry-After` the retry honours: a provider asking for more
/// gets its error shown instead of a take that seems to hang.
pub(super) const UPLOAD_RETRY_AFTER_CAP_SECS: u64 = 5;

/// How long to wait before retrying a failed upload, or `None` when the
/// failure is permanent: only 429 (not a billing stop) and 502-504 are
/// transient (AssemblyAI's and OpenAI's retry guidance).
pub(super) fn upload_retry_delay(
    status: u16,
    raw: &str,
    retry_after: Option<&str>,
) -> Option<std::time::Duration> {
    if !matches!(status, 429 | 502..=504) || is_billing_error(status, raw) {
        return None;
    }
    match retry_after.map(|v| v.trim().parse::<u64>()) {
        Some(Ok(secs)) if secs > UPLOAD_RETRY_AFTER_CAP_SECS => None,
        Some(Ok(secs)) => Some(std::time::Duration::from_secs(secs)),
        // Absent, or the HTTP-date form: the default pause.
        _ => Some(UPLOAD_RETRY_DELAY),
    }
}

pub(super) fn network_error(e: reqwest::Error) -> String {
    if e.is_timeout() {
        return "The AI provider did not answer in time. Check your connection and try again."
            .into();
    }
    if e.is_connect() {
        return "The AI provider is not reachable. Check your connection, or your endpoint in Settings → Voice & AI.".into();
    }
    // HSA-006: reqwest's Display can embed the full request URL; the
    // renderer sees the same 200-byte, char-boundary cap provider bodies get.
    truncate_on_char_boundary(&e.to_string(), 200)
}

pub fn extract_host(url: &str) -> String {
    if let Ok(parsed) = reqwest::Url::parse(url) {
        if let Some(host) = parsed.host_str() {
            return host.to_string();
        }
    }
    url.split('/')
        .find(|s| s.contains('.'))
        .unwrap_or(url)
        .to_string()
}

/// F19: renders a URL safe to show in error strings and the log —
/// userinfo credentials (`https://user:secret@host`) are masked. A
/// connection failure used to echo the configured endpoint verbatim,
/// leaking embedded credentials to the UI and the rolling log.
pub fn redact_url_for_display(url: &str) -> String {
    match url::Url::parse(url.trim()) {
        Ok(mut parsed) => {
            if !parsed.username().is_empty() || parsed.password().is_some() {
                let _ = parsed.set_username("***");
                let _ = parsed.set_password(Some("***"));
            }
            parsed.to_string()
        }
        Err(_) => url.trim().to_string(),
    }
}

pub fn extract_error_detail(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(body) = serde_json::from_str::<serde_json::Value>(trimmed) {
        if let Some(detail) = body
            .get("error")
            .and_then(|e| {
                e.get("message")
                    .and_then(|m| m.as_str())
                    .or_else(|| e.as_str())
            })
            .or_else(|| body.get("message").and_then(|m| m.as_str()))
            .or_else(|| body.get("detail").and_then(|d| d.as_str()))
        {
            if !detail.trim().is_empty() {
                // A-041: the JSON branch had no cap while the fallback
                // truncated to 200 — a hostile or broken endpoint answering a
                // 25 MB {"error":{"message":...}} pushed the whole thing
                // through IPC into the pill.
                return Some(truncate_on_char_boundary(detail.trim(), 200));
            }
        }
    }
    Some(truncate_on_char_boundary(trimmed, 200))
}

/// Truncates to at most `max_bytes`, never splitting a character.
///
/// `&s[..200]` is a BYTE slice on a `&str`: it panics when byte 200 lands inside
/// a multi-byte character. Provider error bodies are the one place non-ASCII is
/// most likely -- an Arabic or Chinese message longer than 200 bytes took the
/// whole command down, on the error path, exactly when things were already wrong.
pub(crate) fn truncate_on_char_boundary(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_string();
    }
    let cut = text
        .char_indices()
        .map(|(i, _)| i)
        .take_while(|i| *i + 3 <= max_bytes)
        .last()
        .unwrap_or(0);
    format!("{}...", &text[..cut])
}

/// X-7: the words every "no credit" message carries, in every request path,
/// so the notice and the translations can recognise it.
pub const NO_CREDIT_NEEDLE: &str = "no credit or spending limit reached";

/// X-7: the error codes that mean an empty balance or a spending cap, sent
/// with HTTP 429 by OpenAI (`insufficient_quota`, the spend and usage
/// limits) and Anthropic-style APIs (`credit_balance_exhausted`). An explicit
/// list: `rate_limit_exceeded` and any other 429 stay a rate limit.
pub(super) const BILLING_ERROR_CODES: &[&str] = &[
    "insufficient_quota",
    "credit_balance_exhausted",
    "organization_spend_limit_exceeded",
    "project_spend_limit_exceeded",
    "organization_usage_limit_exceeded",
];

/// X-7: whether an error response means no credit rather than a rate limit.
/// Any 402 does; a 429 only when its `code` or `type` is in
/// `BILLING_ERROR_CODES`, its numeric `code` is 402, or OpenRouter's
/// `metadata.error_type` is `payment_required`.
pub fn is_billing_error(status: u16, raw: &str) -> bool {
    if status == 402 {
        return true;
    }
    if status != 429 {
        return false;
    }
    let Ok(body) = serde_json::from_str::<serde_json::Value>(raw.trim()) else {
        return false;
    };
    let error = body.get("error").unwrap_or(&body);
    let names_billing = |field: &str| match error.get(field) {
        Some(serde_json::Value::String(code)) => BILLING_ERROR_CODES.contains(&code.as_str()),
        Some(serde_json::Value::Number(code)) => code.as_u64() == Some(402),
        _ => false,
    };
    names_billing("code")
        || names_billing("type")
        || error
            .get("metadata")
            .and_then(|m| m.get("error_type"))
            .and_then(|t| t.as_str())
            == Some("payment_required")
}

pub fn error_message(stage: &str, host: &str, raw: &str, status: u16) -> String {
    let detail = extract_error_detail(raw);
    match status {
        _ if is_billing_error(status, raw) => {
            if let Some(d) = detail {
                format!("{stage}: {NO_CREDIT_NEEDLE} at {host} (HTTP {status}): {d}")
            } else {
                format!("{stage}: {NO_CREDIT_NEEDLE} at {host} (HTTP {status}).")
            }
        }
        401 | 403 => {
            if let Some(d) = detail {
                format!("{stage} error from {host} (HTTP {status}): {d}")
            } else {
                format!("{stage} API key was rejected by {host} (HTTP {status}). Check it in Settings → Voice & AI.")
            }
        }
        413 => {
            // The provider's own limit message is more useful than ours, and the
            // hard-coded sentence was wrong for the text stage: an oversized
            // prompt is not a recording.
            if let Some(d) = detail {
                format!("{stage} payload too large for {host} (HTTP 413): {d}")
            } else {
                format!("{stage} payload too large for {host} (HTTP 413).")
            }
        }
        429 => {
            if let Some(d) = detail {
                format!("{stage} rate limit reached for {host} (HTTP 429): {d}")
            } else {
                format!("{stage} rate limit reached for {host} (HTTP 429). Wait a moment and try again.")
            }
        }
        404 => {
            if let Some(d) = detail {
                format!("{stage} error from {host} (HTTP 404): {d}")
            } else {
                format!(
                    "{stage} route not found on {host} (HTTP 404). Check endpoint URL and model."
                )
            }
        }
        _ => {
            if let Some(d) = detail {
                format!("{stage} error from {host} (HTTP {status}): {d}")
            } else {
                format!("{stage} request to {host} failed (HTTP {status}).")
            }
        }
    }
}
