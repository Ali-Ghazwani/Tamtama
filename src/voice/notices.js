/**
 * Where a voice-engine message goes: user notices (toast or the control panel)
 * and the content-free delivery log line. No state of its own.
 */
import { api, emitTo } from '../core/api.js';
import { toast } from '../components/toast.js';

/**
 * Shows a notice wherever it can actually be seen.
 *
 * voice.js is imported by the widget. That window's toast stack is hidden, so
 * a local toast would draw into nothing. Forward the notice to the control
 * panel instead. Every toast this module raises goes through this, not
 * successToast/errorToast directly.
 */
export function notify(title, desc, variant = 'info') {
  const stack = document.getElementById('toast-stack');
  const visible = stack && !stack.hidden && stack.style.display !== 'none';
  if (visible) {
    toast({ title, desc, variant });
    return;
  }
  // H3: a name only main.js listens to. emit_to does not filter `Any`
  // listeners (a JS `listen` registers as `Any`), so a renderer notice on
  // 'tamtama://notice' reached the widget's own listener, which badges errors
  // and ends a live take. 'tamtama://notice' stays Rust-only (the widget's
  // pill is the only surface for those when the panel is hidden).
  emitTo(['main'], 'tamtama://panel-notice', { title, desc, variant }).catch(() => {});
}

/**
 * One bounded, content-free delivery flag to the Rust rolling log
 * (`deliver=paste ok`, `autoenter=off`, ...). Same contract as the auto-stop
 * engine diagnostics: numbers and tokens only, never transcript
 * text. Best-effort -- a logging failure must never touch delivery.
 */
export function logDelivery(line) {
  try {
    api.debugLog?.(line)?.catch?.(() => {});
  } catch (_) {}
}
