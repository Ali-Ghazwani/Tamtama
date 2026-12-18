import { describe, it, expect, beforeEach, afterEach } from 'vitest';
import { readFileSync } from 'node:fs';
import { toast, successToast, errorToast } from '../../src/components/toast.js';

const INDEX_HTML = readFileSync('src/index.html', 'utf8');

describe('toast notifications', () => {
  let stack;

  beforeEach(() => {
    stack = document.createElement('div');
    stack.id = 'toast-stack';
    document.body.appendChild(stack);
  });

  afterEach(() => {
    document.body.innerHTML = '';
  });

  describe('XSS prevention', () => {
    it('renders title as plain text, not parsed HTML', () => {
      toast({ title: '<img src=x onerror=alert(1)>' });
      const titleEl = stack.querySelector('.tt');
      expect(titleEl.textContent).toBe('<img src=x onerror=alert(1)>');
      expect(titleEl.innerHTML).toBe('&lt;img src=x onerror=alert(1)&gt;');
    });

    it('renders desc as plain text, not parsed HTML', () => {
      toast({ title: 'Error', desc: '<script>alert(2)</script>' });
      const descEl = stack.querySelector('.td');
      expect(descEl.textContent).toBe('<script>alert(2)</script>');
      expect(descEl.innerHTML).toBe('&lt;script&gt;alert(2)&lt;/script&gt;');
    });

    it('renders merged sentinel as plain text', () => {
      toast({ title: 'Error', desc: 'Some settings could not be read and kept their defaults: (merge). A sanitized copy of the previous settings (obsolete keys removed, plaintext API keys redacted) was written to config.json.bak.' });
      const descEl = stack.querySelector('.td');
      expect(descEl.textContent).toContain('(merge)');
      expect(descEl.innerHTML).not.toContain('<merge>');
    });
  });

  describe('one live region per toast', () => {
    it('the stack itself is not a live region', () => {
      // The stack carried role="status" aria-live="polite" AND every child
      // carries its own role: two nested live regions announced each toast
      // twice, and the container's polite region downgraded an error child's
      // assertive role.
      const stackTag = INDEX_HTML.match(/<div[^>]*id="toast-stack"[^>]*>/)?.[0] || '';
      expect(stackTag).not.toBe('');
      expect(stackTag).not.toContain('role=');
      expect(stackTag).not.toContain('aria-live');
    });

    it('each toast carries its own live role', () => {
      successToast('Saved', 'All changes persisted');
      const ok = stack.querySelector('.toast');
      expect(ok.getAttribute('role')).toBe('status');
      expect(ok.getAttribute('aria-live')).toBe('polite');

      errorToast('Failed', 'Network unreachable');
      const err = stack.querySelector('.toast.error');
      expect(err.getAttribute('role')).toBe('alert');
    });
  });

  describe('basic rendering', () => {
    it('renders success variant with check icon', () => {
      successToast('Saved', 'All changes persisted');
      expect(stack.children.length).toBe(1);
      expect(stack.querySelector('.toast')).toBeTruthy();
      expect(stack.querySelector('.tt').textContent).toBe('Saved');
    });

    it('renders error variant with X icon', () => {
      errorToast('Failed', 'Network unreachable');
      const toastEl = stack.querySelector('.toast');
      expect(toastEl).toBeTruthy();
      expect(toastEl.classList.contains('error')).toBe(true);
      expect(stack.querySelector('.td').textContent).toBe('Network unreachable');
    });

    it('does not render when toast-stack is absent', () => {
      document.body.innerHTML = '';
      // Should not throw
      expect(() => toast({ title: 'Test' })).not.toThrow();
    });
  });
});
