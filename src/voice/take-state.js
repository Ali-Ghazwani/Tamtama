/**
 * What the engine knows about the take that is running (or just ran): mode
 * and language of the next take, "is a take in progress", the routing
 * decision, the command-take marker and the dock button's recording class.
 * Reads and writes only the shared state.
 */
import { normalizeLanguage } from '../components/context-menu.js';
import { el } from '../core/dom.js';
import { vs } from './state.js';

/**
 * Feature C: the take mode of a command's spoken instruction. Chosen per take
 * by the command shortcut only; never a dictation mode.
 */
export const COMMAND_MODE = 'command';

export function isCommandTake(take) {
  return vs.takeKinds.get(take) === COMMAND_MODE;
}

// FA-12: the mode reaches the provider pipeline as takeMode, so anything
// that is not a shipped mode falls back to raw instead of passing through.
export const VOICE_MODES = ['raw', 'rewrite', 'tech', 'structured'];

export function setVoiceMode(newMode) {
  vs.mode = VOICE_MODES.includes(newMode) ? newMode : 'raw';
}

export function getVoiceMode() {
  return vs.mode;
}

export function setVoiceLanguage(newLang) {
  vs.lang = normalizeLanguage(newLang);
}

export function isRecordingNow() {
  return Boolean(vs.recorder);
}

/**
 * True from the moment a take begins -- even mid-`getUserMedia`, before a
 * `MediaRecorder` exists -- until it fully stops. A toggle-mode press must
 * check this, not `isRecordingNow()`: `recorder` is only assigned after the
 * permission prompt resolves, so a quick stop press during that window would
 * otherwise read as "not recording" and be routed back into starting again.
 */
export function isTakeInProgress() {
  return Boolean(vs.recorder) || vs.startingCount > 0 || Boolean(vs.tailEndWait);
}

/**
 * Whether the take that is running (or just ran) was routed to the streaming
 * backend. F16-23: the widget arms its auto-stop from THIS, so both windows
 * cannot disagree about the take's routing.
 */
export function lastTakeUsedStreaming() {
  return vs.lastTakeStreaming;
}

export const TAP_MS = 300;

export function isTap(downAt, upAt, tapMs = TAP_MS) {
  return upAt - downAt < tapMs;
}

/** The id of the newest take (0 before the first). */
export function currentTakeId() {
  return vs.generation;
}

/** The dock button shows the recording state while a recorder is live. */
export function markDockRecording() {
  el('widget-circle-btn')?.classList.add('rec');
}

export function resetDock() {
  el('widget-circle-btn')?.classList.remove('rec');
}
