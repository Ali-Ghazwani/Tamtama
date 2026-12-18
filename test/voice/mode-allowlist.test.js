import { readFileSync } from 'node:fs';
import { describe, it, expect } from 'vitest';
import { setVoiceMode, getVoiceMode } from '../../src/voice/voice.js';

const MOD_RS = readFileSync('src-tauri/src/window/mod.rs', 'utf8');

describe('the dictation mode is allowlisted at both ends', () => {
  it('setVoiceMode passes shipped modes and falls back to raw for anything else', () => {
    for (const mode of ['raw', 'rewrite', 'tech', 'structured']) {
      setVoiceMode(mode);
      expect(getVoiceMode()).toBe(mode);
    }
    // F19: 'technical' was a dead alias — no producer emitted it; it now
    // falls back to raw like every other unknown.
    for (const junk of [undefined, '', '<script>alert(1)</script>', '../../etc', 'RAW', 'technical']) {
      setVoiceMode(junk);
      expect(getVoiceMode(), `junk ${JSON.stringify(junk)} must fall back to raw`).toBe('raw');
    }
  });

  it('menu_set_mode in Rust rejects modes outside the same allowlist', () => {
    const rest = MOD_RS.split('pub fn menu_set_mode')[1] || '';
    const pre = rest.split('emit_to_widget')[0] || rest;
    expect(pre).toContain('matches!');
    expect(pre).toContain('"raw" | "rewrite"');
    expect(pre).not.toContain('"technical"');
    expect(pre).toContain('Unknown dictation mode');
  });

  it('menu_set_mode persists the choice before repainting', () => {
    const rest = MOD_RS.split('pub fn menu_set_mode')[1] || '';
    const body = rest.split('#[tauri::command')[0] || rest;
    expect(body).toContain('core.config.save');
    expect(body).toContain('"defaultMode": mode');
    expect(body.indexOf('core.config.save')).toBeLessThan(body.indexOf('emit_to_widget'));
  });
});
