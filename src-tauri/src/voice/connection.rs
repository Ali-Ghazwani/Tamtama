//! Connection tests: verdicts, the result cache and the auto check.

use super::stt_check::check_stt_endpoint;
use super::stt_check::connection_slots_share_probe;
use super::stt_check::SttEndpointCheck;
use crate::ai::{model_id_is_listed, CheckError, CheckKind};
use crate::config::Config;
use serde::{Deserialize, Serialize};
use tauri::State;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionTest {
    pub ok: bool,
    pub message: String,
    pub stt_ok: bool,
    pub text_ok: bool,
    pub stt_model_known: Option<bool>,
    pub text_model_known: Option<bool>,
    pub stt_models: Vec<String>,
    pub text_models: Vec<String>,
    pub models: Vec<String>,
    pub stt_latency: Option<u64>,
    pub text_latency: Option<u64>,
    /// R-14: "ok", "rejected", "no_credit", "unverified" or "failed"; `None`
    /// when the service was not tested.
    pub stt_state: Option<String>,
    pub text_state: Option<String>,
    /// R-14: a stable code for the worst outcome ("key_rejected",
    /// "no_credit", "failed", "not_verified", "no_key"); `None` when ok.
    pub error_code: Option<String>,
}

impl ConnectionTest {
    pub fn failure(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            message: message.into(),
            stt_ok: false,
            text_ok: false,
            stt_model_known: None,
            text_model_known: None,
            stt_models: vec![],
            text_models: vec![],
            models: vec![],
            stt_latency: None,
            text_latency: None,
            stt_state: None,
            text_state: None,
            error_code: Some("failed".into()),
        }
    }

    pub(super) fn no_key(message: impl Into<String>) -> Self {
        Self {
            error_code: Some("no_key".into()),
            ..Self::failure(message)
        }
    }

    /// One service's failed check, with its state and code.
    pub(super) fn service_failure(slot: crate::config::KeySlot, error: CheckError) -> Self {
        let result = Some(Err(error));
        let (_, error_code) = connection_verdict(&result, &None);
        let state = service_state(&result).map(str::to_string);
        let message = match &result {
            Some(Err(e)) => e.message.clone(),
            _ => String::new(),
        };
        let mut test = Self::failure(message);
        test.error_code = error_code.map(str::to_string);
        match slot {
            crate::config::KeySlot::Stt => test.stt_state = state,
            crate::config::KeySlot::Text => test.text_state = state,
        }
        test
    }
}

pub(super) type ServiceCheck = Option<Result<(), CheckError>>;

/// R-14: one service's state for the panel's pill.
pub(crate) fn service_state(check: &ServiceCheck) -> Option<&'static str> {
    Some(match check.as_ref()? {
        Ok(()) => "ok",
        Err(e) => match e.kind {
            CheckKind::Rejected => "rejected",
            CheckKind::NoCredit => "no_credit",
            CheckKind::Unverified => "unverified",
            CheckKind::Failed => "failed",
        },
    })
}

/// R-14: green only when every tested service passed. The code names the
/// worst outcome, so one failure can no longer hide behind one success.
pub(crate) fn connection_verdict(
    stt: &ServiceCheck,
    text: &ServiceCheck,
) -> (bool, Option<&'static str>) {
    fn severity(kind: CheckKind) -> (u8, &'static str) {
        match kind {
            CheckKind::Rejected => (4, "key_rejected"),
            CheckKind::NoCredit => (3, "no_credit"),
            CheckKind::Failed => (2, "failed"),
            CheckKind::Unverified => (1, "not_verified"),
        }
    }
    if stt.is_none() && text.is_none() {
        return (false, Some("no_key"));
    }
    let worst = [stt, text]
        .into_iter()
        .filter_map(|check| check.as_ref()?.as_ref().err())
        .map(|e| severity(e.kind))
        .max_by_key(|(rank, _)| *rank);
    match worst {
        None => (true, None),
        Some((_, code)) => (false, Some(code)),
    }
}

/// Prefixes a failed check's message with its service, keeping its kind.
pub(super) fn labelled(label: &str, error: CheckError) -> CheckError {
    CheckError::new(error.kind, format!("{label}: {}", error.message))
}

/// R-14: OpenRouter lists models for any key; its own key check decides.
pub(super) async fn check_text_key(
    client: &crate::ai::AiClient,
    cfg: &Config,
) -> Result<(), CheckError> {
    if cfg
        .ai
        .text_provider
        .trim()
        .eq_ignore_ascii_case("openrouter")
    {
        client
            .verify_openrouter_key(&cfg.ai.text_base_url, &cfg.ai.text_api_key)
            .await
    } else {
        Ok(())
    }
}

#[tauri::command]
pub async fn test_connection(core: State<'_, crate::Core>) -> Result<ConnectionTest, String> {
    let cfg = core.config.get();
    let fingerprint = connection_fingerprint(&cfg);
    let result = run_connection_test(&core, cfg).await?;
    remember_connection_check(fingerprint, &result);
    Ok(result)
}

/// 3.2: the last connection result and the settings it was for.
pub(super) static LAST_CONNECTION_CHECK: std::sync::Mutex<Option<(u64, ConnectionTest)>> =
    std::sync::Mutex::new(None);

/// 3.2: what a connection result depends on. Held in memory only, so the
/// keys in it never leave the process.
pub(crate) fn connection_fingerprint(cfg: &Config) -> u64 {
    use std::hash::{Hash, Hasher};
    let ai = &cfg.ai;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for part in [
        ai.stt_provider.as_str(),
        ai.stt_base_url.as_str(),
        ai.stt_api_key.as_str(),
        ai.stt_model.as_str(),
        ai.text_provider.as_str(),
        ai.text_base_url.as_str(),
        ai.text_api_key.as_str(),
        ai.text_model.as_str(),
    ] {
        part.hash(&mut h);
    }
    h.finish()
}

/// 3.2: a result is reused only for the settings it was made with. "Not
/// verified" (a rate limit, a timeout, a 5xx) is never kept: the next save
/// should ask again.
pub(crate) fn cached_connection_check(
    cache: &Option<(u64, ConnectionTest)>,
    fingerprint: u64,
) -> Option<ConnectionTest> {
    match cache {
        Some((fp, result)) if *fp == fingerprint => Some(result.clone()),
        _ => None,
    }
}

pub(crate) fn connection_check_worth_keeping(result: &ConnectionTest) -> bool {
    result.error_code.as_deref() != Some("not_verified")
}

pub(super) fn remember_connection_check(fingerprint: u64, result: &ConnectionTest) {
    let mut cache = LAST_CONNECTION_CHECK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    *cache = connection_check_worth_keeping(result).then(|| (fingerprint, result.clone()));
}

/// 3.2: the check the panel runs on its own after a save. It reads only the
/// saved settings (an unsaved key is never sent), answers from the last
/// result while the settings it was for are unchanged, and says nothing when
/// no key is set.
#[tauri::command]
pub async fn auto_check_connection(
    core: State<'_, crate::Core>,
) -> Result<Option<ConnectionTest>, String> {
    let cfg = core.config.get();
    if !crate::config::has_credentials(&cfg.ai, crate::config::KeySlot::Stt)
        && !crate::config::has_credentials(&cfg.ai, crate::config::KeySlot::Text)
    {
        return Ok(None);
    }
    let fingerprint = connection_fingerprint(&cfg);
    let cached = {
        let cache = LAST_CONNECTION_CHECK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        cached_connection_check(&cache, fingerprint)
    };
    if let Some(hit) = cached {
        return Ok(Some(hit));
    }
    let result = run_connection_test(&core, cfg).await?;
    remember_connection_check(fingerprint, &result);
    Ok(Some(result))
}

pub(super) async fn run_connection_test(
    core: &crate::Core,
    cfg: Config,
) -> Result<ConnectionTest, String> {
    let has_stt_key = crate::config::has_credentials(&cfg.ai, crate::config::KeySlot::Stt);
    let has_text_key = crate::config::has_credentials(&cfg.ai, crate::config::KeySlot::Text);

    if !has_stt_key && !has_text_key {
        return Ok(ConnectionTest::no_key(
            "No speech or text API key is configured.",
        ));
    }

    let client = &core.ai;
    let is_same_endpoint = connection_slots_share_probe(&cfg);

    let mut stt_ok = false;
    let mut text_ok = false;
    let mut stt_model_known = None;
    let mut text_model_known = None;
    let mut stt_latency = None;
    let mut text_latency = None;
    let mut stt_models = Vec::new();
    let mut text_models = Vec::new();
    let mut all_models = Vec::new();
    let mut stt_check: ServiceCheck = None;
    let mut text_check: ServiceCheck = None;

    if has_stt_key {
        match check_stt_endpoint(client, &cfg).await {
            Ok(SttEndpointCheck {
                models,
                models_listed,
                list_latency_ms,
                capability,
            }) => {
                stt_latency = Some(list_latency_ms);
                match capability {
                    Ok(()) => {
                        stt_ok = true;
                        stt_model_known = models_listed.then(|| {
                            model_id_is_listed(&cfg.ai.stt_model, &models, &cfg.ai.stt_provider)
                        });
                        stt_models = models.clone();
                        all_models = models;
                        stt_check = Some(Ok(()));
                    }
                    Err(probe_err) => {
                        // The endpoint has no transcription route, but list_models
                        // already succeeded -- keep the list so the model picker
                        // still has something to offer instead of going empty.
                        stt_ok = false;
                        stt_models = models.clone();
                        if all_models.is_empty() {
                            all_models = models;
                        }
                        stt_check = Some(Err(labelled("STT", probe_err)));
                    }
                }
            }
            Err(e) => {
                stt_check = Some(Err(labelled("STT", e)));
            }
        }
    }

    if is_same_endpoint {
        text_ok = stt_ok;
        text_latency = stt_latency;
        text_models = stt_models.clone();
        if stt_ok {
            text_model_known = Some(model_id_is_listed(
                &cfg.ai.text_model,
                &all_models,
                &cfg.ai.text_provider,
            ));
        }
        // One probe answered for both; its failure is reported once.
        text_check = stt_check.clone();
    } else if has_text_key {
        let started = std::time::Instant::now();
        match client
            .list_models_checked(&cfg.ai.text_base_url, &cfg.ai.text_api_key, None)
            .await
        {
            Ok(models) => {
                text_latency = Some(started.elapsed().as_millis() as u64);
                text_model_known = Some(model_id_is_listed(
                    &cfg.ai.text_model,
                    &models,
                    &cfg.ai.text_provider,
                ));
                text_models = models.clone();
                for m in models {
                    if !all_models.contains(&m) {
                        all_models.push(m);
                    }
                }
                match check_text_key(client, &cfg).await {
                    Ok(()) => {
                        text_ok = true;
                        text_check = Some(Ok(()));
                    }
                    Err(e) => text_check = Some(Err(labelled("Text LLM", e))),
                }
            }
            Err(e) => {
                text_check = Some(Err(labelled("Text LLM", e)));
            }
        }
    }

    let (overall_ok, error_code) = connection_verdict(&stt_check, &text_check);
    let mut errors: Vec<String> = Vec::new();
    if let Some(Err(e)) = &stt_check {
        errors.push(e.message.clone());
    }
    if !is_same_endpoint {
        if let Some(Err(e)) = &text_check {
            errors.push(e.message.clone());
        }
    }
    let success = if stt_ok && text_ok {
        if stt_model_known == Some(false) && text_model_known == Some(false) {
            format!(
                "Connected, but neither '{}' nor '{}' was found in the provider model list.",
                cfg.ai.stt_model, cfg.ai.text_model
            )
        } else if stt_model_known == Some(false) {
            format!(
                "Connected, but STT model '{}' was not found in the provider model list.",
                cfg.ai.stt_model
            )
        } else if text_model_known == Some(false) {
            format!(
                "Connected, but Text model '{}' was not found in the provider model list.",
                cfg.ai.text_model
            )
        } else {
            format!(
                "Connected successfully — {} models available.",
                all_models.len()
            )
        }
    } else if stt_ok {
        if stt_model_known == Some(false) {
            format!(
                "Connected to Speech (STT), but model '{}' was not found.",
                cfg.ai.stt_model
            )
        } else {
            "Connected to Speech (STT) successfully.".into()
        }
    } else if text_ok {
        if text_model_known == Some(false) {
            format!(
                "Connected to Text LLM, but model '{}' was not found.",
                cfg.ai.text_model
            )
        } else {
            "Connected to Text LLM successfully.".into()
        }
    } else {
        String::new()
    };
    // R-14: a partial result keeps both halves; the failure is never dropped.
    let message = match (success.is_empty(), errors.is_empty()) {
        (_, true) => success,
        (true, false) => errors.join(" | "),
        (false, false) => format!("{success} | {}", errors.join(" | ")),
    };

    Ok(ConnectionTest {
        ok: overall_ok,
        message,
        stt_ok,
        text_ok,
        stt_model_known,
        text_model_known,
        stt_models,
        text_models,
        models: all_models,
        stt_latency,
        text_latency,
        stt_state: service_state(&stt_check).map(str::to_string),
        text_state: service_state(&text_check).map(str::to_string),
        error_code: error_code.map(str::to_string),
    })
}
