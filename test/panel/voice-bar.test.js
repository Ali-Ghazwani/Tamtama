import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';
import { voiceFile, voiceSource } from '../voice/voice-source.js';

const HTML = readFileSync('src/index.html', 'utf8');
const CSS = [
  readFileSync('src/styles.css', 'utf8'),
  readFileSync('src/styles/widget.css', 'utf8'),
].join('\n');
const VOICE = voiceSource();
const MAIN = readFileSync('src/panel/main.js', 'utf8');

describe('the voice surface layout and elements', () => {
  it('keeps current pipeline and settings surface reachable', () => {
    for (const id of [
      'page-overview', 'page-voice', 'page-appearance', 'page-about',
      'stage-mic-val', 'stt-conn-pill', 'text-conn-pill',
      'cfg-stt-provider', 'cfg-text-provider', 'cfg-stt-key', 'cfg-text-key',
      'recent-list', 'recent-empty', 'savebar-voice',
      'rail-theme-toggle',
    ]) {
      expect(HTML, `#${id} must exist in index.html`).toContain(`id="${id}"`);
    }
  });

  it('has removed legacy dead ids (dead-code elimination)', () => {
    for (const id of [
      'voice-btn', 'voice-lbl', 'vpanel', 'vp-text', 'vp-processed-side', 'vp-processed',
      'lang-seg', 'mode-seg', 'target-sel', 'vp-close', 'vp-cancel', 'vp-rerecord', 'send-btn',
      'onb-ovl', 'onboard', 'onb-key',
    ]) {
      expect(HTML, `#${id} should have been removed`).not.toContain(`id="${id}"`);
    }
  });

  it('only looks up element ids that exist in the widget window', () => {
    const widget = readFileSync('src/widget.html', 'utf8');
    const ids = [
      ...VOICE.matchAll(/\bel\(\s*['"]([^'"]+)['"]\s*\)/g),
      ...VOICE.matchAll(/getElementById\(\s*['"]([^'"]+)['"]\s*\)/g),
    ].map((m) => m[1]);
    expect(ids.length).toBeGreaterThan(0);
    const missing = [...new Set(ids)].filter((id) => !widget.includes(`id="${id}"`));
    expect(missing).toEqual([]);
  });

  it('keeps voice module without readonly transcript lock', () => {
    expect(VOICE).not.toMatch(/readOnly/);
  });

  it('defaults the microphone pill to Allow microphone, not API Key Needed', () => {
    const mic = HTML.match(/<span class="pill[^"]*" id="stage-mic-pill">[\s\S]*?<\/span>\s*<\/div>/);
    expect(mic?.[0]).toMatch(/data-i18n="dash\.micAllow"/);
    expect(mic?.[0]).not.toMatch(/data-i18n="dash\.notReady"/);
  });

  it('warmMicrophone has no readiness gate of its own; the widget gates it on a known key (H1)', () => {
    const mic = voiceFile('mic.js');
    const warm = mic.slice(
      mic.indexOf('export async function warmMicrophone'),
      mic.indexOf('export function releaseMicrophone'),
    );
    expect(warm).toContain('warmMicrophone');
    expect(warm).not.toMatch(/if\s*\(\s*!(?:vs\.)?ready\s*\)/);
  });

  it('startRecording still opens the live stream on the PTT gesture', () => {
    const src = voiceFile('start.js');
    const start = src.slice(src.indexOf('export async function startRecording'));
    expect(start).toMatch(/ensureLiveStream\(/);
  });

  it('still refuses to start a take when voice is not ready', () => {
    const src = voiceFile('start.js');
    const start = src.slice(
      src.indexOf('export async function startRecording'),
      src.indexOf('startingCount += 1'),
    );
    expect(start).toMatch(/if\s*\(\s*!vs\.ready\s*\)/);
  });

  it('opens Voice & AI when a missing-key setup event arrives', () => {
    expect(MAIN).toMatch(/listen\('tamtama:\/\/setup'/);
    expect(MAIN).toMatch(/switchPage\('voice'\)/);
  });

  it('does not keep unused voice-dock wrappers', () => {
    expect(CSS).not.toContain('.voice-dock');
    expect(CSS).not.toContain('.voice-panel');
    expect(CSS).not.toContain('.vwrap');
  });
});
