// Where to crop an icon out of a pixel-art frame (#110): the square around the painted pixels, with
// a small, even transparent margin, so the character fills the icon instead of floating in empty
// space. Shared by the build step that writes build/icon.ico (scripts/make-ico.mjs) and the tray
// icon (src/main/icon.js), so the two can never drift apart. Pure: the caller passes the pixels.
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.T3IconCrop = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  // A sheet row is wider than one frame, so the pixels are indexed with `stride` (the image width in
  // pixels) rather than the frame width. A texture read with the wrong stride finds nothing painted
  // and falls back to the whole frame, which is exactly the bug #110 fixed.
  const ALPHA_MIN = 16; // a pixel this transparent or fainter is not painted
  const MARGIN = 0.05; // of the icon's width, on every side: 5% keeps a little air, 90% is Pip

  const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));

  // The box around the painted pixels of the frame at the image's top-left. Returns null when
  // nothing in it is painted. right and bottom are exclusive, so width = right - left.
  function paintedBox(rgba, stride, w, h, alphaMin = ALPHA_MIN) {
    let left = w, right = 0, top = h, bottom = 0;
    for (let y = 0; y < h; y++) {
      for (let x = 0; x < w; x++) {
        if (rgba[(y * stride + x) * 4 + 3] < alphaMin) continue;
        if (x < left) left = x;
        if (x + 1 > right) right = x + 1;
        if (y < top) top = y;
        if (y + 1 > bottom) bottom = y + 1;
      }
    }
    return right > left && bottom > top ? { left, top, right, bottom } : null;
  }

  // The square to crop: centred on the painted box, big enough that the box leaves `margin` of the
  // square's width on every side, and never larger than the frame (a frame cannot be padded here).
  function iconSquare(box, w, h, { margin = MARGIN } = {}) {
    if (!box) return { x: 0, y: 0, size: Math.min(w, h) };
    const bw = box.right - box.left, bh = box.bottom - box.top;
    const size = Math.min(Math.max(Math.ceil(Math.max(bw, bh) / (1 - 2 * margin)), 1), w, h);
    const cx = (box.left + box.right) / 2, cy = (box.top + box.bottom) / 2;
    return { x: clamp(Math.round(cx - size / 2), 0, w - size), y: clamp(Math.round(cy - size / 2), 0, h - size), size };
  }

  return { ALPHA_MIN, MARGIN, paintedBox, iconSquare };
});
