// Loads a Petdex / Codex pet folder: pet.json plus a spritesheet (.webp or .png). Reads only those
// two files, checks the sheet size against the 8-column, 192x208 px layout, and returns the image
// bytes. A pet may also name an optional gaze image (see src/shared/gaze.js). Never throws; a bad
// pet gives { ok: false, reason } so the caller can fall back.
'use strict';
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { rowsForSize } = require('../shared/sheet-grid');
const { ROW } = require('../shared/pet-rows');
const { rowFps } = require('../shared/sheet-timing');
const { isGazeSheet } = require('../shared/gaze');
const { isDirectChild } = require('../shared/pet-remove');

const MAX_JSON_BYTES = 64 * 1024;
const MAX_SHEET_BYTES = 16 * 1024 * 1024;
const MIME = { '.webp': 'image/webp', '.png': 'image/png' };

// Folders where Petdex and Codex install pets. T3PET_PETDEX_DIR points the Petdex one at a throwaway
// folder for a test (Browse's install check, #163): it is never saved, and with it unset the list is
// exactly the two home folders.
function petRoots() {
  const home = os.homedir();
  const dir = process.env.T3PET_PETDEX_DIR;
  return [dir || path.join(home, '.petdex', 'pets'), path.join(home, '.codex', 'pets')];
}

// Width and height from the image header, or null. Supports PNG and WebP (lossy, lossless, extended).
function readImageSize(buf) {
  if (buf.length >= 24 && buf.readUInt32BE(0) === 0x89504e47 && buf.toString('ascii', 12, 16) === 'IHDR') {
    return { width: buf.readUInt32BE(16), height: buf.readUInt32BE(20) };
  }
  if (buf.length >= 30 && buf.toString('ascii', 0, 4) === 'RIFF' && buf.toString('ascii', 8, 12) === 'WEBP') {
    const kind = buf.toString('ascii', 12, 16);
    if (kind === 'VP8X') return { width: 1 + buf.readUIntLE(24, 3), height: 1 + buf.readUIntLE(27, 3) };
    if (kind === 'VP8L') {
      const v = buf.readUInt32LE(21);
      return { width: (v & 0x3fff) + 1, height: ((v >> 14) & 0x3fff) + 1 };
    }
    if (kind === 'VP8 ') return { width: buf.readUInt16LE(26) & 0x3fff, height: buf.readUInt16LE(28) & 0x3fff };
  }
  return null;
}

function fail(reason) { return { ok: false, reason }; }

// Read an image file named by a pet.json field, keeping it inside the pet folder and of a kind we
// can draw. Returns { bytes, mime } or { error }. headerOnly reads just the first bytes (listing).
const FIELD_LABEL = { spritesheetPath: 'spritesheet', gazePath: 'gaze image' };
function readPetImage(dir, rel, field, { headerOnly = false } = {}) {
  const label = FIELD_LABEL[field] || field;
  if (typeof rel !== 'string' || !rel) return { error: `pet.json has no ${field}` };
  const file = path.resolve(dir, rel);
  const inside = path.relative(path.resolve(dir), file);
  if (inside.startsWith('..') || path.isAbsolute(inside)) return { error: `${field} points outside the pet folder` };
  const mime = MIME[path.extname(file).toLowerCase()];
  if (!mime) return { error: `${field} must be .webp or .png` };
  try {
    if (fs.statSync(file).size > MAX_SHEET_BYTES) return { error: `${label} is too large` };
    if (headerOnly) { // listing pets: the size is in the first bytes, so skip the rest of the file
      const fd = fs.openSync(file, 'r');
      try {
        const buf = Buffer.alloc(64);
        return { bytes: buf.subarray(0, fs.readSync(fd, buf, 0, 64, 0)), mime };
      } finally { fs.closeSync(fd); }
    }
    return { bytes: fs.readFileSync(file), mime };
  } catch (e) {
    return { error: `cannot read ${label} (${e.code || e.message})` };
  }
}

// A pet's key: its folder name, as chosen in the menu or in T3PET_PET.
const PET_KEY = /^[\w.-]+$/;

function loadPetFolder(dir, { headerOnly = false } = {}) {
  let manifest;
  try {
    const jsonPath = path.join(dir, 'pet.json');
    if (fs.statSync(jsonPath).size > MAX_JSON_BYTES) return fail('pet.json is too large');
    manifest = JSON.parse(fs.readFileSync(jsonPath, 'utf8'));
  } catch (e) {
    return fail(`cannot read pet.json (${e.code || e.message})`);
  }
  if (!manifest || typeof manifest !== 'object') return fail('pet.json is not an object');

  const sheet = readPetImage(dir, manifest.spritesheetPath, 'spritesheetPath', { headerOnly });
  if (sheet.error) return fail(sheet.error);
  const size = readImageSize(sheet.bytes);
  if (!size) return fail('spritesheet is not a readable PNG or WebP');
  const rows = rowsForSize(size.width, size.height);
  if (!rows) return fail(`spritesheet is ${size.width}x${size.height}; expected 1536 wide and 1872 or 2288 tall`);

  // The gaze image is optional. A broken or wrongly sized one is not fatal: the pet still loads
  // and simply has no gaze frames, with the reason in `warnings`.
  const text = (v, fallback) => (typeof v === 'string' && v.trim() ? v.trim().slice(0, 80) : fallback);
  const id = text(manifest.id, path.basename(dir));
  const { fps, warnings } = rowFps(manifest.fps, Object.keys(ROW), rows);
  let gaze = null;
  if (manifest.gazePath !== undefined) {
    const g = readPetImage(dir, manifest.gazePath, 'gazePath', { headerOnly });
    const gsize = g.error ? null : readImageSize(g.bytes);
    if (g.error) warnings.push(`gaze image ignored: ${g.error}`);
    else if (!gsize) warnings.push('gaze image ignored: not a readable PNG or WebP');
    else if (!isGazeSheet(gsize.width, gsize.height)) warnings.push(`gaze image ignored: it is ${gsize.width}x${gsize.height}; expected 576x624`);
    else gaze = { mime: g.mime, bytes: headerOnly ? null : g.bytes };
  }
  return { ok: true, id, name: text(manifest.displayName, id), rows, mime: sheet.mime, bytes: headerOnly ? null : sheet.bytes, gaze, fps, warnings };
}

const MAX_LISTED = 100;

// Pets installed in the Petdex and Codex folders, for a menu. Reads only pet.json and the first
// bytes of each sheet. key is the folder name (what resolvePet looks up); a pet in an earlier root
// hides one with the same key in a later root, as resolvePet would. Broken folders are skipped.
// `source` is 'petdex' for the first root and 'codex' for the rest, and it is what removePet uses to
// pick the folder back out (#165): a pet is listed from one folder, so it is removed from that one.
function listPets(roots = petRoots()) {
  const out = [];
  const seen = new Set();
  for (let i = 0; i < roots.length; i++) {
    const root = roots[i];
    let names;
    try { names = fs.readdirSync(root, { withFileTypes: true }); } catch { continue; }
    for (const e of names) {
      if (!e.isDirectory() || !PET_KEY.test(e.name) || seen.has(e.name)) continue;
      const pet = loadPetFolder(path.join(root, e.name), { headerOnly: true });
      if (!pet.ok) continue;
      seen.add(e.name);
      out.push({ key: e.name, name: pet.name, rows: pet.rows, source: i === 0 ? 'petdex' : 'codex' });
      if (out.length >= MAX_LISTED) return out;
    }
  }
  return out.sort((a, b) => a.name.localeCompare(b.name));
}

// Which root a source means: 'petdex' is the first root, 'codex' the second. Anything else is not a
// source this app knows, and is refused rather than guessed, so a bug in a caller cannot delete from
// the wrong folder. The second root carries Codex's pets (#165), which Codex itself also uses.
function rootForSource(roots, source) {
  if (source === 'petdex') return roots[0];
  if (source === 'codex') return roots[1];
  return null;
}

// Remove one installed pet (#164, #165). The caller names the folder (the pet key) and where it was
// listed from (its source); the folder is found again here, and only ever deleted when its real path
// sits directly inside the real root for that source, so a symlink or junction that points elsewhere
// is refused rather than followed. The root itself is never deleted. `roots` is petRoots() by
// default; T3PET_PETDEX_DIR points the first one at a throwaway folder for a test, exactly as
// listPets and Browse read it.
// Returns { ok: true, key, name } or { ok: false, reason }. Never throws.
function removePet(key, roots = petRoots(), { source } = {}) {
  if (typeof key !== 'string' || !PET_KEY.test(key)) return fail('that is not a pet folder name');
  if (key === '.' || key === '..') return fail('that is not a pet folder name');
  if (source !== 'petdex' && source !== 'codex') return fail('that pet has no known source folder');
  const root = rootForSource(roots, source);
  if (!root) return fail(`there is no ${source} pets folder`);
  const dir = path.join(root, key);
  // lstat first, so the name must be a real folder and not a link to one: a junction inside the pets
  // folder that points at another pet would otherwise resolve to a direct child and delete that pet.
  let st;
  try { st = fs.lstatSync(dir); } catch (e) { return fail(`could not find that pet (${e.code || e.message})`); }
  if (st.isSymbolicLink()) return fail('that pet is a link, not a folder');
  if (!st.isDirectory()) return fail('that is not a pet folder');
  let rootReal, dirReal;
  try {
    rootReal = fs.realpathSync(root);
    dirReal = fs.realpathSync(dir);
  } catch (e) {
    return fail(`could not find that pet (${e.code || e.message})`);
  }
  if (!isDirectChild(rootReal, dirReal)) return fail('that pet is not directly inside the pets folder');
  const pet = loadPetFolder(dirReal, { headerOnly: true });
  const name = pet.ok ? pet.name : key;
  try {
    fs.rmSync(dirReal, { recursive: true, force: false });
  } catch (e) {
    return fail(`could not remove the folder (${e.code || e.message})`);
  }
  return { ok: true, key, name };
}

// spec is an absolute folder path, or a pet id / folder name to look for in the install folders.
function resolvePet(spec, roots = petRoots()) {
  if (!spec) return fail('no pet chosen');
  if (path.isAbsolute(spec)) return loadPetFolder(spec);
  if (!PET_KEY.test(spec)) return fail('pet id may only contain letters, digits, dot, dash and underscore');
  for (const root of roots) {
    const dir = path.join(root, spec);
    if (fs.existsSync(path.join(dir, 'pet.json'))) return loadPetFolder(dir);
  }
  return fail(`no pet "${spec}" in ${roots.join(' or ')}`);
}

// Pip, the built-in pet: original work for this repo (MIT), shipped as an ordinary pet folder so it
// goes through the same loading and checks as any other pet. Used when no pet is chosen or the
// chosen one fails.
const DEFAULT_PET_DIR = path.join(__dirname, '..', '..', 'assets', 'pets', 'pip');

function loadDefaultPet() { return loadPetFolder(DEFAULT_PET_DIR); }

module.exports = { PET_KEY, DEFAULT_PET_DIR, petRoots, readImageSize, loadPetFolder, loadDefaultPet, listPets, removePet, resolvePet };
