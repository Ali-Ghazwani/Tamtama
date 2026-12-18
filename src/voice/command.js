/**
 * Feature C (command mode): the command shortcut's take asks Rust to begin
 * a command on the captured selection, then applies the spoken instruction
 * instead of delivering dictation.
 */
import { t } from '../i18n/index.js';
import { api } from '../core/api.js';
import { vs } from './state.js';
import { notify } from './notices.js';
import { cancelTake } from './stop.js';
import { COMMAND_MODE } from './take-state.js';

/**
 * Feature C: the command shortcut went down. Rust checks the target the press
 * captured and reads its selection while the user speaks; a refusal (no
 * selection, a terminal, an elevated app...) ends the take with its reason.
 */
export function beginCommand(take) {
  vs.takeKinds.set(take, COMMAND_MODE);
  const started = Promise.resolve()
    .then(() => api.commandBegin())
    .then(
      () => true,
      async (err) => {
        if (take !== vs.generation) return false;
        await cancelTake('command-refused');
        vs.onError(err instanceof Error ? err : new Error(String(err)));
        return false;
      },
    );
  vs.commandStarts.set(take, started);
}

/** Feature C: the instruction is heard; Rust runs it and pastes the result. */
export async function runCommand(take, instruction) {
  if (!(await vs.commandStarts.get(take)) || take !== vs.generation) return;
  try {
    const res = await api.commandApply(instruction);
    if (take !== vs.generation) return;
    if (res?.kind === 'answered') {
      notify(t('command.answeredTitle'), t('command.answeredDesc'), 'success');
    }
    const text = res?.kind === 'cancelled' ? '' : (res?.text || '').trim();
    vs.onTranscribed({ transcript: instruction, processed: text, text, mode: COMMAND_MODE });
  } catch (e) {
    if (take !== vs.generation) return;
    vs.onError(e instanceof Error ? e : new Error(String(e)));
  }
}
