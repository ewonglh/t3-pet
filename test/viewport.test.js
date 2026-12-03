'use strict';
// The pet-sized window as a viewport onto the work area (#189). Pure maths, so the union, padding,
// clamping and rounding are checked here without Electron. The owner's two-monitor layout is used
// for the screen-DIP cases: a 2048x1152 work area at 125% above a 1920x1080 one at 100%.
const test = require('node:test');
const assert = require('node:assert/strict');
const V = require('../src/shared/viewport');

const TOP = { x: 0, y: 0, width: 2048, height: 1152 }; // 125%
const BOTTOM = { x: 666, y: 1152, width: 1920, height: 1080 }; // 100%

// The pet's painted box in the top work area: a 192x208 frame with feet just above the bottom.
const PET = { x: 1000, y: 900, width: 120, height: 200 };

test('8 DIP of padding around the content', () => {
  assert.equal(V.PAD, 8);
});

test('union: one rectangle is itself', () => {
  assert.deepEqual(V.union([PET]), PET);
});

test('union: two rectangles give the smallest box round both', () => {
  const pill = { x: 960, y: 870, width: 90, height: 30 };
  assert.deepEqual(V.union([PET, pill]), { x: 960, y: 870, width: 160, height: 230 });
});

test('union: an empty rectangle cannot hold the box at a point', () => {
  const nothing = { x: 5, y: 5, width: 0, height: 0 };
  assert.deepEqual(V.union([nothing, PET]), PET);
});

test('union: nothing visible, or nonsense, gives null', () => {
  assert.equal(V.union([]), null);
  assert.equal(V.union(null), null);
  assert.equal(V.union([null, { x: NaN, y: 0, width: 1, height: 1 }]), null);
});

test('pad grows every side by the given amount', () => {
  assert.deepEqual(V.pad({ x: 10, y: 20, width: 100, height: 50 }, 8), { x: 2, y: 12, width: 116, height: 66 });
});

test('clamp keeps a box inside its work area', () => {
  const inside = { x: 100, y: 100, width: 50, height: 50 };
  assert.deepEqual(V.clamp(inside, TOP), inside);
  const left = V.clamp({ x: -20, y: 10, width: 40, height: 40 }, TOP);
  assert.deepEqual(left, { x: 0, y: 10, width: 20, height: 40 });
  const past = V.clamp({ x: 2040, y: 1140, width: 40, height: 40 }, TOP);
  assert.deepEqual(past, { x: 2040, y: 1140, width: 8, height: 12 });
});

test('clamp never returns an empty box', () => {
  const c = V.clamp({ x: 5000, y: 5000, width: 10, height: 10 }, TOP);
  assert.ok(c.width >= 1 && c.height >= 1);
  assert.ok(c.x + c.width <= TOP.width && c.y + c.height <= TOP.height);
});

test('clamp keeps a box larger than the work area to the work area', () => {
  assert.deepEqual(V.clamp({ x: -50, y: -50, width: 4000, height: 4000 }, TOP), TOP);
});

test('round floors the near edges and rounds the size up plus one, so the content always fits', () => {
  assert.deepEqual(V.round({ x: 10.4, y: 20.6, width: 100.2, height: 50.2 }), { x: 10, y: 20, width: 102, height: 52 });
  // Wherever a fixed-size rectangle sits between two whole DIP, the size is the same and it fits.
  for (let x = 10; x < 11; x += 0.1) {
    const r = V.round({ x, y: 0, width: 100.2, height: 10 });
    assert.equal(r.width, 102);
    assert.ok(r.x <= x && r.x + r.width >= x + 100.2);
  }
});

test('box: the pet alone, in the top work area at 125%', () => {
  // The union is PET; padded by 8 and rounded. 992x1136 sits inside 2048x1152 and 900+200+8=1108.
  assert.deepEqual(V.box([PET], TOP), { x: 992, y: 892, width: 137, height: 217 });
});

test('box: a pill above the pet grows the box upwards, not sideways past the edge', () => {
  const pill = { x: 960, y: 870, width: 90, height: 30 };
  assert.deepEqual(V.box([PET, pill], TOP), { x: 952, y: 862, width: 177, height: 247 });
});

test('box: a card stack below the pet near the bottom edge is clamped to the work area', () => {
  const pet = { x: 1000, y: 880, width: 120, height: 200 }; // feet at 1080, on the floor of a 1152 screen
  const cards = { x: 940, y: 1088, width: 240, height: 300 }; // hanging off the bottom
  const b = V.box([pet, cards], TOP);
  assert.equal(b.x, 932);
  assert.equal(b.y, 872);
  assert.ok(b.y + b.height <= TOP.height, 'never past the work area');
  assert.equal(b.y + b.height, 1152);
});

test('box: the bottom work area clamps to its own rectangle, not the top one', () => {
  const pet = { x: 900, y: 2100, width: 120, height: 200 }; // near its floor at 2232
  const b = V.box([pet], BOTTOM);
  assert.equal(b.x, 892);
  assert.ok(b.y + b.height <= 2232);
});

test('box: nothing visible gives null, not a degenerate window', () => {
  assert.equal(V.box([], TOP), null);
  assert.equal(V.box([PET], null), null);
  assert.equal(V.box([PET], { x: 0, y: 0, width: 0, height: 0 }), null);
});

test('box: a pet flush against the left edge still gets a visible window', () => {
  const pet = { x: 0, y: 900, width: 120, height: 200 };
  const b = V.box([pet], TOP);
  assert.equal(b.x, 0);
  assert.equal(b.width, 129);
});

test('toScreen adds the work area origin: the box in the top display at 125%', () => {
  const b = V.box([PET], TOP);
  assert.deepEqual(V.toScreen(b, TOP), { x: 992, y: 892, width: 137, height: 217 });
});

test('toScreen on the bottom display at 100%: its origin, and no scale factor on the size', () => {
  const pet = { x: 900, y: 2100, width: 120, height: 200 };
  const b = V.box([pet], BOTTOM);
  assert.deepEqual(V.toScreen(b, BOTTOM), { x: 666 + 892, y: 1152 + 2092, width: 137, height: 140 });
});

test('toScreen handles a display left of or above the primary (negative origin)', () => {
  const area = { x: -1920, y: -200, width: 1920, height: 1080 };
  assert.deepEqual(V.toScreen({ x: 10, y: 20, width: 100, height: 50 }, area), { x: -1910, y: -180, width: 100, height: 50 });
});

test('matches: an exact rectangle is applied', () => {
  assert.equal(V.matches({ x: 10, y: 20, width: 100, height: 50 }, { x: 10, y: 20, width: 100, height: 50 }), true);
});

test('matches: a 1 DIP size difference at a fractional scale is rounding, not a mismatch', () => {
  assert.equal(V.matches({ x: 10, y: 20, width: 135, height: 216 }, { x: 10, y: 20, width: 136, height: 215 }), true);
  assert.equal(V.matches({ x: 10, y: 20, width: 136, height: 216 }, { x: 10, y: 20, width: 136, height: 215 }), true);
});

test('matches: a moved origin or a size further off is a real mismatch', () => {
  assert.equal(V.matches({ x: 10, y: 20, width: 136, height: 216 }, { x: 11, y: 20, width: 136, height: 216 }), false);
  assert.equal(V.matches({ x: 10, y: 20, width: 136, height: 216 }, { x: 10, y: 20, width: 138, height: 216 }), false);
  assert.equal(V.matches(null, { x: 0, y: 0, width: 1, height: 1 }), false);
});

test('a walking pet gives a box that moves with it, whole DIP each frame', () => {
  let x = 1000.0;
  let prev = null;
  for (let i = 0; i < 40; i++) {
    const b = V.box([{ x, y: 900, width: 120.4, height: 200 }], TOP);
    for (const v of [b.x, b.y, b.width, b.height]) assert.equal(v, Math.round(v));
    if (prev) {
      assert.ok(b.x >= prev.x, 'moving right moves the window right');
      assert.equal(b.width, prev.width, 'the width does not flicker while walking');
    }
    prev = b;
    x += 0.8; // 125%: one device pixel is 0.8 DIP, so the pet sits at fractional positions
  }
});
