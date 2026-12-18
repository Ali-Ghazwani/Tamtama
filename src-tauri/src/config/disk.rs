//! Config files on disk: backups, temp files, leftovers and reads.

use super::keys::redact_key_literals;
use super::keys::KEY_SENTINEL;

/// Copies the config aside before a lossy load can be written over it, with
/// any API key value replaced by a fixed placeholder first.
///
/// This used to be a raw `fs::copy` of the file on disk. `dpapi::Unprotected::
/// Plaintext` exists precisely because installs that predate DPAPI sealing
/// wrote keys to disk unencrypted -- a raw copy carried that straight into
/// config.json.bak, a file this function never re-encrypts or prunes
/// afterward, and that `open_data_dir` ("Open data folder") then hands the
/// user's file browser unfiltered (e.g. during a support screen-share).
/// Redacting here removes any PLAINTEXT key value from the backup regardless
/// of whether it was ever sealed (F16-44: a sealed `dpapi:` blob is kept
/// verbatim -- it is bound to this Windows account on this machine, so the
/// .bak is useless to anyone else, while replacing it made a restored backup
/// unrecoverable for the user too), while keeping every other field intact
/// for diagnosing what was actually dropped from the original file.
///
/// Best effort: a failed backup must not stop the app from starting.
pub(super) fn back_up_valid(path: &std::path::Path, raw: &serde_json::Value) -> bool {
    let mut redacted = raw.clone();
    if let Some(ai) = redacted.get_mut("ai").and_then(|v| v.as_object_mut()) {
        for field in ["sttApiKey", "textApiKey"] {
            if let Some(v) = ai.get_mut(field) {
                // F16-44: redact plaintext only; a sealed blob survives as-is.
                if v.as_str()
                    .is_some_and(|s| !s.is_empty() && !crate::dpapi::looks_like_sealed_blob(s))
                {
                    *v = serde_json::Value::String(KEY_SENTINEL.to_string());
                }
            }
        }
    }
    // DSS-07: the copy exists to diagnose dropped settings, not to keep
    // dictated text. Clear recents and Reset never touched it, so transcripts
    // outlived both; leave them out of the copy entirely.
    if let Some(recents) = redacted.get_mut("recents") {
        *recents = serde_json::Value::Array(Vec::new());
    }
    // Feature B: the pending corrections are words from dictated text too.
    if let Some(pending) = redacted.pointer_mut("/voice/pendingCorrections") {
        *pending = serde_json::Value::Array(Vec::new());
    }
    if let Ok(text) = serde_json::to_string_pretty(&redacted) {
        return std::fs::write(path.with_extension("json.bak"), text).is_ok();
    }
    false
}

/// Temp saves being written right now, in this process. A purge must not
/// delete one from under a save (several `Settings` can share a directory in
/// tests, and a save in another thread is not covered by this one's lock).
pub(super) static IN_FLIGHT_TEMPS: std::sync::Mutex<Vec<std::path::PathBuf>> =
    std::sync::Mutex::new(Vec::new());

pub(super) struct InFlightTemp(std::path::PathBuf);

impl InFlightTemp {
    /// Creates the temp file and registers it under one lock, so a purge can
    /// never see the new file before it is marked in flight.
    pub(super) fn open(
        dir: Option<&std::path::Path>,
        target: &std::path::Path,
        ts: u128,
        pid: u32,
    ) -> Result<(Self, std::path::PathBuf, std::fs::File), String> {
        let mut paths = IN_FLIGHT_TEMPS.lock().unwrap_or_else(|e| e.into_inner());
        let (path, file) = open_exclusive_temp_json(dir, target, ts, pid)?;
        paths.push(path.clone());
        Ok((Self(path.clone()), path, file))
    }
}

impl Drop for InFlightTemp {
    fn drop(&mut self) {
        let mut paths = IN_FLIGHT_TEMPS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(at) = paths.iter().position(|p| p == &self.0) {
            paths.swap_remove(at);
        }
    }
}

pub(super) fn all_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// L7: the names this module itself produces for leftovers that can carry
/// dictated text or old settings: the unparseable-file snapshot
/// `config_<secs>.corrupt` and an interrupted save's `tmp_<ts>_<pid>_<n>.json`.
/// Exact shapes only, so nothing the user put next to config.json is touched.
pub(super) fn is_leftover_copy_name(name: &str) -> bool {
    if let Some(ts) = name
        .strip_prefix("config_")
        .and_then(|rest| rest.strip_suffix(".corrupt"))
    {
        return all_digits(ts);
    }
    is_temp_save_name(name)
}

/// An interrupted save's `tmp_<ts>_<pid>_<n>.json`.
pub(super) fn is_temp_save_name(name: &str) -> bool {
    if let Some(parts) = name
        .strip_prefix("tmp_")
        .and_then(|rest| rest.strip_suffix(".json"))
    {
        let fields: Vec<&str> = parts.split('_').collect();
        return fields.len() == 3 && fields.iter().all(|f| all_digits(f));
    }
    false
}

/// Deletes the files next to config.json whose names `matches` accepts,
/// except a temp save still in flight. Best effort: a stuck file is logged.
/// False when the sweep is skipped (see below).
pub(super) fn sweep_leftovers(path: &std::path::Path, matches: fn(&str) -> bool) -> bool {
    // Many unit tests keep their config straight in the system temp dir, where
    // other tests' snapshots and temp saves live side by side. Never sweep it.
    if cfg!(test) && path.parent() == Some(std::env::temp_dir().as_path()) {
        return false;
    }
    let in_flight = IN_FLIGHT_TEMPS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(dir) = path.parent() {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                if !matches(&name.to_string_lossy()) {
                    continue;
                }
                if in_flight.contains(&entry.path()) {
                    continue;
                }
                if let Err(e) = std::fs::remove_file(entry.path()) {
                    if e.kind() != std::io::ErrorKind::NotFound {
                        crate::log::warn(&format!(
                            "could not delete {}: {e}",
                            name.to_string_lossy()
                        ));
                    }
                }
            }
        }
    }
    true
}

/// L7: Clear recents and Reset deleted only the live file's transcripts, so a
/// `.corrupt` snapshot or an orphaned temp save kept them. Deletes those, and
/// empties `recents` in a `config.json.bak` written by an older build (current
/// builds already leave them out of the copy, DSS-07). Best effort: a stuck
/// file is logged, never fails the Clear. Callers hold `write_tx`, so no save
/// has a temp file in flight.
pub(super) fn purge_leftover_copies(path: &std::path::Path) {
    if !sweep_leftovers(path, is_leftover_copy_name) {
        return;
    }
    let bak = path.with_extension("json.bak");
    let Ok(text) = std::fs::read_to_string(&bak) else {
        return;
    };
    let scrubbed = serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|mut v| {
            let recents = v.get_mut("recents")?;
            if recents.as_array().is_some_and(|a| a.is_empty()) {
                return None;
            }
            *recents = serde_json::Value::Array(Vec::new());
            serde_json::to_string_pretty(&v).ok()
        });
    match scrubbed {
        Some(clean) => {
            if let Err(e) = std::fs::write(&bak, clean) {
                crate::log::warn(&format!(
                    "could not clear transcripts from config.json.bak: {e}"
                ));
            }
        }
        None => {
            // Nothing to scrub, or not JSON we can scrub: only the latter is
            // removed, since an unreadable copy cannot be shown to be clean.
            if serde_json::from_str::<serde_json::Value>(&text).is_err() {
                let _ = std::fs::remove_file(&bak);
            }
        }
    }
}

/// Saves an unparseable/corrupt config file with a timestamp without overwriting any valid .bak file.
/// Returns whether the snapshot was actually written, so the warning can
/// never claim a recovery copy that does not exist (FS-002).
pub(super) fn back_up_corrupt(path: &std::path::Path) -> bool {
    // Each parse failure creates a new, uniquely-timestamped copy and never
    // removed the previous one -- an unbounded number of them accumulate on
    // disk, each capable of carrying a legacy plaintext key from before it
    // was ever sealed. Prune the old ones before writing the new one, so at
    // most one survives at a time.
    if let Some(dir) = path.parent() {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if name.starts_with("config_") && name.ends_with(".corrupt") {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
    }
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let corrupt_name = format!("config_{}.corrupt", ts);
    let corrupt_path = path.with_file_name(corrupt_name);
    // Same reasoning that redacts the .bak in back_up_valid: "Open data
    // folder" hands the user's file browser this directory (support
    // screen-share), and a config that grew corrupt can still hold a legacy
    // plaintext key -- a pre-DPAPI install, or a key pasted straight into a
    // hand edit, then corrupted. The file cannot be parsed by definition, so
    // redact by pattern over the raw bytes instead of walking the JSON.
    // Lossy decoding is acceptable here: invalid sequences become U+FFFD in
    // a snapshot that exists for human diagnosis only.
    let raw = std::fs::read(path).unwrap_or_default();
    let redacted = redact_key_literals(&String::from_utf8_lossy(&raw));
    std::fs::write(&corrupt_path, redacted.as_bytes()).is_ok()
}

/// Reads a config file as text, dropping one leading U+FEFF. Editors and
/// PowerShell 5 write a BOM that `serde_json` rejects (B2). R-42: a UTF-16
/// file with its BOM (PowerShell 5's `Out-File` default) is decoded; any other
/// bytes that are not UTF-8 are read lossily, so they fail to parse and take
/// the `.corrupt` path instead of loading defaults with no snapshot.
pub(super) fn read_config_text(path: &std::path::Path) -> std::io::Result<String> {
    let bytes = std::fs::read(path)?;
    let text = decode_config_bytes(&bytes);
    Ok(match text.strip_prefix('\u{feff}') {
        Some(rest) => rest.to_string(),
        None => text,
    })
}

pub(super) fn decode_config_bytes(bytes: &[u8]) -> String {
    let utf16 = |rest: &[u8], le: bool| {
        let units: Vec<u16> = rest
            .chunks(2)
            .map(|pair| match (pair, le) {
                ([a, b], true) => u16::from_le_bytes([*a, *b]),
                ([a, b], false) => u16::from_be_bytes([*a, *b]),
                _ => 0xFFFD,
            })
            .collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => utf16(rest, true),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, false),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// Creates `<dir-or-target's-dir>/tmp_<ts>_<pid>_<attempt>.json` EXCLUSIVELY,
/// walking the attempt suffix (bounded) until a free name appears.
///
/// `File::create` would silently truncate a file already sitting at the
/// predictable `tmp_<ts>_<pid>` name -- planted by a racing writer or a
/// same-user process -- and the rename would then publish whatever that file
/// held or fail mid-swap. `create_new` refuses to touch an existing file.
pub(super) fn open_exclusive_temp_json(
    dir: Option<&std::path::Path>,
    target: &std::path::Path,
    ts: u128,
    pid: u32,
) -> Result<(std::path::PathBuf, std::fs::File), String> {
    for attempt in 0..32u32 {
        let name = format!("tmp_{}_{}_{}.json", ts, pid, attempt);
        let candidate = match dir {
            Some(p) => p.join(&name),
            None => target.with_file_name(&name),
        };
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => return Ok((candidate, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("Could not create a temporary config file: every attempt name already existed.".into())
}

/// F-74: antivirus scanners, indexers and sync clients open config.json for a
/// moment after every write; a rename onto it then fails with access denied
/// (5), a sharing violation (32) or a lock violation (33). Those clear on
/// their own, so retry with backoff (about 1.3 s in all) before giving up.
pub(super) fn rename_with_retry(
    from: &std::path::Path,
    to: &std::path::Path,
) -> std::io::Result<()> {
    const DELAYS_MS: [u64; 7] = [10, 20, 40, 80, 160, 320, 640];
    let mut delays = DELAYS_MS.iter();
    loop {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if matches!(e.raw_os_error(), Some(5 | 32 | 33)) => match delays.next() {
                Some(&ms) => std::thread::sleep(std::time::Duration::from_millis(ms)),
                None => return Err(e),
            },
            Err(e) => return Err(e),
        }
    }
}
