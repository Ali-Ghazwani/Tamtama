import { describe, it, expect, beforeEach } from 'vitest';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { parseVocabulary, formatVocabulary } from '../../src/panel/vocabulary.js';
import { readRustSource } from '../helpers/source.js';

// Custom vocabulary (2026-10-05): technical terms the user
// dictates inside Arabic (HTML, API, ...) reach Soniox as context terms.
// Decision 2026-10-10: no prefilled list. Soniox bills the whole list
// on every take, so the list starts empty and the user adds terms.

describe('vocabulary text <-> list', () => {
  it('one term per line, trimmed, blanks dropped', () => {
    expect(parseVocabulary('HTML\n  API  \n\n\r\nVS Code\r\n')).toEqual(['HTML', 'API', 'VS Code']);
  });

  it('commas (Latin and Arabic) also separate terms', () => {
    expect(parseVocabulary('React, Vue،Svelte')).toEqual(['React', 'Vue', 'Svelte']);
  });

  it('keeps multi-word terms and dotted names intact', () => {
    expect(parseVocabulary('pull request\nNode.js')).toEqual(['pull request', 'Node.js']);
  });

  it('an empty box is an empty list', () => {
    expect(parseVocabulary('')).toEqual([]);
    expect(parseVocabulary(undefined)).toEqual([]);
  });

  it('formats a list one term per line', () => {
    expect(formatVocabulary(['HTML', 'API'])).toBe('HTML\nAPI');
    expect(formatVocabulary(undefined)).toBe('');
  });

  it('the backend ships no prefilled list', () => {
    const rust = readRustSource('src-tauri/src/config.rs');
    expect(rust).not.toContain('fn default_stt_vocabulary');
    expect(rust).toMatch(/#\[serde\(default\)\]\s+pub stt_vocabulary: Vec<String>,/);
  });
});

const VOICE_DOM = `
  <select id="cfg-stt-provider"><option value="soniox">Soniox</option></select>
  <input id="cfg-stt-model" value="">
  <input id="cfg-stt-url" value="">
  <input id="cfg-stt-key" value="">
  <select id="cfg-text-provider"><option value="groq">Groq</option></select>
  <input id="cfg-text-model" value="">
  <input id="cfg-text-url" value="">
  <input id="cfg-text-key" value="">
  <div class="seg" id="seg-spoken-lang"><button data-val="auto" aria-pressed="true">Auto</button></div>
  <div class="seg" id="seg-default-mode"><button data-val="raw" aria-pressed="true">As-is</button></div>
  <div class="seg" id="seg-record-mode"><button data-val="hold" aria-pressed="true">Hold</button></div>
  <div id="voice-hotkey-display">Ctrl + Alt + Space</div>
  <textarea id="cfg-stt-vocabulary"></textarea>
  <button type="button" id="btn-vocabulary-clear"></button>
  <div id="savebar-voice"><button class="btn-save"></button><button class="btn-discard"></button></div>
  <div id="toast-stack"></div>
`;

describe('vocabulary settings', () => {
  let settings;
  let store;
  let invoked;

  beforeEach(async () => {
    const { vi } = await import('vitest');
    vi.resetModules();
    settings = await import('../../src/panel/views/settings.js');
    store = await import('../../src/core/store.js');
    document.body.innerHTML = VOICE_DOM;
    invoked = [];
    window.__TAURI__ = {
      core: {
        invoke: async (cmd, args) => {
          invoked.push({ cmd, args });
          if (cmd === 'get_config') return store.getState().config || {};
          return {};
        },
      },
      event: { emit: async () => {}, listen: async () => () => {} },
    };
  });

  const box = () => document.getElementById('cfg-stt-vocabulary');
  const lastPatch = () => invoked.filter((c) => c.cmd === 'update_config').at(-1)?.args?.patch;

  it('renders the stored list one term per line', () => {
    store.setState({ config: { voice: { sttVocabulary: ['HTML', 'API'] } } });
    settings.populateVoiceFormValues();
    expect(box().value).toBe('HTML\nAPI');
  });

  it('renders an empty box when the config has no list yet', () => {
    store.setState({ config: { voice: {} } });
    box().value = 'stale';
    settings.populateVoiceFormValues();
    expect(box().value).toBe('');
  });

  it('a cleared stored list renders empty, not the defaults', () => {
    store.setState({ config: { voice: { sttVocabulary: [] } } });
    settings.populateVoiceFormValues();
    expect(box().value).toBe('');
  });

  it('saving sends the parsed list', async () => {
    store.setState({ config: { voice: {} } });
    box().value = 'Tauri\n Vite ,React\n';
    await settings.saveVoiceAiSettings();
    expect(lastPatch().voice.sttVocabulary).toEqual(['Tauri', 'Vite', 'React']);
  });

  it('saving an emptied box sends an empty list', async () => {
    store.setState({ config: { voice: {} } });
    box().value = '   \n';
    await settings.saveVoiceAiSettings();
    expect(lastPatch().voice.sttVocabulary).toEqual([]);
  });

  it('without the box on the page the patch leaves the list alone', async () => {
    store.setState({ config: { voice: {} } });
    box().remove();
    await settings.saveVoiceAiSettings();
    expect('sttVocabulary' in lastPatch().voice).toBe(false);
  });

  it('editing the box marks the Voice page dirty', () => {
    store.setState({ config: { voice: { sttVocabulary: ['HTML'] } } });
    settings.initSettings();
    expect(settings.hasUnsavedChanges()).toBe(false);
    box().value = 'HTML\nAPI';
    box().dispatchEvent(new Event('input'));
    expect(settings.hasUnsavedChanges()).toBe(true);
  });

  it('Clear list empties the box and marks it dirty', () => {
    store.setState({ config: { voice: { sttVocabulary: ['HTML', 'API'] } } });
    settings.initSettings();
    expect(box().value).toBe('HTML\nAPI');
    expect(settings.hasUnsavedChanges()).toBe(false);
    document.getElementById('btn-vocabulary-clear').click();
    expect(box().value).toBe('');
    expect(settings.hasUnsavedChanges()).toBe(true);
  });

  it('the clear button is labelled in both languages', async () => {
    const { DICTIONARY } = await import('../../src/i18n/index.js');
    expect(DICTIONARY.en['voice.vocabularyClear']).toBe('Clear list');
    expect(DICTIONARY.ar['voice.vocabularyClear']).toBe('مسح القائمة');
  });

  it('the markup has the box and the clear button inside the Voice form', () => {
    const dom = new JSDOM(readFileSync('src/index.html', 'utf8'));
    const doc = dom.window.document;
    const area = doc.getElementById('cfg-stt-vocabulary');
    expect(area?.tagName).toBe('TEXTAREA');
    expect(area.getAttribute('data-i18n-aria')).toBe('voice.vocabulary');
    const clear = doc.getElementById('btn-vocabulary-clear');
    expect(clear.getAttribute('data-i18n')).toBe('voice.vocabularyClear');
    expect(clear.textContent).toBe('Clear list');
    // Sibling of the two-pass row, not nested inside another row.
    const row = area.closest('.row');
    expect(row.contains(doc.getElementById('sw-two-pass'))).toBe(false);
  });
});
