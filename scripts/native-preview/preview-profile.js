// Path and marker rules for a native preview profile (#217).
//
// A preview profile is a throwaway folder the native build is pointed at with T3PET_PREVIEW_ROOT,
// so it never reads the owner's T3 database, credentials or installed pets. The folder carries a
// marker file (`preview-profile.json`) that says what it is; everything the launcher and the
// fixture generator write lives under it. These rules are shared by both, and are the only place
// that decides what counts as a preview root, so a path that escapes the root is refused before
// any write.
//
// Root shape: a direct child of the temporary folder, named `t3pet-native-preview-<guid>`, and
// never itself a symlink or junction (a reparse point could redirect writes elsewhere).
'use strict';
const crypto = require('node:crypto');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const PURPOSE = 't3-pet-native-preview';
const MARKER_NAME = 'preview-profile.json';
const ROOT_PREFIX = 't3pet-native-preview-';
// A fresh GUID leaf, as the launcher creates it.
const ROOT_PATTERN = /^t3pet-native-preview-[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

const LOWER = process.platform === 'win32';
const fold = (value) => (LOWER ? value.toLowerCase() : value);
const trimEnd = (value) => value.replace(/[\\/]+$/, '');

// A GUID is random per run; the launcher and the tests both use this, so the name rule is one place.
function newGuid() {
  return crypto.randomUUID();
}

function previewRootName(guid) {
  return `${ROOT_PREFIX}${guid}`;
}

function isPreviewRootName(name) {
  return typeof name === 'string' && ROOT_PATTERN.test(name);
}

// The marker's exact contents, written at prepare time.
function markerText() {
  return JSON.stringify({ version: 1, purpose: PURPOSE });
}

// Every path inside a profile, so nothing is spelled out twice.
function previewPaths(root) {
  const home = path.join(root, 'home');
  const userdata = path.join(home, '.t3', 'userdata');
  const appData = path.join(root, 'appdata');
  const appDir = path.join(appData, 't3-pet');
  return {
    root,
    marker: path.join(root, MARKER_NAME),
    home,
    userdata,
    db: path.join(userdata, 'statev2.sqlite'),
    environmentId: path.join(userdata, 'environment-id'),
    appdata: appData,
    appDir,
    settings: path.join(appDir, 'settings.json'),
    cards: path.join(appDir, 'cards.json'),
    localAppData: path.join(root, 'localappdata'),
    pets: path.join(root, 'pets'),
    codexPets: path.join(home, '.codex', 'pets'),
    temp: path.join(root, 'temp'),
    app: path.join(root, 'app'),
    exe: path.join(root, 'app', 't3pet-app.exe'),
  };
}

// True when `target` exists and is a symlink or junction (Node reports NTFS junctions as links).
function isReparsePoint(target) {
  try {
    return fs.lstatSync(target).isSymbolicLink();
  } catch {
    return false;
  }
}

// The marker's contents, or `null` when the file is missing, unreadable or not ours.
function readMarker(root) {
  const file = path.join(root, MARKER_NAME);
  let text;
  try {
    const stat = fs.statSync(file);
    if (!stat.isFile() || stat.size > 4096) return null;
    text = fs.readFileSync(file, 'utf8');
  } catch {
    return null;
  }
  let raw;
  try {
    raw = JSON.parse(text);
  } catch {
    return null;
  }
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  if (raw.version !== 1 || raw.purpose !== PURPOSE) return null;
  return { version: raw.version, purpose: raw.purpose };
}

/**
 * Checks that `root` is a well-formed preview root. Returns `{ ok: true, root }` with the absolute
 * path, or `{ ok: false, reason }`. With `mustExist` the folder and its marker must both be there;
 * without it, a missing folder is fine and an existing one must still not be a reparse point.
 */
function validatePreviewRoot(root, { tempDir = os.tmpdir(), mustExist = true } = {}) {
  if (typeof root !== 'string' || root.trim() === '') {
    return { ok: false, reason: 'a preview root path is required' };
  }
  if (!path.isAbsolute(root)) {
    return { ok: false, reason: `the preview root must be an absolute path, not ${root}` };
  }
  const full = path.resolve(root);
  const temp = trimEnd(path.resolve(tempDir));
  const parent = trimEnd(path.dirname(full));
  if (fold(parent) !== fold(temp)) {
    return {
      ok: false,
      reason: `the preview root must be a direct child of the temporary folder (${temp}), not ${full}`,
    };
  }
  if (!isPreviewRootName(path.basename(full))) {
    return {
      ok: false,
      reason: `the preview root folder must be named ${ROOT_PREFIX}<guid>, not ${path.basename(full)}`,
    };
  }
  let stat = null;
  try {
    stat = fs.lstatSync(full);
  } catch {
    stat = null;
  }
  if (stat) {
    if (stat.isSymbolicLink()) {
      return { ok: false, reason: `the preview root ${full} is a symlink or junction; refusing it` };
    }
    if (!stat.isDirectory()) {
      return { ok: false, reason: `the preview root ${full} is not a folder` };
    }
  }
  if (mustExist) {
    if (!stat) {
      return { ok: false, reason: `the preview profile ${full} does not exist` };
    }
    if (!readMarker(full)) {
      return {
        ok: false,
        reason: `${full} is not a marked preview profile (no valid ${MARKER_NAME}); refusing to write`,
      };
    }
  }
  return { ok: true, root: full };
}

/**
 * Checks that `target` is inside `root`, and that no existing component between them is a symlink
 * or junction, so a write cannot be redirected out of the profile. Returns the absolute path or
 * throws.
 */
function assertInsideRoot(root, target) {
  const fullRoot = trimEnd(path.resolve(root));
  const full = path.resolve(target);
  const prefix = fold(fullRoot) + path.sep;
  if (fold(full) !== fold(fullRoot) && !fold(full).startsWith(prefix)) {
    throw new Error(`refusing to write ${full}: it is outside the preview root ${fullRoot}`);
  }
  const relative = path.relative(fullRoot, full);
  if (relative) {
    let current = fullRoot;
    for (const part of relative.split(path.sep).filter(Boolean)) {
      current = path.join(current, part);
      if (isReparsePoint(current)) {
        throw new Error(`refusing to write ${full}: ${current} is a symlink or junction`);
      }
    }
  }
  return full;
}

module.exports = {
  MARKER_NAME,
  PURPOSE,
  ROOT_PREFIX,
  ROOT_PATTERN,
  assertInsideRoot,
  isPreviewRootName,
  isReparsePoint,
  markerText,
  newGuid,
  previewPaths,
  previewRootName,
  readMarker,
  validatePreviewRoot,
};
