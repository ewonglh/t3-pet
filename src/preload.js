const { contextBridge, ipcRenderer } = require('electron');

const CHANNELS = ['display', 'cursor', 'status', 'paused', 'command', 'pet', 'cards', 'key', 'settings'];

contextBridge.exposeInMainWorld('petAPI', {
  on(channel, cb) {
    if (!CHANNELS.includes(channel)) return;
    ipcRenderer.on(channel, (_e, data) => cb(data));
  },
  setClickable: (on) => ipcRenderer.send('clickable', !!on),
  setKeysActive: (on) => ipcRenderer.send('keys-active', !!on),
  setAsleep: (asleep) => ipcRenderer.send('asleep', !!asleep),
  openApp: () => ipcRenderer.send('open-app'),
  openMenu: () => ipcRenderer.send('open-menu'),
  openLive: () => ipcRenderer.send('live-open'),
  openCard: (id) => ipcRenderer.send('card-open', String(id)),
  dismissCard: (id) => ipcRenderer.send('card-dismiss', String(id)),
  ready: () => ipcRenderer.send('ready'),
});
