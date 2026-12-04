const { contextBridge, ipcRenderer } = require('electron');

// The settings window's preload: a small, fixed surface. Sandboxed and context-isolated, same as
// the overlay's preload. The main process checks every sender against the settings window.
contextBridge.exposeInMainWorld('settingsAPI', {
  get: () => ipcRenderer.invoke('settings:get'),
  update: (patch) => ipcRenderer.invoke('settings:update', patch),
  // Rescan the pet folders (#96): the Refresh button. Answers with the new tiles and the chosen pet.
  rescanPets: () => ipcRenderer.invoke('settings:rescan-pets'),
  // Remove an installed Petdex or Codex pet (#164, #165): the pet's folder name only. Main re-finds
  // the pet in its own list to learn its source folder, checks that it really sits there before
  // deleting it, and answers with the new tiles.
  removePet: (key) => ipcRenderer.invoke('settings:remove-pet', typeof key === 'string' ? key : ''),
  onState: (cb) => ipcRenderer.on('settings:state', (_e, state) => cb(state)),
  // The resolved theme from the main process (#19): the saved choice, or the OS when it is Match
  // system. The window sets data-theme and its own background from it.
  onTheme: (cb) => ipcRenderer.on('settings:theme', (_e, theme) => cb(theme)),
  // Live data pairing (#23). The token goes one way only (window -> main) and is never returned:
  // pair resolves with the pairing state, which never includes the token or part of it.
  pair: (token) => ipcRenderer.invoke('settings:pair', String(token || '')),
  unpair: () => ipcRenderer.invoke('settings:unpair'),
  // Automatic updates (#169), from Settings > About: check now, download the offered update, or
  // restart into the downloaded one. The main process owns the updater; each answers with its state.
  updateCheck: () => ipcRenderer.invoke('settings:update-check'),
  updateDownload: () => ipcRenderer.invoke('settings:update-download'),
  updateRestart: () => ipcRenderer.invoke('settings:update-restart'),
  // Petdex Browse (#163). The window names a slug, never a URL or a path; the main process owns
  // every download and file write. These are called only while the Browse tab is open.
  browseCatalogue: (force) => ipcRenderer.invoke('settings:browse-catalogue', force === true),
  browseSheet: (slug) => ipcRenderer.invoke('settings:browse-sheet', String(slug || '')),
  browseThumbGet: (slug) => ipcRenderer.invoke('settings:browse-thumb-get', String(slug || '')),
  browseThumbPut: (slug, dataUrl) => ipcRenderer.invoke('settings:browse-thumb-put', String(slug || ''), String(dataUrl || '')),
  browseInstall: (slug) => ipcRenderer.invoke('settings:browse-install', String(slug || '')),
  browseClearCache: () => ipcRenderer.invoke('settings:browse-clear-cache'),
  // Opens a Petdex page (a pet's credit page, or the takedown note). Main re-checks the address.
  browseOpen: (url) => ipcRenderer.send('settings:browse-open', String(url || '')),
  close: () => ipcRenderer.send('settings:close'),
  minimize: () => ipcRenderer.send('settings:minimize'),
  maximize: () => ipcRenderer.send('settings:maximize'),
});
