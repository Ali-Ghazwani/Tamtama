// Tamtama diagnostics logger
// Writes rolling logs to the OS app-data dir /logs (Windows:
// %APPDATA%/io.github.alighazwani.tamtama/logs/tamtama.log).
// Rotation: 2 MB limit, 1 backup (tamtama.log.1).
// Privacy guard: Never log transcripts, API keys, audio payloads, or raw clipboard content.

use std::path::PathBuf;
use std::sync::Mutex;
use tauri::Manager;

const MAX_LOG_SIZE: u64 = 2 * 1024 * 1024; // 2 MB

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Warn,
    Error,
}

impl std::fmt::Display for Level {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Level::Info => write!(f, "INFO"),
            Level::Error => write!(f, "ERROR"),
            Level::Warn => write!(f, "WARN"),
        }
    }
}

pub struct Logger {
    file_path: PathBuf,
    backup_path: PathBuf,
    max_size: u64,
}

impl Logger {
    pub fn new(log_dir: PathBuf, max_size: u64) -> Result<Self, std::io::Error> {
        std::fs::create_dir_all(&log_dir)?;
        let file_path = log_dir.join("tamtama.log");
        let backup_path = log_dir.join("tamtama.log.1");
        Ok(Self {
            file_path,
            backup_path,
            max_size,
        })
    }

    pub fn write_entry(&self, line: &str) -> std::io::Result<()> {
        if let Ok(meta) = std::fs::metadata(&self.file_path) {
            if meta.len() + line.len() as u64 > self.max_size {
                // R-41: rename replaces the backup in one step (Windows
                // included); deleting it first left no backup at all when the
                // rename then failed. If the rename fails anyway, the log is
                // emptied so it can never grow past its limit.
                if std::fs::rename(&self.file_path, &self.backup_path).is_err() {
                    std::fs::File::create(&self.file_path)?;
                }
            }
        }
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.file_path)?;
        file.write_all(line.as_bytes())?;
        file.flush()?;
        Ok(())
    }
}

static LOGGER: Mutex<Option<Logger>> = Mutex::new(None);

/// R-13: lines logged before `init` (the WebView2 flag warnings run before
/// Tauri has an app handle) wait here and are written once the log opens.
const MAX_PENDING_LINES: usize = 64;
static PENDING: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn keep_pending(pending: &mut Vec<String>, line: String) {
    if pending.len() < MAX_PENDING_LINES {
        pending.push(line);
    }
}

fn flush_pending(logger: &Logger, pending: &mut Vec<String>) {
    for line in pending.drain(..) {
        let _ = logger.write_entry(&line);
    }
}

/// The log folder inside the app-data folder. "Open logs folder" opens this
/// and nothing above it (R-50).
pub fn logs_dir(app_data: &std::path::Path) -> PathBuf {
    app_data.join("logs")
}

pub fn init<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    if let Ok(app_dir) = app.path().app_data_dir() {
        init_path(logs_dir(&app_dir));
    }
}

pub fn init_path(log_dir: PathBuf) {
    if let Ok(logger) = Logger::new(log_dir, MAX_LOG_SIZE) {
        if let Ok(mut guard) = LOGGER.lock() {
            // Lock order everywhere: LOGGER, then PENDING.
            if let Ok(mut pending) = PENDING.lock() {
                flush_pending(&logger, &mut pending);
            }
            *guard = Some(logger);
        }
    }
}

pub fn format_entry(now: time::OffsetDateTime, level: Level, msg: &str) -> String {
    let (year, month, day) = (now.year(), u8::from(now.month()), now.day());
    let (hour, minute, second, milli) = (now.hour(), now.minute(), now.second(), now.millisecond());
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}.{milli:03} [{level}] {msg}\n")
}

/// HSA-003: the one rolling-log argument authored by the network. Strip
/// every control character (F-09: not only CR/LF -- ESC sequences reach a
/// terminal that tails the log) and the invisible line, paragraph and bidi
/// characters, so a provider frame cannot forge or disguise log records, and
/// cap at the same 200-byte, char-boundary-safe limit the sync path applies
/// to provider bodies.
pub fn bounded_provider_detail(detail: &str) -> String {
    crate::ai::truncate_on_char_boundary(&printable_only(detail), 200)
}

/// Drops control characters and the invisible characters that move or hide
/// text (U+2028/2029 line breaks, bidi embeddings, overrides and isolates).
pub fn printable_only(text: &str) -> String {
    text.chars()
        .filter(|&c| {
            !c.is_control()
                && !matches!(c, '\u{2028}' | '\u{2029}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
        })
        .collect()
}

/// F-09: the content-free head of a provider frame parse error. serde quotes
/// the offending value ("invalid type: string \"...\"") and that value is
/// provider text, possibly a transcript fragment; only the error kind before
/// the first colon or quote reaches the log.
pub fn parse_error_kind(error: &str) -> String {
    let head: String = error
        .chars()
        .take_while(|&c| !matches!(c, ':' | '"' | '\'' | '`'))
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_'))
        .take(48)
        .collect();
    let head = head.trim();
    if head.is_empty() {
        "unparsed frame".to_string()
    } else {
        head.to_string()
    }
}

pub fn log(level: Level, msg: &str) {
    // Local wall-clock, not UTC: the log's reader is the user correlating
    // "when did my take fail" against their own clock. now_local fails on
    // platforms where the local offset is not sound to read; falling back to
    // UTC there keeps logging alive (the line is then simply UTC, as before).
    let now = time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
    let line = format_entry(now, level, msg);
    if let Ok(guard) = LOGGER.lock() {
        match *guard {
            Some(ref logger) => {
                let _ = logger.write_entry(&line);
            }
            None => {
                if let Ok(mut pending) = PENDING.lock() {
                    keep_pending(&mut pending, line.clone());
                }
            }
        }
    }
    #[cfg(debug_assertions)]
    eprint!("{line}");
}

pub fn info(msg: &str) {
    log(Level::Info, msg);
}

pub fn warn(msg: &str) {
    log(Level::Warn, msg);
}

pub fn error(msg: &str) {
    log(Level::Error, msg);
}

#[cfg(test)]
mod tests;
