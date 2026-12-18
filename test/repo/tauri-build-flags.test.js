import { test, expect } from 'vitest';
import { remapFlags, mergedEncodedFlags } from '../../scripts/tauri-build.mjs';

test('home is remapped before the more specific cargo home and project dir (last match wins)', () => {
  const flags = remapFlags({
    home: 'C:/Users/Some Person',
    cargoHome: 'C:/Users/Some Person/.cargo',
    projectDir: 'C:/Users/Some Person/Desktop/Tamtama',
  });
  expect(flags).toEqual([
    '--remap-path-prefix=C:/Users/Some Person=/home',
    '--remap-path-prefix=C:/Users/Some Person/.cargo=/cargo',
    '--remap-path-prefix=C:/Users/Some Person/Desktop/Tamtama=/project',
    '-Clink-arg=/PDBALTPATH:%_PDB%',
  ]);
});

test('an unset path is skipped and the pdb flag stays', () => {
  const flags = remapFlags({ home: 'C:/h', cargoHome: '', projectDir: undefined });
  expect(flags).toEqual(['--remap-path-prefix=C:/h=/home', '-Clink-arg=/PDBALTPATH:%_PDB%']);
});

test('flags are 0x1f separated so a space in a path survives, after any existing ones', () => {
  const merged = mergedEncodedFlags(undefined, '-Ctarget-cpu=native -Dwarnings', ['--remap-path-prefix=C:/a b=/x']);
  expect(merged.split('\x1f')).toEqual(['-Ctarget-cpu=native', '-Dwarnings', '--remap-path-prefix=C:/a b=/x']);
  const fromEncoded = mergedEncodedFlags('-Cone\x1f-Ctwo', '-Cignored', ['-Cours']);
  expect(fromEncoded).toBe('-Cone\x1f-Ctwo\x1f-Cours');
});
