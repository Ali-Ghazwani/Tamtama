// L15: the term list's caps (1000 terms, 8000 characters, 100 per term) were
// applied silently on save. The page now counts as you type and says when a
// save left terms out.
import { describe, it, expect, beforeEach, vi } from 'vitest';
import { readRustSource } from '../helpers/source.js';
import {
  normalizeVocabulary,
  MAX_VOCABULARY_TERMS,
  MAX_VOCABULARY_CHARS,
  MAX_VOCABULARY_TERM_CHARS,
} from '../../src/panel/vocabulary.js';

describe('the vocabulary caps', () => {
  it('match the backend numbers', () => {
    const rust = readRustSource('src-tauri/src/config.rs');
    const num = (name) => Number(new RegExp(`const ${name}: usize = ([\\d_]+);`).exec(rust)[1].replace(/_/g, ''));
    expect(MAX_VOCABULARY_TERMS).toBe(num('MAX_VOCABULARY_TERMS'));
    expect(MAX_VOCABULARY_CHARS).toBe(num('MAX_VOCABULARY_CHARS'));
    expect(MAX_VOCABULARY_TERM_CHARS).toBe(num('MAX_VOCABULARY_TERM_CHARS'));
  });

  it('normalize like the backend: trim, dedupe, drop overlong, cap', () => {
    const { terms, chars } = normalizeVocabulary([' API ', 'api', '', 'x'.repeat(101), 'Supabase']);
    expect(terms).toEqual(['API', 'Supabase']);
    expect(chars).toBe(11);
    const many = Array.from({ length: 1200 }, (_, i) => `t${i}`);
    expect(normalizeVocabulary(many).terms).toHaveLength(MAX_VOCABULARY_TERMS);
  });
});

describe('the counter and the save notice', () => {
  let settings;
  let saved;

  beforeEach(async () => {
    vi.resetModules();
    document.body.innerHTML = `
      <textarea id="cfg-stt-vocabulary"></textarea>
      <span id="vocab-count"></span>
      <div id="toast-stack"></div>
    `;
    window.__TAURI__ = {
      core: {
        invoke: async (cmd, args) => {
          if (cmd === 'save_config' || cmd === 'update_config') {
            return { voice: { sttVocabulary: saved(args) } };
          }
          return null;
        },
      },
      event: { emit: async () => {}, listen: async () => () => {} },
    };
    const i18n = await import('../../src/i18n/index.js');
    i18n.setLocale('en');
    settings = await import('../../src/panel/views/settings.js');
  });

  it('counts the terms that will be kept', () => {
    document.getElementById('cfg-stt-vocabulary').value = 'API\napi\nSupabase';
    settings.updateVocabularyCount();
    expect(document.getElementById('vocab-count').textContent).toBe('Terms: 2 of 1000 · Characters: 11 of 8000');
  });

  it('a save that left terms out says how many', async () => {
    document.getElementById('cfg-stt-vocabulary').value = 'API\napi\nSupabase';
    saved = () => ['API', 'Supabase'];
    await settings.saveVoiceAiSettings();
    const notices = [...document.querySelectorAll('#toast-stack .toast.warning')].map((t) => t.textContent);
    expect(notices).toHaveLength(1);
    expect(notices[0]).toContain('1 terms were not saved');
  });

  it('a save that kept every term says nothing extra', async () => {
    document.getElementById('cfg-stt-vocabulary').value = 'API\nSupabase';
    saved = () => ['API', 'Supabase'];
    await settings.saveVoiceAiSettings();
    expect(document.querySelectorAll('#toast-stack .toast.warning')).toHaveLength(0);
  });
});
