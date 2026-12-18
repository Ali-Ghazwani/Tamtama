//! Feature B (6.7): after a paste, reads the field the text went into, so an
//! edit the user makes there can teach a correction (`learn::watch`). Off by
//! default (`voice.autoLearn`).
//!
//! One long-lived thread owns COM and the UI Automation client; a new paste
//! ends the watch in progress and starts the next. A watch ends when focus
//! leaves the window or the control, on a password box or a terminal, when
//! the field cannot be read, or after 30 s. Nothing read is logged.

use crate::learn::{self, Reading};

struct Job {
    hwnd: isize,
    pid: u32,
    delivered: String,
    app: tauri::AppHandle,
}

static JOBS: std::sync::OnceLock<std::sync::Mutex<std::sync::mpsc::Sender<Job>>> =
    std::sync::OnceLock::new();

/// Starts watching the foreground field for `delivered`, when the user
/// turned the feature on. Never blocks: the work is on the watcher thread.
pub fn after_paste(app: &tauri::AppHandle, delivered: String) {
    if cfg!(test) || delivered.trim().is_empty() {
        return;
    }
    #[cfg(windows)]
    {
        // SAFETY: GetForegroundWindow takes no arguments and only reads.
        let hwnd = unsafe { super::winapi::GetForegroundWindow() };
        let pid = super::inject::window_app_pid(hwnd);
        if hwnd == 0 || pid == 0 || pid == std::process::id() {
            return;
        }
        let console = super::inject::process_image_path(pid)
            .is_some_and(|path| super::inject::process_image_is_console(&path));
        if console {
            return;
        }
        let jobs = JOBS.get_or_init(|| std::sync::Mutex::new(spawn_watcher()));
        let sent = jobs.lock().unwrap_or_else(|e| e.into_inner()).send(Job {
            hwnd,
            pid,
            delivered,
            app: app.clone(),
        });
        if sent.is_err() {
            crate::log::warn("auto-learn: the watcher thread is gone");
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (app, delivered);
    }
}

#[cfg(windows)]
fn spawn_watcher() -> std::sync::mpsc::Sender<Job> {
    let (tx, rx) = std::sync::mpsc::channel::<Job>();
    let spawned = std::thread::Builder::new()
        .name("auto-learn".into())
        .spawn(move || run_watcher(rx));
    if spawned.is_err() {
        crate::log::warn("auto-learn: could not start the watcher thread");
    }
    tx
}

#[cfg(windows)]
fn run_watcher(rx: std::sync::mpsc::Receiver<Job>) {
    use windows::core::Interface;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
    };
    use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation, IUIAutomation2};

    // SAFETY: COM is initialised once on this thread, which lives as long as
    // the app; every interface is created and used here only.
    let uia: IUIAutomation = unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            crate::log::warn("auto-learn: COM is unavailable");
            return;
        }
        match CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) {
            Ok(uia) => uia,
            Err(_) => {
                crate::log::warn("auto-learn: UI Automation is unavailable");
                return;
            }
        }
    };
    if let Ok(uia2) = uia.cast::<IUIAutomation2>() {
        // SAFETY: plain setters on a live interface.
        unsafe {
            let _ = uia2.SetConnectionTimeout(250);
            let _ = uia2.SetTransactionTimeout(250);
        }
    }

    let mut next = rx.recv().ok();
    while let Some(job) = next.take() {
        let pairs = learn::watch(
            &job.delivered,
            || read_field(&uia, job.hwnd, job.pid),
            || match rx.recv_timeout(std::time::Duration::from_millis(learn::WATCH_INTERVAL_MS)) {
                Ok(newer) => {
                    next = Some(newer);
                    false
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => true,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => false,
            },
            learn::WATCH_POLLS,
        );
        report(&job.app, pairs);
        if next.is_none() {
            next = rx.recv().ok();
        }
    }
}

/// Counts the pairs and tells the control panel about any rule they
/// completed. Numbers only reach the log.
#[cfg(windows)]
fn report(app: &tauri::AppHandle, pairs: Vec<(String, String)>) {
    use tauri::{Emitter, Manager};
    if pairs.is_empty() {
        return;
    }
    let Some(core) = app.try_state::<crate::Core>() else {
        return;
    };
    let count = pairs.len();
    match core.config.learn_pairs(pairs) {
        Ok(learned) => {
            crate::log::info(&format!(
                "auto-learn: {count} pair(s) counted, {} rule(s) learned",
                learned.len()
            ));
            if !learned.is_empty() {
                let _ = app.emit("tamtama://config", ());
                let _ = app.emit("tamtama://correction-learned", &learned);
            }
        }
        Err(e) => crate::log::warn(&format!("auto-learn: could not save: {e}")),
    }
}

/// One reading of the focused field, or Stop when it is no longer the field
/// the paste went into or must not be read.
#[cfg(windows)]
fn read_field(
    uia: &windows::Win32::UI::Accessibility::IUIAutomation,
    hwnd: isize,
    pid: u32,
) -> Reading {
    use windows::Win32::UI::Accessibility::{
        IUIAutomationTextPattern, IUIAutomationValuePattern, UIA_TextPatternId, UIA_ValuePatternId,
    };
    // SAFETY: read-only UI Automation and window queries on this thread's
    // COM apartment; every result is checked.
    unsafe {
        if super::winapi::GetForegroundWindow() != hwnd {
            return Reading::Stop;
        }
        let Ok(element) = uia.GetFocusedElement() else {
            return Reading::Stop;
        };
        if element.CurrentProcessId().map(|p| p as u32) != Ok(pid) {
            return Reading::Stop;
        }
        let is_password = element
            .CurrentIsPassword()
            .map(|b| b.as_bool())
            .unwrap_or(true);
        let class_name = element
            .CurrentClassName()
            .map(|s| s.to_string())
            .unwrap_or_default();
        let name = element
            .CurrentName()
            .map(|s| s.to_string())
            .unwrap_or_default();
        let control_type = element.CurrentControlType().map(|t| t.0).unwrap_or(0);
        let kind = super::uia::with_password_flag(
            is_password,
            super::uia::classify_focused_control(&class_name, &name, control_type),
        );
        if matches!(
            kind,
            super::uia::FocusedControl::Password | super::uia::FocusedControl::Terminal
        ) {
            return Reading::Stop;
        }
        let max = learn::MAX_FIELD_CHARS as i32;
        if let Ok(text) = element
            .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
            .and_then(|p| p.DocumentRange())
            .and_then(|r| r.GetText(max))
        {
            return Reading::Text(text.to_string());
        }
        match element
            .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .and_then(|p| p.CurrentValue())
        {
            Ok(value) => Reading::Text(
                value
                    .to_string()
                    .chars()
                    .take(learn::MAX_FIELD_CHARS)
                    .collect(),
            ),
            Err(_) => Reading::Stop,
        }
    }
}
