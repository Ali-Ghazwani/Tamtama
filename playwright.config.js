import { defineConfig } from '@playwright/test';

// Accessibility checks of the three windows in the installed Microsoft Edge,
// the engine WebView2 runs. The pages come from the vite dev server with the
// Tauri bridge mocked (e2e/ipc-mock.js); no browser is downloaded.
export default defineConfig({
  testDir: 'e2e',
  fullyParallel: true,
  reporter: 'list',
  use: {
    channel: 'msedge',
    baseURL: 'http://127.0.0.1:4317',
  },
  webServer: {
    command: 'npx vite --host 127.0.0.1 --port 4317 --strictPort',
    url: 'http://127.0.0.1:4317/index.html',
    reuseExistingServer: false,
    timeout: 60_000,
  },
});
