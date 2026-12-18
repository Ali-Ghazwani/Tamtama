/**
 * The round mic button: pointer handling for click (toggle), right-click and
 * long-press (open the ring) and drag (move the window), plus closing the ring
 * from outside it.
 */
import { api } from '../core/api.js';
import { ws } from './state.js';
import { el } from '../core/dom.js';
import { handleRecordToggle } from './recording.js';
import { showExpandedState, showIdleState } from './view.js';

// F16-M4-02: 4 px swallowed ordinary click jitter on the 50x50 pill; each
// jittery click entered the OS drag loop, where Tauri's start_dragging is
// known (Windows) to eat pointerup/click and toggle focus. 8 px is comfortably
// above click jitter and still an effortless drag.
const DRAG_START_THRESHOLD_PX = 8;

// A press older than this never met its click (long-press, cancel, keyboard
// click later): forwarding it would drain the whole pre-roll (DSS-03).
const MAX_ICON_PRESS_AGE_MS = 1500;

/** The round mic button: click toggles, right-click or long-press opens the ring, drag moves the window. */
export function bindIconInteractions() {
  // Circle mic button interactions
  const circleBtn = el('widget-circle-btn');
  let isPointerDown = false;
  let startX = 0;
  let startY = 0;
  let hasDragged = false;

  const toggleRing = () => {
    if (ws.currentState === 'expanded') {
      showIdleState();
    } else if (ws.currentState === 'idle') {
      showExpandedState();
    }
  };

  const cancelLongPress = () => {
    if (ws.longPressTimer) {
      clearTimeout(ws.longPressTimer);
      ws.longPressTimer = null;
    }
  };

  if (circleBtn) {
    circleBtn.addEventListener('pointerdown', (e) => {
      if (e.button !== 0) return;
      if (api.captureActiveTarget) {
        api.captureActiveTarget().catch(() => {});
      }
      isPointerDown = true;
      hasDragged = false;
      // The click fires on mouse-UP; the take's pre-roll reaches back to here.
      ws.iconPressedAt = performance.now();
      startX = e.screenX;
      startY = e.screenY;

      // Touch/pen only -- desktop opens the ring on contextmenu instead
      // (the unpublished mic-ring design brief, step 50).
      if (e.pointerType !== 'mouse') {
        ws.longPressed = false;
        ws.longPressTimer = setTimeout(() => {
          ws.longPressed = true;
          toggleRing();
        }, 450);
      }
    });

    ['pointerup', 'pointerleave', 'pointercancel'].forEach((ev) => {
      circleBtn.addEventListener(ev, cancelLongPress);
    });
    // No click follows these, and pointerup (which does precede its click)
    // must keep the press time, so only leave/cancel drop it (DSS-03).
    ['pointerleave', 'pointercancel'].forEach((ev) => {
      circleBtn.addEventListener(ev, () => {
        ws.iconPressedAt = null;
      });
    });

    window.addEventListener('pointermove', (e) => {
      if (!isPointerDown || hasDragged) return;
      const dx = e.screenX - startX;
      const dy = e.screenY - startY;
      if (Math.hypot(dx, dy) > DRAG_START_THRESHOLD_PX) {
        hasDragged = true;
        isPointerDown = false;
        cancelLongPress();
        // Dragging while the ring is open would otherwise be undone by
        // set_widget_ring's exact-origin restore on close -- immediate so
        // that restore actually lands before the drag does, not ~220ms into
        // it once the bounce animation would otherwise finish.
        if (ws.currentState === 'expanded') {
          showIdleState({ immediate: true });
        }
        try {
          api.startDragging().catch(() => {});
        } catch (_) {}
      }
    });

    window.addEventListener('pointerup', () => {
      isPointerDown = false;
    });

    circleBtn.addEventListener('click', async (e) => {
      if (ws.longPressed) {
        // The release that ends a long-press must not also register as a
        // click, or the long-press-to-open would immediately record too
        // (the unpublished mic-ring design brief, step 52).
        ws.longPressed = false;
        ws.iconPressedAt = null;
        return;
      }
      const stale = ws.iconPressedAt !== null && performance.now() - ws.iconPressedAt > MAX_ICON_PRESS_AGE_MS;
      const pressedAt = stale ? undefined : (ws.iconPressedAt ?? undefined);
      ws.iconPressedAt = null;
      if (hasDragged) {
        hasDragged = false;
        return;
      }
      e.stopPropagation();
      if (api.captureActiveTarget) {
        api.captureActiveTarget().catch(() => {});
      }
      await handleRecordToggle(pressedAt);
    });

    circleBtn.addEventListener('contextmenu', (e) => {
      e.preventDefault();
      ws.iconPressedAt = null;
      toggleRing();
    });
  }

  // The mic's own contextmenu handler above already prevents the native
  // menu there; this catches every other right-click in the widget window,
  // replacing the suppression createContextMenu used to provide as a side
  // effect before its call was removed below.
  document.addEventListener('contextmenu', (e) => {
    e.preventDefault();
  });

  // Closing the ring from outside it (the unpublished mic-ring design brief, step 54).
  document.addEventListener('pointerdown', (e) => {
    if (ws.currentState !== 'expanded') return;
    const ring = el('mic-ring');
    if (ring && !ring.contains(e.target)) {
      showIdleState();
    }
  });
}
