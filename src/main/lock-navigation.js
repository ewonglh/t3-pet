// Keeps a window on the page it was loaded with (#239). Dropping a link or a file on a window would
// otherwise navigate it, and the new page would still get the preload bridge. loadFile and reload
// from this process are not affected: Electron only raises will-navigate for the page's own moves.
'use strict';

function lockNavigation(webContents) {
  webContents.on('will-navigate', (e) => e.preventDefault());
  webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
}

module.exports = { lockNavigation };
