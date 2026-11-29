// Which display the pet follows (#62): the cursor (today), the active window, or never (it stays
// where it is put until dragged). The window is always sized to one display's work area, so the pet
// and the pill are never split across displays. Pure and shared, so the display choice is tested
// against a fake two-display layout without Electron.
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.T3DisplayFollow = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  // 'cursor' follows the pointer (the behaviour before this setting), 'window' follows the
  // foreground window, 'never' keeps the pet on its display. Cursor is the default: it matches what
  // the app did before, so nothing moves for anyone who never opens this setting.
  const MODES = ['cursor', 'window', 'never'];
  const DEFAULT = 'cursor';

  function read(v) {
    return MODES.includes(v) ? v : DEFAULT;
  }

  // Two rectangles' overlap area in px²; 0 when they do not touch.
  function overlap(a, b) {
    const w = Math.min(a.x + a.width, b.x + b.width) - Math.max(a.x, b.x);
    const h = Math.min(a.y + a.height, b.y + b.height) - Math.max(a.y, b.y);
    return w > 0 && h > 0 ? w * h : 0;
  }

  function centre(r) {
    return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
  }

  // The display for a rectangle (a window, or a point as a zero-size rect): the one it overlaps most.
  // A rect that touches nothing (a window mostly off-screen, or a stale rect) goes to the display
  // whose centre is nearest. displays: [{ id, bounds: {x,y,width,height} }]. Returns the display, or
  // null for an empty list.
  function pickDisplay(displays, rect) {
    if (!Array.isArray(displays) || !displays.length || !rect) return null;
    let best = null, bestArea = 0;
    for (const d of displays) {
      const a = overlap(rect, d.bounds);
      if (a > bestArea) { bestArea = a; best = d; }
    }
    if (best) return best;
    const rc = centre(rect);
    let nearest = displays[0], nd = Infinity;
    for (const d of displays) {
      const c = centre(d.bounds);
      const dist = (c.x - rc.x) ** 2 + (c.y - rc.y) ** 2;
      if (dist < nd) { nd = dist; nearest = d; }
    }
    return nearest;
  }

  // One line from the Windows helper: "left,top,right,bottom" in physical px (right and bottom are
  // exclusive), or "none" when there is no foreground window. Returns { x, y, width, height } or null.
  function parseRect(line) {
    if (typeof line !== 'string') return null;
    const m = /^\s*(-?\d+),(-?\d+),(-?\d+),(-?\d+)\s*$/.exec(line);
    if (!m) return null;
    const l = +m[1], t = +m[2], r = +m[3], b = +m[4];
    if (r <= l || b <= t) return null;
    return { x: l, y: t, width: r - l, height: b - t };
  }

  return { MODES, DEFAULT, read, overlap, centre, pickDisplay, parseRect };
});
