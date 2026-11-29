// The optional live data source (#23), assembled in one place: the encrypted token store, the
// status source with the database poller as the fallback, and what the settings window may know
// about the pairing. Nothing here ever gives a renderer the token, and nothing logs it.
//
// The source is rebuilt when the pairing changes (a new token, or unpairing), because the token is
// read once at start. T3PET_T3_TOKEN, for a test run, is used when it is set and is never saved.
'use strict';
const { createStatusSource, createLiveStatusSource, createPairedStatusSource } = require('../status');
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

function createLiveService({ userDataPath, safeStorage, log = console.log, pollMs = 1000, env = process.env }) {
  const store = createTokenStore({
    file: require('node:path').join(userDataPath, 't3-token.bin'),
    crypto: {
      available: () => { try { return !!safeStorage && safeStorage.isEncryptionAvailable(); } catch { return false; } },
      encrypt: (text) => safeStorage.encryptString(text),
      decrypt: (buf) => safeStorage.decryptString(buf),
    },
  });

  const envToken = typeof env.T3PET_T3_TOKEN === 'string' ? env.T3PET_T3_TOKEN.trim() : '';
  let token = envToken || ''; // from a test run's env var, or the encrypted store (read on first use)
  let viaEnv = !!envToken;
  let phase = 'off';
  let source = null; // the FallbackStatusSource the app uses
  let live = null;
  const handlers = { activity: new Set(), runCompleted: new Set(), mode: new Set(), pairing: new Set(), source: new Set() };

  function currentToken() {
    if (viaEnv) return envToken;
    if (token === null) token = store.read();
    return token;
  }

  function state() {
    const t = currentToken();
    return pairingState({ paired: !!t, phase: t ? phase : 'off', viaEnv });
  }

  function announce() { for (const h of handlers.pairing) h(state()); }

  // (Re)build the source on the current token, keeping every handler attached.
  function build() {
    if (source) { source.stop(); source = null; live = null; }
    phase = 'off';
    const poller = createStatusSource({ intervalMs: pollMs, log });
    const t = currentToken();
    live = t ? createLiveStatusSource({ token: t, log }) : null;
    source = createPairedStatusSource({ poller, live, log });
    source.onActivityChange((s) => { for (const h of handlers.activity) h(s); });
    source.onRunCompleted((r) => { for (const h of handlers.runCompleted) h(r); });
    source.onModeChange((m) => { for (const h of handlers.mode) h(m); });
    source.onSourceChange((s) => {
      phase = s.connected ? 'connected' : s.paired ? (s.phase === 'failed' ? 'failed' : 'connecting') : 'off';
      for (const h of handlers.source) h(s);
      announce();
    });
    return source;
  }

  return {
    // The StatusSource the app drives.
    start() { build(); source.start(); },
    stop() { if (source) source.stop(); },
    source: () => source,
    setInterval: (ms) => source && source.setInterval(ms),

    onActivityChange(h) { handlers.activity.add(h); return () => handlers.activity.delete(h); },
    onRunCompleted(h) { handlers.runCompleted.add(h); return () => handlers.runCompleted.delete(h); },
    onModeChange(h) { handlers.mode.add(h); return () => handlers.mode.delete(h); },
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

    // Save a pasted token or pairing link (see tokenFromInput), encrypted, and reconnect. Returns { state, saved }; a save that could
    // not be encrypted is reported, not pretended. The token itself is never returned.
    pair(raw) {
      const value = tokenFromInput(raw);
      if (!value) return { state: state(), saved: false, error: 'Enter a token.' };
      if (value.length > 4000 || /\s/.test(value)) return { state: state(), saved: false, error: 'That does not look like a token.' };
      if (!store.write(value)) return { state: state(), saved: false, error: 'Could not save the token securely on this computer.' };
      viaEnv = false;
      token = value;
      build();
      source.start();
      phase = 'connecting';
      announce();
      return { state: state(), saved: true };
    },

    // Forget the token: delete the file and go back to the database poller alone.
    unpair() {
      viaEnv = false;
      token = '';
      store.remove();
      build();
      source.start();
      phase = 'off';
      announce();
      return { state: state(), saved: true };
    },
  };
}

module.exports = { createLiveService, pairingState, tokenFromInput };
