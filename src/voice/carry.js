/**
 * M8 supersede rules: which takes were merely replaced (their text is
 * carried and pasted in front of the newer take) versus cancelled, plus
 * the helpers that read the carried queue and the takes' target windows.
 */
import { t, errorText } from '../i18n/index.js';
import { vs } from './state.js';
import { logDelivery, notify } from './notices.js';
import { isTakeInProgress } from './take-state.js';

export function isSuperseded(take) {
  return take !== vs.generation && take > vs.cancelledUpTo;
}

/**
 * R-06: a take that a newer one replaced failed. The running take keeps its
 * pill, so the error goes to the panel and, once nothing runs, the pill.
 */
export function reportSupersededFailure(take, err) {
  if (!isSuperseded(take)) return;
  logDelivery('deliver=superseded-failed');
  const message = t('voice.earlierTakeFailed', { error: errorText(err) });
  notify(message, '', 'error');
  vs.onDeliveryFailed(message);
}

/** The newest take is still recording or waiting for its text. */
export function newerTakeInFlight() {
  return isTakeInProgress() || vs.pendingTakes.has(vs.generation);
}

/** Text of superseded takes, oldest first, and the takes it came from; empties the list. */
export function takeCarried() {
  const taken = vs.carried;
  vs.carried = [];
  return { text: taken.map((c) => c.text).join(' '), takes: taken.flatMap((c) => c.takes || [c.take]) };
}

/**
 * R-03: the window auto-Enter must match for text from these takes. null when
 * no take knows its window (the backend then uses its own capture); 0 -- no
 * Enter -- when the takes started in different windows.
 */
export async function enterTargetFor(takes) {
  const hwnds = await Promise.all(takes.map((take) => vs.takeTargets.get(take) || null));
  const known = hwnds.filter((h) => typeof h === 'number');
  if (!known.length) return null;
  const first = known[0];
  return known.length === hwnds.length && known.every((h) => h === first) ? first : 0;
}

/**
 * Feature A: a rule's auto-Enter overrides the global switch. Text joined
 * from takes whose apps disagree gets no Enter.
 */
export function autoEnterFor(takes, cfg) {
  const fallback = Boolean(cfg?.general?.autoEnter);
  const own = takes.map((take) => vs.takeApps.get(take)?.autoEnter ?? null);
  if (own.every((v) => v === null)) return fallback;
  const values = own.map((v) => (v === null ? fallback : v));
  return values.every((v) => v === values[0]) ? values[0] : false;
}
