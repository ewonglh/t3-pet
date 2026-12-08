'use strict';
// The preview packer (#217): a bundle built from repository paths only, with a source SHA and a
// SHA-256 for every file, and no clobbering. Uses throwaway folders and a stand-in exe; it never
// builds or runs native code.
const test = require('node:test');
const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const Pkg = require('../scripts/native-preview/package-preview');

const REPO = path.join(__dirname, '..');
const SHA = 'a1b2c3d4e5f60718293a4b5c6d7e8f9012345678';

function tempDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

// A fake release executable, so packing needs no cargo build.
function fakeExe(dir) {
  const file = path.join(dir, 't3pet-app.exe');
  fs.writeFileSync(file, Buffer.from('MZ pretend native build'));
  return file;
}

test('a packed bundle holds the fixed files, Pip only, and a manifest with hashes', () => {
  const work = tempDir('t3pet-pack-');
  const out = path.join(work, 'bundle');
  try {
    const manifest = Pkg.pack({ repoRoot: REPO, outDir: out, sha: SHA, exePath: fakeExe(work) });
    assert.equal(manifest.bundle, 'native-preview-windows-x64');
    assert.equal(manifest.sourceSha, SHA);
    assert.equal(manifest.entry, 'Start-NativePreview.ps1');

    const files = Pkg.listFiles(out);
    for (const expected of [
      't3pet-app.exe',
      'Start-NativePreview.ps1',
      'seed-preview-fixtures.js',
      'preview-profile.js',
      'README.md',
      'LICENSE',
      'pets/pip/pet.json',
      'pets/pip/spritesheet.png',
      'pets/pip/gaze.png',
      'manifest.json',
    ]) {
      assert.ok(files.includes(expected), `${expected} is in the bundle`);
    }

    // Only Pip's three art files, nothing else under pets/.
    assert.deepEqual(files.filter((f) => f.startsWith('pets/')).sort(), [
      'pets/pip/gaze.png',
      'pets/pip/pet.json',
      'pets/pip/spritesheet.png',
    ]);

    // The manifest's hashes match the files on disk, and the manifest itself is not listed.
    const onDisk = JSON.parse(fs.readFileSync(path.join(out, 'manifest.json'), 'utf8'));
    assert.equal(onDisk.files.length, files.length - 1);
    for (const entry of onDisk.files) {
      const actual = crypto.createHash('sha256').update(fs.readFileSync(path.join(out, entry.path))).digest('hex');
      assert.equal(entry.sha256, actual, `${entry.path} hash matches`);
      assert.equal(entry.bytes, fs.statSync(path.join(out, entry.path)).size);
    }
  } finally {
    fs.rmSync(work, { recursive: true, force: true });
  }
});

test('a bundle carries no machine paths, user names or build caches', () => {
  const work = tempDir('t3pet-pack-');
  const out = path.join(work, 'bundle');
  try {
    Pkg.pack({ repoRoot: REPO, outDir: out, sha: SHA, exePath: fakeExe(work) });
    const manifest = fs.readFileSync(path.join(out, 'manifest.json'), 'utf8');
    // Every manifest path is relative and uses forward slashes.
    for (const entry of JSON.parse(manifest).files) {
      assert.ok(!path.isAbsolute(entry.path), `${entry.path} is relative`);
      assert.ok(!entry.path.includes('\\'), `${entry.path} uses forward slashes`);
      assert.ok(!/^target\//.test(entry.path), 'no build cache in the bundle');
    }
    // No text file in the bundle mentions the checkout root or the running user's temp folder.
    const text = Pkg.listFiles(out).filter((rel) => /\.(ps1|js|json|md|txt)$/i.test(rel));
    assert.ok(text.length > 5, 'there are text files to check');
    for (const rel of text) {
      const body = fs.readFileSync(path.join(out, rel), 'utf8');
      assert.ok(!body.includes(REPO), `${rel} names no checkout path`);
      assert.ok(!body.includes(os.tmpdir()), `${rel} names no temp path`);
    }
  } finally {
    fs.rmSync(work, { recursive: true, force: true });
  }
});

test('packing refuses a non-empty output folder and never deletes it', () => {
  const work = tempDir('t3pet-pack-');
  const out = path.join(work, 'bundle');
  fs.mkdirSync(out);
  const keep = path.join(out, 'keep.txt');
  fs.writeFileSync(keep, 'do not touch');
  try {
    assert.throws(
      () => Pkg.pack({ repoRoot: REPO, outDir: out, sha: SHA, exePath: fakeExe(work) }),
      /not empty; refusing to overwrite/,
    );
    assert.equal(fs.readFileSync(keep, 'utf8'), 'do not touch', 'the existing file is untouched');
  } finally {
    fs.rmSync(work, { recursive: true, force: true });
  }
});

test('packing an empty existing folder is allowed', () => {
  const work = tempDir('t3pet-pack-');
  const out = path.join(work, 'bundle');
  fs.mkdirSync(out);
  try {
    const manifest = Pkg.pack({ repoRoot: REPO, outDir: out, sha: SHA, exePath: fakeExe(work) });
    assert.equal(manifest.sourceSha, SHA);
    assert.ok(fs.existsSync(path.join(out, 'manifest.json')));
  } finally {
    fs.rmSync(work, { recursive: true, force: true });
  }
});

test('packing without a release executable fails before writing anything', () => {
  const work = tempDir('t3pet-pack-');
  const out = path.join(work, 'bundle');
  try {
    assert.throws(
      () => Pkg.pack({ repoRoot: REPO, outDir: out, sha: SHA, exePath: path.join(work, 'missing.exe') }),
      /no release executable/,
    );
  } finally {
    fs.rmSync(work, { recursive: true, force: true });
  }
});

test('a bad source SHA or argument list is refused', () => {
  assert.throws(() => Pkg.parseArgs([]), /--out is required/);
  assert.throws(() => Pkg.parseArgs(['--out=x']), /--sha is required/);
  assert.throws(() => Pkg.parseArgs(['--out=x', '--sha=y', '--oops']), /unexpected argument/);
  const work = tempDir('t3pet-pack-');
  try {
    assert.throws(
      () => Pkg.pack({ repoRoot: REPO, outDir: path.join(work, 'b'), sha: 'not-a-sha', exePath: fakeExe(work) }),
      /is not a commit hash/,
    );
  } finally {
    fs.rmSync(work, { recursive: true, force: true });
  }
});
