// Floating mode (#37): with gravity off, the pet drifts and bobs in two dimensions instead of
// walking a floor. The motion is a pure function of time and a seed, so a pet of any kind (Pip or a
// Petdex pet) floats the same way, and no physics state has to change. The controller uses these
// helpers for the target position and for whether the pet is moving; the rest of the pet code
// (gaze, sleeping, dragging, animations) is unchanged, and the same sheet rows are used as with
// gravity on.
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.T3Float = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  // Drift is slow: a few seconds per breath, about a minute to cross the window sideways.
  const BOB_MS = 3200;
  const DRIFT_MS = 24000;
  const MARGIN = 28; // CSS px at 3x: keep the pet off the window edges

  const clamp = (v, a, b) => Math.max(a, Math.min(b, v));
  const TAU = Math.PI * 2;

  // A point in the middle band of the window, moving two-dimensionally in slow loops. `seed` shifts
  // the phase per pet so two floats do not line up; `w` and `h` are the window's CSS px. The
  // vertical range leaves room for the pet sprite, so the feet stay on screen and never touch the
  // floor: gravity off means it never lands, so it never falls or gets hurt.
  function point(now, seed, w, h) {
    const t = now / 1000;
    const sx = Math.sin(t * (TAU * 1000 / DRIFT_MS) + seed) * 0.5
      + Math.sin(t * (TAU * 1000 / (DRIFT_MS * 0.61)) + seed * 2.3) * 0.5;
    const sy = Math.sin(t * (TAU * 1000 / (DRIFT_MS * 0.83)) + seed * 1.7) * 0.5
      + Math.sin(t * (TAU * 1000 / (DRIFT_MS * 0.37)) + seed * 3.1) * 0.5;
    const bandTop = h * 0.22;
    const bandBottom = h - MARGIN;
    return {
      x: clamp(w / 2 + sx * (w / 2 - MARGIN), MARGIN, w - MARGIN),
      alt: clamp(bandTop + ((sy + 1) / 2) * Math.max(0, bandBottom - bandTop), 0, Math.max(0, bandBottom)),
    };
  }

  // The bob: a small vertical offset (art px) that makes a still float feel like hovering.
  function bob(now, seed) {
    return Math.sin((now / BOB_MS) * TAU + seed) * 1.6;
  }

  return { BOB_MS, DRIFT_MS, MARGIN, point, bob };
});
