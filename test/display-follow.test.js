'use strict';
// Which display the pet follows (#62). Pure, tested against a fake two-display layout (one monitor
// is what this machine has; the logic must still hold for two).
const test = require('node:test');
const assert = require('node:assert/strict');
const D = require('../src/shared/display-follow');

// Two 1920x1080 screens side by side, the second starting at x = 1920.
const DISPLAYS = [
  { id: 1, bounds: { x: 0, y: 0, width: 1920, height: 1080 } },
  { id: 2, bounds: { x: 1920, y: 0, width: 1920, height: 1080 } },
];

test('modes are cursor, window and never; cursor is the default', () => {
  assert.deepEqual(D.MODES, ['cursor', 'window', 'never']);
  assert.equal(D.DEFAULT, 'cursor');
  assert.equal(D.read('nonsense'), 'cursor');
  assert.equal(D.read('window'), 'window');
});

test('a window on the second display picks the second display', () => {
  const rect = { x: 2100, y: 100, width: 800, height: 600 };
  assert.equal(D.pickDisplay(DISPLAYS, rect).id, 2);
});

test('a window straddling the seam goes to the display it covers more of', () => {
  const mostlyLeft = { x: 1700, y: 100, width: 500, height: 600 }; // 220 on left, 280 on right...
  const mostlyRight = { x: 1920 - 100, y: 100, width: 500, height: 600 }; // 100 left, 400 right
  assert.equal(D.pickDisplay(DISPLAYS, mostlyLeft).id, 2);
  assert.equal(D.pickDisplay(DISPLAYS, mostlyRight).id, 2);
  const left = { x: 1500, y: 100, width: 500, height: 600 }; // 420 left of seam, 80 right
  assert.equal(D.pickDisplay(DISPLAYS, left).id, 1);
});

test('a point picks its display', () => {
  assert.equal(D.pickDisplay(DISPLAYS, { x: 100, y: 100, width: 0, height: 0 }).id, 1);
  assert.equal(D.pickDisplay(DISPLAYS, { x: 2000, y: 100, width: 0, height: 0 }).id, 2);
});

test('a rect touching no display goes to the nearest centre', () => {
  const offscreen = { x: -5000, y: -5000, width: 100, height: 100 };
  assert.equal(D.pickDisplay(DISPLAYS, offscreen).id, 1); // display 1's centre is nearer than 2's
});

test('an empty display list gives null', () => {
  assert.equal(D.pickDisplay([], { x: 0, y: 0, width: 1, height: 1 }), null);
  assert.equal(D.pickDisplay(null, { x: 0, y: 0, width: 1, height: 1 }), null);
});

test('parses the helper line into a rect, and refuses junk', () => {
  assert.deepEqual(D.parseRect('100,200,700,900'), { x: 100, y: 200, width: 600, height: 700 });
  assert.deepEqual(D.parseRect('-50,-20,150,80'), { x: -50, y: -20, width: 200, height: 100 });
  assert.equal(D.parseRect('none'), null);
  assert.equal(D.parseRect(''), null);
  assert.equal(D.parseRect('10,10,10,50'), null); // zero width
  assert.equal(D.parseRect('50,50,10,10'), null); // inverted
  assert.equal(D.parseRect(null), null);
});

test('overlap is the shared area, zero when they do not touch', () => {
  const a = { x: 0, y: 0, width: 100, height: 100 };
  assert.equal(D.overlap(a, { x: 50, y: 50, width: 100, height: 100 }), 50 * 50);
  assert.equal(D.overlap(a, { x: 200, y: 0, width: 10, height: 10 }), 0);
});
