/**
 * Delivery of a transcript: auto-copy, paste with the typed fallback,
 * auto-Enter, clipboard rollback, and the queue of carried text that waits
 * for a newer take.
 */
import { t } from '../i18n/index.js';
import { api } from '../core/api.js';
import { getState } from '../core/store.js';
import { isAutoPasteEnabled } from '../core/defaults.js';
import { vs } from './state.js';
import {
  autoEnterFor,
  enterTargetFor,
  isSuperseded,
  newerTakeInFlight,
  takeCarried,
} from './carry.js';
import {
  CLIPBOARD_RESTORE_DELAY_MS,
  discardClipboardSnapshot,
  restoreClipboardSnapshot,
  takeClipboardSnapshot,
  wasCancelled,
  wasSentThenCancelled,
  writeTextSilentlyToClipboard,
} from './clipboard.js';
import { logDelivery, notify } from './notices.js';
import { isCommandTake } from './take-state.js';

/**
 * Delivers the current take with any carried text in front of it (M8).
 * Everything is pasted once, as one text.
 */
export function deliverTake(transcript, processed, take) {
  const { text: before, takes } = takeCarried();
  if (!before) {
    vs.lastDelivery = setTranscript(transcript, processed, take);
    return;
  }
  logDelivery('deliver=joined');
  const own = (processed || transcript || '').trim();
  vs.lastDelivery = setTranscript(own ? `${before} ${own}` : before, '', take, own ? [...takes, take] : takes);
}

/**
 * A result that arrived for a take that is no longer the current one. If the
 * take was cancelled, it is dropped. If a newer take merely replaced it, its
 * text waits for that take; when no take is running any more it is pasted now.
 */
export function keepSupersededResult(take, res) {
  // Feature C: a command's instruction is never pasted as dictation.
  if (isCommandTake(take)) return;
  carryUndelivered(take, (res?.processed || res?.transcript || '').trim());
}

/** Pastes carried text on its own once no take is running and no paste is in flight. */
export function deliverCarriedWhenIdle() {
  if (!vs.carried.length || newerTakeInFlight()) return;
  vs.lastDelivery = vs.lastDelivery.catch(() => {}).then(() => {
    if (!vs.carried.length || newerTakeInFlight()) return undefined;
    const { text, takes } = takeCarried();
    return setTranscript(text, '', vs.generation, takes);
  });
}

/**
 * @param {number[]} [enterTakes] the takes the text came from; auto-Enter goes
 *   only into the window they started in (R-03).
 */
async function setTranscript(text, processed, take = vs.generation, enterTakes = [take]) {
  vs.deliveriesInFlight += 1;
  if (vs.deliveriesInFlight === 1) vs.onDeliveryBusy?.(true);
  try {
    return await deliverTranscript(text, processed, take, enterTakes);
  } finally {
    vs.deliveriesInFlight -= 1;
    if (vs.deliveriesInFlight === 0) vs.onDeliveryBusy?.(false);
  }
}

async function deliverTranscript(text, processed, take, enterTakes) {
  const targetText = (processed || text || '').trim();
  const cfg = getState().config;
  const autoEnter = autoEnterFor(enterTakes, cfg);
  // A cancel (Escape, the cancel button) bumps `generation` but does not
  // abort this in-flight call -- its caller checked the epoch before invoking
  // it, not after. Re-check before every side effect a cancelled take must
  // not still perform: clipboard writes and keystroke injection outlive the
  // take that produced them otherwise, landing in whatever the user focused
  // next.
  if (targetText && take === vs.generation) {
    if (cfg?.voice?.autoCopy) {
      const copySnapshot = await takeClipboardSnapshot();
      if (take === vs.generation) {
        const ok = await writeTextSilentlyToClipboard(targetText, copySnapshot?.id);
        if (take !== vs.generation) {
          // F29: roll back unless the clipboard demonstrably moved on.
          await restoreClipboardSnapshot(copySnapshot);
        } else if (ok) {
          notify(t('common.copied'), '', 'success');
        }
      }
      discardClipboardSnapshot(copySnapshot);
    }
    if (isAutoPasteEnabled(cfg?.general) && take === vs.generation) {
      if (!autoEnter) {
        // Logged here, once per take, so a field report of "Enter never
        // pressed" is answerable from the log when the cause is a toggle
        // that was flipped but never saved.
        logDelivery('autoenter=off');
      }
      // Hoisted so every cancel path below can roll the clipboard back.
      let priorSnapshot = null;
      let pasteText;
      let pasteWritten = false;
      // A cancelled take must not leave the dictation on the clipboard: the
      // paste route owns that write unless auto-copy asked to keep it.
      const rollbackPasteWrite = async () => {
        if (pasteWritten && !cfg?.voice?.autoCopy) {
          return restoreClipboardSnapshot(priorSnapshot);
        }
        return 'none';
      };
      // After a delivery: the old clipboard comes back, and the user hears
      // when it could not come back whole.
      const restoreAfterDelivery = async () => {
        const outcome = await rollbackPasteWrite();
        if (take !== vs.generation) return;
        if (!priorSnapshot) {
          notify(t('voice.clipboardUsedTitle'), t('voice.clipboardUsedDesc'));
        } else if (outcome === 'partial') {
          notify(t('voice.clipboardPartialTitle'), t('voice.clipboardPartialDesc'));
        }
      };
      // Ctrl+V may already have gone out (the paste resolved "done", or threw
      // after sending): the target reads the clipboard asynchronously, so the
      // same hold as the success path applies before the rollback.
      const rollbackAfterHold = async () => {
        await new Promise((resolve) => setTimeout(resolve, CLIPBOARD_RESTORE_DELAY_MS));
        await rollbackPasteWrite();
      };
      const restoreAfterTypedDelivery = async () => {
        if (!pasteWritten || cfg?.voice?.autoCopy) return;
        if (!priorSnapshot) {
          if (take === vs.generation) notify(t('voice.clipboardUsedTitle'), t('voice.clipboardUsedDesc'));
          return;
        }
        await new Promise((resolve) => setTimeout(resolve, CLIPBOARD_RESTORE_DELAY_MS));
        await restoreAfterDelivery();
      };
      // H-11: no keystroke has gone out yet, so a newer take may carry it.
      const handOver = () => carryUndelivered(take, targetText, enterTakes);
      try {
        await new Promise((resolve) => setTimeout(resolve, 60));
        if (take !== vs.generation) return handOver();

        // Auto-copy keeps the take on the clipboard: nothing to put back.
        if (!cfg?.voice?.autoCopy) priorSnapshot = await takeClipboardSnapshot();
        if (take !== vs.generation) return handOver();

        // DSS-06: a console runs every pasted line, so for a terminal target
        // the backend merges the line breaks into spaces before the text
        // reaches the clipboard. FAIL SAFE: when that answer is unavailable
        // (IPC error, non-string reply) the target is unknown, so paste one
        // line -- a flattened take in an editor is cosmetic, a multi-line
        // paste into a shell runs several commands (and auto-Enter the last).
        try {
          pasteText = await api.pasteTextForTarget(targetText);
          if (typeof pasteText !== 'string') throw new Error('no paste text');
        } catch (_) {
          pasteText = targetText.replace(/\s*[\r\n]+\s*/g, ' ').trim();
        }
        if (take !== vs.generation) return handOver();
        const ok = await writeTextSilentlyToClipboard(pasteText, priorSnapshot?.id);
        if (!ok) {
          throw new Error('Clipboard write failed before paste');
        }
        pasteWritten = true;
        if (take !== vs.generation) {
          await rollbackPasteWrite();
          return handOver();
        }
        const pasteOutcome = await api.injectPaste();
        if (wasCancelled(pasteOutcome)) {
          // Ctrl+V never went out: nothing can read the clipboard, restore now.
          logDelivery('deliver=paste cancelled');
          await rollbackPasteWrite();
          return handOver();
        }
        if (wasSentThenCancelled(pasteOutcome)) {
          // H-13: the keys went out before the cancel landed. The target may
          // still read the clipboard, so the same hold applies before the
          // rollback, and the text is not carried (it may have arrived).
          logDelivery('deliver=paste sent-cancelled');
          await rollbackAfterHold();
          return;
        }
        if (take !== vs.generation) {
          // Escape / cancelTake landed while the paste was in flight and the
          // paste went through anyway: no Enter, no success log for a dead take.
          await rollbackAfterHold();
          return;
        }
        logDelivery('deliver=paste ok');

        // Auto-Enter: a best-effort suffix to a DELIVERED take. Its failure
        // must stay inside this inner catch -- falling through to the outer
        // one would rerun delivery as the typed fallback and retype the whole
        // transcript over a mere Enter hiccup.
        if (autoEnter && take === vs.generation) {
          logDelivery('autoenter=on');
          try {
            if (wasCancelled(await api.injectEnter(await enterTargetFor(enterTakes)))) {
              logDelivery('autoenter=cancelled');
            }
          } catch (enterErr) {
            console.warn('Auto-enter after paste failed:', enterErr);
            logDelivery('autoenter=failed');
          }
        }

        if (!cfg?.voice?.autoCopy) {
          await new Promise((resolve) => setTimeout(resolve, CLIPBOARD_RESTORE_DELAY_MS));
          // The user may have copied something else during the hold; Rust
          // restores only while the clipboard still holds our write (R-54).
          await restoreAfterDelivery();
        }
      } catch (err) {
        if (take !== vs.generation) {
          await rollbackAfterHold();
          return;
        }
        // The backend refused because no reliable paste target exists: the
        // transcript is already on the clipboard, so the typing fallback -
        // which types into whatever is focused - must not run either.
        // F-05: the target runs elevated; Windows would drop typed keys too, so
        // the typing fallback must not run. The text is on the clipboard.
        if (String(err?.message || err).includes('runs as administrator')) {
          logDelivery('deliver=skipped:elevated');
          const elevatedText = t('err.elevatedTarget');
          notify(t('common.error'), elevatedText, 'error');
          vs.onDeliveryFailed(elevatedText);
          return;
        }
        if (String(err?.message || err).includes('No reliable paste target')) {
          // H-08: the text is on the clipboard but went nowhere. Say so on the
          // pill, where the user is looking; the control panel is usually hidden.
          logDelivery('deliver=skipped:no-target');
          const noTargetText = t('voice.noTargetCopied');
          notify(t('common.copied'), noTargetText, 'info');
          vs.onDeliveryFailed(noTargetText);
          return;
        }
        logDelivery('deliver=paste failed');
        if ([...targetText].length > vs.maxTypedTextChars) {
          // F-10: typing this would be minutes of keystrokes into whatever
          // has focus. Leave the take on the clipboard for the user.
          logDelivery('deliver=skipped:too-long-to-type');
          await writeTextSilentlyToClipboard(targetText);
          const tooLongText = t('voice.tooLongToType');
          notify(t('common.copied'), tooLongText, 'info');
          vs.onDeliveryFailed(tooLongText);
          return;
        }
        console.warn('Auto-paste primary route error, trying typing fallback:', err);
        try {
          if (api.injectText) {
            const typedOutcome = await api.injectText(targetText);
            if (wasCancelled(typedOutcome) || wasSentThenCancelled(typedOutcome)) {
              logDelivery('deliver=typed cancelled');
              // The failed paste may have sent Ctrl+V before erroring.
              await rollbackAfterHold();
              return;
            }
            logDelivery('deliver=typed ok');
            // Same delivery-succeeded-only rule as the paste route above.
            if (autoEnter && take === vs.generation) {
              logDelivery('autoenter=on');
              try {
                if (wasCancelled(await api.injectEnter(await enterTargetFor(enterTakes)))) {
                  logDelivery('autoenter=cancelled');
                }
              } catch (enterErr) {
                console.warn('Auto-enter after typing failed:', enterErr);
                logDelivery('autoenter=failed');
              }
            }
            // H-09: the paste route put the dictation on the clipboard before it
            // failed. Typing delivered it, so the user's own clipboard comes
            // back under the same hold-and-compare rule as after a paste.
            await restoreAfterTypedDelivery();
          } else {
            throw new Error('injectText is not available', { cause: err });
          }
        } catch (fallbackErr) {
          logDelivery('deliver=typed failed');
          console.error('Typing fallback failed:', fallbackErr);
          // t() returns the key itself for a missing string, never an empty one.
          const failedText = t('voice.pasteFailed');
          notify(t('common.error'), failedText, 'error');
          // The pill is already in its done state (setTranscript runs
          // onTranscribed first), so the failure must be painted on it here.
          // The widget skips the badge while a take is live (see widget.js).
          vs.onDeliveryFailed(failedText);
        }
      } finally {
        // Paths that leave the take on the clipboard (no target, elevated,
        // failed typing) never restore: free the snapshot.
        discardClipboardSnapshot(priorSnapshot);
      }
    }
  }
}

/**
 * H-11: a newer take started while this take's paste was still being prepared
 * (no keystroke sent yet). The text is not lost: it waits for the newer take
 * like any M8 text. A cancelled take is dropped as before.
 */
/**
 * @param {number[]} [takes] every take the text came from (joined text keeps
 *   them all, so auto-Enter still sees every window -- review N-01).
 */
function carryUndelivered(take, text, takes = [take]) {
  if (!isSuperseded(take) || !text) return;
  vs.carried.push({ take, text, takes });
  vs.carried.sort((a, b) => a.take - b.take);
  logDelivery('deliver=carried');
  deliverCarriedWhenIdle();
}
