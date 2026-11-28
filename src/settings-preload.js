const { contextBridge, ipcRenderer } = require('electron');

// The settings window's preload: a small, fixed surface. Sandboxed and context-isolated, same as
// the overlay's preload. The main process checks every sender against the settings window.
contextBridge.exposeInMainWorld('settingsAPI', {
  get: () => ipcRenderer.invoke('settings:get'),
  update: (patch) => ipcRenderer.invoke('settings:update', patch),
  onState: (cb) => ipcRenderer.on('settings:state', (_e, state) => cb(state)),
  close: () => ipcRenderer.send('settings:close'),
  minimize: () => ipcRenderer.send('settings:minimize'),
  maximize: () => ipcRenderer.send('settings:maximize'),
  setTheme: (theme) => ipcRenderer.send('settings:theme', theme),
});
