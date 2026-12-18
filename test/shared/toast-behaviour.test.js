// 4.4: errors stay until closed, every toast has a close button after its
// action, Esc closes a focused toast, focus pauses the timer, and at most
// three toasts show at once.
import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { toast, errorToast, successToast, MAX_TOASTS } from '../../src/components/toast.js';

const live = () => [...document.querySelectorAll('#toast-stack .toast:not(.toast-exit)')];

describe('toast behaviour', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    document.body.innerHTML = '<div id="toast-stack"></div>';
  });
  afterEach(() => {
    vi.useRealTimers();
    document.body.innerHTML = '';
  });

  it('an error stays until the user closes it', () => {
    errorToast('Failed', 'why');
    vi.advanceTimersByTime(60_000);
    expect(live()).toHaveLength(1);
    live()[0].querySelector('.toast-close').click();
    vi.advanceTimersByTime(300);
    expect(document.querySelectorAll('.toast')).toHaveLength(0);
  });

  it('a success still closes on its own', () => {
    successToast('Saved');
    vi.advanceTimersByTime(4_500);
    expect(document.querySelectorAll('.toast')).toHaveLength(0);
  });

  it('the close button is named and comes after the action', () => {
    toast({ title: 'x', action: { label: 'Undo', onClick: () => {} } });
    const buttons = [...live()[0].querySelectorAll('button')];
    expect(buttons.map((b) => b.className)).toEqual(['btn toast-action', 'toast-close']);
    expect(buttons[1].getAttribute('aria-label')).toBeTruthy();
  });

  it('Esc inside a toast closes it', () => {
    toast({ title: 'x', persistent: true });
    const close = live()[0].querySelector('.toast-close');
    close.focus();
    close.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    expect(live()).toHaveLength(0);
  });

  it('keyboard focus pauses the timer until it leaves', () => {
    toast({ title: 'x', timeout: 1000 });
    const close = live()[0].querySelector('.toast-close');
    close.focus();
    vi.advanceTimersByTime(5_000);
    expect(live()).toHaveLength(1);
    close.blur();
    vi.advanceTimersByTime(1_100);
    expect(live()).toHaveLength(0);
  });

  it(`at most ${MAX_TOASTS} show; the oldest gives way`, () => {
    for (let i = 1; i <= 5; i++) toast({ title: `t${i}`, persistent: true });
    expect(live().map((t) => t.querySelector('.tt').textContent)).toEqual(['t3', 't4', 't5']);
  });
});
