// A stand-in for the Tauri bridge, added before any page script runs. Every
// command resolves; get_config returns the locale under test.
export function ipcMock(locale) {
  return `
    (() => {
      const config = { general: { locale: ${JSON.stringify(locale)}, theme: 'light', uiScale: 1 }, voice: {}, ai: {} };
      const replies = {
        get_config: config,
        voice_status: { ready: false, hotkeyOk: true, commandHotkeyOk: true },
      };
      window.__TAURI__ = {
        core: { invoke: async (cmd) => (cmd in replies ? replies[cmd] : null) },
        event: { listen: async () => () => {}, emit: async () => {} },
      };
    })();
  `;
}
