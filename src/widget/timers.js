/**
 * Clearing the pill's timers: every state transition starts from here so no
 * timer of the previous state survives into the next.
 */
import { ws } from './state.js';

export function clearTimers() {
  if (ws.processingTimeoutTimer) {
    clearTimeout(ws.processingTimeoutTimer);
    ws.processingTimeoutTimer = null;
  }
  if (ws.autoFoldTimer) {
    clearTimeout(ws.autoFoldTimer);
    ws.autoFoldTimer = null;
  }
  if (ws.recordingTimer) {
    clearInterval(ws.recordingTimer);
    ws.recordingTimer = null;
  }
  if (ws.partialTimeoutTimer) {
    clearTimeout(ws.partialTimeoutTimer);
    ws.partialTimeoutTimer = null;
  }
  clearTranscriptSilenceTimer();
  clearFirstPartialWatchdog();
  ws.partialActive = false;
}

/** Clears the transcript-activity auto-stop timer (F14-01). */
export function clearTranscriptSilenceTimer() {
  if (ws.transcriptSilenceTimer) {
    clearTimeout(ws.transcriptSilenceTimer);
    ws.transcriptSilenceTimer = null;
  }
}

export function clearFirstPartialWatchdog() {
  if (ws.firstPartialTimer) {
    clearTimeout(ws.firstPartialTimer);
    ws.firstPartialTimer = null;
  }
}
