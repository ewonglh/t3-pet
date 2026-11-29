'use strict';
// The live service glues the token store and the status sources together. Tested with a stand-in
// transport and clock so nothing touches a socket, T3 Code, or the network.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { createLiveService, pairingState, serverFromInput, unpackPairing } = require('../src/main/live-service');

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

// Stands in for the /oauth/token exchange (#95): a pairing token becomes an access token.
const toAccess = async (v) => `access-for-${v}`;

test('pairing exchanges the token, saves only the access token encrypted, unpairing deletes it, and no token is returned', async () => {
  const { dir, cleanup } = tempDir();
  try {
    const svc = createLiveService({ userDataPath: dir, safeStorage: fakeCrypto(), log: () => {}, env: {}, toAccessToken: toAccess });
    const res = await svc.pair('the-secret-token');
    assert.equal(res.saved, true);
    assert.equal(JSON.stringify(res).includes('the-secret-token'), false, 'the reply never carries the token');
    assert.equal(res.state.paired, true);
    assert.ok(fs.existsSync(path.join(dir, 't3-token.bin')));
    const sealed = JSON.parse(fakeCrypto().decryptString(fs.readFileSync(path.join(dir, 't3-token.bin'))));
    assert.equal(sealed.token, 'access-for-the-secret-token', 'the access token is stored, not the pairing token');
    assert.equal(sealed.server, 'http://127.0.0.1:3773');
    assert.equal(fs.readFileSync(path.join(dir, 't3-token.bin')).includes('the-secret-token'), false);
    const un = svc.unpair();
    assert.equal(un.state.paired, false);
    assert.equal(fs.existsSync(path.join(dir, 't3-token.bin')), false);
    svc.stop();
  } finally { cleanup(); }
});

test('a pasted pairing link pairs with the server it names', async () => {
  const { dir, cleanup } = tempDir();
  try {
    const seen = [];
    const svc = createLiveService({ userDataPath: dir, safeStorage: fakeCrypto(), log: () => {}, env: {}, toAccessToken: async (v, s) => { seen.push([v, s]); return 'acc'; } });
    const res = await svc.pair('http://192.168.1.20:50123/pair#token=abc123');
    assert.equal(res.saved, true);
    assert.deepEqual(seen, [['abc123', 'http://192.168.1.20:50123']]);
    const sealed = JSON.parse(fakeCrypto().decryptString(fs.readFileSync(path.join(dir, 't3-token.bin'))));
    assert.deepEqual(sealed, { token: 'acc', server: 'http://192.168.1.20:50123' });
    svc.stop();
  } finally { cleanup(); }
});

test('serverFromInput and unpackPairing', () => {
  assert.equal(serverFromInput('https://host.ts.net/pair#token=x'), 'https://host.ts.net');
  assert.equal(serverFromInput('t3code://pair?token=x'), '');
  assert.equal(serverFromInput('bare-token'), '');
  assert.deepEqual(unpackPairing('{"token":"a","server":"http://h:1"}', 'http://d'), { token: 'a', server: 'http://h:1' });
  assert.deepEqual(unpackPairing('old-bare-token', 'http://d'), { token: 'old-bare-token', server: 'http://d' });
  assert.deepEqual(unpackPairing('', 'http://d'), { token: '', server: 'http://d' });
});

test('a whitespace-only or empty token is refused, not saved', async () => {
  const { dir, cleanup } = tempDir();
  try {
    const svc = createLiveService({ userDataPath: dir, safeStorage: fakeCrypto(), log: () => {}, env: {}, toAccessToken: toAccess });
    assert.equal((await svc.pair('')).saved, false);
    assert.equal((await svc.pair('has space')).saved, false);
    assert.equal((await svc.pair('x'.repeat(5000))).saved, false);
    assert.equal(svc.state().paired, false);
    svc.stop();
  } finally { cleanup(); }
});

test('a refused or unreachable exchange saves nothing and says why, without the token', async () => {
  const { dir, cleanup } = tempDir();
  try {
    const refuse = async () => { throw Object.assign(new Error('refused (400)'), { kind: 'auth' }); };
    const down = async () => { throw Object.assign(new Error('could not reach'), { kind: 'network' }); };
    let svc = createLiveService({ userDataPath: dir, safeStorage: fakeCrypto(), log: () => {}, env: {}, toAccessToken: refuse });
    let res = await svc.pair('used-token');
    assert.equal(res.saved, false);
    assert.match(res.error, /refused this token/);
    assert.equal(JSON.stringify(res).includes('used-token'), false);
    assert.equal(fs.existsSync(path.join(dir, 't3-token.bin')), false);
    svc = createLiveService({ userDataPath: dir, safeStorage: fakeCrypto(), log: () => {}, env: {}, toAccessToken: down });
    res = await svc.pair('some-token');
    assert.match(res.error, /Could not reach T3 Code/);
    svc.stop();
  } finally { cleanup(); }
});

test('T3PET_T3_TOKEN pairs for the run and is never written to disk', async () => {
  const { dir, cleanup } = tempDir();
  try {
    const seen = [];
    const svc = createLiveService({ userDataPath: dir, safeStorage: fakeCrypto(), log: () => {}, env: { T3PET_T3_TOKEN: 'env-token' }, toAccessToken: async (v) => { seen.push(v); return 'env-access'; } });
    assert.deepEqual(svc.state(), { paired: true, phase: 'connecting', viaEnv: true });
    svc.start();
    await new Promise((r) => setImmediate(r));
    assert.deepEqual(seen, ['env-token'], 'the env token is exchanged once');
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
