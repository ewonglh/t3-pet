// Where a file inside an Electron asar archive really lives on disk.
//
// Electron's own fs calls read inside app.asar, but a process it starts with the system `node` (the
// fallback poller) has no such support and cannot open a path under app.asar. electron-builder
// unpacks listed files beside the archive in app.asar.unpacked (see "asarUnpack" in package.json),
// so this maps a path in app.asar to that copy. Outside a package (npm start, tests) the path is
// returned unchanged. Pure, so it is tested under node.
'use strict';
const fs = require('node:fs');
const path = require('node:path');

// The path with app.asar replaced by app.asar.unpacked, or the same path when it is not an asar
// path. The unpacked copy is preferred when it exists; otherwise the original is kept, so a build
// that forgot to unpack still gets a clear "cannot find module" instead of a silent no-op.
function unpackedPath(file) {
  if (typeof file !== 'string' || !/(^|[\\/])app\.asar([\\/]|$)/.test(file)) return file;
  const candidate = file.replace(/(^|[\\/])app\.asar([\\/]|$)/, (m) => m.replace('app.asar', 'app.asar.unpacked'));
  try {
    if (fs.statSync(candidate).isFile()) return candidate;
  } catch { /* not unpacked: keep the original path */ }
  return file;
}

module.exports = { unpackedPath };
