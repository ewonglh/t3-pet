// Pairing (#95). What T3 Code hands out, as a pairing link or from `t3 auth pairing create`, is a
// one-time bootstrap credential, not a bearer token. A client exchanges it once at /oauth/token
// (OAuth 2.0 token exchange) for an access token, and uses that access token from then on. The
// exchange uses the pairing token up, so only the access token is kept.
//
// Shapes from T3 Code's contracts (packages/contracts/src/auth.ts, environmentHttp.ts). The token
// is never logged and never part of an error message.
'use strict';
const { fetchTicket } = require('./live-source');

const EXCHANGE_PATH = '/oauth/token';
const GRANT_TYPE = 'urn:ietf:params:oauth:grant-type:token-exchange';
const BOOTSTRAP_TOKEN_TYPE = 'urn:t3:params:oauth:token-type:environment-bootstrap';
const ACCESS_TOKEN_TYPE = 'urn:ietf:params:oauth:token-type:access_token';

// The form body for the exchange. Pure.
function exchangeBody(pairingToken, { label = 't3-pet', deviceType = 'desktop', os = process.platform === 'win32' ? 'windows' : process.platform } = {}) {
  return new URLSearchParams({
    grant_type: GRANT_TYPE,
    subject_token: pairingToken,
    subject_token_type: BOOTSTRAP_TOKEN_TYPE,
    requested_token_type: ACCESS_TOKEN_TYPE,
    client_label: label,
    client_device_type: deviceType,
    client_os: os,
  }).toString();
}

// The access token from an exchange reply, or null. Only a Bearer token is usable: a DPoP token
// needs a proof key this client does not have. Pure.
function readAccessToken(body) {
  if (!body || typeof body !== 'object') return null;
  const token = typeof body.access_token === 'string' ? body.access_token.trim() : '';
  if (!token) return null;
  if (body.token_type && String(body.token_type).toLowerCase() !== 'bearer') return null;
  const expiresIn = Number.isFinite(body.expires_in) ? body.expires_in : null;
  return { token, expiresIn };
}

// T3 Code's reason for refusing, as a short code such as "invalid_credential" (never the token):
// the OAuth `error` field, or the `reason`/`_tag` T3's error schemas use. Only word characters.
function refusalReason(body) {
  if (!body || typeof body !== 'object') return '';
  const raw = body.error || body.reason || body._tag || '';
  return typeof raw === 'string' ? raw.replace(/[^\w.:-]/g, '').slice(0, 60) : '';
}

// Exchange a pairing token. Resolves to { token, expiresIn }. Throws an Error with `kind`:
// 'network' (T3 Code not reachable or not answering sensibly) or 'auth' (the credential is refused:
// wrong, used or expired).
async function exchangePairingToken({ baseUrl, pairingToken, fetchImpl = globalThis.fetch }) {
  let res;
  try {
    res = await fetchImpl(`${baseUrl}${EXCHANGE_PATH}`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/x-www-form-urlencoded', Accept: 'application/json' },
      body: exchangeBody(pairingToken),
    });
  } catch (e) {
    throw Object.assign(new Error(`could not reach T3 Code at ${baseUrl}`), { kind: 'network', cause: e });
  }
  if (res.status >= 400 && res.status < 500) {
    let reason = '';
    try { reason = refusalReason(await res.json()); } catch { /* no JSON body */ }
    throw Object.assign(new Error(`T3 Code refused the pairing token (${res.status}${reason ? `, ${reason}` : ''})`), { kind: 'auth', reason });
  }
  if (!res.ok) throw Object.assign(new Error(`T3 Code answered the exchange with ${res.status}`), { kind: 'network' });
  let body = null;
  try { body = await res.json(); } catch { /* not JSON: readAccessToken finds nothing */ }
  const got = readAccessToken(body);
  if (!got) throw Object.assign(new Error('T3 Code sent no usable access token'), { kind: 'auth' });
  return got;
}

// What the user pasted, turned into an access token: exchange it as a pairing token, and if T3 Code
// refuses that, check whether it already is an access token (it can mint a WebSocket ticket).
// Resolves to the access token; throws with kind 'auth' or 'network' as above.
async function toAccessToken({ baseUrl, value, fetchImpl = globalThis.fetch }) {
  try {
    return (await exchangePairingToken({ baseUrl, pairingToken: value, fetchImpl })).token;
  } catch (e) {
    if (e.kind !== 'auth') throw e;
    try {
      await fetchTicket({ baseUrl, token: value, fetchImpl });
      return value; // already an access token
    } catch (e2) {
      throw e2.kind === 'network' ? e2 : e;
    }
  }
}

module.exports = { refusalReason, EXCHANGE_PATH, GRANT_TYPE, BOOTSTRAP_TOKEN_TYPE, ACCESS_TOKEN_TYPE, exchangeBody, readAccessToken, exchangePairingToken, toAccessToken };
