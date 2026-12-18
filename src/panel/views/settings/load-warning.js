/**
 * Shows a settings load warning once per distinct message.
 */
import { getState } from '../../../core/store.js';
import { toast, errorToast } from '../../../components/toast.js';
import { t, localizeLoadWarning, errorText } from '../../../i18n/index.js';
import { api } from '../../../core/api.js';

let lastShownLoadWarning = null;

export function displayLoadWarning() {
  const cfg = getState().config || {};
  const warning = cfg.loadWarning;
  // The acknowledge call below is not awaited, and this function is not
  // awaited by its own callers either -- a tamtama://config event racing
  // that write can call this again while the backend still reports the same
  // warning. Without this guard that re-shows the same toast a second time.
  if (!warning || warning === lastShownLoadWarning) return;
  lastShownLoadWarning = warning;
  // M25: the backend keeps its write gate closed until the user acknowledges
  // (a config that did not parse or read is still on disk, unread). Showing a
  // 4 s toast is not acknowledging, so the toast stays until the button is
  // pressed, and a failed acknowledge keeps it open. The widget and menu
  // windows also fetch the config at boot; none of them acknowledges.
  toast({
    title: t('common.error'),
    desc: localizeLoadWarning(warning),
    variant: 'error',
    persistent: true,
    action: {
      label: t('set.loadWarningAck'),
      // A rejected acknowledge leaves the toast (and the backend gate) in
      // place; say so, then rethrow so the toast keeps its button.
      onClick: () => api.acknowledgeLoadWarning().catch((err) => {
        errorToast(t('common.error'), errorText(err));
        throw err;
      }),
    },
  });
}
