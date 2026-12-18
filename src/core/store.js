/**
 * Reactive state store for Tamtama.
 */

// The shape is the actual state, not a couch for unrelated values. The old
// `theme` and `locale` fields were never read (theme/locale flow through
// `config.general` and `document.documentElement`), so their value could change
// with no observable difference. Dead fields are deleted rather than guarded by
// a test.
const state = {
  config: null,
  voice: null,
  sttLatency: null,
  textLatency: null,
};

export function getState() {
  return state;
}

export function setState(patch) {
  Object.assign(state, patch);
  return state;
}
