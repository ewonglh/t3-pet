// Carrying the pet across displays (#178): which display a held pet belongs to, and what the
// overlay is told when the window moves. The window is always exactly one display's work area, so a
// drag that crosses a seam has to move the window there; the overlay gets the reason 'carry' and
// keeps the drag going, rather than dropping the pet in from above as 'switch' does.
//
// Pure and shared, so the rule is tested against a fake two-display layout without Electron (as
// display-follow.js is). Kept separate from display-follow.js so that file's tests stay about the
// three Display modes; this one is about the fourth way the window moves, the one a drag causes.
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

  // The reason the overlay is told the window moved. A carried pet keeps its drag going ('carry');
  // otherwise a move to a different display is a fresh drop-in ('switch'), and a same-display re-fit
  // keeps the caller's reason ('resize', 'window', …). A dropped pet never leaves 'carry' behind.
  function reason({ held, changed, fallback } = {}) {
    if (held) return 'carry';
    if (changed) return 'switch';
    return fallback || 'resize';
  }

  // A screen point in a work area's own coordinates (the overlay window's), for the pointer sent
  // with a carried move.
  function rebase(point, workArea) {
    return { x: point.x - workArea.x, y: point.y - workArea.y };
  }

  // Where a move that waited for the overlay ends: a held pet goes to the display the pointer is on
  // now (it may have moved on while the pet was hidden); any other move goes to the display it was
  // sent to, if that display is still there. Null when there is nowhere to go.
  function target({ held, displays, point, wanted } = {}) {
    if (held) return displayForPoint(displays, point);
    if (!wanted || !Array.isArray(displays)) return null;
    return displays.find((x) => x.id === wanted.id) || null;
  }

  return { displayForPoint, reason, rebase, target };
});
