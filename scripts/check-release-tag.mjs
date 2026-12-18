// Release guard: the pushed tag must be exactly "v" + package.json version.
// Used by .github/workflows/release.yml; the comparison is a pure function so
// test/repo/check-release-tag.test.js can exercise it directly.
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

export function checkReleaseTag(tag, version) {
  if (!tag || !version) {
    return {
      ok: false,
      message: `Cannot compare: tag is "${tag ?? ''}", package.json version is "${version ?? ''}".`,
    };
  }
  const expected = `v${version}`;
  if (tag !== expected) {
    return {
      ok: false,
      message: `Tag "${tag}" does not match package.json version "${version}" (expected tag "${expected}").`,
    };
  }
  return { ok: true };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const pkgUrl = new URL('../package.json', import.meta.url);
  const { version } = JSON.parse(readFileSync(pkgUrl, 'utf8'));
  const result = checkReleaseTag(process.env.GITHUB_REF_NAME, version);
  if (!result.ok) {
    console.error(`::error::${result.message}`);
    process.exit(1);
  }
  console.log(`Tag ${process.env.GITHUB_REF_NAME} matches package.json version ${version}.`);
}
