'use strict';
// Carrying the pet across displays (#178). Pure, tested against a fake two-display layout (this
// machine has one screen; the logic must still hold for two).
const test = require('node:test');
const assert = require('node:assert/strict');
const C = require('../src/shared/carry');

// Two 1920x1080 screens side by side, the second starting at x = 1920.
const DISPLAYS = [
  { id: 1, bounds: { x: 0, y: 0, width: 1920, height: 1080 } },
  { id: 2, bounds: { x: 1920, y: 0, width: 1920, height: 1080 } },
];

test('a point picks the display it is inside', () => {
  assert.equal(C.displayForPoint(DISPLAYS, { x: 100, y: 100 }).id, 1);
  assert.equal(C.displayForPoint(DISPLAYS, { x: 2000, y: 500 }).id, 2);
});

test('the right edge of one display is the left edge of the next, with no gap', () => {
  // x = 1919 is the last column of display 1; x = 1920 is the first of display 2.
  assert.equal(C.displayForPoint(DISPLAYS, { x: 1919, y: 100 }).id, 1);
  assert.equal(C.displayForPoint(DISPLAYS, { x: 1920, y: 100 }).id, 2);
});

test('a point on no display goes to the nearest centre', () => {
  // Past the far right: display 2's centre is nearer than display 1's.
  assert.equal(C.displayForPoint(DISPLAYS, { x: 5000, y: 100 }).id, 2);
  // Below the bottom of display 1, square under its centre: display 1.
  assert.equal(C.displayForPoint(DISPLAYS, { x: 960, y: 3000 }).id, 1);
});

test('a display above another is picked by y, not x', () => {
  const stacked = [
    { id: 1, bounds: { x: 0, y: 0, width: 1920, height: 1080 } },
    { id: 3, bounds: { x: 0, y: 1080, width: 1920, height: 1080 } },
  ];
  assert.equal(C.displayForPoint(stacked, { x: 100, y: 100 }).id, 1);
  assert.equal(C.displayForPoint(stacked, { x: 100, y: 1500 }).id, 3);
});

test('no displays, or no point, gives null', () => {
  assert.equal(C.displayForPoint([], { x: 0, y: 0 }), null);
  assert.equal(C.displayForPoint(null, { x: 0, y: 0 }), null);
  assert.equal(C.displayForPoint(DISPLAYS, null), null);
});

test('a held pet moves with reason carry, whatever the caller said', () => {
  assert.equal(C.reason({ held: true, changed: true, fallback: 'switch' }), 'carry');
  assert.equal(C.reason({ held: true, changed: false, fallback: 'resize' }), 'carry');
  assert.equal(C.reason({ held: true }), 'carry');
});

test('a dropped pet crossing displays is a switch, and a re-fit keeps its reason', () => {
  assert.equal(C.reason({ held: false, changed: true, fallback: 'resize' }), 'switch');
  assert.equal(C.reason({ held: false, changed: false, fallback: 'window' }), 'window');
  assert.equal(C.reason({ held: false, changed: false, fallback: 'resize' }), 'resize');
  assert.equal(C.reason({ held: false, changed: false }), 'resize'); // no reason given: the old default
});

// The owner's layout (02/12/2026): a 2160x1440 screen above a 1920x1080 one.
const STACKED = [
  { id: 1, bounds: { x: 0, y: 0, width: 1920, height: 1080 } },
  { id: 2, bounds: { x: -120, y: -1440, width: 2160, height: 1440 } },
];

test('screens of different sizes stacked top and bottom split at the seam', () => {
  assert.equal(C.displayForPoint(STACKED, { x: 900, y: -1 }).id, 2);
  assert.equal(C.displayForPoint(STACKED, { x: 900, y: 0 }).id, 1);
  // The top screen is wider: left of the bottom one is still the top screen.
  assert.equal(C.displayForPoint(STACKED, { x: -100, y: -10 }).id, 2);
});

test('rebase puts a screen point in the work area coordinates', () => {
  assert.deepEqual(C.rebase({ x: 900, y: -5 }, { x: -120, y: -1440, width: 2160, height: 1400 }), { x: 1020, y: 1435 });
  assert.deepEqual(C.rebase({ x: 900, y: 3 }, { x: 0, y: 0, width: 1920, height: 1040 }), { x: 900, y: 3 });
});

test('a held pet ends where the pointer is now, any other move where it was sent', () => {
  assert.equal(C.target({ held: true, displays: STACKED, point: { x: 900, y: 10 }, wanted: STACKED[1] }).id, 1);
  assert.equal(C.target({ held: false, displays: STACKED, point: { x: 900, y: 10 }, wanted: STACKED[1] }).id, 2);
});

test('a move to a display that has gone goes nowhere', () => {
  assert.equal(C.target({ held: false, displays: [STACKED[0]], point: { x: 0, y: 0 }, wanted: { id: 2 } }), null);
  assert.equal(C.target({ held: false, displays: STACKED, point: null, wanted: null }), null);
});
