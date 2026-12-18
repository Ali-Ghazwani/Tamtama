import { describe, expect, it } from 'vitest';
import { voiceFile, voiceFiles } from '../voice/voice-source.js';
import { widgetFile, widgetFiles } from '../widget/widget-source.js';

// F06: the debug_log IPC command persists whatever the renderer sends (the
// backend bounds length and rate, not content), so the contract that no
// dictated text reaches the rolling log lives at the call sites. Every
// webDebugLog/logDelivery interpolation must name a diagnostic label or an
// internal enum/number -- never a variable that carries transcript, audio, or
// delivered-text content.
// Each entry: [label, logging function, [file name, text] of every module that may call it].
const SOURCES = [
  ['src/widget/*.js', 'webDebugLog', widgetFiles().map((f) => [`src/widget/${f}`, widgetFile(f)])],
  ['src/voice/*.js', 'logDelivery', voiceFiles().map((f) => [`src/voice/${f}`, voiceFile(f)])],
];

const FORBIDDEN = /transcript|processed|targetText|lastResult|chunks|\bclip\b|\btext\b/;

describe('renderer diagnostics never interpolate dictated content', () => {
  for (const [label, fn, files] of SOURCES) {
    it(`${label} :: ${fn}() arguments carry labels only`, () => {
      let calls = 0;
      for (const [file, text] of files) {
        text.split('\n').forEach((line, i) => {
          if (!new RegExp(`\\b${fn}\\s*\\(`).test(line)) return;
          calls += 1;
          expect(line, `${file}:${i + 1} must keep the diagnostic call on one line`).toContain(')');
          for (const expr of [...line.matchAll(/\$\{([^}]*)\}/g)].map((m) => m[1])) {
            expect(
              expr,
              `${file}:${i + 1} interpolates a dictated-content carrier: ${expr}`
            ).not.toMatch(FORBIDDEN);
          }
        });
      }
      expect(calls, `${label} must still contain ${fn} call sites`).toBeGreaterThan(0);
    });
  }
});
