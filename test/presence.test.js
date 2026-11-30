'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const { next, takesPointer, rendered, needsStartFrame, hitRect, hitBox } = require('../src/shared/presence.js');

test('next: wanted is always in; unwanted leaves through out, and only a settled fade is gone', () => {
  assert.equal(next('gone', { want: true }), 'in');
  assert.equal(next('in', { want: true }), 'in');
  assert.equal(next('out', { want: true }), 'in'); // reopened mid-fade: back in, nothing resets
  assert.equal(next('in', { want: false }), 'out');
  assert.equal(next('out', { want: false }), 'out'); // still fading
  assert.equal(next('out', { want: false, settled: true }), 'gone');
  assert.equal(next('gone', { want: false }), 'gone');
  assert.equal(next('gone', { want: false, settled: true }), 'gone');
  assert.equal(next('in', { want: false, settled: true }), 'out'); // a stray settle cannot skip the fade
});

test('takesPointer: only a wanted element does; one that is hiding never does', () => {
  assert.equal(takesPointer('in'), true);
  assert.equal(takesPointer('out'), false); // from the moment it starts to hide
  assert.equal(takesPointer('gone'), false);
  // The moment of hiding: the same call that starts the fade has already taken the pointer away.
  assert.equal(takesPointer(next('in', { want: false })), false);
  // And coming back mid-fade gives it back at once.
  assert.equal(takesPointer(next('out', { want: true })), true);
});

test('rendered: a fading element is still laid out and painted; a gone one is not', () => {
  assert.equal(rendered('in'), true);
  assert.equal(rendered('out'), true);
  assert.equal(rendered('gone'), false);
});

test('needsStartFrame: only an element coming from display: none needs one', () => {
  assert.equal(needsStartFrame('gone', 'in'), true);
  assert.equal(needsStartFrame('out', 'in'), false); // already painted: the transition retargets
  assert.equal(needsStartFrame('in', 'out'), false);
  assert.equal(needsStartFrame('gone', 'gone'), false);
});

const shell = { left: 100, right: 484, top: 200, bottom: 380 };
const cards = { left: 100, right: 484, top: 200, bottom: 355 }; // the cards' box: 25px shorter than the shell

test('hitRect: a bar that is not hiding leaves the shell box alone', () => {
  assert.deepEqual(hitRect({ shell, rest: cards, edge: 'below', hiding: false }), shell);
  assert.deepEqual(hitRect({ shell, rest: null, edge: 'below', hiding: true }), shell);
});

test('hitRect: a hiding bar below the cards takes its strip out of the hit box', () => {
  assert.deepEqual(hitRect({ shell, rest: cards, edge: 'below', hiding: true }), { left: 100, right: 484, top: 200, bottom: 355 });
  // A point in the fading bar's strip is outside; one on the cards is inside.
  const r = hitRect({ shell, rest: cards, edge: 'below', hiding: true });
  assert.ok(!(370 <= r.bottom), 'y=370 is the fading bar');
  assert.ok(300 <= r.bottom, 'y=300 is a card');
});

test('hitRect: a hiding bar above the cards takes its strip out of the top', () => {
  const above = { left: 100, right: 484, top: 175, bottom: 380 };
  const rest = { left: 100, right: 484, top: 200, bottom: 380 };
  assert.deepEqual(hitRect({ shell: above, rest, edge: 'above', hiding: true }), { left: 100, right: 484, top: 200, bottom: 380 });
});

test('hitRect: never grows the box, never inverts it, and ignores an empty rest box', () => {
  const wider = { left: 0, right: 1000, top: 0, bottom: 1000 };
  assert.deepEqual(hitRect({ shell, rest: wider, edge: 'below', hiding: true }), shell);
  assert.deepEqual(hitRect({ shell, rest: wider, edge: 'above', hiding: true }), shell);
  const empty = { left: 0, right: 0, top: 0, bottom: 0 }; // display: none gives a zero box
  assert.deepEqual(hitRect({ shell, rest: empty, edge: 'below', hiding: true }), shell);
  const high = { left: 100, right: 484, top: 10, bottom: 50 };
  const r = hitRect({ shell, rest: high, edge: 'below', hiding: true });
  assert.ok(r.bottom >= r.top);
});

test('hitBox: a hiding deck leaves only the pill to take the pointer', () => {
  const pill = { left: 250, right: 334, top: 200, bottom: 238 };
  const box = hitBox({ shell, pill, stack: cards, deckPhase: 'out', barPhase: 'gone', edge: 'below' });
  assert.deepEqual(box, pill);
  // Over the fading cards: outside. Over the pill: inside.
  assert.ok(!(box.top <= 300 && 300 <= box.bottom));
  assert.ok(box.top <= 220 && 220 <= box.bottom);
});

test('hitBox: a deck that is showing, or gone, uses the shell box; a hiding bar is still trimmed', () => {
  const pill = { left: 250, right: 334, top: 200, bottom: 238 };
  assert.deepEqual(hitBox({ shell, pill, stack: cards, deckPhase: 'in', barPhase: 'in', edge: 'below' }), shell);
  assert.deepEqual(hitBox({ shell, pill, stack: cards, deckPhase: 'gone', barPhase: 'gone', edge: 'below' }), shell);
  assert.deepEqual(hitBox({ shell, pill, stack: cards, deckPhase: 'in', barPhase: 'out', edge: 'below' }), { left: 100, right: 484, top: 200, bottom: 355 });
  // No pill box to fall back on: the shell box stands rather than an empty one.
  assert.deepEqual(hitBox({ shell, pill: null, stack: null, deckPhase: 'out', barPhase: 'gone', edge: 'below' }), shell);
});
