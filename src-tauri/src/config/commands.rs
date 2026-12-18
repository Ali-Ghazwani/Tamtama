//! Tauri commands over the settings store.

use super::keys::KeySlot;
use super::patch::combine_save_and_hotkey_rollback;
use super::patch::patch_size_exceeds_cap;
use super::patch::reject_out_of_scope_patch;
use super::patch::MAX_CONFIG_PATCH_BYTES;
use super::urls::key_page_url;
use super::urls::open_url;
use super::urls::RELEASES_URL;
use tauri::{AppHandle, Runtime, State};
use tauri::{Emitter, Manager};

#[tauri::command]
pub fn get_config(window: tauri::Window, core: State<'_, crate::Core>) -> serde_json::Value {
    // `window` is injected by Tauri as the CALLING webview (impl CommandArg
    // for Window grabs command.message.webview().window()), so each window
    // gets the view shaped to its privilege: only `main` sees the
    // recent-dictation list (see redacted_for).
    let mut value = core.config.redacted_for(window.label());
    if let Some(obj) = value.as_object_mut() {
        // Read, not take. Three windows call get_config at boot -- main, widget and
        // menu -- and only the settings page renders this field. Consuming it here
        // handed it to whichever window won the race, so the user was usually
        // never told their settings had been dropped. It is cleared by
        // acknowledge_load_warning once the page that shows it has shown it.
        if let Some(warning) = core
            .config
            .load_warning
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            obj.insert("loadWarning".into(), serde_json::json!(warning));
        }
    }
    value
}

/// Clears the load warning once it has actually been shown to the user.
///
/// Separate from `get_config` because three windows call that at boot and only
/// one of them renders the warning.
#[tauri::command]
pub fn acknowledge_load_warning(core: State<'_, crate::Core>) {
    core.config.acknowledge_load_warning();
}

/// Opens the app-data directory in the system file manager.
///
/// `data_dir` only ever returned the path as a string -- the "Open logs
/// folder" button showed it in a toast and opened nothing. No shell plugin is
/// installed (and adding one would widen the IPC surface for this single
/// use), so this spawns the platform file manager directly.
#[tauri::command(async)]
pub fn open_data_dir<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    // R-50: the logs folder only. Its parent holds config.json with the
    // user's recents, which a shared screen would show.
    let dir = crate::log::logs_dir(
        &app.path()
            .app_data_dir()
            .map_err(|e| format!("no app-data directory: {e}"))?,
    );
    // The directory is created at startup, but a user can delete it while the
    // app runs; explorer would then flash an error dialog of its own.
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    #[cfg(windows)]
    {
        // Not `explorer /select,` -- that highlights an item inside the parent.
        // Passing the directory itself opens it. explorer.exe also returns a
        // non-zero exit code on success, so its status is deliberately not
        // checked; a genuine failure surfaces as a spawn error instead.
        // F16-46: a bare "explorer" resolves through CreateProcess's search
        // order (application directory / CWD among the fallbacks), so an exe
        // planted beside the app would shadow the shell. F19: without
        // SystemRoot there is no trustworthy path at all — fail closed with
        // the folder path instead of resolving a bare name.
        let explorer = std::env::var("SystemRoot")
            .map(|root| format!("{root}\\explorer.exe"))
            .map_err(|_| {
                format!(
                    "SystemRoot is not set; open this folder manually: {}",
                    dir.display()
                )
            })?;
        std::process::Command::new(explorer)
            .arg(&dir)
            .spawn()
            .map_err(|e| format!("could not open the folder: {e}"))?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&dir)
            .spawn()
            .map_err(|e| format!("could not open the folder: {e}"))?;
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(&dir)
            .spawn()
            .map_err(|e| format!("could not open the folder: {e}"))?;
    }
    Ok(())
}

/// Opens the provider's API-key page in the default browser.
#[tauri::command(async)]
pub fn open_key_page(provider: String) -> Result<(), String> {
    let url = key_page_url(&provider).ok_or_else(|| "no key page for this provider".to_string())?;
    open_url(url)
}

/// Opens the latest release on GitHub in the default browser.
#[tauri::command(async)]
pub fn open_releases_page() -> Result<(), String> {
    open_url(RELEASES_URL)
}

// `(async)` on these three commands is load-bearing, not stylistic: plain
// sync commands run on the MAIN thread (Tauri v2 docs, "Calling Rust"),
// and each of these fsyncs the config file inside save_to_disk — once per
// dictation (the recents persist), on every widget blur (position save).
// The hotkey rebind inside before_commit is safe off the main thread:
// tauri-plugin-global-shortcut dispatches register/unregister through its
// run_main_thread! macro (run_on_main_thread + blocking channel recv), so
// the Win32 call still lands on the main thread while the fsync does not.
#[tauri::command(async)]
pub fn update_config<R: Runtime>(
    window: tauri::Window<R>,
    app: AppHandle<R>,
    core: State<'_, crate::Core>,
    patch: serde_json::Value,
) -> Result<serde_json::Value, String> {
    // Size cap before any merge/serialization work (the depth cap lives in
    // merge_values; this is its breadth counterpart).
    if patch_size_exceeds_cap(&patch) {
        return Err(format!(
            "Config patch exceeds {} bytes.",
            MAX_CONFIG_PATCH_BYTES
        ));
    }
    // Least-privilege scope before the merge touches anything: only the
    // settings surface may patch provider/recents sections.
    reject_out_of_scope_patch(&patch, window.label())?;
    let mut before_hotkey: Option<String> = None;
    let mut rebound_to: Option<String> = None;
    let mut command_rebound: Option<(String, String, String)> = None;

    let outcome = core.config.save_with(patch, |current, next| {
        before_hotkey = Some(current.voice.hotkey.clone());
        let command_changed = current.voice.command_hotkey != next.voice.command_hotkey;
        if command_changed || current.voice.hotkey != next.voice.hotkey {
            crate::command::check_hotkeys(&next.voice.command_hotkey, &next.voice.hotkey)?;
        }
        if current.voice.hotkey != next.voice.hotkey {
            crate::rebind_voice_hotkey(&app, &current.voice.hotkey, &next.voice.hotkey)?;
            rebound_to = Some(next.voice.hotkey.clone());
        }
        if command_changed {
            crate::command::rebind_hotkey(
                &app,
                &current.voice.command_hotkey,
                &next.voice.command_hotkey,
                &next.voice.hotkey,
            )?;
            command_rebound = Some((
                next.voice.command_hotkey.clone(),
                current.voice.command_hotkey.clone(),
                next.voice.hotkey.clone(),
            ));
        }
        Ok(())
    });

    if let Err(e) = outcome {
        if let Some((after, before, dictation)) = command_rebound {
            let _ = crate::command::rebind_hotkey(&app, &after, &before, &dictation);
        }
        // The rebind landed but the write did not; put the shortcut back.
        if let (Some(after), Some(before)) = (rebound_to, before_hotkey) {
            return Err(combine_save_and_hotkey_rollback(
                e,
                crate::rebind_voice_hotkey(&app, &after, &before),
            ));
        }
        return Err(e);
    }

    let _ = app.emit("tamtama://config", ());
    crate::window::apply_main_zoom(&app, core.config.get().general.ui_scale);
    crate::tray::apply_locale(&app, &core.config.get().general.locale);
    // Same least-privilege rule as get_config: the widget saves through this
    // command too, and a plain redacted() would hand its webview the whole
    // recent-dictation list in the response.
    Ok(core.config.redacted_for(window.label()))
}

// See the comment above update_config for why `(async)` matters here too.
#[tauri::command(async)]
pub fn clear_recents<R: Runtime>(
    window: tauri::Window<R>,
    core: State<'_, crate::Core>,
) -> Result<(), String> {
    // F-71: only the control panel clears the list.
    require_main_window(window.label())?;
    // Clears the Overview recent list without touching the stored API keys --
    // the "Reset to defaults" path wipes both, which is far more than a user
    // who wants to purge dictated text should have to give up.
    core.config.clear_recents()?;
    Ok(())
}

/// The learning commands change the user's own text and vocabulary; only the
/// control panel (`main`) may call them. The widget and menu webviews hold no
/// grant for them, and this keeps the rule in code as well as in the ACL.
/// F-02: asks the user, in a native Windows dialog the webview cannot draw
/// over or answer, whether a key may be sent to `host`. On "Yes" the next save
/// that needs it may proceed. Main window only.
#[tauri::command(async)]
pub async fn confirm_ai_endpoint<R: Runtime>(
    window: tauri::Window<R>,
    core: State<'_, crate::Core>,
    slot: String,
    host: String,
) -> Result<bool, String> {
    require_main_window(window.label())?;
    let slot = KeySlot::parse(&slot)?;
    let host = host.trim().to_ascii_lowercase();
    // R-43: an endpoint may carry its scheme and port (`http://localhost:8080`).
    let host_ok = !host.is_empty()
        && host.len() <= 300
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '/' | '[' | ']'));
    if !host_ok {
        return Err("invalid host".into());
    }
    #[cfg(windows)]
    let owner = window.hwnd().map(|h| h.0 as isize).unwrap_or(0);
    #[cfg(not(windows))]
    let owner = 0isize;
    let arabic = core.config.get().general.locale == "ar";
    let text = endpoint_prompt(slot, &host, arabic);
    let confirmed = tauri::async_runtime::spawn_blocking(move || {
        crate::window::confirm_dialog(owner, &text, arabic)
    })
    .await
    .map_err(|e| e.to_string())?;
    if confirmed {
        core.config.approve_endpoint(slot, host);
    }
    crate::log::info(&format!(
        "endpoint confirmation for {}: {}",
        slot.tag(),
        if confirmed { "yes" } else { "no" }
    ));
    Ok(confirmed)
}

/// The dialog text: the exact host, what goes there, and who should say yes.
pub fn endpoint_prompt(slot: KeySlot, host: &str, arabic: bool) -> String {
    match (slot, arabic) {
        (KeySlot::Stt, false) => format!(
            "Send your speech-to-text API key and your recorded audio to {host}?\n\n\
             Choose Yes only if you entered this address yourself."
        ),
        (KeySlot::Text, false) => format!(
            "Send your text model API key and your dictated text to {host}?\n\n\
             Choose Yes only if you entered this address yourself."
        ),
        (KeySlot::Stt, true) => format!(
            "هل تُرسل مفتاح تحويل الكلام إلى نص وتسجيلاتك الصوتية إلى {host}؟\n\n\
             اختر «نعم» فقط إذا كتبت هذا العنوان بنفسك."
        ),
        (KeySlot::Text, true) => format!(
            "هل تُرسل مفتاح نموذج النص والنص الذي تمليه إلى {host}؟\n\n\
             اختر «نعم» فقط إذا كتبت هذا العنوان بنفسك."
        ),
    }
}

pub(super) fn require_main_window(label: &str) -> Result<(), String> {
    if label == "main" {
        Ok(())
    } else {
        Err(format!(
            "Window '{label}' may not do this; only the control panel can."
        ))
    }
}

// See the comment above update_config for why `(async)` matters here too.
#[tauri::command(async)]
pub fn correct_recent<R: Runtime>(
    window: tauri::Window<R>,
    app: AppHandle<R>,
    core: State<'_, crate::Core>,
    id: String,
    text: String,
) -> Result<Vec<crate::replace::Replacement>, String> {
    require_main_window(window.label())?;
    let learned = core.config.correct_recent(&id, &text)?;
    let _ = app.emit("tamtama://config", ());
    Ok(learned)
}

// See the comment above update_config for why `(async)` matters here too.
#[tauri::command(async)]
pub fn add_vocabulary_terms<R: Runtime>(
    window: tauri::Window<R>,
    app: AppHandle<R>,
    core: State<'_, crate::Core>,
    terms: Vec<String>,
) -> Result<Vec<String>, String> {
    require_main_window(window.label())?;
    let added = core.config.add_vocabulary_terms(terms)?;
    let _ = app.emit("tamtama://config", ());
    Ok(added)
}

// See the comment above update_config for why `(async)` matters here too.
#[tauri::command(async)]
pub fn reset_config<R: Runtime>(
    window: tauri::Window<R>,
    app: AppHandle<R>,
    core: State<'_, crate::Core>,
) -> Result<serde_json::Value, String> {
    // F-71: a reset wipes the keys and the recents; only the control panel
    // may ask for it.
    require_main_window(window.label())?;
    let mut before_hotkey: Option<String> = None;
    let mut rebound_to: Option<String> = None;
    let mut autostart_removed = false;

    let outcome = core.config.reset_with(|current, next| {
        before_hotkey = Some(current.voice.hotkey.clone());
        if current.voice.hotkey != next.voice.hotkey {
            crate::rebind_voice_hotkey(&app, &current.voice.hotkey, &next.voice.hotkey)?;
            rebound_to = Some(next.voice.hotkey.clone());
        }
        // Feature C: a reset turns the command shortcut off.
        if current.voice.command_hotkey != next.voice.command_hotkey {
            crate::command::rebind_hotkey(
                &app,
                &current.voice.command_hotkey,
                &next.voice.command_hotkey,
                &next.voice.hotkey,
            )?;
        }
        // A-033: reset_with rebinds the hotkey but never touched the Windows
        // Run key, so a reset install kept booting with Windows while every
        // surface claimed otherwise; the next boot's reconcile then flipped
        // the UI back to ON. The registration is OS state, not config — it
        // must be removed with the same before_commit the hotkey gets.
        if current.general.autostart {
            crate::window::set_autostart(app.clone(), false)?;
            autostart_removed = true;
        }
        Ok(())
    });

    if let Err(mut e) = outcome {
        // F-70: the save failed after the Run key was removed; config.json
        // still says "start with Windows", so put the registration back.
        if autostart_removed {
            if let Err(restore) = crate::window::set_autostart(app.clone(), true) {
                e = format!("{e} (start with Windows could not be restored: {restore})");
            }
        }
        if let (Some(after), Some(before)) = (rebound_to, before_hotkey) {
            // Same rule as update_config: a failed restore must surface in the
            // error, not be swallowed -- the shortcut would silently stay on
            // the default binding.
            return Err(combine_save_and_hotkey_rollback(
                e,
                crate::rebind_voice_hotkey(&app, &after, &before),
            ));
        }
        return Err(e);
    }

    let _ = app.emit("tamtama://config", ());
    crate::window::apply_main_zoom(&app, core.config.get().general.ui_scale);
    crate::tray::apply_locale(&app, &core.config.get().general.locale);
    // A-034: the menu window re-localizes only on this event; a reset that
    // restores the default locale used to leave the tray menu in the old
    // language until the next manual locale save.
    let _ = app.emit(
        "tamtama://locale",
        serde_json::json!({ "locale": core.config.get().general.locale }),
    );
    Ok(core.config.redacted_for(window.label()))
}
