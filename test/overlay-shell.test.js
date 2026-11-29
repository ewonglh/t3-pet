'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const { nextState, view, place, pillShift, contains, reserveHeight } = require('../src/shared/overlay-shell');

test('state: hover shows the pill, the bell expands and collapses, leaving hides it', () => {
  assert.equal(nextState('idle', 'enter'), 'hovered');
  assert.equal(nextState('hovered', 'enter'), 'hovered');
  assert.equal(nextState('expanded', 'enter'), 'expanded');
  assert.equal(nextState('hovered', 'toggle'), 'expanded');
  assert.equal(nextState('expanded', 'toggle'), 'hovered');
  assert.equal(nextState('idle', 'toggle'), 'idle');
  assert.equal(nextState('expanded', 'leave'), 'idle');
  assert.equal(nextState('hovered', 'hide'), 'idle');
  assert.equal(nextState('hovered', 'nonsense'), 'hovered');
});


test('view: the pill shows at rest only when something is running or unread', () => {
  assert.equal(view('idle'), 'none');
  assert.equal(view('idle', { peek: true }), 'pill');
  assert.equal(view('idle', { peek: true, drag: true }), 'pill');
  assert.equal(view('hovered', { peek: true }), 'pill');
  assert.equal(view('expanded'), 'deck');
  assert.equal(view('expanded', { drag: true }), 'pill');
  assert.equal(view('idle', { drag: true }), 'pill');
  assert.equal(view('hovered', { drag: true }), 'pill');
});

const screen = { w: 1920, h: 1040 };

test('place: on the floor the shell goes above the pet, centred on it', () => {
  const box = { l: 900, r: 960, t: 920, b: 1030 };
  const p = place({ box, ...screen, width: 120, height: 38, reserve: 200 });
  assert.equal(p.side, 'above');
  assert.equal(p.left, 870);
  assert.equal(p.top, 920 - 8 - 38);
});

test('place: with room below it goes under the pet', () => {
  const box = { l: 900, r: 960, t: 200, b: 300 };
  const p = place({ box, ...screen, width: 120, height: 38, reserve: 200 });
  assert.equal(p.side, 'below');
  assert.equal(p.top, 308);
});

test('place: the side is chosen on the expanded height, so expanding does not flip it', () => {
  const box = { l: 900, r: 960, t: 700, b: 900 }; // room for the pill (38) below, not for 200
  const hovered = place({ box, ...screen, width: 120, height: 38, reserve: 200 });
  const expanded = place({ box, ...screen, width: 384, height: 200, reserve: 200 });
  assert.equal(hovered.side, 'above');
  assert.equal(expanded.side, 'above');
});

test('place: stays on screen at the edges', () => {
  const left = place({ box: { l: 0, r: 40, t: 920, b: 1030 }, ...screen, width: 384, height: 200 });
  assert.equal(left.left, 8);
  const right = place({ box: { l: 1880, r: 1920, t: 920, b: 1030 }, ...screen, width: 384, height: 200 });
  assert.equal(right.left, 1920 - 384 - 8);
  const top = place({ box: { l: 900, r: 960, t: 0, b: 100 }, w: 1920, h: 250, width: 384, height: 200 });
  assert.ok(top.top >= 8);
});

test('contains: rect hit test with padding', () => {
  const r = { left: 10, top: 10, right: 50, bottom: 30 };
  assert.ok(contains(r, 10, 10));
  assert.ok(!contains(r, 9, 10));
  assert.ok(contains(r, 6, 10, 4));
  assert.ok(!contains(null, 0, 0));
});

// #61: the browse bar is a row of its own under the deck, so reserving for it grows the shell
// downwards rather than widening the pill. The pill's own height is untouched.
test('reserveHeight: adds the browse bar and its gap only when there is a bar', () => {
  const base = reserveHeight({ pill: 38, gap: 4, card: 64, step: 7 });
  assert.equal(base, 38 + 4 + 64 + 21);
  assert.equal(reserveHeight({ pill: 38, gap: 4, card: 64, step: 7, nav: 0 }), base);
  assert.equal(reserveHeight({ pill: 38, gap: 4, card: 64, step: 7, nav: 26 }), base + 4 + 26);
  // Defaults match the tokens, so a caller with no measurements still gets the real height.
  assert.equal(reserveHeight(), base);
  assert.equal(reserveHeight({ nav: 26 }), base + 30);
});

test('reserveHeight: the same pill height and gap with the bar as without, so the pill cannot move', () => {
  const open = reserveHeight({ nav: 26 });
  const closed = reserveHeight();
  // The extra height is all below the pill: the pill and deck rows keep their sizes.
  assert.equal(open - closed, 4 + 26);
});

// #61: the bell must be at the same screen x with the stack open and closed, including next to a
// screen edge where the shell box is clamped and the deck is wider than the pill.
const PILL = 118, DECK = 384;

// The pill's absolute left edge, given the shell's placement for a pet centred at cx. pillShift is
// the nudge from where centring the pill in the shell would put it.
function pillLeft(cx, width) {
  const box = { l: cx - 30, r: cx + 30, t: 900, b: 1030 };
  const p = place({ box, w: 1920, h: 1040, width, height: width === PILL ? 38 : 157, reserve: 157 });
  return p.left + (width - PILL) / 2 + pillShift({ box, w: 1920, left: p.left, width, pillWidth: PILL });
}

test('pillShift: the pill does not move when the deck widens, mid-screen or at either edge', () => {
  for (const cx of [60, 140, 300, 900, 1780, 1860]) {
    assert.equal(pillLeft(cx, PILL), pillLeft(cx, DECK), `pill moved with the pet centred at ${cx}px`);
  }
});

test('pillShift: a closed shell is the pill width, so nothing shifts', () => {
  const box = { l: 870, r: 930, t: 900, b: 1030 };
  const p = place({ box, w: 1920, h: 1040, width: PILL, height: 38, reserve: 157 });
  assert.equal(pillShift({ box, w: 1920, left: p.left, width: PILL, pillWidth: PILL }), 0);
  assert.equal(pillLeft(60, PILL), 8); // clamped to the margin, no shift needed
});

test('pillShift: the shifted pill stays inside the shell box, so the shell hit test still covers it', () => {
  for (const cx of [60, 300, 900, 1860]) {
    const box = { l: cx - 30, r: cx + 30, t: 900, b: 1030 };
    const p = place({ box, w: 1920, h: 1040, width: DECK, height: 157, reserve: 157 });
    const left = pillLeft(cx, DECK);
    assert.ok(left >= p.left, 'pill starts at or right of the shell');
    assert.ok(left + PILL <= p.left + DECK, 'pill ends at or left of the shell edge');
  }
});
