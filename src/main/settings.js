// The pet's own settings file in Electron's userData folder (never under ~/.t3). Tolerant on read:
// a missing, corrupt or odd file gives the defaults. Written atomically.
'use strict';
const fs = require('node:fs');
const { PET_KEY } = require('./pets');

// pet: folder name of the chosen pet, or null for Pip, the built-in pet.
// follow: whether the pet follows the cursor. Off until the user turns it on.
const DEFAULTS = { pet: null, follow: false };
const MAX_BYTES = 16 * 1024;

function readSettings(file) {
  try {
    if (fs.statSync(file).size > MAX_BYTES) return { ...DEFAULTS };
    const raw = JSON.parse(fs.readFileSync(file, 'utf8'));
    const pet = raw && typeof raw.pet === 'string' && PET_KEY.test(raw.pet) ? raw.pet : null;
    const follow = !!raw && raw.follow === true;
    return { pet, follow };
  } catch {
    return { ...DEFAULTS };
  }
}

// Writes every setting, so pass the whole object. Returns true when saved. A failure is not fatal:
// the choice then lasts for this run only.
function writeSettings(file, settings) {
  try {
    const tmp = `${file}.tmp`;
    fs.writeFileSync(tmp, JSON.stringify({ pet: settings.pet || null, follow: settings.follow === true }, null, 2));
    fs.renameSync(tmp, file);
    return true;
  } catch {
    return false;
  }
}

module.exports = { DEFAULTS, readSettings, writeSettings };
