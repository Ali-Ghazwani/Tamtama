import { readFileSync } from 'node:fs';
import { widgetSource } from '../widget/widget-source.js';
import { test, expect } from 'vitest';
import { readRustSource } from '../helpers/source.js';

test('backend message table covers the mapped families', () => {
  const i18n = readFileSync('src/i18n/index.js', 'utf8');
  expect(i18n).toContain('export function localizeBackendMessage');
  for (const prefix of [
    'No active stream session',
    'A stream is already active',
    'WebSocket closed unexpectedly',
    'No reliable paste target',
    'Settings are showing defaults',
  ]) {
    expect(i18n).toContain(prefix);
  }
  // every mapped key exists in both locale blocks (parity test enforces this too)
  const widget = widgetSource();
  expect(widget).not.toContain("['No speech API key', 'widget.missingKey'],");
});

test('connection-test results and readiness reasons are translated with their values', async () => {
  const { localizeBackendMessage, setLocale } = await import('../../src/i18n/index.js');
  const voiceRs = readRustSource('src-tauri/src/voice.rs');
  setLocale('ar');
  const cases = [
    ['No speech endpoint is configured.', 'عنوان خدمة'],
    ['Add your speech API key to start dictating.', 'المفتاح'],
    ['No text transformation API key is configured.', 'مفتاح API'],
    ['Connected successfully — 42 models available.', '42'],
    ["Connected, but neither 'm1' nor 'm2' was found in the provider model list.", 'm2'],
    ["Connected, but STT model 'whisper-x' was not found in the provider model list.", 'whisper-x'],
    ["Connected, but Text model 'gpt-x' was not found in the provider model list.", 'gpt-x'],
    ['Connected to Speech (STT) successfully.', 'الكلام'],
    ["Connected to Speech (STT), but model 'whisper-x' was not found.", 'whisper-x'],
    ['Connected to Text LLM successfully.', 'النص'],
    ["Connected to Text LLM, but model 'gpt-x' was not found.", 'gpt-x'],
    ['STT connected successfully (7 models available)', '7'],
    ["STT connected, but model 'whisper-x' was not found (7 models available)", 'whisper-x'],
    ['Text model connected successfully (7 models available)', '7'],
    ["Text endpoint reached, but model 'gpt-x' was not found (7 models available)", 'gpt-x'],
    ['STT connection failed: HTTP 401', 'HTTP 401'],
    ['STT capability check failed: HTTP 404', 'HTTP 404'],
    ['Text transformation connection failed: HTTP 500', 'HTTP 500'],
  ];
  for (const [english, kept] of cases) {
    const out = localizeBackendMessage(english);
    expect(out, english).not.toBe(english);
    expect(out, english).toMatch(/[؀-ۿ]/);
    expect(out, english).toContain(kept);
    // The English sentence must be what Rust really sends: its fixed opening
    // (up to the first value) is present in voice.rs.
    const fixed = english.split(/'|\d|: /)[0].trim();
    expect(voiceRs, fixed).toContain(fixed);
  }
  // X-5: a provider's close code and reason are kept inside the translated line.
  const closed = localizeBackendMessage('deepgram closed the connection (1008: DATA-0000).');
  expect(closed).toMatch(/[؀-ۿ]/);
  expect(closed).toContain('deepgram');
  expect(closed).toContain('1008: DATA-0000');
  const streamRs = readRustSource('src-tauri/src/stt_stream/mod.rs');
  expect(streamRs).toContain('{id} closed the connection ({code}: {detail}).');
  expect(streamRs).toContain('{id} closed the connection ({code}).');
  // X-7: no credit keeps the host, the status and the provider's reason.
  const noCredit = localizeBackendMessage(
    'Speech-to-Text: no credit or spending limit reached at api.groq.com (HTTP 429): quota',
  );
  expect(noCredit).toMatch(/[؀-ۿ]/);
  for (const kept of ['api.groq.com', '429', 'quota']) expect(noCredit).toContain(kept);
  const noCreditBare = localizeBackendMessage(
    'STT: Model list: no credit or spending limit reached at openrouter.ai (HTTP 402).',
  );
  expect(noCreditBare).toMatch(/[؀-ۿ]/);
  expect(noCreditBare).toContain('openrouter.ai');
  expect(localizeBackendMessage('Soniox: no credit or spending limit reached (organization_balance_exhausted).')).toMatch(/[؀-ۿ]/);
  const aiRs = readRustSource('src-tauri/src/ai.rs');
  expect(aiRs).toContain('{stage}: {NO_CREDIT_NEEDLE} at {host} (HTTP {status}): {d}');
  expect(aiRs).toContain('{stage}: {NO_CREDIT_NEEDLE} at {host} (HTTP {status}).');
  // An unmapped provider reason is kept as it is inside the translated line.
  expect(localizeBackendMessage('STT connection failed: weird provider text')).toContain('weird provider text');
  setLocale('en');
  expect(localizeBackendMessage('Connected successfully — 42 models available.')).toBe(
    'Connected successfully — 42 models available.',
  );
});


// F-30: the stream-budget needle said "transcription stream" while Rust says
// "transcript stream", so Arabic users saw the raw English error. Every
// needle must occur in the Rust production sources it is meant to match.
test('every backend message needle occurs in the Rust sources', async () => {
  const { readdirSync } = await import('node:fs');
  const { join } = await import('node:path');
  const walk = (dir) =>
    readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
      const p = join(dir, e.name);
      if (e.isDirectory()) return e.name === 'tests' ? [] : walk(p);
      return e.name.endsWith('.rs') && e.name !== 'tests.rs' ? [p] : [];
    });
  const rust = walk('src-tauri/src')
    .map((f) => readFileSync(f, 'utf8'))
    .join('\n');
  const i18n = readFileSync('src/i18n/index.js', 'utf8');
  const start = i18n.indexOf('const BACKEND_MESSAGE_I18N');
  const block = i18n.slice(start, i18n.indexOf('];', start));
  const needles = [...block.matchAll(/\[\s*(['"])(.*?)\1\s*,/g)].map((m) => m[2]);
  expect(needles.length).toBeGreaterThan(20);
  for (const needle of needles) {
    expect(rust, needle).toContain(needle);
  }
});

test('the "needs a spoken language" refusals are translated', async () => {
  const { localizeBackendMessage, setLocale } = await import('../../src/i18n/index.js');
  const { DICTIONARY } = await import('../../src/i18n/dictionary.js');
  const pick = (file, name) => {
    const src = readFileSync(file, 'utf8');
    const at = src.indexOf(`pub const ${name}: &str =`);
    return src.slice(at).match(/"([^"]+)"/)[1];
  };
  setLocale('ar');
  expect(localizeBackendMessage(pick('src-tauri/src/stt_stream/deepgram.rs', 'DEEPGRAM_NEEDS_LANGUAGE')))
    .toBe(DICTIONARY.ar['voice.deepgramAutoWarn']);
  expect(localizeBackendMessage(pick('src-tauri/src/stt_stream/speechmatics.rs', 'SPEECHMATICS_NEEDS_LANGUAGE')))
    .toBe(DICTIONARY.ar['voice.speechmaticsAutoWarn']);
  setLocale('en');
});

// The everyday upload failures -- no network, a timeout, a rejected key, a
// rate limit, a provider error -- reached Arabic users as raw English.
test('network and HTTP failures of a take are translated with their values', async () => {
  const { localizeBackendMessage, setLocale } = await import('../../src/i18n/index.js');
  const aiRs = readRustSource('src-tauri/src/ai.rs');
  setLocale('ar');
  const cases = [
    ['The AI provider did not answer in time. Check your connection and try again.', []],
    ['The AI provider is not reachable. Check your connection, or your endpoint in Settings → Voice & AI.', []],
    ['Speech-to-Text API key was rejected by api.groq.com (HTTP 401). Check it in Settings → Voice & AI.', ['api.groq.com', '401']],
    ['Deepgram rejected the API key (HTTP 401). Check the key in Settings → Voice & AI.', ['Deepgram', '401']],
    ['Speech-to-Text rate limit reached for api.groq.com (HTTP 429). Wait a moment and try again.', ['api.groq.com']],
    ['Speech-to-Text rate limit reached for api.groq.com (HTTP 429): slow down', ['api.groq.com', 'slow down']],
    ['Speech-to-Text payload too large for api.groq.com (HTTP 413).', ['api.groq.com']],
    ['Speech-to-Text payload too large for api.groq.com (HTTP 413): max 25 MB', ['api.groq.com', 'max 25 MB']],
    ['Speech-to-Text route not found on example.com (HTTP 404). Check endpoint URL and model.', ['example.com']],
    ['Speech-to-Text request to api.groq.com failed (HTTP 500).', ['api.groq.com', '500']],
    ['Speech-to-Text error from api.groq.com (HTTP 503): busy', ['api.groq.com', '503', 'busy']],
    ['Model list error from api.groq.com (HTTP 400): bad', ['api.groq.com', '400', 'bad']],
  ];
  for (const [english, kept] of cases) {
    const out = localizeBackendMessage(english);
    expect(out, english).not.toBe(english);
    expect(out, english).toMatch(/[؀-ۿ]/);
    for (const k of kept) expect(out, english).toContain(k);
    // The stage name is translated, not left in English.
    expect(out, english).not.toContain('Speech-to-Text');
  }
  // The fixed text of each family is what Rust really sends.
  for (const fixed of [
    'did not answer in time',
    'is not reachable',
    'API key was rejected by {host} (HTTP {status}). Check it in Settings → Voice & AI.',
    'rejected the API key (HTTP 401). Check the key in Settings → Voice & AI.',
    'rate limit reached for {host} (HTTP 429). Wait a moment and try again.',
    'rate limit reached for {host} (HTTP 429): {d}',
    'payload too large for {host} (HTTP 413).',
    'payload too large for {host} (HTTP 413): {d}',
    'route not found on {host} (HTTP 404). Check endpoint URL and model.',
    'request to {host} failed (HTTP {status}).',
    'error from {host} (HTTP {status}): {d}',
  ]) {
    expect(aiRs, fixed).toContain(fixed);
  }
  // Inside a connection-test line the nested failure is translated too.
  const nested = localizeBackendMessage('STT connection failed: Speech-to-Text error from h.io (HTTP 500): x');
  expect(nested).toContain('h.io');
  expect(nested).not.toContain('error from');
  setLocale('en');
  // English reads the same (the isolate marks around values are invisible).
  expect(localizeBackendMessage('Speech-to-Text request to h.io failed (HTTP 500).').replace(/[⁦⁩]/g, '')).toBe(
    'Speech-to-Text request to h.io failed (HTTP 500).',
  );
});
