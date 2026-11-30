// Playback timing for Petdex/Codex sheet pets. The contract does not say how fast to play a row,
// so a pet may add an optional `fps` to pet.json (a t3-pet extension; other apps ignore it):
//   "fps": 12                         every row at 12 frames per second
//   "fps": { "running": 12, "idle": 6 }   named rows; the rest use the default
// How long a one-shot animation lasts is never configured: it is the length of the pet's own row.
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.T3SheetTiming = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  const DEFAULT_FPS = 8;
  const MIN_FPS = 1;
  const MAX_FPS = 60;
  const FPS_SETTING_MIN = 1;
  const FPS_SETTING_MAX = 30;

  const valid = (n) => typeof n === 'number' && Number.isFinite(n) && n >= MIN_FPS && n <= MAX_FPS;

  // override: user-configured frames per second for all rows of a pet. When valid, overrides baseFps.
  function overrideFps(baseFps, rows, override) {
    if (Number.isInteger(override) && override >= FPS_SETTING_MIN && override <= FPS_SETTING_MAX) {
      return new Array(rows).fill(override);
    }
    return Array.isArray(baseFps) ? [...baseFps] : new Array(rows).fill(DEFAULT_FPS);
  }

  // raw: the `fps` value from pet.json (any type). rowNames: row names in sheet order.
  // Returns { fps, warnings } where fps has one number per row of the sheet (rowCount long).
  function rowFps(raw, rowNames, rowCount = rowNames.length) {
    const out = new Array(rowCount).fill(DEFAULT_FPS);
    const warnings = [];
    if (raw === undefined || raw === null) return { fps: out, warnings };
    if (typeof raw === 'number') {
      if (valid(raw)) out.fill(raw);
      else warnings.push(`fps ${raw} is outside ${MIN_FPS} to ${MAX_FPS}; using ${DEFAULT_FPS}`);
      return { fps: out, warnings };
    }
    if (typeof raw === 'object' && !Array.isArray(raw)) {
      for (const [name, v] of Object.entries(raw)) {
        const i = rowNames.indexOf(name);
        if (i < 0 || i >= rowCount) warnings.push(`fps names an unknown row "${name}"`);
        else if (valid(v)) out[i] = v;
        else warnings.push(`fps for "${name}" is not a number from ${MIN_FPS} to ${MAX_FPS}; using ${DEFAULT_FPS}`);
      }
      return { fps: out, warnings };
    }
    warnings.push(`fps must be a number or an object of row name to number; using ${DEFAULT_FPS}`);
    return { fps: out, warnings };
  }

  // Seconds to play every frame of a row once.
  function oneShotSeconds(frames, fps) {
    return Math.max(1, frames) / (valid(fps) ? fps : DEFAULT_FPS);
  }

  // Animation pause (#118, #139): how long stationary loops (idle, sleep, working, waiting, error) rest on frame 0 between plays of their row.
  // 0 means no pause, so the row loops as before.
  const IDLE_DELAY_MIN = 0;
  const IDLE_DELAY_MAX = 10000;
  const IDLE_DELAY_STEP = 500;
  const IDLE_DELAY_DEFAULT = 2500;

  // Any value to a valid idle pause in ms: a multiple of the step from min to max. A number is
  // clamped and rounded to the nearest step; anything else (string, NaN, null) gives the default.
  function readIdleDelay(v) {
    if (typeof v !== 'number' || !Number.isFinite(v)) return IDLE_DELAY_DEFAULT;
    const clamped = Math.max(IDLE_DELAY_MIN, Math.min(IDLE_DELAY_MAX, v));
    return Math.round(clamped / IDLE_DELAY_STEP) * IDLE_DELAY_STEP;
  }

  // Where a stationary-loop animation is, t seconds into its clock. It plays frames 0 to frames-1 once at
  // fps, then rests on frame 0 for delayMs, then repeats. Returns { col, resting, waitMs }: the
  // column to draw, whether it is in the pause, and ms until the next frame change. With no delay
  // it is the plain loop and never rests.
  function idleCycle(t, frames, fps, delayMs) {
    const n = Math.max(1, Math.floor(frames) || 1);
    const rate = valid(fps) ? fps : DEFAULT_FPS;
    const delay = Math.max(0, Number.isFinite(delayMs) ? delayMs : 0) / 1000;
    const play = n / rate;
    const clock = Math.max(0, Number.isFinite(t) ? t : 0);
    const at = clock % (play + delay); // with no delay this is just the loop
    if (at < play) {
      const col = Math.min(n - 1, Math.floor(at * rate));
      return { col, resting: false, waitMs: ((col + 1) / rate - at) * 1000 };
    }
    return { col: 0, resting: true, waitMs: (play + delay - at) * 1000 };
  }

  return {
    DEFAULT_FPS, MIN_FPS, MAX_FPS, FPS_SETTING_MIN, FPS_SETTING_MAX,
    IDLE_DELAY_MIN, IDLE_DELAY_MAX, IDLE_DELAY_STEP, IDLE_DELAY_DEFAULT,
    rowFps, oneShotSeconds, overrideFps, readIdleDelay, idleCycle,
  };
});
