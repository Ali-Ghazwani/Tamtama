/**
 * Pure helpers that decide what each Overview status pill shows
 * (microphone, speech, text, output).
 */
import { KEY_CLEAR } from './key-fields.js';

/**
 * Where a take's text ends up. The paste restores the user's clipboard
 * afterwards, so only auto-copy leaves the text there.
 */
export function resolveOutputLabel(autoPaste, autoCopy, saveRecents = true) {
  if (autoPaste) return autoCopy ? 'dash.outputClipboardPaste' : 'dash.outputPaste';
  if (autoCopy) return 'dash.outputClipboard';
  return saveRecents ? 'dash.outputRecentOnly' : 'dash.outputNowhere';
}

/**
 * R-47: whether the mic answered in this window (the mic tester). Device
 * labels stay empty until a page has used the mic, so they cannot say
 * "ready" on their own.
 */
let micWorkedHere = false;

export function noteMicAccess(ok) {
  micWorkedHere = ok === true;
}

const hasInput = (devices) => Array.isArray(devices) && devices.some((d) => d.kind === 'audioinput');

/**
 * R-47: the microphone stage from the permission, whether an input device
 * exists at all (labelled or not), and whether the mic already worked.
 */
export function resolveMicPillState(devices, permissionState, micWorked = micWorkedHere) {
  if (permissionState === 'denied') {
    return { class: 'pill rec' };
  }
  const labeled = Array.isArray(devices) && devices.some((d) => d.kind === 'audioinput' && d.label);
  if (labeled || micWorked || (permissionState === 'granted' && hasInput(devices))) {
    return { class: 'pill ok' };
  }
  if (permissionState === 'granted') {
    return { class: 'pill rec' };
  }
  return { class: 'pill muted' };
}

export function resolveMicPillKey(permissionState, state, devices = null) {
  if (permissionState !== 'denied' && state?.class === 'pill rec' && devices && !hasInput(devices)) {
    return 'dash.noMic';
  }
  if (permissionState === 'denied' || state?.class === 'pill rec') {
    return 'dash.micDenied';
  }
  if (state?.class === 'pill ok') {
    return 'dash.ready';
  }
  return 'dash.micAllow';
}

/** R-43: mirrors config::url_is_loopback -- a server on this machine needs no key. */
export function isLoopbackUrl(url) {
  try {
    const host = new URL(String(url || '').trim()).hostname.toLowerCase();
    return host === 'localhost' || host === '[::1]' || /^127(\.\d{1,3}){3}$/.test(host);
  } catch {
    return false;
  }
}

export function resolveSttPillState(ai) {
  const key = ai?.sttApiKey;
  const hasKey = typeof key === 'string' && key.trim() !== '' && key !== KEY_CLEAR;
  if (!hasKey && !isLoopbackUrl(ai?.sttBaseUrl)) {
    return { class: 'pill muted', key: 'dash.notReady' };
  }
  return {
    class: 'pill ok',
    key: null,
    provider: ai?.sttProvider || 'Groq',
  };
}

/**
 * The Transform stage's key-presence state -- the same shape and rules as
 * resolveSttPillState. The Overview used to hardcode this stage's pill green
 * with a static "Groq" label, so the pipeline claimed a working transform
 * for a key that was never configured.
 */
export function resolveTextPillState(ai) {
  const key = ai?.textApiKey;
  const hasKey = typeof key === 'string' && key.trim() !== '' && key !== KEY_CLEAR;
  if (!hasKey && !isLoopbackUrl(ai?.textBaseUrl)) {
    return { class: 'pill muted', key: 'dash.notReady' };
  }
  return {
    class: 'pill ok',
    key: null,
    provider: ai?.textProvider || 'Groq',
  };
}
