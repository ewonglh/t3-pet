// The settings window: its own BrowserWindow, loaded from src/settings/, in the frosted-glass style
// of design/settings.html. Opened from the pill's gear and from the tray (both through the one
// `open-menu` channel, so a right-click menu built elsewhere can call the same thing). It remembers
// its size and last section in settings.json (see ./settings.js).
//
// It is a normal, framed-in-content window: the mockup's title bar is drawn by the renderer, close,
// minimise and maximise go back over IPC. Sandboxed and context-isolated like the overlay, with its
// own preload (src/settings-preload.js). Opened from the tray it shows without taking focus, so the
// overlay keeps the keyboard; opened from the pill it takes focus, because the user just clicked.
'use strict';
const path = require('node:path');
const { BrowserWindow, ipcMain, shell } = require('electron');
const { MIN_W, MIN_H } = require('./settings');
const { lockNavigation } = require('./lock-navigation');
const petdexShared = require('../shared/petdex');
const updateState = require('../shared/update-state');

const DEFAULT_SIZE = { width: 860, height: 640 };
const BG = { light: '#fcfcfc', dark: '#0a0a0a' }; // --background from design/tokens.css

// hooks: { settings() -> the saved settings, state() -> what the window draws,
//          update(patch) -> applies and saves, then returns the new state,
//          pets() -> pet tiles, refresh() -> rescans pets and the tray menu }
function createSettingsWindow(hooks) {
  let win = null;
  let saveTimer = null;

  function rememberSize() {
    if (!win || win.isDestroyed() || win.isMinimized() || win.isMaximized()) return;
    // getContentSize is the page size in CSS px; the window is frameless, so getSize would include
    // any shadow border and the saved size would drift on each open.
    const [width, height] = win.getContentSize();
    hooks.update({ window: { width, height } });
  }

  function sendState() {
    if (win && !win.isDestroyed()) win.webContents.send('settings:state', hooks.state());
  }

  // The resolved theme ('light' or 'dark'), pushed by the main process from the saved choice and
  // from nativeTheme (#19). It goes to the renderer, which sets data-theme, and to the window's own
  // background colour, so there is no flash of the other theme behind the glass.
  function setTheme(t) {
    const v = t === 'light' ? 'light' : 'dark';
    if (win && !win.isDestroyed()) {
      win.setBackgroundColor(v === 'dark' ? BG.dark : BG.light);
      win.webContents.send('settings:theme', v);
    }
  }

  function open({ focus = true } = {}) {
    if (win && !win.isDestroyed()) {
      if (win.isMinimized()) win.restore();
      win.showInactive();
      win.moveTop();
      // From the pill the user just clicked, so take the keyboard; from the tray leave it with
      // whatever they were typing in. Showing any window can take focus (Windows, and tiling window
      // managers especially), so focus is only taken on that explicit request, and a later focus
      // event is given back when it comes from the tray.
      if (focus) { win.focus(); } else win.blur();
      sendState();
      return;
    }
    const saved = hooks.settings();
    const size = { ...DEFAULT_SIZE, ...(saved.window || {}) };
    const resolved = hooks.state().themeResolved === 'light' ? 'light' : 'dark';
    hooks.refresh(); // new pets installed since start-up appear in the picker
    win = new BrowserWindow({
      show: false,
      // Created unfocusable and made focusable once shown, so opening it cannot pull the keyboard
      // out of another app. See the ready-to-show handler.
      focusable: focus,
      resizable: true,
      minimizable: true,
      maximizable: true,
      fullscreenable: false,
      frame: false,
      backgroundColor: resolved === 'dark' ? BG.dark : BG.light, // the saved theme, no flash of the other
      title: 'T3 Pet settings',
      autoHideMenuBar: true,
      useContentSize: true, // width/height below are the page size, the same numbers we save
      width: Math.max(MIN_W, size.width),
      height: Math.max(MIN_H, size.height),
      minWidth: MIN_W,
      minHeight: MIN_H,
      webPreferences: {
        preload: path.join(__dirname, '..', 'settings-preload.js'),
        contextIsolation: true,
        sandbox: true,
        nodeIntegration: false,
        spellcheck: false,
      },
    });
    lockNavigation(win.webContents);
    win.loadFile(path.join(__dirname, '..', 'settings', 'index.html'));
    win.once('ready-to-show', () => {
      if (!win || win.isDestroyed()) return;
      win.showInactive();
      win.moveTop();
      if (focus) win.focus();
      // Once it is up, the window can be clicked and typed in like any other. Doing this before
      // showing would let the window manager give it the keyboard as it appears.
      win.setFocusable(true);
    });
    // A settings window never outlives the pet: closing it is not quitting.
    win.on('close', () => clearTimeout(saveTimer));
    win.on('closed', () => {
      clearTimeout(saveTimer);
      win = null;
      // Closing Settings frees everything Browse held (#163): the parsed catalogue lives in the main
      // process, so it survives the window unless it is dropped here. The disk cache keeps it.
      if (hooks.petdex && hooks.petdex.release) hooks.petdex.release();
    });
    win.webContents.on('render-process-gone', () => {
      if (win && !win.isDestroyed()) win.reload();
    });
    // Remember the size after a resize, not on every frame of a drag. A window manager that tiles
    // or snaps windows (GlazeWM, FancyZones) may pick the size instead; then that is what is saved,
    // which is the size the user is looking at.
    win.on('resize', () => { clearTimeout(saveTimer); saveTimer = setTimeout(rememberSize, 400); });
  }

  function close() {
    if (win && !win.isDestroyed()) win.close();
  }

  function channelFor(sender) {
    return !!win && !win.isDestroyed() && sender === win.webContents;
  }

  ipcMain.handle('settings:get', (e) => {
    if (!channelFor(e.sender)) return null;
    return { ...hooks.state(), pets: hooks.pets() };
  });
  ipcMain.handle('settings:update', (e, patch) => {
    if (!channelFor(e.sender) || !patch || typeof patch !== 'object') return null;
    return hooks.update(patch);
  });
  // Rescan the pet folders (#96): the Refresh button. Rescans like the tray (hooks.refresh, which
  // is rescanPets in main.js: it rebuilds the installed list and the tray menu), then answers with
  // the new tiles and the chosen pet, so the picker updates without reopening the window.
  ipcMain.handle('settings:rescan-pets', (e) => {
    if (!channelFor(e.sender) || !hooks.refresh) return null;
    hooks.refresh();
    return { pets: hooks.pets(), pet: hooks.settings().pet };
  });
  // Remove one installed Petdex or Codex pet (#164, #165). The window sends the pet key only; main
  // re-finds the pet in the list to get its source folder and deletes it there (hooks.removePet,
  // removeInstalledPet in main.js), which also moves the chosen pet to Pip and rescans. The answer
  // carries the new tiles, so the Installed list and Browse update at once, plus any reason a removal
  // was refused.
  ipcMain.handle('settings:remove-pet', (e, key) => {
    if (!channelFor(e.sender) || !hooks.removePet || typeof key !== 'string') return { ok: false, reason: 'No pet chosen.' };
    return hooks.removePet(key);
  });
  // Live data pairing (#23). Only this window may pair. The token is passed straight to the main
  // process's store and never comes back: the reply is the pairing state, token-free.
  ipcMain.handle('settings:pair', (e, token) => {
    if (!channelFor(e.sender) || typeof token !== 'string' || !hooks.pair) return null;
    return hooks.pair(token);
  });
  ipcMain.handle('settings:unpair', (e) => {
    if (!channelFor(e.sender) || !hooks.unpair) return null;
    return hooks.unpair();
  });
  // Automatic updates (#169): the About pane's Check, Update and Restart now buttons. hooks.updater()
  // is the updater from src/main/updater.js, or null when updates are off in this run; each action
  // answers with the About view of the state right after it. Quitting for an install happens only
  // through 'update-restart', which is the "Restart now" button.
  const updateOf = () => (hooks.updater ? hooks.updater() : null);
  const aboutUpdate = (u) => updateState.about(u.state(), { enabled: u.enabled });
  ipcMain.handle('settings:update-check', (e) => {
    const u = updateOf(); if (!channelFor(e.sender) || !u) return null;
    u.check();
    return aboutUpdate(u);
  });
  ipcMain.handle('settings:update-download', (e) => {
    const u = updateOf(); if (!channelFor(e.sender) || !u) return null;
    u.download();
    return aboutUpdate(u);
  });
  ipcMain.handle('settings:update-restart', (e) => {
    const u = updateOf(); if (!channelFor(e.sender) || !u) return null;
    u.restart();
    return aboutUpdate(u);
  });

  // ---- Petdex Browse (#163) ---------------------------------------------------------------------
  // The window names a slug; every network call and every file write happens in the main process,
  // behind hooks.petdex (the src/main/petdex.js instance). Nothing here takes a URL or a path from
  // the renderer, and only this window may use these channels. They do nothing while Browse is
  // closed, because the renderer only calls them once Browse is opened.
  const pd = () => hooks.petdex || null;
  ipcMain.handle('settings:browse-catalogue', (e, force) => {
    const p = pd(); if (!channelFor(e.sender) || !p) return { ok: false, reason: 'Browse is not available.' };
    const res = p.getCatalogue({ force: force === true });
    // Never a promise: wait for it, then add the cache size for the footer's "Clear cache (34 MB)".
    return Promise.resolve(res).then(async (r) => {
      if (r && r.ok && typeof p.cacheBytes === 'function') r.cacheSize = petdexShared.formatCacheSize(await p.cacheBytes());
      return r;
    });
  });
  // The animated preview of one pet: the sheet bytes as a data URL, held in memory only.
  ipcMain.handle('settings:browse-sheet', (e, slug) => {
    const p = pd(); if (!channelFor(e.sender) || !p || typeof slug !== 'string') return { ok: false, reason: 'No pet chosen.' };
    return p.getSheet(slug);
  });
  // A stored thumbnail, or a freshly decoded one coming back from the renderer for the disk cache.
  ipcMain.handle('settings:browse-thumb-get', (e, slug) => {
    const p = pd(); if (!channelFor(e.sender) || !p || typeof slug !== 'string') return null;
    return p.getThumbnail(slug);
  });
  ipcMain.handle('settings:browse-thumb-put', (e, slug, dataUrl) => {
    const p = pd(); if (!channelFor(e.sender) || !p || typeof slug !== 'string') return { ok: false };
    return p.putThumbnail(slug, dataUrl);
  });
  // Install one pet into ~/.petdex/pets, then rescan so it appears in the installed list and the
  // tray, and the button can become "Use". A failed install leaves no folder and reports the reason.
  ipcMain.handle('settings:browse-install', async (e, slug) => {
    const p = pd(); if (!channelFor(e.sender) || !p || typeof slug !== 'string') return { ok: false, reason: 'No pet chosen.' };
    const res = await p.install(slug);
    if (res && res.ok && hooks.refresh) { hooks.refresh(); res.pets = hooks.pets(); res.pet = hooks.settings().pet; }
    return res;
  });
  ipcMain.handle('settings:browse-clear-cache', (e) => {
    const p = pd(); if (!channelFor(e.sender) || !p) return { ok: false };
    return p.clearCache();
  });
  // Credit / takedown links. Only a page on petdex.dev opens: an asset host URL is not a page, and
  // nothing the renderer invents can reach another site.
  ipcMain.on('settings:browse-open', (e, url) => {
    if (!channelFor(e.sender)) return;
    const u = petdexShared.allowedUrl(url);
    if (u && u.hostname === petdexShared.HOSTS.site) shell.openExternal(u.toString()).catch(() => {});
  });

  ipcMain.on('settings:close', (e) => { if (channelFor(e.sender)) { rememberSize(); close(); } });
  ipcMain.on('settings:minimize', (e) => { if (channelFor(e.sender)) win.minimize(); });
  ipcMain.on('settings:maximize', (e) => {
    if (!channelFor(e.sender)) return;
    if (win.isMaximized()) win.unmaximize(); else win.maximize();
  });

  return {
    open,
    close,
    sendState,
    setTheme,
  };
}

module.exports = { createSettingsWindow };
