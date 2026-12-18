//! `AiClient`: the one HTTP client for transcription, rewriting and key checks.

use super::chat::cap_reply;
use super::chat::chat_payload;
use super::chat::output_token_budget;
use super::chat::parse_chat_content;
use super::chat::transcript_over_pipeline_cap;
use super::chat::OVERSIZED_TRANSFORM_INPUT;
use super::checks::deepgram_key_verdict;
use super::checks::network_check_error;
use super::checks::openrouter_key_verdict;
use super::checks::status_check_kind;
use super::checks::stream_key_check_url;
use super::checks::stream_key_verdict;
use super::checks::stt_probe_verdict;
use super::checks::CheckError;
use super::checks::CheckKind;
use super::errors::error_message;
use super::errors::extract_host;
use super::errors::network_error;
use super::errors::upload_retry_delay;
use super::errors::UPLOAD_RETRY_DELAY;
use super::http::read_capped_body;
use super::http::read_error_body;
use super::http::upload_timeout;
use super::http::OptionalBearer;
use super::http::CHAT_BODY_LIMIT;
use super::http::MODELS_BODY_LIMIT;
use super::http::TRANSCRIPTION_BODY_LIMIT;
use super::models::parse_model_ids;
use super::prompts::strip_transcript_tags;
use super::prompts::system_prompt_with;
use super::prompts::transcript_block;
use super::prompts::translation_system_prompt;
use super::prompts::Mode;
use super::prompts::PromptCtx;
use super::provider::append_path;
use super::provider::Provider;
use super::stt_form::parse_transcript_response;
use super::stt_form::stt_form_fields;
use super::stt_form::Transcript;
use crate::config::Config;

pub struct AiClient {
    pub(super) http: reqwest::Client,
    /// F-14: the same client without any proxy, for loopback endpoints. With
    /// HTTP_PROXY set, a plain-http loopback base (a local Ollama) sent its
    /// Bearer key to the proxy in cleartext; a proxy cannot reach this
    /// machine's loopback anyway.
    pub(super) direct: reqwest::Client,
}

impl AiClient {
    /// Builds the shared HTTP client.
    ///
    /// Reports a build failure rather than falling back to `Client::default()`,
    /// which carries no timeout at all and would turn every provider call into
    /// a potentially unbounded hang.
    pub fn new() -> Result<Self, String> {
        let builder = || {
            reqwest::Client::builder()
                // A user-configured provider must not get to bounce the request
                // (with its Authorization header) to whatever host it names in a
                // 3xx. A redirect now surfaces as a non-success status error
                // naming the configured host instead of being silently followed.
                .redirect(reqwest::redirect::Policy::none())
                .timeout(std::time::Duration::from_secs(120))
                .connect_timeout(std::time::Duration::from_secs(15))
        };
        let http = builder()
            .build()
            .map_err(|e| format!("Could not create the HTTP client: {e}"))?;
        let direct = builder()
            .no_proxy()
            .build()
            .map_err(|e| format!("Could not create the HTTP client: {e}"))?;
        Ok(Self { http, direct })
    }

    /// The client for one request: loopback endpoints never use a proxy (F-14).
    pub(super) fn http_for(&self, url: &str) -> &reqwest::Client {
        if crate::config::url_is_loopback(url) {
            &self.direct
        } else {
            &self.http
        }
    }

    pub async fn transcribe(
        &self,
        cfg: &Config,
        audio: Vec<u8>,
        mime: &str,
        language: Option<&str>,
    ) -> Result<Transcript, String> {
        self.transcribe_with(cfg, audio, mime, language, true).await
    }

    /// `retry` allows the one retry of a transient failure. The optional
    /// second pass of the two-pass path passes false: its failure is
    /// swallowed (pass 1 is kept), so a retry would only delay a transcript
    /// the user already has and bill the audio again.
    pub async fn transcribe_with(
        &self,
        cfg: &Config,
        audio: Vec<u8>,
        mime: &str,
        language: Option<&str>,
        retry: bool,
    ) -> Result<Transcript, String> {
        if !crate::config::has_credentials(&cfg.ai, crate::config::KeySlot::Stt) {
            return Err(
                "No speech API key is configured. Add one in Settings → Voice & AI.".into(),
            );
        }
        if cfg.ai.stt_model.trim().is_empty() {
            return Err(
                "No Speech-to-Text model selected. Please select a model in Voice & AI settings."
                    .into(),
            );
        }
        let provider = Provider::of(&cfg.ai.stt_provider);
        if provider.requires_explicit_base_url() && cfg.ai.stt_base_url.trim().is_empty() {
            return Err(
                "No speech-to-text base URL is configured. Add one in Settings → Voice & AI."
                    .into(),
            );
        }
        let url = provider.transcription_url(&cfg.ai.stt_base_url);
        let filename = format!(
            "clip.{}",
            mime.split('/')
                .nth(1)
                .unwrap_or("wav")
                .split(';')
                .next()
                .unwrap_or("wav")
        );

        let fields = stt_form_fields(
            &cfg.ai.stt_provider,
            &cfg.ai.stt_model,
            language,
            &crate::config::vocabulary_by_usage(&cfg.voice),
        );
        let build_form = || -> Result<reqwest::multipart::Form, String> {
            let mut form = reqwest::multipart::Form::new().part(
                "file",
                reqwest::multipart::Part::bytes(audio.clone())
                    .file_name(filename.clone())
                    .mime_str(mime)
                    .map_err(|e| e.to_string())?,
            );
            for (name, value) in fields.clone() {
                form = form.text(name, value);
            }
            Ok(form)
        };

        // The take lives only in memory (PRIVACY.md: no audio is stored), so a
        // failed upload loses it. One transient failure -- a refused connection,
        // 429 or 502-504 -- is retried once; anything else fails at once.
        let mut retried = !retry;
        let res = loop {
            let sent = self
                .http_for(&url)
                .post(&url)
                // Zeroizing<String> deliberately has no Display, so the key
                // cannot flow into a log line by accident; hand reqwest the &str.
                .optional_bearer(cfg.ai.stt_api_key.as_str())
                .timeout(upload_timeout(audio.len()))
                .multipart(build_form()?)
                .send()
                .await;
            let res = match sent {
                Ok(res) => res,
                // A connect timeout is also `is_connect`; it already waited
                // the 15 s connect deadline, so it is not retried.
                Err(e) if !retried && e.is_connect() && !e.is_timeout() => {
                    retried = true;
                    tokio::time::sleep(UPLOAD_RETRY_DELAY).await;
                    continue;
                }
                Err(e) => return Err(network_error(e)),
            };
            let status = res.status();
            if status.is_success() {
                break res;
            }
            let retry_after = res
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            let raw = read_error_body(res).await;
            if !retried {
                if let Some(wait) =
                    upload_retry_delay(status.as_u16(), &raw, retry_after.as_deref())
                {
                    retried = true;
                    tokio::time::sleep(wait).await;
                    continue;
                }
            }
            let host = extract_host(&url);
            return Err(error_message(
                "Speech-to-Text",
                &host,
                &raw,
                status.as_u16(),
            ));
        };
        let raw = read_capped_body(res, TRANSCRIPTION_BODY_LIMIT).await?;
        let body: serde_json::Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        let parsed = parse_transcript_response(&body);
        if transcript_over_pipeline_cap(&parsed.text) {
            return Err(
                "The provider returned an oversized transcript; the take was refused.".into(),
            );
        }
        Ok(parsed)
    }

    pub async fn process(&self, cfg: &Config, text: &str, mode: Mode) -> Result<String, String> {
        self.process_with(cfg, text, mode, &PromptCtx::default())
            .await
    }

    pub async fn process_with(
        &self,
        cfg: &Config,
        text: &str,
        mode: Mode,
        ctx: &PromptCtx<'_>,
    ) -> Result<String, String> {
        // The output language is the user's spoken-language selection, baked
        // into the prompt (L-2) -- it is no longer a hard-coded English.
        let Some(system) = system_prompt_with(mode, &cfg.voice.default_lang, ctx) else {
            return Ok(text.to_string());
        };
        if transcript_over_pipeline_cap(text) {
            return Err(OVERSIZED_TRANSFORM_INPUT.into());
        }
        self.ensure_text_credentials(cfg)?;
        let url = append_path(
            cfg.ai.text_base_url.trim_end_matches('/'),
            "chat/completions",
        );
        let payload = chat_payload(
            &cfg.ai.text_base_url,
            &cfg.ai.text_model,
            &system,
            &transcript_block(text),
            output_token_budget(text.chars().count()),
        );
        self.chat_completions(&url, &cfg.ai.text_api_key, &payload, "Text Transformation")
            .await
            .map(strip_transcript_tags)
            .and_then(|reply| cap_reply(reply, text, "Text Transformation"))
    }

    /// Runs a translation-only pass through the configured text model, used when
    /// the user selected an output language different from the one detected
    /// (see `should_translate`). Distinct from `process`, which applies a mode's
    /// rewrite system prompt. Refuses the common unconfigured cases with a
    /// user-facing message; if the caller needs graceful degradation on a
    /// missing key it checks `cfg.ai.text_api_key` beforehand (see voice.rs).
    pub async fn translate(
        &self,
        cfg: &Config,
        text: &str,
        target: &str,
    ) -> Result<String, String> {
        if transcript_over_pipeline_cap(text) {
            return Err(OVERSIZED_TRANSFORM_INPUT.into());
        }
        self.ensure_text_credentials(cfg)?;
        let url = append_path(
            cfg.ai.text_base_url.trim_end_matches('/'),
            "chat/completions",
        );
        let payload = chat_payload(
            &cfg.ai.text_base_url,
            &cfg.ai.text_model,
            &translation_system_prompt(target),
            &transcript_block(text),
            output_token_budget(text.chars().count()),
        );
        self.chat_completions(&url, &cfg.ai.text_api_key, &payload, "Translation")
            .await
            .map(strip_transcript_tags)
            .and_then(|reply| cap_reply(reply, text, "Translation"))
    }

    /// Feature C: applies a spoken instruction to a selection (or answers a
    /// question about it) through the configured text model.
    pub async fn command(
        &self,
        cfg: &Config,
        instruction: &str,
        selection: &str,
    ) -> Result<crate::command::CommandReply, String> {
        crate::command::check_selection(selection)?;
        self.ensure_text_credentials(cfg)?;
        let url = append_path(
            cfg.ai.text_base_url.trim_end_matches('/'),
            "chat/completions",
        );
        let payload = chat_payload(
            &cfg.ai.text_base_url,
            &cfg.ai.text_model,
            crate::command::COMMAND_SYSTEM_PROMPT,
            &crate::command::user_message(instruction, selection),
            crate::command::output_budget(instruction, selection),
        );
        let reply = self
            .chat_completions(&url, &cfg.ai.text_api_key, &payload, "Command")
            .await?;
        let parsed = crate::command::parse_reply(&reply)?;
        let input = format!("{instruction}\n{selection}");
        cap_reply(parsed.replacement.clone(), &input, "Command")?;
        Ok(parsed)
    }

    pub(super) fn ensure_text_credentials(&self, cfg: &Config) -> Result<(), String> {
        if !crate::config::has_credentials(&cfg.ai, crate::config::KeySlot::Text) {
            return Err("No text API key is configured. Add one in Settings → Voice & AI.".into());
        }
        if cfg.ai.text_model.trim().is_empty() {
            return Err(
                "No text transformation model selected. Please select a model in Voice & AI settings."
                    .into(),
            );
        }
        if cfg.ai.text_base_url.trim().is_empty() {
            // An empty base yields a relative URL reqwest cannot parse, so the
            // failure was a bare parse error (see the custom preset and
            // validate_base_url's tolerance of empty). Refuse with the same
            // actionable shape transcribe's base-URL guard uses.
            return Err(
                "No text model base URL is configured. Add one in Settings → Voice & AI.".into(),
            );
        }
        Ok(())
    }

    /// Shared chat-completions request/parse, bounded by CHAT_BODY_LIMIT and
    /// the same error mapping as every other provider call.
    pub(super) async fn chat_completions(
        &self,
        url: &str,
        api_key: &str,
        payload: &serde_json::Value,
        stage: &str,
    ) -> Result<String, String> {
        let res = self
            .http_for(url)
            .post(url)
            .optional_bearer(api_key)
            .json(payload)
            .send()
            .await
            .map_err(network_error)?;
        let status = res.status();
        if !status.is_success() {
            let raw = read_error_body(res).await;
            let host = extract_host(url);
            return Err(error_message(stage, &host, &raw, status.as_u16()));
        }
        let raw = read_capped_body(res, CHAT_BODY_LIMIT).await?;
        let body: serde_json::Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        parse_chat_content(&body, stage)
    }

    pub async fn list_models(&self, base_url: &str, api_key: &str) -> Result<Vec<String>, String> {
        self.list_models_with_query(base_url, api_key, None).await
    }

    /// `list_models` with a query added after the path (`append_path` drops
    /// any query in the base).
    pub async fn list_models_with_query(
        &self,
        base_url: &str,
        api_key: &str,
        query: Option<&str>,
    ) -> Result<Vec<String>, String> {
        self.list_models_checked(base_url, api_key, query)
            .await
            .map_err(|e| e.message)
    }

    /// R-14: the models listing with what its failure means (rejected key,
    /// no credit, nothing checked, or a broken endpoint).
    pub async fn list_models_checked(
        &self,
        base_url: &str,
        api_key: &str,
        query: Option<&str>,
    ) -> Result<Vec<String>, CheckError> {
        if base_url.trim().is_empty() {
            // An empty base builds the relative string "/models", which
            // reqwest cannot send -- callers (test_connection) would
            // otherwise report a generic network failure instead of "no
            // base URL is configured".
            return Err(CheckError::new(
                CheckKind::Failed,
                "No base URL is configured.",
            ));
        }
        let mut url = append_path(base_url.trim_end_matches('/'), "models");
        if let Some(query) = query {
            url.push('?');
            url.push_str(query);
        }
        let res = self
            .http_for(&url)
            .get(&url)
            .optional_bearer(api_key)
            .send()
            .await
            .map_err(network_check_error)?;
        if !res.status().is_success() {
            // G-12: the same wording as every other request, with the
            // provider's reason and "no credit" said as such.
            let status = res.status().as_u16();
            let raw = read_error_body(res).await;
            return Err(CheckError::new(
                status_check_kind(status, &raw),
                error_message("Model list", &extract_host(&url), &raw, status),
            ));
        }
        let failed = |message: String| CheckError::new(CheckKind::Failed, message);
        let raw = read_capped_body(res, MODELS_BODY_LIMIT)
            .await
            .map_err(failed)?;
        let body: serde_json::Value =
            serde_json::from_str(&raw).map_err(|e| failed(e.to_string()))?;
        Ok(parse_model_ids(&body))
    }

    /// R-14: OpenRouter lists its models for any key, so a listing proves
    /// nothing; `GET /key` is its documented check of the key itself.
    pub async fn verify_openrouter_key(
        &self,
        base_url: &str,
        api_key: &str,
    ) -> Result<(), CheckError> {
        let url = append_path(base_url.trim_end_matches('/'), "key");
        let res = self
            .http_for(&url)
            .get(&url)
            .optional_bearer(api_key.trim())
            .timeout(std::time::Duration::from_secs(10))
            .send()
            .await
            .map_err(network_check_error)?;
        let status = res.status().as_u16();
        let body = if res.status().is_success() {
            String::new()
        } else {
            read_error_body(res).await
        };
        openrouter_key_verdict(status, &body)
    }

    /// Probes whether the STT transcription endpoint exists, supports audio
    /// uploads and accepts the key. The probe carries no audio, so a working
    /// route with a valid key answers 400/422; see `stt_probe_verdict`.
    /// Returns Err with a user-friendly message if the route returns 404 Not Found.
    pub async fn probe_stt_capability(
        &self,
        provider_name: &str,
        base_url: &str,
        api_key: &str,
    ) -> Result<(), CheckError> {
        let provider = Provider::of(provider_name);
        if provider.requires_explicit_base_url() && base_url.trim().is_empty() {
            return Err(CheckError::new(
                CheckKind::Failed,
                "No speech-to-text base URL is configured. Add one in Settings → Voice & AI.",
            ));
        }
        let url = provider.transcription_url(base_url);
        let res = self
            .http_for(&url)
            .post(&url)
            .optional_bearer(api_key)
            .timeout(std::time::Duration::from_secs(10))
            .send()
            .await
            .map_err(network_check_error)?;

        let status = res.status();
        if status == reqwest::StatusCode::NOT_FOUND {
            let host = extract_host(&url);
            return Err(CheckError::new(
                CheckKind::Failed,
                format!(
                    "The endpoint at '{}' does not support audio transcription (STT route returned 404 Not Found).",
                    host
                ),
            ));
        }
        let status = status.as_u16();
        let body = if matches!(status, 402 | 429) {
            read_error_body(res).await
        } else {
            String::new()
        };
        stt_probe_verdict(status, &body)
    }

    /// Asks Deepgram whether it accepts this API key.
    ///
    /// Deepgram's `GET /v1/models` is public, so a models listing proves
    /// nothing about the key. `GET /v1/auth/token` is the documented key check
    /// (https://developers.deepgram.com/docs/authenticating) and takes the
    /// same `Authorization: Token` header the streaming backend sends.
    pub async fn verify_deepgram_key(
        &self,
        base_url: &str,
        api_key: &str,
    ) -> Result<(), CheckError> {
        let url = append_path(base_url.trim_end_matches('/'), "auth/token");
        let res = self
            .http_for(&url)
            .get(&url)
            .header(
                reqwest::header::AUTHORIZATION,
                format!("Token {}", api_key.trim()),
            )
            .timeout(std::time::Duration::from_secs(10))
            .send()
            .await
            .map_err(network_check_error)?;
        deepgram_key_verdict(res.status())
    }

    /// Asks ElevenLabs, AssemblyAI or Speechmatics whether it accepts this
    /// key, with the header its streaming backend sends.
    pub async fn verify_stream_key(
        &self,
        provider: &str,
        stream_base: &str,
        api_key: &str,
    ) -> Result<(), CheckError> {
        let url = stream_key_check_url(provider, stream_base)
            .ok_or_else(|| CheckError::new(CheckKind::Failed, "No base URL is configured."))?;
        let key = api_key.trim();
        let request = self
            .http_for(&url)
            .get(&url)
            .timeout(std::time::Duration::from_secs(10));
        let request = match provider.trim().to_ascii_lowercase().as_str() {
            "elevenlabs" => request.header("xi-api-key", key),
            "assemblyai" => request.header(reqwest::header::AUTHORIZATION, key),
            _ => request.optional_bearer(key),
        };
        let res = request.send().await.map_err(network_check_error)?;
        let status = res.status().as_u16();
        let body = if status == 401 {
            read_error_body(res).await
        } else {
            String::new()
        };
        stream_key_verdict(provider, status, &body)
    }
}

/// The subset of `AiClient` the transcription pipeline uses. Exists so
/// `voice::run_transcription_pipeline` can be executed against a mock in
/// tests: the pipeline's gating decisions are security-relevant and were
/// previously verified only by `include_str!` source greps, which pass even
/// when the gated call is unreachable dead code.
#[allow(async_fn_in_trait)]
pub trait SttTextClient {
    async fn transcribe(
        &self,
        cfg: &Config,
        audio: Vec<u8>,
        mime: &str,
        language: Option<&str>,
    ) -> Result<Transcript, String>;
    /// A transcription without the transient-failure retry, for the optional
    /// second pass whose failure keeps pass 1.
    async fn transcribe_once(
        &self,
        cfg: &Config,
        audio: Vec<u8>,
        mime: &str,
        language: Option<&str>,
    ) -> Result<Transcript, String> {
        self.transcribe(cfg, audio, mime, language).await
    }
    async fn translate(&self, cfg: &Config, text: &str, target: &str) -> Result<String, String>;
    async fn process(&self, cfg: &Config, text: &str, mode: Mode) -> Result<String, String>;
    /// Feature A: `process` with the take's app style.
    async fn process_with(
        &self,
        cfg: &Config,
        text: &str,
        mode: Mode,
        _ctx: &PromptCtx<'_>,
    ) -> Result<String, String> {
        self.process(cfg, text, mode).await
    }
}

impl SttTextClient for AiClient {
    async fn transcribe(
        &self,
        cfg: &Config,
        audio: Vec<u8>,
        mime: &str,
        language: Option<&str>,
    ) -> Result<Transcript, String> {
        AiClient::transcribe(self, cfg, audio, mime, language).await
    }
    async fn transcribe_once(
        &self,
        cfg: &Config,
        audio: Vec<u8>,
        mime: &str,
        language: Option<&str>,
    ) -> Result<Transcript, String> {
        AiClient::transcribe_with(self, cfg, audio, mime, language, false).await
    }
    async fn translate(&self, cfg: &Config, text: &str, target: &str) -> Result<String, String> {
        AiClient::translate(self, cfg, text, target).await
    }
    async fn process(&self, cfg: &Config, text: &str, mode: Mode) -> Result<String, String> {
        AiClient::process(self, cfg, text, mode).await
    }
    async fn process_with(
        &self,
        cfg: &Config,
        text: &str,
        mode: Mode,
        ctx: &PromptCtx<'_>,
    ) -> Result<String, String> {
        AiClient::process_with(self, cfg, text, mode, ctx).await
    }
}
