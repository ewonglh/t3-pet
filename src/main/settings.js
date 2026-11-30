// The pet's own settings file in Electron's userData folder (never under ~/.t3). Tolerant on read:
// a missing, corrupt or odd file gives the defaults. Written atomically.
'use strict';
const fs = require('node:fs');
const { PET_KEY } = require('./pets');
const { DEFAULT_KEYS, DEFAULT_TEST_KEYS, withDefaults } = require('../shared/keymap');
const theme = require('../shared/theme');
const displayFollow = require('../shared/display-follow');
const { readIdleDelay, IDLE_DELAY_MIN, IDLE_DELAY_MAX, IDLE_DELAY_STEP, IDLE_DELAY_DEFAULT } = require('../shared/sheet-timing');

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
// gravity: on (default) the pet walks a floor, falls and can be hurt; off it floats (drifts and
//   bobs in 2D, never falls). See src/shared/float.js.
// display: which display the pet follows: 'cursor' (default), 'window' or 'never' (#62). See
//   src/shared/display-follow.js.
// idleDelayMs: how long a stationary animation rests on frame 0 between plays (#118). 0 to 10000
//   in steps of 500; 2500 by default; 0 loops with no pause. See src/shared/sheet-timing.js.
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
  gravity: true,
  display: 'cursor',
  petFps: {},
  idleDelayMs: IDLE_DELAY_DEFAULT,
};
const MAX_BYTES = 16 * 1024;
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

function fpsKeyFor(petKey) {
  return typeof petKey === 'string' && PET_KEY.test(petKey) ? petKey : BUILTIN_FPS_KEY;
}

function readPetFps(v) {
  if (!v || typeof v !== 'object' || Array.isArray(v)) return {};
  const out = {};
  let count = 0;
  for (const [k, n] of Object.entries(v)) {
    if (count >= 200) break;
    if (k === BUILTIN_FPS_KEY || PET_KEY.test(k)) {
      if (Number.isInteger(n)) {
        out[k] = Math.max(FPS_MIN, Math.min(FPS_MAX, n));
        count++;
      }
    }
  }
  return out;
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
      gravity: raw.gravity !== false, // on unless the file says otherwise
      display: displayFollow.read(raw.display),
      petFps: readPetFps(raw.petFps),
      idleDelayMs: readIdleDelay(raw.idleDelayMs),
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
      gravity: settings.gravity !== false,
      display: displayFollow.read(settings.display),
      petFps: readPetFps(settings.petFps),
      idleDelayMs: readIdleDelay(settings.idleDelayMs),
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
  BUILTIN_FPS_KEY, FPS_MIN, FPS_MAX, fpsKeyFor, readPetFps,
  IDLE_DELAY_MIN, IDLE_DELAY_MAX, IDLE_DELAY_STEP, IDLE_DELAY_DEFAULT, readIdleDelay,
  readSettings, writeSettings,
};
