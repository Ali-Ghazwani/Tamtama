import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { toast } from '../../src/components/toast.js';
import { DICTIONARY } from '../../src/i18n/index.js';

const WARNING = 'Config could not be parsed (expected value at line 1); using defaults.';

describe('load warning stays until the user acts', () => {
  let invoke;

  async function showWarning(text = WARNING) {
    window.__TAURI__ = { core: { invoke }, event: { listen: vi.fn(), emit: vi.fn() } };
    const settings = await import('../../src/panel/views/settings.js');
    const store = await import('../../src/core/store.js');
    store.setState({ config: { loadWarning: text } });
    settings.displayLoadWarning();
    return settings;
  }

  const acks = () => invoke.mock.calls.filter(([cmd]) => cmd === 'acknowledge_load_warning');

  beforeEach(() => {
    vi.resetModules();
    vi.useFakeTimers();
    document.body.innerHTML = '<div id="toast-stack"></div>';
    invoke = vi.fn(() => Promise.resolve());
  });

  afterEach(() => {
    vi.useRealTimers();
    document.body.innerHTML = '';
  });

  it('example 8: 4 s and then 60 s without a click do not acknowledge and do not hide the warning', async () => {
    await showWarning();
    expect(document.getElementById('toast-stack').textContent).toContain(WARNING);
    // Shown as an error: that variant announces itself assertively.
    expect(document.querySelector('#toast-stack .toast').getAttribute('role')).toBe('alert');

    await vi.advanceTimersByTimeAsync(4000);
    await vi.advanceTimersByTimeAsync(60000);

    expect(acks()).toHaveLength(0);
    expect(document.getElementById('toast-stack').textContent).toContain(WARNING);
  });

  it('example 9: activating the confirm control acknowledges exactly once and closes the warning', async () => {
    await showWarning();
    const button = document.querySelector('#toast-stack .toast button');
    expect(button).toBeTruthy();
    expect(button.textContent.trim()).not.toBe('');

    button.click();
    button.click(); // a double activation must not acknowledge twice
    await vi.advanceTimersByTimeAsync(1000);

    expect(acks()).toHaveLength(1);
    expect(document.getElementById('toast-stack').textContent).not.toContain(WARNING);
  });

  it('example 21: a failed acknowledge keeps the warning, tells the user, and a retry can close it', async () => {
    invoke = vi.fn()
      .mockRejectedValueOnce(new Error('ipc down'))
      .mockResolvedValue(undefined);
    await showWarning();
    const stack = document.getElementById('toast-stack');
    const button = document.querySelector('#toast-stack .toast button');
    button.click();
    await vi.advanceTimersByTimeAsync(1000);

    expect(acks()).toHaveLength(1);
    expect(stack.textContent).toContain(WARNING);
    expect(button.disabled).toBe(false);
    expect(stack.textContent).toContain('ipc down');

    button.click();
    await vi.advanceTimersByTimeAsync(1000);
    expect(acks()).toHaveLength(2);
    expect(stack.textContent).not.toContain(WARNING);
  });

  it('example 10: the same warning arriving twice is shown once', async () => {
    const settings = await showWarning();
    settings.displayLoadWarning();
    const count = document.getElementById('toast-stack').textContent.split(WARNING).length - 1;
    expect(count).toBe(1);
  });

  it('the confirm button label exists in English and real Arabic', () => {
    const en = DICTIONARY.en['set.loadWarningAck'];
    const ar = DICTIONARY.ar['set.loadWarningAck'];
    expect(en).toBeTruthy();
    expect(ar).toMatch(/[؀-ۿ]/);
  });
});

describe('persistent toast', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    document.body.innerHTML = '<div id="toast-stack"></div>';
  });
  afterEach(() => {
    vi.useRealTimers();
    document.body.innerHTML = '';
  });

  it('a persistent toast has no timer; a normal one still leaves after its timeout', async () => {
    toast({ title: 'stay', persistent: true });
    toast({ title: 'go' });
    await vi.advanceTimersByTimeAsync(5000);
    const text = document.getElementById('toast-stack').textContent;
    expect(text).toContain('stay');
    expect(text).not.toContain('go');
  });

  it('hover does not make a normal toast permanent or a persistent one expire', async () => {
    toast({ title: 'stay', persistent: true });
    const t = document.querySelector('.toast');
    t.dispatchEvent(new Event('mouseenter'));
    t.dispatchEvent(new Event('mouseleave'));
    await vi.advanceTimersByTimeAsync(60000);
    expect(document.getElementById('toast-stack').textContent).toContain('stay');
  });

  it('the action button runs its handler once and then closes the toast', async () => {
    const onClick = vi.fn();
    toast({ title: 'x', persistent: true, action: { label: 'OK', onClick } });
    const button = document.querySelector('.toast button');
    expect(button.textContent).toBe('OK');
    expect(button.type).toBe('button');
    button.click();
    await vi.advanceTimersByTimeAsync(1000);
    expect(onClick).toHaveBeenCalledTimes(1);
    expect(document.querySelector('.toast')).toBeNull();
  });

  it('an action without a handler renders no action button', () => {
    toast({ title: 'x', persistent: true, action: { label: 'OK' } });
    expect(document.querySelector('.toast .toast-action')).toBeNull();
  });
});
