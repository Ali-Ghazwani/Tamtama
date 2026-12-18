import js from '@eslint/js';
import globals from 'globals';

// Pragmatic flat config for a zero-framework ESM codebase: runtime UI code
// runs in WebView2 (browser globals), tests and build scripts run in Node
// with jsdom-provided DOM globals available. Both environments are declared
// everywhere because the split is not clean (vite.config.js is Node but
// reads none of it; tests use `document` freely).
export default [
  {
    ignores: [
      'dist/**',
      'node_modules/**',
      'src-tauri/target/**',
      'src-tauri/gen/**',
      'design/**',
      // vitest --coverage HTML report (generated, gitignored).
      'coverage/**',
      // Generated copies: tool output and git worktrees.
      'out/**',
      '.claude/**',
      '.worktrees/**',
    ],
  },
  js.configs.recommended,
  {
    // AudioWorklet modules run in a dedicated scope with its own globals
    // (AudioWorkletProcessor, sampleRate, registerProcessor) that exist in
    // no standard env preset.
    files: ['src/assets/worklets/**'],
    languageOptions: {
      globals: {
        AudioWorkletProcessor: 'readonly',
        sampleRate: 'readonly',
        registerProcessor: 'readonly',
        currentTime: 'readonly',
      },
    },
  },
  {
    languageOptions: {
      ecmaVersion: 2024,
      sourceType: 'module',
      globals: {
        ...globals.browser,
        ...globals.node,
      },
    },
    rules: {
      // Best-effort catches are an established pattern in this codebase
      // (delivery telemetry, warm-mic probes): an empty catch block is
      // allowed, an empty block anywhere else still fails.
      'no-empty': ['error', { allowEmptyCatch: true }],
      // Unused function parameters are common in event/invoke shims, and an
      // unused catch binding is fine; the leading-underscore convention opts
      // a variable out explicitly.
      'no-unused-vars': [
        'error',
        { args: 'none', caughtErrors: 'none', varsIgnorePattern: '^_' },
      ],
    },
  },
];
