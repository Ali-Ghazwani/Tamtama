//! API-key slots: host binding, sealing, sentinels and endpoint confirmation.

use super::model::Ai;
use super::model::Config;
use super::urls::url_is_loopback;
use super::SealedKeys;
use crate::dpapi;
use zeroize::Zeroizing;

/// F-02: which API key a check is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeySlot {
    Stt,
    Text,
}

impl KeySlot {
    pub fn tag(self) -> &'static str {
        match self {
            KeySlot::Stt => "stt",
            KeySlot::Text => "text",
        }
    }

    pub fn parse(tag: &str) -> Result<Self, String> {
        match tag {
            "stt" => Ok(KeySlot::Stt),
            "text" => Ok(KeySlot::Text),
            other => Err(format!("unknown key slot {other:?}")),
        }
    }

    pub(super) fn key(self, ai: &Ai) -> &str {
        match self {
            KeySlot::Stt => &ai.stt_api_key,
            KeySlot::Text => &ai.text_api_key,
        }
    }
}

/// F-02: hosts of the providers the app ships presets for. A key may be bound
/// to one of these without a confirmation; any other host needs one.
pub const KNOWN_PROVIDER_HOSTS: &[&str] = &[
    "api.groq.com",
    "api.openai.com",
    "openrouter.ai",
    "api.mistral.ai",
    "api.cohere.com",
    "api.soniox.com",
    "stt-rt.soniox.com",
    "api.eu.soniox.com",
    "stt-rt.eu.soniox.com",
    "api.jp.soniox.com",
    "stt-rt.jp.soniox.com",
    "api.in.soniox.com",
    "stt-rt.in.soniox.com",
    "api.deepgram.com",
    "api.deepseek.com",
    "api.elevenlabs.io",
    "api.us.elevenlabs.io",
    "api.eu.residency.elevenlabs.io",
    "api.in.residency.elevenlabs.io",
    "api.sg.residency.elevenlabs.io",
    "streaming.assemblyai.com",
    "streaming.us.assemblyai.com",
    "streaming.eu.assemblyai.com",
    "global.rt.speechmatics.com",
    "eu.rt.speechmatics.com",
    "us.rt.speechmatics.com",
    "au.rt.speechmatics.com",
];

/// Where a slot's key is sent: the base URL's endpoint, or the provider's
/// built-in endpoint when the base URL is empty. `None` when no request can be
/// built (an OpenAI-compatible provider with no base URL). See
/// [`endpoint_identity`] for the form.
pub fn key_host(ai: &Ai, slot: KeySlot) -> Option<String> {
    let (provider, base) = match slot {
        KeySlot::Stt => (ai.stt_provider.as_str(), ai.stt_base_url.trim()),
        KeySlot::Text => (ai.text_provider.as_str(), ai.text_base_url.trim()),
    };
    let url = if base.is_empty() {
        match (slot, provider.trim().to_ascii_lowercase().as_str()) {
            (KeySlot::Stt, "cohere") => "https://api.cohere.com",
            (KeySlot::Stt, "soniox") => "wss://stt-rt.soniox.com",
            (KeySlot::Stt, "deepgram") => "wss://api.deepgram.com",
            (KeySlot::Stt, "openai-realtime") => "wss://api.openai.com",
            (KeySlot::Stt, "elevenlabs") => "wss://api.elevenlabs.io",
            (KeySlot::Stt, "assemblyai") => "wss://streaming.assemblyai.com",
            (KeySlot::Stt, "speechmatics") => "wss://eu.rt.speechmatics.com",
            _ => return None,
        }
    } else {
        base
    };
    endpoint_identity(&url::Url::parse(url).ok()?)
}

/// R-43: a key is bound to its endpoint, not just the host. https/wss on the
/// default port is the host alone (the form every earlier build stored);
/// anything else carries the scheme and the port, so a key saved for
/// `https://gw.example` is not silently sent to `gw.example:8443`.
pub fn endpoint_identity(url: &url::Url) -> Option<String> {
    let host = url
        .host_str()?
        .trim_matches(['[', ']'])
        .to_ascii_lowercase();
    let secure = matches!(url.scheme(), "https" | "wss");
    let port = url.port_or_known_default();
    if secure && port == Some(443) {
        return Some(host);
    }
    let shown = if host.contains(':') {
        format!("[{host}]")
    } else {
        host
    };
    let scheme = if secure { "https" } else { "http" };
    Some(match port {
        Some(port) => format!("{scheme}://{shown}:{port}"),
        None => format!("{scheme}://{shown}"),
    })
}

/// R-43: whether a stored binding covers this endpoint. A bare host (every
/// key saved before R-43) still matches its host on another port or over
/// local http, so an upgrade does not lock a working local setup out.
pub fn binding_matches(bound: &str, identity: &str) -> bool {
    if bound == identity {
        return true;
    }
    !bound.contains("://")
        && url::Url::parse(identity)
            .ok()
            .and_then(|u| {
                u.host_str()
                    .map(|h| h.trim_matches(['[', ']']).to_ascii_lowercase())
            })
            .as_deref()
            == Some(bound)
}

/// R-43: a server on this machine (localhost, 127.0.0.1, ::1) may run
/// without a key; the request then carries no Authorization header.
pub fn key_optional(ai: &Ai, slot: KeySlot) -> bool {
    let base = match slot {
        KeySlot::Stt => ai.stt_base_url.trim(),
        KeySlot::Text => ai.text_base_url.trim(),
    };
    !base.is_empty() && url_is_loopback(base)
}

/// R-43: whether a slot can make a request: a key, or a local server.
pub fn has_credentials(ai: &Ai, slot: KeySlot) -> bool {
    !slot.key(ai).trim().is_empty() || key_optional(ai, slot)
}

/// The error prefix `update_config` answers with when a key would go to a
/// host the user has not confirmed: `ENDPOINT_CONFIRM <slot> <host>`. The
/// control panel shows the native confirmation (`confirm_ai_endpoint`) and
/// saves again.
pub const ENDPOINT_CONFIRM_PREFIX: &str = "ENDPOINT_CONFIRM";

/// F-02: whether saving `next` would send a slot's key to a host that needs
/// the user's confirmation first. Not needed when no request can be built,
/// or when the key already stored was bound to this same endpoint. A newly
/// typed key needs none for a known provider host; the stored key moving to
/// any other host does (R-07: a Groq key carried to api.openai.com went there
/// with no question). R-43: with no key, an unknown remote address the
/// settings newly point at is still confirmed (the audio or text goes there
/// once a key is added); this machine needs no question.
pub fn endpoint_needs_confirmation(current: &Ai, next: &Ai, slot: KeySlot) -> Option<String> {
    let host = key_host(next, slot)?;
    if slot.key(next).is_empty() {
        let moved = key_host(current, slot).as_deref() != Some(host.as_str());
        let unknown = !KNOWN_PROVIDER_HOSTS.contains(&host.as_str());
        return (moved && unknown && !key_optional(next, slot)).then_some(host);
    }
    let already_bound_here =
        !slot.key(current).is_empty() && key_host(current, slot).as_deref() == Some(host.as_str());
    if already_bound_here {
        return None;
    }
    let carried = slot.key(next) == slot.key(current);
    (carried || !KNOWN_PROVIDER_HOSTS.contains(&host.as_str())).then_some(host)
}

/// F-02: the sealed plaintext carries the host the key was saved for, so a
/// base URL changed outside the app (config.json edited) cannot redirect the
/// key: `TTM1 NUL host NUL key`.
pub(super) const BOUND_KEY_TAG: &str = "TTM1\u{0}";

pub(super) fn bind_key(host: Option<&str>, key: &str) -> Zeroizing<String> {
    Zeroizing::new(format!("{BOUND_KEY_TAG}{}\u{0}{key}", host.unwrap_or("")))
}

/// Splits a decrypted key into (bound host, key). A key saved before F-02 has
/// no tag and no host.
pub(super) fn unbind_key(plain: String) -> (Option<String>, String) {
    let Some(rest) = plain.strip_prefix(BOUND_KEY_TAG) else {
        return (None, plain);
    };
    match rest.split_once('\u{0}') {
        Some((host, key)) => {
            let host = (!host.is_empty()).then(|| host.to_string());
            (host, key.to_string())
        }
        None => (None, plain),
    }
}

/// F-02: at load, a key bound to a host other than the one the settings now
/// point at is withheld (kept on disk, not used) and a warning says why. A
/// key saved before F-02 is trusted for the configured host and bound to it
/// on the next save.
pub(super) fn withhold_rebound_keys(
    cfg: &mut Config,
    hosts: [Option<String>; 2],
    stored: [&str; 2],
    sealed: &mut SealedKeys,
) -> Vec<String> {
    let mut warnings = Vec::new();
    for (i, slot) in [KeySlot::Stt, KeySlot::Text].into_iter().enumerate() {
        let Some(bound) = hosts[i].as_deref() else {
            continue;
        };
        if slot.key(&cfg.ai).is_empty()
            || key_host(&cfg.ai, slot).is_some_and(|id| binding_matches(bound, &id))
        {
            continue;
        }
        let blob = Some(stored[i].to_string());
        match slot {
            KeySlot::Stt => {
                cfg.ai.stt_api_key = Zeroizing::new(String::new());
                sealed.stt = blob;
            }
            KeySlot::Text => {
                cfg.ai.text_api_key = Zeroizing::new(String::new());
                sealed.text = blob;
            }
        }
        let what = match slot {
            KeySlot::Stt => "speech-to-text",
            KeySlot::Text => "text model",
        };
        warnings.push(format!(
            "The stored {what} API key was saved for {bound}, but the settings now point \
             elsewhere (changed outside the app), so it is not used. Re-enter the key or \
             set the address back."
        ));
    }
    warnings
}

/// Splits a stored key into the plaintext to use and, when it could not be
/// decrypted, the original blob to preserve on the next save, plus a failure flag.
pub(super) fn open_key(stored: &str) -> (String, Option<String>, bool) {
    // L8: KEY_SENTINEL stands in for a key everywhere the config is shown or
    // copied (the webview, config.json.bak), and KEY_CLEAR is the clear
    // marker. Neither is ever a key. A restored backup carries the sentinel
    // as a plaintext-looking value, which would otherwise be sent to the
    // provider as the bearer token.
    if is_key_sentinel(stored) || is_key_clear(stored) {
        return (String::new(), None, false);
    }
    match dpapi::try_unprotect(stored) {
        dpapi::Unprotected::Plaintext(v) | dpapi::Unprotected::Decrypted(v) => (v, None, false),
        dpapi::Unprotected::Failed => (String::new(), Some(stored.to_string()), true),
    }
}

/// One complete `"sttApiKey": "..."` / `"textApiKey": "..."` string literal in
/// raw text. Group 1 is the field, group 2 the value as written (escapes intact).
pub(super) const KEY_LITERAL_PATTERN: &str =
    r#""(sttApiKey|textApiKey)"\s*:\s*"((?:[^"\\]|\\.)*)""#;

/// The sealed blobs of an unparseable config, as written, in field order
/// (stt, text). When a field appears twice the last sealed one wins, as it
/// does for `serde_json` on a duplicate key. Only a value that passes the strict blob shape is taken; a
/// plaintext literal in a file that did not parse is untrusted text and is
/// never read (B2).
pub(super) fn salvage_sealed_literals(text: &str) -> (Option<String>, Option<String>) {
    let Ok(re) = regex::Regex::new(KEY_LITERAL_PATTERN) else {
        return (None, None);
    };
    let (mut stt, mut text_key) = (None, None);
    for caps in re.captures_iter(text) {
        let value = &caps[2];
        if !crate::dpapi::looks_like_sealed_blob(value) {
            continue;
        }
        match &caps[1] {
            "sttApiKey" => stt = Some(value.to_string()),
            "textApiKey" => text_key = Some(value.to_string()),
            _ => {}
        }
    }
    (stt, text_key)
}

/// Any API-key field in raw, possibly non-JSON, text: the name in double,
/// single or no quotes, in any case, with or without a stt/text/groq prefix
/// or `_`/`-` separators (`sttApiKey`, `stt_api_key`, `apiKey`, legacy
/// `groqApiKey`). F-16: the old pattern matched only the exact double-quoted
/// `sttApiKey`/`textApiKey`, so a hand-edited or legacy file kept its
/// plaintext key in the .corrupt snapshot. Over-matching is harmless here: the
/// snapshot is diagnostic only and never restored.
pub(super) const REDACT_KEY_NAME: &str =
    r#"(?i)("[a-z0-9_-]*api[_-]?key"|'[a-z0-9_-]*api[_-]?key'|\b[a-z0-9_-]*api[_-]?key)\s*:\s*"#;

/// Replaces the value of every API-key field (see `REDACT_KEY_NAME`) in raw,
/// possibly non-JSON, text with KEY_SENTINEL: double- or single-quoted strings
/// (escapes matched, so a key containing `\"` cannot leave its tail behind)
/// and bare values such as numbers.
///
/// A complete sealed `dpapi:` blob is kept verbatim, the same rule
/// `back_up_valid` applies (F16-44): it is bound to this Windows account, and
/// this snapshot is the only place the keys survive when the config no longer
/// parses (B2).
pub(super) fn redact_key_literals(text: &str) -> String {
    let complete =
        format!(r#"{REDACT_KEY_NAME}(?:"((?:[^"\\]|\\.)*)"|'(?:[^'\\]|\\.)*'|[^\s,}}\]"']+)"#);
    let once = match regex::Regex::new(&complete) {
        Ok(re) => re
            .replace_all(text, |caps: &regex::Captures| {
                if caps
                    .get(2)
                    .is_some_and(|value| crate::dpapi::looks_like_sealed_blob(value.as_str()))
                {
                    caps[0].to_string()
                } else {
                    format!(r#"{}:"{KEY_SENTINEL}""#, &caps[1])
                }
            })
            .into_owned(),
        Err(_) => text.to_string(),
    };
    // FS-004: a file truncated MID-VALUE (the classic half-write) ends
    // inside the key with no closing quote, so the pattern above matches
    // nothing and the partial key landed verbatim in the .corrupt
    // snapshot. The second pass repairs the quote and drops the fragment;
    // the snapshot is diagnostic-only, never restored.
    let truncated = format!(r#"{REDACT_KEY_NAME}(?:"[^"]*|'[^']*)$"#);
    match regex::Regex::new(&truncated) {
        Ok(re) => re
            .replace_all(&once, format!(r#"${{1}}:"{KEY_SENTINEL}""#))
            .into_owned(),
        Err(_) => once,
    }
}

/// Stands in for a stored API key in anything sent to the webview.
/// A patch that echoes it back means "leave this key alone".
pub const KEY_SENTINEL: &str = "__tamtama_stored_key__";

/// Explicit clear marker sent when the user clicks Clear on an API key field.
pub const KEY_CLEAR: &str = "__tamtama_clear_key__";

/// The two markers are compared after trimming everywhere (load and save), so
/// padding cannot turn one into a real key.
pub(super) fn is_key_sentinel(value: &str) -> bool {
    value.trim() == KEY_SENTINEL
}

pub(super) fn is_key_clear(value: &str) -> bool {
    value.trim() == KEY_CLEAR
}

pub(super) fn seal_key(
    plain: &str,
    sealed: Option<&str>,
    on_disk: Option<&str>,
) -> Result<String, String> {
    // If the in-memory value is empty, preserve whichever blob exists — do not
    // overwrite a stored key with an empty string. Prefer the in-memory blob
    // (sealed) over the on-disk value when both are present.
    if plain.is_empty() {
        if let Some(original) = sealed.or(on_disk) {
            return Ok(original.to_string());
        }
        return Ok(String::new());
    }
    // seal_fresh_plaintext, not try_protect: by this point `plain` is
    // guaranteed to be fresh user input (an unchanged key never reaches
    // here -- see KEY_SENTINEL), never a value that could legitimately
    // already be a sealed blob. try_protect's shortcut for an existing
    // "dpapi:" prefix is correct for a real round-trip of a sealed blob,
    // but wrong here: a key the user typed that merely starts with the
    // literal text "dpapi:" would pass through unencrypted onto disk.
    //
    // F16-43: no silent fallback. seal_fresh_plaintext only ever receives a
    // key the user just typed or pasted this session. When sealing fails,
    // failing the save is the honest outcome: the old file is untouched
    // (save_to_disk has not written anything yet), and the error tells the
    // user their new key was NOT saved. The previous arm returned the old
    // blob as Ok -- success reported for a save whose new key was dropped.
    dpapi::seal_fresh_plaintext(plain)
}
