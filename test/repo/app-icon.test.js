import { describe, it, expect } from 'vitest';
import { spawnSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';

const PNG = 'src-tauri/icons/32x32.png';
const ICO = 'src-tauri/icons/icon.ico';
const BUILD_RS = readFileSync('src-tauri/build.rs', 'utf8');
const TAURI_CONF = JSON.parse(readFileSync('src-tauri/tauri.conf.json', 'utf8'));
const INDEX_HTML = readFileSync('src/index.html', 'utf8');
const SHELL_CSS = readFileSync('src/styles/shell.css', 'utf8');
const PKG = JSON.parse(readFileSync('package.json', 'utf8'));
const CARGO_TOML = readFileSync('src-tauri/Cargo.toml', 'utf8');
const MAIN_JS = readFileSync('src/panel/main.js', 'utf8');

function icoWidths(buf) {
  const count = buf.readUInt16LE(4);
  const widths = [];
  for (let i = 0; i < count; i += 1) {
    const off = 6 + i * 16;
    const w = buf.readUInt8(off);
    widths.push(w === 0 ? 256 : w);
  }
  return widths;
}

const pillowProbe = spawnSync('python', ['-c', 'from PIL import Image'], { encoding: 'utf8' });
const hasPillow = pillowProbe.status === 0;
if (!hasPillow) {
  // The pixel assertion below silently skipped when Pillow is absent, so a
  // contributor machine reported green while not actually checking the icon.
  // Make the skip loud: it is a genuine test dependency, not optional tooling.
  console.warn(
    '[app-icon.test] Pillow is not installed — the 32px icon pixel assertion is SKIPPED. ' +
    'Install it (`python -m pip install pillow`) to run it, or expect a false green.',
  );
}

describe('small app icon keeps a dark squircle frame', () => {
  it('ships a 32x32 png', () => {
    expect(existsSync(PNG)).toBe(true);
  });

  (hasPillow ? it : it.skip)('32px keeps a dark corner and a coral centre from the 512 source', () => {
    const py = `
from PIL import Image
im = Image.open(${JSON.stringify(PNG)}).convert('RGBA')
assert im.size == (32, 32), im.size
cr, cg, cb, ca = im.getpixel((2, 2))
mr, mg, mb, ma = im.getpixel((16, 16))
if cr > 80 or cg > 80 or cb > 80:
    raise SystemExit(f'corner is not the dark squircle: {(cr, cg, cb, ca)}')
if mr < 160 or mg > 140 or mb > 140:
    raise SystemExit(f'centre is not the coral disc: {(mr, mg, mb, ma)}')
`;
    const result = spawnSync('python', ['-c', py], { encoding: 'utf8' });
    expect(result.status, result.stderr || result.stdout).toBe(0);
  });
});

function icoEntryIsPng(buf, index) {
  const imgOff = buf.readUInt32LE(6 + index * 16 + 12);
  return buf[imgOff] === 0x89 && buf[imgOff + 1] === 0x50 && buf[imgOff + 2] === 0x4e;
}

describe('Windows ICO and bundle wiring', () => {
  it('ships a multi-size icon.ico with 32px first so Tauri does not upscale 16px', () => {
    expect(existsSync(ICO)).toBe(true);
    const buf = readFileSync(ICO);
    const widths = icoWidths(buf);
    expect(widths[0]).toBe(32);
    expect([...widths].sort((a, b) => a - b)).toEqual([16, 20, 24, 32, 40, 48, 64, 128, 256]);
    widths.forEach((w, i) => {
      if (w <= 48) {
        expect(icoEntryIsPng(buf, i), `${w}px should be BMP not PNG`).toBe(false);
      }
    });
  });

  it('lists icon.ico in tauri bundle.icon', () => {
    expect(TAURI_CONF.bundle.icon).toContain('icons/icon.ico');
  });

  it('points the NSIS installer at the same ICO', () => {
    expect(TAURI_CONF.bundle.windows.nsis.installerIcon).toBe('icons/icon.ico');
  });

  it('rebuilds Windows resources when icon.ico changes', () => {
    expect(BUILD_RS).toMatch(/cargo:rerun-if-changed=icons\/icon\.ico/);
  });

  it('exposes npm run icons without wiring it into tauri:build', () => {
    expect(PKG.scripts.icons).toBe('node scripts/make-icons.js');
    expect(PKG.scripts['tauri:build']).not.toMatch(/icons/);
  });
});

describe('OS window title is not truncated on the taskbar', () => {
  it('uses a short main-window title', () => {
    const main = TAURI_CONF.app.windows.find((w) => w.label === 'main');
    expect(main.title).toBe('Tamtama');
    expect(INDEX_HTML).toMatch(/<title>Tamtama<\/title>/);
  });
});

describe('in-app rail logo matches the OS brand art', () => {
  it('ships src/app-icon.png', () => {
    expect(existsSync('src/app-icon.png')).toBe(true);
  });

  it('renders the brand PNG inside .logo .mark', () => {
    const mark = INDEX_HTML.match(/<div class="mark">[\s\S]*?<\/div>/);
    expect(mark?.[0]).toMatch(/<img[^>]*src="\.\/app-icon\.png"/);
    expect(mark?.[0]).not.toMatch(/<svg/);
  });

  it('does not paint .logo .mark with the accent yellow fill', () => {
    const rule = SHELL_CSS.match(/\.logo \.mark\{[^}]+\}/);
    expect(rule?.[0]).toBeDefined();
    expect(rule[0]).not.toMatch(/var\(--accent\)/);
  });
});

describe('release identity', () => {
  it('bumps package.json, tauri.conf.json, and Cargo.toml together', () => {
    expect(PKG.version).toMatch(/^\d+\.\d+\.\d+$/);
    expect(TAURI_CONF.version).toBe(PKG.version);
    expect(CARGO_TOML).toContain('version = "' + PKG.version + '"');
  });
});

describe('opening the app lands on Overview', () => {
  it('boots Overview; Voice & AI is only opened from missing-key PTT', () => {
    expect(MAIN_JS).toMatch(/switchPage\('overview'\)/);
    expect(MAIN_JS).not.toMatch(/switchPage\(resolveBootPage\(/);
  });
});

describe('the running window uses the brand icon on the taskbar', () => {
  it('declares a 32px favicon, not the 512 source', () => {
    expect(existsSync('src/favicon-32.png')).toBe(true);
    expect(INDEX_HTML).toMatch(/rel="icon"[^>]*sizes="32x32"[^>]*href="\.\/favicon-32\.png"/);
    expect(INDEX_HTML).not.toMatch(/rel="icon"[^>]*href="\.\/app-icon\.png"/);
  });

  it("regenerates the favicon beside index.html (npm run icons' last step)", () => {
    // make-icons.js used to write the favicon into src/ui/ -- the
    // pre-restructure frontend directory. Python's write_bytes on a missing
    // parent raises FileNotFoundError, so the whole documented `npm run icons`
    // flow died at its final line. Pin the live path the way nsis-hooks pins
    // its hooks.
    const generator = readFileSync('scripts/make-icons.js', 'utf8');
    expect(generator).toMatch(/\(root \/ 'src' \/ 'favicon-32\.png'\)\.write_bytes/);
    expect(generator).not.toMatch(/'ui' \/ 'favicon-32\.png'/);
  });

  it('does not push Tauri RGBA default_window_icon onto ICON_SMALL', () => {
    const main = readFileSync('src-tauri/src/main.rs', 'utf8');
    expect(main).not.toMatch(/default_window_icon\(\)/);
    expect(main).not.toMatch(/set_icon\(/);
  });

  it('sets both ICON_SMALL and ICON_BIG from the EXE icon resource', () => {
    const window = readFileSync('src-tauri/src/window/webview2.rs', 'utf8');
    expect(window).toMatch(/WM_SETICON/);
    expect(window).toMatch(/ICON_SMALL/);
    expect(window).toMatch(/ICON_BIG/);
    expect(window).toMatch(/ExtractIconExW/);
    const main = readFileSync('src-tauri/src/main.rs', 'utf8');
    expect(main).toMatch(/apply_native_window_icon/);
  });
});
