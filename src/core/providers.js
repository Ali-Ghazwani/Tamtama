/**
 * Speech-to-Text and Text Model Presets for Tamtama.
 *
 * Model ids and base URLs here are provider facts with an expiry date. Groq
 * deprecated llama-3.3-70b-versatile on 2026-08-16 and names gpt-oss-120b as its
 * replacement; DeepSeek retired deepseek-chat on 2026-07-24 and dropped the /v1
 * segment from its documented base URL. Both shipped stale and produced failures
 * the app reported only as a bare HTTP status. Re-check against each provider's
 * own model list when touching this file.
 */
import { APP_DEFAULT_TEXT_MODEL } from './defaults.js';
import PROVIDER_CAPS from '../shared/provider-caps.json';

// H-12: `experimental` marks a provider never run against its live service;
// the picker says so. Only Groq and Soniox are run live before a release.
export const STT_PRESETS = [
  { id: 'groq', label: 'Groq', baseUrl: 'https://api.groq.com/openai/v1', model: 'whisper-large-v3-turbo' },
  { id: 'openai', label: 'OpenAI', baseUrl: 'https://api.openai.com/v1', model: 'whisper-1', experimental: true },
  { id: 'openrouter', label: 'OpenRouter', baseUrl: 'https://openrouter.ai/api/v1', model: 'openai/whisper-large-v3', experimental: true },
  { id: 'mistral', label: 'Mistral', baseUrl: 'https://api.mistral.ai/v1', model: 'voxtral-mini-latest', experimental: true },
  {
    id: 'cohere',
    label: 'Cohere Transcribe Arabic',
    baseUrl: 'https://api.cohere.com',
    model: 'cohere-transcribe-arabic-07-2026',
    shape: 'cohere',
    requiresWav: true,
    // F5: reads Arabic and English but detects neither (Cohere docs,
    // 2026-10-16), so Auto is not offered and each take names its language.
    spokenLanguages: ['ar', 'en'],
    experimental: true,
  },
  { id: 'soniox', label: 'Soniox', baseUrl: 'https://api.soniox.com/v1', model: 'stt-rt-v5', streaming: true },
  // V1: Deepgram streaming cannot detect the spoken language (nova-3 `multi` excludes
  // Arabic), so "Auto" is not offered for it.
  { id: 'deepgram', label: 'Deepgram', baseUrl: 'https://api.deepgram.com/v1', model: 'nova-3', streaming: true, autoLanguage: false, experimental: true },
  { id: 'openai-realtime', label: 'OpenAI Realtime', baseUrl: 'wss://api.openai.com/v1/realtime', model: 'gpt-live-transcribe', streaming: true, experimental: true },
  // Arabic and English mixed in one sentence. ElevenLabs and AssemblyAI detect
  // the language themselves; Speechmatics' Enhanced real-time model (the one
  // the app uses) cannot, so its Arabic is the bilingual ar_en pack and "Auto"
  // is not offered.
  { id: 'elevenlabs', label: 'ElevenLabs', baseUrl: 'wss://api.elevenlabs.io/v1/speech-to-text/realtime', model: 'scribe_v2_realtime', streaming: true, experimental: true },
  { id: 'assemblyai', label: 'AssemblyAI', baseUrl: 'wss://streaming.assemblyai.com/v3/ws', model: 'universal-3-6-pro', streaming: true, experimental: true },
  { id: 'speechmatics', label: 'Speechmatics', baseUrl: 'wss://eu.rt.speechmatics.com/v2', model: 'enhanced', streaming: true, autoLanguage: false, experimental: true },
  { id: 'custom', labelKey: 'set.providerCustom', baseUrl: '', model: '', requiresWav: true },
];

export const TEXT_PRESETS = [
  { id: 'groq', label: 'Groq', baseUrl: 'https://api.groq.com/openai/v1', model: APP_DEFAULT_TEXT_MODEL },
  { id: 'openai', label: 'OpenAI', baseUrl: 'https://api.openai.com/v1', model: 'gpt-4o-mini' },
  { id: 'openrouter', label: 'OpenRouter', baseUrl: 'https://openrouter.ai/api/v1', model: 'meta-llama/llama-3.3-70b-instruct' },
  { id: 'mistral', label: 'Mistral', baseUrl: 'https://api.mistral.ai/v1', model: 'mistral-small-latest' },
  // api.deepseek.com/v1 is no longer a documented base: the current endpoint is
  // {base}/chat/completions with no version segment, and deepseek-chat and
  // deepseek-reasoner were discontinued on 2026-07-24 in favour of the V4 ids.
  // `deepseek-flash` is the current name (V4.1-Flash); `deepseek-v4-flash` is a
  // retired id DeepSeek still routes, with no removal date (checked 2026-10-16).
  { id: 'deepseek', label: 'DeepSeek', baseUrl: 'https://api.deepseek.com', model: 'deepseek-flash' },
  { id: 'custom', labelKey: 'set.providerCustom', baseUrl: '', model: '' },
];

/**
 * Models a provider has announced it will stop serving, by model name (a
 * router prefix such as `openai/` and a dated snapshot suffix still match).
 * Settings shows the date and the provider's named replacement under the
 * model field. Re-check the providers' deprecation pages when touching this.
 */
const MODEL_RETIREMENTS = {
  // developers.openai.com/api/docs/deprecations (checked 2026-10-16)
  'whisper-1': { date: '2027-02-26', replacement: 'gpt-transcribe' },
  'gpt-4o-transcribe': { date: '2027-02-26', replacement: 'gpt-transcribe' },
  'gpt-4o-mini-transcribe': { date: '2027-02-26', replacement: 'gpt-transcribe' },
  // This snapshot goes earlier than its family.
  'gpt-4o-mini-transcribe-2025-03-20': { date: '2027-01-20', replacement: 'gpt-transcribe' },
  'gpt-4o-mini': { date: '2027-01-14', replacement: 'gpt-6-luna' },
};

/** The announced retirement of `model`, or null. */
export function modelRetirement(model) {
  const name = String(model ?? '').trim().toLowerCase().split('/').pop();
  if (!name) return null;
  if (MODEL_RETIREMENTS[name]) return MODEL_RETIREMENTS[name];
  // A dated snapshot (gpt-4o-mini-2024-07-18) retires with its family.
  const dated = name.match(/^(.+?)-\d{4}-\d{2}-\d{2}$/);
  return (dated && MODEL_RETIREMENTS[dated[1]]) || null;
}

export const findPreset = (list, id) => list.find((p) => p.id === id) ?? null;

export function requiresWav(providerId) {
  return findPreset(STT_PRESETS, providerId)?.requiresWav === true;
}

/** False when the provider needs the spoken language named (no auto-detection). */
export function sttProviderAllowsAutoLanguage(providerId) {
  const preset = findPreset(STT_PRESETS, providerId);
  return preset?.autoLanguage !== false && !preset?.spokenLanguages;
}

/** H-12: true for a provider whose protocol was never run against the live service. */
export function sttProviderIsExperimental(providerId) {
  return findPreset(STT_PRESETS, providerId)?.experimental === true;
}

/** The only spoken languages the provider's model accepts, or null for any. */
export function sttProviderSpokenLanguages(providerId) {
  return findPreset(STT_PRESETS, providerId)?.spokenLanguages || null;
}

export function sttProviderSupportsStreaming(providerId) {
  return findPreset(STT_PRESETS, providerId)?.streaming === true;
}

// What a speech provider does with the shared settings (src/shared/provider-caps.json,
// checked against the Rust requests by stt_stream::caps_drift_tests). An id the
// file does not know is treated like Custom.
function sttCaps(providerId) {
  return PROVIDER_CAPS.stt[providerId] ?? PROVIDER_CAPS.stt.custom;
}

/** How the vocabulary reaches the provider with this model, or null when it does not. */
export function sttVocabularyMode(providerId, model) {
  const caps = sttCaps(providerId);
  if (!caps.vocabulary) return null;
  const prefix = caps.vocabularyModels;
  const name = String(model ?? '').trim().toLowerCase();
  // P-08: an empty model field streams with the provider's default model,
  // which is the one that takes the terms (the Rust drift test checks it).
  if (prefix && name && !name.startsWith(prefix)) return null;
  return caps.vocabulary;
}

/** True when the two-pass language check can change this provider's result. */
export function sttUsesTwoPass(providerId, model) {
  // A gpt-*-transcribe model is asked for json, which carries no
  // avg_logprob, so the second pass could never win and is never run
  // (ai.rs `is_gpt_transcribe`, voice.rs X-2).
  const name = String(model ?? '').trim().toLowerCase().split('/').pop();
  if (name.startsWith('gpt-') && name.includes('transcribe')) return false;
  return sttCaps(providerId).twoPass === true;
}

/** True when the Dictation/Live endpointing choice changes this provider's request. */
export function sttUsesEndpointProfile(providerId) {
  return sttCaps(providerId).endpointProfile === true;
}
