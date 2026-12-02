// Automatic updates (#169): the Electron wiring around electron-updater, kept to one small module so
// it can be tested with a fake updater and no Electron. The rules themselves (states, labels, notes
// as text) live in src/shared/update-state.js; this file only feeds events into it and calls the
// updater's own methods when the user asks.
//
// autoUpdater is passed in, so a fake stands in for it in the tests:
//   autoDownload = false         — an update is downloaded only when the user presses Update
//   autoInstallOnAppQuit = true  — a downloaded update installs when t3-pet quits
//   quitAndInstall()             — called from restart() only, which the user reaches through
//                                  "Restart now" in Settings > About or "Restart to update" in the tray
'use strict';
const updateState = require('../shared/update-state');

const START_DELAY_MS = 5000; // one check, about five seconds after start-up; never on a timer

// hooks: {
//   autoUpdater  — electron-updater's autoUpdater, or a stand-in with the same methods and events,
//   packaged     — app.isPackaged; false (a dev run) means updates never run,
//   env          — process.env, for T3PET_NO_UPDATE=1,
//   log(message) — the app's console log,
//   onChange(state) — called after every state change (the tray and Settings repaint),
//   scheduleTimer(fn, ms) — how the one delayed check is set; the tests pass their own,
// }
function createUpdater({ autoUpdater, packaged = false, env = {}, log = () => {}, onChange = () => {}, scheduleTimer = (fn, ms) => setTimeout(fn, ms) } = {}) {
  let state = updateState.initial();
  let timer = null;
  let armed = false; // one check per run from start(), however often start() is called
  let restarting = false; // quitAndInstall is asked for once
  const enabled = updateState.shouldCheck({ packaged, env });

  function set(next) {
    if (!next || next === state) return;
    state = next;
    onChange(state);
  }

  function listening() {
    return !!(autoUpdater && typeof autoUpdater.on === 'function');
  }

  if (autoUpdater) {
    autoUpdater.autoDownload = false;
    autoUpdater.autoInstallOnAppQuit = true;
    // electron-updater writes a line per check and download; they go to the app's own console log,
    // where a packaged build's log already holds everything else.
    autoUpdater.logger = {
      info: (m) => log(`updater: ${m}`),
      warn: (m) => log(`updater: ${m}`),
      error: (m) => log(`updater: ${m}`),
      debug: () => {},
    };
  }

  if (listening()) {
    autoUpdater.on('checking-for-update', () => { if (state.kind === 'idle' || state.kind === 'none' || state.kind === 'error') set(updateState.checking()); });
    autoUpdater.on('update-available', (info) => {
      // A check that repeats after an update was downloaded must not throw the offer away.
      if (state.kind === 'downloaded' && updateState.available(info).version === state.version) return;
      set(updateState.available(info));
    });
    autoUpdater.on('update-not-available', () => set(updateState.none()));
    autoUpdater.on('download-progress', (p) => set(updateState.progress(state, p)));
    autoUpdater.on('update-downloaded', (info) => set(updateState.downloaded(state, info)));
    autoUpdater.on('error', (err) => set(updateState.failed(state, err)));
  }

  // One check: at start-up, and when the user asks in Settings > About. Not while one is running or
  // while an update is offered, downloading or downloaded, so the button cannot take the offer away.
  function check() {
    if (!enabled || !autoUpdater) return false;
    if (state.kind === 'checking' || state.kind === 'available' || state.kind === 'downloading' || state.kind === 'downloaded') return false;
    set(updateState.checking());
    try {
      const p = autoUpdater.checkForUpdates();
      if (p && typeof p.catch === 'function') {
        p.catch((err) => { if (state.kind === 'checking') set(updateState.failed(state, err)); });
      }
    } catch (err) {
      set(updateState.failed(state, err));
    }
    return true;
  }

  // The Update button, in the tray item or the About banner. Downloading is the only thing it does;
  // installing waits for the user.
  function download() {
    if (!autoUpdater || state.kind !== 'available') return false;
    set(updateState.downloading(state));
    try {
      const p = autoUpdater.downloadUpdate();
      if (p && typeof p.catch === 'function') {
        p.catch((err) => { if (state.kind === 'downloading') set(updateState.failed(state, err)); });
      }
    } catch (err) {
      set(updateState.failed(state, err));
    }
    return true;
  }

  // "Restart to update" / "Restart now": the one place quitAndInstall() is called. Only once the
  // update has downloaded; a download in progress cannot restart the app.
  function restart() {
    if (!autoUpdater || state.kind !== 'downloaded' || restarting) return false;
    restarting = true;
    try {
      autoUpdater.quitAndInstall();
    } catch (err) {
      restarting = false;
      set(updateState.failed(state, err));
      return false;
    }
    return true;
  }

  function start() {
    if (!enabled || armed) return;
    armed = true;
    timer = scheduleTimer(() => { timer = null; check(); }, START_DELAY_MS);
  }

  function stop() {
    if (timer) clearTimeout(timer);
    timer = null;
  }

  return { start, stop, check, download, restart, state: () => state, enabled };
}

module.exports = { createUpdater, START_DELAY_MS };
