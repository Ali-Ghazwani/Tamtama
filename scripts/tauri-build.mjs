// `npm run tauri:build` entry (L1): builds the installer with every path that
// names the building user removed from the binary. Without this the exe carries
// `C:\Users\<name>\.cargo\registry\src\...` strings (panic locations) and the
// path of its .pdb.
//
// Cargo's `trim-paths` is still unstable and `.cargo/config.toml` cannot hold a
// per-user path, so the remaps are computed here and handed to cargo through
// CARGO_ENCODED_RUSTFLAGS (0x1f-separated, so a space in a user name is safe).
import { spawnSync } from 'node:child_process';
import { createRequire } from 'node:module';
import { homedir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const FLAG_SEPARATOR = '\x1f';

/**
 * rustc applies the LAST matching --remap-path-prefix, so the broad home
 * directory comes first and the more specific cargo home and project
 * directory after it.
 */
export function remapFlags({ home, cargoHome, projectDir }) {
  const pairs = [
    [home, '/home'],
    [cargoHome, '/cargo'],
    [projectDir, '/project'],
  ].filter(([from]) => typeof from === 'string' && from.length > 0);
  return [
    ...pairs.map(([from, to]) => `--remap-path-prefix=${from}=${to}`),
    // The linker writes the .pdb path into the exe; keep only its file name.
    '-Clink-arg=/PDBALTPATH:%_PDB%',
  ];
}

/** Our flags go after anything the caller already set. */
export function mergedEncodedFlags(existingEncoded, existingPlain, ours) {
  const existing = existingEncoded
    ? existingEncoded.split(FLAG_SEPARATOR)
    : (existingPlain ?? '').split(/\s+/).filter(Boolean);
  return [...existing, ...ours].join(FLAG_SEPARATOR);
}

function run() {
  const projectDir = resolve(dirname(fileURLToPath(import.meta.url)), '..');
  const home = process.env.USERPROFILE || process.env.HOME || homedir();
  const cargoHome = process.env.CARGO_HOME || join(home, '.cargo');
  const flags = remapFlags({ home, cargoHome, projectDir });
  const env = {
    ...process.env,
    CARGO_ENCODED_RUSTFLAGS: mergedEncodedFlags(
      process.env.CARGO_ENCODED_RUSTFLAGS,
      process.env.RUSTFLAGS,
      flags,
    ),
  };
  // CARGO_ENCODED_RUSTFLAGS wins over RUSTFLAGS; keep the two from disagreeing.
  delete env.RUSTFLAGS;

  const require = createRequire(import.meta.url);
  const pkgPath = require.resolve('@tauri-apps/cli/package.json');
  const bin = require(pkgPath).bin.tauri;
  const result = spawnSync(
    process.execPath,
    [join(dirname(pkgPath), bin), 'build', ...process.argv.slice(2)],
    { stdio: 'inherit', env, cwd: projectDir },
  );
  process.exit(result.status ?? 1);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  run();
}
