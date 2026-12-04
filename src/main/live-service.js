// The optional live data source (#23), assembled in one place: the encrypted token store, the
// status source with the database poller as the fallback, and what the settings window may know
// about the pairing. Nothing here ever gives a renderer the token, and nothing logs it.
//
// The source is rebuilt when the pairing changes (a new token, or unpairing), because the token is
// read once at start. T3PET_T3_TOKEN, for a test run, is used when it is set and is never saved.
//
// What the user pastes is a pairing token (a one-time bootstrap credential). It is exchanged once
// for an access token (src/status/token-exchange.js, #95), and only the access token is stored.
'use strict';
const { createStatusSource, createLiveStatusSource, createPairedStatusSource } = require('../status');
const { toAccessToken: realToAccessToken } = require('../status/token-exchange');
const { baseUrlFromEnv } = require('../status/live-source');
const { createTokenStore } = require('./token-store');

// status: 'not paired' | 'connecting' | 'connected' | 'failed'. What the settings window shows. It
// never includes the token or any of its characters.
function pairingState({ paired, phase, viaEnv }) {
  const p = phase === 'connected' || phase === 'connecting' || phase === 'failed' ? phase : paired ? 'connecting' : 'not paired';
  return { paired: !!paired, phase: p, viaEnv: !!viaEnv };
}

// The text the settings window sends: a bare token, or a pairing link that carries token= in the
// fragment (#token=) or the query (?token=). Returns the trimmed token; '' when nothing usable is
// there. Pure, so it can be tested without Electron. Never logs anything.
function tokenFromInput(raw) {
  const text = typeof raw === 'string' ? raw.trim() : '';
  const m = /[?#]token=([^&#\s]*)/.exec(text);
  if (!m) return text;
  try { return decodeURIComponent(m[1]).trim(); } catch { return ''; }
}

// The T3 server a pasted pairing link points at (its http(s) origin), or '' for a bare token or a
// t3code:// link. A link from T3 Code's Sharing & access names the server that minted it, which
// need not be the default local port. Pure.
function serverFromInput(raw) {
  const text = typeof raw === 'string' ? raw.trim() : '';
  try {
    const u = new URL(text);
    return u.protocol === 'http:' || u.protocol === 'https:' ? u.origin : '';
  } catch { return ''; }
}

// What the encrypted file holds: { token, server }. An older file holds the bare token.
function packPairing(token, server) { return JSON.stringify({ token, server }); }
function unpackPairing(text, fallbackServer) {
  if (!text) return { token: '', server: fallbackServer };
  try {
    const v = JSON.parse(text);
    if (v && typeof v.token === 'string') return { token: v.token, server: typeof v.server === 'string' && v.server ? v.server : fallbackServer };
  } catch { /* an older file: the bare token */ }
  return { token: text, server: fallbackServer };
}

// The message the settings window shows when pairing fails. Never contains the token.
function pairError(e) {
  return e && e.kind === 'network'
    ? 'Could not reach T3 Code. Make sure it runs.'
    : 'T3 Code refused this token. Create a new pairing link.';
}

// toAccessToken: (value, server) => Promise<access token>; replaced in tests so nothing touches the
// network.
function createLiveService({ userDataPath, safeStorage, log = console.log, pollMs = 1000, env = process.env, toAccessToken }) {
  const baseUrl = baseUrlFromEnv(env);
  const exchange = toAccessToken || ((value, server) => realToAccessToken({ baseUrl: server, value }));
  const store = createTokenStore({
    file: require('node:path').join(userDataPath, 't3-token.bin'),
    crypto: {
      available: () => { try { return !!safeStorage && safeStorage.isEncryptionAvailable(); } catch { return false; } },
      encrypt: (text) => safeStorage.encryptString(text),
      decrypt: (buf) => safeStorage.decryptString(buf),
    },
  });

  const envRaw = typeof env.T3PET_T3_TOKEN === 'string' ? env.T3PET_T3_TOKEN : '';
  const envToken = tokenFromInput(envRaw);
  const envServer = serverFromInput(envRaw) || baseUrl;
  let envAccess = ''; // the env token after its exchange (memory only)
  let token = null; // the stored access token, read on first use
  let server = baseUrl; // the T3 server the stored token belongs to
  let viaEnv = !!envToken;
  let phase = 'off';
  let source = null; // the FallbackStatusSource the app uses
  let live = null;
  const handlers = { activity: new Set(), runCompleted: new Set(), mode: new Set(), pairing: new Set(), source: new Set(), snooze: new Set() };

  function currentToken() {
    if (viaEnv) return envAccess;
    if (token === null) ({ token, server } = unpackPairing(store.read() || '', baseUrl));
    return token;
  }
  function currentServer() { currentToken(); return viaEnv ? envServer : server; }

  function state() {
    if (viaEnv && !envAccess) return pairingState({ paired: true, phase: phase === 'failed' ? 'failed' : 'connecting', viaEnv });
    const t = currentToken();
    return pairingState({ paired: !!t, phase: t ? phase : 'off', viaEnv });
  }

  // A test run's T3PET_T3_TOKEN: exchanged once at start, then used for this run only.
  async function exchangeEnvToken() {
    try {
      log(`[t3-live] pairing with ${envServer}`);
      envAccess = await exchange(envToken, envServer);
      build();
      source.start();
      log('[t3-live] paired for this run');
    } catch (e) {
      phase = 'failed';
      log(`[t3-live] pairing failed: ${e && e.message ? e.message : 'unknown error'}`);
    }
    announce();
  }

  function announce() { for (const h of handlers.pairing) h(state()); }

  // (Re)build the source on the current token, keeping every handler attached.
  function build() {
    if (source) { source.stop(); source = null; live = null; }
    phase = 'off';
    const poller = createStatusSource({ intervalMs: pollMs, log });
    const t = currentToken();
    live = t ? createLiveStatusSource({ token: t, baseUrl: currentServer(), log }) : null;
    source = createPairedStatusSource({ poller, live, log });
    source.onActivityChange((s) => { for (const h of handlers.activity) h(s); });
    source.onRunCompleted((r) => { for (const h of handlers.runCompleted) h(r); });
    source.onModeChange((m) => { for (const h of handlers.mode) h(m); });
    source.onSnoozeChange((e) => { for (const h of handlers.snooze) h(e); });
    source.onSourceChange((s) => {
      phase = s.connected ? 'connected' : s.paired ? (s.phase === 'failed' ? 'failed' : 'connecting') : 'off';
      for (const h of handlers.source) h(s);
      announce();
    });
    return source;
  }

  return {
    // The StatusSource the app drives.
    start() {
      build();
      source.start();
      if (viaEnv && !envAccess) exchangeEnvToken();
    },
    stop() { if (source) source.stop(); },
    source: () => source,
    setInterval: (ms) => source && source.setInterval(ms),

    onActivityChange(h) { handlers.activity.add(h); return () => handlers.activity.delete(h); },
    onRunCompleted(h) { handlers.runCompleted.add(h); return () => handlers.runCompleted.delete(h); },
    onModeChange(h) { handlers.mode.add(h); return () => handlers.mode.delete(h); },
    // Snooze (#111): a thread went to sleep or woke, from whichever source is current.
    onSnoozeChange(h) { handlers.snooze.add(h); return () => handlers.snooze.delete(h); },
    onSourceChange(h) { handlers.source.add(h); return () => handlers.source.delete(h); },
    onPairingChange(h) { handlers.pairing.add(h); return () => handlers.pairing.delete(h); },

    state,
    // The live source, once built: #25 sends commands through it.
    live: () => live,
    // Whether the socket is up and can take commands (#25): both cards gates the buttons on this.
    canCommand: () => !!(source && source.connected),
    // Stop a run / send a follow-up (#25): only while connected, through the live source.
    interrupt: (args) => source.interrupt(args),
    dispatch: (args) => source.dispatch(args),

    // Pair with a pasted token or pairing link (see tokenFromInput): exchange it for an access token,
    // save that encrypted, and reconnect. Resolves to { state, saved, error? }; a refused token or a
    // save that could not be encrypted is reported, not pretended. No token is ever returned.
    async pair(raw) {
      const value = tokenFromInput(raw);
      if (!value) return { state: state(), saved: false, error: 'Enter a token.' };
      if (value.length > 4000 || /\s/.test(value)) return { state: state(), saved: false, error: 'That does not look like a token.' };
      const target = serverFromInput(raw) || baseUrl;
      let access;
      try {
        log(`[t3-live] pairing with ${target}`);
        access = await exchange(value, target);
      } catch (e) {
        log(`[t3-live] pairing failed: ${e && e.message ? e.message : 'unknown error'}`);
        return { state: state(), saved: false, error: pairError(e) };
      }
      if (!store.write(packPairing(access, target))) return { state: state(), saved: false, error: 'Could not save the token securely on this computer.' };
      viaEnv = false;
      token = access;
      server = target;
      build();
      source.start();
      phase = 'connecting';
      announce();
      return { state: state(), saved: true };
    },

    // Forget the token: delete the file and go back to the database poller alone.
    unpair() {
      viaEnv = false;
      envAccess = '';
      token = '';
      server = baseUrl;
      store.remove();
      build();
      source.start();
      phase = 'off';
      announce();
      return { state: state(), saved: true };
    },
  };
}

module.exports = { createLiveService, pairingState, tokenFromInput, serverFromInput, packPairing, unpackPairing, pairError };
