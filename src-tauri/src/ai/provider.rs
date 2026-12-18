//! Provider detection, endpoint URLs and language normalisation.

/// Appends `suffix` to `base`'s path, ignoring any query or fragment on
/// `base`. Endpoint URLs here used to be built with `format!("{base}/x")`,
/// pure string concatenation: a base ending in `#` or carrying a `?query`
/// (not rejected by validate_base_url, which only checks for an empty host
/// and whitespace) silently swallows the appended suffix into a fragment
/// that's never sent over the wire, or into an unintended query value,
/// instead of becoming a real path segment. Parsing with the same `url`
/// crate reqwest itself uses and rebuilding the path explicitly makes the
/// query/fragment irrelevant instead of ambiguous. (FA-18: this doc block
/// sat on `parse_model_ids` above — restored to its own function.)
pub(super) fn append_path(base: &str, suffix: &str) -> String {
    match url::Url::parse(base) {
        Ok(mut url) => {
            url.set_query(None);
            url.set_fragment(None);
            let mut path = url.path().trim_end_matches('/').to_string();
            path.push('/');
            path.push_str(suffix.trim_start_matches('/'));
            url.set_path(&path);
            url.to_string()
        }
        Err(_) => format!(
            "{}/{}",
            base.trim_end_matches('/'),
            suffix.trim_start_matches('/')
        ),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    OpenAiCompatible,
    Cohere,
}

impl Provider {
    pub fn of(name: &str) -> Self {
        match name.to_ascii_lowercase().as_str() {
            "cohere" => Provider::Cohere,
            _ => Provider::OpenAiCompatible,
        }
    }

    /// Full transcription URL for a configured base.
    pub fn transcription_url(&self, base: &str) -> String {
        let base = base.trim_end_matches('/');
        match self {
            Provider::Cohere => {
                if base.is_empty() {
                    "https://api.cohere.com/v2/audio/transcriptions".into()
                } else {
                    append_path(base, "v2/audio/transcriptions")
                }
            }
            Provider::OpenAiCompatible => append_path(base, "audio/transcriptions"),
        }
    }

    /// True when an empty base would build a URL nothing can send.
    ///
    /// Cohere has one real host and falls back to it (above) -- there is no
    /// equivalent single default for "OpenAI-compatible", since that name
    /// covers Groq, OpenAI, OpenRouter, Mistral and any custom
    /// endpoint. Left unguarded, `transcription_url("")` here returns the
    /// bare relative string `"/audio/transcriptions"`, which reqwest cannot
    /// parse into a request -- every call surfaces as an opaque network
    /// error instead of "the base URL is missing".
    pub fn requires_explicit_base_url(&self) -> bool {
        matches!(self, Provider::OpenAiCompatible)
    }

    /// Formats this provider accepts for upload.
    pub fn accepts(&self, mime: &str) -> bool {
        let ext = mime
            .split('/')
            .nth(1)
            .unwrap_or("")
            .split(';')
            .next()
            .unwrap_or("");
        match self {
            Provider::OpenAiCompatible => matches!(
                ext,
                "flac" | "mpeg" | "mp3" | "mp4" | "mpga" | "m4a" | "ogg" | "wav" | "webm" | "x-wav"
            ),
            Provider::Cohere => matches!(
                ext,
                "flac" | "mpeg" | "mp3" | "mpga" | "ogg" | "wav" | "x-wav"
            ),
        }
    }

    /// The STT response format this provider supports. `verbose_json` is what
    /// adds the detected `language` field to the response (see the Transcript
    /// parser); Cohere's format is left on `json` until testing shows it also
    /// supports `verbose_json`.
    pub fn stt_response_format(&self) -> &'static str {
        match self {
            Provider::OpenAiCompatible => "verbose_json",
            Provider::Cohere => "json",
        }
    }
}

/// Maps a detected-language token or a UI selection onto one common form
/// before comparison. Whisper's verbose_json reports the spoken language as
/// an English word ("english", "arabic"); the user's target selection is an
/// ISO-639-1 code ("ar", "en"). Both land in this one space so a match or a
/// difference is decided correctly. Unknown values pass through lower-cased.
pub fn normalise_language(value: &str) -> String {
    let lowered = value.trim().to_ascii_lowercase();
    // Providers sometimes emit BCP-47 / locale tags ("en-US", "ar_SA")
    // instead of a bare ISO code or English word. Compare on the primary
    // subtag so an already-English transcript is not sent through translation.
    let primary = lowered.split(['-', '_']).next().unwrap_or(lowered.as_str());
    match primary {
        "english" | "en" | "eng" => "en".into(),
        "arabic" | "ar" | "ara" | "arb" | "msa" => "ar".into(),
        _ => lowered,
    }
}

/// Whether the transcript must be translated into `target` before delivery.
///
/// `target` is the user's output-language selection; empty or "auto" means
/// "deliver as spoken" and no translation runs. An unrecognised detected
/// language counts as differing, so the translation still runs -- delivering
/// the selected language is the specified behaviour, and a missed translation
/// (silently handing back the wrong language) is the worse failure.
pub fn should_translate(detected: &str, target: &str) -> bool {
    let target = normalise_language(target);
    if target.is_empty() || target == "auto" {
        return false;
    }
    let detected = normalise_language(detected);
    if detected.is_empty() || detected == "auto" || detected == "unknown" {
        return false;
    }
    detected != target
}

/// What the provider should be told about the INPUT audio's language.
///
/// This is a different question from the user's output-language selection.
/// For OpenAI-compatible providers auto-detection produces the most accurate
/// transcript of what was actually said -- and an accurate source transcript
/// is the required input to a correct translation -- so the caller sends no
/// hint. The benefit of a hint that happens to match the spoken language is
/// small and conditional, whereas a wrong hint corrupts the transcript.
/// Cohere's shipped model is an Arabic transcribe model and cannot
/// auto-detect, so an explicit Arabic hint is sent.
pub fn input_language_hint(provider: Provider) -> Option<&'static str> {
    match provider {
        Provider::Cohere => Some("ar"),
        Provider::OpenAiCompatible => None,
    }
}
