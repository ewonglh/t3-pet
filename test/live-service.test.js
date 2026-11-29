'use strict';
// The live service glues the token store and the status sources together. Tested with a stand-in
// transport and clock so nothing touches a socket, T3 Code, or the network.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { createLiveService, pairingState } = require('../src/main/live-service');

// A stand-in for Electron's safeStorage: the same three functions the token store calls.
function fakeCrypto() {
  const tag = Buffer.from('sealed:');
  return {
    isEncryptionAvailable: () => true,
    encryptString: (t) => Buffer.concat([tag, Buffer.from(t).reverse()]),
    decryptString: (b) => Buffer.from(b.subarray(tag.length)).reverse().toString(),
  };
}

function tempDir() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 't3pet-svc-'));
  return { dir, cleanup: () => fs.rmSync(dir, { recursive: true, force: true }) };
}

test('pairingState never carries a token and names the phase', () => {
  assert.deepEqual(pairingState({ paired: false, phase: 'off' }), { paired: false, phase: 'not paired', viaEnv: false });
  assert.deepEqual(pairingState({ paired: true, phase: 'connected' }), { paired: true, phase: 'connected', viaEnv: false });
  assert.equal(pairingState({ paired: true, phase: 'weird' }).phase, 'connecting');
});

test('no token: not paired, and the source is the database poller alone', () => {
  const { dir, cleanup } = tempDir();
  try {
    const svc = createLiveService({ userDataPath: dir, safeStorage: fakeCrypto(), log: () => {}, env: {} });
    assert.deepEqual(svc.state(), { paired: false, phase: 'not paired', viaEnv: false });
    svc.start();
    assert.ok(svc.source(), 'the fallback source exists');
    assert.equal(svc.live(), null, 'no live source without a token');
    svc.stop();
  } finally { cleanup(); }
});

test('pairing saves the token encrypted, unpairing deletes it, and neither returns the token', () => {
  const { dir, cleanup } = tempDir();
  try {
    const svc = createLiveService({ userDataPath: dir, safeStorage: fakeCrypto(), log: () => {}, env: {} });
    const res = svc.pair('the-secret-token');
    assert.equal(res.saved, true);
    assert.equal(JSON.stringify(res).includes('the-secret-token'), false, 'the reply never carries the token');
    assert.equal(res.state.paired, true);
    assert.ok(fs.existsSync(path.join(dir, 't3-token.bin')));
    assert.equal(fs.readFileSync(path.join(dir, 't3-token.bin')).includes('the-secret-token'), false);
    const un = svc.unpair();
    assert.equal(un.state.paired, false);
    assert.equal(fs.existsSync(path.join(dir, 't3-token.bin')), false);
    svc.stop();
  } finally { cleanup(); }
});

test('a whitespace-only or empty token is refused, not saved', () => {
  const { dir, cleanup } = tempDir();
  try {
    const svc = createLiveService({ userDataPath: dir, safeStorage: fakeCrypto(), log: () => {}, env: {} });
    assert.equal(svc.pair('').saved, false);
    assert.equal(svc.pair('has space').saved, false);
    assert.equal(svc.pair('x'.repeat(5000)).saved, false);
    assert.equal(svc.state().paired, false);
    svc.stop();
  } finally { cleanup(); }
});

test('T3PET_T3_TOKEN pairs for the run and is never written to disk', () => {
  const { dir, cleanup } = tempDir();
  try {
    const svc = createLiveService({ userDataPath: dir, safeStorage: fakeCrypto(), log: () => {}, env: { T3PET_T3_TOKEN: 'env-token' } });
    assert.deepEqual(svc.state(), { paired: true, phase: 'connecting', viaEnv: true });
    svc.start();
    assert.equal(fs.existsSync(path.join(dir, 't3-token.bin')), false);
    svc.stop();
  } finally { cleanup(); }
});

test('with no connection, canCommand is false and commands refuse (no write reaches T3)', async () => {
  const { dir, cleanup } = tempDir();
  try {
    const svc = createLiveService({ userDataPath: dir, safeStorage: fakeCrypto(), log: () => {}, env: {} });
    svc.start();
    assert.equal(svc.canCommand(), false);
    await assert.rejects(() => svc.interrupt({ threadId: 't' }), /not connected/);
    await assert.rejects(() => svc.dispatch({ threadId: 't', text: 'hi' }), /not connected/);
    svc.stop();
  } finally { cleanup(); }
});
