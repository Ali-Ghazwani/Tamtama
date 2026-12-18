/**
 * Toast notifications for Tamtama.
 */

import { t as tr } from '../i18n/index.js';
import { el } from '../core/dom.js';


/** 4.4: older toasts give way so the stack never covers the page. */
export const MAX_TOASTS = 3;

/**
 * `persistent: true` keeps the toast until the user acts: no auto-dismiss
 * timer, no hover logic. 4.4: an error is always persistent (it may need
 * reading twice), every toast has a close button after its action, Esc inside
 * a toast closes it, and keyboard focus pauses the timer like the pointer. `action: { label, onClick }` adds one button; the
 * toast closes after `onClick` finishes. If `onClick` returns a promise the
 * toast stays (button re-enabled) when it rejects, so a failed action is not
 * presented as done.
 */
export function toast({
  title,
  desc = '',
  timeout = 4000,
  variant = 'info',
  persistent = false,
  action = null,
} = {}) {
  const stack = el('toast-stack');
  if (!stack) return;
  const sticky = persistent || variant === 'error';
  const shown = [...stack.querySelectorAll('.toast:not(.toast-exit)')];
  for (const old of shown.slice(0, Math.max(0, shown.length - MAX_TOASTS + 1))) {
    old.classList.add('toast-exit');
    setTimeout(() => old.remove(), 250);
  }

  const t = document.createElement('div');
  t.className = `toast ${variant}`;
  // Errors announce assertively; everything else politely. Without a role the
  // whole stack's single live region read every toast as silence.
  if (variant === 'error') {
    t.setAttribute('role', 'alert');
  } else {
    t.setAttribute('role', 'status');
    t.setAttribute('aria-live', 'polite');
  }

  const iconSvg = variant === 'success'
    ? '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round"><polyline points="20 6 9 17 4 12"/></svg>'
    : variant === 'error'
    ? '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>'
    : '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round"><circle cx="12" cy="12" r="10"/><line x1="12" y1="16" x2="12" y2="12"/><line x1="12" y1="8" x2="12.01" y2="8"/></svg>';

  // Use textContent for user-supplied strings to prevent XSS.
  // iconSvg is hardcoded and safe; title and desc are not.
  t.innerHTML = `<div class="t-ic">${iconSvg}</div>`;
  const content = document.createElement('div');
  const titleEl = document.createElement('div');
  titleEl.className = 'tt';
  titleEl.textContent = title || '';
  content.appendChild(titleEl);
  if (desc) {
    const descEl = document.createElement('div');
    descEl.className = 'td';
    descEl.textContent = desc;
    content.appendChild(descEl);
  }
  if (action && typeof action.onClick === 'function') {
    const button = document.createElement('button');
    button.type = 'button';
    button.className = 'btn toast-action';
    button.textContent = action.label || '';
    button.addEventListener('click', async () => {
      // A disabled button ignores clicks, so a double activation cannot run
      // the handler twice while the first call is still in flight.
      button.disabled = true;
      try {
        await action.onClick();
      } catch {
        button.disabled = false;
        return;
      }
      scheduleHide();
    });
    content.appendChild(button);
  }
  t.appendChild(content);
  const close = document.createElement('button');
  close.type = 'button';
  close.className = 'toast-close';
  close.setAttribute('aria-label', tr('a11y.close'));
  close.innerHTML = '<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" aria-hidden="true"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>';
  close.addEventListener('click', () => scheduleHide());
  t.appendChild(close);
  t.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') {
      e.stopPropagation();
      scheduleHide();
    }
  });

  stack.appendChild(t);

  // Force reflow to trigger entry animation
  t.offsetHeight;
  t.classList.add('toast-show');

  // Hover pauses the auto-dismiss so a pointer sitting on the toast (reading
  // the description) does not have it vanish underneath.
  let remaining = timeout;
  let startedAt = Date.now();
  let hideTimer = sticky ? null : setTimeout(scheduleHide, remaining);

  function scheduleHide() {
    clearTimeout(hideTimer);
    if (t.classList.contains('toast-exit')) return;
    t.classList.remove('toast-show');
    t.classList.add('toast-exit');
    setTimeout(() => t.remove(), 250);
  }
  function pauseHide() {
    clearTimeout(hideTimer);
    remaining = Math.max(0, remaining - (Date.now() - startedAt));
  }
  function resumeHide() {
    // Still hovered or focused: stay paused until both have left.
    if (t.matches(':hover') || t.contains(document.activeElement)) return;
    clearTimeout(hideTimer);
    startedAt = Date.now();
    hideTimer = setTimeout(scheduleHide, remaining);
  }
  if (!sticky) {
    t.addEventListener('mouseenter', pauseHide);
    t.addEventListener('mouseleave', resumeHide);
    t.addEventListener('focusin', pauseHide);
    t.addEventListener('focusout', (e) => {
      if (!t.contains(e.relatedTarget)) resumeHide();
    });
  }
}

export function successToast(title, desc = '') {
  toast({ title, desc, variant: 'success' });
}

export function errorToast(title, desc = '') {
  toast({ title, desc, variant: 'error' });
}
