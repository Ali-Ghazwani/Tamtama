//! R-13: a panic used to vanish. The app runs as a Windows GUI program, so
//! nothing reads stderr: a failed start closed with no word and no log line.
//! The hook now logs where every panic happened and, for the main thread
//! (setup and the event loop, after which the app is gone), says so in a
//! native box. The panic message is never written anywhere: it can quote a
//! transcript or a provider reply.

/// The log line: the thread and the source location, never the payload.
pub fn panic_log_line(thread: Option<&str>, location: Option<(&str, u32)>) -> String {
    let thread = thread.unwrap_or("unnamed");
    match location {
        Some((file, line)) => format!("panic on thread '{thread}' at {file}:{line}"),
        None => format!("panic on thread '{thread}' at an unknown location"),
    }
}

/// The box shown when the main thread panics.
pub fn panic_dialog_text(location: Option<(&str, u32)>) -> String {
    let place = match location {
        Some((file, line)) => format!("{file}:{line}"),
        None => "unknown".to_string(),
    };
    format!(
        "Tamtama hit an unexpected error and has to close.\n\n\
         Where: {place}\n\n\
         The log file has the details (Settings \u{2192} Open logs folder).\n\n\
         واجهت تمتمة خطأً غير متوقع وستُغلق. التفاصيل في ملف السجل \
         (الإعدادات \u{2190} فتح مجلد السجلات)."
    )
}

/// Only a main-thread panic ends the app; a worker's panic is logged and
/// the app carries on.
pub fn shows_dialog(on_main_thread: bool) -> bool {
    on_main_thread
}

/// Installed first thing in `main`, on the main thread.
pub fn install() {
    let main_thread = std::thread::current().id();
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info.location().map(|l| (l.file(), l.line()));
        let current = std::thread::current();
        crate::log::error(&panic_log_line(current.name(), location));
        // A debug build keeps the default report on the console.
        if cfg!(debug_assertions) {
            previous(info);
        }
        if shows_dialog(current.id() == main_thread) {
            crate::window::error_dialog(&panic_dialog_text(location));
        }
    }));
}

#[cfg(test)]
mod tests;
