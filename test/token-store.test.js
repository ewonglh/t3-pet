'use strict';
// The token store with a stand-in cipher (safeStorage is Electron-only and needs a real profile).
// What matters: the file is not plain text, an unreadable file means no token, and a save that
// cannot encrypt is reported rather than pretended.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { createTokenStore } = require('../src/main/token-store');

// A reversible "cipher" of the same shape as safeStorage.encryptString/decryptString, so the test
// can tell that the file is not the token in the clear.
function fakeCrypto({ available = true } = {}) {
  const tag = Buffer.from('sealed:');
  return {
    available: () => available,
    encrypt: (text) => Buffer.concat([tag, Buffer.from(text, 'utf8').reverse()]),
    decrypt: (buf) => {
      if (!buf.subarray(0, tag.length).equals(tag)) throw new Error('not sealed with this cipher');
      return Buffer.from(buf.subarray(tag.length)).reverse().toString('utf8');
    },
  };
}

function tempDir() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 't3pet-token-'));
  return { dir, file: path.join(dir, 't3-token.bin'), cleanup: () => fs.rmSync(dir, { recursive: true, force: true }) };
}

test('a written token reads back, and the file is not the token in plain text', () => {
  const { file, cleanup } = tempDir();
  try {
    const store = createTokenStore({ file, crypto: fakeCrypto() });
    assert.equal(store.read(), '');
    assert.equal(store.write('tok-secret-value'), true);
    const raw = fs.readFileSync(file);
    assert.equal(raw.includes('tok-secret-value'), false);
    assert.equal(store.read(), 'tok-secret-value');
  } finally { cleanup(); }
});

test('writing an empty token removes the file', () => {
  const { file, cleanup } = tempDir();
  try {
    const store = createTokenStore({ file, crypto: fakeCrypto() });
    store.write('a');
    assert.ok(fs.existsSync(file));
    store.write('');
    assert.equal(fs.existsSync(file), false);
    assert.equal(store.read(), '');
  } finally { cleanup(); }
});

test('when encryption is unavailable a write is refused, and nothing is written', () => {
  const { file, cleanup } = tempDir();
  try {
    const store = createTokenStore({ file, crypto: fakeCrypto({ available: false }) });
    assert.equal(store.write('a-token'), false);
    assert.equal(fs.existsSync(file), false);
  } finally { cleanup(); }
});

test('a file this cipher cannot read counts as no token', () => {
  const { file, cleanup } = tempDir();
  try {
    fs.writeFileSync(file, Buffer.from('some other program wrote this'));
    const store = createTokenStore({ file, crypto: fakeCrypto() });
    assert.equal(store.read(), '');
  } finally { cleanup(); }
});
