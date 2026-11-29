// The pet's own settings file in Electron's userData folder (never under ~/.t3). Tolerant on read:
// a missing, corrupt or odd file gives the defaults. Written atomically.
'use strict';
const fs = require('node:fs');
const { PET_KEY } = require('./pets');

// pet: folder name of the chosen pet, or null for Pip, the built-in pet.
// follow: whether the pet follows the cursor. Off until the user turns it on.
// section: the settings window's last section, so it reopens where it was left.
// window: the settings window's last inner size in CSS px, or null for the default.
const SECTIONS = ['general', 'pets', 'cards', 'keyboard', 'appearance', 'about'];
const DEFAULTS = { pet: null, follow: false, section: 'general', window: null };
const MAX_BYTES = 16 * 1024;
const MIN_W = 560;
const MIN_H = 420;
const MAX_W = 1600;
const MAX_H = 1400;

function readSection(v) {
  return SECTIONS.includes(v) ? v : DEFAULTS.section;
}

// Only an integer inside the allowed range counts; anything else means "use the default size".
function readWindow(v) {
  if (!v || typeof v !== 'object') return null;
  const size = (n, min, max) => (Number.isInteger(n) && n >= min && n <= max ? n : null);
  const width = size(v.width, MIN_W, MAX_W);
  const height = size(v.height, MIN_H, MAX_H);
  return width && height ? { width, height } : null;
}

function readSettings(file) {
  try {
    if (fs.statSync(file).size > MAX_BYTES) return { ...DEFAULTS };
    const raw = JSON.parse(fs.readFileSync(file, 'utf8'));
    if (!raw || typeof raw !== 'object') return { ...DEFAULTS };
    return {
      pet: typeof raw.pet === 'string' && PET_KEY.test(raw.pet) ? raw.pet : null,
      follow: raw.follow === true,
      section: readSection(raw.section),
      window: readWindow(raw.window),
    };
  } catch {
    return { ...DEFAULTS };
  }
}

// Writes every setting, so pass the whole object. Returns true when saved. A failure is not fatal:
// the choice then lasts for this run only.
function writeSettings(file, settings) {
  try {
    const out = {
      pet: settings.pet || null,
      follow: settings.follow === true,
      section: readSection(settings.section),
      window: readWindow(settings.window),
    };
    const tmp = `${file}.tmp`;
    fs.writeFileSync(tmp, JSON.stringify(out, null, 2));
    fs.renameSync(tmp, file);
    return true;
  } catch {
    return false;
  }
}

module.exports = { DEFAULTS, SECTIONS, MIN_W, MIN_H, MAX_W, MAX_H, readSettings, writeSettings };
