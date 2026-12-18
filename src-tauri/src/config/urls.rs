//! Endpoint URL validation and the pages the app opens.

/// Chooses what to write for one key field.
///
/// Never writes plaintext: if encryption fails, the value already on disk is
/// kept instead, so a transient DPAPI failure cannot leak the key or erase it.
/// Rejects a provider base URL that would send a decrypted API key somewhere it
/// should not go.
///
/// The key, the recorded audio and the dictated text are all handed to whatever
/// `base_url` names. Nothing validated it, so any value that reached the config
/// -- through the settings form, or through a config.json another process on the
/// machine had edited -- redirected all three to an arbitrary host, in cleartext
/// if the scheme was http. Plaintext is allowed only for loopback, which is what
/// a local Ollama endpoint needs.
pub fn validate_base_url(url: &str, field: &str) -> Result<(), String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    if trimmed.contains(char::is_whitespace) {
        return Err(format!("{field} contains whitespace"));
    }

    let is_https = trimmed.starts_with("https://");
    let is_http = trimmed.starts_with("http://");
    // A-032: the streaming backends build their WebSocket endpoints from this
    // field, and every one of them passes a wss:// base through verbatim —
    // the OpenAI Realtime preset ships exactly that spelling. TLS-secured
    // wss is exactly as safe as https; ws gets http's loopback-only rule.
    let is_wss = trimmed.starts_with("wss://");
    let is_ws = trimmed.starts_with("ws://");
    if !is_https && !is_http && !is_wss && !is_ws {
        return Err(format!(
            "{field} must start with https:// or wss:// (http:// and ws:// are accepted only for localhost)"
        ));
    }

    // Parsed with the exact library reqwest itself uses to build the real
    // request, not a hand-rolled string scan. A scanner that disagrees with
    // the real parser on what counts as the "host" -- e.g. treating `\`
    // differently than `/` -- can approve a URL whose ACTUAL destination,
    // once reqwest parses it the same way a browser would, is not the host
    // it checked. `evil.com\@localhost` is exactly that: the URL Standard
    // treats `\` as an authority terminator for special schemes, so the real
    // host is `evil.com`; a naive scanner that only splits on `/`, `?`, `#`
    // instead reads the text after the last `@` and sees "localhost".
    let parsed =
        url::Url::parse(trimmed).map_err(|e| format!("{field} is not a valid URL: {e}"))?;
    let host = parsed
        .host()
        .ok_or_else(|| format!("{field} has no host"))?;

    // Userinfo credentials (`https://user:secret@host`) are never a legitimate
    // provider endpoint here, and reqwest's error text can render the URL
    // back -- the secret would reach error toasts and log lines. Refuse at
    // save time instead of redacting everywhere downstream.
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(format!(
            "{field} must not embed credentials (user:password@host)"
        ));
    }

    // F-77: every request path is appended to this base. A query or fragment
    // would swallow it (`…/v1?x/audio/transcriptions`) or be dropped on one
    // route and kept on another, so a base is a scheme, a host and a path.
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(format!(
            "{field} must not contain a query (?…) or a fragment (#…)"
        ));
    }

    if is_https || is_wss {
        return Ok(());
    }

    // Loopback is decided from the parsed address/name, not the source text,
    // so every equivalent spelling of ::1 (bracketed, expanded, `::0:1`, ...)
    // agrees with what the request will actually reach.
    if host_is_loopback(&host) {
        Ok(())
    } else {
        Err(format!(
            "{field} may only use http:// or ws:// for localhost — {host} would receive your API key unencrypted"
        ))
    }
}

/// F-77: the base without its `?…`/`#…` tail, or None when it has neither.
pub fn strip_query_and_fragment(url: &str) -> Option<String> {
    let cut = url.find(['?', '#'])?;
    Some(url[..cut].trim_end().to_string())
}

/// Whether a parsed host is this machine. Shared by `validate_base_url` (plain
/// http only for loopback) and the HTTP client (loopback never goes through a
/// proxy, F-14), so the two can never disagree on what "loopback" means.
pub fn host_is_loopback(host: &url::Host<&str>) -> bool {
    match host {
        url::Host::Domain(name) => name.eq_ignore_ascii_case("localhost"),
        url::Host::Ipv4(addr) => addr.is_loopback(),
        url::Host::Ipv6(addr) => addr.is_loopback(),
    }
}

/// `host_is_loopback` for a URL string; an unparsable URL is not loopback.
pub fn url_is_loopback(url: &str) -> bool {
    url::Url::parse(url.trim())
        .ok()
        .is_some_and(|parsed| parsed.host().is_some_and(|host| host_is_loopback(&host)))
}

/// The page where each preset provider issues API keys (checked 2026-10-21).
/// Where a provider documents no stable deep link, its console home is used.
/// The webview names a provider id only, so it can never open a URL of its
/// own choosing.
pub(crate) fn key_page_url(provider: &str) -> Option<&'static str> {
    Some(match provider {
        "groq" => "https://console.groq.com/keys",
        "openai" | "openai-realtime" => "https://platform.openai.com/api-keys",
        "openrouter" => "https://openrouter.ai/workspaces/default/keys",
        "mistral" => "https://console.mistral.ai/api-keys",
        "cohere" => "https://dashboard.cohere.com/api-keys",
        "deepseek" => "https://platform.deepseek.com/api_keys",
        "soniox" => "https://console.soniox.com/",
        "deepgram" => "https://console.deepgram.com/",
        "elevenlabs" => "https://elevenlabs.io/app/settings/api-keys",
        "assemblyai" => "https://www.assemblyai.com/dashboard/home",
        "speechmatics" => "https://portal.speechmatics.com/api-keys",
        _ => return None,
    })
}

/// The GitHub page of the newest release, opened by *Check for updates*. The
/// app itself makes no network request: the browser does.
pub(crate) const RELEASES_URL: &str = "https://github.com/Ali-Ghazwani/Tamtama/releases/latest";

/// Hands a fixed https URL to the default browser.
pub(super) fn open_url(url: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        // Same absolute-path rule as `open_data_dir` (F16-46): explorer.exe
        // hands an https URL to the default browser.
        let explorer = std::env::var("SystemRoot")
            .map(|root| format!("{root}\\explorer.exe"))
            .map_err(|_| format!("SystemRoot is not set; open this page manually: {url}"))?;
        std::process::Command::new(explorer)
            .arg(url)
            .spawn()
            .map_err(|e| format!("could not open the page: {e}"))?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(url)
            .spawn()
            .map_err(|e| format!("could not open the page: {e}"))?;
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map_err(|e| format!("could not open the page: {e}"))?;
    }
    Ok(())
}
