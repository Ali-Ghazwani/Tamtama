//! The `test_service_connection` command.

use super::connection::check_text_key;
use super::connection::labelled;
use super::connection::test_connection;
use super::connection::ConnectionTest;
use super::stt_check::check_stt_endpoint;
use super::stt_check::SttEndpointCheck;
use crate::ai::model_id_is_listed;
use tauri::State;

#[tauri::command]
pub async fn test_service_connection(
    core: State<'_, crate::Core>,
    service: String,
) -> Result<ConnectionTest, String> {
    let cfg = core.config.get();
    let client = &core.ai;

    if service == "stt" {
        if !crate::config::has_credentials(&cfg.ai, crate::config::KeySlot::Stt) {
            return Ok(ConnectionTest::no_key("No speech API key is configured."));
        }
        let started = std::time::Instant::now();
        match check_stt_endpoint(client, &cfg).await {
            Ok(SttEndpointCheck {
                models,
                models_listed,
                capability,
                ..
            }) => match capability {
                Ok(()) => {
                    let known = models_listed.then(|| {
                        model_id_is_listed(&cfg.ai.stt_model, &models, &cfg.ai.stt_provider)
                    });
                    let message = if !models_listed {
                        "Connected to Speech (STT) successfully.".to_string()
                    } else if known == Some(false) {
                        format!(
                            "STT connected, but model '{}' was not found ({} models available)",
                            cfg.ai.stt_model,
                            models.len()
                        )
                    } else {
                        format!(
                            "STT connected successfully ({} models available)",
                            models.len()
                        )
                    };
                    Ok(ConnectionTest {
                        ok: true,
                        message,
                        stt_ok: true,
                        text_ok: false,
                        stt_model_known: known,
                        text_model_known: None,
                        stt_models: models.clone(),
                        text_models: vec![],
                        models,
                        stt_latency: Some(started.elapsed().as_millis() as u64),
                        text_latency: None,
                        stt_state: Some("ok".into()),
                        text_state: None,
                        error_code: None,
                    })
                }
                Err(probe_err) => Ok(ConnectionTest::service_failure(
                    crate::config::KeySlot::Stt,
                    labelled("STT capability check failed", probe_err),
                )),
            },
            Err(e) => Ok(ConnectionTest::service_failure(
                crate::config::KeySlot::Stt,
                labelled("STT connection failed", e),
            )),
        }
    } else if service == "text" {
        if !crate::config::has_credentials(&cfg.ai, crate::config::KeySlot::Text) {
            return Ok(ConnectionTest::no_key(
                "No text transformation API key is configured.",
            ));
        }
        let started = std::time::Instant::now();
        match client
            .list_models_checked(&cfg.ai.text_base_url, &cfg.ai.text_api_key, None)
            .await
        {
            Ok(models) => {
                if let Err(e) = check_text_key(client, &cfg).await {
                    let mut test = ConnectionTest::service_failure(
                        crate::config::KeySlot::Text,
                        labelled("Text transformation connection failed", e),
                    );
                    test.text_models = models.clone();
                    test.models = models;
                    return Ok(test);
                }
                let known = Some(model_id_is_listed(
                    &cfg.ai.text_model,
                    &models,
                    &cfg.ai.text_provider,
                ));
                let message = if known == Some(false) {
                    format!(
                        "Text endpoint reached, but model '{}' was not found ({} models available)",
                        cfg.ai.text_model,
                        models.len()
                    )
                } else {
                    format!(
                        "Text model connected successfully ({} models available)",
                        models.len()
                    )
                };
                Ok(ConnectionTest {
                    ok: true,
                    message,
                    stt_ok: false,
                    text_ok: true,
                    stt_model_known: None,
                    text_model_known: known,
                    stt_models: vec![],
                    text_models: models.clone(),
                    models,
                    stt_latency: None,
                    text_latency: Some(started.elapsed().as_millis() as u64),
                    stt_state: None,
                    text_state: Some("ok".into()),
                    error_code: None,
                })
            }
            Err(e) => Ok(ConnectionTest::service_failure(
                crate::config::KeySlot::Text,
                labelled("Text transformation connection failed", e),
            )),
        }
    } else {
        test_connection(core).await
    }
}
