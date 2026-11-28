// Renders one frame of each of Pip's nine rows into one crisp PNG (assets/animations.png) for the README.
// Reads assets/pets/pip/spritesheet.png with a small PNG decoder, so there are no dependencies.
// Usage: node scripts/make-sheet.mjs
import { createRequire } from 'node:module';
import { readFileSync, writeFileSync } from 'node:fs';
import { deflateSync, inflateSync } from 'node:zlib';

const require = createRequire(import.meta.url);
const G = require('../src/shared/sheet-grid.js');

// [row name, frame to show, what the app plays it for] (frames picked so each pose reads at a glance)
const CELLS = [
  ['idle', 0, 'idle, asleep'], ['running-right', 2, 'following'], ['running-left', 2, 'following'],
  ['waving', 2, 'done, petted'], ['jumping', 2, 'dragged, falling'], ['failed', 2, 'error, hurt'],
  ['waiting', 2, 'waiting on you'], ['running', 2, 'working'], ['review', 2, 'not used'],
];
const COLS = 5, PAD = 8, TEXT = 2, LABEL_H = 3 * 5 * TEXT + 8; // two lines of text at TEXT scale, plus gaps
const BG = [0x1d, 0x1c, 0x24], TITLE = [0xec, 0xeb, 0xf3], SUB = [0x9b, 0x99, 0xad];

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

const sheet = decodePng(readFileSync(new URL('../assets/pets/pip/spritesheet.png', import.meta.url)));
if (G.rowsForSize(sheet.w, sheet.h) !== 9) throw new Error(`unexpected sheet size ${sheet.w}x${sheet.h}`);
const alphaAt = (x, y) => sheet.rgba[(y * sheet.w + x) * 4 + 3];
const origin = (name, frame) => [frame * G.FRAME_W, G.ROW_NAMES.indexOf(name) * G.FRAME_H];

// one crop for every cell (the box around everything that is drawn), so feet line up across cells
let bx0 = G.FRAME_W, by0 = G.FRAME_H, bx1 = -1, by1 = -1;
for (const [name, frame] of CELLS) {
  const [ox, oy] = origin(name, frame);
  for (let y = 0; y < G.FRAME_H; y++) for (let x = 0; x < G.FRAME_W; x++) {
    if (alphaAt(ox + x, oy + y) < 8) continue;
    bx0 = Math.min(bx0, x); bx1 = Math.max(bx1, x); by0 = Math.min(by0, y); by1 = Math.max(by1, y);
  }
}
const CW = bx1 - bx0 + 1 + PAD * 2, CH = by1 - by0 + 1 + PAD * 2 + LABEL_H;
const W = COLS * CW, H = Math.ceil(CELLS.length / COLS) * CH;
const img = Buffer.alloc(W * H * 4);
for (let i = 0; i < W * H; i++) { img[i * 4] = BG[0]; img[i * 4 + 1] = BG[1]; img[i * 4 + 2] = BG[2]; img[i * 4 + 3] = 255; }

// ---- 3x5 pixel font (some glyphs wider), uppercase only ------------------------------------
const FONT = {
  A: ['.#.', '#.#', '###', '#.#', '#.#'], B: ['##.', '#.#', '##.', '#.#', '##.'], C: ['.##', '#..', '#..', '#..', '.##'],
  D: ['##.', '#.#', '#.#', '#.#', '##.'], E: ['###', '#..', '##.', '#..', '###'], F: ['###', '#..', '##.', '#..', '#..'],
  G: ['.##', '#..', '#.#', '#.#', '.##'], H: ['#.#', '#.#', '###', '#.#', '#.#'], I: ['###', '.#.', '.#.', '.#.', '###'],
  J: ['..#', '..#', '..#', '#.#', '.#.'], K: ['#.#', '#.#', '##.', '#.#', '#.#'], L: ['#..', '#..', '#..', '#..', '###'],
  M: ['#...#', '##.##', '#.#.#', '#...#', '#...#'], N: ['#..#', '##.#', '#.##', '#..#', '#..#'], O: ['.#.', '#.#', '#.#', '#.#', '.#.'],
  P: ['##.', '#.#', '##.', '#..', '#..'], Q: ['.#.', '#.#', '#.#', '##.', '.##'], R: ['##.', '#.#', '##.', '#.#', '#.#'],
  S: ['.##', '#..', '.#.', '..#', '##.'], T: ['###', '.#.', '.#.', '.#.', '.#.'], U: ['#.#', '#.#', '#.#', '#.#', '###'],
  V: ['#.#', '#.#', '#.#', '#.#', '.#.'], W: ['#...#', '#...#', '#.#.#', '##.##', '#...#'], X: ['#.#', '#.#', '.#.', '#.#', '#.#'],
  Y: ['#.#', '#.#', '.#.', '.#.', '.#.'], Z: ['###', '..#', '.#.', '#..', '###'],
  ' ': ['..', '..', '..', '..', '..'], ',': ['.', '.', '.', '#', '#'], '-': ['...', '...', '###', '...', '...'], '?': ['##.', '..#', '.#.', '...', '.#.'],
};
const glyph = (ch) => FONT[ch.toUpperCase()] || FONT['?'];
const textWidth = (str) => [...str].reduce((w, ch) => w + (glyph(ch)[0].length + 1) * TEXT, -TEXT);
function drawText(x, y, str, [r, g, b]) {
  for (const ch of str) {
    const gl = glyph(ch);
    gl.forEach((row, gy) => [...row].forEach((c, gx) => {
      if (c !== '#') return;
      for (let dy = 0; dy < TEXT; dy++) for (let dx = 0; dx < TEXT; dx++) {
        const i = ((y + gy * TEXT + dy) * W + x + gx * TEXT + dx) * 4;
        img[i] = r; img[i + 1] = g; img[i + 2] = b;
      }
    }));
    x += (gl[0].length + 1) * TEXT;
  }
}

CELLS.forEach(([name, frame, used], i) => {
  const cx = (i % COLS) * CW, cy = Math.floor(i / COLS) * CH;
  const [ox, oy] = origin(name, frame);
  for (let y = by0; y <= by1; y++) for (let x = bx0; x <= bx1; x++) {
    const s = ((oy + y) * sheet.w + ox + x) * 4, a = sheet.rgba[s + 3] / 255;
    if (!a) continue;
    const d = ((cy + PAD + y - by0) * W + cx + PAD + x - bx0) * 4; // alpha-blend onto the background
    for (let k = 0; k < 3; k++) img[d + k] = Math.round(sheet.rgba[s + k] * a + img[d + k] * (1 - a));
  }
  const ty = cy + PAD * 2 + (by1 - by0 + 1);
  drawText(Math.round(cx + CW / 2 - textWidth(name) / 2), ty, name, TITLE);
  drawText(Math.round(cx + CW / 2 - textWidth(used) / 2), ty + 5 * TEXT + 4, used, SUB);
});

// ---- minimal PNG encoder (RGBA, filter 0) ------------------------------------------------
const raw = Buffer.alloc((W * 4 + 1) * H);
for (let y = 0; y < H; y++) img.copy(raw, y * (W * 4 + 1) + 1, y * W * 4, (y + 1) * W * 4);
const crcTable = Array.from({ length: 256 }, (_, n) => { let c = n; for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; return c >>> 0; });
const crc = (buf) => { let c = 0xffffffff; for (const b of buf) c = crcTable[(c ^ b) & 255] ^ (c >>> 8); return (c ^ 0xffffffff) >>> 0; };
const chunk = (type, data) => {
  const len = Buffer.alloc(4); len.writeUInt32BE(data.length);
  const td = Buffer.concat([Buffer.from(type), data]);
  const c = Buffer.alloc(4); c.writeUInt32BE(crc(td));
  return Buffer.concat([len, td, c]);
};
const ihdr = Buffer.alloc(13);
ihdr.writeUInt32BE(W, 0); ihdr.writeUInt32BE(H, 4); ihdr[8] = 8; ihdr[9] = 6;
const png = Buffer.concat([
  Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
  chunk('IHDR', ihdr), chunk('IDAT', deflateSync(raw, { level: 9 })), chunk('IEND', Buffer.alloc(0)),
]);
writeFileSync(new URL('../assets/animations.png', import.meta.url), png);
console.log(`wrote assets/animations.png ${W}x${H}, ${png.length} bytes`);
