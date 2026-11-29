'use strict';
// Pure path translation for the packaged app; no Electron, no real package needed.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { unpackedPath } = require('../src/status/unpacked');

test('leaves ordinary paths alone', () => {
  assert.equal(unpackedPath('/home/me/app/src/status/poll-child.js'), '/home/me/app/src/status/poll-child.js');
  assert.equal(unpackedPath('src/status/poll-child.js'), 'src/status/poll-child.js');
  assert.equal(unpackedPath(''), '');
  assert.equal(unpackedPath(null), null);
  assert.equal(unpackedPath(undefined), undefined);
});

test('maps app.asar to app.asar.unpacked when that copy exists', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 't3pet-unpack-'));
  try {
    const asarDir = path.join(root, 'app.asar', 'src', 'status');
    const unpackedDir = path.join(root, 'app.asar.unpacked', 'src', 'status');
    fs.mkdirSync(asarDir, { recursive: true });
    fs.mkdirSync(unpackedDir, { recursive: true });
    fs.writeFileSync(path.join(asarDir, 'poll-child.js'), 'asar copy');
    fs.writeFileSync(path.join(unpackedDir, 'poll-child.js'), 'unpacked copy');
    const inside = path.join(asarDir, 'poll-child.js');
    const out = unpackedPath(inside);
    assert.equal(out, path.join(unpackedDir, 'poll-child.js'));
    assert.equal(fs.readFileSync(out, 'utf8'), 'unpacked copy');
  } finally { fs.rmSync(root, { recursive: true, force: true }); }
});

test('keeps the original path when nothing is unpacked', () => {
  const inside = path.join(os.tmpdir(), 't3pet-nope', 'app.asar', 'src', 'status', 'poll-child.js');
  assert.equal(unpackedPath(inside), inside); // no app.asar.unpacked beside it: no silent rewrite
});

test('handles Windows separators and a top-level app.asar', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 't3pet-unpack-win-'));
  try {
    fs.mkdirSync(path.join(root, 'app.asar'), { recursive: true });
    fs.mkdirSync(path.join(root, 'app.asar.unpacked'), { recursive: true });
    fs.writeFileSync(path.join(root, 'app.asar', 'main.js'), 'a');
    fs.writeFileSync(path.join(root, 'app.asar.unpacked', 'main.js'), 'a');
    assert.equal(unpackedPath(path.join(root, 'app.asar', 'main.js')), path.join(root, 'app.asar.unpacked', 'main.js'));
  } finally { fs.rmSync(root, { recursive: true, force: true }); }
});

test('does not touch a folder whose name merely contains app.asar', () => {
  assert.equal(unpackedPath('/x/app.asar.bak/main.js'), '/x/app.asar.bak/main.js');
  assert.equal(unpackedPath('/x/my-app.asar/main.js'), '/x/my-app.asar/main.js');
});
