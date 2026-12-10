// Writes the `latest.yml` that electron-updater reads (electron-updater 6.8, NSIS provider), for
// a native installer built by cargo-packager. The installed Electron builds (0.6.x) use it to
// find and verify the first native release, so the file name and SHA-512 must match the uploaded
// installer byte for byte. Usage:
//   node scripts/release/make-latest-yml.mjs --installer <file> --version <x.y.z> --out <latest.yml>
import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { basename } from 'node:path';

export function latestYml({ name, version, sha512, size, releaseDate }) {
  // electron-updater swaps spaces for dashes in the download URL, so refuse a name it would change.
  if (/\s/.test(name)) throw new Error(`installer name has a space: ${name}`);
  return [
    `version: ${version}`,
    'files:',
    `  - url: ${name}`,
    `    sha512: ${sha512}`,
    `    size: ${size}`,
    `path: ${name}`,
    `sha512: ${sha512}`,
    `releaseDate: '${releaseDate}'`,
    '',
  ].join('\n');
}

function arg(name) {
  const at = process.argv.indexOf(`--${name}`);
  if (at < 0 || !process.argv[at + 1]) throw new Error(`missing --${name}`);
  return process.argv[at + 1];
}

// Only when run as a script, so the test can import latestYml without writing a file.
if (process.argv[1]?.endsWith('make-latest-yml.mjs')) {
  const installer = arg('installer');
  const bytes = readFileSync(installer);
  const yml = latestYml({
    name: basename(installer),
    version: arg('version'),
    sha512: createHash('sha512').update(bytes).digest('base64'),
    size: bytes.length,
    releaseDate: new Date().toISOString(),
  });
  writeFileSync(arg('out'), yml);
  console.log(`wrote ${arg('out')} for ${basename(installer)} (${bytes.length} bytes)`);
}
