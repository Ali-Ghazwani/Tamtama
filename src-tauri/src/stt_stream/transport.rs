//! WebSocket plumbing: bounded sends, failure breakers, close reasons and URLs.

use super::limits::CANCEL_GRACE_TIMEOUT;
use super::limits::MAX_INBOUND_FRAME_BYTES;
use futures_util::{Sink, SinkExt};
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message;

/// F-11: the WebSocket library's own limits. Its defaults (16 MiB frames,
/// 64 MiB messages) buffered a hostile provider's oversized frame in full
/// before the app's 1 MiB check above could refuse it; with these it refuses
/// on the frame header, before reading the payload.
pub(crate) fn ws_config() -> tokio_tungstenite::tungstenite::protocol::WebSocketConfig {
    tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default()
        .max_frame_size(Some(MAX_INBOUND_FRAME_BYTES))
        .max_message_size(Some(MAX_INBOUND_FRAME_BYTES))
}

/// FS-706 (seventh-pass review): two consecutive failed keepalive sends
/// (>= KEEPALIVE_INTERVAL apart) mean the socket is gone; a single failure
/// may be transient backpressure. The counter lived inline in the select
/// loop with no test reach; extracting it gives the trip/reset contract the
/// same unit-testable shape as ChunkDropBreaker.
#[derive(Default)]
pub(super) struct KeepaliveBreaker {
    consecutive: u32,
}

impl KeepaliveBreaker {
    pub(super) const TRIP_AFTER: u32 = 2;

    pub(super) fn record_send(&mut self) {
        self.consecutive = 0;
    }

    /// The session-killing reason on the trip send, else None.
    pub(super) fn record_failure(&mut self, backend_id: &str) -> Option<String> {
        self.consecutive += 1;
        if self.consecutive >= Self::TRIP_AFTER {
            Some(format!(
                "{backend_id} WebSocket connection lost (keepalive send failed)."
            ))
        } else {
            None
        }
    }
}

/// X-5: an abnormal close, in the provider's words: its close code and
/// reason text (bounded). None when there is no close frame, and for 1000
/// (normal) and 1001 (going away), which end a drain cleanly.
pub(crate) fn abnormal_close_reason(
    id: &str,
    frame: Option<&tokio_tungstenite::tungstenite::protocol::CloseFrame>,
) -> Option<String> {
    let frame = frame?;
    let code = u16::from(frame.code);
    if matches!(code, 1000 | 1001) {
        return None;
    }
    let detail = crate::log::bounded_provider_detail(frame.reason.as_str());
    Some(if detail.is_empty() {
        format!("{id} closed the connection ({code}).")
    } else {
        format!("{id} closed the connection ({code}: {detail}).")
    })
}

/// X-5, DG-2: the text of a failed WebSocket handshake. A refused upgrade
/// (`Error::Http`) carries the provider's reason in Deepgram's `dg-error`
/// header or in the body; tungstenite's own Display drops both.
pub(crate) fn connect_error_text(error: &tokio_tungstenite::tungstenite::Error) -> String {
    use tokio_tungstenite::tungstenite::Error;
    let Error::Http(response) = error else {
        return error.to_string();
    };
    let status = response.status();
    let detail = response
        .headers()
        .get("dg-error")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
        .or_else(|| {
            response
                .body()
                .as_deref()
                .map(|body| String::from_utf8_lossy(body).into_owned())
        })
        .map(|d| crate::log::bounded_provider_detail(d.trim()))
        .filter(|d| !d.is_empty());
    match detail {
        Some(detail) => format!("HTTP {status}: {detail}"),
        None => format!("HTTP {status}"),
    }
}

/// F-77: the WebSocket form of a configured base. http(s) becomes ws(s), and
/// a query or fragment is dropped (the save path refuses them; a hand-edited
/// file is stripped on load) so the path or parameters a backend appends next
/// cannot land inside one. A base without a web scheme is taken as a host and
/// gets wss.
pub(crate) fn ws_base_url(base: &str) -> String {
    let base = base.trim();
    if let Ok(mut url) = url::Url::parse(base) {
        let ws_scheme = match url.scheme() {
            "https" | "wss" => Some("wss"),
            "http" | "ws" => Some("ws"),
            _ => None,
        };
        if let Some(scheme) = ws_scheme {
            if url.set_scheme(scheme).is_ok() {
                url.set_query(None);
                url.set_fragment(None);
                return url.as_str().trim_end_matches('/').to_string();
            }
        }
    }
    let host_and_path = base.split(['?', '#']).next().unwrap_or("");
    format!("wss://{}", host_and_path.trim_end_matches('/'))
}

/// F-13: bound on one WebSocket send. A provider that stops reading fills
/// the TCP window and `ws.send` never returns; every other arm of the loop
/// (cancel, finish, the idle watchdog) waits behind it.
pub(crate) const WS_SEND_TIMEOUT: Duration = Duration::from_secs(5);

/// Why a bounded send failed.
#[derive(Debug)]
pub(crate) enum SendFailure {
    TimedOut,
    Failed(tokio_tungstenite::tungstenite::Error),
}

impl std::fmt::Display for SendFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TimedOut => write!(f, "send timed out after {}s", WS_SEND_TIMEOUT.as_secs()),
            Self::Failed(e) => write!(f, "{e}"),
        }
    }
}

/// `ws.send` bounded by `WS_SEND_TIMEOUT` (F-13).
pub(crate) async fn send_bounded<S>(ws: &mut S, msg: Message) -> Result<(), SendFailure>
where
    S: Sink<Message, Error = tokio_tungstenite::tungstenite::Error> + Unpin,
{
    match tokio::time::timeout(WS_SEND_TIMEOUT, ws.send(msg)).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => Err(SendFailure::Failed(e)),
        Err(_) => Err(SendFailure::TimedOut),
    }
}

/// `ws.close()` bounded by `CANCEL_GRACE_TIMEOUT` (F-13): the close frame is
/// a send too, and a wedged socket must not hold the loop on its way out.
pub(crate) async fn close_bounded<S>(ws: &mut S)
where
    S: Sink<Message, Error = tokio_tungstenite::tungstenite::Error> + Unpin,
{
    let _ = tokio::time::timeout(CANCEL_GRACE_TIMEOUT, ws.close()).await;
}

/// F-13: two audio sends in a row that time out mean the provider stopped
/// reading. A plain send error keeps the old drop-and-continue behaviour.
#[derive(Default)]
pub(super) struct AudioSendBreaker {
    consecutive_timeouts: u32,
}

impl AudioSendBreaker {
    pub(super) const TRIP_AFTER: u32 = 2;

    pub(super) fn record_send(&mut self) {
        self.consecutive_timeouts = 0;
    }

    pub(super) fn record_failure(
        &mut self,
        failure: &SendFailure,
        backend_id: &str,
    ) -> Option<String> {
        if !matches!(failure, SendFailure::TimedOut) {
            return None;
        }
        self.consecutive_timeouts += 1;
        (self.consecutive_timeouts >= Self::TRIP_AFTER)
            .then(|| format!("{backend_id} stopped accepting audio (send timed out)."))
    }
}
