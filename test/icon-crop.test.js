'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const { ALPHA_MIN, paintedBox, iconSquare } = require('../src/shared/icon-crop');

// A sheet several frames wide, with one frame painted at the left, as Pip's sheet is. The row is
// wider than a frame, so this is the case that made #110's icon tiny: reading with the frame width
// as the stride finds nothing and must not be what the code does.
function sheet(stride, h, paint) {
  const px = Buffer.alloc(stride * h * 4);
  for (const [x, y] of paint) px[(y * stride + x) * 4 + 3] = 255;
  return px;
}

test('icon-crop: the painted box uses the sheet stride, not the frame width', () => {
  const strand = 40, h = 30;
  // Frame 0 is 10 px wide but its rows are 40 px apart in the sheet; the painted pixels are all in
  // frame 0, so they must be found at their real rows rather than at whole-sheet offsets.
  const px = sheet(strand, h, [[5, 10], [8, 25], [2, 3]]);
  const box = paintedBox(px, strand, 10, h);
  assert.deepEqual(box, { left: 2, top: 3, right: 9, bottom: 26 });
  // The same buffer read with the frame's own width as the stride lands on other pixels: sprite
  // sheets are wide and sparse, so it either misses the pet or picks up a neighbour's edge. This is
  // the class of bug #110 was.
  assert.notDeepEqual(paintedBox(px, 10, 10, h), { left: 2, top: 3, right: 9, bottom: 26 });
});

test('icon-crop: pixels below ALPHA_MIN are not painted', () => {
  const px = Buffer.alloc(10 * 10 * 4);
  px[(2 * 10 + 3) * 4 + 3] = ALPHA_MIN - 1; // just under the cut-off: not painted
  px[(7 * 10 + 8) * 4 + 3] = ALPHA_MIN; // exactly on it: painted
  const box = paintedBox(px, 10, 10, 10);
  assert.deepEqual(box, { left: 8, top: 7, right: 9, bottom: 8 });
  assert.equal(paintedBox(Buffer.alloc(10 * 10 * 4), 10, 10, 10), null);
});

test('icon-crop: the square leaves an even margin, is centred and stays square', () => {
  // A box 100 wide by 130 tall: the square is sized by the taller side and 5% a side.
  const box = { left: 30, top: 20, right: 130, bottom: 150 };
  const sq = iconSquare(box, 192, 208);
  assert.equal(sq.size, Math.ceil(130 / 0.9)); // 145
  // The square is whole pixels, so centred to within half a pixel.
  assert.ok(Math.abs(sq.x + sq.size / 2 - (box.left + box.right) / 2) <= 0.5, 'horizontally centred');
  assert.ok(Math.abs(sq.y + sq.size / 2 - (box.top + box.bottom) / 2) <= 0.5, 'vertically centred');
  // The margin is the same on the two sides it can be: 5% a side when the box is not near an edge.
  const inset = (sq.size - 130) / 2; // the taller side sets the square, so this is the margin
  assert.ok(Math.abs(inset - sq.size * 0.05) <= 1, 'about 5% a side');
});

test('icon-crop: the square never leaves the frame', () => {
  const sq = iconSquare({ left: 0, top: 0, right: 192, bottom: 208 }, 192, 208);
  assert.ok(sq.x >= 0 && sq.y >= 0 && sq.x + sq.size <= 192 && sq.y + sq.size <= 208);
  // A small box in a corner: the square is pushed back inside the frame, so the margin is one-sided
  // there, which is the best a crop without padding can do.
  const corner = iconSquare({ left: 0, top: 0, right: 10, bottom: 10 }, 192, 208);
  assert.equal(corner.x, 0);
  assert.equal(corner.y, 0);
});

test('icon-crop: nothing painted falls back to the whole frame', () => {
  assert.deepEqual(iconSquare(null, 192, 208), { x: 0, y: 0, size: 192 });
});

test('icon-crop: on Pip, the crop fills the icon with a small margin', () => {
  // Pip's first idle frame: painted box 42..150 x 69..198 in the sheet (alpha >= 16).
  const box = { left: 42, top: 69, right: 150, bottom: 198 };
  const sq = iconSquare(box, 192, 208);
  // The painted height (129) fills 129/145 = 89% of the square: about 5.5% margin a side, as asked.
  assert.ok(129 / sq.size > 0.85 && 129 / sq.size < 0.92);
  assert.ok(sq.x >= 0 && sq.y >= 0 && sq.x + sq.size <= 192 && sq.y + sq.size <= 208);
});
