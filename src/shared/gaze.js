// Gaze frames: an optional t3-pet extension, not part of the Petdex format. A pet may name a second
// image in pet.json (`gazePath`) holding nine still frames that differ from idle only in where the
// head and eyes point. Nine frames in a 3x3 grid of 192x208 px (576x624 px in all), read row by
// row: up-left, up, up-right, left, centre, right, down-left, down, down-right. A pet with no
// gazePath is a plain Petdex pet and is drawn exactly as before. Other apps ignore the field.
// A Petdex v2 sheet (11 rows) needs no gazePath: its rows 9 and 10 hold 16 look directions, used
// as the gaze when there is no gazePath (the RING_* names below; order in docs/pets.md).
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

  // The v2 look directions. Frame i (0 to 15) of rows 9 and 10 (8 frames per row, row 9 first)
  // faces i * 22.5 degrees clockwise from up, as seen on screen: 0 up, 4 right, 8 down, 12 left.
  // Found by comparing several v2 pets (docs/pets.md); not stated in any Petdex documentation.
  const RING_STEPS = 16;
  const RING_FIRST_ROW = 9;
  const RING_COLS = 8;
  const RING_STEP_DEG = 360 / RING_STEPS;
  // The frame to show when the cursor is too close to give a direction: the pet's idle frame
  // (row 0, column 0), not one of the 16. Drawn by the sheet.
  const RING_CENTRE = RING_STEPS;

  // The direction frame i faces, as an angle in degrees clockwise from +x (up is -90), like FRAMES,
  // in the range -180 (exclusive) to 180.
  function ringDegrees(i) {
    const d = -90 + i * RING_STEP_DEG;
    return d > 180 ? d - 360 : d;
  }

  // Row and column of direction frame i on the sheet.
  function ringCell(i) { return { row: RING_FIRST_ROW + Math.floor(i / RING_COLS), col: i % RING_COLS }; }

  // Direction frame (0 to 15) nearest to an angle in radians (Math.atan2(dy, dx)).
  function ringFrameForAngle(rad) {
    const fromUp = (((rad * 180) / Math.PI + 90) % 360 + 360) % 360; // degrees clockwise from up
    return Math.round(fromUp / RING_STEP_DEG) % RING_STEPS;
  }

  // Which look frame for a cursor at (cx, cy) relative to the sprite centre (sx, sy): one of the
  // 16 directions (0 to 15), or RING_CENTRE when the cursor is within `near` of the centre.
  function ringFrameForCursor(sx, sy, cx, cy, near = 0) {
    const dx = cx - sx, dy = cy - sy;
    if (dx * dx + dy * dy <= near * near) return RING_CENTRE;
    return ringFrameForAngle(Math.atan2(dy, dx));
  }

  return {
    COLS, ROWS, FRAME_W, FRAME_H, SHEET_W, SHEET_H, FRAMES, NAMES, CENTRE, isGazeSheet, frameForAngle, angleGap, frameForCursor,
    RING_STEPS, RING_FIRST_ROW, RING_COLS, RING_CENTRE, ringDegrees, ringCell, ringFrameForAngle, ringFrameForCursor,
  };
});
