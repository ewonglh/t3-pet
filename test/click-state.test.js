'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const { wanted, tracker, placement } = require('../src/shared/click-state');

// #196: a left click sometimes did nothing on any shell button. The window is click-through unless
// the renderer says otherwise, and the values below are the renderer's decision, so the rules that
// used to fail are pinned here without Electron.

test('wanted: the pet always takes clicks; the shell only while it takes the pointer itself', () => {
  assert.equal(wanted({ overPet: true }), true);
  assert.equal(wanted({ overPet: false, overShell: false, takesPointer: true }), false);
  assert.equal(wanted({ overShell: true, takesPointer: true }), true);
  // A shell that is fading out takes no pointer, so the window stays click-through while it goes.
  assert.equal(wanted({ overShell: true, takesPointer: false }), false);
  // The pet still wins while the shell fades, and a press on it is not lost.
  assert.equal(wanted({ overPet: true, overShell: true, takesPointer: false }), true);
  assert.equal(wanted(), false);
  assert.equal(wanted({ overPet: 1, overShell: 1, takesPointer: 1 }), true, 'truthy values are accepted');
});

test('tracker: an unchanged value is not sent again', () => {
  const t = tracker();
  assert.equal(t.next(true), true); // nothing known yet: the first answer always goes
  assert.equal(t.next(true), undefined);
  assert.equal(t.next(false), false);
  assert.equal(t.next(false), undefined);
});

// The bug: the menu closes with the pointer parked on a pill button. main put the window back to
// click-through on its own, and nothing in the renderer changed, so the next answer was the same
// `true` as before and was dropped. Reset makes it send again.
test('tracker: after main resets the window, the same true is sent again', () => {
  const t = tracker();
  assert.equal(t.next(true), true); // the pointer was on the shell, so the window took clicks
  t.reset(); // the menu closed: main set the window click-through
  assert.equal(t.known, null);
  assert.equal(t.next(true), true, 'the parked pointer must make the window clickable again');
  assert.equal(t.next(true), undefined);
});

test('tracker: a pointer parked on the pet resends true too, and off everything resends false', () => {
  const t = tracker();
  assert.equal(t.next(false), false);
  t.reset();
  assert.equal(t.next(false), false, 'reset resends whatever the answer is, not only true');
});

// The shell moved away from a pointer that stood still (an open stack follows the pet as it walks):
// the value has to go from true to false without a pointer move.
test('wanted: the shell moving off a parked pointer turns the answer false', () => {
  const before = wanted({ overShell: true, takesPointer: true });
  const after = wanted({ overShell: false, takesPointer: true });
  assert.equal(before, true);
  assert.equal(after, false);
  const t = tracker();
  assert.equal(t.next(before), true);
  assert.equal(t.next(after), false, 'a move without a pointer event still sends');
});

// place() runs on every painted frame, so the look-again only happens when the shell's rectangle
// really moved. The first placement counts as a move: the pointer has never been tested there.
test('placement: only a rectangle that actually moved asks for the hit test again', () => {
  const p = placement();
  const at = { left: 100, top: 50, width: 120, height: 80 };
  assert.equal(p.moved(at), true); // nothing placed before
  assert.equal(p.moved({ ...at }), false, 'a still shell costs nothing');
  assert.equal(p.moved({ ...at, left: 101 }), true);
  assert.equal(p.moved({ ...at, left: 101 }), false);
  assert.equal(p.moved({ ...at, top: 51 }), true);
  assert.equal(p.moved({ ...at, height: 90 }), true, 'a bigger deck moves the pointer off or on too');
  assert.deepEqual(p.last, { ...at, height: 90 });
});
