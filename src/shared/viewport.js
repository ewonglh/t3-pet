// The overlay window as a viewport onto one display's work area (#189). The renderer keeps every
// position in work-area coordinates, as it always did, and reports the box around whatever is
// visible each frame: the pet and its shadow, the status dot, the pill, an open card stack, the
// right-click menu and the reply bar. This module turns those rectangles into the window's
// rectangle: in work-area coordinates for the overlay's own transform, and in screen DIP for
// win.setBounds.
//
// Pure and shared, so the maths is tested without Electron (test/viewport.test.js), as
// display-follow.js and carry.js are. Rectangles are { x, y, width, height } in DIP.
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.T3Viewport = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  const PAD = 8; // DIP of slack around the content, so a corner badge (-7 px) is never cut off

  // The smallest rectangle containing every rectangle in `rects`, in work-area coordinates. An
  // empty rectangle (a pet with no sheet loaded yet measures 0x0) is ignored, so it cannot hold the
  // union at a point. Returns null when nothing gives the union a size.
  function union(rects) {
    if (!Array.isArray(rects)) return null;
    let l = Infinity, t = Infinity, r = -Infinity, b = -Infinity;
    let any = false;
    for (const q of rects) {
      if (!q) continue;
      const x = Number(q.x), y = Number(q.y), w = Number(q.width), h = Number(q.height);
      if (!Number.isFinite(x) || !Number.isFinite(y) || !Number.isFinite(w) || !Number.isFinite(h)) continue;
      if (w <= 0 && h <= 0) continue;
      any = true;
      l = Math.min(l, x); t = Math.min(t, y);
      r = Math.max(r, x + w); b = Math.max(b, y + h);
    }
    return any ? { x: l, y: t, width: r - l, height: b - t } : null;
  }

  // The rectangle grown by `n` DIP on every side.
  function pad(rect, n = PAD) {
    if (!rect) return null;
    return { x: rect.x - n, y: rect.y - n, width: rect.width + 2 * n, height: rect.height + 2 * n };
  }

  // The rectangle moved inside the work area, at least 1 by 1. A box wider (or taller) than the
  // work area loses its far edge: the window can never be larger than one display at that scale.
  function clamp(rect, area) {
    if (!rect || !area) return null;
    const left = area.x, top = area.y;
    const right = area.x + area.width, bottom = area.y + area.height;
    const x0 = Math.max(left, Math.min(rect.x, right - 1));
    const y0 = Math.max(top, Math.min(rect.y, bottom - 1));
    const x1 = Math.min(right, Math.max(rect.x + rect.width, x0 + 1));
    const y1 = Math.min(bottom, Math.max(rect.y + rect.height, y0 + 1));
    return { x: x0, y: y0, width: x1 - x0, height: y1 - y0 };
  }

  // Whole DIP: the near edges floored and the size rounded up plus one, so the box always holds the
  // content and keeps the same size while the content moves by fractions of a DIP. Rounding each
  // edge on its own made the width flap by 1 as the pet walked, which resized the window every other
  // frame. An integer transform never blurs the pet.
  function round(rect) {
    if (!rect) return null;
    const x = Math.floor(rect.x), y = Math.floor(rect.y);
    return { x, y, width: Math.max(1, Math.ceil(rect.width) + 1), height: Math.max(1, Math.ceil(rect.height) + 1) };
  }

  // The window's box for this frame: the union of what is visible, padded, kept inside the work
  // area and rounded. Work-area coordinates. Null when nothing is visible, or before the first
  // display message has given the work area.
  function box(rects, area, padding = PAD) {
    if (!area || !(area.width > 0) || !(area.height > 0)) return null;
    const u = union(rects);
    if (!u) return null;
    // Rounded before it is clamped, so the size is steady in open space and the edges of an
    // integer work area stay whole at the screen's edges.
    return clamp(round(pad(u, padding)), area);
  }

  // The box in screen DIP, which is what win.setBounds takes: the work area's screen origin plus
  // the box's work-area position. Both are DIP, so no scale factor enters.
  function toScreen(rect, area) {
    if (!rect || !area) return null;
    return { x: area.x + rect.x, y: area.y + rect.y, width: rect.width, height: rect.height };
  }

  // Whether the window got the rectangle it was asked for. A size 1 DIP off at a fractional scale
  // (125% rounds the window's edges to whole pixels) is Windows rounding, not a wrong size, and
  // retrying cannot fix it, so it counts as applied (#189).
  function matches(want, got) {
    return !!want && !!got
      && got.x === want.x && got.y === want.y
      && Math.abs(got.width - want.width) <= 1 && Math.abs(got.height - want.height) <= 1;
  }

  return { PAD, union, pad, clamp, round, box, toScreen, matches };
});
