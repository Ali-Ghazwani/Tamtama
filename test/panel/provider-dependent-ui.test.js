import { readFileSync } from 'node:fs';
import { describe, it, expect, beforeEach, vi } from 'vitest';
import {
  STT_PRESETS,
  sttVocabularyMode,
  sttUsesTwoPass,
  sttUsesEndpointProfile,
} from '../../src/core/providers.js';
import { DICTIONARY } from '../../src/i18n/dictionary.js';

// Settings shows a shared setting only where the picked speech provider uses
// it (src/shared/provider-caps.json), and says so where the data is shared. The real
// page markup is used, so a renamed id fails here.
const INDEX = readFileSync('src/index.html', 'utf8');
const BODY = INDEX.slice(INDEX.indexOf('<body'), INDEX.indexOf('</body>'))
  .replace(/^<body[^>]*>/, '')
  .replace(/<script[\s\S]*?<\/script>/g, '');

let settings;
let store;
let i18n;

const $ = (id) => document.getElementById(id);
const pick = (id, model) => {
  const select = $('cfg-stt-provider');
  select.value = id;
  select.dispatchEvent(new Event('change'));
  if (model !== undefined) {
    $('cfg-stt-model').value = model;
    $('cfg-stt-model').dispatchEvent(new Event('input'));
  }
};
const pressLanguage = (val) => {
  document.querySelector(`#seg-spoken-lang button[data-val="${val}"]`).click();
};

beforeEach(async () => {
  vi.resetModules();
  document.body.innerHTML = BODY;
  window.__TAURI__ = {
    core: { invoke: async () => ({}) },
    event: { emit: async () => {}, listen: async () => () => {} },
  };
  store = await import('../../src/core/store.js');
  i18n = await import('../../src/i18n/index.js');
  settings = await import('../../src/panel/views/settings.js');
  store.setState({ config: { ai: { sttProvider: 'groq' }, voice: { defaultLang: 'auto' } } });
  i18n.setLocale('en');
  settings.initSettings();
});

describe('rows follow the picked speech provider', () => {
  it.each(STT_PRESETS.map((p) => [p.id, p.model]))('%s', (id, model) => {
    pick(id);
    expect($('row-stt-endpoint-profile').hidden, 'endpointing').toBe(!sttUsesEndpointProfile(id));
    expect($('row-two-pass').hidden, 'two-pass').toBe(!sttUsesTwoPass(id, model));
    // R-46: the Live streaming switch is gone for every provider.
    expect($('row-stt-streaming'), 'streaming').toBeNull();
    const note = $('vocab-provider-note');
    expect(note.hidden, 'vocabulary note').toBe(Boolean(sttVocabularyMode(id, model)));
    if (!note.hidden) expect(note.textContent).toBe(DICTIONARY.en['voice.vocabNotUsed']);
  });

  it('the vocabulary note follows the model too', () => {
    pick('deepgram', 'nova-3');
    expect($('vocab-provider-note').hidden).toBe(true);
    pick('deepgram', 'nova-2');
    expect($('vocab-provider-note').hidden).toBe(false);
    expect($('cfg-stt-vocabulary').getAttribute('aria-describedby')).toBe('vocab-provider-note');
  });

  it('hides two-pass for an OpenAI model that returns no confidence', () => {
    // gpt-*-transcribe answers in json, with no avg_logprob, so the second
    // pass could never win and is never run.
    pick('openai', 'gpt-transcribe');
    expect($('row-two-pass').hidden).toBe(true);
    pick('openai', 'whisper-1');
    expect($('row-two-pass').hidden).toBe(false);
  });

  it('a hidden row keeps its value for the next save', async () => {
    $('sw-two-pass').setAttribute('aria-checked', 'false');
    pick('soniox');
    expect($('row-two-pass').hidden).toBe(true);
    expect($('sw-two-pass').getAttribute('aria-checked')).toBe('false');
  });
});

describe('the spoken-language warning', () => {
  it('leaves with the provider that raised it', () => {
    pick('openai-realtime');
    pressLanguage('ar');
    const warn = $('lang-streaming-warning');
    expect(warn.hidden).toBe(false);
    expect(warn.textContent).toBe(DICTIONARY.en['voice.rtNoLangWarn']);
    pick('groq');
    expect(warn.hidden).toBe(true);
  });

  it('follows a language click, and is described on the language group', () => {
    pick('openai-realtime');
    const warn = $('lang-streaming-warning');
    pressLanguage('auto');
    expect(warn.hidden).toBe(true);
    expect($('seg-spoken-lang').hasAttribute('aria-describedby')).toBe(false);
    pressLanguage('en');
    expect(warn.hidden).toBe(false);
    expect($('seg-spoken-lang').getAttribute('aria-describedby')).toBe('lang-streaming-warning');
  });

  it('is translated when the interface language changes', () => {
    pick('openai-realtime');
    pressLanguage('ar');
    i18n.setLocale('ar');
    expect($('lang-streaming-warning').textContent).toBe(DICTIONARY.ar['voice.rtNoLangWarn']);
    pick('openrouter');
    expect($('vocab-provider-note').textContent).toBe(DICTIONARY.ar['voice.vocabNotUsed']);
  });

  // Review P-02: a provider that detects no language takes the pick as the
  // language spoken, so the pick cannot ask for a translation. Settings says so.
  it('tells a no-detection provider that the pick is the spoken language p_02', () => {
    for (const id of ['cohere', 'deepgram', 'speechmatics']) {
      pick(id);
      pressLanguage('en');
      const warn = $('lang-streaming-warning');
      expect(warn.hidden, id).toBe(false);
      expect(warn.textContent, id).toBe(DICTIONARY.en['voice.pickSpokenLangNote']);
    }
    pick('groq');
    pressLanguage('en');
    expect($('lang-streaming-warning').hidden).toBe(true);
  });

  it('shows the no-Auto reason for a saved Deepgram + Auto config', () => {
    store.setState({ config: { ai: { sttProvider: 'deepgram' }, voice: { defaultLang: 'auto' } } });
    settings.populateVoiceFormValues();
    const warn = $('lang-streaming-warning');
    expect(warn.hidden).toBe(false);
    expect(warn.textContent).toBe(DICTIONARY.en['voice.deepgramAutoWarn']);
  });
});

describe('provider and model notes', () => {
  const retiring = (date, replacement) =>
    DICTIONARY.en['set.modelRetiring'].replace('{date}', date).replace('{replacement}', replacement);

  it('says what OpenRouter leaves out, and only for OpenRouter', () => {
    pick('openrouter');
    const note = $('stt-provider-note');
    expect(note.hidden).toBe(false);
    expect(note.textContent).toBe(DICTIONARY.en['voice.openrouterNote']);
    expect($('cfg-stt-provider').getAttribute('aria-describedby')).toBe('stt-provider-note');
    pick('groq');
    expect(note.hidden).toBe(true);
    expect($('cfg-stt-provider').hasAttribute('aria-describedby')).toBe(false);
  });

  it('dates a speech model the provider is retiring', () => {
    pick('openai', 'whisper-1');
    const note = $('stt-model-retire-note');
    expect(note.hidden).toBe(false);
    expect(note.textContent).toBe(retiring('2027-02-26', 'gpt-transcribe'));
    expect($('cfg-stt-model').getAttribute('aria-describedby')).toBe('stt-model-retire-note');
    pick('openai', 'gpt-transcribe');
    expect(note.hidden).toBe(true);
  });

  it('dates a rewrite model the provider is retiring', () => {
    const model = $('cfg-text-model');
    model.value = 'gpt-4o-mini';
    model.dispatchEvent(new Event('input'));
    const note = $('text-model-retire-note');
    expect(note.hidden).toBe(false);
    expect(note.textContent).toBe(retiring('2027-01-14', 'gpt-6-luna'));
    model.value = 'openai/gpt-oss-120b';
    model.dispatchEvent(new Event('input'));
    expect(note.hidden).toBe(true);
  });

  it('shows the note for a saved model on load', () => {
    store.setState({
      config: { ai: { sttProvider: 'groq', textModel: 'gpt-4o-mini' }, voice: { defaultLang: 'auto' } },
    });
    settings.populateVoiceFormValues();
    expect($('text-model-retire-note').hidden).toBe(false);
  });

  it('keeps the date when the interface language changes', () => {
    pick('openai', 'whisper-1');
    i18n.setLocale('ar');
    expect($('stt-model-retire-note').textContent).toBe(
      DICTIONARY.ar['set.modelRetiring'].replace('{date}', '2027-02-26').replace('{replacement}', 'gpt-transcribe'),
    );
  });
});
