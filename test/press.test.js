'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const { TAP_MS, DRAG_PX, isDrag, classify } = require('../src/shared/press');

// #106: a click and release on the pet must play only the petting animation; a drag or a hold picks
// the pet up. The press is classified once the pointer is released, from how long it was down and
// how far it moved; the pet decides from that whether a fall is allowed.
test('press: a short press that held still is a tap', () => {
  assert.equal(classify({ ms: 0 }), 'tap');
  assert.equal(classify({ ms: 120, dx: 1, dy: -1 }), 'tap');
  // Right up to the last millisecond below the limit.
  assert.equal(classify({ ms: TAP_MS - 1 }), 'tap');
  // At the drag threshold, exactly, it is still a tap: it has not passed it.
  assert.equal(classify({ ms: 50, dx: DRAG_PX, dy: -DRAG_PX }), 'tap');
});

test('press: half a second down is a hold, even without moving', () => {
  assert.equal(classify({ ms: TAP_MS }), 'hold');
  assert.equal(classify({ ms: 1200 }), 'hold');
  assert.equal(classify({ ms: 900, dx: DRAG_PX, dy: 0 }), 'hold');
});

test('press: moving past the threshold is a drag, however quick', () => {
  assert.equal(classify({ ms: 10, dx: DRAG_PX + 1, dy: 0 }), 'drag');
  assert.equal(classify({ ms: 10, dx: 0, dy: -(DRAG_PX + 1) }), 'drag');
  assert.equal(classify({ ms: 2000, dx: 40, dy: 0 }), 'drag'); // a long drag is still a drag, not a hold
  assert.equal(isDrag(DRAG_PX, DRAG_PX), false);
  assert.equal(isDrag(0, DRAG_PX + 0.5), true);
});

test('press: a press with no data reads as a tap', () => {
  assert.equal(classify(), 'tap');
  assert.equal(classify({}), 'tap');
});
