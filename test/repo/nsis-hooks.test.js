import { describe, it, expect } from 'vitest';
import { existsSync, readFileSync } from 'node:fs';

const TAURI_CONF = JSON.parse(readFileSync('src-tauri/tauri.conf.json', 'utf8'));
const HOOKS_PATH = 'src-tauri/windows/hooks.nsh';

// M44: the instructions of each macro, comments and blank lines dropped, so
// a word that only appears in a comment cannot satisfy a check.
function macros() {
  const out = {};
  let current = null;
  for (const raw of readFileSync(HOOKS_PATH, 'utf8').split(/\r?\n/)) {
    const line = raw.trim();
    if (!line || line.startsWith(';') || line.startsWith('#')) continue;
    const open = line.match(/^!macro\s+(\w+)/);
    if (open) {
      current = out[open[1]] = [];
    } else if (line === '!macroend') {
      current = null;
    } else {
      expect(current, `instruction outside a macro: ${line}`).not.toBeNull();
      current.push(line);
    }
  }
  return out;
}

describe('NSIS hooks kill the running app and never delete user data', () => {
  it('runs exactly these instructions, in this order', () => {
    expect(macros()).toEqual({
      NSIS_HOOK_PREINSTALL: [
        "nsExec::ExecToLog '$SYSDIR\\taskkill.exe /F /IM tamtama.exe /T'",
        'Sleep 400',
      ],
      NSIS_HOOK_POSTINSTALL: ["System::Call 'shell32::SHChangeNotify(i 0x8000000, i 0, p 0, p 0)'"],
      NSIS_HOOK_PREUNINSTALL: ["nsExec::ExecToLog '$SYSDIR\\taskkill.exe /F /IM tamtama.exe /T'", 'Sleep 400'],
    });
  });

  it('points tauri at the hooks file', () => {
    expect(TAURI_CONF.bundle.windows.nsis.installerHooks).toBe('./windows/hooks.nsh');
    expect(existsSync(HOOKS_PATH)).toBe(true);
  });

  it('kills tamtama.exe before files are removed', () => {
    const nsh = readFileSync(HOOKS_PATH, 'utf8');
    const pre = nsh.slice(
      nsh.indexOf('!macro NSIS_HOOK_PREUNINSTALL'),
      nsh.indexOf('!macroend', nsh.indexOf('!macro NSIS_HOOK_PREUNINSTALL')) + '!macroend'.length,
    );
    expect(pre).toMatch(/taskkill/i);
    expect(pre).toMatch(/tamtama\.exe/i);
  });

  it('kills a running tamtama.exe BEFORE any file is replaced', () => {
    // Field lesson: a silent /S install over a running app exits 0 without
    // replacing anything. The PREINSTALL hook must close the app first.
    const nsh = readFileSync(HOOKS_PATH, 'utf8');
    const pre = nsh.slice(
      nsh.indexOf('!macro NSIS_HOOK_PREINSTALL'),
      nsh.indexOf('!macroend', nsh.indexOf('!macro NSIS_HOOK_PREINSTALL')) + '!macroend'.length,
    );
    expect(pre).toMatch(/taskkill/i);
    expect(pre).toMatch(/tamtama\.exe/i);
    expect(pre).toMatch(/Sleep/);
  });

  it('never deletes the data directory on its own, so a reinstall keeps the stored API keys', () => {
    const nsh = readFileSync(HOOKS_PATH, 'utf8');
    expect(nsh).not.toMatch(/RmDir\s+\/r/i);
    expect(nsh).not.toMatch(/io\.github\.alighazwani/);
    expect(nsh).not.toContain('NSIS_HOOK_POSTUNINSTALL');
  });

  it('asks Explorer to refresh shortcut icons after install', () => {
    const nsh = readFileSync(HOOKS_PATH, 'utf8');
    const post = nsh.slice(
      nsh.indexOf('!macro NSIS_HOOK_POSTINSTALL'),
      nsh.indexOf('!macroend', nsh.indexOf('!macro NSIS_HOOK_POSTINSTALL')) + '!macroend'.length,
    );
    expect(post).toMatch(/SHChangeNotify/);
  });
});
