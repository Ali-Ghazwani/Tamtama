//! HTTP plumbing: body limits, capped reads and the optional bearer header.

use super::errors::truncate_on_char_boundary;
use futures_util::StreamExt;

// F-12: response caps per purpose. The STT/text base URL is user-configurable,
// so a malicious or compromised provider host could otherwise return a
// response of unbounded size; parsed into a JSON tree it costs several times
// its wire size. A transcript of the longest allowed take (25 MB of audio) is
// well under 1 MB even as verbose JSON with segments.
pub(super) const TRANSCRIPTION_BODY_LIMIT: usize = 8 * 1024 * 1024;

pub(super) const CHAT_BODY_LIMIT: usize = 2 * 1024 * 1024;

pub(super) const MODELS_BODY_LIMIT: usize = 8 * 1024 * 1024;

/// An error body only feeds a 200-character message; the rest is dropped.
pub(super) const ERROR_BODY_LIMIT: usize = 64 * 1024;

/// Appends `chunk` to `buf`, erroring out as soon as the running total
/// exceeds `limit` rather than after the whole body has already been
/// buffered.
pub(super) fn push_capped(buf: &mut Vec<u8>, chunk: &[u8], limit: usize) -> Result<(), String> {
    buf.extend_from_slice(chunk);
    if buf.len() > limit {
        return Err(response_too_large(limit));
    }
    Ok(())
}

pub(super) fn response_too_large(limit: usize) -> String {
    format!(
        "The provider's response was too large (over {} MB).",
        limit / (1024 * 1024)
    )
}

/// Reads a response body up to `limit`, aborting the read as soon as the
/// running total is exceeded instead of buffering the whole thing first the
/// way `.text()`/`.json()` do. A declared length over the limit is refused
/// before any byte is read (F-12). The STT/text base URL is user-configurable,
/// so a malicious or compromised provider host could otherwise return a
/// response of unbounded size and exhaust memory.
pub(super) async fn read_capped_body(
    res: reqwest::Response,
    limit: usize,
) -> Result<String, String> {
    if res.content_length().is_some_and(|n| n > limit as u64) {
        return Err(response_too_large(limit));
    }
    let mut buf = Vec::new();
    let mut stream = res.bytes_stream();
    while let Some(chunk) = stream.next().await {
        // HSA-006 sibling: this error's Display can embed the full request
        // URL, and it reaches the renderer without passing network_error.
        let chunk = chunk.map_err(|e| truncate_on_char_boundary(&e.to_string(), 200))?;
        push_capped(&mut buf, &chunk, limit)?;
    }
    // Strict UTF-8 stays right (a JSON API answering in another encoding is a
    // provider fault worth refusing), but the byte-level serde error reads as
    // noise to a user comparing it against the provider's status page.
    String::from_utf8(buf)
        .map_err(|_| "the provider returned a non-UTF-8 response body".to_string())
}

/// The first `ERROR_BODY_LIMIT` bytes of an error response (F-12). The status
/// is already known, so a longer body or a broken stream just ends the read.
pub(super) async fn read_error_body(res: reqwest::Response) -> String {
    let mut buf = Vec::new();
    let mut stream = res.bytes_stream();
    while let Some(Ok(chunk)) = stream.next().await {
        let room = ERROR_BODY_LIMIT - buf.len();
        buf.extend_from_slice(&chunk[..chunk.len().min(room)]);
        if buf.len() >= ERROR_BODY_LIMIT {
            break;
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

/// A-008: the client's 120 s deadline also covered the upload, so a 25 MB
/// recording on a slow uplink timed out before the provider even had it. An
/// upload gets 60 s for the provider plus its size at 64 KB/s, never less
/// than the old 120 s.
pub(crate) fn upload_timeout(bytes: usize) -> std::time::Duration {
    const FLOOR_SECS: u64 = 120;
    const PROCESSING_SECS: u64 = 60;
    const UPLINK_BYTES_PER_SEC: u64 = 64 * 1024;
    let transfer = (bytes as u64).div_ceil(UPLINK_BYTES_PER_SEC);
    std::time::Duration::from_secs((PROCESSING_SECS + transfer).max(FLOOR_SECS))
}

/// R-43: a keyless local server gets no Authorization header at all; an
/// empty `Bearer ` is refused by some servers that need no key.
pub(super) trait OptionalBearer {
    fn optional_bearer(self, key: &str) -> Self;
}

impl OptionalBearer for reqwest::RequestBuilder {
    fn optional_bearer(self, key: &str) -> Self {
        let key = key.trim();
        if key.is_empty() {
            self
        } else {
            self.bearer_auth(key)
        }
    }
}
