'use strict';
// Pairing (#95): the pairing token is exchanged at /oauth/token for an access token. Tested with a
// stand-in fetch, so nothing touches T3 Code or the network.
const test = require('node:test');
const assert = require('node:assert/strict');
const X = require('../src/status/token-exchange');

const reply = (status, body) => ({ status, ok: status >= 200 && status < 300, json: async () => body });

test('the exchange body is an OAuth token exchange of a T3 bootstrap credential', () => {
  const p = new URLSearchParams(X.exchangeBody('pair-abc', { os: 'windows' }));
  assert.equal(p.get('grant_type'), 'urn:ietf:params:oauth:grant-type:token-exchange');
  assert.equal(p.get('subject_token'), 'pair-abc');
  assert.equal(p.get('subject_token_type'), 'urn:t3:params:oauth:token-type:environment-bootstrap');
  assert.equal(p.get('requested_token_type'), 'urn:ietf:params:oauth:token-type:access_token');
  assert.equal(p.get('client_label'), 't3-pet');
  assert.equal(p.get('client_os'), 'windows');
});

test('only a Bearer access token is accepted from the reply', () => {
  assert.deepEqual(X.readAccessToken({ access_token: 'acc', token_type: 'Bearer', expires_in: 3600 }), { token: 'acc', expiresIn: 3600 });
  assert.deepEqual(X.readAccessToken({ access_token: 'acc' }), { token: 'acc', expiresIn: null });
  assert.equal(X.readAccessToken({ access_token: 'acc', token_type: 'DPoP' }), null);
  assert.equal(X.readAccessToken({ access_token: '' }), null);
  assert.equal(X.readAccessToken(null), null);
});

test('exchangePairingToken posts the form to /oauth/token and returns the access token', async () => {
  const calls = [];
  const fetchImpl = async (url, init) => { calls.push({ url, init }); return reply(200, { access_token: 'acc-1', token_type: 'Bearer', expires_in: 60 }); };
  const got = await X.exchangePairingToken({ baseUrl: 'http://127.0.0.1:3773', pairingToken: 'pair-1', fetchImpl });
  assert.deepEqual(got, { token: 'acc-1', expiresIn: 60 });
  assert.equal(calls[0].url, 'http://127.0.0.1:3773/oauth/token');
  assert.equal(calls[0].init.method, 'POST');
  assert.equal(calls[0].init.headers['Content-Type'], 'application/x-www-form-urlencoded');
  assert.equal(new URLSearchParams(calls[0].init.body).get('subject_token'), 'pair-1');
});

test('a refused exchange is an auth error, an unreachable server a network error, and neither message has the token', async () => {
  await assert.rejects(
    X.exchangePairingToken({ baseUrl: 'http://h', pairingToken: 'secret-pair', fetchImpl: async () => reply(400, { error: 'invalid_grant' }) }),
    (e) => e.kind === 'auth' && !e.message.includes('secret-pair'),
  );
  await assert.rejects(
    X.exchangePairingToken({ baseUrl: 'http://h', pairingToken: 'secret-pair', fetchImpl: async () => { throw new Error('ECONNREFUSED'); } }),
    (e) => e.kind === 'network' && !e.message.includes('secret-pair'),
  );
});

test('toAccessToken: exchanges a pairing token, or keeps a value that already is an access token', async () => {
  // a pairing token: the exchange succeeds
  const pairing = async (url) => (url.endsWith('/oauth/token') ? reply(200, { access_token: 'acc-2', token_type: 'Bearer' }) : reply(500, {}));
  assert.equal(await X.toAccessToken({ baseUrl: 'http://h', value: 'pair-2', fetchImpl: pairing }), 'acc-2');
  // already an access token: the exchange refuses it, but it can mint a WebSocket ticket
  const access = async (url) => (url.endsWith('/oauth/token') ? reply(400, {}) : reply(200, { ticket: 'tk', expiresAt: '2030-01-01T00:00:00Z' }));
  assert.equal(await X.toAccessToken({ baseUrl: 'http://h', value: 'acc-3', fetchImpl: access }), 'acc-3');
  // neither: the exchange's auth error comes back
  const neither = async (url) => (url.endsWith('/oauth/token') ? reply(400, {}) : reply(401, {}));
  await assert.rejects(X.toAccessToken({ baseUrl: 'http://h', value: 'junk', fetchImpl: neither }), (e) => e.kind === 'auth');
});
