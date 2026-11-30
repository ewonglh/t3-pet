// Builds the tray icon from Pip's first idle frame (the built-in pet), cropped to the painted
// area and scaled down, so no separate icon file is needed.
'use strict';
const path = require('node:path');
const { nativeImage } = require('electron');
const { DEFAULT_PET_DIR } = require('./pets');
const { FRAME_W, FRAME_H } = require('../shared/sheet-grid');
const ICON = require('../shared/icon-crop');

// The same crop as the app icon (scripts/make-ico.mjs), through the same module: a square around
// the painted pixels with a small, even margin. nativeImage's bitmap rows are `width` wide, so the
// stride is the frame's own width here.
function paintedSquare(img) {
  const { width, height } = img.getSize();
  return ICON.iconSquare(ICON.paintedBox(img.toBitmap(), width, width, height), width, height);
}

function trayImage() {
  const sheet = nativeImage.createFromPath(path.join(DEFAULT_PET_DIR, 'spritesheet.png'));
  if (sheet.isEmpty()) { // Pip is missing: a plain square, so the tray (and its menu) still works
    return nativeImage.createFromBitmap(Buffer.alloc(16 * 16 * 4, 0xff), { width: 16, height: 16 });
  }
  const frame = sheet.crop({ x: 0, y: 0, width: FRAME_W, height: FRAME_H });
  const square = paintedSquare(frame); // { x, y, size }
  const icon = frame.crop({ x: square.x, y: square.y, width: square.size, height: square.size });
  const img = nativeImage.createEmpty();
  img.addRepresentation({ scaleFactor: 1, width: 16, height: 16, buffer: icon.resize({ width: 16, height: 16, quality: 'best' }).toPNG() });
  img.addRepresentation({ scaleFactor: 2, width: 32, height: 32, buffer: icon.resize({ width: 32, height: 32, quality: 'best' }).toPNG() });
  return img;
}

module.exports = { trayImage };
