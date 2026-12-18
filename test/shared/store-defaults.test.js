import { describe, it, expect } from 'vitest';
import { getState } from '../../src/core/store.js';

describe('store initial state', () => {
  // store.js once carried dead `theme`/`locale` fields that nothing read. They
  // are removed. The live shape is asserted here so a change that strips
  // `config`/`voice` from the module's initial state fails at once.
  it('starts with the live defaults before any setState', () => {
    expect(getState()).toEqual({
      config: null,
      voice: null,
      sttLatency: null,
      textLatency: null,
    });
  });
});
