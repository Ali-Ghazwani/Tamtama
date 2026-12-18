/**
 * Microphone ownership: the one live capture stream the engine keeps warm
 * between takes, its acquisition race (epoch), and the track-ended hook.
 */
import { t } from '../i18n/index.js';
import { getUserMediaWithin } from '../audio/mic-access.js';
import { vs } from './state.js';
import { logDelivery } from './notices.js';

export const MIC_CONSTRAINTS = {
  audio: {
    echoCancellation: false,
    autoGainControl: false,
    noiseSuppression: false,
  },
};

function liveTracks(s) {
  return (s?.getTracks?.() || []).filter((t) => t.readyState !== 'ended');
}

export function setMicEndedHandler(fn) {
  vs.micEndedHandler = typeof fn === 'function' ? fn : () => {};
}

export function hasLiveMic() {
  return liveTracks(vs.stream).length > 0;
}

function watchTrackLifecycle(acquired) {
  for (const track of acquired.getTracks?.() || []) {
    if (track.__bpvWatched) continue;
    try {
      track.__bpvWatched = true;
      track.addEventListener('ended', () => {
        logDelivery('mic ended');
        try {
          vs.micEndedHandler();
        } catch (_) {}
      });
    } catch (_) {}
  }
}

async function applyMicConstraintsBelt(target) {
  for (const track of target.getAudioTracks?.() || []) {
    try {
      await track.applyConstraints({
        echoCancellation: false,
        autoGainControl: false,
        noiseSuppression: false,
      });
    } catch (_) {}
    try {
      const s = track.getSettings?.() || {};
      logDelivery(`warm ec=${s.echoCancellation ? 1 : 0} agc=${s.autoGainControl ? 1 : 0} ns=${s.noiseSuppression ? 1 : 0}`);
    } catch (_) {}
  }
}

export async function ensureLiveStream() {
  if (liveTracks(vs.stream).length) return vs.stream;
  if (!vs.acquirePromise) {
    vs.acquirePromise = getUserMediaWithin(MIC_CONSTRAINTS, t('voice.micTimeout')).finally(() => {
      vs.acquirePromise = null;
    });
  }
  const epochAtRequest = vs.acquireEpoch;
  const acquired = await vs.acquirePromise;
  if (vs.acquireEpoch !== epochAtRequest) {
    acquired?.getTracks?.().forEach((tr) => {
      try { tr.stop(); } catch (_) {}
    });
    return vs.stream;
  }
  if (liveTracks(vs.stream).length) {
    if (acquired && acquired !== vs.stream) {
      acquired.getTracks?.().forEach((tr) => {
        try { tr.stop(); } catch (_) {}
      });
    }
    return vs.stream;
  }
  vs.stream = acquired;
  // A-025: a first acquisition can carry the platform's default processing —
  // the known first-stream constraints class — so re-assert the constraints
  // once per session and log what actually settled.
  try { await applyMicConstraintsBelt(acquired); } catch (_) {}
  watchTrackLifecycle(acquired);
  return vs.stream;
}

/** Open the mic ahead of a press so the first words of a take are not lost. */
export async function warmMicrophone() {
  try {
    const warmed = await ensureLiveStream();
    logDelivery(warmed ? 'warm=ok' : 'warm=none');
    return warmed;
  } catch {
    logDelivery('warm=failed');
    return null;
  }
}

export function releaseMicrophone() {
  vs.acquireEpoch += 1;
  vs.acquirePromise = null;
  vs.stream?.getTracks?.().forEach((tr) => {
    try { tr.stop(); } catch (_) {}
  });
  vs.stream = null;
}
