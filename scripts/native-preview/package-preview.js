// Packs the native preview bundle (#217).
//
// The workflow runs this on the hosted Windows runner after the release build. It copies the
// release exe, the launcher, the fixture generator and its path rules, Pip's art, the licence and
// a manifest into one folder, then hashes everything. Only paths from this repository are used, so
// nothing about the runner machine (user name, home folder, build caches) can leak into the
// bundle. There is no installer, tag or release here.
//
// Usage, from the checkout root:
//   node scripts/native-preview/package-preview.js --out=target/native-preview --sha=<commit>
//
// The output folder must not exist, or must be empty: the packer never deletes anything.
'use strict';
const crypto = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');

const BUNDLE = 'native-preview-windows-x64';

// Files copied into the bundle, from the checkout root to the bundle's own layout. The script and
// its two modules sit together at the top, so $PSScriptRoot resolves them without a build step.
const FIXED = [
  ['scripts/native-preview/Start-NativePreview.ps1', 'Start-NativePreview.ps1'],
  ['scripts/native-preview/seed-preview-fixtures.js', 'seed-preview-fixtures.js'],
  ['scripts/native-preview/preview-profile.js', 'preview-profile.js'],
  ['docs/native-preview.md', 'README.md'],
  ['LICENSE', 'LICENSE'],
];

// Pip is the only pet, and only these three files go in, from the game's own folder.
const PIP = [
  ['assets/pets/pip/pet.json', 'pets/pip/pet.json'],
  ['assets/pets/pip/spritesheet.png', 'pets/pip/spritesheet.png'],
  ['assets/pets/pip/gaze.png', 'pets/pip/gaze.png'],
];

const usage = () => 'usage: node scripts/native-preview/package-preview.js --out=<folder> --sha=<commit>';

function parseArgs(argv) {
  const out = { out: null, sha: null };
  for (const arg of argv) {
    const match = /^--(out|sha)=(.*)$/.exec(arg);
    if (!match) throw new Error(`unexpected argument ${arg}`);
    out[match[1]] = match[2];
  }
  if (!out.out) throw new Error('--out is required');
  if (!out.sha) throw new Error('--sha is required (the commit the build came from)');
  return out;
}

// Refuses to clobber: the folder must be absent or empty. Never removes anything itself.
function prepareOutDir(dir) {
  if (fs.existsSync(dir)) {
    const stat = fs.lstatSync(dir);
    if (!stat.isDirectory()) throw new Error(`${dir} exists and is not a folder`);
    if (fs.readdirSync(dir).length > 0) {
      throw new Error(`${dir} is not empty; refusing to overwrite it. Remove it yourself or pick another --out.`);
    }
  } else {
    fs.mkdirSync(dir, { recursive: true });
  }
}

const sha256 = (file) => crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex');

// Every file under `root`, relative, forward-slashed, sorted. Used to hash what was written.
function listFiles(root, prefix = '') {
  const out = [];
  for (const entry of fs.readdirSync(path.join(root, prefix), { withFileTypes: true })) {
    const rel = prefix ? `${prefix}/${entry.name}` : entry.name;
    if (entry.isDirectory()) out.push(...listFiles(root, rel));
    else out.push(rel);
  }
  return out.sort();
}

/** Copies the fixed files and Pip's art from `repoRoot` into `outDir`; returns the bundle's name. */
function pack({ repoRoot, outDir, sha, exePath = path.join(repoRoot, 'target', 'release', 't3pet-app.exe') }) {
  if (!/^[0-9a-f]{7,40}$/i.test(sha)) throw new Error(`--sha "${sha}" is not a commit hash`);
  prepareOutDir(outDir);
  if (!fs.existsSync(exePath)) throw new Error(`no release executable at ${exePath}; build it first`);
  const copy = (from, to) => {
    const dest = path.join(outDir, to);
    fs.mkdirSync(path.dirname(dest), { recursive: true });
    fs.copyFileSync(path.join(repoRoot, from), dest);
  };
  fs.copyFileSync(exePath, path.join(outDir, 't3pet-app.exe'));
  for (const [from, to] of [...FIXED, ...PIP]) {
    if (!fs.existsSync(path.join(repoRoot, from))) throw new Error(`missing source file ${from}`);
    copy(from, to);
  }
  // The manifest hashes every other file. It is written last so its own name is not in the list.
  const files = listFiles(outDir).map((rel) => ({
    path: rel,
    bytes: fs.statSync(path.join(outDir, rel)).size,
    sha256: sha256(path.join(outDir, rel)),
  }));
  const manifest = {
    bundle: BUNDLE,
    kind: 'native-preview',
    sourceSha: sha,
    createdAt: new Date().toISOString(),
    // Where the launcher and fixture files sit inside the bundle, for the checklist reader.
    entry: 'Start-NativePreview.ps1',
    exe: 't3pet-app.exe',
    files,
  };
  fs.writeFileSync(path.join(outDir, 'manifest.json'), `${JSON.stringify(manifest, null, 2)}\n`);
  return manifest;
}

function main(argv) {
  let args;
  try {
    args = parseArgs(argv);
  } catch (error) {
    console.error(`native-preview: ${error.message}`);
    console.error(usage());
    return 2;
  }
  try {
    const manifest = pack({ repoRoot: process.cwd(), outDir: args.out, sha: args.sha });
    console.log(`packed ${BUNDLE} (${manifest.files.length} files) into ${args.out} from ${manifest.sourceSha}`);
    for (const file of manifest.files) console.log(`  ${file.sha256}  ${file.path}`);
    return 0;
  } catch (error) {
    console.error(`native-preview: ${error.message}`);
    return 1;
  }
}

if (require.main === module) {
  process.exitCode = main(process.argv.slice(2));
}

module.exports = { BUNDLE, listFiles, main, pack, parseArgs, sha256 };
