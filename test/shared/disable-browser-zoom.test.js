import { describe, it, expect, afterEach } from 'vitest';
import { readFileSync } from 'node:fs';
import { installBrowserZoomBlock } from '../../src/core/disable-browser-zoom.js';

const MAIN = readFileSync('src/panel/main.js', 'utf8');
const WIDGET = readFileSync('src/widget/widget.js', 'utf8');
const MENU = readFileSync('src/menu/menu.js', 'utf8');

describe('browser page-zoom is blocked like a desktop app', () => {
  let uninstall;

  afterEach(() => {
    uninstall?.();
    uninstall = undefined;
  });

  it('prevents Ctrl+= / Ctrl+- / Ctrl+0 and Ctrl+wheel, not Ctrl+C', () => {
    uninstall = installBrowserZoomBlock(window);

    const zoomIn = new KeyboardEvent('keydown', {
      ctrlKey: true,
      code: 'Equal',
      key: '=',
      bubbles: true,
      cancelable: true,
    });
    window.dispatchEvent(zoomIn);
    expect(zoomIn.defaultPrevented).toBe(true);

    const zoomOut = new KeyboardEvent('keydown', {
      ctrlKey: true,
      code: 'Minus',
      key: '-',
      bubbles: true,
      cancelable: true,
    });
    window.dispatchEvent(zoomOut);
    expect(zoomOut.defaultPrevented).toBe(true);

    const reset = new KeyboardEvent('keydown', {
      ctrlKey: true,
      code: 'Digit0',
      key: '0',
      bubbles: true,
      cancelable: true,
    });
    window.dispatchEvent(reset);
    expect(reset.defaultPrevented).toBe(true);

    const copy = new KeyboardEvent('keydown', {
      ctrlKey: true,
      code: 'KeyC',
      key: 'c',
      bubbles: true,
      cancelable: true,
    });
    window.dispatchEvent(copy);
    expect(copy.defaultPrevented).toBe(false);

    const wheel = new WheelEvent('wheel', {
      ctrlKey: true,
      deltaY: 120,
      bubbles: true,
      cancelable: true,
    });
    window.dispatchEvent(wheel);
    expect(wheel.defaultPrevented).toBe(true);
  });

  it('is installed in the control panel, widget, and tray menu', () => {
    for (const src of [MAIN, WIDGET, MENU]) {
      expect(src).toMatch(/installBrowserZoomBlock/);
    }
  });
});
