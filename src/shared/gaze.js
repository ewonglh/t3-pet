// Gaze frames: an optional t3-pet extension, not part of the Petdex format. A pet may name a second
// image in pet.json (`gazePath`) holding nine still frames that differ from idle only in where the
// head and eyes point. Nine frames in a 3x3 grid of 192x208 px (576x624 px in all), read row by
// row: up-left, up, up-right, left, centre, right, down-left, down, down-right. A pet with no
// gazePath is a plain Petdex pet and is drawn exactly as before. Other apps ignore the field.
// Pure, shared by the main process (validation), the renderer (frame choice) and tests.
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.T3Gaze = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  const COLS = 3;
  const ROWS = 3;
  const FRAME_W = 192;
  const FRAME_H = 208;
  const SHEET_W = FRAME_W * COLS;
  const SHEET_H = FRAME_H * ROWS;

  // Frame order, and the direction each one faces as an angle in degrees clockwise from +x
  // (screen coordinates: x right, y down, so up is -90). centre faces nowhere; it is the frame
  // shown when the cursor is too close to the sprite to give a direction.
  const FRAMES = [
    { name: 'up-left', deg: -135 },
    { name: 'up', deg: -90 },
    { name: 'up-right', deg: -45 },
    { name: 'left', deg: 180 },
    { name: 'centre', deg: null },
    { name: 'right', deg: 0 },
    { name: 'down-left', deg: 135 },
    { name: 'down', deg: 90 },
    { name: 'down-right', deg: 45 },
  ];
  const NAMES = FRAMES.map((f) => f.name);
  const CENTRE = NAMES.indexOf('centre');

  // True when an image of this pixel size can be a gaze sheet.
  function isGazeSheet(width, height) { return width === SHEET_W && height === SHEET_H; }

  // Frame index for an angle in radians (Math.atan2(dy, dx)): the nearest of the eight directions.
  // Only the eight directions are ever returned; the centre frame is chosen by the caller.
  function frameForAngle(rad) {
    let best = -1, bestGap = Infinity;
    for (let i = 0; i < FRAMES.length; i++) {
      if (i === CENTRE) continue;
      const gap = Math.abs(angleGap(rad, (FRAMES[i].deg * Math.PI) / 180));
      if (gap < bestGap) { bestGap = gap; best = i; }
    }
    return best;
  }

  // Smallest difference between two angles, in radians, always in [0, PI].
  function angleGap(a, b) {
    let d = (a - b) % (Math.PI * 2);
    if (d > Math.PI) d -= Math.PI * 2;
    if (d < -Math.PI) d += Math.PI * 2;
    return Math.abs(d);
  }

  // Which gaze frame to show for a cursor at (cx, cy) relative to the sprite centre (sx, sy), in
  // the same units. Returns the centre frame when the cursor is within `near` of the centre (too
  // close to give a direction) or is exactly on it, else the nearest of the eight directions.
  function frameForCursor(sx, sy, cx, cy, near = 0) {
    const dx = cx - sx, dy = cy - sy;
    if (dx * dx + dy * dy <= near * near) return CENTRE;
    return frameForAngle(Math.atan2(dy, dx));
  }

  return { COLS, ROWS, FRAME_W, FRAME_H, SHEET_W, SHEET_H, FRAMES, NAMES, CENTRE, isGazeSheet, frameForAngle, angleGap, frameForCursor };
});
