import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';
import { voiceSource } from '../voice/voice-source.js';

const INDEX_HTML = readFileSync('src/index.html', 'utf8');
const WIDGET_HTML = readFileSync('src/widget.html', 'utf8');
const CONTROLS_CSS = readFileSync('src/styles/controls.css', 'utf8');
const MAIN_JS = readFileSync('src/panel/main.js', 'utf8');
const VOICE_JS = voiceSource();
const TRAY_RS = readFileSync('src-tauri/src/tray.rs', 'utf8');

describe('UI regression guards', () => {
  it('every aria-label in index.html has data-i18n-aria on the same tag', () => {
    const tags = INDEX_HTML.match(/<[^>]*aria-label="[^"]*"[^>]*>/g) || [];
    const missing = tags.filter((tag) => !tag.includes('data-i18n-aria='));
    expect(missing).toEqual([]);
  });

  it('every aria-label in widget.html has data-i18n-aria on the same tag', () => {
    const tags = WIDGET_HTML.match(/<[^>]*aria-label="[^"]*"[^>]*>/g) || [];
    const missing = tags.filter((tag) => !tag.includes('data-i18n-aria='));
    expect(missing).toEqual([]);
  });

  it('toggles rec on #widget-circle-btn', () => {
    expect(VOICE_JS).toMatch(/el\('widget-circle-btn'\)\?\.classList\.add\('rec'\)/);
    expect(VOICE_JS).toMatch(/el\('widget-circle-btn'\)\?\.classList\.remove\('rec'\)/);
  });

  it('select focus ring uses :focus-visible', () => {
    expect(CONTROLS_CSS).toMatch(/\.select select:focus-visible\s*\{/);
  });

  it('stops a getUserMedia stream that resolves after stopMicTester', () => {
    expect(MAIN_JS).toMatch(/if \(!micTestStarting\) \{\s*micTestStream\.getTracks\(\)/);
  });

  it('tray right-click calls show_menu', () => {
    expect(TRAY_RS).toContain('window::show_menu_at');
  });

  it('does not declare a config tray that would duplicate the Rust one', () => {
    const conf = readFileSync('src-tauri/tauri.conf.json', 'utf8');
    expect(conf).not.toMatch(/"trayIcon"\s*:/);
    expect(TRAY_RS).toMatch(/\.icon\(/);
    expect(TRAY_RS).toContain('TrayIconBuilder::with_id("tamtama-tray")');
  });

  // The advanced-fields switch pin was removed (2026-09-10): the switch
  // was deleted entirely (the model/base-URL fields are always visible now),
  // and an a11y labelling guard for a control that no longer exists pins
  // nothing. The generic aria-label/data-i18n-aria checks above still cover
  // every control that remains.
});
