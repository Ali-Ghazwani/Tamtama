/**
 * L14: getUserMedia with a deadline. A driver that never answers used to
 * leave a take (or the mic tester) waiting forever. The permission prompt is
 * answered in Rust (window/webview2.rs), so no user decision is cut short.
 * A stream that arrives after the deadline is stopped, never leaked.
 */
const MIC_ACCESS_TIMEOUT_MS = 10000;

export function getUserMediaWithin(constraints, timeoutMessage, ms = MIC_ACCESS_TIMEOUT_MS) {
  return new Promise((resolve, reject) => {
    let settled = false;
    const timer = setTimeout(() => {
      settled = true;
      const err = new Error(timeoutMessage);
      err.name = 'TimeoutError';
      reject(err);
    }, ms);
    navigator.mediaDevices.getUserMedia(constraints).then(
      (stream) => {
        if (settled) {
          stream?.getTracks?.().forEach((track) => {
            try { track.stop(); } catch (_) {}
          });
          return;
        }
        settled = true;
        clearTimeout(timer);
        resolve(stream);
      },
      (err) => {
        if (settled) return;
        settled = true;
        clearTimeout(timer);
        reject(err);
      },
    );
  });
}
