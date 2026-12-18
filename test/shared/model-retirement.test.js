import { describe, it, expect } from 'vitest';
import { modelRetirement, STT_PRESETS, TEXT_PRESETS } from '../../src/core/providers.js';

// The dates OpenAI announced (developers.openai.com/api/docs/deprecations).
describe('modelRetirement', () => {
  it.each([
    ['whisper-1', '2027-02-26'],
    ['gpt-4o-transcribe', '2027-02-26'],
    ['GPT-4o-mini-transcribe', '2027-02-26'],
    ['gpt-4o-mini-transcribe-2025-03-20', '2027-01-20'],
    ['gpt-4o-mini', '2027-01-14'],
    ['gpt-4o-mini-2024-07-18', '2027-01-14'],
    ['openai/gpt-4o-mini', '2027-01-14'],
  ])('%s stops on %s', (model, date) => {
    expect(modelRetirement(model)?.date).toBe(date);
  });

  it.each(['', null, undefined, 'gpt-transcribe', 'gpt-4o', 'whisper-large-v3-turbo', 'gpt-4o-mini-tts'])(
    'nothing for %s',
    (model) => {
      expect(modelRetirement(model)).toBeNull();
    },
  );

  it('every replacement is itself not retiring', () => {
    for (const p of [...STT_PRESETS, ...TEXT_PRESETS]) {
      const r = modelRetirement(p.model);
      if (r) expect(modelRetirement(r.replacement), p.id).toBeNull();
    }
  });
});
