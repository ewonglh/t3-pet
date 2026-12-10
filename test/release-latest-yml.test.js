'use strict';
// The latest.yml for the native installer (electron-updater's feed): the file name, size and
// base64 SHA-512 must describe the installer exactly, or an installed Electron build refuses it.
const test = require('node:test');
const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { execFileSync } = require('node:child_process');

const script = path.join(__dirname, '..', 'scripts', 'release', 'make-latest-yml.mjs');

function run(installer, out, version = '0.7.0') {
  return execFileSync(process.execPath, [script, '--installer', installer, '--version', version, '--out', out], {
    encoding: 'utf8',
  });
}

test('latest.yml names the installer and carries its size and base64 SHA-512', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 't3pet-latest-'));
  try {
    const installer = path.join(dir, 't3-pet_0.7.0_x64-setup.exe');
    const bytes = crypto.randomBytes(2048);
    fs.writeFileSync(installer, bytes);
    const out = path.join(dir, 'latest.yml');
    run(installer, out);
    const text = fs.readFileSync(out, 'utf8');
    const sha = crypto.createHash('sha512').update(bytes).digest('base64');
    assert.match(text, /^version: 0\.7\.0$/m);
    assert.match(text, /^path: t3-pet_0\.7\.0_x64-setup\.exe$/m);
    assert.ok(text.includes(`sha512: ${sha}`), 'top-level sha512');
    assert.ok(text.includes(`  - url: t3-pet_0.7.0_x64-setup.exe\n    sha512: ${sha}\n    size: 2048`), 'files entry');
    assert.match(text, /^releaseDate: '\d{4}-\d\d-\d\dT[\d:.]+Z'$/m);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('an installer name with a space is refused', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 't3pet-latest-'));
  try {
    const installer = path.join(dir, 't3-pet Setup 0.7.0.exe');
    fs.writeFileSync(installer, 'x');
    assert.throws(() => run(installer, path.join(dir, 'latest.yml')), /space/);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
