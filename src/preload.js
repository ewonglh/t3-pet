const { contextBridge, ipcRenderer } = require('electron');

const CHANNELS = ['display', 'cursor', 'status', 'paused', 'command', 'pet', 'cards', 'key', 'settings', 'menu', 'theme', 'command-result', 'reply'];

contextBridge.exposeInMainWorld('petAPI', {
  on(channel, cb) {
    if (!CHANNELS.includes(channel)) return;
    ipcRenderer.on(channel, (_e, data) => cb(data));
  },
  setClickable: (on) => ipcRenderer.send('clickable', !!on),
  setKeysActive: (on) => ipcRenderer.send('keys-active', !!on),
  setAsleep: (asleep) => ipcRenderer.send('asleep', !!asleep),
  // The pet is in hand (#178): true from pick-up to release, so the window follows the pointer's
  // display while it is dragged, and the drag is kept across a move. Every way a drag ends sends
  // false, so a dropped pet never leaves the window following the pointer.
  setHeld: (held) => ipcRenderer.send('pet-held', !!held),
  // The window's rectangle, in screen DIP (#189): the box around what is visible, at the work
  // area's origin. Sent once per frame whose box changed; main puts the window there.
  setBox: (rect) => ipcRenderer.send('box', { x: rect.x, y: rect.y, width: rect.width, height: rect.height }),
  openApp: () => ipcRenderer.send('open-app'),
  openMenu: () => ipcRenderer.send('open-menu'),
  openLive: () => ipcRenderer.send('live-open'),
  openCard: (id) => ipcRenderer.send('card-open', String(id)),
  dismissCard: (id) => ipcRenderer.send('card-dismiss', String(id)),
  // Stop a running thread (#25): the live card's Stop, by the card's opaque thread token.
  stopCard: (token) => ipcRenderer.send('card-stop', String(token)),
  // A follow-up (#25): the card's thread token and the text. `mode` is 'queue' or 'steer' for the live
  // card's follow-up bar (#125) and absent for a Reply on a completed card.
  sendFollowUp: (token, text, mode) => ipcRenderer.send('card-send', { token: String(token), text: String(text || ''), mode: mode === 'queue' || mode === 'steer' ? mode : undefined }),
  // The follow-up bar needs keys (#137): ask the main process to make the overlay window focusable
  // and focused while the bar is up, and to put it back (focusable: false, click-through) when it goes.
  replyFocus: (on) => ipcRenderer.send('reply-focus', !!on),
  // The right-click menu: ask for one, then choose an item. The main process runs it, so the menu
  // and the tray share one implementation (src/main/menu.js).
  menu: (x, y) => ipcRenderer.send('menu-open', { x: Math.round(x), y: Math.round(y) }),
  menuPick: (id, petKey, state) => ipcRenderer.send('menu-pick', { id: String(id), petKey: petKey == null ? null : String(petKey), state: state ? { following: state.following === true, gravity: state.gravity !== false } : null }),
  menuClose: (reason) => ipcRenderer.send('menu-close', String(reason)),
  // The chosen pet's sheet could not be decoded here: ask for the built-in pet (#107). `mine` is
  // the load number the renderer gave the failed pet, so a newer choice is not overwritten.
  petFallback: (mine) => ipcRenderer.send('pet-fallback', mine),
  ready: () => ipcRenderer.send('ready'),
});
