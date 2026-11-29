const { contextBridge, ipcRenderer } = require('electron');

// The settings window's preload: a small, fixed surface. Sandboxed and context-isolated, same as
// the overlay's preload. The main process checks every sender against the settings window.
contextBridge.exposeInMainWorld('settingsAPI', {
  get: () => ipcRenderer.invoke('settings:get'),
  update: (patch) => ipcRenderer.invoke('settings:update', patch),
  onState: (cb) => ipcRenderer.on('settings:state', (_e, state) => cb(state)),
  // The resolved theme from the main process (#19): the saved choice, or the OS when it is Match
  // system. The window sets data-theme and its own background from it.
  onTheme: (cb) => ipcRenderer.on('settings:theme', (_e, theme) => cb(theme)),
  close: () => ipcRenderer.send('settings:close'),
  minimize: () => ipcRenderer.send('settings:minimize'),
  maximize: () => ipcRenderer.send('settings:maximize'),
});
