// Builds the tray icon from Pip's first idle frame (the built-in pet), cropped to the painted
// area and scaled down, so no separate icon file is needed.
'use strict';
const path = require('node:path');
const { nativeImage } = require('electron');
const { DEFAULT_PET_DIR } = require('./pets');
const { FRAME_W, FRAME_H } = require('../shared/sheet-grid');

// Smallest square around the visible pixels of an image, as a crop rectangle.
function paintedSquare(img) {
  const { width, height } = img.getSize();
  const px = img.toBitmap(); // 4 bytes per pixel, alpha last in both BGRA and RGBA
  let l = width, r = -1, t = height, b = -1;
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      if (px[(y * width + x) * 4 + 3] < 16) continue;
      if (x < l) l = x;
      if (x > r) r = x;
      if (y < t) t = y;
      if (y > b) b = y;
    }
  }
  if (r < 0) return { x: 0, y: 0, width, height };
  const side = Math.min(Math.max(r - l + 1, b - t + 1) + 4, width, height);
  const x = Math.max(0, Math.min(width - side, Math.round((l + r) / 2 - side / 2)));
  const y = Math.max(0, Math.min(height - side, Math.round((t + b) / 2 - side / 2)));
  return { x, y, width: side, height: side };
}

function trayImage() {
  const sheet = nativeImage.createFromPath(path.join(DEFAULT_PET_DIR, 'spritesheet.png'));
  if (sheet.isEmpty()) { // Pip is missing: a plain square, so the tray (and its menu) still works
    return nativeImage.createFromBitmap(Buffer.alloc(16 * 16 * 4, 0xff), { width: 16, height: 16 });
  }
  const frame = sheet.crop({ x: 0, y: 0, width: FRAME_W, height: FRAME_H });
  const icon = frame.crop(paintedSquare(frame));
  const img = nativeImage.createEmpty();
  img.addRepresentation({ scaleFactor: 1, width: 16, height: 16, buffer: icon.resize({ width: 16, height: 16, quality: 'best' }).toPNG() });
  img.addRepresentation({ scaleFactor: 2, width: 32, height: 32, buffer: icon.resize({ width: 32, height: 32, quality: 'best' }).toPNG() });
  return img;
}

module.exports = { trayImage };
