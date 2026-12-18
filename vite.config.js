import { defineConfig } from 'vite';
import { resolve } from 'node:path';
import { copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync } from 'node:fs';

// Single source of truth for the product version. The UI never hardcodes the
// version (see test/repo/version.test.js); it is injected here from package.json
// so it cannot drift from the Rust/Tauri manifests.
const pkg = JSON.parse(readFileSync(resolve(process.cwd(), 'package.json'), 'utf8'));
const buildDate = new Date().toISOString().slice(0, 10);

// The silence auto-stop AudioWorklet module lives in src/assets/worklets/.
// Vite emits only assets the UI statically references, and the worklet is
// loaded dynamically at runtime. This plugin copies it verbatim into dist.
const WORKLETS_SRC = resolve(process.cwd(), 'src/assets/worklets');

function workletAssetsPlugin() {
  return {
    name: 'tamtama-worklets',
    apply: 'build',
    closeBundle() {
      if (!existsSync(WORKLETS_SRC)) return;
      const files = readdirSync(WORKLETS_SRC);
      if (!files.length) return;
      const outDir = resolve(process.cwd(), 'dist', 'assets', 'worklets');
      mkdirSync(outDir, { recursive: true });
      for (const f of files) {
        copyFileSync(resolve(WORKLETS_SRC, f), resolve(outDir, f));
      }
    },
  };
}

export default defineConfig({
  root: resolve(process.cwd(), 'src'),
  base: './',
  define: {
    __APP_VERSION__: JSON.stringify(pkg.version),
    __APP_BUILD_DATE__: JSON.stringify(buildDate),
  },
  plugins: [
    {
      // Vite's `define` substitutes in JS/TS only; the entry HTML carries the
      // version+date in a <dd>, so swap the placeholders there too.
      name: 'inject-app-version',
      transformIndexHtml(html) {
        return html
          .replace(/__APP_VERSION__/g, pkg.version)
          .replace(/__APP_BUILD_DATE__/g, buildDate);
      },
    },
    workletAssetsPlugin(),
  ],
  build: {
    outDir: resolve(process.cwd(), 'dist'),
    emptyOutDir: true,
    target: 'es2022',
    sourcemap: false,
    rollupOptions: {
      input: {
        main: resolve(process.cwd(), 'src/index.html'),
        widget: resolve(process.cwd(), 'src/widget.html'),
        menu: resolve(process.cwd(), 'src/menu.html'),
      },
    },
  },
  test: {
    root: resolve(process.cwd()),
    environment: 'jsdom',
    globals: true,
    include: ['test/**/*.test.js'],
    // T3-07: report-only instrumentation (no thresholds yet -- the baseline
    // must be measured before a floor is set). `npm test` stays fast and
    // uninstrumented; CI and the release workflow run test:coverage, so every
    // build prints the table.
    coverage: {
      provider: 'v8',
      reporter: ['text', 'html'],
      reportsDirectory: resolve(process.cwd(), 'coverage'),
      include: ['src/**/*.js'],
      exclude: ['src/assets/**'],
    },
  },
});
