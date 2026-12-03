// Carrying the pet across displays (#178), for the pet-sized window (#189): which display a held
// pet belongs to, and what the overlay is told when its display changes.
//
// The window is now only as big as the pet and its open UI, so it no longer has to be resized to a
// display; Windows moves it across a seam on its own. What the overlay still needs is the display a
// point is on (a held pet follows the pointer's display) and the pointer rebased into the new work
// area, so the pet is placed under it at once.
//
// Pure and shared, so the rule is tested against a fake two-display layout without Electron (as
// display-follow.js is). Kept separate from display-follow.js so that file's tests stay about the
// three Display modes; this one is about the fourth way the display changes, the one a drag causes.
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.T3Carry = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  // The display a point is on: the first display whose bounds contain it. A point on a seam belongs
  // to the display that lists it first, which is how Windows orders displays, so a drag that lands
  // exactly on an edge does not flap between two displays. A point on no display (the cursor just
  // past the outermost edge, or a stale point) goes to the display whose centre is nearest, so the
  // pet is never left on a display that has gone. displays: [{ id, bounds }]. Returns null for none.
  function displayForPoint(displays, point) {
    if (!Array.isArray(displays) || !displays.length || !point) return null;
    for (const d of displays) {
      const b = d.bounds;
      if (point.x >= b.x && point.x < b.x + b.width && point.y >= b.y && point.y < b.y + b.height) return d;
    }
    let nearest = displays[0], nd = Infinity;
    for (const d of displays) {
      const b = d.bounds;
      const dx = b.x + b.width / 2 - point.x, dy = b.y + b.height / 2 - point.y;
      const dist = dx * dx + dy * dy;
      if (dist < nd) { nd = dist; nearest = d; }
    }
    return nearest;
  }

  // The reason the overlay is told its display changed. A carried pet keeps its drag going ('carry');
  // otherwise a move to a different display is a fresh drop-in ('switch'), and a same-display re-fit
  // keeps the caller's reason ('resize', 'window', …). A dropped pet never leaves 'carry' behind.
  function reason({ held, changed, fallback } = {}) {
    if (held) return 'carry';
    if (changed) return 'switch';
    return fallback || 'resize';
  }

  // A screen point in a work area's own coordinates (the overlay's layout coordinates), for the
  // pointer sent with a display change.
  function rebase(point, workArea) {
    return { x: point.x - workArea.x, y: point.y - workArea.y };
  }

  return { displayForPoint, reason, rebase };
});
