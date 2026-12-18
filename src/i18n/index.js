/**
 * Bilingual localization engine (Arabic / English) for Tamtama.
 */

import { DICTIONARY } from './dictionary.js';

export { DICTIONARY };

let currentLocale = 'en';

/** Fired on `document` after every setLocale, so views that draw text from
 *  data (not data-i18n attributes) can redraw in the new language. */
export const LOCALE_CHANGED_EVENT = 'tamtama:locale-changed';

export function setLocale(locale) {
  const normalized = locale === 'ar' ? 'ar' : 'en';
  currentLocale = normalized;
  document.documentElement.lang = currentLocale;
  document.documentElement.dir = currentLocale === 'ar' ? 'rtl' : 'ltr';
  applyI18n();
  document.dispatchEvent(new CustomEvent(LOCALE_CHANGED_EVENT, { detail: { locale: currentLocale } }));
}

/**
 * F16-53: the CLDR plural category for `count` in `locale` (Arabic needs
 * one/two/few/many/other, English one/other). `Intl.PluralRules` is present in
 * every supported engine; a missing implementation degrades to 'other', which
 * is why every count key also ships a `_other` form.
 */
function pluralForm(locale, count) {
  try {
    return new Intl.PluralRules(locale === 'ar' ? 'ar' : 'en').select(count);
  } catch (_) {
    return 'other';
  }
}

export function t(key, params = {}) {
  const dict = DICTIONARY[currentLocale] || DICTIONARY.ar;
  let text = dict[key] || DICTIONARY.en[key] || key;
  // Count-aware selection is opt-in: a caller that passes `count` gets the
  // matching form (falling back to `_other`, then to the base key), so every
  // existing t(key, {…}) call is unaffected.
  if (typeof params.count === 'number') {
    text = dict[`${key}_${pluralForm(currentLocale, params.count)}`] || dict[`${key}_other`] || text;
  }
  // R-36: one pass with a replacer function -- values are inserted
  // literally ($& is not expanded) and never re-scanned for placeholders.
  return text.replace(/\{(\w+)\}/g, (match, name) => (
    Object.hasOwn(params, name) ? String(params[name]) : match
  ));
}

// F16-19: raw backend message families (src-tauri/src) mapped to i18n keys
// by substring, like widget.js's old 3-entry table but shared and complete
// for the parametric-free families. Unmatched messages fall through
// verbatim. Parametric families (model names, counts) are deliberately NOT
// mapped: localizing them would drop their interpolated values.
const BACKEND_MESSAGE_I18N = [
  ["Couldn't hear that clearly", 'voice.empty'],
  ['Tamtama heard only your technical terms', 'voice.vocabEchoHeld'],
  ['No audio was recorded', 'voice.empty'],
  ['No speech API key', 'widget.missingKey'],
  ['No speech-to-text base URL', 'widget.missingKey'],
  ['No active stream session', 'err.noStreamSession'],
  ['Stream task has stopped', 'err.noStreamSession'],
  ['A stream is already active', 'err.streamBusy'],
  ['Recording is too large', 'err.tooLarge'],
  ['Audio chunk is too large', 'err.tooLarge'],
  ['Invalid base64 audio', 'err.badAudio'],
  ['Text is too long', 'err.tooLong'],
  ['No reliable paste target', 'err.noPasteTarget'],
  ['runs as administrator', 'err.elevatedTarget'],
  ['Injection cancelled', 'err.injectionCancelled'],
  ['Settings are showing defaults', 'err.readFailurePending'],
  ['WebSocket closed unexpectedly', 'err.streamDied'],
  ['WebSocket error', 'err.streamDied'],
  ['WebSocket connection lost', 'err.streamDied'],
  ['streaming timed out (read-idle)', 'err.streamIdle'],
  ['stream exceeded its budget', 'err.streamDied'],
  ['sent an oversized frame', 'err.streamDied'],
  ['The speech stream stopped accepting audio', 'err.streamChunkFailures'],
  ['This provider does not accept', 'err.mimeRetry'],
  ['No Speech-to-Text model selected', 'err.noModel'],
  // M30: the two readiness reasons of voice_status.
  ['No speech endpoint is configured', 'err.noEndpoint'],
  ['Add your speech API key', 'widget.missingKey'],
  ['No text transformation API key', 'test.noTextKey'],
  ['No speech API key is configured', 'test.noSttKey'],
  ['is a standard Windows shortcut', 'set.hotkeyReserved'],
  // A streaming take on Auto with a provider that cannot detect the language.
  ['Deepgram cannot detect the spoken language', 'voice.deepgramAutoWarn'],
  ["Speechmatics' Enhanced real-time model cannot detect", 'voice.speechmaticsAutoWarn'],
  // X-7: an empty balance or a spending cap, from any provider.
  ['no credit or spending limit reached', 'err.noCredit'],
  // ai.rs network_error: no answer, or no connection at all.
  ['The AI provider did not answer in time', 'err.timeout'],
  ['The AI provider is not reachable', 'err.unreachable'],
];

// M30: connection-test results carry values (model names, counts, the
// provider's own error). Each whole message is matched and its values are put
// back into the translated sentence, isolated so Latin text sits correctly in
// an Arabic line. Capture names: {a}, {b} for text, {n} for a count.
const isolate = (v) => `⁦${v}⁩`;
const BACKEND_MESSAGE_PATTERNS = [
  // Settings::new load warnings (config.rs), one per line.
  [/^These settings were written by a newer Tamtama \(layout (\d+)\); anything that version added is ignored here and is lost on the next save\.$/, 'load.newer', ['n']],
  [/^Some settings could not be read and kept their defaults: ([\s\S]*?)\. A sanitized copy of the previous settings \(obsolete keys removed, plaintext API keys redacted\) was written to config\.json\.bak\.$/, 'load.dropped', ['a']],
  [/^Some settings could not be read and kept their defaults: ([\s\S]*?)\. A sanitized copy of the previous settings \(obsolete keys removed, plaintext API keys redacted\) was written to config\.json\.bak \(backup could not be written\)\.$/, 'load.droppedNoBackup', ['a']],
  [/^The speech-to-text base URL had a query or fragment, which was removed\.$/, 'load.sttUrlTrimmed', []],
  [/^The text model base URL had a query or fragment, which was removed\.$/, 'load.textUrlTrimmed', []],
  [/^The speech-to-text base URL was invalid or unsafe and was reset to the default\.$/, 'load.sttUrlReset', []],
  [/^The text model base URL was invalid or unsafe and was reset to the default\.$/, 'load.textUrlReset', []],
  [/^The stored speech-to-text API key was saved for ([\s\S]*?), but the settings now point elsewhere \(changed outside the app\), so it is not used\. Re-enter the key or set the address back\.$/, 'load.sttKeyHost', ['a']],
  [/^The stored text model API key was saved for ([\s\S]*?), but the settings now point elsewhere \(changed outside the app\), so it is not used\. Re-enter the key or set the address back\.$/, 'load.textKeyHost', ['a']],
  [/^One or more stored API keys could not be decrypted on this device and can be re-entered or reset\.$/, 'load.keysUnreadable', []],
  [/^Config could not be parsed \(([\s\S]*?)\); using defaults\. The previous file was saved with a \.corrupt extension\.$/, 'load.unparsed', ['a']],
  [/^Config could not be parsed \(([\s\S]*?)\); using defaults\. The previous file was saved with a \.corrupt extension \(backup could not be written\)\.$/, 'load.unparsedNoBackup', ['a']],
  [/^Config could not be read \(([\s\S]*?)\); using defaults\. Nothing has been overwritten yet\.$/, 'load.unread', ['a']],
  // Feature C: command mode.
  [/^Set a command shortcut first\.$/, 'command.errNotSet', []],
  [/^The command was not started\. Hold the command shortcut again\.$/, 'command.errNotStarted', []],
  [/^A command result cannot be corrected\.$/, 'command.errNotCorrectable', []],
  [/^The command shortcut must differ from the dictation shortcut\.$/, 'command.errSame', []],
  [/^Select text in another app first, then hold the command shortcut\.$/, 'command.errNoTarget', []],
  [/^Commands do not work in a terminal\.$/, 'command.errTerminal', []],
  [/^Commands do not work in a password field\.$/, 'command.errPassword', []],
  [/^This text cannot be edited, so a command cannot change it\.$/, 'command.errReadOnly', []],
  [/^The target app runs as administrator, so Windows blocks keystrokes from Tamtama\.$/, 'command.errElevated', []],
  [/^The selection changed, so nothing was replaced\. The result is on the clipboard\.$/, 'command.errChanged', []],
  [/^Select some text first, then hold the command shortcut\.$/, 'command.errNoSelection', []],
  [/^The selection is too long for a command \(at most 6,000 characters\)\.$/, 'command.errTooLong', []],
  [/^The text model's reply to the command could not be read\.$/, 'command.errUnreadable', []],
  [/^The text model returned no text for the command\.$/, 'command.errEmpty', []],
  [/^Failed to send Ctrl\+C keystrokes\.$/, 'command.errCopy', []],
  [/^Connected successfully — (\d+) models available\.$/, 'test.okCount', ['n']],
  [/^Connected, but neither '(.+)' nor '(.+)' was found in the provider model list\.$/, 'test.neitherModel', ['a', 'b']],
  [/^Connected, but STT model '(.+)' was not found in the provider model list\.$/, 'test.sttModelMissing', ['a']],
  [/^Connected, but Text model '(.+)' was not found in the provider model list\.$/, 'test.textModelMissing', ['a']],
  [/^Connected to Speech \(STT\) successfully\.$/, 'test.sttOnlyOk', []],
  [/^Connected to Speech \(STT\), but model '(.+)' was not found\.$/, 'test.sttOnlyModelMissing', ['a']],
  [/^Connected to Text LLM successfully\.$/, 'test.textOnlyOk', []],
  [/^Connected to Text LLM, but model '(.+)' was not found\.$/, 'test.textOnlyModelMissing', ['a']],
  [/^STT connected successfully \((\d+) models available\)$/, 'test.sttOkCount', ['n']],
  [/^STT connected, but model '(.+)' was not found \((\d+) models available\)$/, 'test.sttModelMissingCount', ['a', 'n']],
  [/^Text model connected successfully \((\d+) models available\)$/, 'test.textOkCount', ['n']],
  [/^Text endpoint reached, but model '(.+)' was not found \((\d+) models available\)$/, 'test.textModelMissingCount', ['a', 'n']],
  [/^STT connection failed: ([\s\S]*)$/, 'test.sttFailed', ['a']],
  [/^STT capability check failed: ([\s\S]*)$/, 'test.sttCapabilityFailed', ['a']],
  [/^Text transformation connection failed: ([\s\S]*)$/, 'test.textFailed', ['a']],
  // R-14: the short reasons a key or route check gives.
  [/^HTTP (\d+) \(the API key was rejected\)$/, 'test.httpKeyRejected', ['n']],
  [/^HTTP (\d+) \(the provider could not check the key\)$/, 'test.httpNotVerified', ['n']],
  [/^HTTP (\d+) \((.+?) could not check the key\)$/, 'test.httpNotVerifiedBy', ['n', 'a']],
  [/^HTTP (\d+) \(the upload route redirects; uploads would fail\)$/, 'test.uploadRedirects', ['n']],
  [/^HTTP 405 \(the upload route does not accept uploads\)$/, 'test.uploadNotAccepted', []],
  // The full test names the service in front of each failure.
  [/^STT: ([\s\S]*)$/, 'test.sttLabelled', ['a']],
  [/^Text LLM: ([\s\S]*)$/, 'test.textLabelled', ['a']],
  // X-7: no credit, with the host and the provider's own reason.
  [/^[\s\S]*?no credit or spending limit reached at (\S+) \(HTTP (\d+)\): ([\s\S]*)$/, 'err.noCreditDetail', ['a', 'n', 'b']],
  [/^[\s\S]*?no credit or spending limit reached at (\S+) \(HTTP (\d+)\)\.$/, 'err.noCreditAt', ['a', 'n']],
  // 4.10: the streaming providers' own failures (stt_stream/*.rs).
  [/^(\S+) rejected the API key \(([^)]*)\)([\s\S]*)$/, 'err.streamKeyRejected', ['a', 'b', 'c']],
  [/^Streaming error from (\S+) \(([^)]*)\): ([\s\S]*)$/, 'err.streamErrorFrom', ['a', 'b', 'c']],
  [/^Streaming error from (\S+) \(([^)]*)\)\.?$/, 'err.streamErrorCode', ['a', 'b']],
  [/^(\S+) usage limit reached \(([^)]*)\)([\s\S]*)$/, 'err.streamLimit', ['a', 'b', 'c']],
  [/^The (\S+) model is not available \(([^)]*)\)([\s\S]*)$/, 'err.streamModelUnavailable', ['a', 'b', 'c']],
  [/^(\S+) refused the request \(a long technical terms list can cause this\) \(([^)]*)\)([\s\S]*)$/, 'err.streamRefusedVocab', ['a', 'b', 'c']],
  [/^(\S+) closed the connection before (?:the session began|recognition started)([\s\S]*)\.$/, 'err.streamClosedEarly', ['a', 'c']],
  [/^Failed to connect to (\S+) WebSocket within (\d+)s\.$/, 'err.streamConnectTimeout', ['a', 'n']],
  [/^(\S+) did not start (?:the session|recognition) within (\d+)s\.$/, 'err.streamStartTimeout', ['a', 'n']],
  // X-5: a streaming provider's own close code and reason.
  [/^(\S+) closed the connection \(([\s\S]*)\)\.$/, 'err.streamClosedBy', ['a', 'b']],
  // ai.rs error_message: {s} is the stage, {a} the host, {b} the provider's reason.
  [/^(.+?) API key was rejected by (\S+) \(HTTP (\d+)\)\. Check it in Settings → Voice & AI\.$/, 'err.keyRejectedBy', ['s', 'a', 'n']],
  [/^(.+?) rejected the API key \(HTTP (\d+)\)\. Check the key in Settings → Voice & AI\.$/, 'err.keyRejected', ['a', 'n']],
  [/^(.+?) rate limit reached for (\S+) \(HTTP 429\)\. Wait a moment and try again\.$/, 'err.rateLimit', ['s', 'a']],
  [/^(.+?) rate limit reached for (\S+) \(HTTP 429\): ([\s\S]*)$/, 'err.rateLimitDetail', ['s', 'a', 'b']],
  [/^(.+?) payload too large for (\S+) \(HTTP 413\)\.$/, 'err.tooLargeAt', ['s', 'a']],
  [/^(.+?) payload too large for (\S+) \(HTTP 413\): ([\s\S]*)$/, 'err.tooLargeAtDetail', ['s', 'a', 'b']],
  [/^(.+?) route not found on (\S+) \(HTTP 404\)\. Check endpoint URL and model\.$/, 'err.routeNotFound', ['s', 'a']],
  [/^(.+?) request to (\S+) failed \(HTTP (\d+)\)\.$/, 'err.httpFailed', ['s', 'a', 'n']],
  [/^(.+?) error from (\S+) \(HTTP (\d+)\): ([\s\S]*)$/, 'err.httpError', ['s', 'a', 'n', 'b']],
];

// The stage names ai.rs puts in front of an HTTP failure.
const STAGE_KEYS = {
  'Speech-to-Text': 'stage.stt',
  'Text Transformation': 'stage.text',
  Translation: 'stage.translate',
  'Model list': 'stage.models',
};

/** Localize a raw backend message; falls through verbatim when unmatched. */
export function localizeBackendMessage(msg) {
  const text = String(msg || '');
  // R-14: a connection test joins its success and each failure with " | ";
  // each part is its own message.
  if (text.includes(' | ')) return text.split(' | ').map(localizeBackendMessage).join(' | ');
  for (const [pattern, key, names] of BACKEND_MESSAGE_PATTERNS) {
    const m = pattern.exec(text);
    if (!m) continue;
    const params = {};
    names.forEach((name, i) => {
      const value = m[i + 1] ?? '';
      if (name === 'n') params[name] = value;
      else if (name === 's' && STAGE_KEYS[value]) params[name] = t(STAGE_KEYS[value]);
      // A nested failure (the provider's reason) may itself be a mapped message.
      else params[name] = isolate(localizeBackendMessage(value));
    });
    // R-21: a model count picks its plural form (Arabic has six).
    if (key.endsWith('Count') && params.n !== undefined) params.count = Number(params.n);
    return t(key, params);
  }
  const hit = BACKEND_MESSAGE_I18N.find(([prefix]) => text.includes(prefix));
  return hit ? t(hit[1]) : text;
}

/** The settings load warnings, one per line, each localized. */
export function localizeLoadWarning(warning) {
  return String(warning || '').split('\n').map(localizeBackendMessage).join(' ');
}

/**
 * The one text shown for a thrown error, in every window: the backend's
 * message, localized where a translation exists, without the English
 * "Error: " that String(err) puts in front of it.
 */
export function errorText(err) {
  const raw = err instanceof Error ? err.message : String(err ?? '');
  // api.js's own message when the IPC bridge is missing (not a Rust string).
  if (raw.includes('The Tamtama core is not available')) return t('voice.coreUnavailable');
  const text = localizeBackendMessage(raw.replace(/^Error:\s*/, '').trim());
  return text || t('common.error');
}

/** The values a translated element carries in `data-i18n-args` (JSON). */
function i18nArgs(el) {
  try {
    return el.dataset.i18nArgs ? JSON.parse(el.dataset.i18nArgs) : {};
  } catch {
    return {};
  }
}

export function applyI18n(root = document) {
  root.querySelectorAll('[data-i18n]').forEach((el) => {
    const key = el.dataset.i18n;
    if (key) el.textContent = t(key, i18nArgs(el));
  });
  root.querySelectorAll('[data-i18n-placeholder]').forEach((el) => {
    const key = el.dataset.i18nPlaceholder;
    if (key) el.placeholder = t(key);
  });
  root.querySelectorAll('[data-i18n-title]').forEach((el) => {
    const key = el.dataset.i18nTitle;
    if (key) el.title = t(key);
  });
  root.querySelectorAll('[data-i18n-aria]').forEach((el) => {
    const key = el.dataset.i18nAria;
    if (key) el.setAttribute('aria-label', t(key));
  });
}
