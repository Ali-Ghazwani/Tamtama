// R-47: the microphone stage read "ready" only from device labels, which
// Windows/WebView2 hides until a page has used the mic. A healthy install
// with permission granted showed "Microphone blocked", and one where the mic
// already worked showed "Allow microphone".
import { describe, it, expect } from 'vitest';
import { resolveMicPillState, resolveMicPillKey } from '../../src/panel/views/settings.js';

const unlabeled = [{ kind: 'audioinput', label: '' }];

describe('the microphone stage', () => {
  it('granted with an unlabeled mic is ready', () => {
    const state = resolveMicPillState(unlabeled, 'granted');
    expect(state).toEqual({ class: 'pill ok' });
    expect(resolveMicPillKey('granted', state, unlabeled)).toBe('dash.ready');
  });

  it('a mic that already worked in this session is ready even while the API says prompt', () => {
    const state = resolveMicPillState(unlabeled, 'prompt', true);
    expect(state).toEqual({ class: 'pill ok' });
  });

  it('granted with no input device at all says there is no microphone', () => {
    const state = resolveMicPillState([{ kind: 'audiooutput', label: 'Speakers' }], 'granted');
    expect(state).toEqual({ class: 'pill rec' });
    expect(resolveMicPillKey('granted', state, [])).toBe('dash.noMic');
  });

  it('denied stays blocked even if the mic worked earlier', () => {
    const state = resolveMicPillState(unlabeled, 'denied', true);
    expect(state).toEqual({ class: 'pill rec' });
    expect(resolveMicPillKey('denied', state, unlabeled)).toBe('dash.micDenied');
  });

  it('prompt with no use yet still asks', () => {
    const state = resolveMicPillState(unlabeled, 'prompt');
    expect(state).toEqual({ class: 'pill muted' });
    expect(resolveMicPillKey('prompt', state, unlabeled)).toBe('dash.micAllow');
  });
});
