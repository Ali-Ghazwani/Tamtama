/**
 * The capsule's live level meter: a persistent analyser tapped off the shared
 * engine and the render loop that moves the bars.
 */
import { ws } from './state.js';
import { el } from '../core/dom.js';

export function startAudioMetering(analyser) {
  stopAudioMetering();
  ws.widgetLevelHistory = new Array(10).fill(0);
  ws.widgetLastPushTime = Date.now();
  const wave = el('capsule-wave');
  const bars = wave ? wave.querySelectorAll('i') : [];

  if (!analyser || typeof window === 'undefined') return;

  try {
    const dataArray = new Uint8Array(analyser.fftSize);

    const render = () => {
      if (ws.currentState !== 'recording') return;
      try {
        analyser.getByteTimeDomainData(dataArray);
      } catch (_) {
        // F31: a stale analyser from a replaced engine can throw per frame;
        // stop metering instead of spinning on the exception.
        stopAudioMetering();
        return;
      }
      let sum = 0;
      for (let i = 0; i < dataArray.length; i++) {
        const v = (dataArray[i] - 128) / 128;
        sum += v * v;
      }
      const rms = Math.sqrt(sum / dataArray.length);
      const level = Math.min(1, rms * 5.5);

      const now = Date.now();
      if (now - ws.widgetLastPushTime >= 70) {
        ws.widgetLastPushTime = now;
        ws.widgetLevelHistory.push(level);
        if (ws.widgetLevelHistory.length > 10) ws.widgetLevelHistory.shift();

        if (bars && bars.length >= 10) {
          bars.forEach((bar, idx) => {
            const l = ws.widgetLevelHistory[idx] || 0;
            const h = Math.round(5 + l * 19);
            bar.style.height = `${h}px`;
          });
        }
      }
      ws.widgetMeterAnimId = requestAnimationFrame(render);
    };
    render();
  } catch (err) {
    console.warn('Microphone metering failed in widget:', err);
  }
}

/**
 * The persistent level-meter analyser, tapped off the shared auto-stop
 * engine's source. Created once; reused by every take (per-take AudioContexts
 * are what starved the mic stream for later takes -- see the engine comment).
 */
export function getMeterAnalyser() {
  // F31: the cached analyser belongs to the engine it was created from. A
  // rewarm replaces the engine, and the old context's analyser then feeds
  // silence (or throws) to the meter — key the cache to the engine instance.
  if (ws.widgetAnalyser && ws.widgetAnalyserEngine === ws.autoStopEngine) return ws.widgetAnalyser;
  if (!ws.autoStopEngine) return null;
  ws.widgetAnalyser = ws.autoStopEngine.createAnalyserTap();
  ws.widgetAnalyserEngine = ws.autoStopEngine;
  return ws.widgetAnalyser;
}

export function stopAudioMetering() {
  if (ws.widgetMeterAnimId) {
    cancelAnimationFrame(ws.widgetMeterAnimId);
    ws.widgetMeterAnimId = null;
  }
  // The analyser itself stays (it is a persistent tap on the engine); only
  // the render loop stops. A failed take must not hand an ended stream to the
  // next metering start.
  ws.widgetActiveStream = null;
  const wave = el('capsule-wave');
  if (wave) {
    wave.querySelectorAll('i').forEach((b) => {
      b.style.height = '6px';
    });
  }
}
