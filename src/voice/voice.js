/**
 * Voice panel and push-to-talk controller for Tamtama.
 *
 * The dictation engine's public face. The engine lives in sibling modules
 * (state, mic, take-state, status, start, finish, stop, stream, delivery,
 * carry, clipboard, command, notices); this file wires the host handlers
 * (initVoice) and re-exports the API the widget and the tests use.
 */
import { listen } from '../core/api.js';
import { getState } from '../core/store.js';
import { normalizeLanguage } from '../components/context-menu.js';
import { vs } from './state.js';
import { refreshVoiceStatus } from './status.js';

export { CLIPBOARD_RESTORE_DELAY_MS, copyTextToClipboard } from './clipboard.js';
export {
  MIC_CONSTRAINTS,
  hasLiveMic,
  releaseMicrophone,
  setMicEndedHandler,
  warmMicrophone,
} from './mic.js';
export { startRecording } from './start.js';
export { refreshVoiceStatus } from './status.js';
export {
  cancelTake,
  cancelTapTake,
  invalidateDelivery,
  stopRecording,
} from './stop.js';
export {
  TAP_MS,
  currentTakeId,
  getVoiceMode,
  isRecordingNow,
  isTakeInProgress,
  isTap,
  lastTakeUsedStreaming,
  setVoiceLanguage,
  setVoiceMode,
} from './take-state.js';

/**
 * F-10: matches MAX_TYPED_TEXT_CHARS in window/inject.rs. A longer take is
 * never typed key by key; it stays on the clipboard.
 */
const MAX_TYPED_TEXT_CHARS = 20_000;
// The delivery module reads the cap from the shared state; it stays 0 (typing
// refused) until this module, which owns the number, has set it.
vs.maxTypedTextChars = MAX_TYPED_TEXT_CHARS;

export function initVoice(handlers = {}) {
  vs.onTranscribed = handlers.onTranscribed || vs.onTranscribed;
  vs.onError = handlers.onError || vs.onError;
  vs.onDeliveryFailed = handlers.onDeliveryFailed || vs.onDeliveryFailed;
  vs.onStream = handlers.onStream || vs.onStream;
  vs.onPartial = handlers.onPartial || vs.onPartial;
  vs.onStreamDied = handlers.onStreamDied || null;
  vs.onDeliveryBusy = handlers.onDeliveryBusy || null;
  vs.onAudioStartFailed = handlers.onAudioStartFailed || null;
  vs.getAudioEngine = handlers.getAudioEngine || vs.getAudioEngine;
  vs.ensureAudioEngine = handlers.ensureAudioEngine || vs.ensureAudioEngine;
  const cfg = getState().config;
  vs.lang = normalizeLanguage(cfg?.voice?.defaultLang || 'auto');
  vs.mode = cfg?.voice?.defaultMode || 'raw';

  // F16-08: PTT is routed through tamtama://ptt so the widget state machine owns
  // all recording-UI state. The old direct keydown/keyup handlers opened a
  // second getUserMedia per keypress and leaked the first stream because they
  // bypassed the widget's requestStartRecording guard. F19: the dead
  // `{action}`-shaped listener (no emitter ever sent that shape) is deleted —
  // the widget's own listener owns the PTT contract, including the tap filter.
  listen('tamtama://config', () => { refreshVoiceStatus(); });

  listen('tamtama://stt-partial', (event) => {
    const text = typeof event === 'string'
      ? event
      : (typeof event?.text === 'string' ? event.text : (typeof event?.payload?.text === 'string' ? event.payload.text : (typeof event?.payload === 'string' ? event.payload : '')));
    if (vs.recorder && vs.streamActive && text) {
      vs.onPartial(text);
    }
  });

  refreshVoiceStatus();
}
