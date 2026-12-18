import { describe, it, expect } from 'vitest';
import caps from '../../src/shared/provider-caps.json';
import {
  STT_PRESETS,
  sttVocabularyMode,
  sttUsesTwoPass,
  sttUsesEndpointProfile,
  sttProviderSupportsStreaming,
} from '../../src/core/providers.js';

describe('provider caps', () => {
  it('has one entry per speech preset, and no other', () => {
    expect(Object.keys(caps.stt).sort()).toEqual(STT_PRESETS.map((p) => p.id).sort());
  });

  it('no provider has a streaming switch any more (R-46)', () => {
    for (const preset of STT_PRESETS) {
      expect(caps.stt[preset.id].streamingToggle, preset.id).toBeUndefined();
      expect(sttProviderSupportsStreaming(preset.id), preset.id).toBe(preset.streaming === true);
    }
  });

  it('two-pass applies to upload providers only', () => {
    for (const preset of STT_PRESETS.filter((p) => p.streaming)) {
      expect(sttUsesTwoPass(preset.id), preset.id).toBe(false);
    }
  });

  it('a vocabulary model gate follows the model', () => {
    expect(sttVocabularyMode('deepgram', 'nova-3')).toBe('keyterms');
    expect(sttVocabularyMode('deepgram', 'Nova-3-general')).toBe('keyterms');
    expect(sttVocabularyMode('deepgram', 'nova-2')).toBe(null);
    // P-08: an empty model field streams with the default model (nova-3,
    // gpt-live-transcribe), which takes the terms.
    expect(sttVocabularyMode('deepgram', '')).toBe('keyterms');
    expect(sttVocabularyMode('openai-realtime', '  ')).toBe('keywords');
    expect(sttVocabularyMode('openai-realtime', undefined)).toBe('keywords');
    expect(sttVocabularyMode('soniox', 'anything')).toBe('context');
  });

  it('an unknown provider is treated like Custom', () => {
    expect(sttUsesTwoPass('together')).toBe(sttUsesTwoPass('custom'));
  });

  it('a gpt-*-transcribe model has no two-pass, on any route', () => {
    expect(sttUsesTwoPass('openai', 'whisper-1')).toBe(true);
    expect(sttUsesTwoPass('openai', 'gpt-transcribe')).toBe(false);
    expect(sttUsesTwoPass('openai', 'gpt-4o-mini-transcribe')).toBe(false);
    expect(sttUsesTwoPass('openrouter', 'openai/gpt-transcribe')).toBe(false);
    expect(sttUsesTwoPass('custom', 'GPT-4o-Transcribe')).toBe(false);
    expect(sttUsesEndpointProfile('together')).toBe(false);
    expect(sttVocabularyMode('together', 'x')).toBe(sttVocabularyMode('custom', 'x'));
  });
});
