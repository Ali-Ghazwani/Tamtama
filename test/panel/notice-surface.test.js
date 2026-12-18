import { readFileSync } from 'node:fs';
import { describe, it, expect } from 'vitest';
import { DICTIONARY } from '../../src/i18n/index.js';
import { readModuleSource, readRustSource } from '../helpers/source.js';
import { widgetFile } from '../widget/widget-source.js';

const VOICE_RS = readRustSource('src-tauri/src/voice.rs');
const MOD_RS = readRustSource('src-tauri/src/stt_stream/mod.rs');
const SETTINGS = readModuleSource('src/panel/views/settings.js');
const CSS = readFileSync('src/styles/widget.css', 'utf8');

describe('pipeline notices reach the point of use', () => {
  it('every pipeline notice key Rust emits exists in both locales', () => {
    // PipelineNotice::i18n_keys is the one table both delivery paths use.
    const table = VOICE_RS.split('pub fn i18n_keys')[1].split('\n    }\n')[0];
    const keys = [...table.matchAll(/"(voice\.[A-Za-z]+)"/g)].map((m) => m[1]);
    expect(keys.length).toBeGreaterThanOrEqual(6);
    for (const key of keys) {
      expect(DICTIONARY.ar[key], `${key} in ar`).toBeTruthy();
      expect(DICTIONARY.en[key], `${key} in en`).toBeTruthy();
    }
    expect(MOD_RS).toContain('voice::emit_pipeline_notice(app, notice)');
    expect(VOICE_RS).toContain('emit_pipeline_notice(&app, notice)');
  });

  it('the streaming finish marks degraded deliveries and emits a notice', () => {
    expect(MOD_RS).toContain('voice.degradedDeliveryTitle');
    expect(MOD_RS).toContain('pub degraded: Option<String>');
  });

  it('the widget renders notices on the pill itself, never success as an error', () => {
    const WIDGET = widgetFile('listeners.js');
    expect(WIDGET).toContain("listen('tamtama://notice'");
    expect(WIDGET).toContain("if (payload.variant === 'success') return;");
    expect(WIDGET).toContain('showErrorBadge(t(payload.title))');
  });

  it('the ring warns on rephrase modes when no text key is set', () => {
    const WIDGET = widgetFile('dock.js');
    expect(WIDGET).toContain("classList.toggle('needs-key', needsKey)");
    expect(WIDGET).toContain("t('voice.needsTextKey')");
    expect(CSS).toContain('.ring-btn.needs-key::after');
  });

  it('settings warns when the default mode needs a text key that is absent', () => {
    expect(SETTINGS).toContain('mode-key-warning');
    expect(SETTINGS).toContain("t('voice.needsTextKey')");
  });

  it('the new notice strings exist in both locales', () => {
    for (const key of [
      'voice.needsTextKey',
      'voice.degradedDeliveryTitle',
      'voice.degradedDeliveryDesc',
    ]) {
      expect(DICTIONARY.ar[key], `${key} in ar`).toBeTruthy();
      expect(DICTIONARY.en[key], `${key} in en`).toBeTruthy();
    }
  });

  // The behavior of both warnings (who raises them, when they leave, their
  // translation) is tested in provider-dependent-ui.test.js.
  it('the spoken-language warnings exist in both locales', () => {
    for (const key of ['voice.deepgramAutoWarn', 'voice.speechmaticsAutoWarn', 'voice.rtNoLangWarn']) {
      expect(DICTIONARY.ar[key], `${key} in ar`).toBeTruthy();
      expect(DICTIONARY.en[key], `${key} in en`).toBeTruthy();
    }
  });
});
