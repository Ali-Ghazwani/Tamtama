/**
 * Sizing and placing the OS window to match the pill: the measured widths per
 * state, the ring's larger window, and persisting the position the user dragged to.
 */
import { api } from '../core/api.js';
import { ws } from './state.js';
import { el } from '../core/dom.js';

const WIDGET_HEIGHT = 44; // recording / processing / done pill height

export const IDLE_SIZE = 50; // idle window: 32px mic-btn + hover halo/focus-ring clearance

const RING_WINDOW_WIDTH = 380; // wider than .mic-ring's own 190px so

const RING_WINDOW_HEIGHT = 260; // the .tip pills are not clipped

const MIN_PILL_WIDTH = 44; // .w.idle's own width; unrelated to the ring's window

function isRtl() {
  if (typeof document === 'undefined') return false;
  return (
    document.documentElement?.getAttribute('dir') === 'rtl' ||
    document.body?.getAttribute('dir') === 'rtl'
  );
}

/**
 * Sizes the OS window to the pill's own width.
 *
 * The widths used to be a hard-coded table. Expanded was listed at 260px while
 * its intrinsic width is 294px (7 buttons, 2 separators, 8 gaps, padding), and
 * .w carried overflow:hidden, so one control was silently cut off. Measuring
 * keeps the window and the pill in agreement whatever the contents are.
 */
export async function saveWidgetPosition() {
  // Never persist while the ring is expanded: the OS window currently sits at
  // the ring's displaced 380x260 origin, and the restore to the puck's real
  // origin only lands >=220ms after the ring-close animation. A blur fired
  // in that window (alt-tab, clicking any app) used to save the displaced
  // origin, so the next launch restored a position the user never chose --
  // repeated open->blur cycles walked the puck toward the screen edge until
  // it "disappeared".
  if (ws.currentState === 'expanded') return;
  const pos = await api.getWidgetPosition();
  if (pos && typeof pos.x === 'number' && typeof pos.y === 'number') {
    // Stamp the coordinate space the same way Rust's flush_widget_position
    // does. A fresh install has widgetPositionSpace ""; saving bare coords
    // leaves it empty and migrate_widget_coords would divide the position by
    // the scale factor again on the next launch (shrinking it on HiDPI).
    await api.saveConfig({
      general: {
        widgetX: pos.x,
        widgetY: pos.y,
        widgetPositionSpace: pos.space || 'logical',
      },
    });
  }
}

export async function syncWindowSize(state) {
  // Claimed BEFORE the await: the per-partial burst issues these synchronously,
  // so a check-after-apply would let every call in the burst through.
  if (state === 'idle' || state === 'expanded') {
    if (state === ws.appliedWindowState) return;
    ws.appliedWindowState = state;
  } else {
    const measured = Math.max(el('widget-root')?.scrollWidth ?? 0, MIN_PILL_WIDTH);
    const key = `${state}:${measured}`;
    if (key === ws.appliedWindowState) return;
    ws.appliedWindowState = key;
  }
  try {
    await applyWindowSize(state);
  } catch (err) {
    // The resize failed: forget it so the next request retries instead of
    // being deduped away as "already applied".
    ws.appliedWindowState = null;
    throw err;
  }
}

async function applyWindowSize(state) {
  const rtl = isRtl();

  if (state === 'expanded') {
    if (api.setWidgetRing) {
      await api.setWidgetRing(true, RING_WINDOW_WIDTH, RING_WINDOW_HEIGHT);
      return;
    }
  }

  // A safe no-op when the ring was never opened or is already closed, so this
  // one call covers every exit path from 'expanded' -- including a PTT
  // hotkey firing mid-open, which would otherwise strand the window at the
  // ring's off-centre origin.
  if (api.setWidgetRing) {
    await api.setWidgetRing(false, 0, 0);
  }

  if (state === 'idle') {
    if (api.setWidgetBounds) {
      await api.setWidgetBounds(IDLE_SIZE, IDLE_SIZE, rtl);
    } else {
      await api.setWidgetSize(IDLE_SIZE, IDLE_SIZE);
    }
    return;
  }
  const root = el('widget-root');
  if (!root) return;
  // Let the class and display changes lay out before measuring.
  await new Promise((resolve) => requestAnimationFrame(() => resolve()));
  const measured = Math.max(root.scrollWidth, Math.ceil(root.getBoundingClientRect().width));
  const targetWidth = Math.max(measured, MIN_PILL_WIDTH);
  if (api.setWidgetBounds) {
    await api.setWidgetBounds(targetWidth, WIDGET_HEIGHT, rtl);
  } else {
    await api.setWidgetSize(targetWidth, WIDGET_HEIGHT);
  }
}
