//! Windows DPAPI at-rest encryption for API keys.
//!
//! `CryptProtectData` with the default (per-user) scope plus a fixed
//! per-app entropy blob (FS-905): the blob can only be decrypted by the
//! same Windows account on the same machine. The entropy separates these
//! blobs from every other DPAPI user and defeats generic no-entropy
//! dumpers, but it is a published constant, not a secret (HSA-001): a
//! same-user process that targets this app can extract it and unseal.
//! DPAPI's boundary is the account, not the process.
//!
//! `try_protect` and `try_unprotect` are the paths `config.rs` uses: they report
//! failure instead of silently falling back to plaintext (which wrote the key to
//! disk unencrypted) or to an empty string (which erased a key that was merely
//! unreadable on this machine). The infallible `protect`/`unprotect` wrappers are
//! kept for callers that only need best effort.

use zeroize::{Zeroize, Zeroizing};

const PREFIX: &str = "dpapi:";

/// Prefix-only check, kept for the test-only `is_protected`. Production code
/// that keeps a value on trust uses `looks_like_sealed_blob`.
#[cfg(test)]
pub fn is_sealed(value: &str) -> bool {
    value.starts_with(PREFIX)
}

/// Strict shape of a blob this module writes: the prefix and then one or more
/// base64 characters, nothing else. `is_sealed` only checks the prefix, so a
/// plaintext key that merely starts with `dpapi:` passes it. Use this one
/// wherever a value is kept verbatim on trust (backups, snapshots, salvage).
pub fn looks_like_sealed_blob(value: &str) -> bool {
    value.strip_prefix(PREFIX).is_some_and(|b64| {
        !b64.is_empty()
            && b64
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=')
    })
}

#[cfg(test)]
pub static FORCE_SEAL_FAILURE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Serializes every test that toggles `FORCE_SEAL_FAILURE` or performs a save
/// that reaches the sealing path (the flag is process-global and cargo runs
/// tests in parallel). Lives beside the flag it guards so both the config and
/// dpapi test modules hold the same mutex.
#[cfg(test)]
pub(crate) static SEAL_TEST_GUARD: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)] // only `try_protect`, itself test-only, calls this
pub fn is_protected(value: &str) -> bool {
    is_sealed(value)
}

#[cfg(windows)]
mod imp {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB,
    };

    /// F19: `from_raw_parts` requires a valid, non-null pointer even for a
    /// zero length, so every unmarshal goes through this guard — a null
    /// pbData with a nonzero length (or any surprising shape) becomes None
    /// instead of UB.
    fn unmarshal_out(out: &CRYPT_INTEGER_BLOB) -> Option<Vec<u8>> {
        if out.cbData == 0 {
            return Some(Vec::new());
        }
        if out.pbData.is_null() {
            return None;
        }
        Some(unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec() })
    }

    /// FS-905: fixed per-app entropy on every seal/unseal. Not a secret --
    /// its job is separation: without it, ANY process running as the same
    /// user on the same machine could CryptUnprotectData the stored key
    /// blobs. Blobs sealed before this entropy existed fail
    /// `Unprotected::Failed` on load; the user re-enters the key once (the
    /// preserved-blob warning path in config.rs).
    const APP_ENTROPY: &[u8] = b"Tamtama/v1 key seal entropy";

    fn entropy_blob() -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB {
            cbData: APP_ENTROPY.len() as u32,
            pbData: APP_ENTROPY.as_ptr() as *mut u8,
        }
    }

    pub fn protect(plain: &[u8]) -> Option<Vec<u8>> {
        unsafe {
            let input = CRYPT_INTEGER_BLOB {
                cbData: plain.len() as u32,
                pbData: plain.as_ptr() as *mut u8,
            };
            let entropy = entropy_blob();
            let mut out = CRYPT_INTEGER_BLOB::default();
            CryptProtectData(&input, None, Some(&entropy), None, None, 0, &mut out).ok()?;
            let bytes = unmarshal_out(&out)?;
            let _ = LocalFree(HLOCAL(out.pbData as *mut _));
            Some(bytes)
        }
    }

    pub fn unprotect(blob: &[u8]) -> Option<Vec<u8>> {
        unsafe {
            let input = CRYPT_INTEGER_BLOB {
                cbData: blob.len() as u32,
                pbData: blob.as_ptr() as *mut u8,
            };
            let entropy = entropy_blob();
            let mut out = CRYPT_INTEGER_BLOB::default();
            CryptUnprotectData(&input, None, Some(&entropy), None, None, 0, &mut out).ok()?;
            let bytes = unmarshal_out(&out)?;
            // LocalFree does not clear memory -- the decrypted key would
            // otherwise linger in freed heap, recoverable from a crash dump,
            // until something else happens to overwrite it. write_volatile
            // in a loop (not a slice::fill, which the optimizer is free to
            // elide as dead since nothing reads it back before the free) is
            // the same technique dedicated zeroing crates use.
            for i in 0..out.cbData as isize {
                std::ptr::write_volatile(out.pbData.offset(i), 0);
            }
            let _ = LocalFree(HLOCAL(out.pbData as *mut _));
            Some(bytes)
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn protect(_plain: &[u8]) -> Option<Vec<u8>> {
        None
    }
    pub fn unprotect(_blob: &[u8]) -> Option<Vec<u8>> {
        None
    }
}

/// Encrypts a secret for storage.
/// Prefer [`try_protect`]: on failure this returns the plaintext unchanged,
/// which is only safe when the caller does not write the result to disk.
#[cfg(test)] // best-effort wrapper; only exercised by the tests below
pub fn protect(plain: &str) -> String {
    try_protect(plain).unwrap_or_else(|_| plain.to_string())
}

/// Decrypts a stored secret. A plaintext value passes through untouched.
/// Prefer [`try_unprotect`]: this collapses a decrypt failure to an empty string.
#[cfg(test)] // best-effort wrapper; only exercised by the tests below
pub fn unprotect(stored: &str) -> String {
    match try_unprotect(stored) {
        Unprotected::Plaintext(v) | Unprotected::Decrypted(v) => v,
        Unprotected::Failed => String::new(),
    }
}

/// What a stored key turned out to be.
#[derive(Debug, Clone, PartialEq)]
pub enum Unprotected {
    /// No `dpapi:` prefix: an unencrypted value written by an older build.
    Plaintext(String),
    /// Decrypted successfully.
    Decrypted(String),
    /// A `dpapi:` blob this account or machine cannot decrypt. The caller must
    /// keep the original bytes: overwriting them destroys a recoverable key.
    Failed,
}

/// Decrypts a stored secret, distinguishing "empty" from "could not decrypt".
pub fn try_unprotect(stored: &str) -> Unprotected {
    let Some(b64) = stored.strip_prefix(PREFIX) else {
        return Unprotected::Plaintext(stored.to_string());
    };
    let Some(raw_blob) = unbase64(b64) else {
        return Unprotected::Failed;
    };
    // F16-74: the ciphertext blob is zeroed on drop; the plaintext bytes below
    // even more so -- they are the API key.
    let blob = Zeroizing::new(raw_blob);
    let Some(plain) = imp::unprotect(&blob) else {
        return Unprotected::Failed;
    };
    match String::from_utf8(plain) {
        Ok(text) => Unprotected::Decrypted(text),
        // F16-74: impossible for a blob this module sealed (it seals UTF-8
        // strings); a foreign or corrupted blob may differ. The error owns the
        // decrypted buffer -- take it back and zero it before drop instead of
        // leaving key-shaped bytes in freed heap.
        Err(e) => {
            let mut bytes = e.into_bytes();
            bytes.zeroize();
            Unprotected::Failed
        }
    }
}

/// Encrypts a secret, reporting failure instead of falling back to plaintext.
#[cfg(test)] // the sealing path uses `seal_fresh_plaintext`; this is a test helper
pub fn try_protect(plain: &str) -> Result<String, String> {
    if plain.is_empty() || is_protected(plain) {
        return Ok(plain.to_string());
    }
    match imp::protect(plain.as_bytes()) {
        Some(blob) => Ok(format!("{PREFIX}{}", base64(&blob))),
        None => Err("Windows could not encrypt the key (DPAPI unavailable).".to_string()),
    }
}

/// Encrypts a secret known to be fresh plaintext, ignoring any resemblance
/// to the `dpapi:` prefix.
///
/// `config.rs::seal_key` is the only caller, and it only ever reaches here
/// with a value the user just typed or pasted this session -- an unchanged
/// key never gets this far (see `KEY_SENTINEL`), so there is no legitimate
/// case where this input is already a sealed blob. Using `try_protect`
/// there let a key that happened to literally start with "dpapi:" -- a
/// user's own text, not a real blob -- pass through unencrypted onto disk,
/// where it then failed to decrypt on the next load.
pub fn seal_fresh_plaintext(plain: &str) -> Result<String, String> {
    if plain.is_empty() {
        return Ok(String::new());
    }
    #[cfg(test)]
    if FORCE_SEAL_FAILURE.load(std::sync::atomic::Ordering::SeqCst) {
        return Err("forced seal failure for test".into());
    }
    match imp::protect(plain.as_bytes()) {
        Some(blob) => Ok(format!("{PREFIX}{}", base64(&blob))),
        None => Err("Windows could not encrypt the key (DPAPI unavailable).".to_string()),
    }
}

fn base64(data: &[u8]) -> String {
    // The wire format is RFC 4648 §4 (standard alphabet, `=` padding), which is
    // exactly what this crate's STANDARD engine emits. The hand-rolled encoder
    // used to duplicate that logic here, right beside the encryption code --
    // custom formatting code adjacent to a secret is the kind of place a
    // future edit could quietly diverge. One implementation, the crate's.
    use base64::{engine::general_purpose, Engine as _};
    general_purpose::STANDARD.encode(data)
}

fn unbase64(text: &str) -> Option<Vec<u8>> {
    // Only ever decodes values this module sealed itself (standard, padded,
    // no line breaks), so the strict STANDARD decode is correct here.
    use base64::{engine::general_purpose, Engine as _};
    general_purpose::STANDARD.decode(text).ok()
}

#[cfg(test)]
mod tests;
