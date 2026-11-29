// Builds the app icon and tray icon source from Pip's spritesheet (the built-in pet), so there is
// no separate icon file to keep in step. Writes build/icon.ico in sizes Windows uses for the exe,
// taskbar and shortcuts, cropped to the painted area of Pip's first idle frame like the tray icon
// (src/main/icon.js). Reads the sheet with a small PNG decoder, so there are no dependencies.
// Usage: node scripts/make-ico.mjs
import { createRequire } from 'node:module';
import { readFileSync, mkdirSync, writeFileSync } from 'node:fs';
import { inflateSync } from 'node:zlib';

const require = createRequire(import.meta.url);
const { FRAME_W, FRAME_H } = require('../src/shared/sheet-grid.js');

const SIZES = [16, 24, 32, 48, 64, 128, 256];

// ---- decode the sheet: 8-bit RGBA, not interlaced (what Petdex sheets are) ----------------
function decodePng(buf) {
  if (buf.readUInt32BE(0) !== 0x89504e47) throw new Error('not a PNG');
  let w = 0, h = 0; const idat = [];
  for (let p = 8; p < buf.length;) {
    const len = buf.readUInt32BE(p), type = buf.toString('ascii', p + 4, p + 8), data = buf.subarray(p + 8, p + 8 + len);
    if (type === 'IHDR') {
      w = data.readUInt32BE(0); h = data.readUInt32BE(4);
      if (data[8] !== 8 || data[9] !== 6 || data[12] !== 0) throw new Error('the sheet must be 8-bit RGBA and not interlaced');
    } else if (type === 'IDAT') idat.push(data);
    p += 12 + len;
  }
  const raw = inflateSync(Buffer.concat(idat)), stride = w * 4, out = Buffer.alloc(stride * h);
  for (let y = 0; y < h; y++) {
    const f = raw[y * (stride + 1)], src = y * (stride + 1) + 1, dst = y * stride;
    for (let x = 0; x < stride; x++) {
      const a = x >= 4 ? out[dst + x - 4] : 0, b = y ? out[dst - stride + x] : 0, c = x >= 4 && y ? out[dst - stride + x - 4] : 0;
      const pa = Math.abs(b - c), pb = Math.abs(a - c), pc = Math.abs(a + b - 2 * c);
      const pred = f === 0 ? 0 : f === 1 ? a : f === 2 ? b : f === 3 ? (a + b) >> 1 : (pa <= pb && pa <= pc ? a : pb <= pc ? b : c);
      out[dst + x] = (raw[src + x] + pred) & 255;
    }
  }
  return { w, h, rgba: out };
}

// Smallest square around the painted pixels, as src/main/icon.js crops it: centred on the pixel
// box, 4 px of margin, never outside the frame. Kept in step by hand with that file.
function paintedSquare(rgba, w, h) {
  let l = w, r = -1, t = h, b = -1;
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      if (rgba[(y * w + x) * 4 + 3] < 16) continue;
      if (x < l) l = x;
      if (x > r) r = x;
      if (y < t) t = y;
      if (y > b) b = y;
    }
  }
  if (r < 0) return { x: 0, y: 0, size: Math.min(w, h) };
  const side = Math.min(Math.max(r - l + 1, b - t + 1) + 4, w, h);
  const x = Math.max(0, Math.min(w - side, Math.round((l + r) / 2 - side / 2)));
  const y = Math.max(0, Math.min(h - side, Math.round((t + b) / 2 - side / 2)));
  return { x, y, size: side };
}

// Box-filter resample to size x size RGBA (a plain average over the source square; at the sizes
// used here the pixel-art source is either near 1:1 or heavily downsampled, where it reads fine).
function resize(square, size) {
  const out = Buffer.alloc(size * size * 4);
  const step = square.size / size;
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      const x0 = square.x + Math.floor(x * step), x1 = square.x + Math.floor((x + 1) * step);
      const y0 = square.y + Math.floor(y * step), y1 = square.y + Math.floor((y + 1) * step);
      let r = 0, g = 0, b = 0, a = 0, n = 0;
      for (let sy = y0; sy < Math.max(y0 + 1, y1); sy++) {
        for (let sx = x0; sx < Math.max(x0 + 1, x1); sx++) {
          const i = (sy * square.w + sx) * 4; // square.w is the stride of square.rgba
          r += square.rgba[i]; g += square.rgba[i + 1]; b += square.rgba[i + 2]; a += square.rgba[i + 3]; n++;
        }
      }
      const o = (y * size + x) * 4;
      out[o] = Math.round(r / n); out[o + 1] = Math.round(g / n); out[o + 2] = Math.round(b / n); out[o + 3] = Math.round(a / n);
    }
  }
  return out;
}

// The first idle frame, cropped: the tray icon and the exe icon show the same pose. Frame 0 is at
// the sheet's top-left, so the frame's pixels are the sheet's at the same x and y; the buffer
// keeps the full sheet and indexes with its stride.
const sheet = decodePng(readFileSync(new URL('../assets/pets/pip/spritesheet.png', import.meta.url)));
const square = paintedSquare(sheet.rgba, FRAME_W, FRAME_H);
const sized = SIZES.map((s) => ({ s, px: resize({ ...square, rgba: sheet.rgba, w: sheet.w }, s) }));

// ICO container: PNG-encoded entries (Vista and later), one per size.
const { deflateSync } = await import('node:zlib');
const crcTable = Array.from({ length: 256 }, (_, n) => { let c = n; for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; return c >>> 0; });
const crc = (buf) => { let c = 0xffffffff; for (const b of buf) c = crcTable[(c ^ b) & 255] ^ (c >>> 8); return (c ^ 0xffffffff) >>> 0; };
const chunk = (type, data) => {
  const len = Buffer.alloc(4); len.writeUInt32BE(data.length);
  const td = Buffer.concat([Buffer.from(type), data]);
  const c = Buffer.alloc(4); c.writeUInt32BE(crc(td));
  return Buffer.concat([len, td, c]);
};
const png = (px, size) => {
  const raw = Buffer.alloc((size * 4 + 1) * size);
  for (let y = 0; y < size; y++) px.copy(raw, y * (size * 4 + 1) + 1, y * size * 4, (y + 1) * size * 4);
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(size, 0); ihdr.writeUInt32BE(size, 4); ihdr[8] = 8; ihdr[9] = 6;
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', ihdr), chunk('IDAT', deflateSync(raw, { level: 9 })), chunk('IEND', Buffer.alloc(0)),
  ]);
};

const entries = sized.map(({ s, px }) => ({ s, data: png(px, s) }));
const header = Buffer.alloc(6);
header.writeUInt16LE(0, 0);
header.writeUInt16LE(1, 2); // type: icon
header.writeUInt16LE(entries.length, 4);
const dir = Buffer.alloc(entries.length * 16);
let offset = 6 + dir.length;
entries.forEach(({ s, data }, i) => {
  const d = dir.subarray(i * 16, i * 16 + 16);
  d[0] = s === 256 ? 0 : s; // 256 is written as 0
  d[1] = s === 256 ? 0 : s; // height, same encoding as width
  d[1] = 0; d[2] = 0; d[3] = 0; // colours, reserved
  d.writeUInt16LE(1, 4); d.writeUInt16LE(32, 6); // 1 icon, 32 bpp
  d.writeUInt32LE(data.length, 8); d.writeUInt32LE(offset, 12);
  offset += data.length;
});
mkdirSync(new URL('../build/', import.meta.url), { recursive: true });
const ico = Buffer.concat([header, dir, ...entries.map((e) => e.data)]);
writeFileSync(new URL('../build/icon.ico', import.meta.url), ico);
console.log(`wrote build/icon.ico (${ico.length} bytes, sizes ${SIZES.join(', ')})`);
