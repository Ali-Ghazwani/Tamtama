//! Timeouts and size caps shared by the streaming transports.

use std::time::Duration;

pub const MAX_AUDIO_BYTES: usize = 25 * 1024 * 1024;

/// Bound for sending a Finish/Cancel command into the session channel
/// (F5-03a). The channel holds 256 chunks; a loop wedged inside `ws.send`
/// never drains it, so an unbounded send would park the command forever —
/// BEFORE the 20s result timeout in `stt_stream_finish` ever started.
pub const CMD_SEND_TIMEOUT: Duration = Duration::from_secs(5);

/// Bound on the graceful window `stt_stream_cancel` gives the loop task to
/// run its `ws.close()` arm before the abort recovery fires. The loop's
/// cancel arm is a close-frame exchange — sub-second against any reachable
/// provider — so anything still running after this is wedged, not slow.
pub const CANCEL_GRACE_TIMEOUT: Duration = Duration::from_secs(2);

/// Hard ceiling on the finish drain, measured from the moment the empty
/// finalize frame is sent (F6-01). Inbound frames extend the wait (see the
/// `finish_drain_gap` local in `run_stream_loop`); the drain itself stays
/// bounded no matter how chatty the server is, and the whole finish command
/// is ≈25 s stacked worst-case (the 5 s `CMD_SEND_TIMEOUT` send plus the
/// 20 s result timeout below).
pub const FINISH_DRAIN_TOTAL_CAP: Duration = Duration::from_secs(8);

/// Keepalive interval: send keepalive at least every 10 s to maintain active WS.
pub const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(10);

/// Bound on a live-socket-but-silent stream. Deliberately generous: healthy
/// providers send nothing while the user pauses to think (endpoint detection
/// emits at segment boundaries, not continuously), so this is a dead-server
/// backstop, NOT a silence detector — the frontend transcript auto-stop owns
/// silence UX. The fast path is keepalive send failures (below).
pub const READ_IDLE_TIMEOUT: Duration = Duration::from_secs(180);

/// F16-20: inbound transcript budget. Outbound audio is capped at 25 MB;
/// inbound text had no app-level cap at all, so a user-configured provider
/// host could grow finals/hypothesis without bound for the take's duration.
pub const MAX_INBOUND_FRAME_BYTES: usize = 1024 * 1024;

pub const MAX_INBOUND_TOTAL_BYTES: usize = 8 * 1024 * 1024;
