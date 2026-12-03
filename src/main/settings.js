// The pet's own settings file in Electron's userData folder (never under ~/.t3). Tolerant on read:
// a missing, corrupt or odd file gives the defaults. Written atomically.
'use strict';
const fs = require('node:fs');
const { PET_KEY } = require('./pets');
const { DEFAULT_KEYS, DEFAULT_TEST_KEYS, withDefaults } = require('../shared/keymap');
const theme = require('../shared/theme');
const displayFollow = require('../shared/display-follow');
const { readIdleDelay, IDLE_DELAY_MIN, IDLE_DELAY_MAX, IDLE_DELAY_STEP, IDLE_DELAY_DEFAULT } = require('../shared/sheet-timing');
const { readPetScale, PET_SCALE_MIN, PET_SCALE_MAX, PET_SCALE_STEP, PET_SCALE_DEFAULT } = require('../shared/pet-scale');
const followUp = require('../shared/follow-up');

// pet: folder name of the chosen pet, or null for Pip, the built-in pet.
// follow: whether the pet follows the cursor. Off until the user turns it on.
// keys: card action -> accelerator (see src/shared/keymap.js); missing actions keep their default.
// testKeys: whether the opt-in shortcuts that force a status are on (T3PET_TEST_KEYS=1 also turns
//   them on for a run), and `test` holds their bindings.
// launchAtLogin: start the pet when the user signs in. Applied through app.setLoginItemSettings.
// pollMs: how often to check T3 for finished runs. One of POLL_CHOICES; 1 s by default.
// gazeRadius: how close (CSS px) the pointer must be for the pet to look at it, for pets with gaze
//   frames. Wired to CFG.gazeRadius in the renderer.
// section: the settings window's last section, so it reopens where it was left. Panes: general,
//   pets, cards, keyboard, service (shown as Connection), about.
// window: the settings window's last inner size in CSS px, or null for the default.
// theme: 'auto' (Match system), 'light' or 'dark'. Applies to the pill, cards, menu and settings
//   window. See src/shared/theme.js.
// gravity: off (default, #140) the pet floats (drifts and bobs in 2D, never falls); on it walks a
//   floor, falls and can be hurt. A file with no gravity key means off. See src/shared/float.js.
// display: which display the pet follows: 'never' (default, #140), 'cursor' or 'window' (#62). A
//   file with no display key means 'never'. See src/shared/display-follow.js.
// idleDelayMs: how long stationary loops rest on frame 0 between plays (#118, #139). 0 to 10000
//   in steps of 500; 2500 by default; 0 loops with no pause. See src/shared/sheet-timing.js.
// petFps: frame rate per pet, keyed by the pet's display name; Pip is ':builtin' (#117, #130).
// petScale: how big the pet is drawn (#142): 0.5 to 2 in steps of 0.25, 1 by default. One size for
//   every pet. See src/shared/pet-scale.js.
// followUp: what Enter does in the live card's follow-up bar (#125): 'queue' (the message waits for
//   the run to end, the default) or 'steer' (it goes into the run now). Ctrl+Enter does the other.
//   Anything else reads as 'queue'. See src/shared/follow-up.js.
// browseView: the Browse tab's view (#163), 'list' (the default) or 'grid'. Remembered, per the
//   owner's decision; anything else reads as 'list'.
// showThought: whether the live card shows the agent's latest thought in place of "Working…"
//   (#195). On by default; a file with no showThought key means on. See src/shared/thought.js.
// browseKind: the Browse tab's kind filter (#163): '' (All kinds, the default), 'character',
//   'creature' or 'object'. Remembered; anything else reads as ''.
const BROWSE_KINDS = ['', 'character', 'creature', 'object'];
function readBrowseKind(v) { return BROWSE_KINDS.includes(v) ? v : ''; }
const SECTIONS = ['general', 'pets', 'cards', 'keyboard', 'service', 'about'];
// Panes this chain removed or renamed, and where an old saved section goes instead (#16). The
// Appearance pane merged into General, and "Live data" is now "Connection" (same id, `service`).
// The first window also saved `service` as `live`; the pane id never changed, so that maps to it.
const SECTION_MOVED = {
  appearance: 'general',
  live: 'service',
};
const POLL_CHOICES = [1000, 5000, 30000]; // owner decision: 1 s, 5 s, 30 s, and nothing else (#20)
const GAZE_MIN = 80;
const GAZE_MAX = 400;
const BUILTIN_FPS_KEY = ':builtin';
const FPS_MIN = 1;
const FPS_MAX = 30;
const DEFAULTS = {
  pet: null,
  follow: false,
  keys: { ...DEFAULT_KEYS },
  testKeys: false,
  test: { ...DEFAULT_TEST_KEYS },
  launchAtLogin: false,
  pollMs: 1000,
  gazeRadius: 220,
  section: 'general',
  window: null,
  theme: 'auto',
  gravity: false,
  display: 'never',
  petFps: {},
  idleDelayMs: IDLE_DELAY_DEFAULT,
  petScale: PET_SCALE_DEFAULT,
  followUp: followUp.DEFAULT,
  browseView: 'list',
  browseKind: '',
  showThought: true,
};
const MAX_BYTES = 64 * 1024; // room for 200 per-pet frame rates with long names (#130)
const MIN_W = 560;
const MIN_H = 420;
const MAX_W = 1600;
const MAX_H = 1400;

// A saved section that names a removed or renamed pane follows to its new one, so an old
// settings.json still opens a valid pane rather than resetting to General.
function readSection(v) {
  if (SECTIONS.includes(v)) return v;
  if (typeof v === 'string' && SECTION_MOVED[v]) return SECTION_MOVED[v];
  return DEFAULTS.section;
}

function readPoll(v) {
  return POLL_CHOICES.includes(v) ? v : DEFAULTS.pollMs;
}

function readGaze(v) {
  if (!Number.isInteger(v)) return DEFAULTS.gazeRadius;
  return Math.max(GAZE_MIN, Math.min(GAZE_MAX, v));
}

// The per-pet frame rate (#117, #130) is saved by the pet's display name (pet.json, as Settings shows
// it), so it survives a folder rename or a reinstall. Pip, the built-in pet, uses ':builtin', which
// an installed pet called "Pip" does not clash with. Two installed pets with the same name share a
// setting. pets.js caps a name at 80 characters, so that is the key cap too: 200 entries of 80
// characters (even 3 bytes each) fit in MAX_BYTES. '__proto__' is refused as a key.
const FPS_KEY_MAX = 80;
const FPS_ENTRIES_MAX = 200;
function validFpsKey(k) {
  return typeof k === 'string' && k.length > 0 && k.length <= FPS_KEY_MAX && k !== '__proto__';
}

// petName: the display name of the pet in use, or null for Pip. Anything else is Pip's key.
function fpsKeyFor(petName) {
  if (typeof petName !== 'string') return BUILTIN_FPS_KEY;
  const k = petName.trim().slice(0, FPS_KEY_MAX);
  return validFpsKey(k) ? k : BUILTIN_FPS_KEY;
}

function readPetFps(v) {
  if (!v || typeof v !== 'object' || Array.isArray(v)) return {};
  const out = {};
  let count = 0;
  for (const [k, n] of Object.entries(v)) {
    if (count >= FPS_ENTRIES_MAX) break;
    if (validFpsKey(k) && Number.isInteger(n)) {
      out[k] = Math.max(FPS_MIN, Math.min(FPS_MAX, n));
      count++;
    }
  }
  return out;
}

// The saved frame rate for a key, or undefined. Own keys only, so a name like "constructor" cannot
// read something off Object.prototype.
function petFpsFor(petFps, key) {
  return petFps && Object.hasOwn(petFps, key) ? petFps[key] : undefined;
}

// Before #130 the keys were folder names. Move a key that is an installed pet's folder name to that
// pet's name. Unknown keys stay (a pet that is not installed now keeps its value). A key that is also
// the name of some installed pet is left alone, since it is probably already a name. When the name
// already has a value, that value wins and the folder key is dropped. Safe to run again: once moved,
// there is nothing left to match. installed: [{ key, name }] as listPets() returns. `exclude` names a
// folder being removed (#164): its key is moved or dropped too, since it is about to go.
// Returns { petFps, changed }.
function migratePetFps(petFps, installed, { exclude } = {}) {
  const out = { ...readPetFps(petFps) };
  const list = Array.isArray(installed) ? installed : [];
  const names = new Set(list.map((p) => fpsKeyFor(p && p.name)));
  let changed = false;
  for (const p of list) {
    if (!p || typeof p.key !== 'string') continue;
    const to = fpsKeyFor(p.name);
    const going = exclude !== undefined && p.key === exclude;
    if (p.key === to || !Object.hasOwn(out, p.key) || names.has(p.key)) continue;
    if (!going && !Object.hasOwn(out, to)) out[to] = out[p.key];
    delete out[p.key];
    changed = true;
  }
  return { petFps: out, changed };
}

// Only an integer inside the allowed range counts; anything else means "use the default size".
function readWindow(v) {
  if (!v || typeof v !== 'object') return null;
  const size = (n, min, max) => (Number.isInteger(n) && n >= min && n <= max ? n : null);
  const width = size(v.width, MIN_W, MAX_W);
  const height = size(v.height, MIN_H, MAX_H);
  return width && height ? { width, height } : null;
}

// One action -> accelerator map, with each action's default where the file has nothing usable.
function readKeys(v, defaults) {
  if (!v || typeof v !== 'object') return { ...defaults };
  return withDefaults(v, defaults);
}

// A saved display mode is kept as it is; a missing or unknown one means the default, 'never' (#140).
// displayFollow.read has its own fallback ('cursor') for values from the menu, so it is not used here.
function readDisplay(v) {
  return displayFollow.MODES.includes(v) ? v : DEFAULTS.display;
}

function readSettings(file) {
  try {
    if (fs.statSync(file).size > MAX_BYTES) return structuredClone(DEFAULTS);
    const raw = JSON.parse(fs.readFileSync(file, 'utf8'));
    if (!raw || typeof raw !== 'object') return structuredClone(DEFAULTS);
    return {
      pet: typeof raw.pet === 'string' && PET_KEY.test(raw.pet) ? raw.pet : null,
      follow: raw.follow === true,
      keys: readKeys(raw.keys, DEFAULT_KEYS),
      testKeys: raw.testKeys === true,
      test: readKeys(raw.test, DEFAULT_TEST_KEYS),
      launchAtLogin: raw.launchAtLogin === true,
      pollMs: readPoll(raw.pollMs),
      gazeRadius: readGaze(raw.gazeRadius),
      section: readSection(raw.section),
      window: readWindow(raw.window),
      theme: theme.read(raw.theme),
      gravity: raw.gravity === true, // off unless the file says otherwise (#140)
      display: readDisplay(raw.display),
      petFps: readPetFps(raw.petFps),
      idleDelayMs: readIdleDelay(raw.idleDelayMs),
      petScale: readPetScale(raw.petScale),
      followUp: followUp.read(raw.followUp),
      browseView: raw.browseView === 'grid' ? 'grid' : 'list',
      browseKind: readBrowseKind(raw.browseKind),
      showThought: raw.showThought !== false, // on unless the file says off (#195)
    };
  } catch {
    return structuredClone(DEFAULTS);
  }
}

// Writes every setting, so pass the whole object. Returns true when saved. A failure is not fatal:
// the choice then lasts for this run only.
function writeSettings(file, settings) {
  try {
    const out = {
      pet: settings.pet || null,
      follow: settings.follow === true,
      keys: readKeys(settings.keys, DEFAULT_KEYS),
      testKeys: settings.testKeys === true,
      test: readKeys(settings.test, DEFAULT_TEST_KEYS),
      launchAtLogin: settings.launchAtLogin === true,
      pollMs: readPoll(settings.pollMs),
      gazeRadius: readGaze(settings.gazeRadius),
      section: readSection(settings.section),
      window: readWindow(settings.window),
      theme: theme.read(settings.theme),
      gravity: settings.gravity === true,
      display: readDisplay(settings.display),
      petFps: readPetFps(settings.petFps),
      idleDelayMs: readIdleDelay(settings.idleDelayMs),
      petScale: readPetScale(settings.petScale),
      followUp: followUp.read(settings.followUp),
      browseView: settings.browseView === 'grid' ? 'grid' : 'list',
      browseKind: readBrowseKind(settings.browseKind),
      showThought: settings.showThought !== false,
    };
    const tmp = `${file}.tmp`;
    fs.writeFileSync(tmp, JSON.stringify(out, null, 2));
    fs.renameSync(tmp, file);
    return true;
  } catch {
    return false;
  }
}

module.exports = {
  DEFAULTS, SECTIONS, SECTION_MOVED, POLL_CHOICES, GAZE_MIN, GAZE_MAX, MIN_W, MIN_H, MAX_W, MAX_H,
  BUILTIN_FPS_KEY, FPS_MIN, FPS_MAX, fpsKeyFor, readPetFps, petFpsFor, migratePetFps,
  IDLE_DELAY_MIN, IDLE_DELAY_MAX, IDLE_DELAY_STEP, IDLE_DELAY_DEFAULT, readIdleDelay,
  PET_SCALE_MIN, PET_SCALE_MAX, PET_SCALE_STEP, PET_SCALE_DEFAULT, readPetScale,
  FOLLOW_UP_CHOICES: followUp.CHOICES, readFollowUp: followUp.read,
  BROWSE_KINDS, readBrowseKind,
  readSettings, writeSettings,
};
