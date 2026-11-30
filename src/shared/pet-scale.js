// The pet's size setting (#142): a multiplier on how big the pet is drawn, 0.5 to 2 in steps of
// 0.25, 1 by default. One rule, shared by the main process (settings.json and the IPC), the overlay
// (pet.js) and the tests, so a hand-edited file or a stray message cannot give a size nobody offers.
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.T3PetScale = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  const PET_SCALE_MIN = 0.5;
  const PET_SCALE_MAX = 2;
  const PET_SCALE_STEP = 0.25;
  const PET_SCALE_DEFAULT = 1;

  // Any value to a valid size: a number is clamped to the range and rounded to the nearest step;
  // anything else (a string, NaN, null, Infinity) gives the default.
  function readPetScale(v) {
    if (typeof v !== 'number' || !Number.isFinite(v)) return PET_SCALE_DEFAULT;
    const clamped = Math.max(PET_SCALE_MIN, Math.min(PET_SCALE_MAX, v));
    return Math.round(clamped / PET_SCALE_STEP) * PET_SCALE_STEP;
  }

  // The size as the whole percentage Settings shows: 1.25 -> 125.
  const petScalePercent = (scale) => Math.round(readPetScale(scale) * 100);

  return { PET_SCALE_MIN, PET_SCALE_MAX, PET_SCALE_STEP, PET_SCALE_DEFAULT, readPetScale, petScalePercent };
});
