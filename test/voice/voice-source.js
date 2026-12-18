// Source-text helpers for the tests that pin a property of the voice engine by
// matching its code. The engine is split across the files of src/voice/, so a
// check of the form "the engine never contains X" must read all of them, and a
// check about one function reads the module that owns it.
import { readFileSync, readdirSync } from 'node:fs';

const DIR = 'src/voice';

/** The engine's module files, the entry (voice.js) first and the rest by name. */
export function voiceFiles() {
  const names = readdirSync(DIR).filter((f) => f.endsWith('.js')).sort();
  return ['voice.js', ...names.filter((f) => f !== 'voice.js')];
}

/** Text of one engine module, e.g. voiceFile('stop.js'). */
export function voiceFile(name) {
  return readFileSync(`${DIR}/${name}`, 'utf8');
}

/** Text of the whole engine: every module of src/voice/ joined. */
export function voiceSource() {
  return voiceFiles().map(voiceFile).join('\n');
}
